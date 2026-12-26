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
use moyu_runtime::quickjs_rusty::{JSContext, RawJSValue};

/// Receives every property object a node is given, before it is applied.
///
/// Nodes keep typed fields rather than the objects they were handed, so anyone who
/// needs the original object has to take a copy while it is passing through. Only the
/// first hook takes effect, since it lives as long as the engine does.
static PROPS_HOOK: OnceLock<fn(u32, &JSValue)> = OnceLock::new();

/// Install a receiver for property objects, such as the debug bridge.
pub fn set_props_hook(hook: fn(u32, &JSValue)) {
    let _ = PROPS_HOOK.set(hook);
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
