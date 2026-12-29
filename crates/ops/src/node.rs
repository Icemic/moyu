use std::sync::Arc;
use std::sync::OnceLock;

use anyhow::Result;
use log::{debug, warn};
#[cfg(web)]
use wasm_bindgen::prelude::wasm_bindgen;

use moyu_core::core::{NodeMap, NodeRef, get_core};
use moyu_core::utils::convert::JSValue;
#[cfg(native)]
use moyu_core::utils::convert::{from_js, to_js};
#[cfg(native)]
use moyu_macros::moyu_bindgen;
use moyu_pal::sync::RwLock;
#[cfg(native)]
use moyu_runtime::quickjs_rusty::{JSContext, OwnedJsArray, RawJSValue, q};

/// Receives every property object a node is given, before it is applied.
///
/// Nodes keep typed fields rather than the objects they were handed, so anyone who
/// needs the original object has to take a copy while it is passing through. Only the
/// first hook takes effect, since it lives as long as the engine does.
static PROPS_HOOK: OnceLock<fn(u32, &JSValue)> = OnceLock::new();

/// Zero-copy view over a packed transform batch passed to `TRANSFORM_HOOK`.
#[derive(Clone, Copy)]
pub struct TransformBatch<'a> {
    #[cfg(native)]
    id_bytes: &'a [u8],
    #[cfg(native)]
    val_bytes: &'a [u8],
    #[cfg(web)]
    ids: &'a [u32],
    #[cfg(web)]
    values: &'a [f32],
}

impl<'a> TransformBatch<'a> {
    #[inline]
    pub fn len(&self) -> usize {
        #[cfg(native)]
        {
            self.id_bytes.len() / 4
        }
        #[cfg(web)]
        {
            self.ids.len()
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn node_id(&self, index: usize) -> u32 {
        #[cfg(native)]
        {
            let off = index * 4;
            u32::from_ne_bytes([
                self.id_bytes[off],
                self.id_bytes[off + 1],
                self.id_bytes[off + 2],
                self.id_bytes[off + 3],
            ])
        }
        #[cfg(web)]
        {
            self.ids[index]
        }
    }

    #[inline]
    pub fn value(&self, index: usize) -> f32 {
        #[cfg(native)]
        {
            let off = index * 4;
            f32::from_ne_bytes([
                self.val_bytes[off],
                self.val_bytes[off + 1],
                self.val_bytes[off + 2],
                self.val_bytes[off + 3],
            ])
        }
        #[cfg(web)]
        {
            self.values[index]
        }
    }
}

/// Receives every numeric transform batch update `(mask, batch)`.
static TRANSFORM_HOOK: OnceLock<fn(u32, TransformBatch<'_>)> = OnceLock::new();

/// Install a receiver for property objects, such as the debug bridge.
pub fn set_props_hook(hook: fn(u32, &JSValue)) {
    let _ = PROPS_HOOK.set(hook);
}

/// Install a receiver for fast-path transform batch updates, such as the debug bridge.
pub fn set_transform_hook(hook: fn(u32, TransformBatch<'_>)) {
    let _ = TRANSFORM_HOOK.set(hook);
}

fn notify_props_hook(node_id: u32, props: &JSValue) {
    if let Some(hook) = PROPS_HOOK.get() {
        hook(node_id, props);
    }
}

#[inline]
pub(super) fn get_node<'a>(
    node_map: &'a NodeMap,
    node_id: u32,
) -> Result<NodeRef<'a>, std::string::String> {
    let node = node_map.get(&node_id);

    if let Some(node) = node {
        Ok(node)
    } else {
        Err(format!("Cannot find node by id {}", node_id))
    }
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn create_instance(
    node_type: std::string::String,
    label: Option<std::string::String>,
    mut props: JSValue,
) -> Result<u32, std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = core
        .create_node_instance(&node_type, label)
        .map_err(|e| e.to_string())?;

    let node_id = *node.base().id();
    let node = Arc::new(RwLock::new(node));

    node_map.insert(node_id, node.clone());

    let mut node = node.write();

    node.base_mut().update_properties(&mut props);
    node.update_properties(&mut props);
    notify_props_hook(node_id, &props);

    Ok(node_id)
}

/**
 * This function will remove the node from the node_map and destroy it with all of its children
 * whose reference count is only 2 (1 for the node_map and 1 for the node itself).
 * Otherwise, the node who has more reference count will not be destroyed and rema
 */
#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn destroy_instance(node_id: u32) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    destroy_instance_recursive(&node_map, node_id)?;

    Ok(())
}

fn destroy_instance_recursive(node_map: &NodeMap, node_id: u32) -> Result<(), std::string::String> {
    if let Some(node) = node_map.get(&node_id) {
        let ref_count = Arc::strong_count(&node);
        if ref_count > 2 {
            debug!(
                "Node {} has {} references, cannot destroy it",
                node_id, ref_count
            );

            return Ok(());
        }
    } else {
        warn!("Node {} not found", node_id);
        return Ok(());
    }

    let (_, node) = node_map.remove(&node_id).unwrap();

    for child in node.read().base().children().iter() {
        let child_id = *child.read().base().id();
        destroy_instance_recursive(node_map, child_id)?;
    }

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn add_child(node_id: u32, child_node_id: u32) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = get_node(&node_map, node_id)?;
    let child_node = get_node(&node_map, child_node_id)?;

    let mut node = node.write();
    let child_node = child_node.clone();

    node.base_mut().add_child(child_node);
    core.mark_dirty();

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn insert_child(
    node_id: u32,
    index: usize,
    child_node_id: u32,
) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = get_node(&node_map, node_id)?;
    let child_node = get_node(&node_map, child_node_id)?;

    let mut node = node.write();
    let child_node = child_node.clone();

    node.base_mut().insert_child(index, child_node);
    core.mark_dirty();

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn insert_child_before(
    node_id: u32,
    before_node_id: u32,
    child_node_id: u32,
) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = get_node(&node_map, node_id)?;
    let before_node = get_node(&node_map, before_node_id)?;
    let child_node = get_node(&node_map, child_node_id)?;

    let mut node = node.write();
    let before_node = before_node.clone();
    let child_node = child_node.clone();

    node.base_mut().insert_child_before(before_node, child_node);
    core.mark_dirty();

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn remove_child(node_id: u32, child_node_id: u32) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = get_node(&node_map, node_id)?;
    let child_node = get_node(&node_map, child_node_id)?;

    let mut node = node.write();
    let child_node = child_node.clone();

    node.base_mut().remove_child(child_node).unwrap();
    core.mark_dirty();

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn remove_child_at(node_id: u32, index: usize) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();

    let node = get_node(&node_map, node_id)?;

    let mut node = node.write();

    node.base_mut().remove_child_at(index).unwrap();
    core.mark_dirty();

    Ok(())
}

#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn update_props(node_id: u32, mut props: JSValue) -> Result<(), std::string::String> {
    let core = get_core();
    let node_map = core.node_map();
    let node = get_node(&node_map, node_id)?;
    let mut node = node.write();

    // set node props
    node.base_mut().update_properties(&mut props);

    // set props
    node.update_properties(&mut props);
    notify_props_hook(node_id, &props);

    Ok(())
}

pub const TRANSFORM_MASK_X: u32 = 1 << 0;
pub const TRANSFORM_MASK_Y: u32 = 1 << 1;
pub const TRANSFORM_MASK_SCALE_X: u32 = 1 << 2;
pub const TRANSFORM_MASK_SCALE_Y: u32 = 1 << 3;
pub const TRANSFORM_MASK_ROTATION: u32 = 1 << 4;
pub const TRANSFORM_MASK_SKEW_X: u32 = 1 << 5;
pub const TRANSFORM_MASK_SKEW_Y: u32 = 1 << 6;
pub const TRANSFORM_MASK_ANCHOR_X: u32 = 1 << 7;
pub const TRANSFORM_MASK_ANCHOR_Y: u32 = 1 << 8;
pub const TRANSFORM_MASK_PIVOT_X: u32 = 1 << 9;
pub const TRANSFORM_MASK_PIVOT_Y: u32 = 1 << 10;
pub const TRANSFORM_MASK_OPACITY: u32 = 1 << 11;
const TRANSFORM_MASK_ALL: u32 = 0x0FFF;

#[inline]
fn apply_props_to_node(node_map: &NodeMap, node_id: u32, props: &mut JSValue) -> bool {
    let Some(node) = node_map.get(&node_id) else {
        warn!("update_props_batch: node {} not found, skipping", node_id);
        return false;
    };
    let mut node = node.write();
    node.base_mut().update_properties(props);
    node.update_properties(props);
    notify_props_hook(node_id, props);
    true
}

#[inline]
fn apply_masked_transform(
    node_map: &NodeMap,
    node_id: u32,
    active_mask: u32,
    mut read_f32: impl FnMut() -> f32,
) {
    let Some(node) = node_map.get(&node_id) else {
        warn!(
            "update_transforms_batch: node {} not found, skipping",
            node_id
        );
        return;
    };
    let mut node = node.write();
    let base = node.base_mut();
    if active_mask & TRANSFORM_MASK_X != 0 {
        base.set_x(read_f32());
    }
    if active_mask & TRANSFORM_MASK_Y != 0 {
        base.set_y(read_f32());
    }
    if active_mask & TRANSFORM_MASK_SCALE_X != 0 {
        base.set_scale_x(read_f32());
    }
    if active_mask & TRANSFORM_MASK_SCALE_Y != 0 {
        base.set_scale_y(read_f32());
    }
    if active_mask & TRANSFORM_MASK_ROTATION != 0 {
        base.set_rotation(read_f32());
    }
    if active_mask & TRANSFORM_MASK_SKEW_X != 0 {
        base.set_skew_x(read_f32());
    }
    if active_mask & TRANSFORM_MASK_SKEW_Y != 0 {
        base.set_skew_y(read_f32());
    }
    if active_mask & TRANSFORM_MASK_ANCHOR_X != 0 {
        base.set_anchor_x(read_f32());
    }
    if active_mask & TRANSFORM_MASK_ANCHOR_Y != 0 {
        base.set_anchor_y(read_f32());
    }
    if active_mask & TRANSFORM_MASK_PIVOT_X != 0 {
        base.set_pivot_x(read_f32());
    }
    if active_mask & TRANSFORM_MASK_PIVOT_Y != 0 {
        base.set_pivot_y(read_f32());
    }
    if active_mask & TRANSFORM_MASK_OPACITY != 0 {
        base.set_opacity(read_f32());
    }
}

#[cfg(native)]
fn apply_transforms_batch_bytes(
    id_bytes: &[u8],
    val_bytes: &[u8],
    mask: u32,
) -> Result<(), std::string::String> {
    if id_bytes.len() % 4 != 0 {
        return Err("update_transforms_batch: ids byte length must be a multiple of 4".into());
    }
    if val_bytes.len() % 4 != 0 {
        return Err("update_transforms_batch: values byte length must be a multiple of 4".into());
    }
    let active_mask = mask & TRANSFORM_MASK_ALL;
    let count = id_bytes.len() / 4;
    if active_mask == 0 || count == 0 {
        return Ok(());
    }
    let stride = active_mask.count_ones() as usize;
    let needed = count
        .checked_mul(stride)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "update_transforms_batch: buffer size overflow".to_string())?;
    if val_bytes.len() < needed {
        return Err(format!(
            "update_transforms_batch: expected at least {} bytes in values, got {}",
            needed,
            val_bytes.len()
        ));
    }

    let core = get_core();
    let node_map = core.node_map();
    let mut val_offset = 0usize;

    for chunk in id_bytes.chunks_exact(4) {
        let node_id = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let start = val_offset;
        val_offset += stride * 4;
        let mut cursor = start;
        apply_masked_transform(&node_map, node_id, active_mask, || {
            let b = &val_bytes[cursor..cursor + 4];
            cursor += 4;
            f32::from_ne_bytes([b[0], b[1], b[2], b[3]])
        });
    }

    if let Some(hook) = TRANSFORM_HOOK.get() {
        hook(
            active_mask,
            TransformBatch {
                id_bytes,
                val_bytes: &val_bytes[..needed],
            },
        );
    }

    Ok(())
}

#[cfg(web)]
fn apply_transforms_batch(
    ids: &[u32],
    values: &[f32],
    mask: u32,
) -> Result<(), std::string::String> {
    let active_mask = mask & TRANSFORM_MASK_ALL;
    if active_mask == 0 || ids.is_empty() {
        return Ok(());
    }
    let stride = active_mask.count_ones() as usize;
    let needed = ids
        .len()
        .checked_mul(stride)
        .ok_or_else(|| "update_transforms_batch: buffer size overflow".to_string())?;
    if values.len() < needed {
        return Err(format!(
            "update_transforms_batch: expected at least {} floats in values, got {}",
            needed,
            values.len()
        ));
    }

    let core = get_core();
    let node_map = core.node_map();
    let mut val_idx = 0usize;

    for &node_id in ids {
        let start = val_idx;
        val_idx += stride;
        let mut cursor = start;
        apply_masked_transform(&node_map, node_id, active_mask, || {
            let v = values[cursor];
            cursor += 1;
            v
        });
    }

    if let Some(hook) = TRANSFORM_HOOK.get() {
        hook(
            active_mask,
            TransformBatch {
                ids,
                values: &values[..needed],
            },
        );
    }

    Ok(())
}

#[cfg(native)]
fn with_js_buffer_bytes<R>(
    ctx: *mut JSContext,
    val: RawJSValue,
    f: impl FnOnce(&[u8]) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    unsafe {
        let mut byte_offset: usize = 0;
        let mut byte_length: usize = 0;
        let mut bytes_per_element: usize = 0;
        let typed_buf = q::JS_GetTypedArrayBuffer(
            ctx,
            val,
            &mut byte_offset,
            &mut byte_length,
            &mut bytes_per_element,
        );
        if !q::JS_HasException(ctx) {
            let mut total_len: usize = 0;
            let ptr = q::JS_GetArrayBuffer(ctx, &mut total_len, typed_buf);
            if ptr.is_null() {
                q::JS_FreeValue(ctx, typed_buf);
                return Err(anyhow::anyhow!(
                    "Failed to access TypedArray backing buffer"
                ));
            }
            let end = byte_offset.checked_add(byte_length).ok_or_else(|| {
                q::JS_FreeValue(ctx, typed_buf);
                anyhow::anyhow!("TypedArray slice overflow")
            })?;
            if end > total_len {
                q::JS_FreeValue(ctx, typed_buf);
                return Err(anyhow::anyhow!("TypedArray slice out of bounds"));
            }
            let slice = std::slice::from_raw_parts(ptr.add(byte_offset), byte_length);
            let res = f(slice);
            q::JS_FreeValue(ctx, typed_buf);
            return res;
        }

        // Clear the exception set by JS_GetTypedArrayBuffer when `val` is a plain ArrayBuffer.
        let exc = q::JS_GetException(ctx);
        q::JS_FreeValue(ctx, exc);

        let mut total_len: usize = 0;
        let ptr = q::JS_GetArrayBuffer(ctx, &mut total_len, val);
        if ptr.is_null() {
            return Err(anyhow::anyhow!("Expected a TypedArray or ArrayBuffer"));
        }
        let slice = std::slice::from_raw_parts(ptr, total_len);
        f(slice)
    }
}

/// Batch-update arbitrary props across multiple nodes from a flat `[id0, props0, ...]` array.
#[cfg(native)]
pub fn update_props_batch(
    context: *mut JSContext,
    args: &[RawJSValue],
) -> anyhow::Result<Option<RawJSValue>> {
    // Take ownership of all raw arguments from `receive_command`'s `raw_elements()` upfront
    // so every JSValue is freed on drop, including on early error returns.
    let mut owned_args: Vec<JSValue> = args.iter().map(|&raw| JSValue::new(context, raw)).collect();
    if owned_args.len() != 1 {
        return Err(anyhow::anyhow!(
            "update_props_batch expects 1 array argument"
        ));
    }
    let array = OwnedJsArray::try_from_value(owned_args.remove(0))?;
    let len = array.length() as u32;
    if len % 2 != 0 {
        return Err(anyhow::anyhow!(
            "update_props_batch entries array must have an even length"
        ));
    }
    let core = get_core();
    let node_map = core.node_map();
    let mut i = 0;
    while i < len {
        let id_val = array
            .get_index(i)?
            .ok_or_else(|| anyhow::anyhow!("update_props_batch: missing node id at index {i}"))?;
        let mut props = array.get_index(i + 1)?.ok_or_else(|| {
            anyhow::anyhow!("update_props_batch: missing props at index {}", i + 1)
        })?;
        let node_id: u32 = from_js(&id_val)?;
        apply_props_to_node(&node_map, node_id, &mut props);
        i += 2;
    }
    Ok(None)
}

/// Batch-update numeric transform/opacity fields from packed `Uint32Array`/`Float32Array` buffers.
#[cfg(native)]
pub fn update_transforms_batch(
    context: *mut JSContext,
    args: &[RawJSValue],
) -> anyhow::Result<Option<RawJSValue>> {
    // Take ownership of all raw arguments from `receive_command`'s `raw_elements()` upfront
    // so every JSValue is freed on drop, including on early error returns.
    let owned_args: Vec<JSValue> = args.iter().map(|&raw| JSValue::new(context, raw)).collect();
    if owned_args.len() != 3 {
        return Err(anyhow::anyhow!(
            "update_transforms_batch expects 3 arguments (ids, values, mask)"
        ));
    }
    let mask: u32 = from_js(&owned_args[2])?;
    let ids_raw = unsafe { *owned_args[0].as_inner() };
    let vals_raw = unsafe { *owned_args[1].as_inner() };
    with_js_buffer_bytes(context, ids_raw, |id_bytes| {
        with_js_buffer_bytes(context, vals_raw, |val_bytes| {
            apply_transforms_batch_bytes(id_bytes, val_bytes, mask).map_err(|e| anyhow::anyhow!(e))
        })
    })?;
    Ok(None)
}

/// Batch-update arbitrary props across multiple nodes from a flat `[id0, props0, ...]` array.
#[cfg(web)]
#[wasm_bindgen]
pub fn update_props_batch(entries: web_sys::js_sys::Array) -> Result<(), std::string::String> {
    let len = entries.length();
    if len % 2 != 0 {
        return Err("update_props_batch entries array must have an even length".into());
    }
    let core = get_core();
    let node_map = core.node_map();
    let mut i = 0;
    while i < len {
        let id_val = entries.get(i);
        let id_f = id_val
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v <= u32::MAX as f64)
            .ok_or_else(|| format!("update_props_batch: invalid node id at index {i}"))?;
        let mut props = entries.get(i + 1);
        apply_props_to_node(&node_map, id_f as u32, &mut props);
        i += 2;
    }
    Ok(())
}

/// Batch-update numeric transform/opacity fields from packed `Uint32Array`/`Float32Array` buffers.
#[cfg(web)]
#[wasm_bindgen]
pub fn update_transforms_batch(
    ids: &[u32],
    values: &[f32],
    mask: u32,
) -> Result<(), std::string::String> {
    apply_transforms_batch(ids, values, mask)
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
struct NodeBounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// Return a node's current stage-space bounding box (`global_content_bounds`).
#[cfg_attr(web, wasm_bindgen)]
#[cfg_attr(native, moyu_bindgen)]
pub fn get_node_bounds(node_id: u32) -> Result<JSValue, std::string::String> {
    let core = get_core();
    let node_map = core.node_map();
    let node = get_node(&node_map, node_id)?;
    let bounds = *node.read().base().global_content_bounds();
    let rect = NodeBounds {
        x: bounds.min_x(),
        y: bounds.min_y(),
        width: bounds.width(),
        height: bounds.height(),
    };
    moyu_core::utils::convert::to_js(&rect).map_err(|e| e.to_string())
}
