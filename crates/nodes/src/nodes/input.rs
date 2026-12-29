use std::fmt;

use anyhow::Result;
use csscolorparser::Color;
use huozi::ColorSpace;
use huozi::editing::{PlainEditor, ScalarOffset};
use huozi::glyph_vertices::UnitVertices;
use huozi::layout::{
    FirstLineIndent, LayoutStyle, MeasureAdaptiveFirstLineIndent, ParagraphAlignment,
    RubyLineHeightMode, TabSize, TextWrapMode, WhiteSpaceMode, WritingMode,
};
use huozi::parser::{FontSynthesis, InlineAttachment, ShadowStyle, StrokeStyle, TextStyle};
use moyu_core::apply_patch;
use moyu_core::base::Rect;
use moyu_core::core::{ImeEvent, KeyInput, PointerButton};
use moyu_core::events::KeyboardEventKind;
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{
    Command, EditablePointerEvent, EditablePointerKind, EditableTarget, Focusable, Node,
    NodeBaseTrait, NodeEventSource,
};
use moyu_core::utils::convert::{JSValue, from_js, to_js};
use moyu_core::utils::patch::Patch;
use moyu_macros::Node;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use wgpu::Buffer;

use crate::events::InputEvent;
use crate::text_runtime::text_runtime;

use super::input_history::{EditHistory, EditMergeKind, HistorySnapshot};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum InputVerticalAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InputSelection {
    pub anchor: u32,
    pub focus: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InputState {
    pub value: String,
    pub is_composing: bool,
    pub composition_text: String,
    pub selection: InputSelection,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum InputChangeSource {
    InsertText,
    InsertCompositionText,
    DeleteBackward,
    DeleteForward,
    DeleteWordBackward,
    DeleteWordForward,
    InsertLineBreak,
    Cut,
    Paste,
    Undo,
    Redo,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "subCommand")]
#[ts(export, optional_fields)]
pub enum InputCommand {
    GetState,
    SetValue { value: String },
    SetSelection { anchor: i32, focus: i32 },
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    ClearHistory,
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct InputProps {
    pub value: Patch<String>,
    pub multiline: Patch<bool>,
    pub disabled: Patch<bool>,
    pub read_only: Patch<bool>,
    pub secure_text_entry: Patch<bool>,

    pub width: Patch<f32>,
    pub height: Patch<f32>,
    pub padding_x: Patch<f32>,
    pub padding_y: Patch<f32>,
    pub vertical_align: Patch<InputVerticalAlign>,

    pub placeholder: Patch<String>,
    #[ts(type = "string", optional)]
    pub placeholder_color: Patch<Color>,
    #[ts(type = "string", optional)]
    pub caret_color: Patch<Color>,
    pub caret_width: Patch<f32>,
    pub caret_blink_interval: Patch<f32>,
    #[ts(type = "string", optional)]
    pub selection_color: Patch<Color>,

    #[ts(type = "'start' | 'center' | 'end'", optional)]
    pub align: Patch<ParagraphAlignment>,
    pub block_indent: Patch<f64>,
    #[ts(type = "number | 'auto'", optional)]
    pub indent: Patch<FirstLineIndent>,
    #[ts(
        type = "{ shortBelowEm: number, shortEm: number, longEm: number }",
        optional
    )]
    pub first_line_indent_policy: Patch<MeasureAdaptiveFirstLineIndent>,
    #[ts(
        type = "'collapse' | 'preserve-breaks' | 'preserve' | 'break-spaces'",
        optional
    )]
    pub white_space: Patch<WhiteSpaceMode>,
    #[ts(type = "'wrap' | 'no-wrap'", optional)]
    pub text_wrap: Patch<TextWrapMode>,
    pub tab_size: Patch<f64>,
    #[ts(type = "'horizontal-tb' | 'vertical-rl'", optional)]
    pub writing_mode: Patch<WritingMode>,
    pub line_length_grid: Patch<bool>,
    #[ts(type = "'per-line' | 'uniform-paragraph'", optional)]
    pub ruby_line_height_mode: Patch<RubyLineHeightMode>,
    pub inline_object_minimum_clearance: Patch<f64>,
    pub emphasis_dot_gap: Patch<f64>,

    pub font_size: Patch<f64>,
    #[ts(type = "string[]", optional)]
    pub font_families: Patch<Vec<String>>,
    pub font_weight: Patch<i32>,
    pub italic: Patch<bool>,
    #[ts(type = "'none' | 'weight' | 'style' | 'all'", optional)]
    pub font_synthesis: Patch<FontSynthesis>,
    pub baseline_shift: Patch<f32>,
    #[ts(type = "'none' | 'previous'", optional)]
    pub inline_attachment: Patch<InlineAttachment>,
    pub locale: Patch<String>,
    #[ts(type = "string", optional)]
    pub fill_color: Patch<Color>,
    pub line_height: Patch<f64>,

    pub stroke: Patch<bool>,
    pub shadow: Patch<bool>,
    #[ts(type = "string", optional)]
    pub stroke_color: Patch<Color>,
    pub stroke_width: Patch<f32>,
    #[ts(type = "string", optional)]
    pub shadow_color: Patch<Color>,
    pub shadow_offset_x: Patch<f32>,
    pub shadow_offset_y: Patch<f32>,
    pub shadow_blur: Patch<f32>,
    pub shadow_width: Patch<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompositionChange {
    Start,
    Update,
    End,
}

#[derive(Node)]
pub struct Input {
    editor: PlainEditor,
    display_editor: Option<PlainEditor>,
    composition: Option<String>,
    pending_clear: bool,
    pending_selection: Option<(i32, i32)>,
    history: EditHistory,
    pre_compose_snapshot: Option<HistorySnapshot>,

    multiline: bool,
    disabled: bool,
    read_only: bool,
    secure_text_entry: bool,
    focused: bool,
    pointer_down: bool,

    text_style: TextStyle,
    layout_style: LayoutStyle,
    text_wrap_requested: Option<TextWrapMode>,

    width: f32,
    height: f32,
    padding_x: f32,
    padding_y: f32,
    vertical_align: InputVerticalAlign,

    placeholder: String,
    placeholder_color: Color,
    caret_color: Color,
    caret_width: f32,
    caret_blink_interval: f32,
    selection_color: Color,

    scroll_x: f32,
    scroll_y: f32,
    target_scroll_x: f32,
    target_scroll_y: f32,
    last_scroll_timestamp: Option<f64>,
    align_offset_y: f32,
    render_offset: (f32, f32),
    content_selection_rects: Vec<(f32, f32, f32, f32)>,
    content_cursor_rect: Option<(f32, f32, f32, f32)>,
    content_ime_rect: Option<(f32, f32, f32, f32)>,
    content_size: (f32, f32),

    pub(crate) selection_rects: Vec<Rect>,
    pub(crate) cursor_rect: Option<Rect>,
    ime_rect: Option<Rect>,

    pub(crate) glyph_vertices: Vec<UnitVertices>,
    pub(crate) vertex_buffer: Option<Buffer>,
    pub(crate) index_buffer: Option<Buffer>,
    pub(crate) num_indices: u32,
    pub(crate) selection_vertex_buffer: Option<Buffer>,
    pub(crate) selection_index_buffer: Option<Buffer>,
    pub(crate) selection_num_indices: u32,
    pub(crate) caret_vertex_buffer: Option<Buffer>,
    pub(crate) caret_index_buffer: Option<Buffer>,
    pub(crate) caret_num_indices: u32,
    pub(crate) clip_rect: Rect,
    graphics_dirty: bool,
    overlay_dirty: bool,

    pub(crate) caret_visible: bool,
    pub(crate) blink_epoch: f64,
    pub(crate) blink_reset: bool,

    #[base]
    node_base: NodeBase,
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("value", &self.committed_text())
            .field("multiline", &self.multiline)
            .field("focused", &self.focused)
            .field("composition", &self.composition)
            .finish()
    }
}

impl Input {
    pub fn new(label: String) -> Self {
        let text_style = TextStyle::default();
        let mut layout_style = LayoutStyle::default();
        layout_style.white_space = WhiteSpaceMode::Preserve;
        layout_style.text_wrap = TextWrapMode::NoWrap;
        let mut editor = PlainEditor::new(text_style.clone());
        editor.set_layout_style(layout_style.clone());
        Self {
            editor,
            display_editor: None,
            composition: None,
            pending_clear: false,
            pending_selection: None,
            history: EditHistory::new(),
            pre_compose_snapshot: None,
            multiline: false,
            disabled: false,
            read_only: false,
            secure_text_entry: false,
            focused: false,
            pointer_down: false,
            text_style,
            layout_style,
            text_wrap_requested: None,
            width: 0.0,
            height: 0.0,
            padding_x: 0.0,
            padding_y: 0.0,
            vertical_align: InputVerticalAlign::Start,
            placeholder: String::new(),
            placeholder_color: Color::new(0.5, 0.5, 0.5, 1.0),
            caret_color: Color::new(1.0, 1.0, 1.0, 1.0),
            caret_width: 2.0,
            caret_blink_interval: 500.0,
            selection_color: Color::from_rgba8(64, 150, 255, 96),
            scroll_x: 0.0,
            scroll_y: 0.0,
            target_scroll_x: 0.0,
            target_scroll_y: 0.0,
            last_scroll_timestamp: None,
            align_offset_y: 0.0,
            render_offset: (0.0, 0.0),
            content_selection_rects: Vec::new(),
            content_cursor_rect: None,
            content_ime_rect: None,
            content_size: (0.0, 0.0),
            selection_rects: Vec::new(),
            cursor_rect: None,
            ime_rect: None,
            glyph_vertices: Vec::new(),
            vertex_buffer: None,
            index_buffer: None,
            num_indices: 0,
            selection_vertex_buffer: None,
            selection_index_buffer: None,
            selection_num_indices: 0,
            caret_vertex_buffer: None,
            caret_index_buffer: None,
            caret_num_indices: 0,
            clip_rect: Rect::default(),
            graphics_dirty: true,
            overlay_dirty: true,
            caret_visible: false,
            blink_epoch: 0.0,
            blink_reset: true,
            node_base: NodeBase::new(label),
        }
    }

    fn committed_text(&self) -> String {
        let raw = self.editor.raw_text();
        if let Some(range) = self.editor.compose_range() {
            let start = scalar_to_byte(raw, range.start().value());
            let end = scalar_to_byte(raw, range.end().value());
            let mut out = String::with_capacity(raw.len());
            out.push_str(&raw[..start]);
            out.push_str(&raw[end..]);
            out
        } else {
            raw.to_string()
        }
    }

    fn raw_to_committed_scalar(&self, offset: i32) -> i32 {
        if let Some(range) = self.editor.compose_range() {
            let start = range.start().value();
            let end = range.end().value();
            if offset <= start {
                offset
            } else if offset >= end {
                offset - (end - start)
            } else {
                start
            }
        } else {
            offset
        }
    }

    fn state(&self) -> InputState {
        let value = self.committed_text();
        let selection = self.editor.raw_selection();
        let anchor = self.raw_to_committed_scalar(selection.anchor().offset().value());
        let focus = self.raw_to_committed_scalar(selection.focus().offset().value());
        let history_enabled = !self.disabled && !self.read_only && !self.secure_text_entry;
        InputState {
            selection: InputSelection {
                anchor: scalar_to_utf16(&value, anchor),
                focus: scalar_to_utf16(&value, focus),
            },
            value,
            is_composing: self.composition.is_some(),
            composition_text: self.composition.clone().unwrap_or_default(),
            can_undo: history_enabled && self.history.can_undo(),
            can_redo: history_enabled && self.history.can_redo(),
        }
    }

    fn history_snapshot(&self) -> HistorySnapshot {
        let selection = self.editor.raw_selection();
        let anchor = self.raw_to_committed_scalar(selection.anchor().offset().value());
        let focus = self.raw_to_committed_scalar(selection.focus().offset().value());
        HistorySnapshot {
            text: self.committed_text(),
            selection: (anchor, focus),
        }
    }

    fn record_edit(&mut self, before: HistorySnapshot, kind: EditMergeKind) {
        if self.secure_text_entry {
            return;
        }
        let after = self.history_snapshot();
        self.history.record(before, after, kind);
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.editor.raw_selection();
        let anchor = selection.anchor().offset().value();
        let focus = selection.focus().offset().value();
        let (start, end) = (anchor.min(focus), anchor.max(focus));
        if start == end {
            return None;
        }
        let raw = self.editor.raw_text();
        let start_byte = scalar_to_byte(raw, start);
        let end_byte = scalar_to_byte(raw, end);
        Some(raw[start_byte..end_byte].to_owned())
    }

    fn apply_history_snapshot(&mut self, snapshot: HistorySnapshot, source: InputChangeSource) {
        let prev = self.state();
        self.editor.set_text(&snapshot.text);
        self.pending_clear = false;
        let (anchor, focus) = snapshot.selection;
        {
            let mut guard = text_runtime().lock();
            if let Some(huozi) = guard.as_mut() {
                self.set_selection_scalars(huozi, anchor, focus);
                self.pending_selection = None;
            } else {
                self.pending_selection = Some((anchor, focus));
            }
        }
        self.after_state_change(prev, None, Some(source));
    }

    fn undo(&mut self) {
        if self.disabled || self.read_only || self.secure_text_entry || self.composition.is_some() {
            return;
        }
        let Some(snapshot) = self.history.undo() else {
            return;
        };
        self.apply_history_snapshot(snapshot, InputChangeSource::Undo);
    }

    fn redo(&mut self) {
        if self.disabled || self.read_only || self.secure_text_entry || self.composition.is_some() {
            return;
        }
        let Some(snapshot) = self.history.redo() else {
            return;
        };
        self.apply_history_snapshot(snapshot, InputChangeSource::Redo);
    }

    fn sync_layout_style(&mut self) {
        let viewport_width = (self.width - self.padding_x * 2.0).max(0.0);
        self.layout_style.box_width = if self.width > 0.0 {
            Some(viewport_width as f64)
        } else {
            None
        };
        self.layout_style.box_height = None;
        self.layout_style.text_wrap = if self.multiline {
            self.text_wrap_requested.unwrap_or(TextWrapMode::Wrap)
        } else {
            TextWrapMode::NoWrap
        };
        let style = self.layout_style.clone();
        self.editor.set_layout_style(style);
    }

    fn sync_text_style(&mut self) {
        self.editor.set_text_style(self.text_style.clone());
    }

    fn sanitize_text(&self, text: &str) -> String {
        if self.multiline {
            normalize_multiline(text)
        } else {
            sanitize_single_line(text)
        }
    }

    fn apply_style_props(&mut self, props: &InputProps) {
        apply_patch!(props.font_size => self.text_style.font_size, TextStyle::default().font_size);
        match &props.font_families {
            Patch::Set(value) => self.text_style.font_families = value.clone(),
            Patch::Reset => self.text_style.font_families = TextStyle::default().font_families,
            Patch::Missing => {}
        }
        apply_patch!(props.font_weight => self.text_style.font_weight, TextStyle::default().font_weight);
        apply_patch!(props.italic => self.text_style.italic, TextStyle::default().italic);
        apply_patch!(props.font_synthesis => self.text_style.font_synthesis, TextStyle::default().font_synthesis);
        apply_patch!(props.baseline_shift => self.text_style.baseline_shift, TextStyle::default().baseline_shift);
        apply_patch!(props.inline_attachment => self.text_style.inline_attachment, TextStyle::default().inline_attachment);
        match &props.locale {
            Patch::Set(value) => self.text_style.locale = value.clone(),
            Patch::Reset => self.text_style.locale = TextStyle::default().locale,
            Patch::Missing => {}
        }
        apply_patch!(props.fill_color => self.text_style.fill_color, TextStyle::default().fill_color);
        apply_patch!(props.line_height => self.layout_style.line_height, LayoutStyle::default().line_height);
        apply_patch!(props.align => self.layout_style.align, LayoutStyle::default().align);
        apply_patch!(props.block_indent => self.layout_style.block_indent, LayoutStyle::default().block_indent);
        apply_patch!(props.indent => self.layout_style.indent, LayoutStyle::default().indent);
        apply_patch!(props.first_line_indent_policy => self.layout_style.first_line_indent_policy, LayoutStyle::default().first_line_indent_policy);
        apply_patch!(props.white_space => self.layout_style.white_space, WhiteSpaceMode::Preserve);
        match props.text_wrap {
            Patch::Set(mode) => self.text_wrap_requested = Some(mode),
            Patch::Reset => self.text_wrap_requested = None,
            Patch::Missing => {}
        }
        apply_patch!(props.tab_size => |v| {
            self.layout_style.tab_size = TabSize::SpaceAdvanceMultiple(v);
        }, 8.0);
        apply_patch!(props.writing_mode => self.layout_style.writing_mode, LayoutStyle::default().writing_mode);
        apply_patch!(props.line_length_grid => self.layout_style.line_length_grid.enabled, LayoutStyle::default().line_length_grid.enabled);
        apply_patch!(props.ruby_line_height_mode => self.layout_style.ruby_line_height_mode, LayoutStyle::default().ruby_line_height_mode);
        apply_patch!(props.inline_object_minimum_clearance => self.layout_style.inline_object_minimum_clearance, LayoutStyle::default().inline_object_minimum_clearance);
        apply_patch!(props.emphasis_dot_gap => self.layout_style.emphasis_dot_gap, LayoutStyle::default().emphasis_dot_gap);

        match props.stroke {
            Patch::Set(stroke) => {
                if stroke {
                    self.text_style.stroke = Some(StrokeStyle::default());
                } else {
                    self.text_style.stroke = None;
                }
            }
            Patch::Reset => self.text_style.stroke = None,
            Patch::Missing => {}
        }
        match props.shadow {
            Patch::Set(shadow) => {
                if shadow {
                    self.text_style.shadow = Some(ShadowStyle::default());
                } else {
                    self.text_style.shadow = None;
                }
            }
            Patch::Reset => self.text_style.shadow = None,
            Patch::Missing => {}
        }
        if let Some(stroke) = self.text_style.stroke.as_mut() {
            apply_patch!(props.stroke_color => stroke.stroke_color, StrokeStyle::default().stroke_color);
            apply_patch!(props.stroke_width => stroke.stroke_width, StrokeStyle::default().stroke_width);
        }
        if let Some(shadow) = self.text_style.shadow.as_mut() {
            apply_patch!(props.shadow_color => shadow.shadow_color, ShadowStyle::default().shadow_color);
            apply_patch!(props.shadow_offset_x => shadow.shadow_offset_x, ShadowStyle::default().shadow_offset_x);
            apply_patch!(props.shadow_offset_y => shadow.shadow_offset_y, ShadowStyle::default().shadow_offset_y);
            apply_patch!(props.shadow_blur => shadow.shadow_blur, ShadowStyle::default().shadow_blur);
            apply_patch!(props.shadow_width => shadow.shadow_width, ShadowStyle::default().shadow_width);
        }
    }

    /// Replaces the document programmatically without emitting change/input events.
    fn set_programmatic_value(&mut self, value: String) -> bool {
        let value = self.sanitize_text(&value);
        if value == self.committed_text() {
            return false;
        }
        if self.composition.is_some() {
            self.cancel_composition_internal();
        }
        let prev = self.state();
        self.editor.set_text(&value);
        self.history.clear();
        self.pre_compose_snapshot = None;
        self.pending_clear = false;
        let scalar_len = value.chars().count() as i32;
        {
            let mut guard = text_runtime().lock();
            if let Some(huozi) = guard.as_mut() {
                self.editor
                    .move_to_offset(huozi, ScalarOffset::new(scalar_len));
                self.pending_selection = None;
            } else {
                self.pending_selection = Some((scalar_len, scalar_len));
            }
        }
        self.after_programmatic_change(prev);
        true
    }

    fn refresh_display_editor(&mut self, huozi: &mut huozi::Huozi) {
        if !self.secure_text_entry {
            self.display_editor = None;
            return;
        }
        let rebuild_content =
            self.graphics_dirty || self.display_editor.is_none() || self.editor.is_composing();
        if self.display_editor.is_none() {
            self.display_editor = Some(PlainEditor::new(self.text_style.clone()));
        }
        if rebuild_content {
            let committed = self.committed_text();
            let mask = mask_text(&committed);
            let compose_mask = self
                .composition
                .as_deref()
                .filter(|text| !text.is_empty())
                .map(mask_text);
            let raw_selection = *self.editor.raw_selection();
            let anchor = self.raw_to_committed_scalar(raw_selection.anchor().offset().value());
            let focus = self.raw_to_committed_scalar(raw_selection.focus().offset().value());
            let compose_start = self
                .editor
                .compose_range()
                .map(|range| self.raw_to_committed_scalar(range.start().value()))
                .unwrap_or(anchor);

            let display = self.display_editor.as_mut().unwrap();
            display.set_text_style(self.text_style.clone());
            display.set_layout_style(self.layout_style.clone());
            display.set_text(&mask);
            if self.composition.is_some() {
                display.move_to_offset(huozi, ScalarOffset::new(compose_start));
                if let Some(compose) = compose_mask.as_deref() {
                    let end = compose.len();
                    display.set_compose(compose, Some((end, end)));
                }
            } else {
                display.move_to_offset(huozi, ScalarOffset::new(anchor));
                if focus != anchor {
                    display.extend_selection_to_offset(huozi, ScalarOffset::new(focus));
                }
            }
        } else if self.composition.is_none() {
            let raw_selection = *self.editor.raw_selection();
            let anchor = self.raw_to_committed_scalar(raw_selection.anchor().offset().value());
            let focus = self.raw_to_committed_scalar(raw_selection.focus().offset().value());
            let display = self.display_editor.as_mut().unwrap();
            display.move_to_offset(huozi, ScalarOffset::new(anchor));
            if focus != anchor {
                display.extend_selection_to_offset(huozi, ScalarOffset::new(focus));
            }
        }
    }

    /// Updates layout, geometry caches and optionally the glyph vertices.
    fn layout_update(&mut self, huozi: &mut huozi::Huozi, render_glyphs: bool) {
        if let Some((anchor, focus)) = self.pending_selection.take() {
            self.set_selection_scalars(huozi, anchor, focus);
        }
        if self.secure_text_entry {
            self.refresh_display_editor(huozi);
        }
        let caret_width = self.caret_width;

        let secure = self.secure_text_entry;
        let editor = if secure {
            self.display_editor.as_mut().unwrap()
        } else {
            &mut self.editor
        };
        let view = editor.layout(huozi);
        let clusters = &view.interaction_index().positioned_clusters;
        let line_width = clusters
            .iter()
            .map(|cluster| cluster.right)
            .fold(0.0_f32, f32::max);
        let line_height = clusters
            .iter()
            .map(|cluster| cluster.bottom)
            .fold(0.0_f32, f32::max)
            .max(
                view.result()
                    .lines
                    .iter()
                    .map(|line| line.bottom)
                    .fold(0.0_f32, f32::max),
            );
        let sel_rects = view
            .selection_geometry()
            .into_iter()
            .map(|r| (r.left, r.top, r.right, r.bottom))
            .collect::<Vec<_>>();
        let cursor_rect = view
            .cursor_geometry(caret_width)
            .map(|r| (r.left, r.top, r.right, r.bottom));
        let ime_rect = {
            let ime = view.ime_cursor_area();
            (ime.left, ime.top, ime.right, ime.bottom)
        };
        let glyphs = render_glyphs.then(|| view.render(huozi, ColorSpace::SRGB).glyphs);

        let mut content_width = line_width.max(0.0) + caret_width;
        let mut content_height = line_height.max(0.0);
        if let Some((_, _, right, bottom)) = cursor_rect {
            content_width = content_width.max(right);
            content_height = content_height.max(bottom);
        }

        self.content_selection_rects = sel_rects;
        self.content_cursor_rect = cursor_rect;
        self.content_ime_rect = Some(ime_rect);
        self.content_size = (content_width, content_height);

        let viewport_w = (self.width - self.padding_x * 2.0).max(0.0);
        let viewport_h = (self.height - self.padding_y * 2.0).max(0.0);
        let align_y = match self.vertical_align {
            InputVerticalAlign::Start => 0.0,
            InputVerticalAlign::Center => ((viewport_h - content_height) / 2.0).max(0.0),
            InputVerticalAlign::End => (viewport_h - content_height).max(0.0),
        };
        self.align_offset_y = align_y;

        let max_scroll_x = (content_width - viewport_w).max(0.0);
        let max_scroll_y = (content_height - viewport_h).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll_y);

        let mut target_x = self.scroll_x;
        let mut target_y = self.scroll_y;
        if let Some((left, top, right, bottom)) = cursor_rect {
            if left < target_x {
                target_x = left;
            } else if right > target_x + viewport_w {
                target_x = right - viewport_w;
            }
            let top = top + align_y;
            let bottom = bottom + align_y;
            if top < target_y {
                target_y = top;
            } else if bottom > target_y + viewport_h {
                target_y = bottom - viewport_h;
            }
        }
        self.target_scroll_x = target_x.clamp(0.0, max_scroll_x);
        self.target_scroll_y = target_y.clamp(0.0, max_scroll_y);
        self.apply_local_geometry();

        if let Some(glyphs) = glyphs {
            let empty_display = self.committed_text().is_empty()
                && self
                    .composition
                    .as_deref()
                    .map_or(true, |text| text.is_empty());
            if empty_display && !self.placeholder.is_empty() {
                let mut placeholder_style = self.text_style.clone();
                placeholder_style.fill_color = self.placeholder_color;
                placeholder_style.stroke = None;
                placeholder_style.shadow = None;
                let mut placeholder_editor = PlainEditor::new(placeholder_style);
                placeholder_editor.set_layout_style(self.layout_style.clone());
                placeholder_editor.set_text(&self.placeholder);
                let placeholder_view = placeholder_editor.layout(huozi);
                self.glyph_vertices = placeholder_view.render(huozi, ColorSpace::SRGB).glyphs;
            } else {
                self.glyph_vertices = glyphs;
            }
            self.graphics_dirty = false;
        }
    }

    fn apply_local_geometry(&mut self) {
        self.overlay_dirty = true;
        let offset_x = self.padding_x - self.scroll_x;
        let offset_y = self.padding_y + self.align_offset_y - self.scroll_y;
        self.render_offset = (offset_x, offset_y);
        self.selection_rects = self
            .content_selection_rects
            .iter()
            .map(|&(l, t, r, b)| {
                Rect::new(
                    l + offset_x,
                    t + offset_y,
                    (r - l).max(0.0),
                    (b - t).max(0.0),
                )
            })
            .collect();
        self.cursor_rect = self.content_cursor_rect.map(|(l, t, r, b)| {
            Rect::new(
                l + offset_x,
                t + offset_y,
                (r - l).max(0.0),
                (b - t).max(0.0),
            )
        });
        self.ime_rect = self.content_ime_rect.map(|(l, t, r, b)| {
            Rect::new(
                l + offset_x,
                t + offset_y,
                (r - l).max(0.0),
                (b - t).max(0.0),
            )
        });
    }

    /// Eases the visible scroll offsets toward the requested target.
    pub(crate) fn update_scroll(&mut self, timestamp: f64) -> bool {
        let settled_x = (self.target_scroll_x - self.scroll_x).abs() <= 0.05;
        let settled_y = (self.target_scroll_y - self.scroll_y).abs() <= 0.05;
        if settled_x && settled_y {
            if self.scroll_x != self.target_scroll_x || self.scroll_y != self.target_scroll_y {
                self.scroll_x = self.target_scroll_x;
                self.scroll_y = self.target_scroll_y;
                self.last_scroll_timestamp = None;
                self.apply_local_geometry();
                return true;
            }
            self.last_scroll_timestamp = None;
            return false;
        }
        let Some(last) = self.last_scroll_timestamp else {
            self.last_scroll_timestamp = Some(timestamp);
            return false;
        };
        let dt = (timestamp - last).clamp(0.0, 0.1);
        self.last_scroll_timestamp = Some(timestamp);
        if dt <= 0.0 {
            return false;
        }
        let k = (1.0 - (-dt * 18.0).exp()) as f32;
        let mut changed = false;
        let dx = self.target_scroll_x - self.scroll_x;
        if dx.abs() > 0.01 {
            self.scroll_x += dx * k;
            if (self.target_scroll_x - self.scroll_x).abs() < 0.1 {
                self.scroll_x = self.target_scroll_x;
            }
            changed = true;
        } else if self.scroll_x != self.target_scroll_x {
            self.scroll_x = self.target_scroll_x;
            changed = true;
        }
        let dy = self.target_scroll_y - self.scroll_y;
        if dy.abs() > 0.01 {
            self.scroll_y += dy * k;
            if (self.target_scroll_y - self.scroll_y).abs() < 0.1 {
                self.scroll_y = self.target_scroll_y;
            }
            changed = true;
        } else if self.scroll_y != self.target_scroll_y {
            self.scroll_y = self.target_scroll_y;
            changed = true;
        }
        if (self.target_scroll_x - self.scroll_x).abs() <= 0.05
            && (self.target_scroll_y - self.scroll_y).abs() <= 0.05
        {
            self.scroll_x = self.target_scroll_x;
            self.scroll_y = self.target_scroll_y;
            self.last_scroll_timestamp = None;
        }
        if changed {
            self.apply_local_geometry();
        }
        changed
    }

    fn refresh_geometry(&mut self, render_glyphs: bool) {
        let mut guard = text_runtime().lock();
        if let Some(huozi) = guard.as_mut() {
            self.layout_update(huozi, render_glyphs);
        }
    }

    fn refresh_geometry_lazy(&mut self) {
        self.refresh_geometry(false);
    }

    pub(crate) fn prepare_render(&mut self, huozi: &mut huozi::Huozi) {
        if self.graphics_dirty {
            self.layout_update(huozi, true);
            self.base_mut().mark_update_vertices();
        } else {
            self.layout_update(huozi, false);
        }
    }

    pub(crate) fn take_overlay_dirty(&mut self) -> bool {
        std::mem::take(&mut self.overlay_dirty)
    }

    pub(crate) fn needs_redraw(&self, timestamp: f64) -> bool {
        if self.base().needs_update_vertices()
            || self.overlay_dirty
            || self.blink_reset
            || self.scroll_x != self.target_scroll_x
            || self.scroll_y != self.target_scroll_y
        {
            return true;
        }
        let blink_visible = if !self.focused {
            false
        } else if self.caret_blink_interval <= 0.0 {
            true
        } else {
            let phase = ((timestamp - self.blink_epoch) * 1000.0 / self.caret_blink_interval as f64)
                .floor() as i64;
            phase.rem_euclid(2) == 0
        };
        blink_visible != self.caret_visible
    }

    pub(crate) fn update_blink(&mut self, timestamp: f64) -> bool {
        if self.blink_reset {
            self.blink_epoch = timestamp;
            self.blink_reset = false;
        }
        let visible = if !self.focused {
            false
        } else if self.caret_blink_interval <= 0.0 {
            true
        } else {
            let phase = ((timestamp - self.blink_epoch) * 1000.0 / self.caret_blink_interval as f64)
                .floor() as i64;
            phase.rem_euclid(2) == 0
        };
        let changed = visible != self.caret_visible;
        self.caret_visible = visible;
        changed
    }

    pub(crate) fn render_offset(&self) -> (f32, f32) {
        self.render_offset
    }

    pub(crate) fn selection_color(&self) -> Color {
        self.selection_color
    }

    pub(crate) fn caret_color(&self) -> Color {
        self.caret_color
    }

    pub(crate) fn caret_quad(&self) -> Option<Rect> {
        (self.focused && self.caret_visible)
            .then_some(self.cursor_rect)
            .flatten()
    }

    pub(crate) fn content_clip_rect(&self, stage_w: f32, stage_h: f32) -> Rect {
        use moyu_core::base::Bound;
        let width = (self.width - self.padding_x * 2.0).max(0.0);
        let height = (self.height - self.padding_y * 2.0).max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return Rect::default();
        }
        let bounds = Bound::new(
            self.padding_x,
            self.padding_y,
            self.padding_x + width,
            self.padding_y + height,
        )
        .transform(self.base().global_transform())
        .clamp(0.0, 0.0, stage_w, stage_h);
        if bounds.is_empty() {
            Rect::default()
        } else {
            bounds.into_rect()
        }
    }

    fn after_state_change(
        &mut self,
        prev: InputState,
        comp: Option<CompositionChange>,
        source: Option<InputChangeSource>,
    ) {
        let next = self.state();
        if let Some(comp) = comp {
            let event = match comp {
                CompositionChange::Start => InputEvent::CompositionStart {
                    state: next.clone(),
                },
                CompositionChange::Update => InputEvent::CompositionUpdate {
                    state: next.clone(),
                },
                CompositionChange::End => InputEvent::CompositionEnd {
                    state: next.clone(),
                },
            };
            self.send_event(event);
        }
        if next.selection != prev.selection {
            self.send_event(InputEvent::SelectionChange {
                state: next.clone(),
            });
        }
        if let Some(source) = source
            && next.value != prev.value
        {
            self.send_event(InputEvent::Change {
                state: next.clone(),
                source,
            });
        }
        let display_changed = next.value != prev.value
            || next.composition_text != prev.composition_text
            || next.is_composing != prev.is_composing;
        if display_changed || comp.is_some() {
            self.send_event(InputEvent::Input {
                state: next.clone(),
            });
        }
        if display_changed {
            self.graphics_dirty = true;
        }
        self.refresh_geometry_lazy();
        if display_changed || comp.is_some() {
            self.base_mut().pend_prepare();
        }
        self.blink_reset = true;
    }

    /// Updates state/geometry after a programmatic document replacement without
    /// emitting `change` or `input`.
    fn after_programmatic_change(&mut self, prev: InputState) {
        let next = self.state();
        if next.selection != prev.selection {
            self.send_event(InputEvent::SelectionChange {
                state: next.clone(),
            });
        }
        if next.value != prev.value {
            self.graphics_dirty = true;
        }
        self.refresh_geometry_lazy();
        if next.value != prev.value {
            self.base_mut().pend_prepare();
        }
        self.blink_reset = true;
    }

    fn cancel_composition_internal(&mut self) {
        if self.composition.is_none() {
            return;
        }
        let prev = self.state();
        self.editor.clear_compose();
        self.composition = None;
        self.pre_compose_snapshot = None;
        self.pending_clear = false;
        self.after_state_change(prev, Some(CompositionChange::End), None);
    }

    fn update_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        if self.disabled || self.read_only {
            return;
        }
        let text = self.sanitize_text(text);
        if text.is_empty() {
            match self.composition.as_deref() {
                Some("") => return,
                Some(_) => {
                    let prev = self.state();
                    self.editor.clear_compose();
                    self.composition = Some(String::new());
                    self.pending_clear = true;
                    self.after_state_change(prev, Some(CompositionChange::Update), None);
                }
                None => {}
            }
            return;
        }
        self.pending_clear = false;
        let cursor = cursor.or_else(|| Some((text.len(), text.len())));
        match self.composition.clone() {
            None => {
                let prev = self.state();
                // Capture the pre-compose document and selection before set_compose
                // replaces any active selection.
                self.pre_compose_snapshot = Some(self.history_snapshot());
                self.editor.set_compose(&text, cursor);
                self.composition = Some(text);
                self.after_state_change(prev, Some(CompositionChange::Start), None);
            }
            Some(old) => {
                let same_text = old == text;
                if same_text {
                    self.editor.set_compose(&text, cursor);
                    self.composition = Some(text);
                    self.refresh_geometry_lazy();
                    self.base_mut().pend_prepare();
                    self.blink_reset = true;
                } else {
                    let prev = self.state();
                    self.editor.set_compose(&text, cursor);
                    self.composition = Some(text);
                    self.after_state_change(prev, Some(CompositionChange::Update), None);
                }
            }
        }
    }

    fn commit_composition(&mut self, text: &str) {
        if self.disabled || self.read_only {
            return;
        }
        let text = self.sanitize_text(text);
        if self.composition.is_none() && text.is_empty() {
            return;
        }
        let prev = self.state();
        let was_composing = self.composition.is_some();
        if was_composing {
            let before = self
                .pre_compose_snapshot
                .take()
                .unwrap_or_else(|| self.history_snapshot());
            if self.editor.is_composing() {
                if text.is_empty() {
                    self.editor.clear_compose();
                } else {
                    let end = text.len();
                    self.editor.set_compose(&text, Some((end, end)));
                    self.editor.finish_compose();
                }
            } else if !text.is_empty() {
                self.editor.insert_or_replace_selection(&text);
            }
            self.composition = None;
            self.pending_clear = false;
            self.record_edit(before, EditMergeKind::Atomic);
            self.after_state_change(
                prev,
                Some(CompositionChange::End),
                Some(InputChangeSource::InsertCompositionText),
            );
        } else if !text.is_empty() {
            let before = self.history_snapshot();
            self.editor.insert_or_replace_selection(&text);
            self.record_edit(before, EditMergeKind::Atomic);
            self.after_state_change(prev, None, Some(InputChangeSource::InsertCompositionText));
        }
    }

    fn insert_text_with_source(&mut self, text: &str, source: InputChangeSource) {
        if self.disabled || self.read_only {
            return;
        }
        let text = self.sanitize_text(text);
        if text.is_empty() {
            return;
        }
        if self.composition.is_some() {
            self.cancel_composition_internal();
        }
        let prev = self.state();
        let before = self.history_snapshot();
        let merge_kind = if before.selection.0 != before.selection.1
            || source != InputChangeSource::InsertText
            || text.contains('\n')
        {
            EditMergeKind::Atomic
        } else {
            EditMergeKind::Insert {
                ends_with_whitespace: text.chars().last().is_some_and(char::is_whitespace),
            }
        };
        self.editor.insert_or_replace_selection(&text);
        self.record_edit(before, merge_kind);
        self.after_state_change(prev, None, Some(source));
    }

    fn insert_text(&mut self, text: &str) {
        self.insert_text_with_source(text, InputChangeSource::InsertText);
    }

    fn delete_with(&mut self, source: InputChangeSource, op: impl FnOnce(&mut PlainEditor)) {
        if self.disabled || self.read_only {
            return;
        }
        if self.composition.is_some() {
            self.cancel_composition_internal();
        }
        let prev = self.state();
        let before = self.history_snapshot();
        let merge_kind = if before.selection.0 != before.selection.1 {
            EditMergeKind::Atomic
        } else {
            match source {
                InputChangeSource::DeleteBackward => EditMergeKind::DeleteBackward,
                InputChangeSource::DeleteForward => EditMergeKind::DeleteForward,
                _ => EditMergeKind::Atomic,
            }
        };
        op(&mut self.editor);
        self.record_edit(before, merge_kind);
        self.after_state_change(prev, None, Some(source));
    }

    fn navigate(&mut self, op: impl FnOnce(&mut PlainEditor, &mut huozi::Huozi)) {
        self.history.break_merge();
        let prev = self.state();
        {
            let mut guard = text_runtime().lock();
            let Some(huozi) = guard.as_mut() else {
                return;
            };
            op(&mut self.editor, huozi);
        }
        self.after_state_change(prev, None, None);
    }

    fn local_to_content(&self, x: f32, y: f32) -> (f32, f32) {
        (
            x - self.padding_x + self.scroll_x,
            y - self.padding_y - self.align_offset_y + self.scroll_y,
        )
    }

    fn set_selection_scalars(&mut self, huozi: &mut huozi::Huozi, anchor: i32, focus: i32) {
        let max = self.editor.raw_text().chars().count() as i32;
        let anchor = anchor.clamp(0, max);
        let focus = focus.clamp(0, max);
        self.editor.move_to_offset(huozi, ScalarOffset::new(anchor));
        if focus != anchor {
            self.editor
                .extend_selection_to_offset(huozi, ScalarOffset::new(focus));
        }
    }

    fn apply_point_gesture(
        &mut self,
        huozi: &mut huozi::Huozi,
        x: f32,
        y: f32,
        shift: bool,
        click_count: u8,
    ) {
        let secure = self.secure_text_entry;
        if secure {
            self.refresh_display_editor(huozi);
        }
        let (cx, cy) = self.local_to_content(x, y);
        if secure {
            let display = self.display_editor.as_mut().unwrap();
            match click_count {
                2 => display.select_word_at_point(huozi, cx, cy),
                3 => display.select_hard_line_at_point(huozi, cx, cy),
                _ if shift => display.shift_click_extension(huozi, cx, cy),
                _ => display.move_to_point(huozi, cx, cy),
            }
            let sel = *display.raw_selection();
            let anchor = sel.anchor().offset().value();
            let focus = sel.focus().offset().value();
            self.set_selection_scalars(huozi, anchor, focus);
        } else {
            match click_count {
                2 => self.editor.select_word_at_point(huozi, cx, cy),
                3 => self.editor.select_hard_line_at_point(huozi, cx, cy),
                _ if shift => self.editor.shift_click_extension(huozi, cx, cy),
                _ => self.editor.move_to_point(huozi, cx, cy),
            }
        }
    }

    fn apply_drag_extend(&mut self, huozi: &mut huozi::Huozi, x: f32, y: f32) {
        let secure = self.secure_text_entry;
        if secure {
            self.refresh_display_editor(huozi);
        }
        let (cx, cy) = self.local_to_content(x, y);
        if secure {
            let display = self.display_editor.as_mut().unwrap();
            display.move_to_point(huozi, cx, cy);
            let target = display.raw_selection().focus().offset().value();
            self.editor
                .extend_selection_to_offset(huozi, ScalarOffset::new(target));
        } else {
            self.editor.extend_selection_to_point(huozi, cx, cy);
        }
    }

    fn handle_key(&mut self, input: &KeyInput) {
        if input.kind != KeyboardEventKind::KeyDown || self.disabled {
            return;
        }
        if self.composition.is_some() {
            if input.key == "Escape" {
                self.cancel_composition_internal();
            }
            return;
        }
        let modifiers = input.modifiers;
        let primary = modifiers.meta || (modifiers.ctrl && !modifiers.alt);
        let shift = modifiers.shift;
        let read_only = self.read_only;
        if primary && !modifiers.alt {
            if input.key.eq_ignore_ascii_case("a") {
                self.history.break_merge();
                let prev = self.state();
                {
                    let mut guard = text_runtime().lock();
                    let Some(huozi) = guard.as_mut() else {
                        return;
                    };
                    self.editor.select_all(huozi);
                }
                self.after_state_change(prev, None, None);
                return;
            }
            if !shift && input.key.eq_ignore_ascii_case("z") {
                self.undo();
                return;
            }
            if shift && input.key.eq_ignore_ascii_case("z") {
                self.redo();
                return;
            }
            #[cfg(not(macos))]
            if !shift && modifiers.ctrl && !modifiers.meta && input.key.eq_ignore_ascii_case("y") {
                self.redo();
                return;
            }
        }
        match input.key.as_str() {
            "Escape" | "Tab" => return,
            "Backspace" if !read_only => {
                if primary {
                    self.delete_with(InputChangeSource::DeleteWordBackward, |editor| {
                        editor.backdelete_word()
                    });
                } else {
                    self.delete_with(InputChangeSource::DeleteBackward, |editor| {
                        editor.backdelete()
                    });
                }
                return;
            }
            "Delete" if !read_only => {
                if primary {
                    self.delete_with(InputChangeSource::DeleteWordForward, |editor| {
                        editor.delete_word()
                    });
                } else {
                    self.delete_with(InputChangeSource::DeleteForward, |editor| editor.delete());
                }
                return;
            }
            "Enter" if !read_only => {
                if self.multiline {
                    self.insert_text_with_source("\n", InputChangeSource::InsertLineBreak);
                }
                return;
            }
            "ArrowLeft" => {
                self.navigate(|editor, huozi| {
                    if primary {
                        if shift {
                            editor.select_word_left(huozi);
                        } else {
                            editor.move_word_left(huozi);
                        }
                    } else if shift {
                        editor.select_left(huozi);
                    } else {
                        editor.move_left(huozi);
                    }
                });
                return;
            }
            "ArrowRight" => {
                self.navigate(|editor, huozi| {
                    if primary {
                        if shift {
                            editor.select_word_right(huozi);
                        } else {
                            editor.move_word_right(huozi);
                        }
                    } else if shift {
                        editor.select_right(huozi);
                    } else {
                        editor.move_right(huozi);
                    }
                });
                return;
            }
            "ArrowUp" => {
                self.navigate(|editor, huozi| {
                    if shift {
                        editor.select_up(huozi);
                    } else {
                        editor.move_up(huozi);
                    }
                });
                return;
            }
            "ArrowDown" => {
                self.navigate(|editor, huozi| {
                    if shift {
                        editor.select_down(huozi);
                    } else {
                        editor.move_down(huozi);
                    }
                });
                return;
            }
            "Home" => {
                self.navigate(|editor, huozi| {
                    if primary {
                        if shift {
                            editor.select_to_text_start(huozi);
                        } else {
                            editor.move_to_text_start(huozi);
                        }
                    } else if shift {
                        editor.select_to_line_start(huozi);
                    } else {
                        editor.move_to_line_start(huozi);
                    }
                });
                return;
            }
            "End" => {
                self.navigate(|editor, huozi| {
                    if primary {
                        if shift {
                            editor.select_to_text_end(huozi);
                        } else {
                            editor.move_to_text_end(huozi);
                        }
                    } else if shift {
                        editor.select_to_line_end(huozi);
                    } else {
                        editor.move_to_line_end(huozi);
                    }
                });
                return;
            }
            _ => {}
        }
        if read_only {
            return;
        }
        if modifiers.meta || (modifiers.ctrl && !modifiers.alt) {
            return;
        }
        if let Some(text) = input.text.as_deref() {
            if !text.is_empty() && !text.chars().all(char::is_control) {
                self.insert_text(text);
            }
        }
    }

    fn handle_pointer(&mut self, event: &EditablePointerEvent) -> bool {
        if self.disabled || event.button != PointerButton::Left {
            return false;
        }
        match event.kind {
            EditablePointerKind::Press => {
                if self.composition.is_some() {
                    self.cancel_composition_internal();
                }
                self.history.break_merge();
                let prev = self.state();
                {
                    let mut guard = text_runtime().lock();
                    let Some(huozi) = guard.as_mut() else {
                        return false;
                    };
                    self.apply_point_gesture(
                        huozi,
                        event.x,
                        event.y,
                        event.modifiers.shift,
                        event.click_count,
                    );
                }
                self.pointer_down = true;
                self.after_state_change(prev, None, None);
                true
            }
            EditablePointerKind::Move => {
                if !self.pointer_down {
                    return true;
                }
                let prev = self.state();
                {
                    let mut guard = text_runtime().lock();
                    let Some(huozi) = guard.as_mut() else {
                        return false;
                    };
                    self.apply_drag_extend(huozi, event.x, event.y);
                }
                self.after_state_change(prev, None, None);
                true
            }
            EditablePointerKind::Up => {
                self.pointer_down = false;
                true
            }
            EditablePointerKind::Cancel => {
                self.pointer_down = false;
                true
            }
        }
    }
}

impl Node for Input {
    fn create_instance(label: Option<String>) -> Result<Box<dyn Node>>
    where
        Self: Sized,
    {
        Ok(Box::new(Self::new(label.unwrap_or_default())))
    }

    fn node_type(&self) -> &'static str {
        "input"
    }

    fn renderer_type(&self) -> &'static str {
        "input"
    }

    fn debug_content(&self) -> Option<String> {
        let content = moyu_core::utils::debug::summarize_text(&self.committed_text());
        (!content.is_empty()).then_some(content)
    }

    fn debug_state(&self) -> Option<serde_json::Value> {
        let state = self.state();
        Some(serde_json::json!({
            "value": state.value,
            "selection": state.selection,
            "composing": state.is_composing,
            "composition": state.composition_text,
            "multiline": self.multiline,
            "disabled": self.disabled,
            "readOnly": self.read_only,
            "secure": self.secure_text_entry,
            "scroll": [self.scroll_x, self.scroll_y],
            "scrollTarget": [self.target_scroll_x, self.target_scroll_y],
            "contentSize": [self.content_size.0, self.content_size.1],
            "canUndo": state.can_undo,
            "canRedo": state.can_redo,
        }))
    }

    fn update_properties(&mut self, props: &mut JSValue) {
        let props: InputProps = match from_js(props) {
            Ok(props) => props,
            Err(error) => {
                log::error!("Error parsing input props: {error:?}");
                return;
            }
        };

        let old_text_style = self.text_style.clone();
        let old_layout_style = self.layout_style.clone();
        let old_wrap_requested = self.text_wrap_requested;
        let old_multiline = self.multiline;
        let (old_width, old_height) = (self.width, self.height);
        let (old_padding_x, old_padding_y) = (self.padding_x, self.padding_y);
        let old_vertical = self.vertical_align;
        let old_disabled = self.disabled;
        let old_read_only = self.read_only;
        let old_secure = self.secure_text_entry;
        let old_placeholder = self.placeholder.clone();
        let old_placeholder_color = self.placeholder_color;
        let old_caret_color = self.caret_color;
        let old_caret_width = self.caret_width;
        let old_caret_blink_interval = self.caret_blink_interval;
        let old_selection_color = self.selection_color;

        self.apply_style_props(&props);
        apply_patch!(props.multiline => self.multiline, false);
        apply_patch!(props.disabled => self.disabled, false);
        apply_patch!(props.read_only => self.read_only, false);
        apply_patch!(
            props.secure_text_entry => self.secure_text_entry,
            false
        );
        apply_patch!(props.width => self.width, 0.0);
        apply_patch!(props.height => self.height, 0.0);
        apply_patch!(props.padding_x => self.padding_x, 0.0);
        apply_patch!(props.padding_y => self.padding_y, 0.0);
        apply_patch!(props.vertical_align => self.vertical_align, InputVerticalAlign::Start);
        apply_patch!(props.placeholder => self.placeholder, String::new());
        apply_patch!(props.placeholder_color => self.placeholder_color, Color::new(0.5, 0.5, 0.5, 1.0));
        apply_patch!(props.caret_color => self.caret_color, Color::new(1.0, 1.0, 1.0, 1.0));
        apply_patch!(props.caret_width => self.caret_width, 2.0);
        apply_patch!(props.caret_blink_interval => self.caret_blink_interval, 500.0);
        apply_patch!(props.selection_color => self.selection_color, Color::from_rgba8(64, 150, 255, 96));

        if (!old_disabled && self.disabled || !old_read_only && self.read_only)
            && self.composition.is_some()
        {
            self.cancel_composition_internal();
        }
        if old_secure != self.secure_text_entry {
            self.display_editor = None;
            if self.secure_text_entry {
                self.history.clear();
                self.pre_compose_snapshot = None;
            }
        }

        let style_changed = old_text_style != self.text_style;
        let layout_changed =
            old_layout_style != self.layout_style || old_wrap_requested != self.text_wrap_requested;
        let shape_changed = old_multiline != self.multiline
            || old_width != self.width
            || old_padding_x != self.padding_x;
        if style_changed {
            self.sync_text_style();
        }
        if style_changed || layout_changed || shape_changed {
            self.sync_layout_style();
        }
        let (width, height) = (self.width.max(0.0), self.height.max(0.0));
        self.base_mut().set_layout_size(width, height);

        let mut value_changed = false;
        match props.value {
            Patch::Set(value) => value_changed = self.set_programmatic_value(value),
            Patch::Reset => value_changed = self.set_programmatic_value(String::new()),
            Patch::Missing => {
                if old_multiline && !self.multiline {
                    let sanitized = sanitize_single_line(&self.committed_text());
                    if sanitized != self.committed_text() {
                        value_changed = self.set_programmatic_value(sanitized);
                    }
                }
            }
        }

        let layout_related_changed = style_changed
            || layout_changed
            || shape_changed
            || old_height != self.height
            || old_padding_y != self.padding_y
            || old_vertical != self.vertical_align
            || old_secure != self.secure_text_entry
            || old_placeholder != self.placeholder
            || old_placeholder_color != self.placeholder_color;
        let geometry_refresh_only = old_caret_width != self.caret_width;
        let overlay_only = old_caret_color != self.caret_color
            || old_caret_blink_interval != self.caret_blink_interval
            || old_selection_color != self.selection_color;

        if value_changed {
            return;
        }
        if layout_related_changed {
            self.graphics_dirty = true;
            self.refresh_geometry_lazy();
            self.base_mut().pend_prepare();
        } else if geometry_refresh_only {
            self.refresh_geometry_lazy();
            self.overlay_dirty = true;
        } else if overlay_only {
            self.overlay_dirty = true;
        }
    }

    fn measure(&mut self) {
        let (width, height) = (self.width.max(0.0), self.height.max(0.0));
        self.base_mut().set_layout_size(width, height);
    }

    fn as_focusable(&self) -> Option<&dyn Focusable> {
        Some(self)
    }

    fn as_editable_target(&self) -> Option<&dyn EditableTarget> {
        Some(self)
    }

    fn as_editable_target_mut(&mut self) -> Option<&mut dyn EditableTarget> {
        Some(self)
    }

    fn as_command(&mut self) -> Option<&mut dyn Command> {
        Some(self)
    }
}

impl Focusable for Input {}

impl EditableTarget for Input {
    fn is_disabled(&self) -> bool {
        self.disabled
    }

    fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn did_focus(&mut self) {
        self.focused = true;
        self.blink_reset = true;
        let state = self.state();
        self.send_event(InputEvent::Focus { state });
    }

    fn did_blur(&mut self) {
        self.focused = false;
        self.pointer_down = false;
        self.history.break_merge();
        let state = self.state();
        self.send_event(InputEvent::Blur { state });
    }

    fn handle_keyboard_input(&mut self, input: &KeyInput) {
        self.handle_key(input);
    }

    fn handle_ime(&mut self, event: &ImeEvent) {
        match event {
            ImeEvent::Preedit(text) => self.update_preedit(text, None),
            ImeEvent::Commit(text) => self.commit_composition(text),
            ImeEvent::Disabled => {
                if self.composition.is_some() {
                    self.cancel_composition_internal();
                }
            }
            ImeEvent::Enabled => {}
        }
    }

    fn handle_ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        self.update_preedit(text, cursor);
    }

    fn settle_pending_clear(&mut self) {
        if self.pending_clear && self.composition.is_some() {
            self.cancel_composition_internal();
        }
    }

    fn cancel_composition(&mut self) {
        self.cancel_composition_internal();
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.ime_rect
    }

    fn handle_pointer_event(&mut self, event: &EditablePointerEvent) -> bool {
        self.handle_pointer(event)
    }

    fn copy_selection(&self) -> Option<String> {
        if self.disabled || self.secure_text_entry || self.composition.is_some() {
            return None;
        }
        self.selected_text()
    }

    fn cut_selection(&mut self) -> Option<String> {
        if self.disabled || self.read_only || self.secure_text_entry || self.composition.is_some() {
            return None;
        }
        let text = self.selected_text()?;
        let prev = self.state();
        let before = self.history_snapshot();
        self.editor.delete();
        self.record_edit(before, EditMergeKind::Atomic);
        self.after_state_change(prev, None, Some(InputChangeSource::Cut));
        Some(text)
    }

    fn paste_text(&mut self, text: &str) {
        if self.disabled || self.read_only || self.composition.is_some() {
            return;
        }
        self.insert_text_with_source(text, InputChangeSource::Paste);
    }
}

impl NodeEventSource for Input {
    type Event = InputEvent;
}

impl Command for Input {
    fn execute(&mut self, payload: &mut JSValue) -> Result<Option<JSValue>> {
        match from_js(payload)? {
            InputCommand::GetState => Ok(Some(to_js(&self.state())?)),
            InputCommand::SetValue { value } => {
                self.set_programmatic_value(value);
                Ok(None)
            }
            InputCommand::SetSelection { anchor, focus } => {
                if self.composition.is_some() {
                    return Ok(None);
                }
                self.history.break_merge();
                let value = self.committed_text();
                let prev = self.state();
                let anchor = anchor.max(0) as u32;
                let focus = focus.max(0) as u32;
                let mut anchor_scalar = utf16_to_scalar(&value, anchor);
                let mut focus_scalar = utf16_to_scalar(&value, focus);
                {
                    let mut guard = text_runtime().lock();
                    let Some(huozi) = guard.as_mut() else {
                        return Ok(None);
                    };
                    anchor_scalar = self.coerce_scalar(huozi, anchor_scalar);
                    focus_scalar = self.coerce_scalar(huozi, focus_scalar);
                    self.set_selection_scalars(huozi, anchor_scalar, focus_scalar);
                }
                self.after_state_change(prev, None, None);
                Ok(None)
            }
            InputCommand::SelectAll => {
                if self.composition.is_some() {
                    return Ok(None);
                }
                self.history.break_merge();
                let prev = self.state();
                {
                    let mut guard = text_runtime().lock();
                    let Some(huozi) = guard.as_mut() else {
                        return Ok(None);
                    };
                    self.editor.select_all(huozi);
                }
                self.after_state_change(prev, None, None);
                Ok(None)
            }
            InputCommand::Copy => {
                if let Some(text) = self.copy_selection()
                    && let Some(core) = moyu_core::core::try_get_core()
                    && let Err(error) = core.window_system().write_clipboard_text(&text)
                {
                    log::debug!("failed to write clipboard text: {error}");
                }
                Ok(None)
            }
            InputCommand::Cut => {
                if !self.disabled
                    && !self.read_only
                    && let Some(text) = self.copy_selection()
                    && let Some(core) = moyu_core::core::try_get_core()
                {
                    match core.window_system().write_clipboard_text(&text) {
                        Ok(()) => {
                            self.cut_selection();
                        }
                        Err(error) => {
                            log::debug!("failed to write clipboard text: {error}");
                        }
                    }
                }
                Ok(None)
            }
            InputCommand::Paste => {
                if !self.disabled
                    && !self.read_only
                    && self.composition.is_none()
                    && let Some(core) = moyu_core::core::try_get_core()
                {
                    match core.window_system().read_clipboard_text() {
                        Ok(Some(text)) => self.paste_text(&text),
                        Ok(None) => {}
                        Err(error) => {
                            log::debug!("failed to read clipboard text: {error}");
                        }
                    }
                }
                Ok(None)
            }
            InputCommand::Undo => {
                self.undo();
                Ok(None)
            }
            InputCommand::Redo => {
                self.redo();
                Ok(None)
            }
            InputCommand::ClearHistory => {
                self.history.clear();
                self.pre_compose_snapshot = None;
                Ok(None)
            }
        }
    }
}

impl Input {
    fn coerce_scalar(&mut self, huozi: &mut huozi::Huozi, offset: i32) -> i32 {
        // Moving to an offset coerces it to a legal cursor boundary in Huozi.
        self.editor.move_to_offset(huozi, ScalarOffset::new(offset));
        self.editor.raw_selection().focus().offset().value()
    }
}

fn scalar_to_byte(text: &str, scalar: i32) -> usize {
    if scalar <= 0 {
        return 0;
    }
    text.char_indices()
        .nth(scalar as usize)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn scalar_to_utf16(text: &str, scalar: i32) -> u32 {
    if scalar <= 0 {
        return 0;
    }
    text.chars()
        .take(scalar as usize)
        .map(|ch| ch.len_utf16() as u32)
        .sum()
}

fn utf16_to_scalar(text: &str, utf16: u32) -> i32 {
    let mut units = 0u32;
    for (index, ch) in text.chars().enumerate() {
        if units >= utf16 {
            return index as i32;
        }
        units += ch.len_utf16() as u32;
    }
    text.chars().count() as i32
}

fn sanitize_single_line(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut in_line_break = false;
    for character in value.chars() {
        if matches!(character, '\r' | '\n') {
            if !in_line_break {
                result.push(' ');
                in_line_break = true;
            }
        } else {
            result.push(character);
            in_line_break = false;
        }
    }
    result
}

fn normalize_multiline(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
}

fn mask_text(text: &str) -> String {
    text.chars()
        .map(|ch| if ch == '\n' { '\n' } else { '•' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_needs_redraw_tracks_blink_and_scroll() {
        let mut input = Input::new("input".into());
        input.base_mut().pop_update_vertices();
        input.overlay_dirty = false;
        input.blink_reset = false;
        input.focused = false;
        input.caret_visible = false;
        assert!(!input.needs_redraw(1.0));

        input.focused = true;
        input.caret_blink_interval = 500.0;
        input.blink_epoch = 1.0;
        // Phase 0 at t=1.0 -> caret should be visible, flipping from false.
        assert!(input.needs_redraw(1.0));
        input.caret_visible = true;
        assert!(!input.needs_redraw(1.2));
        // Phase 1 at t=1.6 -> caret flips to hidden.
        assert!(input.needs_redraw(1.6));

        input.focused = false;
        input.caret_visible = false;
        input.target_scroll_x = 12.0;
        assert!(input.needs_redraw(1.6));
    }
}
