use super::super::*;

impl ProjectFiles {
    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.refresh_changes_inner(false, cx);
    }

    pub(in crate::workspace) fn refresh_changes_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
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

    pub(in crate::workspace) fn commit_footer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let root = self.root.clone()?;
        let p = self.theme(cx).palette();
        let (staged, has_conflicts) = self.changes.as_ref().map_or((0, false), |changes| {
            let changes = changes.read(cx);
            (changes.staged_count(), changes.has_conflicts())
        });
        let generating = self
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.is_commit_generating(&root, cx));
        let model_picker = self.bridge.as_ref().and_then(|bridge| {
            bridge.render_commit_model_picker(CommitFooterIds::PROJECT.model_picker, self.theme(cx), cx)
        });
        render_commit_footer(
            &self.commit_state,
            CommitFooterProps {
                ids: CommitFooterIds::PROJECT,
                root,
                theme: self.theme(cx),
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

    pub(in crate::workspace) fn load_commit(&mut self, id: String, cx: &mut Context<Self>) {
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
        let diff_style = self.diff_style;
        let soft_wrap = self.diff_soft_wrap;
        let commit_for_view = commit.clone();
        let view = cx.new(|cx| {
            CommitTabView::new(root, commit_for_view, diff_style, soft_wrap, cx)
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

    pub(in crate::workspace) fn open_diff(&mut self, mut diff: CommitDiff, cx: &mut Context<Self>) {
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
        let task = match diff.load_prepared(root, self.diff_style) {
            Ok(job) => Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    let mut revealed_line = None;
                    if let Some(document) =
                        this.documents.iter_mut().find(|document| document.id == id)
                        && let DocumentView::Diff(diff) = &mut document.view
                    {
                        diff.set_prepared_result(
                            result.unwrap_or_else(|error| Err(error.into())),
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
    pub(in crate::workspace) fn open_worktree_diff(&mut self, path: String, staged: bool, cx: &mut Context<Self>) {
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
        let cached_source = self
            .changes_by_root
            .get(&root)
            .and_then(|state| state.snapshot.as_ref())
            .and_then(|snapshot| snapshot.source(Path::new(&path)).cloned());
        let side_by_side = self.diff_style == gpui_glint::components::DiffStyle::Split;
        let work = crate::async_job::Job::start(async move {
            let source = match cached_source {
                Some(source) => source,
                None => workspace_diff::source_for_path(&root, Path::new(&lookup))?
                    .ok_or_else(|| "文件已不在变更列表中，请刷新后重试".to_owned())?,
            };
            Ok(
                workspace_diff::load_with_options(&source.for_layer(staged), false).map(
                    |mut change| {
                        gpui_glint::components::DiffCard::prepare(change.take_lines(), side_by_side)
                    },
                ),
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
                        diff.set_prepared_result(
                            result.unwrap_or_else(|error| Err(error.into())),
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

    pub(in crate::workspace) fn resolve_preview_path(&self, path: &str) -> String {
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

    pub(in crate::workspace) fn open_from_diff(&mut self, path: &str, cx: &mut Context<Self>) {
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
                            let mut view = ConflictView::new(file, root, bridge, cx)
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
