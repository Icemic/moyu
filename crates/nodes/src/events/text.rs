use moyu_core::traits::{Event, PointerEventKind};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum TextEllipsisDirection {
    Inline,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextEllipsisRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextEllipsisPlacement {
    pub direction: TextEllipsisDirection,
    pub row: u32,
    pub rect: TextEllipsisRect,
    pub offset: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextLayoutEvent {
    pub text: String,
    pub width: u32,
    pub height: u32,
    pub end_cursor_position: (f32, f32),
    pub truncated: bool,
    pub ellipses: Vec<TextEllipsisPlacement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextInteractionEvent {
    pub id: String,
    pub kind: PointerEventKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
// #[ts(export, optional_fields)]
pub enum TextEvent {
    Start,
    Progress(f64),
    Finish,
    Layout(TextLayoutEvent),
    Interaction(TextInteractionEvent),
}

impl Event for TextEvent {
    fn name(&self) -> &'static str {
        match self {
            TextEvent::Start => "start",
            TextEvent::Progress(_) => "progress",
            TextEvent::Finish => "finish",
            TextEvent::Layout(_) => "textLayout",
            TextEvent::Interaction(_) => "interaction",
        }
    }
}
