use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::traits::Event;

/// Operating system light/dark color scheme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SystemTheme {
    Light,
    Dark,
}

/// Snapshot of the operating system appearance settings exposed to skins and scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemAppearance {
    pub theme: Option<SystemTheme>,
    pub accent_color: Option<String>,
}

/// Event dispatched when the cached [`SystemAppearance`] changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemAppearanceEvent {
    pub theme: Option<SystemTheme>,
    pub accent_color: Option<String>,
}

impl From<SystemAppearance> for SystemAppearanceEvent {
    fn from(value: SystemAppearance) -> Self {
        Self {
            theme: value.theme,
            accent_color: value.accent_color,
        }
    }
}

impl Event for SystemAppearanceEvent {
    fn name(&self) -> &'static str {
        "systemAppearanceChanged"
    }
}
