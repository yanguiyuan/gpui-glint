//! Centralized workbench settings, feature toggles, and managed-feature lifecycle trait.

use gpui::{App, Global};
use gpui_glint::components::EditorFeatureSettings;
use serde::{Deserialize, Serialize};
use std::path::Path;

fn default_true() -> bool {
    true
}

/// Service-level and UI-level feature switches managed from the Settings page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeatureToggles {
    /// Enable stdio language-server sessions (definition, references, diagnostics, intelligence).
    /// Disabling immediately terminates active LSP child processes and falls back to local parsing.
    #[serde(default = "default_true")]
    pub lsp_enabled: bool,
    /// Enable filesystem watcher for automatic Git changes & file-tree refresh.
    #[serde(default = "default_true")]
    pub git_auto_watch: bool,
    /// Enable local host CPU & memory usage pill in the Projects topbar.
    #[serde(default = "default_true")]
    pub system_metrics_bar: bool,
    /// Enable side-by-side Split Editor pane controls.
    #[serde(default = "default_true")]
    pub split_editor: bool,
    /// Enable AI collaboration actions in the editor tab bar and context menus.
    #[serde(default = "default_true")]
    pub ai_editor_actions: bool,
}

impl Default for FeatureToggles {
    fn default() -> Self {
        Self {
            lsp_enabled: true,
            git_auto_watch: true,
            system_metrics_bar: true,
            split_editor: true,
            ai_editor_actions: true,
        }
    }
}

/// Unified persisted workbench settings exposed as a GPUI `Global`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchSettings {
    #[serde(default)]
    pub editor: EditorFeatureSettings,
    #[serde(default)]
    pub features: FeatureToggles,
}

impl Global for WorkbenchSettings {}

/// Uniform lifecycle contract for toggleable IDE background services.
pub trait ManagedFeature<Host> {
    fn is_enabled(settings: &WorkbenchSettings) -> bool;
    fn start(host: &mut Host, root: Option<&Path>, cx: &mut gpui::Context<Host>);
    fn stop(host: &mut Host, cx: &mut gpui::Context<Host>);
}

pub fn active_workbench_settings(cx: &App) -> WorkbenchSettings {
    cx.try_global::<WorkbenchSettings>()
        .cloned()
        .unwrap_or_default()
}

pub fn active_feature_toggles(cx: &App) -> FeatureToggles {
    cx.try_global::<WorkbenchSettings>()
        .map(|s| s.features.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbench_settings_defaults_and_partial_deserialization_work() {
        let defaults = WorkbenchSettings::default();
        assert!(defaults.editor.auto_close_pairs);
        assert!(defaults.editor.match_brackets);
        assert!(defaults.editor.highlight_symbol_occurrences);
        assert!(defaults.editor.overview_ruler);
        assert!(defaults.editor.multi_cursor);
        assert!(defaults.features.lsp_enabled);
        assert!(defaults.features.git_auto_watch);
        assert!(defaults.features.system_metrics_bar);
        assert!(defaults.features.split_editor);
        assert!(defaults.features.ai_editor_actions);

        let parsed: WorkbenchSettings =
            serde_json::from_str(r#"{"features":{"lsp_enabled":false}}"#).unwrap();
        assert!(!parsed.features.lsp_enabled);
        assert!(parsed.features.git_auto_watch);
        assert!(parsed.editor.match_brackets);
    }
}
