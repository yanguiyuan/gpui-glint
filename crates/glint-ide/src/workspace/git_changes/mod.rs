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

impl ProjectFiles {
    pub(super) fn ensure_git_graph(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none() {
            let graph = cx.new(|cx| {
                let graph = GitGraph::new(cx)
                    .header_visible(false)
                    .background_visible(false);
                graph
            });
            cx.subscribe(&graph, |this, _, event: &GitGraphEvent, cx| match event {
                GitGraphEvent::CompareBranch(branch) => {
                    this.compare_branch = branch.clone();
                    this.refresh_graph(cx);
                }
                GitGraphEvent::SelectCommit(id) => {
                    this.load_commit(id.clone(), cx);
                    if this.history_file.is_some()
                        && let Some(path) = this.history_file_paths.get(id).cloned()
                    {
                        this.open_diff(CommitDiff::new(id.clone(), path), cx);
                    }
                }
                GitGraphEvent::OpenCommit(id) => {
                    this.open_commit_tab(id.clone(), cx);
                }
                GitGraphEvent::OpenFile { commit, path } => {
                    this.open_diff(CommitDiff::new(commit.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenComparedFile { base, path } => {
                    this.open_diff(CommitDiff::against_worktree(base.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenFilePreview { path } => {
                    this.open_from_diff(path, cx);
                }
                GitGraphEvent::RefreshFiles => this.load_graph(false, cx),
                GitGraphEvent::Refresh => this.refresh_graph(cx),
                GitGraphEvent::LoadMore => {
                    this.history_limit += git_project::DEFAULT_HISTORY_LIMIT;
                    this.load_graph(false, cx);
                }
                GitGraphEvent::ClearFileFilter => {
                    this.history_file = None;
                    this.history_file_paths.clear();
                    this.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
                    this.refresh_graph(cx);
                }
                GitGraphEvent::CloseRequested => {
                    this.mode = ExplorerMode::Tree;
                    if this.tree_refresh_pending {
                        this.tree_refresh_pending = false;
                        this.refresh_tree_silent(cx);
                    }
                    cx.notify();
                }
            })
            .detach();
            self.graph = Some(graph);
        }
    }

    pub fn show_git_graph(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Graph;
        self.git_log_bottom = false;
        self.ensure_git_graph(cx);
        if let Some(graph) = &self.graph {
            graph.update(cx, |g, cx| g.set_horizontal(false, cx));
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
        self.history_file = Some(path);
        self.history_file_paths.clear();
        self.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
        self.ensure_git_graph(cx);
        self.refresh_graph(cx);
        cx.notify();
    }

    pub fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        self.load_graph(true, cx);
    }

    /// Extend the history window without clearing rows that are already visible.
    pub(super) fn load_graph(&mut self, show_loading: bool, cx: &mut Context<Self>) {
        let (Some(root), Some(graph)) = (self.root.clone(), self.graph.clone()) else {
            return;
        };
        self.graph_task = None;
        let branch = self.compare_branch.clone();
        let limit = self.history_limit;
        let file_filter = self.history_file.clone();
        if show_loading {
            graph.update(cx, |graph, cx| graph.set_loading(cx));
        }
        let job = match crate::async_job::Job::start(async move {
            match file_filter {
                Some(path) => git_project::file_history_window(&root, &path, limit).await,
                None => git_project::graph_window(&root, branch, limit)
                    .await
                    .map(|data| (data, std::collections::HashMap::new())),
            }
        }) {
            Ok(job) => job,
            Err(error) => {
                graph.update(cx, |graph, cx| graph.set_error(error, cx));
                return;
            }
        };
        let graph = graph.downgrade();
        self.graph_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            match result {
                Ok((data, paths)) => {
                    let _ = weak.update(cx, |this, _| {
                        this.history_file_paths = paths;
                    });
                    let _ = graph.update(cx, |graph, cx| graph.set_data(data, cx));
                }
                Err(error) => {
                    let _ = graph.update(cx, |graph, cx| graph.set_error(error, cx));
                }
            }
        }));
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
            self.tree_git_task = None;
            self.has_git_changes = false;
            self.tree
                .update(cx, |view, cx| view.set_git_statuses(Default::default(), cx));
            return;
        }
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { workspace_diff::tree_git_statuses(&work_root) });
        self.tree_git_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_git_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(statuses) = result {
                    this.has_git_changes = statuses
                        .values()
                        .any(|status| *status != gpui_glint::components::TreeGitStatus::Ignored);
                    this.tree
                        .update(cx, |view, cx| view.set_git_statuses(statuses, cx));
                    cx.notify();
                }
            });
        }));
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
            self.tree_refresh_task = None;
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
        self.tree_refresh_task = None;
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
        } else if self.tree_git_task.is_none() {
            self.refresh_tree_git_status(cx);
        }
    }

}
