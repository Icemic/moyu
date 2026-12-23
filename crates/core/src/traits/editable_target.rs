use crate::base::Rect;
use crate::core::{ImeEvent, KeyInput, KeyboardModifiers, PointerButton};

use super::Node;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditablePointerKind {
    Press,
    Move,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditablePointerSource {
    Pointer,
    TouchCompatibility,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditablePointerEvent {
    pub kind: EditablePointerKind,
    /// Pointer position in node-local logical coordinates.
    pub x: f32,
    pub y: f32,
    pub button: PointerButton,
    pub modifiers: KeyboardModifiers,
    pub click_count: u8,
    pub source: EditablePointerSource,
}

pub trait EditableTarget: Node {
    fn is_disabled(&self) -> bool;
    fn is_read_only(&self) -> bool;
    fn did_focus(&mut self);
    fn did_blur(&mut self);
    fn handle_keyboard_input(&mut self, input: &KeyInput);
    fn handle_ime(&mut self, event: &ImeEvent);
    fn settle_pending_clear(&mut self);
    fn cancel_composition(&mut self);
    fn ime_cursor_rect(&self) -> Option<Rect>;

    /// Handles an editing pointer gesture. Returns whether the node took over
    /// the pointer sequence (enabling drag delivery outside the node bounds).
    fn handle_pointer_event(&mut self, _event: &EditablePointerEvent) -> bool {
        false
    }

    /// Handles a preedit update carrying the platform's preedit cursor range.
    /// The default forwards to the legacy event so older editable nodes keep working.
    fn handle_ime_preedit(&mut self, text: &str, _cursor: Option<(usize, usize)>) {
        self.handle_ime(&ImeEvent::Preedit(text.to_owned()));
    }

    /// Returns the currently selected text to copy, or `None` if copying is
    /// disallowed or the selection is empty.
    fn copy_selection(&self) -> Option<String> {
        None
    }

    /// Cuts the currently selected text and returns it, or `None` if cutting is
    /// disallowed or the selection is empty.
    fn cut_selection(&mut self) -> Option<String> {
        None
    }

    /// Inserts pasted plain text at the current selection.
    fn paste_text(&mut self, _text: &str) {}
}
