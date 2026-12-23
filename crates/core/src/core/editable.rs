use std::sync::Arc;

use moyu_pal::sync::{Mutex, RwLock};

use crate::core::PointerButton;
use crate::events::KeyboardEventKind;
use crate::traits::{EditablePointerEvent, EditablePointerKind, EditablePointerSource};
use crate::utils::hit_test::get_local_logical_position;

use super::{ImeEvent, KeyInput, KeyboardModifiers, NodeLock, NodeMap, WindowSystem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImeState {
    Disabled,
    PendingEnable { target_id: u32 },
    Enabled { target_id: u32 },
}

#[derive(Debug, Clone, Copy)]
struct PointerCapture {
    pointer_id: i32,
    target_id: u32,
    button: PointerButton,
    click_count: u8,
}

struct EditableManagerState {
    active_target: Option<u32>,
    ime: ImeState,
    pointer_capture: Option<PointerCapture>,
    last_ime_rect: Option<(i32, i32, u32, u32)>,
}

pub struct EditableManager {
    window_system: Arc<dyn WindowSystem>,
    node_map: NodeMap,
    stage_transform: Arc<RwLock<(f32, f32, f32)>>,
    state: Mutex<EditableManagerState>,
}

impl EditableManager {
    pub(super) fn new(
        window_system: Arc<dyn WindowSystem>,
        node_map: NodeMap,
        stage_transform: Arc<RwLock<(f32, f32, f32)>>,
    ) -> Self {
        Self {
            window_system,
            node_map,
            stage_transform,
            state: Mutex::new(EditableManagerState {
                active_target: None,
                ime: ImeState::Disabled,
                pointer_capture: None,
                last_ime_rect: None,
            }),
        }
    }

    pub fn focus(&self, node_id: u32) -> bool {
        let Some(node) = self.resolve_focus_target(node_id) else {
            return false;
        };

        if self.active_target() == Some(node_id) {
            return true;
        }

        self.blur_active();

        node.write().as_editable_target_mut().unwrap().did_focus();
        self.state.lock().active_target = Some(node_id);
        true
    }

    pub fn blur(&self, node_id: u32) -> bool {
        if self.active_target() != Some(node_id) {
            return false;
        }
        self.blur_active()
    }

    /// Clears the active focus before notifying the node so callbacks observe the
    /// final manager state. A detached node is still considered successfully cleared.
    pub(super) fn blur_active(&self) -> bool {
        let (active, _) = {
            let mut state = self.state.lock();
            state.pointer_capture = None;
            state.last_ime_rect = None;
            (state.active_target.take(), state.ime)
        };
        let Some(node_id) = active else {
            return false;
        };
        let Some(node) = self.node_map.get(&node_id).map(|node| node.clone()) else {
            return true;
        };
        let mut node = node.write();
        if let Some(editable) = node.as_editable_target_mut() {
            editable.cancel_composition();
            editable.did_blur();
        }
        true
    }

    pub(super) fn handle_pointer_press(
        &self,
        target_id: u32,
        pointer_id: i32,
        button: PointerButton,
        click_count: u8,
        stage_x: f32,
        stage_y: f32,
        source: EditablePointerSource,
        modifiers: KeyboardModifiers,
    ) {
        if source == EditablePointerSource::TouchCompatibility {
            return;
        }
        let focused = self.focus(target_id);
        if !focused {
            self.blur_active();
            return;
        }

        let event = EditablePointerEvent {
            kind: EditablePointerKind::Press,
            x: 0.0,
            y: 0.0,
            button,
            modifiers,
            click_count,
            source,
        };
        if self.dispatch_pointer_event(target_id, stage_x, stage_y, event)
            && button == PointerButton::Left
        {
            self.state.lock().pointer_capture = Some(PointerCapture {
                pointer_id,
                target_id,
                button,
                click_count,
            });
        }
    }

    pub(super) fn handle_pointer_move(
        &self,
        pointer_id: i32,
        stage_x: f32,
        stage_y: f32,
        modifiers: KeyboardModifiers,
    ) {
        let Some(capture) = self
            .state
            .lock()
            .pointer_capture
            .filter(|capture| capture.pointer_id == pointer_id)
        else {
            return;
        };
        if self.resolve_focus_target(capture.target_id).is_none() {
            self.state.lock().pointer_capture = None;
            return;
        }
        let event = EditablePointerEvent {
            kind: EditablePointerKind::Move,
            x: 0.0,
            y: 0.0,
            button: capture.button,
            modifiers,
            click_count: capture.click_count,
            source: EditablePointerSource::Pointer,
        };
        self.dispatch_pointer_event(capture.target_id, stage_x, stage_y, event);
    }

    pub(super) fn handle_pointer_up(
        &self,
        pointer_id: i32,
        button: PointerButton,
        stage_x: f32,
        stage_y: f32,
        modifiers: KeyboardModifiers,
    ) {
        let capture = {
            let mut state = self.state.lock();
            match state.pointer_capture {
                Some(capture) if capture.pointer_id == pointer_id && capture.button == button => {
                    state.pointer_capture.take()
                }
                _ => None,
            }
        };
        let Some(capture) = capture else {
            return;
        };
        let event = EditablePointerEvent {
            kind: EditablePointerKind::Up,
            x: 0.0,
            y: 0.0,
            button: capture.button,
            modifiers,
            click_count: capture.click_count,
            source: EditablePointerSource::Pointer,
        };
        self.dispatch_pointer_event(capture.target_id, stage_x, stage_y, event);
    }

    pub(super) fn handle_pointer_cancel(
        &self,
        pointer_id: i32,
        stage_x: f32,
        stage_y: f32,
        modifiers: KeyboardModifiers,
    ) {
        let capture = {
            let mut state = self.state.lock();
            match state.pointer_capture {
                Some(capture) if capture.pointer_id == pointer_id => state.pointer_capture.take(),
                _ => None,
            }
        };
        let Some(capture) = capture else {
            return;
        };
        let event = EditablePointerEvent {
            kind: EditablePointerKind::Cancel,
            x: 0.0,
            y: 0.0,
            button: capture.button,
            modifiers,
            click_count: capture.click_count,
            source: EditablePointerSource::Pointer,
        };
        self.dispatch_pointer_event(capture.target_id, stage_x, stage_y, event);
    }

    fn dispatch_pointer_event(
        &self,
        target_id: u32,
        stage_x: f32,
        stage_y: f32,
        mut event: EditablePointerEvent,
    ) -> bool {
        let Some(node) = self.node_map.get(&target_id).map(|node| node.clone()) else {
            return false;
        };
        let (x, y) = {
            let node = node.read();
            get_local_logical_position(node.as_ref(), stage_x, stage_y)
        };
        event.x = x;
        event.y = y;
        let mut node = node.write();
        node.as_editable_target_mut()
            .is_some_and(|editable| editable.handle_pointer_event(&event))
    }

    pub(super) fn handle_keyboard_input(&self, input: &KeyInput) {
        self.revalidate_active_target();

        let Some(node_id) = self.active_target() else {
            return;
        };
        let Some(node) = self.node_map.get(&node_id).map(|node| node.clone()) else {
            return;
        };

        // Route clipboard shortcuts through the window system without holding node
        // or manager locks across platform clipboard calls.
        if input.kind == KeyboardEventKind::KeyDown {
            let modifiers = input.modifiers;
            let primary = modifiers.meta || (modifiers.ctrl && !modifiers.alt);
            if primary && !modifiers.shift && !modifiers.alt {
                if input.key.eq_ignore_ascii_case("c") {
                    let text = {
                        let node = node.read();
                        node.as_editable_target()
                            .and_then(|editable| editable.copy_selection())
                    };
                    if let Some(text) = text
                        && let Err(error) = self.window_system.write_clipboard_text(&text)
                    {
                        log::debug!("failed to write clipboard text: {error}");
                    }
                    return;
                }
                if input.key.eq_ignore_ascii_case("x") {
                    let text = {
                        let node = node.read();
                        node.as_editable_target().and_then(|editable| {
                            (!editable.is_disabled() && !editable.is_read_only())
                                .then(|| editable.copy_selection())
                                .flatten()
                        })
                    };
                    if let Some(text) = text {
                        match self.window_system.write_clipboard_text(&text) {
                            Ok(()) => {
                                let mut node = node.write();
                                if let Some(editable) = node.as_editable_target_mut() {
                                    editable.cut_selection();
                                }
                            }
                            Err(error) => {
                                log::debug!("failed to write clipboard text: {error}");
                            }
                        }
                    }
                    return;
                }
                if input.key.eq_ignore_ascii_case("v") {
                    let can_paste = {
                        let node = node.read();
                        node.as_editable_target().is_some_and(|editable| {
                            !editable.is_disabled() && !editable.is_read_only()
                        })
                    };
                    if can_paste {
                        match self.window_system.read_clipboard_text() {
                            Ok(Some(text)) => {
                                let mut node = node.write();
                                if let Some(editable) = node.as_editable_target_mut() {
                                    editable.paste_text(&text);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                log::debug!("failed to read clipboard text: {error}");
                            }
                        }
                    }
                    return;
                }
            }
        }

        let mut node = node.write();
        if let Some(editable) = node.as_editable_target_mut() {
            editable.handle_keyboard_input(input);
        }
    }

    /// Routes a preedit update carrying the platform cursor range to the enabled target.
    pub(super) fn handle_ime_preedit(&self, text: &str, cursor: Option<(usize, usize)>) {
        let Some(target_id) = self.enabled_target() else {
            return;
        };
        let Some(node) = self.node_map.get(&target_id).map(|node| node.clone()) else {
            return;
        };
        let mut node = node.write();
        if let Some(editable) = node.as_editable_target_mut() {
            editable.handle_ime_preedit(text, cursor);
        }
    }

    /// Routes composition data only to the editable owned by the enabled IME state.
    ///
    /// `ImeEvent::Enabled` is a platform lifecycle notification, not an acknowledgement
    /// for `set_ime_allowed`, so it is used only to refresh the candidate position.
    pub(super) fn handle_ime(&self, event: &ImeEvent) {
        let Some(target_id) = self.enabled_target() else {
            return;
        };

        if matches!(event, ImeEvent::Enabled) {
            self.state.lock().last_ime_rect = None;
            self.update_ime_cursor_area(target_id);
        }
        if !matches!(event, ImeEvent::Preedit(_) | ImeEvent::Commit(_)) {
            return;
        }
        let Some(node) = self.node_map.get(&target_id).map(|node| node.clone()) else {
            return;
        };
        let mut node = node.write();
        if let Some(editable) = node.as_editable_target_mut() {
            editable.handle_ime(event);
        }
    }

    pub(super) fn maintain(&self) {
        self.revalidate_active_target();
        self.reconcile_ime();
        self.settle_pending_clear();
        self.update_active_ime_cursor_area();
    }

    /// Node that currently has input focus, if any.
    pub fn active_target(&self) -> Option<u32> {
        self.state.lock().active_target
    }

    fn enabled_target(&self) -> Option<u32> {
        let state = self.state.lock();
        match state.ime {
            ImeState::Enabled { target_id } if state.active_target == Some(target_id) => {
                Some(target_id)
            }
            _ => None,
        }
    }

    fn revalidate_active_target(&self) {
        let Some(node_id) = self.active_target() else {
            return;
        };
        if self.resolve_focus_target(node_id).is_none() {
            self.blur_active();
        }
    }

    /// Resolves an eligible editable that remains reachable through visible nodes.
    fn resolve_focus_target(&self, target_id: u32) -> Option<NodeLock> {
        let root = self.node_map.get(&0).unwrap().clone();
        let node = find_visible_node(&root, target_id)?;
        {
            let node = node.read();
            let editable = node.as_editable_target()?;
            if editable.is_disabled() {
                return None;
            }
        }

        Some(node)
    }

    /// Reconciles the platform IME lifecycle with the currently eligible editable.
    ///
    /// Switching targets disables the current IME first and leaves the next target
    /// in `PendingEnable`. A later event-loop turn enables it, which prevents a
    /// disable/enable pair from being collapsed into the same platform callback.
    fn reconcile_ime(&self) {
        let desired_target = self.desired_ime_target();
        let ime_allowed = {
            let mut state = self.state.lock();
            match state.ime {
                ImeState::Disabled => desired_target.map(|target_id| {
                    state.ime = ImeState::Enabled { target_id };
                    true
                }),
                ImeState::PendingEnable { target_id } => match desired_target {
                    None => {
                        state.ime = ImeState::Disabled;
                        None
                    }
                    Some(desired_id) if desired_id != target_id => {
                        state.ime = ImeState::PendingEnable {
                            target_id: desired_id,
                        };
                        None
                    }
                    Some(_) => {
                        state.ime = ImeState::Enabled { target_id };
                        Some(true)
                    }
                },
                ImeState::Enabled { target_id } if desired_target != Some(target_id) => {
                    state.ime = match desired_target {
                        Some(target_id) => ImeState::PendingEnable { target_id },
                        None => ImeState::Disabled,
                    };
                    Some(false)
                }
                ImeState::Enabled { .. } => None,
            }
        };

        if let Some(allowed) = ime_allowed {
            if allowed {
                self.state.lock().last_ime_rect = None;
            }
            if let Err(error) = self.window_system.set_ime_allowed(allowed) {
                log::warn!("failed to update the input method state: {error}");
            }
        }
    }

    fn settle_pending_clear(&self) {
        let Some(target_id) = self.enabled_target() else {
            return;
        };
        let Some(node) = self.node_map.get(&target_id).map(|node| node.clone()) else {
            return;
        };
        let mut node = node.write();
        if let Some(editable) = node.as_editable_target_mut() {
            editable.settle_pending_clear();
        }
    }

    fn update_active_ime_cursor_area(&self) {
        let Some(target_id) = self.enabled_target() else {
            return;
        };
        self.update_ime_cursor_area(target_id);
    }

    fn desired_ime_target(&self) -> Option<u32> {
        if !self.window_system.has_focus() {
            return None;
        }
        let target_id = self.active_target()?;
        let node = self.node_map.get(&target_id)?;
        let node = node.read();
        let editable = node.as_editable_target()?;
        (!editable.is_disabled() && !editable.is_read_only()).then_some(target_id)
    }

    /// Converts the editable-local caret rectangle into physical window pixels for
    /// the platform candidate window, accounting for node, stage, and DPI transforms.
    fn update_ime_cursor_area(&self, target_id: u32) {
        if self.active_target() != Some(target_id) {
            return;
        }
        let Some(node) = self.node_map.get(&target_id).map(|node| node.clone()) else {
            return;
        };
        let stage_rect = {
            let node = node.read();
            let Some(editable) = node.as_editable_target() else {
                return;
            };
            let Some(rect) = editable.ime_cursor_rect() else {
                return;
            };
            rect.into_bound().transform(node.base().global_transform())
        };

        let (scale, translate_x, translate_y) = *self.stage_transform.read();
        let scale_factor = self.window_system.surface_metrics().scale_factor as f32;
        let x = ((stage_rect.min_x() * scale + translate_x) * scale_factor).round() as i32;
        let y = ((stage_rect.min_y() * scale + translate_y) * scale_factor).round() as i32;
        let width = (stage_rect.width() * scale * scale_factor).max(0.0).round() as u32;
        let height = (stage_rect.height() * scale * scale_factor)
            .max(0.0)
            .round() as u32;
        let next = (x, y, width, height);
        if self.state.lock().last_ime_rect == Some(next) {
            return;
        }

        if let Err(error) = self.window_system.set_ime_cursor_area(x, y, width, height) {
            log::debug!("failed to update the IME cursor area: {error}");
        } else {
            self.state.lock().last_ime_rect = Some(next);
        }
    }
}

fn find_visible_node(node: &NodeLock, target_id: u32) -> Option<NodeLock> {
    let (node_id, visible, children) = {
        let node = node.read();
        (
            *node.base().id(),
            node.base().visible(),
            node.base().children().clone(),
        )
    };
    if !visible {
        return None;
    }
    if node_id == target_id {
        return Some(node.clone());
    }

    for child in children {
        if let Some(node) = find_visible_node(&child, target_id) {
            return Some(node);
        }
    }
    None
}
