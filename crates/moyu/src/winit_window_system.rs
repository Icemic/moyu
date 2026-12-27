//! The default window system: winit's window, input method and surface capabilities
//! behind the engine's [`WindowSystem`] boundary.
//!
//! Everything winit-specific the engine needs lives here: the event loop and window
//! creation, the conversion of winit events into [`WindowSystemEvent`], and the
//! platform extras (Windows icon, Web canvas, Android activity). `moyu_core` and
//! `moyu_nodes` never see a winit type.

use std::collections::HashMap;
use std::sync::Arc;

use moyu_core::base::{CursorImage, MoyuCursor};
use moyu_core::core::{
    KeyboardModifiers, SurfaceMetrics, WindowSystem, WindowSystemEvent, WindowSystemResult,
};
use moyu_core::events::SystemTheme;
use moyu_pal::clipboard::PlatformClipboard;
use moyu_pal::config::{WindowState, get_engine_config};
use moyu_pal::sync::Mutex;
use moyu_winit::CustomCursorCache;
#[cfg(native)]
use winit::dpi::PhysicalSize;
use winit::dpi::Size;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Fullscreen, Window};

use crate::entry::ApplicationInitEvent;

/// Create the winit event loop the default runtime runs on.
#[allow(dead_code)]
pub fn create_eventloop(
    #[cfg(android)] app: winit::platform::android::activity::AndroidApp,
) -> EventLoop<ApplicationInitEvent> {
    log::info!("Creating event loop");
    let mut builder = EventLoop::with_user_event();
    #[cfg(android)]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(app);
    }
    let event_loop = builder.build().unwrap_or_else(|error| {
        moyu_pal::platform::show_fatal_error_and_exit(&format!(
            "Failed to create event loop: {error}"
        ))
    });
    log::info!("Event loop created");
    event_loop
}

/// Create the default runtime's window and apply the configured window options.
pub fn create_window(event_loop: &ActiveEventLoop, #[cfg(web)] element_id: &str) -> Arc<Window> {
    log::info!("Creating window");
    let env = get_engine_config();
    let mut builder = Window::default_attributes()
        .with_inner_size(Size::Logical(env.initial_surface_size.as_tuple().into()))
        .with_resizable(env.window_resizable)
        .with_visible(false)
        .with_active(true)
        .with_title(&env.window_title);

    // On the web the page owns the canvas size, so there is no minimum size to enforce there.
    #[cfg(native)]
    {
        builder = builder.with_min_inner_size(PhysicalSize::new(400, 300));
    }

    match env.window_state {
        moyu_pal::config::WindowState::Maximized => {
            builder = builder.with_maximized(true);
        }
        moyu_pal::config::WindowState::Minimized => {
            log::warn!("You should not start with a minimized window.");
        }
        moyu_pal::config::WindowState::Fullscreen => {
            builder =
                builder.with_fullscreen(Some(Fullscreen::Borderless(event_loop.primary_monitor())));
        }
        _ => {
            // idle
        }
    };

    let window = event_loop.create_window(builder).unwrap_or_else(|error| {
        moyu_pal::platform::show_fatal_error_and_exit(&format!("Failed to create window: {error}"))
    });
    log::info!("Window created");

    // web target only
    // add a canvas element to dom as 'window'
    #[cfg(web)]
    {
        use winit::platform::web::WindowExtWebSys;

        let host = web_sys::window()
            .and_then(|win| win.document())
            .and_then(|document| document.get_element_by_id(element_id))
            .unwrap_or_else(|| {
                panic!("couldn't find the element to mount the canvas: {element_id}")
            });

        let canvas = window
            .canvas()
            .expect("Failed to get canvas from winit window.");

        // The mount element plays the role of the window on the web: it owns the size and the
        // canvas fills it. winit observes the resulting canvas box and reports it as a resize,
        // so the surface follows without the engine measuring anything itself.
        // `display: block` keeps the canvas from adding a baseline gap to its parent.
        let style = canvas.style();
        let _ = style.set_property("display", "block");
        let _ = style.set_property("width", "100%");
        let _ = style.set_property("height", "100%");

        host.append_child(&web_sys::Element::from(canvas))
            .expect("couldn't append canvas to the mount element");
    }

    Arc::new(window)
}

/// The winit-backed window system used by the default `moyu` runtime.
pub struct WinitWindowSystem {
    window: Arc<Window>,
    event_proxy: EventLoopProxy<ApplicationInitEvent>,
    /// Modifier keys currently down. Kept here so a keyboard event carries a snapshot
    /// without asking the core.
    modifiers: Mutex<KeyboardModifiers>,
    cursors: CustomCursorCache,
    clipboard: PlatformClipboard,
}

impl WinitWindowSystem {
    pub fn new(window: Arc<Window>, event_proxy: EventLoopProxy<ApplicationInitEvent>) -> Self {
        Self {
            window,
            event_proxy,
            modifiers: Mutex::new(KeyboardModifiers::default()),
            cursors: CustomCursorCache::new(),
            clipboard: PlatformClipboard::new(),
        }
    }

    /// Turn pending cursor images into platform cursors and re-apply the active state.
    pub fn prepare_cursors(&self, event_loop: &ActiveEventLoop) {
        if self.cursors.prepare(event_loop) {
            self.cursors
                .apply(&self.window, &self.cursors.last_cursor());
        }
    }

    /// The native window, for the runtime's own needs.
    pub fn window(&self) -> &Arc<Window> {
        &self.window
    }

    /// Show or hide the window. Only the default runtime needs this.
    pub fn set_visible(&self, visible: bool) {
        self.window.set_visible(visible);
    }

    /// Convert a winit window event into the engine's window system event.
    pub fn convert_window_event(&self, event: &WindowEvent) -> Option<WindowSystemEvent> {
        moyu_winit::convert_window_event(event, &self.window, &self.modifiers)
    }
}

impl WindowSystem for WinitWindowSystem {
    fn surface_metrics(&self) -> SurfaceMetrics {
        moyu_winit::surface_metrics(&self.window)
    }

    fn window_position(&self) -> (i32, i32) {
        moyu_winit::window_position(&self.window)
    }

    fn window_state(&self) -> WindowState {
        moyu_winit::window_state(&self.window)
    }

    fn has_focus(&self) -> bool {
        self.window.has_focus()
    }

    fn system_theme(&self) -> Option<SystemTheme> {
        moyu_winit::window_theme(&self.window)
    }

    fn system_accent_color(&self) -> Option<String> {
        moyu_pal::appearance::read_system_accent_color()
    }

    fn request_redraw(&self) {
        self.window.request_redraw();
    }

    fn request_quit(&self) {
        if let Err(error) = self.event_proxy.send_event(ApplicationInitEvent::Quit) {
            log::warn!("failed to request quit: {error}");
        }
    }

    fn set_title(&self, title: &str) -> WindowSystemResult<()> {
        self.window.set_title(title);
        Ok(())
    }

    fn set_window_state(&self, state: WindowState) -> WindowSystemResult<()> {
        moyu_winit::set_window_state(&self.window, state)
    }

    fn request_window_size(
        &self,
        logical_width: f64,
        logical_height: f64,
    ) -> WindowSystemResult<()> {
        moyu_winit::request_window_size(&self.window, logical_width, logical_height)
    }

    fn move_to_center(&self) -> WindowSystemResult<()> {
        moyu_winit::move_to_center(&self.window)
    }

    fn start_drag_window(&self) -> WindowSystemResult<()> {
        moyu_winit::start_drag_window(&self.window)
    }

    fn focus_window(&self) {
        self.window.focus_window();
    }

    fn set_custom_cursors(&self, cursors: HashMap<CursorIcon, Arc<CursorImage>>) {
        self.cursors.set_custom_cursors(cursors);
    }

    fn set_cursor(&self, cursor: MoyuCursor) {
        self.cursors.set_cursor(&self.window, cursor);
    }

    fn set_ime_allowed(&self, allowed: bool) -> WindowSystemResult<()> {
        self.window.set_ime_allowed(allowed);
        Ok(())
    }

    fn set_ime_cursor_area(
        &self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> WindowSystemResult<()> {
        moyu_winit::set_ime_cursor_area(&self.window, x, y, width, height)
    }

    fn read_clipboard_text(&self) -> WindowSystemResult<Option<String>> {
        self.clipboard.read_text().map_err(Into::into)
    }

    fn write_clipboard_text(&self, text: &str) -> WindowSystemResult<()> {
        self.clipboard.write_text(text).map_err(Into::into)
    }

    fn pre_present_notify(&self) {
        self.window.pre_present_notify();
    }

    fn create_surface(
        &self,
        instance: &wgpu::Instance,
    ) -> WindowSystemResult<wgpu::Surface<'static>> {
        moyu_winit::create_surface(&self.window, instance)
    }
}
