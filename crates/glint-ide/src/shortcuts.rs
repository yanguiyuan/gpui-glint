//! Shared IDE shortcut modifier types decoupled from `glint-agent`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefinitionModifier {
    Control,
    Shift,
    Alt,
    Platform,
}

impl Default for DefinitionModifier {
    /// macOS turns Ctrl+click into a secondary click, so ⌘ is the usable default there.
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Self::Platform
        } else {
            Self::Control
        }
    }
}

impl DefinitionModifier {
    pub const ALL: [Self; 4] = [Self::Control, Self::Shift, Self::Alt, Self::Platform];

    pub fn label(self) -> &'static str {
        match self {
            Self::Control => "Ctrl",
            Self::Shift => "Shift",
            Self::Alt => "Alt",
            Self::Platform if cfg!(target_os = "macos") => "⌘",
            Self::Platform => "Win",
        }
    }

    pub fn matches(self, modifiers: gpui::Modifiers) -> bool {
        modifiers.number_of_modifiers() == 1
            && match self {
                Self::Control => modifiers.control,
                Self::Shift => modifiers.shift,
                Self::Alt => modifiers.alt,
                Self::Platform => modifiers.platform,
            }
    }
}
