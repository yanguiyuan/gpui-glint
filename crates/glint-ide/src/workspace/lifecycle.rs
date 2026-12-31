//! Graceful service-level feature lifecycle management for `ProjectFiles`
//! implementing `crate::settings::ManagedFeature`.

use super::*;
use crate::settings::{FeatureToggles, ManagedFeature, WorkbenchSettings};

struct LspFeature;
struct GitAutoWatchFeature;
struct SplitEditorFeature;

impl ManagedFeature<ProjectFiles> for LspFeature {
    fn is_enabled(settings: &WorkbenchSettings) -> bool {
        settings.features.lsp_enabled
    }

    fn start(host: &mut ProjectFiles, _root: Option<&Path>, cx: &mut Context<ProjectFiles>) {
        host.warm_definitions(cx);
    }

    fn stop(host: &mut ProjectFiles, cx: &mut Context<ProjectFiles>) {
        host.servers.clear();
        host.definition_task = None;
        host.definition_hover = None;
        host.definition_error = None;
        host.symbol_outline_task = None;
        host.symbol_outline_lsp_task = None;
        host.symbol_outline_debounce = None;
        host.lsp_host.clear_all();
        host.lsp_view.update(cx, |view, cx| view.clear_all(cx));
        host.push_diagnostics_to_active_editor(cx);
    }
}

impl ManagedFeature<ProjectFiles> for GitAutoWatchFeature {
    fn is_enabled(settings: &WorkbenchSettings) -> bool {
        settings.features.git_auto_watch
    }

    fn start(host: &mut ProjectFiles, _root: Option<&Path>, cx: &mut Context<ProjectFiles>) {
        host.sync_changes_watcher(cx);
    }

    fn stop(host: &mut ProjectFiles, _cx: &mut Context<ProjectFiles>) {
        host.changes_watcher = None;
        host.changes_watch_task = None;
        host.changes_watch_pending = false;
        host.changes_watch_cooldown_until = None;
    }
}

impl ManagedFeature<ProjectFiles> for SplitEditorFeature {
    fn is_enabled(settings: &WorkbenchSettings) -> bool {
        settings.features.split_editor
    }

    fn start(_host: &mut ProjectFiles, _root: Option<&Path>, _cx: &mut Context<ProjectFiles>) {}

    fn stop(host: &mut ProjectFiles, _cx: &mut Context<ProjectFiles>) {
        host.split_pane = None;
    }
}

fn reconcile<F: ManagedFeature<ProjectFiles>>(
    host: &mut ProjectFiles,
    settings: &WorkbenchSettings,
    cx: &mut Context<ProjectFiles>,
) {
    let root = host.root.clone();
    if F::is_enabled(settings) {
        F::start(host, root.as_deref(), cx);
    } else {
        F::stop(host, cx);
    }
}

impl ProjectFiles {
    /// Apply updated `FeatureToggles` immediately via `ManagedFeature` coordinators.
    pub fn apply_feature_toggles(
        &mut self,
        features: &FeatureToggles,
        cx: &mut Context<Self>,
    ) {
        let settings = WorkbenchSettings {
            features: features.clone(),
            ..Default::default()
        };
        reconcile::<LspFeature>(self, &settings, cx);
        reconcile::<GitAutoWatchFeature>(self, &settings, cx);
        reconcile::<SplitEditorFeature>(self, &settings, cx);
        cx.notify();
    }
}
