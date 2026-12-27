//! Conversion from `winit` window and input events into `moyu_core` vocabulary.

use moyu_core::core::{
    ImeEvent, KeyInput, KeyboardModifiers, PointerButton, TouchPhase, WindowSystemEvent,
};
use moyu_core::events::{KeyboardEventKind, KeyboardLocation, WheelEventDeltaMode};
use moyu_pal::sync::Mutex;
use winit::event::{
    ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase as WinitTouchPhase,
    WindowEvent,
};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

/// Convert a `winit` window event into a [`WindowSystemEvent`].
///
/// Returns `None` for events the engine does not consume, including synthetic
/// keyboard input and runtime-specific events.
pub fn convert_window_event(
    event: &WindowEvent,
    window: &Window,
    modifiers: &Mutex<KeyboardModifiers>,
) -> Option<WindowSystemEvent> {
    match event {
        WindowEvent::CursorMoved { position, .. } => Some(WindowSystemEvent::CursorMoved {
            physical_x: position.x,
            physical_y: position.y,
        }),
        WindowEvent::CursorLeft { .. } => Some(WindowSystemEvent::CursorLeft),
        WindowEvent::MouseInput { button, state, .. } => {
            from_winit_button(*button).map(|button| WindowSystemEvent::PointerButton {
                button,
                pressed: *state == ElementState::Pressed,
            })
        }
        WindowEvent::MouseWheel { delta, .. } => {
            let (delta_x, delta_y, mode) = match delta {
                MouseScrollDelta::LineDelta(x, y) => {
                    (*x as f64, *y as f64, WheelEventDeltaMode::Line)
                }
                MouseScrollDelta::PixelDelta(position) => {
                    (position.x, position.y, WheelEventDeltaMode::Pixel)
                }
            };

            Some(WindowSystemEvent::Wheel {
                delta_x,
                delta_y,
                mode,
            })
        }
        WindowEvent::Touch(touch) => Some(WindowSystemEvent::Touch {
            identifier: touch.id as u32,
            phase: match touch.phase {
                WinitTouchPhase::Started => TouchPhase::Start,
                WinitTouchPhase::Moved => TouchPhase::Move,
                WinitTouchPhase::Ended => TouchPhase::End,
                WinitTouchPhase::Cancelled => TouchPhase::Cancel,
            },
            physical_x: touch.location.x,
            physical_y: touch.location.y,
        }),
        WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } => {
            if *is_synthetic {
                return None;
            }

            // The Android back gesture reports as a keyboard key; treat it as a close request.
            #[cfg(android)]
            if event.state.is_pressed()
                && matches!(&event.logical_key, Key::Named(NamedKey::BrowserBack))
            {
                return Some(WindowSystemEvent::CloseRequested);
            }

            Some(WindowSystemEvent::Key {
                input: key_input_from_winit(event, *modifiers.lock()),
            })
        }
        WindowEvent::ModifiersChanged(next_modifiers) => {
            let snapshot = keyboard_modifiers_from_winit(&next_modifiers.state());
            *modifiers.lock() = snapshot;
            Some(WindowSystemEvent::ModifiersChanged {
                modifiers: snapshot,
            })
        }
        WindowEvent::Ime(ime) => match ime {
            winit::event::Ime::Preedit(text, cursor) => Some(WindowSystemEvent::ImePreedit {
                text: text.clone(),
                cursor: *cursor,
            }),
            _ => Some(WindowSystemEvent::Ime {
                event: ime_event_from_winit(ime),
            }),
        },
        WindowEvent::Focused(focused) => Some(WindowSystemEvent::Focused(*focused)),
        WindowEvent::Resized(physical_size) => Some(WindowSystemEvent::Resized {
            physical_width: physical_size.width,
            physical_height: physical_size.height,
            scale_factor: window.scale_factor(),
        }),
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            Some(WindowSystemEvent::ScaleFactorChanged {
                scale_factor: *scale_factor,
            })
        }
        WindowEvent::ThemeChanged(theme) => Some(WindowSystemEvent::ThemeChanged(
            crate::window::from_winit_theme(*theme),
        )),
        WindowEvent::CloseRequested => Some(WindowSystemEvent::CloseRequested),
        WindowEvent::RedrawRequested => Some(WindowSystemEvent::Frame),
        _ => None,
    }
}

/// Convert a `winit` IME event into [`ImeEvent`].
///
/// The preedit cursor position reported by `winit` is ignored; the candidate
/// window is placed from the editable's caret rectangle instead.
pub fn ime_event_from_winit(ime: &winit::event::Ime) -> ImeEvent {
    match ime {
        winit::event::Ime::Enabled => ImeEvent::Enabled,
        winit::event::Ime::Disabled => ImeEvent::Disabled,
        winit::event::Ime::Preedit(text, _) => ImeEvent::Preedit(text.clone()),
        winit::event::Ime::Commit(text) => ImeEvent::Commit(text.clone()),
    }
}

/// Convert `winit` modifier state into [`KeyboardModifiers`].
pub fn keyboard_modifiers_from_winit(state: &ModifiersState) -> KeyboardModifiers {
    KeyboardModifiers {
        ctrl: state.control_key(),
        shift: state.shift_key(),
        alt: state.alt_key(),
        meta: state.super_key(),
    }
}

/// Convert a `winit` key event into [`KeyInput`].
///
/// `key` preserves JavaScript key naming (a named key's debug name or the
/// character itself) and `code` preserves the physical key name. `text` is
/// attached only for keys that produce text input.
pub fn key_input_from_winit(event: &KeyEvent, modifiers: KeyboardModifiers) -> KeyInput {
    let kind = if event.state.is_pressed() {
        KeyboardEventKind::KeyDown
    } else {
        KeyboardEventKind::KeyUp
    };

    let location = match event.location {
        winit::keyboard::KeyLocation::Standard => KeyboardLocation::Standard,
        winit::keyboard::KeyLocation::Left => KeyboardLocation::Left,
        winit::keyboard::KeyLocation::Right => KeyboardLocation::Right,
        winit::keyboard::KeyLocation::Numpad => KeyboardLocation::Numpad,
    };

    let key = match event.logical_key.clone() {
        Key::Named(NamedKey::Space) => " ".to_string(),
        Key::Named(named_key) => format!("{:?}", named_key),
        Key::Character(c) => c.to_string(),
        Key::Unidentified(native_key) => {
            log::warn!("Unidentified key {:?} is not supported", native_key);
            "Unidentified".to_string()
        }
        Key::Dead(_) => {
            log::warn!("Dead key is not supported");
            String::new()
        }
    };

    let code = match event.physical_key {
        winit::keyboard::PhysicalKey::Code(key_code) => format!("{:?}", key_code),
        winit::keyboard::PhysicalKey::Unidentified(native_key_code) => {
            log::warn!(
                "Unidentified key code {:?} is not supported",
                native_key_code
            );
            "Unidentified".to_string()
        }
    };

    let text = match &event.logical_key {
        Key::Character(_) => event.text.as_ref().map(|text| text.to_string()),
        Key::Named(NamedKey::Space) => Some(" ".to_string()),
        _ => None,
    };

    KeyInput {
        kind,
        key,
        code,
        location,
        repeat: event.repeat,
        modifiers,
        text,
    }
}

/// Map a `winit` mouse button to the engine's DOM-aligned vocabulary.
pub fn from_winit_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Left),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Right => Some(PointerButton::Right),
        MouseButton::Back => Some(PointerButton::Back),
        MouseButton::Forward => Some(PointerButton::Forward),
        MouseButton::Other(_) => None,
    }
}
