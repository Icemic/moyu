//! Shared, protocol-invariant `winit` helpers reused by parallel Moyu hosts
//! (`moyu` and `myui`). Window creation policies, event-loop handlers, and
//! platform chrome belong in the respective host crates.

pub mod cursor;
pub mod events;
pub mod window;

pub use cursor::CustomCursorCache;
pub use events::{
    convert_window_event, from_winit_button, ime_event_from_winit, key_input_from_winit,
    keyboard_modifiers_from_winit,
};
#[cfg(native)]
pub use window::monitor_frame_interval;
pub use window::{
    create_surface, from_winit_theme, move_to_center, request_window_size, set_ime_cursor_area,
    set_window_state, start_drag_window, surface_metrics, window_position, window_state,
    window_theme,
};
