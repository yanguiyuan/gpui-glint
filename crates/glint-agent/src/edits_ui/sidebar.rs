use super::*;

impl AgentWorkspace {
    fn handle_file_diff_event(&mut self, event: &FileDiffEvent, cx: &mut Context<Self>) {
        match event {
            FileDiffEvent::SyncPrefetch => self.sync_workspace_diff_prefetch(cx),
            FileDiffEvent::OpenFileMenu {
                path,
                label,
                position,
                window,
            } => {
                let path = path.clone();
                let label = label.clone();
                let position = *position;
                let handle = *window;
                let weak = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = cx.update_window(handle, |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.open_diff_file_menu(path, label, position, window, cx);
                        });
                    });
                });
            }
            FileDiffEvent::StageFile { source, staged } => {
                self.stage_workspace_files(vec![source.clone()], *staged, cx);
            }
            FileDiffEvent::UndoFile(path) => {
                self.undo_session_edits(Some(path.clone()), cx);
            }
        }
    }

    pub(super) fn file_row(
        &self,
        file: &Change,
        scope: &str,
        link: Option<(gpui::ListState, usize)>,
        tree_depth: Option<usize>,
        can_undo: bool,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> Entity<FileDiff> {
        let key = format!("{scope}:{}", file.path.display());
        let mut views = self.edits_ui.file_views.borrow_mut();
        let mut created = false;
        let view = views
            .entry(key)
            .or_insert_with(|| {
                created = true;
                let view = cx.new(|_| FileDiff::new(file.clone()));
                watch_row(&view, view.read(cx).list_link.clone(), cx);
                view
            })
            .clone();
        drop(views);
        if created {
            cx.subscribe(&view, |this, _, event: &FileDiffEvent, cx| {
                this.handle_file_diff_event(event, cx);
            })
            .detach();
        }
        let stage_busy = self.workspace_stage_busy(cx);
        let intents = self.edits_ui.staging.intents();
        view.update(cx, |view, cx| {
            *view.list_link.borrow_mut() = link;
            let mut display_file = file.clone();
            if self.edits_ui.workspace_mode
                && let Some(source) = self.edits_ui.workspace_sources.get(&file.path)
            {
                let stats = if scope.ends_with(":staged") {
                    source.staged_stats
                } else if scope.ends_with(":unstaged") {
                    source.unstaged_stats
                } else {
                    source.stats
                };
                if let Some((a, r)) = stats {
                    display_file.added = a;
                    display_file.removed = r;
                }
            }
            view.set_file(&display_file, cx);
            view.set_diff_style(self.history.diff_style, cx);
            if view.detail != self.edits_ui.expanded {
                view.detail = self.edits_ui.expanded;
                cx.notify();
            }
            if view.tree_depth != tree_depth {
                view.tree_depth = tree_depth;
                cx.notify();
            }
            view.source = if self.edits_ui.workspace_mode {
                self.edits_ui
                    .workspace_sources
                    .get(&file.path)
                    .map(|source| {
                        if scope.ends_with(":staged") {
                            source.for_layer(true)
                        } else if scope.ends_with(":unstaged") {
                            source.for_layer(false)
                        } else {
                            source.clone()
                        }
                    })
            } else {
                None
            };
            let status = view.source.as_ref().map(|source| source.status);
            if view.status != status {
                view.status = status;
                cx.notify();
            }
            if view.side_by_side != self.edits_ui.expanded {
                view.side_by_side = self.edits_ui.expanded;
                if let Some(card) = &view.card {
                    card.update(cx, |card, cx| card.set_side_by_side(view.side_by_side, cx));
                }
                cx.notify();
            }
            let stage_checked = view
                .source
                .as_ref()
                .and_then(|source| {
                    source.layer.map(|staged| {
                        intents
                            .get(source.path.to_string_lossy().as_ref())
                            .copied()
                            .unwrap_or(staged)
                    })
                })
                .unwrap_or(false);
            if view.stage_checked != stage_checked || view.stage_busy != stage_busy {
                view.stage_checked = stage_checked;
                view.stage_busy = stage_busy;
                cx.notify();
            }
            view.prefetch = view
                .source
                .as_ref()
                .filter(|source| source.layer.is_some() && !diff_on_demand(&source.label))
                .map(|_| self.edits_ui.diff_prefetch.clone());
            let undo_visible = !self.edits_ui.workspace_mode && !self.edits_ui.single_mode;
            if view.undo_visible != undo_visible || view.undo_enabled != can_undo {
                view.undo_visible = undo_visible;
                view.undo_enabled = can_undo;
                cx.notify();
            }
            if reveal {
                view.reveal(self.edits_ui.reveal_revision, cx);
            }
        });
        view
    }

    pub(super) fn virtual_workspace_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let rows = if self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree {
            let mut cache = self.edits_ui.tree_cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|(cached_scope, cached_files, _)| {
                    cached_scope != &scope || !Rc::ptr_eq(cached_files, &files)
                })
            {
                let empty = Default::default();
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .get(&scope)
                    .unwrap_or(&empty);
                *cache = Some((
                    scope.clone(),
                    files.clone(),
                    Rc::new(crate::workspace_tree::rows(&files, collapsed)),
                ));
            }
            Some(cache.as_ref().unwrap().2.clone())
        } else {
            None
        };
        let row_count = rows.as_ref().map_or(files.len(), |rows| rows.len());
        let conflicts = self.edits_ui.conflicts.clone();
        let conflict_scope = format!("{scope}:conflicts");
        let conflict_rows = self.conflict_rows(&conflicts, &conflict_scope, cx);
        let notes = self.edits_ui.workspace_notes.clone();
        let prefix = if conflicts.is_empty() {
            0
        } else {
            conflict_rows.len() + 1
        };
        let count = prefix + row_count + notes.len();
        let mut cached = self.edits_ui.virtual_files.borrow_mut();
        let same_rows = cached.as_ref().is_some_and(|cache| cache.rows == rows);
        if let Some(cache) = cached.as_mut() {
            if cache.scope == scope && cache.conflict_rows != conflict_rows {
                cache.state.splice(0..cache.prefix, prefix);
                cache.prefix = prefix;
                cache.conflict_rows = conflict_rows.clone();
            }
            if cache.scope == scope
                && !same_rows
                && cache.files.len() == files.len()
                && cache
                    .files
                    .iter()
                    .zip(files.iter())
                    .all(|(a, b)| a.id == b.id)
            {
                if let (Some(old), Some(new)) = (&cache.rows, &rows) {
                    if cache.state.item_count() == prefix + old.len() + notes.len() {
                        let common = old
                            .iter()
                            .zip(new.iter())
                            .take_while(|(a, b)| a == b)
                            .count();
                        let suffix = old[common..]
                            .iter()
                            .rev()
                            .zip(new[common..].iter().rev())
                            .take_while(|(a, b)| a == b)
                            .count();
                        cache.state.splice(
                            prefix + common..prefix + old.len() - suffix,
                            new.len() - common - suffix,
                        );
                        cache.state.clone().with_uniform_item_height(px(49.));
                        cache.rows = rows.clone();
                        cache.files = files.clone();
                    }
                }
            }
            if cache.scope == scope
                && same_rows
                && !Rc::ptr_eq(&cache.files, &files)
                && cache.state.item_count() == count
                && cache.files.len() == files.len()
                && cache
                    .files
                    .iter()
                    .zip(files.iter())
                    .all(|(a, b)| a.id == b.id)
            {
                // Background statistics must not reset scroll position or disclosures.
                cache.files = files.clone();
            }
        }
        if cached.as_ref().is_none_or(|cache| {
            cache.rows != rows || cache.scope != scope || !Rc::ptr_eq(&cache.files, &files)
        }) {
            let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(96.));
            state.reset_with_uniform_height(count, px(49.));
            *cached = Some(VirtualFiles {
                files: files.clone(),
                rows: rows.clone(),
                scope: scope.clone(),
                state,
                expanded: self.edits_ui.expanded,
                measured_width: px(0.),
                prefix,
                conflict_rows: conflict_rows.clone(),
            });
        }
        let cached = cached.as_mut().unwrap();
        if cached.expanded != self.edits_ui.expanded {
            cached.expanded = self.edits_ui.expanded;
            cached.state.remeasure();
        }
        let state = cached.state.clone();
        let link_state = state.clone();
        let weak = cx.entity().downgrade();
        let layout_weak = weak.clone();
        let list = gpui::list(state.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| {
                if prefix > 0 && index == 0 {
                    return div()
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::GitConflict.render(13.))
                        .child(format!("待解决冲突 · {}", conflicts.len()))
                        .into_any_element();
                }
                if index < prefix {
                    let (file_index, depth) = match &conflict_rows[index - 1] {
                        crate::workspace_tree::Row::Directory { .. } => {
                            return this.conflict_directory_row(
                                &conflict_rows[index - 1],
                                &conflict_scope,
                                cx,
                            );
                        }
                        crate::workspace_tree::Row::File { index, depth } => (*index, *depth),
                    };
                    let view = &conflicts[file_index];
                    view.update(cx, |view, cx| {
                        let depth = (this.history.workspace_display
                            == crate::workspace_tree::DisplayMode::Tree)
                            .then_some(depth);
                        if view.tree_depth != depth {
                            view.tree_depth = depth;
                            cx.notify();
                        }
                        *view.list_link.borrow_mut() = Some((link_state.clone(), index));
                    });
                    return view.clone().into_any_element();
                }
                let row_index = index - prefix;
                let (file_index, depth) = match rows.as_ref().and_then(|rows| rows.get(row_index)) {
                    Some(crate::workspace_tree::Row::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                    }) => {
                        let path = path.clone();
                        let directory_scope = scope.clone();
                        let selector = format!("workspace-directory:{path}");
                        let p = this.theme(cx).palette();
                        return div()
                            .id(SharedString::from(format!(
                                "workspace-directory:{scope}:{path}"
                            )))
                            .debug_selector(move || selector.clone())
                            .h(px(34.))
                            .pr_3()
                            .pl(px(12. + *depth as f32 * 16.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .child(
                                Icon::disclosure(13., !*collapsed)
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted)),
                            )
                            .child(
                                Icon::Folder
                                    .render(15.)
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .child(label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(count.to_string()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let collapsed = this
                                    .edits_ui
                                    .collapsed_directories
                                    .entry(directory_scope.clone())
                                    .or_default();
                                if !collapsed.remove(&path) {
                                    collapsed.insert(path.clone());
                                }
                                this.edits_ui.tree_cache.borrow_mut().take();
                                cx.notify();
                            }))
                            .into_any_element();
                    }
                    Some(crate::workspace_tree::Row::File { index, depth }) => {
                        (*index, Some(*depth))
                    }
                    None => (row_index, None),
                };
                if row_index < row_count {
                    if let Some(file) = files.get(file_index) {
                        return this
                            .file_row(
                                file,
                                &scope,
                                Some((link_state.clone(), index)),
                                depth,
                                false,
                                false,
                                cx,
                            )
                            .into_any_element();
                    }
                }
                div()
                    .px_3()
                    .text_size(px(11.))
                    .text_color(rgb(this.theme(cx).palette().text_muted))
                    .child(
                        notes
                            .get(row_index.saturating_sub(row_count))
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .w_full();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .on_children_prepainted(move |_, _, cx| {
                let _ = layout_weak.update(cx, |this, cx| {
                    let mut cache = this.edits_ui.virtual_files.borrow_mut();
                    let Some(cache) = cache.as_mut() else {
                        return;
                    };
                    let width = cache.state.viewport_bounds().size.width;
                    if width > px(0.) && cache.measured_width != width {
                        cache.measured_width = width;
                        // GPUI clears all off-screen height hints on the first paint
                        // and on width changes. Restore estimates after that pass,
                        // retaining actual heights for measured/open Diff rows.
                        cache.state.clone().with_uniform_item_height(px(49.));
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .child(list)
    }

    pub fn edits_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let workspace_mode = self.edits_ui.workspace_mode;
        let root_matches = self.edits_ui.workspace_root == self.diff_repository_root();
        let files = if workspace_mode {
            if root_matches {
                self.edits_ui.workspace_files.clone()
            } else {
                Rc::new(Vec::new())
            }
        } else if self.edits_ui.single_mode {
            if let Some(files) = &self.edits_ui.turn_files {
                files.clone()
            } else if let Some(change) = &self.edits_ui.single_change {
                Rc::new(vec![change.clone()])
            } else if let Some(latest) = self.latest_session_change() {
                Rc::new(vec![latest])
            } else {
                Rc::new(Vec::new())
            }
        } else {
            self.session_edits()
        };
        let reveal_index = if workspace_mode {
            None
        } else {
            files
                .iter()
                .position(|file| Some(&file.path) == self.edits_ui.selected.as_ref())
        };
        let workspace = cx.entity();
        let mut list = div()
            .on_children_prepainted(move |_, _, cx| {
                workspace.update(cx, |this, cx| {
                    if this.edits_ui.reveal_pending.replace(false) {
                        if let Some(index) = reveal_index {
                            this.edits_ui.sidebar_scroll.scroll_to_item(index);
                        } else {
                            this.edits_ui
                                .sidebar_scroll
                                .set_offset(point(px(0.), px(0.)));
                        }
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("edited-files-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.edits_ui.sidebar_scroll)
            .flex()
            .flex_col();
        let scope = if workspace_mode {
            format!("workspace:{:?}", self.edits_ui.workspace_root)
        } else if self.edits_ui.single_mode {
            if let Some(files) = &self.edits_ui.turn_files {
                format!("turn:{}:{}", self.history.active, files[0].id)
            } else if let Some(change) = &self.edits_ui.single_change {
                format!("single:{}", change.id)
            } else {
                format!("single:{}", self.history.active)
            }
        } else {
            format!("session:{}", self.history.active)
        };
        let grouped = workspace_mode && root_matches && self.edits_ui.workspace_sources.len() > 0;
        let virtualized = !grouped
            && !self.edits_ui.expanded
            && workspace_mode
            && (files.len() + self.edits_ui.conflicts.len() > 128
                || ((!files.is_empty() || !self.edits_ui.conflicts.is_empty())
                    && self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree));
        if virtualized {
            list = div()
                .id("edited-files-scroll")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.virtual_workspace_files(files.clone(), scope.clone(), cx));
        }
        if !grouped
            && !self.edits_ui.expanded
            && !virtualized
            && workspace_mode
            && root_matches
            && !self.edits_ui.conflicts.is_empty()
        {
            for view in &self.edits_ui.conflicts {
                view.update(cx, |view, cx| {
                    if view.tree_depth.take().is_some() {
                        cx.notify();
                    }
                    view.list_link.borrow_mut().take();
                });
            }
            list = list
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::GitConflict.render(13.))
                        .child(format!("待解决冲突 · {}", self.edits_ui.conflicts.len())),
                )
                .children(self.edits_ui.conflicts.iter().cloned());
        }
        let can_undo = !workspace_mode
            && !self.edits_ui.single_mode
            && !self.any_run_busy()
            && self.edits_ui.undo_task.is_none()
            && self.queued_requests.is_empty();
        if !grouped && !self.edits_ui.expanded && !virtualized {
            for (index, file) in files.iter().enumerate() {
                let view = self.file_row(
                    file,
                    &scope,
                    None,
                    None,
                    can_undo,
                    reveal_index == Some(index),
                    cx,
                );
                list = list.child(view);
            }
        }
        if grouped && !self.edits_ui.expanded {
            list = self.compact_workspace_files(files.clone(), scope.clone(), cx);
        }
        let workspace_status = if !workspace_mode {
            None
        } else if !root_matches {
            Some("项目已切换，请刷新工作区变更。".to_owned())
        } else if self.edits_ui.staging.busy() {
            Some("正在更新暂存区…".to_owned())
        } else if self.edits_ui.workspace_task.is_some() {
            Some("正在读取 Git 工作区文件清单…".to_owned())
        } else if self.edits_ui.workspace_conflicts_task.is_some() {
            Some("文件清单已就绪，正在读取冲突详情…".to_owned())
        } else if self.edits_ui.workspace_stats_task.is_some() {
            Some("文件清单已就绪，正在后台统计改动行数…".to_owned())
        } else {
            self.edits_ui.workspace_error.clone()
        };
        let source_weak = cx.entity().downgrade();
        let mut body = div()
            .when(self.edits_ui.expanded, |body| body.w_full())
            .when(!self.edits_ui.expanded, |body| {
                body.w(px(self.layout.right_sidebar_width))
            })
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .border_l_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.panel))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.edits_ui.single_mode {
                                format!(
                                    "{} · {}",
                                    if self.edits_ui.turn_files.is_some() {
                                        "本轮变更"
                                    } else {
                                        "单次修改"
                                    },
                                    files.len()
                                )
                            } else if workspace_mode
                                && files.is_empty()
                                && (self.edits_ui.workspace_task.is_some()
                                    || (self.edits_ui.workspace_conflicts_task.is_some()
                                        && self.edits_ui.conflicts.is_empty()))
                            {
                                "文件变更 · 读取中".into()
                            } else {
                                format!(
                                    "文件变更 · {}",
                                    files.len()
                                        + if workspace_mode && root_matches {
                                            self.edits_ui.conflicts.len()
                                        } else {
                                            0
                                        }
                                )
                            }),
                    )
                    .children(self.repository_select(crate::panel_repositories::Panel::Diff, cx))
                    .when(!workspace_mode && !self.edits_ui.single_mode, |header| {
                        header
                            .child(
                                Button::new("全部撤销")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .when(!can_undo || files.is_empty(), |button| button.disabled())
                                    .theme(self.theme(cx))
                                    .render()
                                    .debug_selector(|| "undo-session-changes".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.undo_session_edits(None, cx)
                                    })),
                            )
                            .child(div().w(px(1.)).h(px(14.)).bg(rgb(p.border)))
                    })
                    .child(
                        IconButton::new(
                            if self.edits_ui.expanded {
                                Icon::Collapse
                            } else {
                                Icon::Expand
                            },
                            if self.edits_ui.expanded {
                                "恢复侧栏 Diff"
                            } else {
                                "展开 Diff，左右对照"
                            },
                        )
                        .plain()
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "edits-panel-expand".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edits_ui.expanded = !this.edits_ui.expanded;
                            cx.notify();
                        })),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭面板")
                            .plain()
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edits_ui.open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "diff-source-toolbar".into())
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new(if self.edits_ui.turn_files.is_some() {
                                "本轮变更"
                            } else {
                                "单次修改"
                            }),
                            SegmentOption::new("会话记录"),
                            SegmentOption::new("Git 工作区"),
                        ])
                        .id("edit-diff-source")
                        .compact()
                        .selected(if workspace_mode {
                            2
                        } else if self.edits_ui.single_mode {
                            0
                        } else {
                            1
                        })
                        .theme(self.theme(cx))
                        .on_change(move |index, _, cx| {
                            let _ = source_weak.update(cx, |this, cx| {
                                match index {
                                    0 => {
                                        this.edits_ui.workspace_mode = false;
                                        this.edits_ui.single_mode = true;
                                        if this.edits_ui.turn_files.is_none()
                                            && this.edits_ui.single_change.is_none()
                                        {
                                            this.edits_ui.single_change =
                                                this.latest_session_change();
                                            if let Some(change) = &this.edits_ui.single_change {
                                                this.edits_ui.selected = Some(change.path.clone());
                                            }
                                        }
                                        this.edits_ui.reveal_pending.set(true);
                                    }
                                    1 => {
                                        this.edits_ui.workspace_mode = false;
                                        this.edits_ui.single_mode = false;
                                        this.edits_ui.reveal_pending.set(true);
                                    }
                                    2 => {
                                        this.edits_ui.workspace_mode = true;
                                        this.edits_ui.single_mode = false;
                                        this.edits_ui.reveal_pending.set(true);
                                        this.refresh_workspace_edits(cx);
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            });
                        })
                        .render(),
                    )
                    .when(workspace_mode && root_matches, |row| {
                        row.children(self.edits_ui.workspace_branch.as_ref().map(|branch| {
                            Tooltip::new(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .max_w(px(200.))
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(Icon::GitBranch.render(13.))
                                    .child(div().truncate().child(branch.clone())),
                                format!("当前分支：{branch}"),
                            )
                            .theme(self.theme(cx))
                            .render(cx)
                        }))
                    })
                    .child(div().flex_1().min_w_0().overflow_hidden().when_some(
                        workspace_status,
                        |slot, status| {
                            slot.child(
                                Tooltip::new(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(status.clone()),
                                    status,
                                )
                                .theme(self.theme(cx))
                                .render(cx)
                                .w_full()
                                .min_w_0(),
                            )
                        },
                    ))
                    .when(workspace_mode, |row| {
                        row.child(
                            Tooltip::new(
                                IconButton::new(Icon::Refresh, "刷新 Git 工作区")
                                    .plain()
                                    .theme(self.theme(cx))
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_workspace_edits(cx)
                                    })),
                                "刷新 Git 工作区",
                            )
                            .theme(self.theme(cx))
                            .render(cx),
                        )
                    }),
            );
        if let Some((id, message)) = &self.edits_ui.undo_notice
            && *id == self.history.active
        {
            body = body.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child(message.clone()),
            );
        }
        if workspace_mode {
            if root_matches && !virtualized {
                for note in &self.edits_ui.workspace_notes {
                    list = list.child(
                        div()
                            .px_3()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(note.clone()),
                    );
                }
            }
        }
        if files.is_empty()
            && (!workspace_mode
                || self.edits_ui.conflicts.is_empty()
                    && self.edits_ui.workspace_task.is_none()
                    && self.edits_ui.workspace_conflicts_task.is_none()
                    && self.edits_ui.workspace_error.is_none())
        {
            list = list.child(
                div()
                    .flex_1()
                    .min_h(px(160.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_6()
                    .text_center()
                    .text_color(rgb(p.text_muted))
                    .child(
                        if workspace_mode {
                            Icon::CheckCircle
                        } else {
                            Icon::Text
                        }
                        .render(22.)
                        .opacity(0.45),
                    )
                    .child(div().text_size(px(12.)).child(if workspace_mode {
                        "暂无可显示的文本变更。"
                    } else if self.edits_ui.single_mode {
                        "当前会话暂无单次修改记录。"
                    } else {
                        "当前会话暂无文件工具记录的修改。"
                    })),
            );
        }
        let loading_files = workspace_mode
            && root_matches
            && files.is_empty()
            && self.edits_ui.conflicts.is_empty()
            && self.edits_ui.workspace_task.is_some();
        if self.edits_ui.expanded && !loading_files {
            list =
                self.expanded_edit_files(files.clone(), scope, can_undo, root_matches, window, cx);
        }
        if loading_files {
            list = list.child(
                div()
                    .p_3()
                    .debug_selector(|| "workspace-files-loading-skeleton".into())
                    .child(
                        Skeleton::new("workspace-files-loading")
                            .lines(8)
                            .height(12.)
                            .gap(20.)
                            .theme(self.theme(cx)),
                    ),
            );
        }
        let has_commit_draft = self
            .diff_repository_root()
            .is_some_and(|root| self.git_commit.read(cx).has_nonempty_draft(&root, cx));
        let commit_active = self.git_commit.read(cx).is_committing()
            || self
                .diff_repository_root()
                .is_some_and(|root| self.edits_ui.commit_generation.contains_key(&root));
        let show_commit_footer = workspace_mode
            && !self.edits_ui.expanded
            && (!files.is_empty()
                || !self.edits_ui.conflicts.is_empty()
                || has_commit_draft
                || commit_active);
        body.child(list)
            .when(show_commit_footer, |body| {
                body.children(self.git_commit_footer(cx))
            })
    }

    pub(super) fn expanded_edit_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        can_undo: bool,
        root_matches: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::workspace_tree::Row;
        let p = self.theme(cx).palette();
        let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
        let grouped = self.edits_ui.workspace_mode
            && root_matches
            && (!self.edits_ui.workspace_sources.is_empty() || !self.edits_ui.conflicts.is_empty());
        let conflicts = if grouped {
            self.edits_ui.conflicts.as_slice()
        } else {
            &[]
        };
        let mut rows = Vec::new();
        if !conflicts.is_empty() {
            rows.push(ChangeRow::Group {
                title: "待解决冲突".into(),
                count: conflicts.len(),
                staged: None,
            });
            for row in self
                .conflict_rows(conflicts, &format!("{scope}:conflicts"), cx)
                .iter()
            {
                match row {
                    Row::File { index, depth } => {
                        let file = &conflicts[*index].read(cx).file;
                        rows.push(ChangeRow::File {
                            path: file.path.to_string_lossy().into_owned(),
                            label: change_file_label(&file.label, tree),
                            depth: *depth,
                            status: Some(ChangeStatus::Conflict),
                            staged: false,
                            additions: None,
                            deletions: None,
                            binary: false,
                        });
                    }
                    directory => rows.push(change_directory(directory, None)),
                }
            }
        }
        if grouped {
            for row in self.git_group_rows(files.clone(), &scope).iter() {
                rows.push(match row {
                    GitRow::Group(staged, count) => ChangeRow::Group {
                        title: if *staged { "已暂存" } else { "未暂存" }.into(),
                        count: *count,
                        staged: Some(*staged),
                    },
                    GitRow::Directory(staged, row) => change_directory(row, Some(*staged)),
                    GitRow::File(staged, index, depth) => {
                        let file = &files[*index];
                        let source = &self.edits_ui.workspace_sources[&file.path];
                        let stats = source.layer_stats(*staged);
                        ChangeRow::File {
                            path: file.path.to_string_lossy().into_owned(),
                            label: change_file_label(&file.label, tree),
                            depth: *depth,
                            status: Some(source.layer_status(*staged).into()),
                            staged: *staged,
                            additions: stats.map(|(added, _)| added),
                            deletions: stats.map(|(_, removed)| removed),
                            binary: source.stats_ready && stats.is_none(),
                        }
                    }
                });
            }
        } else {
            let tree_rows = if tree {
                let mut cache = self.edits_ui.tree_cache.borrow_mut();
                if cache
                    .as_ref()
                    .is_none_or(|(key, cached, _)| key != &scope || !Rc::ptr_eq(cached, &files))
                {
                    let empty = Default::default();
                    let collapsed = self
                        .edits_ui
                        .collapsed_directories
                        .get(&scope)
                        .unwrap_or(&empty);
                    *cache = Some((
                        scope.clone(),
                        files.clone(),
                        Rc::new(crate::workspace_tree::rows(&files, collapsed)),
                    ));
                }
                cache.as_ref().unwrap().2.clone()
            } else {
                Rc::new(
                    (0..files.len())
                        .map(|index| Row::File { index, depth: 0 })
                        .collect(),
                )
            };
            rows.extend(tree_rows.iter().map(|row| match row {
                Row::File { index, depth } => {
                    let file = &files[*index];
                    ChangeRow::File {
                        path: file.path.to_string_lossy().into_owned(),
                        label: change_file_label(&file.label, tree),
                        depth: *depth,
                        status: None,
                        staged: false,
                        additions: Some(file.added),
                        deletions: Some(file.removed),
                        binary: false,
                    }
                }
                directory => change_directory(directory, None),
            }));
        }
        let selected = self
            .edits_ui
            .selected
            .as_ref()
            .filter(|path| {
                conflicts
                    .iter()
                    .any(|view| &view.read(cx).file.path == *path)
                    || files.iter().any(|file| &file.path == *path)
            })
            .cloned()
            .or_else(|| {
                conflicts
                    .first()
                    .map(|view| view.read(cx).file.path.clone())
            })
            .or_else(|| {
                files
                    .iter()
                    .find(|file| !grouped || !diff_on_demand(&file.label))
                    .map(|file| file.path.clone())
            });
        let selected_layer = selected
            .as_ref()
            .filter(|_| grouped)
            .and_then(|path| self.edits_ui.workspace_sources.get(path))
            .is_some_and(|source| {
                if self.edits_ui.selected_staged {
                    source.staged
                } else {
                    !source.unstaged
                }
            });
        let navigation = self.expanded_change_navigation(
            &scope,
            rows,
            selected
                .as_ref()
                .map(|path| (path.to_string_lossy().into_owned(), selected_layer)),
            grouped,
            window,
            cx,
        );
        let mut detail_bar = None;
        let mut conflict_header = None;
        let mut detail = div()
            .id("expanded-diff-content")
            .debug_selector(|| "expanded-diff-content".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll();
        if let Some(path) = selected.as_ref() {
            if let Some(view) = conflicts
                .iter()
                .find(|view| &view.read(cx).file.path == path)
            {
                let scroll_key = format!("{scope}:{}", path.display());
                let scroll = self
                    .edits_ui
                    .detail_scrolls
                    .borrow_mut()
                    .entry(scroll_key.clone())
                    .or_default()
                    .clone();
                let state = self
                    .edits_ui
                    .detail_scrollbars
                    .borrow_mut()
                    .entry(scroll_key)
                    .or_default()
                    .clone();
                detail_bar = Some(
                    Scrollbar::vertical(&scroll, &state)
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "diff-detail-vertical-scrollbar".into())
                        .absolute()
                        .right_0()
                        .top_0(),
                );
                detail = detail.track_scroll(&scroll).pr(px(12.));
                view.update(cx, |view, cx| {
                    view.reveal(scroll.clone(), self.edits_ui.reveal_revision, cx);
                    if view.tree_depth.take().is_some() || !view.expanded {
                        cx.notify();
                    }
                    view.list_link.borrow_mut().take();
                    view.expanded = true;
                });
                conflict_header = Some(view.read(cx).file_header(cx));
                detail = detail.child(view.clone());
            } else if let Some(file) = files.iter().find(|file| &file.path == path) {
                let group_scope = if grouped {
                    format!(
                        "{scope}:{}",
                        if selected_layer { "staged" } else { "unstaged" }
                    )
                } else {
                    scope.clone()
                };
                detail = detail
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(self.file_row(file, &group_scope, None, None, can_undo, false, cx));
            }
        }
        if selected.is_none() {
            detail = detail.child(
                div()
                    .p_4()
                    .text_color(rgb(p.text_muted))
                    .child("选择左侧文件查看 Diff。"),
            );
        }
        if self.edits_ui.workspace_mode {
            detail = detail.children(
                self.edits_ui
                    .workspace_notes
                    .iter()
                    .map(|note| div().px_3().text_size(px(11.)).child(note.clone())),
            );
        }
        let weak = cx.entity().downgrade();
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let width: f32 = bounds
                        .iter()
                        .map(|bounds| f32::from(bounds.size.width))
                        .sum();
                    let maximum = (width - 320.).clamp(180., 800.);
                    this.edits_ui.navigation_maximum.set(maximum);
                    if this.edits_ui.navigation_width.unwrap_or(260.) > maximum {
                        this.edits_ui.navigation_width = Some(maximum);
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("expanded-diff-layout")
            .debug_selector(|| "expanded-diff-layout".into())
            .flex_1()
            .min_h_0()
            .flex()
            .child(self.diff_navigation(navigation, cx))
            .child({
                let dragging = self.edits_ui.navigation_resize.is_some();
                div()
                    .id("diff-navigation-resize")
                    .debug_selector(|| "diff-navigation-resize".into())
                    .group("diff-navigation-resize-group")
                    .w(px(5.))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .child(
                        div()
                            .h_full()
                            .w(px(if dragging { 2. } else { 1. }))
                            .bg(rgb(if dragging { p.accent } else { p.border }))
                            .group_hover("diff-navigation-resize-group", move |style| {
                                style.w(px(2.)).bg(rgb(p.accent))
                            }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            this.edits_ui.navigation_resize = Some((
                                event.position.x,
                                this.edits_ui.navigation_width.unwrap_or(260.),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .children(conflict_header)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(detail)
                            .children(detail_bar),
                    ),
            )
    }
    pub(super) fn expanded_change_navigation(
        &self,
        scope: &str,
        rows: Vec<ChangeRow>,
        selected: Option<(String, bool)>,
        grouped: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChangeNavigation> {
        let mut cached = self.edits_ui.navigation.borrow_mut();
        let navigation = match cached.as_ref() {
            Some((key, navigation)) if key == scope => navigation.clone(),
            _ => {
                let navigation = cx.new(|cx| {
                    ChangeNavigation::new(cx)
                        .stage_controls(true)
                        .background_visible(false)
                });
                let scope = scope.to_owned();
                let event_scope = scope.clone();
                cx.subscribe_in(&navigation, window, move |this, _, event, window, cx| {
                    this.handle_change_navigation(event, &event_scope, window, cx);
                })
                .detach();
                *cached = Some((scope, navigation.clone()));
                navigation
            }
        };
        let mut blocked = HashSet::new();
        let mut available = [false; 2];
        let mut directories = [HashSet::new(), HashSet::new()];
        if grouped {
            let busy = self.workspace_stage_busy(cx);
            let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
            for source in self.edits_ui.workspace_sources.values() {
                if busy {
                    blocked.insert(source.path.to_string_lossy().into_owned());
                } else {
                    available[0] |= source.unstaged;
                    available[1] |= source.staged;
                    if tree {
                        let mut directory = source.label.as_str();
                        while let Some((parent, _)) = directory.rsplit_once('/') {
                            if source.unstaged {
                                directories[0].insert(parent.to_owned());
                            }
                            if source.staged {
                                directories[1].insert(parent.to_owned());
                            }
                            directory = parent;
                        }
                    }
                }
            }
        }
        let intents = if grouped {
            self.edits_ui.staging.intents()
        } else {
            HashMap::new()
        };
        navigation.update(cx, |navigation, cx| {
            navigation.set_rows(rows, cx);
            navigation.set_selected(selected, cx);
            navigation.set_stage_availability(blocked, available, cx);
            navigation.set_stage_directory_availability(directories, cx);
            navigation.set_stage_intents(intents, cx);
        });
        navigation
    }

    pub(super) fn handle_change_navigation(
        &mut self,
        event: &ChangeNavigationEvent,
        scope: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChangeNavigationEvent::Select { path, staged } => {
                self.edits_ui.selected = Some(PathBuf::from(path));
                self.edits_ui.selected_staged = *staged;
                self.edits_ui.reveal_revision += 1;
                cx.notify();
            }
            ChangeNavigationEvent::Open { path } => {
                self.reveal_preview_in_project(path.clone(), cx);
            }
            ChangeNavigationEvent::ToggleDirectory { path, staged } => {
                let group_scope = match staged {
                    Some(true) => format!("{scope}:staged"),
                    Some(false) => format!("{scope}:unstaged"),
                    None if self.edits_ui.workspace_mode && !self.edits_ui.conflicts.is_empty() => {
                        format!("{scope}:conflicts")
                    }
                    None => scope.to_owned(),
                };
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .entry(group_scope)
                    .or_default();
                if !collapsed.remove(path) {
                    collapsed.insert(path.clone());
                }
                self.edits_ui.tree_cache.borrow_mut().take();
                self.edits_ui.grouped_rows.borrow_mut().take();
                self.edits_ui.conflict_tree_cache.borrow_mut().take();
                self.edits_ui.grouped_list.borrow_mut().take();
                cx.notify();
            }
            ChangeNavigationEvent::Stage { paths, staged } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = paths
                    .iter()
                    .filter_map(|path| {
                        self.edits_ui
                            .workspace_sources
                            .get(std::path::Path::new(path))
                    })
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::StageGroup { staged, .. } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = self
                    .edits_ui
                    .workspace_sources
                    .values()
                    .filter(|source| {
                        if *staged {
                            source.unstaged
                        } else {
                            source.staged
                        }
                    })
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::StageDirectory {
                path,
                layer,
                staged,
            } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = self
                    .workspace_directory_sources(path, *layer)
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::Menu { path, position } => {
                let path = PathBuf::from(path);
                let label = if self.edits_ui.workspace_mode {
                    self.edits_ui
                        .conflicts
                        .iter()
                        .find_map(|view| {
                            let file = &view.read(cx).file;
                            (file.path == path).then(|| file.label.clone())
                        })
                        .or_else(|| {
                            self.edits_ui
                                .workspace_files
                                .iter()
                                .find(|file| file.path == path)
                                .map(|file| file.label.clone())
                        })
                } else {
                    self.session_edits()
                        .iter()
                        .find(|file| file.path == path)
                        .map(|file| file.label.clone())
                }
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
                self.open_diff_file_menu(path, label, *position, window, cx);
            }
            ChangeNavigationEvent::DirectoryMenu { path, position, .. } => {
                self.open_diff_directory_menu(path.clone(), *position, window, cx);
            }
        }
    }

    pub(super) fn diff_navigation(
        &self,
        navigation: Entity<ChangeNavigation>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .debug_selector(|| "expanded-diff-navigation".into())
            .w(px(self.edits_ui.navigation_width.unwrap_or(260.)))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "diff-navigation-tree".into())
                    .flex_1()
                    .min_h_0()
                    .child(navigation),
            )
            .when(self.edits_ui.workspace_mode, |column| {
                column.children(self.git_commit_footer(cx))
            })
    }
}
