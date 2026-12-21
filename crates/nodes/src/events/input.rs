use moyu_core::traits::Event;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::nodes::{InputChangeSource, InputState};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[ts(export, optional_fields)]
pub enum InputEvent {
    Focus {
        state: InputState,
    },
    Blur {
        state: InputState,
    },
    Input {
        state: InputState,
    },
    Change {
        state: InputState,
        source: InputChangeSource,
    },
    SelectionChange {
        state: InputState,
    },
    CompositionStart {
        state: InputState,
    },
    CompositionUpdate {
        state: InputState,
    },
    CompositionEnd {
        state: InputState,
    },
}

impl Event for InputEvent {
    fn name(&self) -> &'static str {
        match self {
            Self::Focus { .. } => "focus",
            Self::Blur { .. } => "blur",
            Self::Input { .. } => "input",
            Self::Change { .. } => "change",
            Self::SelectionChange { .. } => "selectionChange",
            Self::CompositionStart { .. } => "compositionStart",
            Self::CompositionUpdate { .. } => "compositionUpdate",
            Self::CompositionEnd { .. } => "compositionEnd",
        }
    }
}
