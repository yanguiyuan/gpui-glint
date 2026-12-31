mod actions;
mod reload;

use super::*;

fn same_git_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| gpui_glint::paths::display_path(p).replace('\\', "/");
    let na = norm(a);
    let nb = norm(b);
    if cfg!(windows) {
        na.eq_ignore_ascii_case(&nb)
    } else {
        na == nb
    }
}

fn inventory_has_conflict(inv: &workspace_diff::Inventory, doc_path: &str) -> bool {
    let target = Path::new(doc_path);
    inv.conflict_labels
        .iter()
        .any(|label| same_git_path(&inv.root.join(label.as_str()), target))
}

struct ProjectGitHistoryLoader;

impl GitHistoryLoader for ProjectGitHistoryLoader {
    fn load_history(&self, query: GitHistoryQuery) -> GitHistoryFuture<GitHistoryLoadResult> {
        Box::pin(async move {
            let root = query.root;
            let branch = query.compare_branch;
            let limit = query.limit;
            let file_filter = query.file_filter;
            let job = crate::async_job::Job::start(async move {
                match file_filter {
                    Some(path) => {
                        git_project::file_history_window(&root, &path, limit)
                            .await
                            .map(|(data, file_paths)| GitHistoryLoadResult { data, file_paths })
                    }
                    None => git_project::graph_window(&root, branch, limit)
                        .await
                        .map(|data| GitHistoryLoadResult {
                            data,
                            file_paths: std::collections::HashMap::new(),
                        }),
                }
            })?;
            job.result().await
        })
    }

    fn load_commit_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> GitHistoryFuture<gpui_glint::components::GitCommitDetails> {
        Box::pin(async move {
            let job = crate::async_job::Job::start(async move {
                git_project::details(&root, &commit_id).await
            })?;
            job.result().await
        })
    }
}

impl ProjectFiles {
    pub(super) fn sync_git_history_bridge_item(&self, cx: &mut Context<Self>) {
        let Some(panel) = self.git_history.clone() else {
            return;
        };
        let bridge = self.bridge.clone();
        panel.update(cx, |panel, cx| {
            if let Some(bridge) = bridge {
                panel.register_leading_item(
                    GitHistoryToolbarItem::custom("switch-terminal", move |theme, _, _| {
                        let t = theme.tokens();
                        let bridge = bridge.clone();
                        div()
                            .id("project-bottom-switch-terminal")
                            .debug_selector(|| "project-bottom-switch-terminal".into())
                            .h(px(22.))
                            .px_2()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .cursor_pointer()
                            .text_color(rgb(t.text_muted))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                            // Opening the terminal reads ProjectFiles for background tasks
                            // and closes the log on success. Don't lease it via cx.listener.
                            .on_click(move |_, window, cx| {
                                bridge.open_bottom_terminal(window, cx);
                            })
                            .child(Icon::Shell.render(12.))
                            .child(div().text_size(px(11.5)).child("终端"))
                            .into_any_element()
                    })
                    .order(0),
                    cx,
                );
            } else {
                panel.unregister_leading_item("switch-terminal", cx);
            }
        });
    }

    pub(super) fn ensure_git_history(&mut self, cx: &mut Context<Self>) {
        if self.git_history.is_none() {
            let root = self.root.clone();
            let bottom = self.git_log_bottom;
            let panel = cx.new(|cx| {
                GitHistoryPanel::with_config(
                    GitHistoryPanelConfig {
                        root,
                        compare_branch: "master".into(),
                        page_size: git_project::DEFAULT_HISTORY_LIMIT,
                        horizontal: bottom,
                        show_header: bottom,
                        background_visible: bottom,
                        title: "Git 日志".into(),
                        panel_debug_selector: Some("project-bottom-git-log".into()),
                        close_debug_selector: Some("project-bottom-git-log-close".into()),
                        auto_load: false,
                        loader: Some(std::sync::Arc::new(ProjectGitHistoryLoader)),
                        ..Default::default()
                    },
                    cx,
                )
            });
            cx.subscribe(
                &panel,
                |this, _, event: &GitHistoryPanelEvent, cx| match event {
                    GitHistoryPanelEvent::CompareBranchChanged(_) => {}
                    GitHistoryPanelEvent::SelectCommit {
                        commit_id,
                        file_path,
                    } => {
                        if let Some(path) = file_path {
                            this.open_diff(CommitDiff::new(commit_id.clone(), path.clone()), cx);
                        }
                    }
                    GitHistoryPanelEvent::OpenCommit(id) => {
                        this.open_commit_tab(id.clone(), cx);
                    }
                    GitHistoryPanelEvent::OpenFile { commit, path } => {
                        this.open_diff(CommitDiff::new(commit.clone(), path.clone()), cx)
                    }
                    GitHistoryPanelEvent::OpenComparedFile { base, path } => {
                        this.open_diff(CommitDiff::against_worktree(base.clone(), path.clone()), cx)
                    }
                    GitHistoryPanelEvent::OpenFilePreview { path } => {
                        this.open_from_diff(path, cx);
                    }
                    GitHistoryPanelEvent::CloseRequested => {
                        if this.git_log_bottom {
                            this.toggle_git_log_bottom(cx);
                        } else {
                            this.mode = ExplorerMode::Tree;
                            if this.tree_refresh_pending {
                                this.tree_refresh_pending = false;
                                this.refresh_tree_silent(cx);
                            }
                            cx.notify();
                        }
                    }
                },
            )
            .detach();
            self.git_history = Some(panel);
            self.sync_git_history_bridge_item(cx);
        }
    }

    pub fn show_git_graph(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Graph;
        self.git_log_bottom = false;
        self.ensure_git_history(cx);
        self.sync_git_history_bridge_item(cx);
        if let Some(panel) = &self.git_history {
            panel.update(cx, |p, cx| {
                p.set_horizontal(false, cx);
                p.set_header_visible(false, cx);
                p.set_background_visible(false, cx);
            });
        }
        self.refresh_graph(cx);
        cx.notify();
    }

    pub fn select_tree_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.tree.update(cx, |view, cx| {
            view.set_selected_path(path, cx);
        });
    }

    pub fn show_file_history(&mut self, path: String, cx: &mut Context<Self>) {
        self.explorer_visible = true;
        self.mode = ExplorerMode::Graph;
        self.ensure_git_history(cx);
        self.sync_git_history_bridge_item(cx);
        if let Some(panel) = &self.git_history {
            panel.update(cx, |p, cx| {
                p.set_horizontal(false, cx);
                p.set_header_visible(false, cx);
                p.set_background_visible(false, cx);
                p.show_file_history(path, cx);
            });
        }
        cx.notify();
    }

    pub fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = &self.git_history {
            panel.update(cx, |p, cx| p.refresh(cx));
        }
    }

    pub fn show_changes(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Changes;
        if self.changes.is_none() {
            let changes = cx.new(|cx| {
                let panel = ChangeNavigation::new(cx)
                    .stage_controls(true)
                    .background_visible(false);
                panel
            });
            cx.subscribe(
                &changes,
                |this, changes, event: &ChangeNavigationEvent, cx| match event {
                    ChangeNavigationEvent::Select { path, staged } => {
                        let conflict = this
                            .root
                            .as_ref()
                            .and_then(|root| this.changes_by_root.get(root))
                            .and_then(|state| state.snapshot.as_ref())
                            .and_then(|snapshot| snapshot.conflict_label(path))
                            .map(str::to_owned)
                            .or_else(|| changes.read(cx).conflict_label(path).map(str::to_owned));
                        if let Some(label) = conflict {
                            this.open_conflict(path.clone(), label, cx);
                        } else {
                            this.open_worktree_diff(path.clone(), *staged, cx);
                        }
                    }
                    ChangeNavigationEvent::Stage { paths, staged } => {
                        if *staged
                            && let Some(root) = this.root.clone()
                            && let Some(snapshot) = this
                                .changes_by_root
                                .get(&root)
                                .and_then(|state| state.snapshot.as_ref())
                        {
                            let conflict_labels: Vec<String> = paths
                                .iter()
                                .filter_map(|p| snapshot.conflict_label(p).map(str::to_owned))
                                .collect();
                            if !conflict_labels.is_empty() {
                                this.stage_conflicts(root, conflict_labels, cx);
                                return;
                            }
                        }
                        this.queue_staging(StageSelection::Files(paths), *staged, cx)
                    }
                    ChangeNavigationEvent::StageGroup { layer, staged } => {
                        this.queue_staging(StageSelection::Group(*layer), *staged, cx)
                    }
                    ChangeNavigationEvent::StageDirectory {
                        path,
                        layer,
                        staged,
                    } => this.queue_staging(
                        StageSelection::Directory {
                            path,
                            layer: *layer,
                        },
                        *staged,
                        cx,
                    ),
                    ChangeNavigationEvent::ToggleDirectory { path, staged } => {
                        if let Some(root) = this.root.clone()
                            && let Some(state) = this.changes_by_root.get_mut(&root)
                        {
                            state.toggle_directory(path, *staged);
                            this.publish_changes(&root, true, cx);
                            cx.notify();
                        }
                    }
                    ChangeNavigationEvent::Open { path } => {
                        this.open_from_diff(path, cx);
                    }
                    ChangeNavigationEvent::Menu { path, position } => {
                        this.open_change_file_menu(PathBuf::from(path), *position, cx);
                    }
                    ChangeNavigationEvent::DirectoryMenu { path, position, .. } => {
                        this.open_change_directory_menu(path.clone(), *position, cx);
                    }
                },
            )
            .detach();
            self.changes = Some(changes);
            if let Some(root) = self.root.clone() {
                if !ssh_project::is_remote(&root) {
                    self.commit_state.update(cx, |state, cx| {
                        state.ensure_draft(&root, cx);
                    });
                }
                self.publish_changes(&root, true, cx);
            }
        }
        // Re-read on every switch: the worktree changes while the page stays open.
        self.refresh_changes(cx);
        self.sync_changes_watcher(cx);
        cx.notify();
    }

    pub fn refresh_tree_git_status(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            self.has_git_changes = false;
            self.tree
                .update(cx, |view, cx| view.set_git_statuses(Default::default(), cx));
            return;
        }
        self.tree
            .update(cx, |view, cx| view.refresh_git_statuses(cx));
    }

    pub fn refresh_tree_git_status_debounced(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(500));
        self.tree_git_debounce = Some(cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_git_debounce.take() {
                    task.detach();
                }
                if this.root.as_ref() == Some(&root) {
                    this.refresh_tree_git_status(cx);
                    this.reload_open_documents(cx);
                }
            });
        }));
    }

    pub(super) fn sync_changes_watcher(&mut self, cx: &mut Context<Self>) {
        // OS filesystem watcher threads wake async_channel from outside GPUI's
        // deterministic TestScheduler thread; skip starting them in unit tests.
        if cfg!(test) {
            return;
        }
        if !crate::settings::active_feature_toggles(cx).git_auto_watch {
            self.changes_watcher = None;
            self.changes_watch_task = None;
            self.changes_watch_pending = false;
            self.changes_watch_cooldown_until = None;
            return;
        }
        let target = self
            .visible
            .then(|| self.root.clone())
            .flatten()
            .filter(|root| !ssh_project::is_remote(root));
        let Some(root) = target else {
            self.changes_watcher = None;
            self.changes_watch_task = None;
            self.changes_watch_pending = false;
            self.tree_refresh_pending = false;
            return;
        };
        if self
            .changes_watcher
            .as_ref()
            .is_some_and(|watcher| watcher.root == root)
            && self.changes_watch_task.is_some()
        {
            return;
        }
        self.changes_watcher = None;
        self.changes_watch_task = None;
        self.changes_watch_pending = false;
        self.tree_refresh_pending = false;
        let Ok((watcher, wake_rx)) = crate::changes_watcher::ChangesWatcher::start(root.clone())
        else {
            return;
        };
        let signal = watcher.signal.clone();
        self.changes_watcher = Some(watcher);
        self.changes_watch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                if wake_rx.recv().await.is_err() {
                    break;
                }
                let mut total_events = 0usize;
                let mut bulk_touched = false;
                let mut tree_dirty = false;
                loop {
                    let (count, bulk, dirty) = signal.take();
                    total_events = total_events.saturating_add(count);
                    bulk_touched |= bulk;
                    tree_dirty |= dirty;
                    let delay =
                        crate::changes_watcher::debounce_for_batch(total_events, bulk_touched);
                    cx.background_executor().timer(delay).await;
                    if !signal.has_pending() {
                        break;
                    }
                }
                let wait = weak
                    .update(cx, |this, _| {
                        this.changes_watch_cooldown_until.and_then(|until| {
                            until.checked_duration_since(std::time::Instant::now())
                        })
                    })
                    .ok()
                    .flatten();
                if let Some(remaining) = wait {
                    cx.background_executor().timer(remaining).await;
                }
                if signal.has_pending() {
                    let (count, bulk, dirty) = signal.take();
                    tree_dirty |= dirty;
                    if bulk || count >= crate::changes_watcher::BURST_EVENT_THRESHOLD {
                        cx.background_executor()
                            .timer(crate::changes_watcher::BULK_DEBOUNCE)
                            .await;
                        let (_, _, more_dirty) = signal.take();
                        tree_dirty |= more_dirty;
                    }
                }
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if !this.visible || this.root.as_ref() != Some(&root) {
                            return false;
                        }
                        this.handle_watched_fs_change(tree_dirty, cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(super) fn handle_watched_fs_change(&mut self, tree_dirty: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.reload_open_documents(cx);
        if tree_dirty {
            if self.mode == ExplorerMode::Tree {
                self.refresh_tree_silent(cx);
            } else {
                self.tree_refresh_pending = true;
            }
        }
        if self.mode == ExplorerMode::Changes {
            let state_busy = self
                .changes_by_root
                .get(&root)
                .is_some_and(|state| state.busy());
            if self.changes_task.is_some()
                || state_busy
                || self.stash_action_task.is_some()
                || self.change_action_task.is_some()
                || self.commit_state.read(cx).is_committing()
            {
                self.changes_watch_pending = true;
                return;
            }
            self.changes_watch_pending = false;
            self.refresh_changes_inner(true, cx);
        } else if !self.tree.read(cx).is_git_status_loading() {
            self.refresh_tree_git_status(cx);
        }
    }

}
