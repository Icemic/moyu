//! Plugin authoring and JS/Rust bridging helpers re-exported by `myui`.

use moyu_core::events::CustomEvent;
use moyu_core::utils::dispatch_event::dispatch_event_async;
use serde::Serialize;

pub use moyu_core::traits::{Command, Plugin, PluginBaseTrait};
pub use moyu_core::utils::convert::{JSValue, create_promise, from_js, to_js};
pub use moyu_macros::Plugin;

/// Dispatch a global custom event asynchronously onto the JS VM queue.
///
/// Safe to invoke from plugin `update()` without holding the plugin mutex across
/// synchronous JS re-entry.
pub fn emit_event<T: Serialize + ts_rs::TS + Send + 'static>(name: impl Into<String>, body: T) {
    dispatch_event_async(CustomEvent {
        target_id: 0,
        name: name.into(),
        body: Some(body),
    });
}
