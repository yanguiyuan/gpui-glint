//! Project root switching, review marker binding, and bottom Git Log panel toggles.

use super::*;

impl ProjectFiles {
    pub fn set_review_markers(
        &mut self,
        markers: Vec<DiffReviewMarker>,
        cx: &mut Context<Self>,
    ) {
        let mut grouped: std::collections::HashMap<String, Vec<DiffReviewMarker>> =
            Default::default();
        for marker in markers {
            let key = marker.file_path.replace('\\', "/");
            grouped.entry(key).or_default().push(marker);
        }
        self.review_markers = grouped;
        self.sync_review_annotations_to_open_diffs(cx);
        cx.notify();
    }

    pub(super) fn review_annotations_for_diff_path(
        &self,
        diff_path: &str,
    ) -> Vec<gpui_glint::components::DiffLineAnnotation> {
        let rel_key = gpui_glint::paths::display_relative_path(diff_path, self.root.as_deref())
            .replace('\\', "/");
        let norm_path = diff_path.replace('\\', "/");
        let Some(markers) = self
            .review_markers
            .get(&rel_key)
            .or_else(|| self.review_markers.get(&norm_path))
        else {
            return Vec::new();
        };
        markers
            .iter()
            .map(|m| gpui_glint::components::DiffLineAnnotation {
                id: m.id.clone().into(),
                rule_id: m.rule_id.clone().into(),
                title: m.title.clone().into(),
                message: m.message.clone().into(),
                suggestion: m.suggestion.clone().map(Into::into),
                line: m.line,
                severity: match m.severity {
                    ReviewMarkerSeverity::Error => {
                        gpui_glint::components::DiffAnnotationSeverity::Error
                    }
                    ReviewMarkerSeverity::Warning => {
                        gpui_glint::components::DiffAnnotationSeverity::Warning
                    }
                    ReviewMarkerSeverity::Info => {
                        gpui_glint::components::DiffAnnotationSeverity::Info
                    }
                },
            })
            .collect()
    }

    pub(super) fn sync_review_annotations_to_open_diffs(&self, cx: &mut Context<Self>) {
        for doc in &self.documents {
            if let DocumentView::Diff(diff) = &doc.view
                && let Some(card) = &diff.card
            {
                let annotations = self.review_annotations_for_diff_path(&diff.path);
                card.update(cx, |c, cx| c.set_line_annotations(annotations, cx));
            }
        }
    }

    pub fn open_worktree_diff_for_review(
        &mut self,
        rel_path: String,
        staged: bool,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let normalized = rel_path.replace('\\', "/");
        let root_ref = self.root.as_deref();
        let find_in_layer = |layer_staged: bool| -> Option<String> {
            self.root
                .as_ref()
                .and_then(|root| self.changes_by_root.get(root))
                .and_then(|state| state.snapshot.as_ref())
                .and_then(|snapshot| {
                    snapshot.layer_file_paths(layer_staged).into_iter().find(|p| {
                        let rel = gpui_glint::paths::display_relative_path(p, root_ref)
                            .replace('\\', "/");
                        rel == normalized || p.replace('\\', "/") == normalized
                    })
                })
        };
        let matched = find_in_layer(staged)
            .map(|p| (p, staged))
            .or_else(|| find_in_layer(!staged).map(|p| (p, !staged)));
        if let Some((exact, matched_staged)) = matched {
            self.pending_review_reveal = Some((normalized.clone(), line));
            self.open_worktree_diff(exact, matched_staged, cx);
            // If the DiffCard is already loaded (tab already open), sync annotations & reveal now.
            if let Some(doc) = self.active.and_then(|i| self.documents.get(i))
                && let DocumentView::Diff(diff) = &doc.view
                && let Some(card) = diff.card.clone()
            {
                let annotations = self.review_annotations_for_diff_path(&diff.path);
                card.update(cx, |c, cx| {
                    c.set_line_annotations(annotations, cx);
                    c.reveal_new_line(line, true, cx);
                });
                self.pending_review_reveal = None;
            }
        } else {
            self.open_file_at_line(rel_path, line, cx);
        }
    }

    pub fn is_git_log_bottom_open(&self) -> bool {
        self.git_log_bottom
    }

    pub fn show_bottom_git_log_at_commit(&mut self, id: String, cx: &mut Context<Self>) {
        self.git_log_bottom = true;
        self.git_log_closing_until = None;
        self.ensure_git_history(cx);
        self.sync_git_history_bridge_item(cx);
        if let Some(panel) = self.git_history.clone() {
            panel.update(cx, |p, cx| {
                p.set_horizontal(true, cx);
                p.set_header_visible(true, cx);
                p.set_background_visible(true, cx);
                p.select_commit(&id, cx);
                p.refresh(cx);
            });
        }
        if self.mode == ExplorerMode::Graph {
            self.mode = ExplorerMode::Tree;
        }
        if let Some(bridge) = self.bridge.clone() {
            cx.defer(move |cx| bridge.hide_bottom_terminal(cx));
        }
        cx.notify();
    }

    pub fn close_git_log_bottom(&mut self, cx: &mut Context<Self>) {
        if !self.git_log_bottom && self.git_log_closing_until.is_none() {
            return;
        }
        self.git_log_bottom = false;
        self.git_log_resize = None;
        self.git_log_closing_until = None;
        if let Some(panel) = &self.git_history {
            panel.update(cx, |p, cx| {
                p.set_horizontal(false, cx);
                p.set_header_visible(false, cx);
                p.set_background_visible(false, cx);
            });
        }
        cx.notify();
    }

    pub fn toggle_git_log_bottom(&mut self, cx: &mut Context<Self>) {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(200);
        self.git_log_bottom = !self.git_log_bottom;
        if self.git_log_bottom {
            self.git_log_closing_until = None;
            self.ensure_git_history(cx);
            self.sync_git_history_bridge_item(cx);
            if let Some(panel) = &self.git_history {
                panel.update(cx, |p, cx| {
                    p.set_horizontal(true, cx);
                    p.set_header_visible(true, cx);
                    p.set_background_visible(true, cx);
                });
            }
            if self.mode == ExplorerMode::Graph {
                self.mode = ExplorerMode::Tree;
            }
            self.refresh_graph(cx);
            if let Some(bridge) = self.bridge.clone() {
                cx.defer(move |cx| bridge.hide_bottom_terminal(cx));
            }
        } else {
            self.git_log_resize = None;
            self.git_log_closing_until = Some(std::time::Instant::now() + CLOSE);
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(CLOSE).await;
                let _ = weak.update(cx, |this, cx| {
                    this.git_log_closing_until = None;
                    if !this.git_log_bottom
                        && let Some(panel) = &this.git_history
                    {
                        panel.update(cx, |p, cx| {
                            p.set_horizontal(false, cx);
                            p.set_header_visible(false, cx);
                            p.set_background_visible(false, cx);
                        });
                    }
                    cx.notify();
                });
            })
            .detach();
            if let Some(bridge) = self.bridge.clone() {
                cx.defer(move |cx| bridge.notify_host(cx));
            }
        }
        cx.notify();
    }

    pub(super) fn show_bottom_git_log(&self) -> bool {
        self.git_log_bottom
            || self
                .git_log_closing_until
                .is_some_and(|until| until > std::time::Instant::now())
    }

    pub fn set_bridge(&mut self, bridge: crate::bridge::AgentBridgeHandle) {
        self.bridge = Some(bridge);
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        self.status_breadcrumb
            .update(cx, |breadcrumb, _| breadcrumb.clear_directory_cache());
        self.format_task = None;
        self.git_history = None;
        self.changes = None;
        self.changes_task = None;
        self.changes_watcher = None;
        self.changes_watch_task = None;
        self.changes_watch_cooldown_until = None;
        self.changes_watch_pending = false;
        self.stashes.clear();
        self.expanded_stashes.clear();
        self.stash_files_cache.clear();
        self.stash_files_loading.clear();
        self.stash_files_errors.clear();
        self.stash_files_tasks.clear();
        self.tree_refresh_pending = false;
        self.file_reload_task = None;
        self.file_reload_pending = false;
        self.diff_reload_task = None;
        self.diff_reload_pending = false;
        self.tree_git_debounce = None;
        self.has_git_changes = false;
        self.search.clear_for_root(cx);
        self.tree
            .update(cx, |view, cx| view.set_root(Some(root.clone()), cx));
        self.commit_state.update(cx, |state, cx| {
            state.reset_for_root(Some(&root), cx);
        });
        self.definition_task = None;
        self.definition_error = None;
        for document in &self.documents {
            if let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| view.set_active(false, cx));
            }
        }
        self.documents.clear();
        self.recent_files.clear();
        self.split_pane = None;
        self.quick_picker = None;
        self.symbol_outline_task = None;
        self.symbol_outline_lsp_task = None;
        self.symbol_outline_debounce = None;
        self.symbol_outline_sync_key = None;
        self.symbol_outline.update(cx, |v, cx| v.clear(cx));
        self.lsp_host.clear_all();
        self.lsp_view.update(cx, |view, cx| {
            view.clear_all(cx);
            view.set_root(Some(root.clone()), cx);
        });
        self.notifications.reset_lsp_tracking();
        self.p2.reset_project();
        self.branch_history.reset_project();
        self.back.clear();
        self.forward.clear();
        self.active = None;
        self.tab_menu = None;
        self.change_menu = None;
        self.change_action = None;
        self.refresh(cx);
        self.refresh_branch_list(cx);
        match self.mode {
            ExplorerMode::Graph => self.show_git_graph(cx),
            ExplorerMode::Changes => self.show_changes(cx),
            ExplorerMode::Search => {
                let query = self.search.last_input_value.clone();
                if !query.trim().is_empty() {
                    self.run_sidebar_search(query, cx);
                }
            }
            ExplorerMode::Tree => {}
        }
        self.sync_changes_watcher(cx);
        self.check_windows_defender_for_root(root, false, cx);
    }
}
