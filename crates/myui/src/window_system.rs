//! `MyuiWindowSystem`: single-window and desktop dual-window (`NativeBackdrop`)
//! composition, Win11 DWM chrome, frameless resize, clipboard, and cursor stack.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use moyu_core::base::{CursorImage, MoyuCursor};
use moyu_core::core::{
    KeyboardModifiers, SurfaceMetrics, WindowSystem, WindowSystemEvent, WindowSystemResult,
};
use moyu_core::events::SystemTheme;
use moyu_pal::clipboard::PlatformClipboard;
use moyu_pal::config::{WindowState, get_engine_config};
use moyu_pal::sync::Mutex;
use moyu_winit::CustomCursorCache;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(desktop)]
use winit::dpi::LogicalSize;
#[cfg(native)]
use winit::dpi::PhysicalSize;
use winit::dpi::Size;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
#[cfg(desktop)]
use winit::window::ResizeDirection;
use winit::window::{CursorIcon, Fullscreen, Window};

use crate::config::WindowConfig;
#[cfg(desktop)]
use crate::config::WindowMode;
use crate::platform_win32;

/// Create the primary window and, for [`WindowMode::NativeBackdrop`] on desktop,
/// the borderless transparent owned overlay window.
pub(crate) fn create_windows(
    event_loop: &ActiveEventLoop,
    config: &WindowConfig,
) -> anyhow::Result<(Arc<Window>, Option<Arc<Window>>)> {
    let env = get_engine_config();
    let initial_size = config
        .initial_size
        .unwrap_or_else(|| env.initial_surface_size.as_tuple());
    let title = config.title.as_deref().unwrap_or(&env.window_title);
    let resizable = config.resizable.unwrap_or(env.window_resizable);
    let transparent = config.transparent.unwrap_or(env.window_transparent);

    let mut host_attrs = Window::default_attributes()
        .with_inner_size(Size::Logical(initial_size.into()))
        .with_resizable(resizable)
        .with_decorations(config.decorations)
        .with_transparent(transparent)
        .with_visible(false)
        .with_active(true)
        .with_title(title);

    #[cfg(native)]
    if let Some((min_w, min_h)) = config.min_size {
        host_attrs = host_attrs.with_min_inner_size(PhysicalSize::new(min_w, min_h));
    }

    match env.window_state {
        WindowState::Maximized => {
            host_attrs = host_attrs.with_maximized(true);
        }
        WindowState::Minimized => {
            log::warn!("You should not start with a minimized window.");
        }
        WindowState::Fullscreen => {
            host_attrs = host_attrs
                .with_fullscreen(Some(Fullscreen::Borderless(event_loop.primary_monitor())));
        }
        WindowState::Idle => {}
    }

    let host_window = Arc::new(
        event_loop
            .create_window(host_attrs)
            .context("failed to create window")?,
    );

    #[cfg(web)]
    {
        use winit::platform::web::WindowExtWebSys;

        let element_id = config.web_mount_element_id.as_str();
        let host = web_sys::window()
            .and_then(|win| win.document())
            .and_then(|document| document.get_element_by_id(element_id))
            .with_context(|| format!("couldn't find mount element: {element_id}"))?;

        let canvas = host_window
            .canvas()
            .context("failed to get canvas from winit window")?;
        let style = canvas.style();
        let _ = style.set_property("display", "block");
        let _ = style.set_property("width", "100%");
        let _ = style.set_property("height", "100%");

        host.append_child(&web_sys::Element::from(canvas))
            .map_err(|err| anyhow::anyhow!("couldn't append canvas to mount element: {err:?}"))?;

        return Ok((host_window, None));
    }

    #[cfg(desktop)]
    if config.mode == WindowMode::NativeBackdrop {
        let mut overlay_attrs = Window::default_attributes()
            .with_inner_size(Size::Physical(host_window.inner_size()))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(false)
            .with_title(&config.overlay_title);

        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            if let Some(hwnd) = platform_win32::extract_native_wid(&host_window) {
                overlay_attrs = overlay_attrs
                    .with_owner_window(hwnd as isize)
                    .with_skip_taskbar(true);
            }
        }

        let overlay_window = Arc::new(
            event_loop
                .create_window(overlay_attrs)
                .context("failed to create transparent overlay window")?,
        );

        let rounded = !config.decorations && config.win11_rounded_corners;
        if rounded {
            platform_win32::apply_win11_window_corners(&host_window, true);
            platform_win32::apply_win11_window_corners(&overlay_window, true);
        }
        platform_win32::apply_win11_overlay_transparency(&host_window);
        platform_win32::apply_win11_overlay_transparency(&overlay_window);

        return Ok((host_window, Some(overlay_window)));
    }

    #[cfg(not(web))]
    {
        if !config.decorations && config.win11_rounded_corners {
            platform_win32::apply_win11_window_corners(&host_window, true);
        }
        if transparent {
            platform_win32::apply_win11_overlay_transparency(&host_window);
        }
        Ok((host_window, None))
    }
}

/// Moyu [`WindowSystem`] implementation supporting both single-window and
/// desktop `NativeBackdrop` dual-window modes.
pub(crate) struct MyuiWindowSystem {
    host_window: Arc<Window>,
    overlay_window: Option<Arc<Window>>,
    config: WindowConfig,
    request_quit_cb: Arc<dyn Fn() + Send + Sync>,
    modifiers: Mutex<KeyboardModifiers>,
    cursors: CustomCursorCache,
    clipboard: PlatformClipboard,
    overlay_visible: AtomicBool,
    #[cfg(desktop)]
    resize_cursor: Mutex<Option<CursorIcon>>,
}

impl MyuiWindowSystem {
    pub(crate) fn new(
        host_window: Arc<Window>,
        overlay_window: Option<Arc<Window>>,
        config: WindowConfig,
        request_quit_cb: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            host_window,
            overlay_window,
            config,
            request_quit_cb,
            modifiers: Mutex::new(KeyboardModifiers::default()),
            cursors: CustomCursorCache::new(),
            clipboard: PlatformClipboard::new(),
            overlay_visible: AtomicBool::new(false),
            #[cfg(desktop)]
            resize_cursor: Mutex::new(None),
        }
    }

    /// The window hosting the Moyu `wgpu` UI surface.
    pub(crate) fn ui_window(&self) -> &Arc<Window> {
        self.overlay_window.as_ref().unwrap_or(&self.host_window)
    }

    pub(crate) fn host_window(&self) -> &Arc<Window> {
        &self.host_window
    }

    pub(crate) fn is_dual_window(&self) -> bool {
        self.overlay_window.is_some()
    }

    /// Raw platform handle of the backdrop/host window (for embedding `libmpv`, WebView, etc.).
    pub(crate) fn backdrop_window_handle(&self) -> Option<RawWindowHandle> {
        self.host_window.window_handle().ok().map(|h| h.as_raw())
    }

    /// Platform window identifier (`HWND`, Xlib, Xcb) of the backdrop/host window.
    pub(crate) fn backdrop_native_wid(&self) -> Option<i64> {
        platform_win32::extract_native_wid(&self.host_window)
    }

    pub(crate) fn is_overlay_visible(&self) -> bool {
        self.overlay_visible.load(Ordering::Relaxed)
    }

    pub(crate) fn set_overlay_visible(&self, visible: bool) {
        self.overlay_visible.store(visible, Ordering::Relaxed);
        if let Some(overlay) = &self.overlay_window {
            if visible {
                self.sync_overlay_to_host();
            }
            overlay.set_visible(visible);
            if visible {
                overlay.focus_window();
                overlay.request_redraw();
            }
        } else {
            self.host_window.set_visible(visible);
            if visible {
                self.host_window.request_redraw();
            }
        }
    }

    pub(crate) fn show_all(&self) {
        self.host_window.set_visible(true);
        if self.is_dual_window() {
            self.sync_overlay_to_host();
        }
        self.set_overlay_visible(true);
    }

    pub(crate) fn hide_all(&self) {
        self.overlay_visible.store(false, Ordering::Relaxed);
        if let Some(overlay) = &self.overlay_window {
            overlay.set_visible(false);
        }
        self.host_window.set_visible(false);
    }

    /// Align the transparent overlay window strictly to the host window's client area.
    /// Skips updates while minimized so Windows' off-screen `(-32000, -32000)` coordinates
    /// never displace the overlay.
    pub(crate) fn sync_overlay_to_host(&self) {
        let Some(overlay) = &self.overlay_window else {
            return;
        };
        if self.host_window.is_minimized() == Some(true) {
            return;
        }
        let size = self.host_window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if platform_win32::sync_overlay_pos(&self.host_window, overlay) {
            return;
        }
        let _ = overlay.request_inner_size(size);
        if let Ok(pos) = self.host_window.inner_position() {
            overlay.set_outer_position(pos);
        }
    }

    /// Re-apply Win11 DWM rounded corners and Vulkan overlay transparency after state transitions.
    pub(crate) fn sync_window_visuals(&self) {
        if self.host_window.is_minimized() == Some(true) {
            return;
        }
        let size = self.host_window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let rounded = !self.config.decorations
            && self.config.win11_rounded_corners
            && self.host_window.fullscreen().is_none()
            && !self.host_window.is_maximized();
        let transparent = self.config.transparent.unwrap_or(false) || self.is_dual_window();

        if !self.config.decorations && self.config.win11_rounded_corners {
            platform_win32::apply_win11_window_corners(&self.host_window, rounded);
            if let Some(overlay) = &self.overlay_window {
                platform_win32::apply_win11_window_corners(overlay, rounded);
            }
        }
        if transparent {
            platform_win32::apply_win11_overlay_transparency(&self.host_window);
            if let Some(overlay) = &self.overlay_window {
                platform_win32::apply_win11_overlay_transparency(overlay);
            }
        }
    }

    pub(crate) fn is_fullscreen(&self) -> bool {
        self.host_window.fullscreen().is_some()
    }

    pub(crate) fn set_fullscreen(&self, fullscreen: bool) -> bool {
        if fullscreen {
            self.host_window
                .set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else {
            self.host_window.set_fullscreen(None);
        }
        #[cfg(desktop)]
        self.set_resize_cursor(None);
        self.sync_window_visuals();
        self.sync_overlay_to_host();
        self.is_fullscreen()
    }

    pub(crate) fn set_cursors_visible(&self, visible: bool) {
        self.host_window.set_cursor_visible(visible);
        if let Some(overlay) = &self.overlay_window {
            overlay.set_cursor_visible(visible);
        }
    }

    #[cfg(desktop)]
    pub(crate) fn hit_resize_direction(
        &self,
        physical_x: f64,
        physical_y: f64,
    ) -> Option<ResizeDirection> {
        if self.config.decorations
            || self.config.resize_border_width <= 0.0
            || self.host_window.fullscreen().is_some()
            || self.host_window.is_maximized()
        {
            return None;
        }
        let ui_window = self.ui_window();
        let size = ui_window.inner_size();
        let w = size.width as f64;
        let h = size.height as f64;
        let edge = (self.config.resize_border_width * ui_window.scale_factor())
            .max(self.config.resize_border_width);
        let left = physical_x < edge;
        let right = physical_x >= w - edge;
        let top = physical_y < edge;
        let bottom = physical_y >= h - edge;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        }
    }

    #[cfg(desktop)]
    pub(crate) fn start_resize(&self, dir: ResizeDirection) {
        let _ = self.host_window.drag_resize_window(dir);
    }

    #[cfg(desktop)]
    pub(crate) fn cursor_for_resize(dir: ResizeDirection) -> CursorIcon {
        match dir {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
        }
    }

    #[cfg(desktop)]
    pub(crate) fn set_resize_cursor(&self, cursor: Option<CursorIcon>) {
        let mut guard = self.resize_cursor.lock();
        if *guard == cursor {
            return;
        }
        *guard = cursor;
        drop(guard);
        self.apply_effective_cursor();
    }

    fn apply_effective_cursor(&self) {
        #[cfg(desktop)]
        if let Some(icon) = *self.resize_cursor.lock() {
            let ui_window = self.ui_window();
            ui_window.set_cursor(icon);
            ui_window.set_cursor_visible(true);
            return;
        }
        if self.is_dual_window() {
            self.host_window.set_cursor(CursorIcon::Default);
        }
        self.cursors
            .apply(self.ui_window(), &self.cursors.last_cursor());
    }

    pub(crate) fn prepare_cursors(&self, event_loop: &ActiveEventLoop) {
        if self.cursors.prepare(event_loop) {
            self.apply_effective_cursor();
        }
    }

    pub(crate) fn modifiers(&self) -> KeyboardModifiers {
        *self.modifiers.lock()
    }

    pub(crate) fn convert_window_event(&self, event: &WindowEvent) -> Option<WindowSystemEvent> {
        moyu_winit::convert_window_event(event, self.ui_window(), &self.modifiers)
    }
}

impl WindowSystem for MyuiWindowSystem {
    fn surface_metrics(&self) -> SurfaceMetrics {
        moyu_winit::surface_metrics(self.ui_window())
    }

    fn window_position(&self) -> (i32, i32) {
        moyu_winit::window_position(&self.host_window)
    }

    fn window_state(&self) -> WindowState {
        moyu_winit::window_state(&self.host_window)
    }

    fn has_focus(&self) -> bool {
        self.host_window.has_focus()
            || self
                .overlay_window
                .as_ref()
                .is_some_and(|overlay| overlay.has_focus())
    }

    fn system_theme(&self) -> Option<SystemTheme> {
        moyu_winit::window_theme(&self.host_window)
    }

    fn system_accent_color(&self) -> Option<String> {
        moyu_pal::appearance::read_system_accent_color()
    }

    fn request_redraw(&self) {
        if self.is_overlay_visible() {
            self.ui_window().request_redraw();
        }
    }

    fn request_quit(&self) {
        (self.request_quit_cb)();
    }

    fn set_title(&self, title: &str) -> WindowSystemResult<()> {
        self.host_window.set_title(title);
        Ok(())
    }

    fn set_window_state(&self, state: WindowState) -> WindowSystemResult<()> {
        moyu_winit::set_window_state(&self.host_window, state)?;
        #[cfg(desktop)]
        self.set_resize_cursor(None);
        if !matches!(state, WindowState::Minimized) {
            self.sync_window_visuals();
            self.sync_overlay_to_host();
        }
        Ok(())
    }

    fn request_window_size(
        &self,
        logical_width: f64,
        logical_height: f64,
    ) -> WindowSystemResult<()> {
        #[cfg(desktop)]
        if self.is_dual_window() {
            if logical_width > 0.0 && logical_height > 0.0 {
                let size = Size::Logical(LogicalSize::new(logical_width, logical_height));
                let _ = self.host_window.request_inner_size(size);
                self.sync_overlay_to_host();
            }
            return Ok(());
        }
        moyu_winit::request_window_size(&self.host_window, logical_width, logical_height)?;
        self.sync_overlay_to_host();
        Ok(())
    }

    fn move_to_center(&self) -> WindowSystemResult<()> {
        moyu_winit::move_to_center(&self.host_window)?;
        self.sync_overlay_to_host();
        Ok(())
    }

    fn start_drag_window(&self) -> WindowSystemResult<()> {
        moyu_winit::start_drag_window(&self.host_window)
    }

    fn focus_window(&self) {
        self.host_window.focus_window();
    }

    fn set_custom_cursors(&self, cursors: HashMap<CursorIcon, Arc<CursorImage>>) {
        self.cursors.set_custom_cursors(cursors);
    }

    fn set_cursor(&self, cursor: MoyuCursor) {
        self.cursors.set_cursor(self.ui_window(), cursor);
        #[cfg(desktop)]
        if self.resize_cursor.lock().is_some() {
            self.apply_effective_cursor();
        }
    }

    fn set_ime_allowed(&self, allowed: bool) -> WindowSystemResult<()> {
        self.ui_window().set_ime_allowed(allowed);
        Ok(())
    }

    fn set_ime_cursor_area(
        &self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> WindowSystemResult<()> {
        moyu_winit::set_ime_cursor_area(self.ui_window(), x, y, width, height)
    }

    fn read_clipboard_text(&self) -> WindowSystemResult<Option<String>> {
        self.clipboard.read_text().map_err(Into::into)
    }

    fn write_clipboard_text(&self, text: &str) -> WindowSystemResult<()> {
        self.clipboard.write_text(text).map_err(Into::into)
    }

    fn pre_present_notify(&self) {
        self.ui_window().pre_present_notify();
    }

    fn create_surface(
        &self,
        instance: &wgpu::Instance,
    ) -> WindowSystemResult<wgpu::Surface<'static>> {
        moyu_winit::create_surface(self.ui_window(), instance)
    }
}
