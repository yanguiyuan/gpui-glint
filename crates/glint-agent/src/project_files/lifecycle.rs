//! Graceful service-level feature lifecycle management for `ProjectFiles`.

use super::*;
use crate::workbench_settings::FeatureToggles;

impl ProjectFiles {
    /// Apply updated `FeatureToggles` immediately:
    /// - Disabling LSP clears `servers`, aborting worker tasks & terminating child processes.
    /// - Disabling Git auto-watch drops the filesystem watcher & pending watch tasks.
    /// - Disabling Split Editor closes any open right split pane.
    /// - Re-enabling services restores them lazily without restarting the app.
    pub(crate) fn apply_feature_toggles(
        &mut self,
        features: &FeatureToggles,
        cx: &mut Context<Self>,
    ) {
        if !features.lsp_enabled {
            self.servers.clear();
            self.definition_task = None;
            self.definition_hover = None;
            self.definition_error = None;
            self.symbol_outline_task = None;
            self.lsp_ui.clear_all();
            self.push_diagnostics_to_active_editor(cx);
        } else {
            self.warm_definitions(cx);
        }

        if !features.git_auto_watch {
            self.changes_watcher = None;
            self.changes_watch_task = None;
            self.changes_watch_pending = false;
            self.changes_watch_cooldown_until = None;
        } else {
            self.sync_changes_watcher(cx);
        }

        if !features.split_editor {
            self.split_pane = None;
        }

        cx.notify();
    }
}
