use super::*;

impl AgentWorkspace {
    /// Writes a commit message from the staged diff with the configured model.
    pub(crate) fn generate_commit_message(
        &mut self,
        root: PathBuf,
        entry: Entity<PromptEditor>,
        cx: &mut Context<Self>,
    ) {
        if self.edits_ui.commit_generation.contains_key(&root) {
            return;
        }
        let config = match self.commit_model_config() {
            Ok(config) => config,
            Err(error) => {
                self.git_ui.toasts.update(cx, |toasts, cx| {
                    toasts.push(
                        gpui_glint::components::Toast::new("生成提交信息失败")
                            .description(error.clone()),
                        cx,
                    );
                });
                self.git_commit.update(cx, |state, cx| {
                    state.set_notice(root, error, cx);
                });
                cx.notify();
                return;
            }
        };
        self.git_commit.update(cx, |state, cx| {
            state.clear_notice(cx);
        });
        let prompt = self.history.commit_message.prompt().to_owned();
        let finished = root.clone();
        let task = self.spawn_commit_message(
            root.clone(),
            entry,
            config,
            prompt,
            cx,
            move |this, root, result, cx| {
                if let Some(task) = this.edits_ui.commit_generation.remove(&root) {
                    task.detach();
                }
                if let Err(error) = result {
                    this.git_ui.toasts.update(cx, |toasts, cx| {
                        toasts.push(
                            gpui_glint::components::Toast::new("生成提交信息失败")
                                .description(error.clone()),
                            cx,
                        );
                    });
                    this.git_commit.update(cx, |state, cx| {
                        state.set_notice(root, format!("生成提交信息失败：{error}"), cx);
                    });
                }
                cx.notify();
            },
        );
        self.edits_ui.commit_generation.insert(finished, task);
        cx.notify();
    }

    pub(super) fn git_commit_footer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let root = self.diff_repository_root()?;
        let p = self.theme.palette();
        let matches = self.edits_ui.workspace_root.as_ref() == Some(&root);
        let has_changes = matches
            && (self
                .edits_ui
                .workspace_sources
                .values()
                .any(|source| source.staged || source.unstaged)
                || !self.edits_ui.conflicts.is_empty());
        let generating = self.edits_ui.commit_generation.contains_key(&root);
        let model_picker = Some(commit_message::model_picker(
            CommitFooterIds::DIFF.model_picker,
            self.theme,
            self.commit_model_label(),
            self.commit_model_options(),
            self.commit_model_value(),
            self.edits_ui.commit_model_open,
            cx.entity().downgrade(),
            |this, open| this.edits_ui.commit_model_open = open,
            |this, value, cx| this.choose_commit_model(value, cx),
        ));
        render_commit_footer(
            &self.git_commit,
            CommitFooterProps {
                ids: CommitFooterIds::DIFF,
                root,
                theme: self.theme,
                can_commit: self.can_commit_workspace(cx),
                has_changes,
                generating,
                model_picker,
                bridge: Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                    cx.entity().downgrade(),
                )),
                outer_padding: px(12.),
                card_radius: px(14.),
                card_bg: p.surface,
                max_editor_height: px(117.),
            },
            cx,
        )
    }

    pub(super) fn can_commit_workspace(&self, cx: &App) -> bool {
        let Some(root) = self.diff_repository_root() else {
            return false;
        };
        let commit = self.git_commit.read(cx);
        self.edits_ui.workspace_mode
            && !crate::ssh_project::is_remote(&root)
            && self.edits_ui.workspace_root.as_ref() == Some(&root)
            && self.edits_ui.workspace_task.is_none()
            && self.edits_ui.workspace_conflicts_task.is_none()
            && self.edits_ui.workspace_error.is_none()
            && !self.repository_change_busy(cx)
            && !commit.is_committing()
            && !commit.is_acting()
            && self.edits_ui.conflicts.is_empty()
            && (commit.amend_last_commit()
                || self
                    .edits_ui
                    .workspace_sources
                    .values()
                    .any(|source| source.staged))
            && commit.draft_ready(&root, cx)
    }

    pub(super) fn stage_workspace_files(
        &mut self,
        sources: Vec<crate::workspace_diff::Source>,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_stage_busy(cx) {
            return;
        }
        if self.edits_ui.workspace_task.is_some() {
            self.edits_ui.workspace_task = None;
            self.edits_ui.workspace_revision += 1;
            self.edits_ui.workspace_background_refresh = false;
            self.edits_ui.workspace_resync_pending = true;
        }
        self.edits_ui
            .staging
            .enqueue_sources(&self.edits_ui.workspace_sources, &sources, staged);
        if self.edits_ui.staging.busy() {
            self.edits_ui.workspace_error = None;
            if self.edits_ui.staging.task.is_none() {
                self.start_next_stage(cx);
            }
        } else if std::mem::take(&mut self.edits_ui.staging.refresh_pending) {
            self.refresh_workspace_edits(cx);
        } else if std::mem::take(&mut self.edits_ui.workspace_resync_pending) {
            self.load_workspace_edits(true, cx);
        }
        cx.notify();
    }

    pub(super) fn start_next_stage(&mut self, cx: &mut Context<Self>) {
        if self.edits_ui.staging.task.is_some() {
            return;
        }
        let Some((staged, sources)) = self
            .edits_ui
            .staging
            .take_batch(&self.edits_ui.workspace_sources)
        else {
            if std::mem::take(&mut self.edits_ui.staging.refresh_pending) {
                self.refresh_workspace_edits(cx);
            } else if std::mem::take(&mut self.edits_ui.workspace_resync_pending) {
                self.load_workspace_edits(true, cx);
            }
            return;
        };
        let project = self.diff_repository_root();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::stage_and_refresh(&sources, staged) });
        self.edits_ui.staging.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.staging.task.take() {
                    task.detach();
                }
                if this.diff_repository_root() == project && this.edits_ui.workspace_root == project
                {
                    match result {
                        Ok(update) => {
                            let needs_refresh = this.apply_stage_update(update, cx);
                            this.edits_ui.staging.finish_ok(needs_refresh);
                            if let Some(root) = project.clone() {
                                this.git_commit.update(cx, |state, cx| {
                                    state.notify_workspace_changed(
                                        root,
                                        ChangeOrigin::DiffSidebar,
                                        cx,
                                    );
                                });
                            }
                        }
                        Err(error) => {
                            this.edits_ui.staging.finish_err();
                            this.edits_ui.workspace_error =
                                Some(format!("暂存操作失败：{error}；可刷新后重试"));
                        }
                    }
                } else {
                    this.edits_ui.staging.clear();
                }
                this.start_next_stage(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn apply_stage_update(
        &mut self,
        update: crate::workspace_diff::StageUpdate,
        cx: &mut Context<Self>,
    ) -> bool {
        // Acknowledge our own index write, but never swallow an external change
        // that happened before this request's initial snapshot.
        let external_change = self.edits_ui.workspace_stamp.is_some()
            && self.edits_ui.workspace_stamp != update.before_stamp;
        if self.edits_ui.workspace_stamp == update.before_stamp {
            self.edits_ui.workspace_stamp = update.inventory.stamp.clone();
        }
        let mut replacements: HashMap<_, _> = update
            .inventory
            .files
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect();
        let mut files: Vec<_> = self
            .edits_ui
            .workspace_files
            .iter()
            .filter_map(|file| {
                if update.affected.contains(&file.path) {
                    replacements.remove(&file.path)
                } else {
                    Some(file.clone())
                }
            })
            .collect();
        let mut additions: Vec<_> = replacements.into_values().collect();
        additions.sort_by(|a, b| a.label.cmp(&b.label));
        files.extend(additions);
        let sources = Rc::make_mut(&mut self.edits_ui.workspace_sources);
        sources.retain(|path, _| !update.affected.contains(path));
        sources.extend(update.inventory.sources);
        self.edits_ui.workspace_files = Rc::new(files);
        self.edits_ui.grouped_rows.borrow_mut().take();
        self.edits_ui.file_views.borrow_mut().retain(|_, view| {
            let path = &view.read(cx).file.path;
            !update.affected.contains(path) || sources.contains_key(path)
        });
        external_change
    }

    pub(super) fn stage_checkbox(
        &self,
        sources: Vec<crate::workspace_diff::Source>,
        checked: bool,
        selector: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.stage_control(StageTarget::Files(sources), checked, selector, cx)
    }

    pub(super) fn workspace_stage_busy(&self, cx: &App) -> bool {
        self.git_commit.read(cx).is_committing()
            || self.edits_ui.file_action_task.is_some()
            || self.edits_ui.workspace_task.is_some() && !self.edits_ui.workspace_background_refresh
    }

    pub(super) fn workspace_directory_sources<'a>(
        &'a self,
        directory: &'a str,
        layer: bool,
    ) -> impl Iterator<Item = &'a crate::workspace_diff::Source> {
        self.workspace_directory_all_sources(directory)
            .filter(move |source| {
                if layer {
                    source.staged
                } else {
                    source.unstaged
                }
            })
    }

    pub(super) fn workspace_directory_all_sources<'a>(
        &'a self,
        directory: &'a str,
    ) -> impl Iterator<Item = &'a crate::workspace_diff::Source> {
        self.edits_ui
            .workspace_sources
            .values()
            .filter(move |source| {
                source.label == directory
                    || source
                        .label
                        .strip_prefix(directory)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            })
    }

    pub(super) fn stage_control(
        &self,
        target: StageTarget,
        checked: bool,
        selector: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let weak = cx.entity().downgrade();
        let intents = self.edits_ui.staging.intents();
        let display_checked = match &target {
            StageTarget::Files(sources) if sources.len() == 1 => intents
                .get(sources[0].path.to_string_lossy().as_ref())
                .copied()
                .unwrap_or(checked),
            _ => checked,
        };
        let busy = self.workspace_stage_busy(cx);
        let mut checkbox = gpui_glint::components::Checkbox::new("")
            .checked(display_checked)
            .theme(self.theme);
        if !busy {
            checkbox = checkbox.on_change(move |staged, _, cx| {
                cx.stop_propagation();
                let _ = weak.update(cx, |this, cx| {
                    let sources = match &target {
                        StageTarget::Files(sources) => sources.clone(),
                        StageTarget::Directory(path, layer) => this
                            .workspace_directory_sources(path, *layer)
                            .cloned()
                            .collect(),
                        StageTarget::Group(group) => this
                            .edits_ui
                            .workspace_sources
                            .values()
                            .filter(|source| {
                                if *group {
                                    source.staged
                                } else {
                                    source.unstaged
                                }
                            })
                            .cloned()
                            .collect(),
                    };
                    this.stage_workspace_files(sources, staged, cx);
                });
            });
        }
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex_shrink_0()
            .p_1()
            .when(busy, |row| row.opacity(0.4))
            .child(checkbox.render())
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    pub(super) fn git_group_rows(&self, files: Rc<Vec<Change>>, scope: &str) -> Rc<Vec<GitRow>> {
        let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
        let mut cache = self.edits_ui.grouped_rows.borrow_mut();
        if let Some((cached, mode, rows)) = cache.as_mut() {
            if *mode == tree
                && (Rc::ptr_eq(cached, &files)
                    || cached.len() == files.len()
                        && cached.iter().zip(files.iter()).all(|(a, b)| a.id == b.id))
            {
                *cached = files.clone();
                return rows.clone();
            }
        }
        let mut result = Vec::new();
        for staged in [false, true] {
            let indices: Vec<_> = files
                .iter()
                .enumerate()
                .filter_map(|(i, file)| {
                    self.edits_ui
                        .workspace_sources
                        .get(&file.path)
                        .filter(|source| {
                            if staged {
                                source.staged
                            } else {
                                source.unstaged
                            }
                        })
                        .map(|_| i)
                })
                .collect();
            if indices.is_empty() && self.edits_ui.workspace_sources.is_empty() {
                continue;
            }
            result.push(GitRow::Group(staged, indices.len()));
            if tree {
                let group_scope = format!("{scope}:{}", if staged { "staged" } else { "unstaged" });
                let empty = Default::default();
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .get(&group_scope)
                    .unwrap_or(&empty);
                let subset: Vec<_> = indices.iter().map(|i| files[*i].clone()).collect();
                result.extend(
                    crate::workspace_tree::rows(&subset, collapsed)
                        .into_iter()
                        .map(|row| match row {
                            crate::workspace_tree::Row::File { index, depth } => {
                                GitRow::File(staged, indices[index], depth)
                            }
                            row => GitRow::Directory(staged, row),
                        }),
                );
            } else {
                result.extend(indices.into_iter().map(|i| GitRow::File(staged, i, 0)));
            }
        }
        let rows = Rc::new(result);
        *cache = Some((files, tree, rows.clone()));
        rows
    }

    pub(super) fn git_group_row(
        &self,
        row: &GitRow,
        files: &[Change],
        scope: &str,
        link: Option<(gpui::ListState, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match row {
            GitRow::Group(staged, count) => ChangeNavigation::group_element(
                if *staged { "已暂存" } else { "未暂存" },
                *count,
                false,
            )
            .child(div().flex_1())
            .child(self.stage_control(
                StageTarget::Group(*staged),
                *staged,
                format!("stage-group:{staged}"),
                cx,
            ))
            .into_any_element(),
            GitRow::Directory(staged, row) => {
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
                let group_scope =
                    format!("{scope}:{}", if *staged { "staged" } else { "unstaged" });
                let menu_path = path.clone();
                ChangeNavigation::directory_element(
                    format!("git-directory:{group_scope}:{path}"),
                    label.clone(),
                    *depth,
                    *count,
                    *collapsed,
                    self.theme,
                )
                .child(self.stage_control(
                    StageTarget::Directory(path.clone(), *staged),
                    *staged,
                    format!("stage-directory:{path}:{staged}"),
                    cx,
                ))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.open_diff_directory_menu(
                            menu_path.clone(),
                            event.position,
                            window,
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let collapsed = this
                        .edits_ui
                        .collapsed_directories
                        .entry(group_scope.clone())
                        .or_default();
                    if !collapsed.remove(&path) {
                        collapsed.insert(path.clone());
                    }
                    this.edits_ui.grouped_rows.borrow_mut().take();
                    cx.notify();
                }))
                .into_any_element()
            }
            GitRow::File(staged, index, depth) => {
                let file = &files[*index];
                let group_scope =
                    format!("{scope}:{}", if *staged { "staged" } else { "unstaged" });
                self.file_row(
                    file,
                    &group_scope,
                    link,
                    (self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree)
                        .then_some(*depth),
                    false,
                    false,
                    cx,
                )
                .into_any_element()
            }
        }
    }

    pub(super) fn compact_workspace_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let rows = self.git_group_rows(files.clone(), &scope);
        let conflicts = self.edits_ui.conflicts.clone();
        let conflict_scope = format!("{scope}:conflicts");
        let conflict_rows = self.conflict_rows(&conflicts, &conflict_scope, cx);
        let prefix = if conflicts.is_empty() {
            0
        } else {
            conflict_rows.len() + 1
        };
        let count = prefix + rows.len();
        let render_row = {
            let files = files.clone();
            let scope = scope.clone();
            let rows = rows.clone();
            let conflicts = conflicts.clone();
            move |this: &AgentWorkspace,
                  index: usize,
                  link: Option<(gpui::ListState, usize)>,
                  cx: &mut Context<AgentWorkspace>| {
                if prefix > 0 && index == 0 {
                    return ChangeNavigation::group_element("待解决冲突", conflicts.len(), true)
                        .into_any_element();
                }
                if index < prefix {
                    let (i, depth) = match &conflict_rows[index - 1] {
                        crate::workspace_tree::Row::Directory { .. } => {
                            return this.conflict_directory_row(
                                &conflict_rows[index - 1],
                                &conflict_scope,
                                cx,
                            );
                        }
                        crate::workspace_tree::Row::File { index, depth } => (*index, *depth),
                    };
                    let view = &conflicts[i];
                    view.update(cx, |view, cx| {
                        *view.list_link.borrow_mut() = link;
                        let depth = (this.history.workspace_display
                            == crate::workspace_tree::DisplayMode::Tree)
                            .then_some(depth);
                        if view.tree_depth != depth {
                            view.tree_depth = depth;
                            cx.notify();
                        }
                        if view.theme != this.theme {
                            view.theme = this.theme;
                            view.editor
                                .update(cx, |editor, cx| editor.set_theme(this.theme, cx));
                            cx.notify();
                        }
                    });
                    return view.clone().into_any_element();
                }
                this.git_group_row(&rows[index - prefix], &files, &scope, link, cx)
            }
        };
        let ids = conflicts
            .iter()
            .map(|view| view.entity_id())
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.grouped_list.borrow_mut();
        if cache.as_ref().is_none_or(|(_, cached_ids, state, _)| {
            *cached_ids != ids || state.item_count() < prefix
        }) {
            let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(96.));
            state.reset_with_uniform_height(count, px(49.));
            self.edits_ui.grouped_width.set(px(0.));
            *cache = Some((rows.clone(), ids, state, files.clone()));
        } else if let Some((old_rows, _, state, old_files)) = cache.as_mut() {
            if !Rc::ptr_eq(old_rows, &rows) {
                let old_keys: Vec<_> = old_rows.iter().map(|row| row.key(old_files)).collect();
                let new_keys: Vec<_> = rows.iter().map(|row| row.key(&files)).collect();
                let common = old_keys
                    .iter()
                    .zip(&new_keys)
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = old_keys[common..]
                    .iter()
                    .rev()
                    .zip(new_keys[common..].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                if common + suffix < old_keys.len() || common + suffix < new_keys.len() {
                    let top = state.logical_scroll_top();
                    let anchor = top
                        .item_ix
                        .checked_sub(prefix)
                        .and_then(|index| old_keys.get(index))
                        .and_then(|key| new_keys.iter().position(|candidate| candidate == key));
                    state.splice(
                        prefix + common..prefix + old_keys.len() - suffix,
                        new_keys.len() - common - suffix,
                    );
                    state.clone().with_uniform_item_height(px(49.));
                    if let Some(index) = anchor {
                        state.scroll_to(gpui::ListOffset {
                            item_ix: prefix + index,
                            offset_in_item: top.offset_in_item,
                        });
                    }
                }
                *old_rows = rows.clone();
            }
            *old_files = files.clone();
        }
        let state = cache.as_ref().unwrap().2.clone();
        let link = state.clone();
        let weak = cx.entity().downgrade();
        let list = gpui::list(state.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| {
                render_row(this, index, Some((link.clone(), index)), cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .w_full();
        let weak = cx.entity().downgrade();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_children_prepainted(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some((_, _, state, _)) = &*this.edits_ui.grouped_list.borrow() {
                        let width = state.viewport_bounds().size.width;
                        if width > px(0.) && this.edits_ui.grouped_width.replace(width) != width {
                            state.clone().with_uniform_item_height(px(49.));
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    }
                });
            })
            .id("grouped-workspace-files")
            .relative()
            .pr(px(12.))
            .child(list)
            .child(
                Scrollbar::vertical_list(&state, &self.edits_ui.navigation_bar)
                    .theme(self.theme)
                    .render()
                    .absolute()
                    .right_0()
                    .top_0(),
            )
    }
}
