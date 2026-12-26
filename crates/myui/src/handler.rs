//! Public host-extension protocol (`AppHandler`, `AppContext`, `AppProxy`).
//!
//! Zero `winit` types appear in any public signature in this module.

use std::sync::Arc;
use std::time::Duration;

use moyu_core::core::{Core, KeyInput, PointerButton, WindowSystem};
use moyu_core::events::WheelEventDeltaMode;
use moyu_core::traits::Plugin;
use moyu_pal::config::WindowState;
use moyu_pal::sync::Mutex;
use raw_window_handle::RawWindowHandle;
use winit::event_loop::EventLoopProxy;

use crate::app::MyuiEvent;
use crate::config::FramePacing;
use crate::window_system::MyuiWindowSystem;

/// Which window emitted an intercepted input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventTarget {
    /// The primary UI surface window (or overlay window in `NativeBackdrop` mode).
    Primary,
    /// The native backdrop host window in `NativeBackdrop` mode.
    Backdrop,
}

/// Whether the host consumed an intercepted input event or lets it continue to `Core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventAction {
    #[default]
    Propagate,
    Consumed,
}

/// Whether a close request should proceed or be blocked by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseAction {
    #[default]
    Allow,
    Prevent,
}

/// Normalized pointer event delivered to [`AppHandler::on_pointer_event`].
#[derive(Debug, Clone, Copy)]
pub enum PointerEvent {
    Moved {
        physical_x: f64,
        physical_y: f64,
    },
    Entered,
    Left,
    Button {
        button: PointerButton,
        pressed: bool,
    },
}

/// Cloneable, thread-safe handle for waking the `myui` event loop from background threads.
pub struct AppProxy<E: Send + 'static = ()> {
    inner: EventLoopProxy<MyuiEvent<E>>,
}

impl<E: Send + 'static> Clone for AppProxy<E> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<E: Send + 'static> AppProxy<E> {
    pub(crate) fn new(inner: EventLoopProxy<MyuiEvent<E>>) -> Self {
        Self { inner }
    }

    /// Deliver a custom host event to [`AppHandler::on_user_event`].
    pub fn send_event(&self, event: E) -> anyhow::Result<()> {
        self.inner
            .send_event(MyuiEvent::User(event))
            .map_err(|_| anyhow::anyhow!("event loop is closed"))
    }

    /// Request a redraw on the UI surface.
    pub fn request_redraw(&self) {
        let _ = self.inner.send_event(MyuiEvent::RequestRedraw);
    }

    /// Ask the event loop to run shutdown hooks and exit cleanly.
    pub fn request_quit(&self) {
        let _ = self.inner.send_event(MyuiEvent::Quit);
    }
}

/// Runtime control handle passed into [`AppHandler`] callbacks.
pub struct AppContext<'a> {
    pub(crate) core: Option<&'a Arc<Core>>,
    pub(crate) window_system: &'a Arc<MyuiWindowSystem>,
    pub(crate) frame_pacing: &'a mut FramePacing,
    pub(crate) quit_requested: &'a mut bool,
    pub(crate) reschedule_redraw: &'a mut bool,
}

impl<'a> AppContext<'a> {
    /// Access the underlying `moyu_core::Core` once initialized.
    pub fn core(&self) -> Option<&Arc<Core>> {
        self.core
    }

    /// Register a custom plugin onto `Core`.
    pub fn register_plugin(&self, name: &str, plugin: impl Plugin + 'static) {
        if let Some(core) = self.core {
            core.register_plugin(name, Arc::new(Mutex::new(plugin)));
        } else {
            log::warn!("cannot register plugin '{name}' before Core is initialized");
        }
    }

    /// Raw handle of the backdrop/host window for embedding native surfaces (`libmpv`, WebView, etc.).
    pub fn backdrop_window_handle(&self) -> Option<RawWindowHandle> {
        self.window_system.backdrop_window_handle()
    }

    /// Platform window ID (`HWND` on Windows, Xlib/Xcb ID on Linux) of the backdrop/host window.
    pub fn backdrop_native_wid(&self) -> Option<i64> {
        self.window_system.backdrop_native_wid()
    }

    /// Show or hide the UI overlay window (hiding in `NativeBackdrop` mode stops `wgpu` rendering).
    pub fn set_overlay_visible(&mut self, visible: bool) {
        self.window_system.set_overlay_visible(visible);
        *self.reschedule_redraw = true;
    }

    pub fn is_overlay_visible(&self) -> bool {
        self.window_system.is_overlay_visible()
    }

    /// Toggle borderless fullscreen on the host window and resynchronize overlay chrome.
    pub fn set_fullscreen(&mut self, fullscreen: bool) -> bool {
        self.window_system.set_fullscreen(fullscreen)
    }

    pub fn is_fullscreen(&self) -> bool {
        self.window_system.is_fullscreen()
    }

    /// Show or hide the OS pointer cursor across host and overlay windows.
    pub fn set_cursors_visible(&self, visible: bool) {
        self.window_system.set_cursors_visible(visible);
    }

    pub fn frame_pacing(&self) -> FramePacing {
        *self.frame_pacing
    }

    /// Update the active frame scheduling cadence and reschedule immediately.
    pub fn set_frame_pacing(&mut self, pacing: FramePacing) {
        if *self.frame_pacing != pacing {
            *self.frame_pacing = pacing;
            *self.reschedule_redraw = true;
        }
    }

    /// Start an interactive OS window drag on the host window.
    pub fn start_drag_window(&self) {
        let _ = self.window_system.start_drag_window();
    }

    pub fn request_redraw(&self) {
        self.window_system.ui_window().request_redraw();
    }

    pub fn request_quit(&mut self) {
        *self.quit_requested = true;
        self.window_system.request_quit();
    }
}

/// Host application lifecycle and input interception callbacks.
pub trait AppHandler<E: Send + 'static = ()>: 'static {
    /// Called after `Core` and graphics are ready, before the user script runs.
    /// Register domain plugins here.
    fn on_init(&mut self, _ctx: &mut AppContext) {}

    /// Called after the user script has loaded and the window is shown.
    fn on_ready(&mut self, _ctx: &mut AppContext) {}

    /// Called when a custom event is posted via [`AppProxy::send_event`].
    fn on_user_event(&mut self, _event: E, _ctx: &mut AppContext) {}

    /// Called each event-loop idle turn; optionally returns the next wake delay.
    fn on_idle(&mut self, _ctx: &mut AppContext) -> Option<Duration> {
        None
    }

    fn on_key_event(
        &mut self,
        _target: EventTarget,
        _input: &KeyInput,
        _ctx: &mut AppContext,
    ) -> EventAction {
        EventAction::Propagate
    }

    fn on_pointer_event(
        &mut self,
        _target: EventTarget,
        _event: &PointerEvent,
        _ctx: &mut AppContext,
    ) -> EventAction {
        EventAction::Propagate
    }

    fn on_wheel_event(
        &mut self,
        _target: EventTarget,
        _delta_x: f64,
        _delta_y: f64,
        _mode: WheelEventDeltaMode,
        _ctx: &mut AppContext,
    ) -> EventAction {
        EventAction::Propagate
    }

    fn on_window_state_changed(&mut self, _state: WindowState, _ctx: &mut AppContext) {}

    fn on_close_requested(&mut self, _ctx: &mut AppContext) -> CloseAction {
        CloseAction::Allow
    }

    /// Called during shutdown before dropping `QuickVM` and `Core`.
    fn on_shutdown(&mut self, _ctx: &mut AppContext) {}
}

/// Default empty handler for applications that need no custom Rust callbacks.
pub struct EmptyHandler;

impl AppHandler<()> for EmptyHandler {}
