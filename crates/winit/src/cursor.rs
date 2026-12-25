//! Custom platform cursor caching and application helpers for `winit` hosts.

use std::collections::HashMap;
use std::sync::Arc;

use moyu_core::base::{CursorImage, MoyuCursor};
use moyu_pal::sync::Mutex;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorIcon, CustomCursor, Window};

/// Holds pending custom cursor RGBA images until an [`ActiveEventLoop`] can
/// convert them into platform [`CustomCursor`] handles, and applies the active
/// [`MoyuCursor`] with `CursorIcon::Default` fallback.
pub struct CustomCursorCache {
    pending: Mutex<Option<HashMap<CursorIcon, Arc<CursorImage>>>>,
    cursors: Mutex<HashMap<CursorIcon, CustomCursor>>,
    last_cursor: Mutex<MoyuCursor>,
}

impl CustomCursorCache {
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(None),
            cursors: Mutex::new(HashMap::new()),
            last_cursor: Mutex::new(MoyuCursor::default()),
        }
    }

    /// Queue a replacement set of custom cursor images to be installed on the
    /// next event-loop callback.
    pub fn set_custom_cursors(&self, cursors: HashMap<CursorIcon, Arc<CursorImage>>) {
        *self.pending.lock() = Some(cursors);
    }

    /// Convert any pending cursor images into platform cursors and drop the
    /// source pixel buffers. Returns `true` when a new cursor set was installed.
    pub fn prepare(&self, event_loop: &ActiveEventLoop) -> bool {
        let Some(images) = self.pending.lock().take() else {
            return false;
        };

        let mut cursors = HashMap::with_capacity(images.len());

        for (icon, image) in images {
            let source = CustomCursor::from_rgba(
                image.rgba.clone(),
                image.width,
                image.height,
                image.hotspot_x,
                image.hotspot_y,
            )
            .expect("the engine validated every from_rgba requirement");

            cursors.insert(icon, event_loop.create_custom_cursor(source));
        }

        log::info!("{} custom cursor(s) ready", cursors.len());
        *self.cursors.lock() = cursors;
        true
    }

    /// Return the last cursor state requested by the engine.
    pub fn last_cursor(&self) -> MoyuCursor {
        *self.last_cursor.lock()
    }

    /// Record and immediately apply a cursor state onto `window`.
    pub fn set_cursor(&self, window: &Window, cursor: MoyuCursor) {
        *self.last_cursor.lock() = cursor;
        self.apply(window, &cursor);
    }

    /// Apply `cursor` onto `window`, falling back to `default` custom cursor or
    /// the platform icon when no state-specific custom cursor is configured.
    pub fn apply(&self, window: &Window, cursor: &MoyuCursor) {
        let icon = match cursor {
            MoyuCursor::Hidden => return window.set_cursor_visible(false),
            MoyuCursor::Visible(icon) => *icon,
        };

        let cursors = self.cursors.lock();
        match cursors
            .get(&icon)
            .or_else(|| cursors.get(&CursorIcon::Default))
        {
            Some(custom) => window.set_cursor(custom.clone()),
            None => window.set_cursor(icon),
        }

        window.set_cursor_visible(true);
    }
}

impl Default for CustomCursorCache {
    fn default() -> Self {
        Self::new()
    }
}
