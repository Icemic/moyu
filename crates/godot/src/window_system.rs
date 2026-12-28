//! The window system the engine sees when it runs inside Godot.
//!
//! Godot owns the window, the input and the display, so this implementation offers no
//! surface: the engine renders into a texture instead (see `output`), and Godot's frames
//! drive the engine through `WindowSystemEvent::Frame`.
//!
//! The engine calls into the window system from its own threads as well as the main one —
//! `request_quit` comes from the plugin layer, `set_title` from the frame meter — while
//! Godot's window API may only be called on the main thread. Everything that needs Godot
//! is therefore queued and applied by the engine node during its frame
//! ([`GodotWindowSystem::take_commands`]). The node keeps thread-safe snapshots of
//! the surface size, focus and system theme for synchronous queries.

use std::sync::atomic::{AtomicBool, Ordering};

use moyu_core::base::MoyuCursor;
use moyu_core::core::{SurfaceMetrics, WindowSystem, WindowSystemError, WindowSystemResult};
use moyu_core::events::SystemTheme;
use moyu_pal::clipboard::PlatformClipboard;
use moyu_pal::config::WindowState;
use moyu_pal::sync::Mutex;

/// Something the engine asked the window to do.
pub enum WindowCommand {
    SetTitle(String),
    StartDragWindow,
    SetCursor(MoyuCursor),
    SetImeAllowed(bool),
    SetImeCursorArea {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// The project asked to quit; the scene decides what that means for the process.
    RequestQuit,
}

pub struct GodotWindowSystem {
    metrics: Mutex<SurfaceMetrics>,
    focused: AtomicBool,
    theme: Mutex<Option<SystemTheme>>,
    clipboard: PlatformClipboard,
    commands: Mutex<Vec<WindowCommand>>,
}

impl GodotWindowSystem {
    pub fn new(size: (u32, u32), scale_factor: f64, theme: Option<SystemTheme>) -> Self {
        Self {
            metrics: Mutex::new(SurfaceMetrics {
                physical_width: size.0,
                physical_height: size.1,
                scale_factor,
            }),
            focused: AtomicBool::new(false),
            theme: Mutex::new(theme),
            clipboard: PlatformClipboard::new(),
            commands: Mutex::new(Vec::new()),
        }
    }

    /// Report the size the engine renders at, in physical pixels, and the ratio the
    /// logical size is measured with.
    pub fn set_size(&self, size: (u32, u32), scale_factor: f64) {
        let mut metrics = self.metrics.lock();
        metrics.physical_width = size.0;
        metrics.physical_height = size.1;
        metrics.scale_factor = scale_factor;
    }

    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Relaxed);
    }

    pub fn set_theme(&self, theme: Option<SystemTheme>) {
        *self.theme.lock() = theme;
    }

    /// Take the commands queued since the last call, for the node to apply.
    pub fn take_commands(&self) -> Vec<WindowCommand> {
        std::mem::take(&mut *self.commands.lock())
    }

    fn push(&self, command: WindowCommand) {
        self.commands.lock().push(command);
    }
}

impl WindowSystem for GodotWindowSystem {
    fn surface_metrics(&self) -> SurfaceMetrics {
        *self.metrics.lock()
    }

    fn window_position(&self) -> (i32, i32) {
        (0, 0)
    }

    fn window_state(&self) -> WindowState {
        WindowState::Idle
    }

    fn has_focus(&self) -> bool {
        self.focused.load(Ordering::Relaxed)
    }

    fn system_theme(&self) -> Option<SystemTheme> {
        *self.theme.lock()
    }

    fn system_accent_color(&self) -> Option<String> {
        moyu_pal::appearance::read_system_accent_color()
    }

    fn request_redraw(&self) {
        // Frames come from Godot's own loop; there is nothing to request.
    }

    fn request_quit(&self) {
        self.push(WindowCommand::RequestQuit);
    }

    fn set_title(&self, title: &str) -> WindowSystemResult<()> {
        self.push(WindowCommand::SetTitle(title.to_owned()));
        Ok(())
    }

    fn set_window_state(&self, _state: WindowState) -> WindowSystemResult<()> {
        Err(WindowSystemError::Unsupported)
    }

    fn request_window_size(
        &self,
        _logical_width: f64,
        _logical_height: f64,
    ) -> WindowSystemResult<()> {
        Err(WindowSystemError::Unsupported)
    }

    fn move_to_center(&self) -> WindowSystemResult<()> {
        Err(WindowSystemError::Unsupported)
    }

    fn start_drag_window(&self) -> WindowSystemResult<()> {
        self.push(WindowCommand::StartDragWindow);
        Ok(())
    }

    fn focus_window(&self) {}

    fn set_cursor(&self, cursor: MoyuCursor) {
        self.push(WindowCommand::SetCursor(cursor));
    }

    fn set_ime_allowed(&self, allowed: bool) -> WindowSystemResult<()> {
        self.push(WindowCommand::SetImeAllowed(allowed));
        Ok(())
    }

    fn set_ime_cursor_area(
        &self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> WindowSystemResult<()> {
        self.push(WindowCommand::SetImeCursorArea {
            x,
            y,
            width,
            height,
        });
        Ok(())
    }

    fn read_clipboard_text(&self) -> WindowSystemResult<Option<String>> {
        self.clipboard.read_text().map_err(Into::into)
    }

    fn write_clipboard_text(&self, text: &str) -> WindowSystemResult<()> {
        self.clipboard.write_text(text).map_err(Into::into)
    }

    fn pre_present_notify(&self) {}

    fn create_surface(
        &self,
        _instance: &wgpu::Instance,
    ) -> WindowSystemResult<wgpu::Surface<'static>> {
        // Godot owns the display; the engine renders into a texture instead.
        Err(WindowSystemError::Unsupported)
    }

    fn set_custom_cursors(
        &self,
        _cursors: std::collections::HashMap<
            moyu_core::base::CursorIcon,
            std::sync::Arc<moyu_core::base::CursorImage>,
        >,
    ) {
        // Keep Godot's native cursor shapes until the host supports custom images.
    }
}
