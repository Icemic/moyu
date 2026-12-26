//! `myui`: embeddable general-purpose GUI host library built on the Moyu engine.
//!
//! Exposes a `winit`-free public API for embedding Moyu's retained-mode `wgpu`
//! scene graph and QuickJS / `@momoyu-ink/kit` runtime inside desktop, web, and
//! Android applications.

mod app;
mod assembly;
pub mod bridge;
pub mod config;
pub mod handler;
mod platform_win32;
mod window_system;

/// Normalized input types re-exported from `moyu_core`.
pub mod input {
    pub use moyu_core::core::{KeyInput, KeyboardModifiers, PointerButton, TouchPhase};
    pub use moyu_core::events::{KeyboardEventKind, KeyboardLocation, WheelEventDeltaMode};
}

pub use app::App;
pub use config::{AppConfig, EntrySource, FramePacing, WindowConfig, WindowMode};
pub use handler::{
    AppContext, AppHandler, AppProxy, CloseAction, EmptyHandler, EventAction, EventTarget,
    PointerEvent,
};
pub use moyu_pal::config::{MoyuConfig, MoyuLogicalSize, StageSizeConfig, WindowState};
pub use raw_window_handle::RawWindowHandle;
