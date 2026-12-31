use super::*;

impl AgentWorkspace {
    pub(super) fn workspace_watch_active(&self) -> bool {
        self.edits_ui.open
            && self.edits_ui.workspace_mode
            && self.edits_ui.workspace_root == self.diff_repository_root()
            && self.edits_ui.workspace_watch_root.is_some()
    }

    pub(super) fn diff_prefetch_active(&self) -> bool {
        self.page == crate::Page::Chat
            && self.edits_ui.open
            && self.edits_ui.workspace_mode
            && !self.edits_ui.workspace_sources.is_empty()
            && self.edits_ui.workspace_root == self.diff_repository_root()
    }

    pub(crate) fn sync_workspace_diff_prefetch(&mut self, cx: &mut Context<Self>) {
        let mut prefetch = self.edits_ui.diff_prefetch.borrow_mut();
        prefetch.update_inventory(&self.edits_ui.workspace_files, self.edits_ui.expanded);
        if !self.diff_prefetch_active() {
            return;
        }
        if self.edits_ui.diff_prefetch_task.is_some() || !prefetch.has_pending() {
            return;
        }
        drop(prefetch);
        self.edits_ui.diff_prefetch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(DIFF_PREFETCH_DELAY).await;
                let Ok(next) = weak.update(cx, |this, cx| {
                    if !this.diff_prefetch_active() {
                        return None;
                    }
                    let mut prefetch = this.edits_ui.diff_prefetch.borrow_mut();
                    if !prefetch.has_pending() {
                        return None;
                    }
                    if this.edits_ui.workspace_task.is_some()
                        || this.edits_ui.staging.busy()
                        || this.edits_ui.workspace_stats_task.is_some()
                        || this
                            .edits_ui
                            .file_views
                            .borrow()
                            .values()
                            .any(|view| view.read(cx).load_task.is_some())
                    {
                        return Some(None);
                    }
                    prefetch
                        .next_source(&this.edits_ui.workspace_sources)
                        .map(|(key, source)| {
                            Some((
                                key,
                                cx.background_executor()
                                    .spawn_with_priority(Priority::Low, async move {
                                        prepare_workspace_diff(&source, false, key.2)
                                    }),
                            ))
                        })
                }) else {
                    return;
                };
                let Some(next) = next else { break };
                let Some((key, work)) = next else { continue };
                let result = work.await;
                if weak
                    .update(cx, |this, _| {
                        this.edits_ui.diff_prefetch.borrow_mut().finish(key, result)
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = weak.update(cx, |this, _| {
                if let Some(task) = this.edits_ui.diff_prefetch_task.take() {
                    task.detach();
                }
            });
        }));
    }

    pub(crate) fn sync_workspace_watch(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_watch_active() {
            self.edits_ui.workspace_watch_task = None;
            self.edits_ui.workspace_probe_task = None;
            self.edits_ui.workspace_sync_debounce = None;
            return;
        }
        if self.edits_ui.workspace_watch_task.is_some() {
            return;
        }
        self.edits_ui.workspace_watch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if !weak
                    .update(cx, |this, cx| {
                        if !this.workspace_watch_active() {
                            return false;
                        }
                        this.probe_workspace_repository(cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }));
    }

    pub(super) fn probe_workspace_repository(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_watch_active()
            || self.edits_ui.workspace_probe_task.is_some()
            || self.edits_ui.workspace_task.is_some()
            || self.edits_ui.staging.busy()
            || self.git_commit.read(cx).is_committing()
        {
            return;
        }
        let root = self.edits_ui.workspace_watch_root.clone().unwrap();
        let project = self.diff_repository_root();
        let observed = self.edits_ui.workspace_stamp.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::repository_stamp(&root) });
        self.edits_ui.workspace_probe_task = Some(cx.spawn(async move |weak, cx| {
            let stamp = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.workspace_probe_task.take() {
                    task.detach();
                }
                if !this.workspace_watch_active()
                    || this.diff_repository_root() != project
                    || this.edits_ui.staging.busy()
                    || this.git_commit.read(cx).is_committing()
                    || this.edits_ui.workspace_stamp != observed
                {
                    return;
                }
                if this.edits_ui.workspace_stamp != stamp {
                    this.edits_ui.workspace_stamp = stamp;
                    this.load_workspace_edits(true, cx);
                }
            });
        }));
    }

    /// Coalesce terminal output bursts (including a final shell prompt). Silent
    /// commands still trigger once on Enter; long commands trigger again on exit.
    pub(crate) fn workspace_terminal_activity(
        &mut self,
        project: &PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.page == crate::Page::Projects
            && self.project_files.read(cx).root() == Some(project.as_path())
            && !crate::ssh_project::is_remote(project)
        {
            self.project_files
                .update(cx, |files, cx| files.refresh_tree_git_status_debounced(cx));
        }
        if !self.edits_ui.open
            || !self.edits_ui.workspace_mode
            || self.diff_repository_root().as_ref() != Some(project)
            || crate::ssh_project::is_remote(project)
        {
            return;
        }
        let project = project.clone();
        self.edits_ui.workspace_sync_debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(900))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.workspace_sync_debounce.take() {
                    task.detach();
                }
                if this.edits_ui.open
                    && this.edits_ui.workspace_mode
                    && this.diff_repository_root().as_ref() == Some(&project)
                {
                    this.load_workspace_edits(true, cx);
                }
            });
        }));
    }

    pub(crate) fn repository_change_busy(&self, cx: &App) -> bool {
        self.edits_ui.staging.busy()
            || self.git_commit.read(cx).is_committing()
            || self.edits_ui.file_action_task.is_some()
            || self.edits_ui.undo_task.is_some()
            || self
                .edits_ui
                .conflicts
                .iter()
                .any(|view| view.read(cx).task.is_some())
    }

    pub(crate) fn refresh_workspace_edits(&mut self, cx: &mut Context<Self>) {
        self.load_workspace_edits(false, cx);
    }

    pub(crate) fn load_workspace_edits(&mut self, background: bool, cx: &mut Context<Self>) {
        if self.git_commit.read(cx).is_committing() {
            return;
        }
        let root = self.diff_repository_root();
        if self.edits_ui.staging.busy() && self.edits_ui.workspace_root == root {
            if background {
                self.edits_ui.workspace_resync_pending = true;
            } else {
                self.edits_ui.staging.refresh_pending = true;
            }
            return;
        }
        if self.edits_ui.workspace_root != root {
            self.edits_ui.staging.clear();
            self.edits_ui.workspace_resync_pending = false;
        }
        if self.edits_ui.workspace_task.is_some() && self.edits_ui.workspace_root == root {
            if background {
                self.edits_ui.workspace_resync_pending = true;
            }
            return;
        }
        self.edits_ui.workspace_resync_pending = false;
        // This snapshot also consumes terminal changes already observed before
        // it started; output arriving during the read schedules the next pass.
        self.edits_ui.workspace_sync_debounce = None;
        self.edits_ui.workspace_background_refresh = background;
        self.edits_ui.workspace_revision += 1;
        let revision = self.edits_ui.workspace_revision;
        self.edits_ui.workspace_stats_task = None;
        self.edits_ui.workspace_conflicts_task = None;
        if self.edits_ui.workspace_root != root {
            self.edits_ui.conflicts.clear();
            self.edits_ui
                .file_views
                .borrow_mut()
                .retain(|key, _| !key.starts_with("workspace:"));
            self.edits_ui.workspace_files = Rc::new(Vec::new());
            self.edits_ui.workspace_sources = Rc::new(HashMap::new());
            self.edits_ui.workspace_branch = None;
            self.edits_ui.file_menu = None;
            self.edits_ui.file_action = None;
            self.edits_ui.workspace_watch_root = None;
            self.edits_ui.workspace_stamp = None;
            self.edits_ui.workspace_conflict_versions.clear();
            self.edits_ui.virtual_files.borrow_mut().take();
            self.edits_ui.workspace_notes.clear();
        }
        self.edits_ui.workspace_root = root.clone();
        self.edits_ui.workspace_error = None;
        let Some(root) = root else {
            self.edits_ui.workspace_files = Rc::new(Vec::new());
            self.edits_ui.workspace_notes.clear();
            self.edits_ui.workspace_error = Some("请先选择项目。".into());
            self.edits_ui.workspace_task = None;
            cx.notify();
            return;
        };
        let requested_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            if crate::ssh_project::is_remote(&root) {
                provider::Job::start(async move { edits::remote_workspace_changes(&root).await })?
                    .result()
                    .await
                    .map(|(files, notes)| (files, notes, HashMap::new(), None))
            } else {
                let inventory = crate::workspace_diff::inventory(&root)?;
                Ok((
                    inventory.files,
                    Vec::new(),
                    inventory.sources,
                    Some((
                        inventory.branch,
                        inventory.root,
                        inventory.head,
                        !inventory.conflict_labels.is_empty(),
                        inventory.conflict_versions,
                        inventory.stamp,
                    )),
                ))
            }
        });
        self.edits_ui.workspace_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.diff_repository_root().as_ref() != Some(&requested_root)
                    || this.edits_ui.workspace_root.as_ref() != Some(&requested_root)
                    || this.edits_ui.workspace_revision != revision
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_task.take() {
                    task.detach();
                }
                match result {
                    Ok((mut files, notes, mut sources, statistics)) => {
                        let old_files: HashMap<_, _> = this
                            .edits_ui
                            .workspace_files
                            .iter()
                            .map(|file| (&file.path, file))
                            .collect();
                        for file in &mut files {
                            if let (Some(old), Some(source), Some(previous)) = (
                                old_files.get(&file.path),
                                sources.get_mut(&file.path),
                                this.edits_ui.workspace_sources.get(&file.path),
                            ) {
                                if source.same_version(previous) {
                                    *file = (*old).clone();
                                    source.staged_stats = previous.staged_stats;
                                    source.unstaged_stats = previous.unstaged_stats;
                                    source.stats_ready = previous.stats_ready;
                                }
                            }
                        }
                        let valid: std::collections::HashSet<_> =
                            files.iter().map(|file| file.path.clone()).collect();
                        this.edits_ui.file_views.borrow_mut().retain(|key, view| {
                            !key.starts_with("workspace:")
                                || valid.contains(&view.read(cx).file.path)
                        });
                        this.edits_ui.workspace_files = Rc::new(files);
                        this.edits_ui.workspace_sources = Rc::new(sources);
                        if !background || this.edits_ui.conflicts.is_empty() {
                            this.edits_ui.workspace_notes = notes;
                        }
                        if let Some((branch, root, head, has_conflicts, conflict_versions, stamp)) =
                            statistics
                        {
                            let changed =
                                conflict_versions != this.edits_ui.workspace_conflict_versions;
                            let stamp_changed = stamp != this.edits_ui.workspace_stamp;
                            if !background || changed || stamp_changed {
                                this.git_commit.update(cx, |state, cx| {
                                    state.refresh_summary(requested_root.clone(), cx);
                                });
                            }
                            this.edits_ui.workspace_branch = branch;
                            this.edits_ui.workspace_watch_root = Some(root.clone());
                            this.edits_ui.workspace_stamp = stamp;
                            this.edits_ui.workspace_conflict_versions = conflict_versions;
                            if has_conflicts && (!background || changed) {
                                this.start_workspace_conflicts(root.clone(), revision, cx);
                            } else if !has_conflicts {
                                this.edits_ui.conflicts.clear();
                                this.edits_ui.workspace_notes.clear();
                            }
                            this.start_workspace_statistics(root, head, revision, cx);
                        } else {
                            this.edits_ui.conflicts.clear();
                        }
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error = Some(error);
                    }
                }
                if std::mem::take(&mut this.edits_ui.workspace_resync_pending) {
                    this.load_workspace_edits(true, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn start_workspace_conflicts(&mut self, root: PathBuf, revision: u64, cx: &mut Context<Self>) {
        let work_root = root.clone();
        let drafts: Vec<_> = self
            .edits_ui
            .conflicts
            .iter()
            .filter_map(|view| {
                let view = view.read(cx);
                (view.editor.read(cx).content() != view.file.original || view.task.is_some())
                    .then(|| view.file.path.clone())
            })
            .collect();
        let work = cx.background_executor().spawn(async move {
            let (files, notes) = crate::merge_conflicts::load(&work_root)?;
            let _ = &drafts;
            Ok::<_, String>((files, notes, false))
        });
        self.edits_ui.workspace_conflicts_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.edits_ui.workspace_revision != revision
                    || this.diff_repository_root() != this.edits_ui.workspace_root
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_conflicts_task.take() {
                    task.detach();
                }
                match result {
                    Ok((files, notes, resolved)) => {
                        let workspace = cx.entity().downgrade();
                        if resolved {
                            this.load_workspace_edits(true, cx);
                        }
                        let existing: HashMap<_, _> = this
                            .edits_ui
                            .conflicts
                            .iter()
                            .map(|view| (view.read(cx).file.path.clone(), view.clone()))
                            .collect();
                        this.edits_ui.conflicts = files
                            .into_iter()
                            .map(|file| {
                                existing
                                    .get(&file.path)
                                    .filter(|view| view.read(cx).file == file)
                                    .cloned()
                                    .unwrap_or_else(|| {
                                        let view = cx.new(|cx| {
                                            ConflictView::new(
                                                file,
                                                root.clone(),
                                                Some(
                                                    crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                                                        workspace.clone(),
                                                    ),
                                                ),
                                                cx,
                                            )
                                        });
                                        watch_row(&view, view.read(cx).list_link.clone(), cx);
                                        view
                                    })
                            })
                            .collect();
                        this.edits_ui.workspace_notes.extend(notes);
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error =
                            Some(format!("冲突详情读取失败，可继续查看其他文件：{error}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn start_workspace_statistics(
        &mut self,
        root: PathBuf,
        _head: Option<String>,
        revision: u64,
        cx: &mut Context<Self>,
    ) {
        // Large vendor updates stay metadata-only until a file is opened.
        if self.edits_ui.workspace_files.is_empty()
            || self.edits_ui.workspace_files.len() > crate::workspace_diff::EAGER_STATS_LIMIT
        {
            return;
        }
        let paths: Vec<_> = self
            .edits_ui
            .workspace_sources
            .values()
            .filter(|source| {
                !source.stats_ready
                    && source.status != crate::workspace_diff::FileStatus::Untracked
                    && source.status != crate::workspace_diff::FileStatus::Renamed
            })
            .map(|source| source.label.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let versions: std::collections::HashSet<_> = self
            .edits_ui
            .workspace_files
            .iter()
            .map(|file| file.id)
            .collect();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::scoped_statistics(&root, &paths) });
        self.edits_ui.workspace_stats_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.edits_ui.workspace_revision != revision
                    || this.diff_repository_root() != this.edits_ui.workspace_root
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_stats_task.take() {
                    task.detach();
                }
                match result {
                    Ok((staged, unstaged)) => {
                        let unchanged: std::collections::HashSet<_> = this
                            .edits_ui
                            .workspace_files
                            .iter()
                            .filter(|file| versions.contains(&file.id))
                            .map(|file| file.path.clone())
                            .collect();
                        for source in Rc::make_mut(&mut this.edits_ui.workspace_sources)
                            .values_mut()
                            .filter(|source| unchanged.contains(&source.path))
                        {
                            source.stats_ready = true;
                            source.staged_stats = (source.status
                                != crate::workspace_diff::FileStatus::Renamed)
                                .then(|| staged.get(&source.label).copied())
                                .flatten();
                            source.unstaged_stats = unstaged.get(&source.label).copied();
                        }
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error =
                            Some(format!("行数统计失败，可展开文件按需查看：{error}"))
                    }
                }
                cx.notify();
            });
        }));
    }
}
