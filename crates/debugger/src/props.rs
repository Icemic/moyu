//! Properties handed to nodes, kept in a side table.
//!
//! A node ends up holding typed fields rather than the object it was given, so what JS
//! asked for is only observable while it passes through the ops layer. The bridge takes
//! a copy there and keys it by node id, which keeps the engine free of debug-only state.

use std::collections::HashMap;
use std::sync::Mutex;

use moyu_core::utils::convert::{JSValue, from_js};
use moyu_ops::node::{
    TRANSFORM_MASK_ANCHOR_X, TRANSFORM_MASK_ANCHOR_Y, TRANSFORM_MASK_OPACITY,
    TRANSFORM_MASK_PIVOT_X, TRANSFORM_MASK_PIVOT_Y, TRANSFORM_MASK_ROTATION,
    TRANSFORM_MASK_SCALE_X, TRANSFORM_MASK_SCALE_Y, TRANSFORM_MASK_SKEW_X, TRANSFORM_MASK_SKEW_Y,
    TRANSFORM_MASK_X, TRANSFORM_MASK_Y, TransformBatch,
};
use serde_json::{Map, Number, Value};

static PROPS: Mutex<Option<HashMap<u32, Value>>> = Mutex::new(None);

/// Take copies of every property object nodes are given from now on.
pub(super) fn start() {
    *PROPS.lock().unwrap() = Some(HashMap::new());

    moyu_ops::node::set_props_hook(record);
    moyu_ops::node::set_transform_hook(record_transform);
}

/// What JS has asked of a node so far, if anything was recorded.
pub(super) fn get(node_id: u32) -> Option<Value> {
    PROPS.lock().unwrap().as_ref()?.get(&node_id).cloned()
}

/// Summary of what a node was told to show.
///
/// Node types that do not implement `Node::debug_content` still get a readable line,
/// since the properties JavaScript handed them carry what the node displays. The value
/// is read and dropped under the lock so that listing many nodes does not clone a
/// property object per node.
pub(super) fn summary(node_id: u32) -> Option<String> {
    let guard = PROPS.lock().unwrap();
    let props = guard.as_ref()?.get(&node_id)?;
    let text = ["text", "src", "value"]
        .iter()
        .find_map(|key| props.get(*key).and_then(Value::as_str))?;
    let text = moyu_core::utils::debug::summarize_text(text);

    (!text.is_empty()).then_some(text)
}

/// Drop entries whose node no longer exists.
///
/// Nodes are destroyed without telling anyone, so records are pruned whenever a client
/// asks about nodes, which is also when the map would be read.
pub(super) fn prune(exists: impl Fn(u32) -> bool) {
    let mut guard = PROPS.lock().unwrap();

    if let Some(props) = guard.as_mut() {
        props.retain(|node_id, _| exists(*node_id));
    }
}

/// Collect one property object into the side table. Installed as the ops hook.
fn record(node_id: u32, props: &JSValue) {
    let Ok(incoming) = from_js::<Value>(props) else {
        return;
    };

    let mut guard = PROPS.lock().unwrap();
    let Some(store) = guard.as_mut() else {
        return;
    };

    // Properties reach the engine as patches, so what JS has asked for by now is the
    // merge of everything it handed over, not only the most recent object.
    match (store.entry(node_id).or_insert(Value::Null), incoming) {
        (Value::Object(recorded), Value::Object(incoming)) => recorded.extend(incoming),
        (recorded, incoming) => *recorded = incoming,
    }
}

#[inline]
fn f32_value(value: f32) -> Value {
    Number::from_f64(f64::from(value))
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

#[inline]
fn set_f32(map: &mut Map<String, Value>, key: &str, value: f32) {
    let val = f32_value(value);
    if let Some(slot) = map.get_mut(key) {
        *slot = val;
    } else {
        map.insert(key.to_string(), val);
    }
}

#[inline]
fn record_pair_axis(map: &mut Map<String, Value>, key: &str, axis: usize, value: f32) {
    let val = f32_value(value);
    if let Some(Value::Array(pair)) = map.get_mut(key)
        && pair.len() == 2
    {
        pair[axis] = val;
        return;
    }
    let mut pair = vec![f32_value(0.0), f32_value(0.0)];
    pair[axis] = val;
    map.insert(key.to_string(), Value::Array(pair));
}

/// Mirror a full transform batch into the props side table under a single lock,
/// updating existing keys in-place to avoid per-node allocations.
fn record_transform(mask: u32, batch: TransformBatch<'_>) {
    if batch.is_empty() || mask == 0 {
        return;
    }
    let mut guard = PROPS.lock().unwrap();
    let Some(store) = guard.as_mut() else {
        return;
    };

    let stride = mask.count_ones() as usize;
    for i in 0..batch.len() {
        let node_id = batch.node_id(i);
        let entry = store
            .entry(node_id)
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        let Value::Object(map) = entry else {
            continue;
        };

        let mut idx = i * stride;
        let mut next = || {
            let v = batch.value(idx);
            idx += 1;
            v
        };

        if mask & TRANSFORM_MASK_X != 0 {
            set_f32(map, "x", next());
        }
        if mask & TRANSFORM_MASK_Y != 0 {
            set_f32(map, "y", next());
        }
        if mask & TRANSFORM_MASK_SCALE_X != 0 {
            set_f32(map, "scaleX", next());
        }
        if mask & TRANSFORM_MASK_SCALE_Y != 0 {
            set_f32(map, "scaleY", next());
        }
        if mask & TRANSFORM_MASK_ROTATION != 0 {
            set_f32(map, "rotation", next());
        }
        if mask & TRANSFORM_MASK_SKEW_X != 0 {
            set_f32(map, "skewX", next());
        }
        if mask & TRANSFORM_MASK_SKEW_Y != 0 {
            set_f32(map, "skewY", next());
        }
        if mask & TRANSFORM_MASK_ANCHOR_X != 0 {
            record_pair_axis(map, "anchor", 0, next());
        }
        if mask & TRANSFORM_MASK_ANCHOR_Y != 0 {
            record_pair_axis(map, "anchor", 1, next());
        }
        if mask & TRANSFORM_MASK_PIVOT_X != 0 {
            record_pair_axis(map, "pivot", 0, next());
        }
        if mask & TRANSFORM_MASK_PIVOT_Y != 0 {
            record_pair_axis(map, "pivot", 1, next());
        }
        if mask & TRANSFORM_MASK_OPACITY != 0 {
            set_f32(map, "opacity", next());
        }
    }
}
