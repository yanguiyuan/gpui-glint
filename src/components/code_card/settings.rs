//! Global editor feature toggles read directly by `CodeCard` instances without prop drilling.

use gpui::{App, Global};
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// User-configurable editor capabilities that take effect immediately across all
/// open `CodeCard` editors when updated via `cx.set_global(...)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorFeatureSettings {
    #[serde(default = "default_true")]
    pub auto_close_pairs: bool,
    #[serde(default = "default_true")]
    pub match_brackets: bool,
    #[serde(default = "default_true")]
    pub highlight_symbol_occurrences: bool,
    #[serde(default = "default_true")]
    pub overview_ruler: bool,
    #[serde(default = "default_true")]
    pub multi_cursor: bool,
}

impl Default for EditorFeatureSettings {
    fn default() -> Self {
        Self {
            auto_close_pairs: true,
            match_brackets: true,
            highlight_symbol_occurrences: true,
            overview_ruler: true,
            multi_cursor: true,
        }
    }
}

impl Global for EditorFeatureSettings {}

pub(super) fn active_editor_settings(cx: &App) -> EditorFeatureSettings {
    cx.try_global::<EditorFeatureSettings>()
        .copied()
        .unwrap_or_default()
}
