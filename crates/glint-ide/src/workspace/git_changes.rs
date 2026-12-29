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
                let mut graph = GitGraph::new(cx)
                    .header_visible(false)
                    .background_visible(false);
                graph.set_theme(self.theme, cx);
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
                let mut panel = ChangeNavigation::new(cx)
                    .stage_controls(true)
                    .background_visible(false);
                panel.set_theme(self.theme, cx);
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
                        state.ensure_draft(&root, self.theme, cx);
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

    pub fn reload_open_documents(&mut self, cx: &mut Context<Self>) {
        self.reload_open_clean_files(cx);
        self.reload_open_live_diffs(cx);
    }

    pub(super) fn reload_open_live_diffs(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.diff_reload_task.is_some() {
            self.diff_reload_pending = true;
            return;
        }
        enum LiveDiffTarget {
            Worktree { id: u64, path: String, staged: bool },
            Branch { id: u64, base: String, path: String },
            Conflict { id: u64, path: String },
        }
        enum LiveReloadOutcome {
            Diff {
                id: u64,
                next_commit: Option<&'static str>,
                result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
            },
            DowngradeConflict {
                id: u64,
                commit: &'static str,
                result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
            },
        }
        let targets: Vec<LiveDiffTarget> = self
            .documents
            .iter()
            .filter_map(|doc| match &doc.view {
                DocumentView::Diff(diff) => {
                    if !diff.is_live_worktree() {
                        return None;
                    }
                    if let Some(base) = &diff.base {
                        Some(LiveDiffTarget::Branch {
                            id: doc.id,
                            base: base.clone(),
                            path: diff.path.clone(),
                        })
                    } else {
                        Some(LiveDiffTarget::Worktree {
                            id: doc.id,
                            path: diff.path.clone(),
                            staged: diff.commit == "已暂存",
                        })
                    }
                }
                DocumentView::Conflict { .. } => Some(LiveDiffTarget::Conflict {
                    id: doc.id,
                    path: doc.path.clone(),
                }),
                DocumentView::File(_) | DocumentView::Commit(_) => None,
            })
            .collect();
        if targets.is_empty() {
            self.diff_reload_pending = false;
            return;
        }
        self.diff_reload_pending = false;
        let work_root = root.clone();
        let Ok(job) = crate::async_job::Job::start(async move {
            let need_inventory = targets.iter().any(|target| {
                matches!(
                    target,
                    LiveDiffTarget::Worktree { .. } | LiveDiffTarget::Conflict { .. }
                )
            });
            let inventory = if need_inventory {
                Some(workspace_diff::inventory(&work_root))
            } else {
                None
            };
            let mut results = Vec::with_capacity(targets.len());
            for target in targets {
                match target {
                    LiveDiffTarget::Worktree { id, path, staged } => {
                        let (next_commit, result) = match inventory.as_ref() {
                            Some(Ok(inv)) => match inv
                                .sources
                                .values()
                                .find(|source| same_git_path(&source.path, Path::new(&path)))
                            {
                                Some(source) => {
                                    let (effective_staged, next_commit) =
                                        if !staged && !source.unstaged && source.staged {
                                            (true, Some("已暂存"))
                                        } else if staged && !source.staged && source.unstaged {
                                            (false, Some("工作区"))
                                        } else {
                                            (staged, None)
                                        };
                                    let loaded = workspace_diff::load_with_options(
                                        &source.for_layer(effective_staged),
                                        false,
                                    )
                                    .map(|change| change.lines());
                                    (next_commit, loaded)
                                }
                                None => (None, Ok(Vec::new())),
                            },
                            Some(Err(error)) => {
                                (None, Err(workspace_diff::LoadError::Other(error.clone())))
                            }
                            None => (None, Ok(Vec::new())),
                        };
                        results.push(LiveReloadOutcome::Diff {
                            id,
                            next_commit,
                            result,
                        });
                    }
                    LiveDiffTarget::Branch { id, base, path } => {
                        let result = git_project::branch_file_diff(&work_root, &base, &path).await;
                        results.push(LiveReloadOutcome::Diff {
                            id,
                            next_commit: None,
                            result,
                        });
                    }
                    LiveDiffTarget::Conflict { id, path } => {
                        let Some(Ok(inv)) = inventory.as_ref() else {
                            continue;
                        };
                        if inventory_has_conflict(inv, &path) {
                            continue;
                        }
                        let source = inv
                            .sources
                            .values()
                            .find(|source| same_git_path(&source.path, Path::new(&path)));
                        let (effective_staged, commit) = match source {
                            Some(src) if src.staged && !src.unstaged => (true, "已暂存"),
                            _ => (false, "工作区"),
                        };
                        let result = match source {
                            Some(src) => workspace_diff::load_with_options(
                                &src.for_layer(effective_staged),
                                false,
                            )
                            .map(|change| change.lines()),
                            None => Ok(Vec::new()),
                        };
                        results.push(LiveReloadOutcome::DowngradeConflict { id, commit, result });
                    }
                }
            }
            Ok(results)
        }) else {
            return;
        };
        self.diff_reload_task = Some(cx.spawn(async move |weak, cx| {
            let results = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.diff_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(results) = results {
                    for outcome in results {
                        match outcome {
                            LiveReloadOutcome::Diff {
                                id,
                                next_commit,
                                result,
                            } => {
                                let duplicate = next_commit.is_some_and(|commit| {
                                    this.documents
                                        .iter()
                                        .find(|doc| doc.id == id)
                                        .and_then(|doc| match &doc.view {
                                            DocumentView::Diff(diff) => Some(diff.path.as_str()),
                                            _ => None,
                                        })
                                        .is_some_and(|path| {
                                            this.documents.iter().any(|other| {
                                                other.id != id
                                                    && matches!(
                                                        &other.view,
                                                        DocumentView::Diff(d)
                                                            if d.commit == commit && d.path == path
                                                    )
                                            })
                                        })
                                });
                                if let Some(document) =
                                    this.documents.iter_mut().find(|document| document.id == id)
                                    && let DocumentView::Diff(diff) = &mut document.view
                                {
                                    if let Some(commit) = next_commit
                                        && !duplicate
                                        && diff.commit != commit
                                    {
                                        diff.commit = commit.to_owned();
                                        // Recreate the DiffCard so its right-column header ("工作区" / "已暂存") updates too.
                                        diff.card = None;
                                    }
                                    diff.set_result(
                                        result,
                                        this.theme,
                                        this.diff_style,
                                        this.diff_soft_wrap,
                                        true,
                                        cx,
                                    );
                                }
                            }
                            LiveReloadOutcome::DowngradeConflict { id, commit, result } => {
                                this.downgrade_conflict_tab_to_diff(id, commit, result, cx);
                            }
                        }
                    }
                    cx.notify();
                }
                if this.diff_reload_pending {
                    this.diff_reload_pending = false;
                    this.reload_open_live_diffs(cx);
                }
            });
        }));
    }

    fn downgrade_conflict_tab_to_diff(
        &mut self,
        id: u64,
        commit: &'static str,
        result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.documents.iter().position(|document| {
            document.id == id && matches!(document.view, DocumentView::Conflict { .. })
        }) else {
            return;
        };
        let path = self.documents[index].path.clone();
        let existing_diff_id = self.documents.iter().find_map(|other| {
            if other.id == id {
                return None;
            }
            match &other.view {
                DocumentView::Diff(diff)
                    if diff.commit == commit
                        && same_git_path(Path::new(&diff.path), Path::new(&path)) =>
                {
                    Some(other.id)
                }
                _ => None,
            }
        });
        if let Some(existing_id) = existing_diff_id {
            let was_active = self.active == Some(index);
            if let Some(existing) = self.documents.iter_mut().find(|doc| doc.id == existing_id)
                && let DocumentView::Diff(diff) = &mut existing.view
            {
                diff.set_result(
                    result,
                    self.theme,
                    self.diff_style,
                    self.diff_soft_wrap,
                    true,
                    cx,
                );
            }
            self.close(index, cx);
            if was_active
                && let Some(new_idx) = self.documents.iter().position(|doc| doc.id == existing_id)
            {
                self.activate(new_idx, cx);
            }
            return;
        }

        let mut diff = CommitDiff::new(commit.to_owned(), path);
        diff.set_result(
            result,
            self.theme,
            self.diff_style,
            self.diff_soft_wrap,
            true,
            cx,
        );
        self.documents[index].view = DocumentView::Diff(diff);
        self.documents[index]._task = None;
    }

    pub fn reload_open_clean_files(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.file_reload_task.is_some() {
            self.file_reload_pending = true;
            return;
        }
        let targets: Vec<(u64, String, String, gpui::WeakEntity<FilePreview>)> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let DocumentView::File(view) = &doc.view else {
                    return None;
                };
                let preview = view.read(cx);
                if preview.is_dirty(cx) {
                    return None;
                }
                let current = preview.saved_content().map(str::to_owned)?;
                Some((doc.id, doc.path.clone(), current, view.downgrade()))
            })
            .collect();
        if targets.is_empty() {
            self.file_reload_pending = false;
            return;
        }
        self.file_reload_pending = false;
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            let mut updates = Vec::new();
            for (id, path, previous, view) in targets {
                let result = read(Target {
                    root: Some(work_root.clone()),
                    path: path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                if let Ok((_, _, Loaded::File(content))) = result
                    && content != previous
                {
                    updates.push((id, path, content, view));
                }
            }
            updates
        });
        let blame_root = (!ssh_project::is_remote(&root)).then(|| root.clone());
        self.file_reload_task = Some(cx.spawn(async move |weak, cx| {
            let updates = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.file_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                for (id, path, content, doc_view) in updates {
                    if !this.documents.iter().any(|doc| doc.id == id) {
                        continue;
                    }
                    let reloaded = doc_view
                        .update(cx, |view, cx| {
                            view.reload_file_if_clean(content.clone(), cx)
                        })
                        .unwrap_or(false);
                    if reloaded
                        && !path.is_empty()
                        && let Some(blame_root) = blame_root.clone()
                        && let Ok(job) = crate::async_job::Job::start(async move {
                            git_project::blame(&blame_root, &path).await
                        })
                    {
                        cx.spawn(async move |_, cx| {
                            if let Ok(entries) = job.result().await {
                                let notes: Vec<SharedString> =
                                    entries.iter().map(|e| e.text.clone().into()).collect();
                                let targets: Vec<Option<SharedString>> = entries
                                    .into_iter()
                                    .map(|e| e.commit.map(Into::into))
                                    .collect();
                                let _ = doc_view.update(cx, |view, cx| {
                                    view.set_line_annotations(&content, notes, cx);
                                    view.set_line_annotation_targets(&content, targets, cx);
                                });
                            }
                        })
                        .detach();
                    }
                }
                if this.file_reload_pending {
                    this.file_reload_pending = false;
                    this.reload_open_clean_files(cx);
                }
            });
        }));
    }

    pub(super) fn refresh_tree_silent(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root))
        else {
            return;
        };
        if self.task.is_some() || self.tree_refresh_task.is_some() {
            self.tree_refresh_pending = true;
            return;
        }
        self.tree_refresh_pending = false;
        let root_path = root.to_string_lossy().into_owned();
        let expanded_dirs = self.tree.read(cx).expanded_directory_paths();
        let work_root = root.clone();
        let work_root_path = root_path.clone();
        let started = std::time::Instant::now();
        let work = cx.background_executor().spawn(async move {
            let root_result = read(Target {
                root: Some(work_root.clone()),
                path: work_root_path,
                line: None,
                end_line: None,
            })
            .await;
            let Ok((_, _, Loaded::Directory(root_entries, root_truncated))) = root_result else {
                return None;
            };
            let mut refreshed_folders = Vec::with_capacity(expanded_dirs.len());
            for dir_path in expanded_dirs {
                let res = read(Target {
                    root: Some(work_root.clone()),
                    path: dir_path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                let value = match res {
                    Ok((_, _, Loaded::Directory(entries, truncated))) => Some((entries, truncated)),
                    _ => None,
                };
                refreshed_folders.push((dir_path, value));
            }
            Some((root_entries, root_truncated, refreshed_folders))
        });
        self.tree_refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_refresh_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                let cooldown = crate::changes_watcher::cooldown_for_refresh(started.elapsed());
                let next_until = std::time::Instant::now() + cooldown;
                this.changes_watch_cooldown_until = Some(
                    this.changes_watch_cooldown_until
                        .map_or(next_until, |existing| existing.max(next_until)),
                );
                if let Some((root_entries, root_truncated, refreshed_folders)) = result {
                    this.tree.update(cx, |view, cx| {
                        view.apply_directory_refresh(
                            &root_path,
                            root_entries,
                            root_truncated,
                            refreshed_folders,
                            cx,
                        );
                    });
                }
                if this.tree_refresh_pending {
                    this.tree_refresh_pending = false;
                    if let Some(watcher) = &this.changes_watcher {
                        watcher.wake_tree();
                    }
                }
            });
        }));
    }

    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.refresh_changes_inner(false, cx);
    }

    pub(super) fn refresh_changes_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        self.refresh_tree_git_status(cx);
        self.refresh_stashes(cx);
        if let Some(root) = self.root.clone() {
            self.commit_state.update(cx, |state, cx| {
                state.refresh_summary(root, cx);
            });
        }
        let (Some(root), Some(changes)) = (self.root.clone(), self.changes.clone()) else {
            return;
        };
        if ssh_project::is_remote(&root) {
            changes.update(cx, |changes, cx| {
                changes.set_error(
                    "SSH 项目暂不支持工作区变更列表，请在终端执行 git status".into(),
                    cx,
                )
            });
            return;
        }
        let state = self.changes_by_root.entry(root.clone()).or_default();
        if state.busy() {
            state.staging.refresh_pending = true;
            return;
        }
        state.staging.refresh_pending = false;
        if !silent {
            changes.update(cx, |changes, cx| changes.set_loading(cx));
        }
        let started = std::time::Instant::now();
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { ChangeSnapshot::read(&work_root) });
        self.changes_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.changes_task.take() {
                    task.detach();
                }
                let cooldown = crate::changes_watcher::cooldown_for_refresh(started.elapsed());
                this.changes_watch_cooldown_until = Some(std::time::Instant::now() + cooldown);
                match result {
                    Ok(snapshot) => {
                        let has_resolved_conflict_tab = this.documents.iter().any(|doc| {
                            matches!(doc.view, DocumentView::Conflict { .. })
                                && snapshot.conflict_label(&doc.path).is_none()
                        });
                        this.changes_by_root
                            .entry(root.clone())
                            .or_default()
                            .snapshot = Some(snapshot);
                        this.publish_changes(&root, true, cx);
                        if has_resolved_conflict_tab {
                            this.reload_open_live_diffs(cx);
                        }
                    }
                    Err(error) => changes.update(cx, |changes, cx| changes.set_error(error, cx)),
                }
                if this.changes_watch_pending {
                    this.changes_watch_pending = false;
                    if let Some(watcher) = &this.changes_watcher {
                        watcher.wake();
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn publish_changes(&self, root: &Path, rows_changed: bool, cx: &mut Context<Self>) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        let (Some(changes), Some(state)) = (self.changes.as_ref(), self.changes_by_root.get(root))
        else {
            return;
        };
        changes.update(cx, |changes, cx| {
            if rows_changed && let Some(snapshot) = &state.snapshot {
                changes.set_rows(snapshot.tree_rows(&state.collapsed_directories), cx);
            }
            changes.set_stage_intents(state.intents(), cx);
        });
    }

    pub(super) fn stage_conflicts(&mut self, root: PathBuf, labels: Vec<String>, cx: &mut Context<Self>) {
        if self.commit_state.read(cx).is_committing() {
            return;
        }
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            for label in &labels {
                crate::merge_conflicts::stage_resolved(&work_root, label)?;
            }
            Ok::<(), String>(())
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.refresh_changes(cx),
                    Err(error) => {
                        if let Some(state) = this.changes_by_root.get_mut(&root) {
                            state.error = Some(error);
                        }
                        this.publish_changes(&root, false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn queue_staging(
        &mut self,
        selection: StageSelection<'_>,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        if self.commit_state.read(cx).is_committing() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(state) = self.changes_by_root.get_mut(&root) else {
            return;
        };
        state.enqueue(selection, staged);
        if state.busy() {
            state.error = None;
            state.staging.refresh_pending |= self.changes_task.take().is_some();
            if state.staging.debounce.is_none() && state.staging.task.is_none() {
                let timer = cx.background_executor().timer(Duration::from_millis(80));
                let queued_root = root.clone();
                state.staging.debounce = Some(cx.spawn(async move |weak, cx| {
                    timer.await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(task) = this
                            .changes_by_root
                            .get_mut(&queued_root)
                            .and_then(|state| state.staging.debounce.take())
                        {
                            task.detach();
                        }
                        this.start_stage_batch(queued_root, cx);
                    });
                }));
            }
        } else if state.staging.refresh_pending {
            self.refresh_changes(cx);
        }
        self.publish_changes(&root, false, cx);
        cx.notify();
    }

    pub(super) fn start_stage_batch(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(state) = self.changes_by_root.get_mut(&root) else {
            return;
        };
        let Some((staged, sources)) = state.take_batch() else {
            if self.root.as_ref() == Some(&root) {
                if state.staging.refresh_pending {
                    self.refresh_changes(cx);
                } else {
                    self.refresh_tree_git_status(cx);
                }
            }
            self.publish_changes(&root, false, cx);
            cx.notify();
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { workspace_diff::stage_and_refresh(&sources, staged) });
        state.staging.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let succeeded = result.is_ok();
                let state = this
                    .changes_by_root
                    .get_mut(&root)
                    .expect("staging project state");
                if let Some(task) = state.staging.task.take() {
                    task.detach();
                }
                state.complete(result);
                if succeeded {
                    this.commit_state.update(cx, |commit, cx| {
                        commit.notify_workspace_changed(root.clone(), ChangeOrigin::Project, cx);
                    });
                    this.reload_open_live_diffs(cx);
                }
                this.publish_changes(&root, true, cx);
                this.start_stage_batch(root, cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn can_commit_changes(&self, cx: &App) -> bool {
        let Some(root) = self.root.as_ref() else {
            return false;
        };
        let commit = self.commit_state.read(cx);
        self.mode == ExplorerMode::Changes
            && !ssh_project::is_remote(root)
            && !self
                .changes_by_root
                .get(root)
                .is_some_and(ProjectChanges::busy)
            && !commit.is_committing()
            && !commit.is_acting()
            && self.changes_task.is_none()
            && self.changes.as_ref().is_some_and(|changes| {
                let changes = changes.read(cx);
                let has_staged = changes.staged_count() > 0 || commit.amend_last_commit();
                has_staged && !changes.has_conflicts()
            })
            && commit.draft_ready(root, cx)
    }

    pub(super) fn commit_footer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let root = self.root.clone()?;
        let p = self.theme.palette();
        let (staged, has_conflicts) = self.changes.as_ref().map_or((0, false), |changes| {
            let changes = changes.read(cx);
            (changes.staged_count(), changes.has_conflicts())
        });
        let generating = self
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.is_commit_generating(&root, cx));
        let model_picker = self.bridge.as_ref().and_then(|bridge| {
            bridge.render_commit_model_picker(CommitFooterIds::PROJECT.model_picker, self.theme, cx)
        });
        render_commit_footer(
            &self.commit_state,
            CommitFooterProps {
                ids: CommitFooterIds::PROJECT,
                root,
                theme: self.theme,
                can_commit: self.can_commit_changes(cx),
                has_changes: staged > 0 || has_conflicts,
                generating,
                model_picker,
                bridge: self.bridge.clone(),
                outer_padding: px(8.),
                card_radius: px(12.),
                card_bg: p.workspace,
                max_editor_height: px(96.),
            },
            cx,
        )
    }

    pub(super) fn load_commit(&mut self, id: String, cx: &mut Context<Self>) {
        let (Some(root), Some(graph)) = (self.root.clone(), self.graph.as_ref()) else {
            return;
        };
        let commit = id.clone();
        let job =
            match crate::async_job::Job::start(async move { git_project::details(&root, &commit).await }) {
                Ok(job) => job,
                Err(error) => {
                    graph.update(cx, |graph, cx| graph.set_details(&id, error, cx));
                    return;
                }
            };
        let graph = graph.downgrade();
        self.details_task = Some(cx.spawn(async move |_, cx| {
            let result = job.result().await;
            let _ = graph.update(cx, |graph, cx| match result {
                Ok(details) => graph.set_commit_details(details, cx),
                Err(error) => graph.set_details(&id, error, cx),
            });
        }));
    }

    pub fn open_commit_tab(&mut self, commit: String, cx: &mut Context<Self>) {
        use crate::commit_tab_ui::{CommitTabEvent, CommitTabView};
        let commit = commit.trim().to_owned();
        if commit.is_empty() || commit.bytes().all(|b| b == b'0') {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if let Some(index) = self.documents.iter().position(|doc| {
            matches!(&doc.view, DocumentView::Commit(view) if view.read(cx).matches_commit(&commit))
        }) {
            self.activate(index, cx);
            return;
        }
        let theme = self.theme;
        let diff_style = self.diff_style;
        let soft_wrap = self.diff_soft_wrap;
        let commit_for_view = commit.clone();
        let view = cx.new(|cx| {
            CommitTabView::new(root, commit_for_view, theme, diff_style, soft_wrap, cx)
        });
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, _, event: &CommitTabEvent, cx| match event {
            CommitTabEvent::OpenSingleFileDiff { commit, path } => {
                this.open_diff(CommitDiff::new(commit.clone(), path.clone()), cx);
            }
            CommitTabEvent::OpenSourceFile { path } => {
                this.open_from_diff(path, cx);
            }
            CommitTabEvent::DiffStyleChanged(style) => {
                this.set_diff_style(*style, cx);
            }
            CommitTabEvent::SoftWrapChanged(enabled) => {
                let enabled = *enabled;
                if this.diff_soft_wrap != enabled {
                    this.diff_soft_wrap = enabled;
                    for doc in &this.documents {
                        match &doc.view {
                            DocumentView::Diff(d) => {
                                if let Some(card) = &d.card {
                                    card.update(cx, |c, cx| c.set_soft_wrap(enabled, cx));
                                }
                            }
                            DocumentView::Commit(view) => {
                                view.update(cx, |v, cx| v.set_soft_wrap(enabled, cx));
                            }
                            _ => {}
                        }
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        self.next_document_id += 1;
        let id = self.next_document_id;
        self.documents.push(Document {
            id,
            path: format!("commit:{commit}"),
            view: DocumentView::Commit(view),
            _task: None,
        });
        self.activate(self.documents.len() - 1, cx);
    }

    pub(super) fn open_diff(&mut self, mut diff: CommitDiff, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let existing = self.documents.iter().position(|document| {
            matches!(
                &document.view,
                DocumentView::Diff(open)
                    if open.commit == diff.commit
                        && open.base == diff.base
                        && open.path == diff.path
                        && open.stash_untracked == diff.stash_untracked
            )
        });
        if let Some(index) = existing
            && diff.base.is_none()
        {
            self.activate(index, cx);
            return;
        }
        let path = diff.path.clone();
        let id = existing.map_or_else(
            || {
                self.next_document_id += 1;
                self.next_document_id
            },
            |index| self.documents[index].id,
        );
        if let Some(index) = existing
            && let DocumentView::Diff(previous) = &self.documents[index].view
        {
            diff.card = previous.card.clone();
        }
        let task = match diff.load(root) {
            Ok(job) => Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    let mut revealed_line = None;
                    if let Some(document) =
                        this.documents.iter_mut().find(|document| document.id == id)
                        && let DocumentView::Diff(diff) = &mut document.view
                    {
                        diff.set_result(
                            result.unwrap_or_else(|error| Err(error.into())),
                            this.theme,
                            this.diff_style,
                            this.diff_soft_wrap,
                            true,
                            cx,
                        );
                        revealed_line = diff
                            .card
                            .as_ref()
                            .and_then(|card| card.read(cx).primary_changed_line());
                    }
                    this.apply_pending_diff_reveal(id, revealed_line, cx);
                    cx.notify();
                });
            })),
            Err(error) => {
                diff.error = Some(error);
                None
            }
        };
        let document = Document {
            id,
            path,
            view: DocumentView::Diff(diff),
            _task: task,
        };
        if let Some(index) = existing {
            self.documents[index] = document;
            self.activate(index, cx);
        } else {
            self.documents.push(document);
            self.activate(self.documents.len() - 1, cx);
        }
    }

    /// Open one worktree layer of a changed file without leaving the explorer.
    pub(super) fn open_worktree_diff(&mut self, path: String, staged: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let note = if staged { "已暂存" } else { "工作区" };
        if let Some(index) = self.documents.iter().position(|document| {
            matches!(
                &document.view,
                DocumentView::Diff(diff) if diff.commit == note && diff.path == path
            )
        }) {
            self.activate(index, cx);
            return;
        }
        let mut diff = CommitDiff::new(note.to_owned(), path.clone());
        self.next_document_id += 1;
        let id = self.next_document_id;
        let lookup = path.clone();
        let work = crate::async_job::Job::start(async move {
            let inventory = workspace_diff::inventory(&root)?;
            let source = inventory
                .sources
                .values()
                .find(|source| source.path.to_string_lossy() == lookup)
                .ok_or_else(|| "文件已不在变更列表中，请刷新后重试".to_owned())?;
            Ok(
                workspace_diff::load_with_options(&source.for_layer(staged), false)
                    .map(|change| change.lines()),
            )
        });
        let task = match work {
            Ok(job) => Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    let mut revealed_line = None;
                    let mut loaded_card = None;
                    let mut loaded_path = None;
                    if let Some(document) =
                        this.documents.iter_mut().find(|document| document.id == id)
                        && let DocumentView::Diff(diff) = &mut document.view
                    {
                        diff.set_result(
                            result.unwrap_or_else(|error| Err(error.into())),
                            this.theme,
                            this.diff_style,
                            this.diff_soft_wrap,
                            true,
                            cx,
                        );
                        revealed_line = diff
                            .card
                            .as_ref()
                            .and_then(|card| card.read(cx).primary_changed_line());
                        loaded_card = diff.card.clone();
                        loaded_path = Some(diff.path.clone());
                    }
                    this.apply_pending_diff_reveal(id, revealed_line, cx);
                    if let (Some(card), Some(diff_path)) = (loaded_card, loaded_path) {
                        let annotations = this.review_annotations_for_diff_path(&diff_path);
                        let rel = gpui_glint::paths::display_relative_path(
                            &diff_path,
                            this.root.as_deref(),
                        )
                        .replace('\\', "/");
                        let norm_full = diff_path.replace('\\', "/");
                        let reveal_line = this
                            .pending_review_reveal
                            .as_ref()
                            .and_then(|(target, line)| {
                                if *target == rel || *target == norm_full {
                                    Some(*line)
                                } else {
                                    None
                                }
                            });
                        if reveal_line.is_some() {
                            this.pending_review_reveal = None;
                        }
                        card.update(cx, |c, cx| {
                            c.set_line_annotations(annotations, cx);
                            if let Some(line) = reveal_line {
                                c.reveal_new_line(line, true, cx);
                            }
                        });
                    }
                    cx.notify();
                });
            })),
            Err(error) => {
                diff.error = Some(error);
                None
            }
        };
        self.documents.push(Document {
            id,
            path,
            view: DocumentView::Diff(diff),
            _task: task,
        });
        self.activate(self.documents.len() - 1, cx);
    }

    pub(super) fn resolve_preview_path(&self, path: &str) -> String {
        let clean = gpui_glint::paths::display_path(path);
        match self.root.as_ref() {
            Some(root) if !ssh_project::is_remote(root) => {
                gpui_glint::paths::display_path(root.join(&clean))
            }
            Some(root) if !clean.starts_with("ssh://") && !clean.is_empty() => {
                let root_str = root.to_string_lossy();
                format!(
                    "{}/{}",
                    root_str.trim_end_matches('/'),
                    clean.trim_start_matches('/')
                )
            }
            _ => clean,
        }
    }

    pub(super) fn open_from_diff(&mut self, path: &str, cx: &mut Context<Self>) {
        let full = self.resolve_preview_path(path);
        let matches_diff = |doc: &Document| {
            let DocumentView::Diff(diff) = &doc.view else {
                return false;
            };
            diff.path == path || self.resolve_preview_path(&diff.path) == full
        };
        let active_diff = self
            .active
            .and_then(|index| self.documents.get(index))
            .filter(|doc| matches_diff(doc));
        let matching_diff = active_diff.or_else(|| self.documents.iter().rev().find(|d| matches_diff(d)));
        if let Some(doc) = matching_diff
            && let DocumentView::Diff(diff) = &doc.view
        {
            if let Some(card) = &diff.card {
                let line = card.read(cx).primary_changed_line();
                self.pending_diff_reveal = None;
                self.open_at(full, line, cx);
                return;
            }
            self.pending_diff_reveal = Some((doc.id, full.clone()));
            self.open_at(full, None, cx);
            return;
        }
        self.pending_diff_reveal = None;
        self.open(full, cx);
    }

    pub(super) fn apply_pending_diff_reveal(
        &mut self,
        diff_doc_id: u64,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some((pending_id, target_path)) = self.pending_diff_reveal.as_ref() else {
            return;
        };
        if *pending_id != diff_doc_id {
            return;
        }
        let target_path = target_path.clone();
        self.pending_diff_reveal = None;
        let Some(line) = line else {
            return;
        };
        if let Some(doc) = self.documents.iter().find(|doc| {
            doc.path == target_path && matches!(doc.view, DocumentView::File(_))
        }) && let DocumentView::File(view) = &doc.view
        {
            view.update(cx, |view, cx| view.reveal_line(line, cx));
        }
    }

    pub(super) fn open_conflict(&mut self, path: String, label: String, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if let Some(index) = self.documents.iter().position(|document| {
            document.path == path && matches!(document.view, DocumentView::Conflict { .. })
        }) {
            if let DocumentView::Conflict {
                editor,
                error: None,
                scroll,
            } = &self.documents[index].view
            {
                if let Some(view) = editor.clone() {
                    let scroll = scroll.clone();
                    view.update(cx, |view, cx| view.reveal_now(scroll, cx));
                }
                self.activate(index, cx);
                return;
            }
            self.close(index, cx);
        }

        self.next_document_id += 1;
        let id = self.next_document_id;
        let scroll = ScrollHandle::new();
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::merge_conflicts::load_file(&work_root, &label) });
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let Some(document) = this.documents.iter_mut().find(|document| document.id == id)
                else {
                    return;
                };
                let DocumentView::Conflict {
                    editor,
                    error,
                    scroll,
                } = &mut document.view
                else {
                    return;
                };
                match result {
                    Ok(file) => {
                        let bridge = this.bridge.clone();
                        let scroll_handle = scroll.clone();
                        let view = cx.new(|cx| {
                            let mut view = ConflictView::new(file, root, bridge, this.theme, cx)
                                .standalone(true);
                            view.reveal(scroll_handle, 0, cx);
                            view
                        });
                        cx.subscribe(&view, move |this, _, _: &ConflictResolved, cx| {
                            this.refresh_changes(cx);
                        })
                        .detach();
                        *editor = Some(view);
                    }
                    Err(reason) => {
                        if reason.contains("不在冲突列表") {
                            this.reload_open_live_diffs(cx);
                        } else {
                            *error = Some(reason);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.documents.push(Document {
            id,
            path,
            view: DocumentView::Conflict {
                editor: None,
                error: None,
                scroll,
            },
            _task: Some(task),
        });
        self.activate(self.documents.len() - 1, cx);
    }
}
