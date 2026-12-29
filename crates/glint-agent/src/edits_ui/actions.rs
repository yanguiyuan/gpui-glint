use super::*;

impl AgentWorkspace {
    pub(super) fn open_diff_file_menu(
        &mut self,
        path: PathBuf,
        label: String,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_diff_menu(path, label, false, position, window, cx);
    }

    pub(super) fn open_diff_directory_menu(
        &mut self,
        directory: String,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .diff_repository_root()
            .unwrap_or_default()
            .join(&directory);
        self.open_diff_menu(path, directory, true, position, window, cx);
    }

    pub(super) fn open_diff_menu(
        &mut self,
        path: PathBuf,
        label: String,
        directory: bool,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let items = self.diff_file_menu_entries(&path, &label, directory, cx);
        self.edits_ui.file_menu = None;
        if !open_context_popup(items, position, window, cx) {
            self.edits_ui.file_menu_focus = Some(focus);
            self.edits_ui.file_menu = Some((
                path,
                label,
                directory,
                window.window_handle().window_id(),
                position,
            ));
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn diff_file_menu_entries(
        &self,
        path: &std::path::Path,
        label: &str,
        directory: bool,
        cx: &Context<Self>,
    ) -> Vec<PopupMenuEntry> {
        let discard_target = if self.edits_ui.workspace_mode
            && self.edits_ui.workspace_root == self.diff_repository_root()
        {
            if directory {
                self.diff_repository_root().and_then(|root| {
                    let sources: Vec<_> = self
                        .workspace_directory_all_sources(label)
                        .cloned()
                        .collect();
                    (!sources.is_empty()).then(|| GitChangeFileAction::DiscardDirectory {
                        root,
                        directory: label.to_owned(),
                        sources,
                    })
                })
            } else {
                self.edits_ui
                    .workspace_sources
                    .get(path)
                    .cloned()
                    .map(|source| {
                        if source.status == crate::workspace_diff::FileStatus::Untracked {
                            GitChangeFileAction::DeleteUntracked(source)
                        } else {
                            GitChangeFileAction::DiscardTracked(source)
                        }
                    })
            }
        } else {
            None
        };
        build_change_menu_entries(
            ChangeMenuIds::DIFF,
            path,
            label,
            directory,
            discard_target,
            |this: &mut Self| this.edits_ui.file_menu = None,
            |this: &mut Self, action, window, cx| {
                this.edits_ui.file_menu = None;
                this.edits_ui.file_action = Some(action);
                this.edits_ui.file_action_focus = vec![cx.focus_handle(), cx.focus_handle()];
                window.focus(&this.edits_ui.file_action_focus[0], cx);
                cx.notify();
            },
            cx,
        )
    }

    pub(crate) fn diff_file_overlays(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mut overlays = div().absolute().inset_0().size_full();
        if let Some((path, label, directory, owner, position)) = &self.edits_ui.file_menu
            && *owner == window.window_handle().window_id()
            && self.edits_ui.open
        {
            let items = self.diff_file_menu_entries(path, label, *directory, cx);
            overlays = overlays.child(render_change_context_menu(
                ChangeMenuIds::DIFF.menu,
                self.theme(cx),
                *position,
                self.edits_ui.file_menu_focus.as_ref().unwrap(),
                items,
                |this: &mut Self| this.edits_ui.file_menu = None,
                cx,
            ));
        }
        if let Some(action) = &self.edits_ui.file_action {
            overlays = overlays.child(render_change_action_dialog(
                ChangeMenuIds::DIFF,
                self.theme(cx),
                action,
                &self.edits_ui.file_action_focus,
                |this: &mut Self, window, cx| {
                    this.edits_ui.file_action = None;
                    window.focus(&this.composer.focus_handle(cx), cx);
                    cx.notify();
                },
                |this: &mut Self, window, cx| {
                    this.confirm_diff_file_action(cx);
                    window.focus(&this.composer.focus_handle(cx), cx);
                },
                cx,
            ));
        }
        overlays.into_any_element()
    }

    pub(super) fn confirm_diff_file_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.edits_ui.file_action.take() else {
            return;
        };
        if self.edits_ui.file_action_task.is_some()
            || self.repository_change_busy(cx)
            || self.edits_ui.workspace_root != self.diff_repository_root()
        {
            self.edits_ui.workspace_error = Some("仓库状态正在变化，请刷新后重试。".into());
            cx.notify();
            return;
        }
        let root = self.diff_repository_root();
        let label = action.label();
        let work = cx.background_executor().spawn(async move { action.execute() });
        self.edits_ui.file_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.edits_ui.file_action_task = None;
                if this.diff_repository_root() == root {
                    match result {
                        Ok(()) => {
                            if let Some(root) = root.clone() {
                                this.git_commit.update(cx, |state, cx| {
                                    state.notify_workspace_changed(
                                        root,
                                        ChangeOrigin::DiffSidebar,
                                        cx,
                                    );
                                });
                            }
                            this.refresh_workspace_edits(cx);
                        }
                        Err(error) => {
                            this.edits_ui.workspace_error = Some(format!("{label}失败：{error}"))
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn conflict_rows(
        &self,
        conflicts: &[Entity<ConflictView>],
        scope: &str,
        cx: &App,
    ) -> Rc<Vec<crate::workspace_tree::Row>> {
        if self.history.workspace_display != crate::workspace_tree::DisplayMode::Tree {
            return Rc::new(
                (0..conflicts.len())
                    .map(|index| crate::workspace_tree::Row::File { index, depth: 0 })
                    .collect(),
            );
        }
        let ids = conflicts
            .iter()
            .map(|view| view.entity_id())
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.conflict_tree_cache.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|(key, cached, _)| key != scope || *cached != ids)
        {
            let files = conflicts
                .iter()
                .map(|view| {
                    let file = &view.read(cx).file;
                    Change::preview(
                        file.path.clone(),
                        file.label.clone(),
                        None,
                        "".into(),
                        Some((0, 0)),
                    )
                })
                .collect::<Vec<_>>();
            let empty = Default::default();
            let collapsed = self
                .edits_ui
                .collapsed_directories
                .get(scope)
                .unwrap_or(&empty);
            *cache = Some((
                scope.into(),
                ids,
                Rc::new(crate::workspace_tree::rows(&files, collapsed)),
            ));
        }
        cache.as_ref().unwrap().2.clone()
    }

    pub(super) fn conflict_directory_row(
        &self,
        row: &crate::workspace_tree::Row,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let crate::workspace_tree::Row::Directory {
            path,
            label,
            depth,
            count,
            collapsed,
        } = row
        else {
            unreachable!()
        };
        let path = path.clone();
        let scope = scope.to_owned();
        ChangeNavigation::directory_element(
            format!("conflict-directory:{path}"),
            label.clone(),
            *depth,
            *count,
            *collapsed,
            self.theme(cx),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let collapsed = this
                .edits_ui
                .collapsed_directories
                .entry(scope.clone())
                .or_default();
            if !collapsed.remove(&path) {
                collapsed.insert(path.clone());
            }
            this.edits_ui.conflict_tree_cache.borrow_mut().take();
            this.edits_ui.grouped_list.borrow_mut().take();
            cx.notify();
        }))
        .into_any_element()
    }

    pub(crate) fn open_workspace_diff(&mut self, cx: &mut Context<Self>) {
        if self.history.active().project.is_none() {
            return;
        }
        self.page = crate::Page::Chat;
        self.git_ui.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.open_edits(None, cx);
        self.edits_ui.workspace_mode = true;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        self.refresh_workspace_edits(cx);
    }
    pub(super) fn undo_session_edits(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.any_run_busy()
            || !self.queued_requests.is_empty()
            || self.edits_ui.undo_task.is_some()
        {
            return;
        }
        let files: Vec<_> = self
            .session_edits()
            .iter()
            .filter(|file| path.as_ref().is_none_or(|p| p == &file.path))
            .cloned()
            .collect();
        if files.is_empty() {
            return;
        }
        let session = self.history.active;
        let root = self.history.active().project.clone();
        let paths = files
            .iter()
            .map(|c| c.path.clone())
            .collect::<std::collections::HashSet<_>>();
        let records: Vec<_> = self
            .history
            .active()
            .messages
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        if let Err(error) = edits::verify_reversal_chain(
            records.clone(),
            &paths,
            &self.history.active().reverted_changes,
        ) {
            self.edits_ui.undo_notice = Some((session, error));
            cx.notify();
            return;
        }
        let by_path = edits::ids_by_path(records, &paths);
        self.edits_ui.undo_notice = Some((session, "正在撤销文件改动…".into()));
        self.composer.update(cx, |c, cx| c.set_disabled(true, cx));
        self.edits_ui.undo_task = Some(cx.spawn(async move |weak, cx| {
            let work_root = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if work_root.as_deref().is_some_and(ssh_project::is_remote) {
                        provider::Job::start(async move {
                            Ok(crate::undo::apply(files, work_root).await)
                        })
                        .map_err(|e| e.to_string())?
                        .result()
                        .await
                    } else {
                        Ok(crate::undo::apply(files, work_root).await)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.undo_task.take() {
                    task.detach();
                }
                let outcome = result.unwrap_or_else(|error| crate::undo::Outcome {
                    error: Some(error),
                    ..Default::default()
                });
                if let Some(session) = this.history.sessions.iter_mut().find(|s| s.id == session) {
                    for path in &outcome.restored {
                        if let Some(ids) = by_path.get(path) {
                            session.reverted_changes.extend(ids);
                        }
                    }
                    session.updated = chrono::Local::now();
                }
                let message = match outcome.error {
                    Some(error) => format!("已撤销 {} 个文件；{error}", outcome.restored.len()),
                    None => format!("已撤销 {} 个文件的会话改动", outcome.restored.len()),
                };
                this.edits_ui.undo_notice = Some((session, message));
                if this.history.active == session && !outcome.restored.is_empty() {
                    this.clear_edit_review();
                }
                this.edits_ui.aggregates.borrow_mut().clear();
                this.reload_preview_after_undo(&outcome.restored, cx);
                if this.edits_ui.open
                    && this.edits_ui.workspace_mode
                    && this.history.active().project == root
                {
                    this.refresh_workspace_edits(cx);
                }
                this.sync_skill_context(cx);
                this.save(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn checkpoint_rollback_file_count(&self, index: usize) -> usize {
        let session = self.history.active();
        if index + 1 >= session.messages.len() {
            return 0;
        }
        let records: Vec<_> = session.messages[index + 1..]
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        edits::aggregate_records_excluding(records, &session.reverted_changes).len()
    }

    pub(crate) fn rollback_checkpoint_at(&mut self, index: usize, cx: &mut Context<Self>) {
        self.confirm_rollback = None;
        if self.any_run_busy()
            || !self.queued_requests.is_empty()
            || self.edits_ui.undo_task.is_some()
        {
            cx.notify();
            return;
        }
        let session_id = self.history.active;
        let session = self.history.active();
        if session.channel_group_member || index + 1 >= session.messages.len() {
            cx.notify();
            return;
        }
        let root = session.project.clone();
        let records: Vec<_> = session.messages[index + 1..]
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        let files = edits::aggregate_records_excluding(records.clone(), &session.reverted_changes);
        if files.is_empty() {
            self.finish_checkpoint_rollback(session_id, index, &[], root, cx);
            return;
        }
        let paths = files
            .iter()
            .map(|c| c.path.clone())
            .collect::<std::collections::HashSet<_>>();
        if let Err(error) =
            edits::verify_reversal_chain(records.clone(), &paths, &session.reverted_changes)
        {
            self.provider_error = Some(format!("无法回滚检查点：{error}"));
            self.edits_ui.undo_notice = Some((session_id, error));
            cx.notify();
            return;
        }
        let by_path = edits::ids_by_path(records, &paths);
        self.provider_error = None;
        self.edits_ui.undo_notice = Some((
            session_id,
            format!("正在回滚检查点（{} 个文件）…", files.len()),
        ));
        self.composer.update(cx, |c, cx| c.set_disabled(true, cx));
        self.edits_ui.undo_task = Some(cx.spawn(async move |weak, cx| {
            let work_root = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if work_root.as_deref().is_some_and(ssh_project::is_remote) {
                        provider::Job::start(async move {
                            Ok(crate::undo::apply(files, work_root).await)
                        })
                        .map_err(|e| e.to_string())?
                        .result()
                        .await
                    } else {
                        Ok(crate::undo::apply(files, work_root).await)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.undo_task.take() {
                    task.detach();
                }
                let busy = this.session_busy(this.history.active);
                this.composer.update(cx, |c, cx| c.set_disabled(busy, cx));
                let outcome = result.unwrap_or_else(|error| crate::undo::Outcome {
                    error: Some(error),
                    ..Default::default()
                });
                if let Some(error) = outcome.error {
                    if let Some(session) = this
                        .history
                        .sessions
                        .iter_mut()
                        .find(|s| s.id == session_id)
                    {
                        for path in &outcome.restored {
                            if let Some(ids) = by_path.get(path) {
                                session.reverted_changes.extend(ids);
                            }
                        }
                        session.updated = chrono::Local::now();
                    }
                    let message = if outcome.restored.is_empty() {
                        format!("无法回滚检查点：{error}")
                    } else {
                        format!(
                            "已恢复 {} 个文件，但回滚未完成（对话未截断）：{error}",
                            outcome.restored.len()
                        )
                    };
                    this.provider_error = Some(message.clone());
                    this.edits_ui.undo_notice = Some((session_id, message));
                    this.edits_ui.aggregates.borrow_mut().clear();
                    this.reload_preview_after_undo(&outcome.restored, cx);
                    this.save(cx);
                    cx.notify();
                    return;
                }
                this.finish_checkpoint_rollback(session_id, index, &outcome.restored, root, cx);
            });
        }));
        cx.notify();
    }

    pub(super) fn finish_checkpoint_rollback(
        &mut self,
        session_id: Uuid,
        index: usize,
        restored: &[PathBuf],
        root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self
            .history
            .sessions
            .iter_mut()
            .find(|s| s.id == session_id)
        {
            if index + 1 < session.messages.len() {
                session.messages.truncate(index + 1);
            }
            session.model_changes.retain(|boundary, _| *boundary <= index);
            if session
                .compaction
                .as_ref()
                .is_some_and(|c| c.through > index)
            {
                session.compaction = None;
            }
            let remaining_records: Vec<_> = session
                .messages
                .iter()
                .flat_map(|m| m.tools.iter())
                .collect();
            let remaining_ids: std::collections::BTreeSet<_> =
                edits::ids(&remaining_records).into_iter().collect();
            session
                .reverted_changes
                .retain(|id| remaining_ids.contains(id));
            session.updated = chrono::Local::now();
        }
        let message = if restored.is_empty() {
            "已回滚对话到此检查点".to_owned()
        } else {
            format!("已回滚到此检查点，并恢复 {} 个文件", restored.len())
        };
        self.provider_error = None;
        self.edits_ui.undo_notice = Some((session_id, message));
        if self.history.active == session_id {
            self.clear_edit_review();
            self.open_conversation_at_latest();
        }
        self.edits_ui.aggregates.borrow_mut().clear();
        if !restored.is_empty() {
            self.reload_preview_after_undo(restored, cx);
        }
        if self.edits_ui.open
            && self.edits_ui.workspace_mode
            && self.history.active().project == root
        {
            self.refresh_workspace_edits(cx);
        }
        self.sync_skill_context(cx);
        self.save(cx);
        cx.notify();
    }
    pub(super) fn cached_edits(&self, key: &str, records: Vec<&tools::ToolRecord>) -> Rc<Vec<Change>> {
        let excluded = &self.history.active().reverted_changes;
        let ids = edits::ids(&records)
            .into_iter()
            .filter(|id| !excluded.contains(id))
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.aggregates.borrow_mut();
        let entry = cache
            .entry(key.into())
            .or_insert_with(|| (Vec::new(), Rc::new(Vec::new())));
        if entry.0 != ids {
            *entry = (
                ids,
                Rc::new(edits::aggregate_records_excluding(records, excluded)),
            );
        }
        entry.1.clone()
    }

    pub(super) fn session_edits(&self) -> Rc<Vec<Change>> {
        let mut records: Vec<_> = self
            .history
            .active()
            .messages
            .iter()
            .flat_map(|message| message.tools.iter())
            .collect();
        let running = self.session_busy(self.history.active);
        if running {
            records.extend(self.active_run().tool_activity.iter());
        }
        let live = self.active_run().subagents.lock().ok();
        if running {
            if let Some(live) = &live {
                for trace in live.iter() {
                    records.extend(trace.tools.iter());
                }
            }
        }
        self.filter_repository_edits(
            self.cached_edits(&format!("session:{}", self.history.active), records),
        )
    }

    pub fn latest_session_change(&self) -> Option<Change> {
        let active = self.history.active();
        for msg in active.messages.iter().rev() {
            for tool in msg.tools.iter().rev() {
                if let Some(change) = &tool.change {
                    return Some(change.clone());
                }
            }
        }
        let running = self.session_busy(self.history.active);
        if running {
            for tool in self.active_run().tool_activity.iter().rev() {
                if let Some(change) = &tool.change {
                    return Some(change.clone());
                }
            }
        }
        None
    }

    pub(crate) fn clear_edit_review(&mut self) {
        self.edits_ui.turn_files = None;
        self.edits_ui.single_change = None;
        if self.edits_ui.single_mode {
            self.edits_ui.single_mode = false;
            self.edits_ui.open = false;
            self.edits_ui.selected = None;
        }
    }

    pub(super) fn review_turn_files(
        &mut self,
        files: Rc<Vec<Change>>,
        selected: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = files.first() else { return };
        let path = selected.unwrap_or_else(|| first.path.clone());
        self.open_edits(Some(path), cx);
        self.edits_ui.single_mode = true;
        self.edits_ui.single_change = None;
        self.edits_ui.turn_files = Some(files);
    }

    pub fn open_single_edit(&mut self, change: Change, cx: &mut Context<Self>) {
        self.adopt_panel_repository(
            crate::panel_repositories::Panel::Diff,
            &change.path.to_string_lossy(),
            cx,
        );
        self.file_preview.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.edits_ui.open = true;
        self.edits_ui.workspace_mode = false;
        self.edits_ui.single_mode = true;
        self.edits_ui.selected = Some(change.path.clone());
        self.edits_ui.turn_files = None;
        self.edits_ui.single_change = Some(change);
        self.edits_ui.reveal_revision += 1;
        self.edits_ui.reveal_pending.set(true);
        cx.notify();
    }

    pub fn open_edits(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = &path {
            self.adopt_panel_repository(
                crate::panel_repositories::Panel::Diff,
                &path.to_string_lossy(),
                cx,
            );
        }
        self.file_preview.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.edits_ui.open = true;
        self.edits_ui.workspace_mode = false;
        self.edits_ui.single_mode = false;
        self.edits_ui.selected = path;
        self.edits_ui.reveal_revision += 1;
        self.edits_ui.reveal_pending.set(true);
        cx.notify();
    }

    pub fn edit_diff(
        &self,
        scope: &str,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> Entity<DiffCard> {
        let key = format!("{scope}:{}", change.path.display());
        let mut cache = self.edits_ui.diffs.borrow_mut();
        let entry = cache.entry(key).or_insert_with(|| {
            let card = cx.new(|cx| {
                DiffCard::from_lines(cx, edits::language(&change.path), change.lines())
                    .name(change.label.clone())
                    .title_clickable(true)
            });
            let path = change.path.clone();
            cx.subscribe(&card, move |this, _, _: &DiffCardEvent, cx| {
                this.open_edits(Some(path.clone()), cx)
            })
            .detach();
            (change.id, card)
        });
        if entry.0 != change.id {
            entry
                .1
                .update(cx, |card, cx| card.set_lines(change.lines(), cx));
            entry.0 = change.id;
        }
        let card = &entry.1;
        card.clone()
    }

    pub fn edits_summary(
        &self,
        key: &str,
        records: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let files = self.cached_edits(key, records.iter().collect());
        if files.is_empty() {
            self.edits_ui.summaries.borrow_mut().remove(key);
            return div();
        }
        let ids = files.iter().map(|file| file.id).collect::<Vec<_>>();
        let mut cache = self.edits_ui.summaries.borrow_mut();
        let mut created = None;
        let entry = cache.entry(key.into()).or_insert_with(|| {
            let summary = cx.new(|_| Summary {
                key: key.to_owned(),
                files: Rc::new(Vec::new()),
                expanded: false,
                expand_generation: 0,
            });
            created = Some(summary.clone());
            (Vec::new(), summary)
        });
        let changed = entry.0 != ids;
        let summary_entity = entry.1.clone();
        if changed {
            entry.0 = ids;
        }
        drop(cache);
        if let Some(summary) = created {
            cx.subscribe(&summary, |this, _, event: &SummaryEvent, cx| match event {
                SummaryEvent::ReviewTurnFiles { files, path } => {
                    this.review_turn_files(files.clone(), path.clone(), cx);
                }
            })
            .detach();
        }
        if changed {
            summary_entity.update(cx, |summary, cx| {
                summary.files = files;
                cx.notify();
            });
        }
        div().w_full().child(summary_entity)
    }

    pub fn edits_button(&self, cx: &mut Context<Self>) -> gpui::Div {
        let files = self.session_edits();
        let p = self.theme(cx).palette();
        // Quiet unless there is something to look at; hover carries the accent.
        let foreground = if files.is_empty() {
            p.text_muted
        } else {
            p.text
        };
        div().flex_shrink_0().child(
            Button::new(format!("变更 {}", files.len()))
                .icon(Icon::Pencil)
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Compact)
                .foreground(foreground)
                .theme(self.theme(cx))
                .render()
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.edits_ui.open {
                        this.edits_ui.open = false;
                        cx.notify();
                    } else {
                        this.open_edits(None, cx);
                    }
                })),
        )
    }

}
