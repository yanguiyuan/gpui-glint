use super::*;

impl Render for ProjectFiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_context = cx.entity().downgrade();
        let root = self.root.clone();
        let tabs =
            gpui_glint::components::ClosableTabs::new(self.documents.iter().map(|document| {
                let raw_path = std::path::Path::new(&document.path);
                let name = raw_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let full_path =
                    gpui_glint::paths::display_full_path(raw_path, root.as_deref());
                let file_icon = Icon::for_file_name(&name);
                let file_color = Icon::color_for_file_name(&name);
                match &document.view {
                    DocumentView::File(view) => {
                        let dirty = view.read(cx).is_dirty(cx);
                        let mut tab = gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(file_icon)
                            .tooltip(full_path)
                            .modified(dirty);
                        if let Some(color) = file_color {
                            tab = tab.icon_color(color);
                        }
                        tab
                    }
                    DocumentView::Conflict { .. } => {
                        gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(Icon::GitConflict)
                            .icon_color(self.theme.tokens().danger)
                            .badge("冲突")
                            .tooltip(full_path)
                    }
                    DocumentView::Commit(view) => {
                        let tab = view.read(cx);
                        let title = tab.tab_title();
                        let badge = if tab.has_details() {
                            tab.short_hash()
                        } else {
                            "提交".to_owned()
                        };
                        gpui_glint::components::ClosableTab::new(document.id, title)
                            .icon(Icon::GitBranch)
                            .icon_color(self.theme.tokens().accent)
                            .badge(badge)
                            .tooltip(tab.tab_tooltip())
                    }
                    DocumentView::Diff(diff) => {
                        let badge: String = if diff.stash_untracked.is_some() {
                            diff.commit.clone()
                        } else if diff.base.is_some() {
                            "分支".into()
                        } else if diff.commit == "工作区" {
                            "Diff".into()
                        } else if diff.commit == "已暂存" {
                            "暂存".into()
                        } else {
                            diff.commit.chars().take(7).collect()
                        };
                        let mut tab = gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(file_icon)
                            .badge(badge)
                            .tooltip(full_path);
                        if let Some(color) = file_color {
                            tab = tab.icon_color(color);
                        }
                        tab
                    }
                }
            }))
            .variant(gpui_glint::components::ClosableTabsVariant::DocumentPill)
            .selected(self.active.map(|index| self.documents[index].id))
            .theme(self.theme)
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, _, cx| {
                let _ = weak_select.update(cx, |this, cx| {
                    if let Some(index) =
                        this.documents.iter().position(|document| document.id == id)
                    {
                        if matches!(this.documents[index].view, DocumentView::File(_)) {
                            this.open(this.documents[index].path.clone(), cx);
                        } else {
                            this.activate(index, cx);
                        }
                    }
                });
            })
            .on_close(move |id, _, cx| {
                let _ = weak_close.update(cx, |this, cx| {
                    if let Some(index) =
                        this.documents.iter().position(|document| document.id == id)
                    {
                        this.close(index, cx);
                    }
                });
            })
            .on_context(move |tab, position, window, cx| {
                let _ = weak_context.update(cx, |this, cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    this.tab_menu = None;
                    if let Some(items) = this.tab_menu_entries(tab, cx)
                        && !open_context_popup(items, position, window, cx)
                    {
                        this.tab_menu = Some(DocumentTabMenu {
                            tab,
                            window: window.window_handle().window_id(),
                            position,
                            focus,
                        });
                    }
                    cx.notify();
                });
            });
        let document_pane = if let Some(index) = self.active {
            let document = &self.documents[index];
            match &document.view {
                DocumentView::File(view) => {
                    let is_dirty = view.read(cx).is_dirty(cx);
                    let save_view = view.clone();
                    let controls = view.update(cx, |view, cx| view.document_controls(cx));
                    let status = self
                        .definition_error
                        .as_deref()
                        .or(self.format_task.as_ref().map(|_| "正在格式化…"))
                        .or(self.definition_task.as_ref().map(|_| "正在查找定义…"));
                    let can_back = !self.back.is_empty();
                    let can_forward = !self.forward.is_empty();
                    let any_tool_active = self.lsp_ui.problems_open
                        || self.p2.test_panel_open
                        || self.p2.blame_enabled
                        || self.branch_history.branch_panel_open
                        || self.branch_history.history_panel_open
                        || self.split_pane.is_some();
                    tabs.trailing(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(status, |row, status| {
                                row.child(
                                    gpui_glint::components::Tooltip::new(
                                        div()
                                            .max_w(px(240.))
                                            .truncate()
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text_muted))
                                            .child(status.to_owned()),
                                        status.to_owned(),
                                    )
                                    .theme(self.theme)
                                    .render(cx),
                                )
                            })
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-nav-back")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .opacity(if can_back { 1. } else { 0.35 })
                                        .when(can_back, |btn| {
                                            btn.cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.navigate_history(false, cx);
                                                }))
                                        })
                                        .child("←"),
                                    "后退 (Alt+←)",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-nav-forward")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .opacity(if can_forward { 1. } else { 0.35 })
                                        .when(can_forward, |btn| {
                                            btn.cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.navigate_history(true, cx);
                                                }))
                                        })
                                        .child("→"),
                                    "前进 (Alt+→)",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .when_some(
                                self.active_line_blame(cx)
                                    .filter(|b| !b.is_uncommitted())
                                    .cloned(),
                                |row, blame| {
                                    let commit = blame.commit.clone();
                                    let short = blame.short_commit.clone();
                                    let author = blame.author.clone();
                                    row.child(
                                        gpui_glint::components::Tooltip::new(
                                            div()
                                                .id("project-blame-commit-jump")
                                                .px_1p5()
                                                .py(px(3.))
                                                .rounded(px(5.))
                                                .cursor_pointer()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.accent))
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_commit_tab(commit.clone(), cx);
                                                }))
                                                .child(format!("{short} · {author}")),
                                            "点击打开该行对应的 Commit Diff",
                                        )
                                        .theme(self.theme)
                                        .render(cx),
                                    )
                                },
                            )
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-editor-tools-menu")
                                        .size(px(24.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_color(rgb(if any_tool_active {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .when(any_tool_active, |b| b.bg(rgb(p.accent_tint)))
                                        .hover(|s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(
                                                |this,
                                                 event: &gpui::MouseDownEvent,
                                                 window,
                                                 cx| {
                                                    cx.stop_propagation();
                                                    let items = this.editor_tools_menu_entries(cx);
                                                    if !open_context_popup(
                                                        items,
                                                        event.position,
                                                        window,
                                                        cx,
                                                    ) {
                                                        let focus = cx.focus_handle();
                                                        window.focus(&focus, cx);
                                                        this.editor_tools_menu =
                                                            Some((event.position, focus));
                                                        cx.notify();
                                                    }
                                                },
                                            ),
                                        )
                                        .child(Icon::More.render(14.)),
                                    "更多工具（符号、问题、单测、Blame、分支、历史、分屏）",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .when(is_dirty, |row| {
                                row.child(
                                    Button::new("保存")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Tinted)
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(|| "project-file-save".into())
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            save_view.update(cx, |view, cx| view.request_save(cx));
                                        })),
                                )
                            })
                            .child(controls),
                    )
                    .content(
                        document.id,
                        div()
                            .size_full()
                            .min_h_0()
                            .id("project-file-preview")
                            .debug_selector(|| "project-file-preview".into())
                            .on_mouse_move(cx.listener(
                                |this, event: &gpui::MouseMoveEvent, _, cx| {
                                    this.last_mouse_position = Some(event.position);
                                    if event.dragging() {
                                        this.clear_definition_hover(cx);
                                        this.cancel_mouse_hover_doc(true, cx);
                                    } else {
                                        this.update_definition_hover(
                                            event.position,
                                            event.modifiers,
                                            cx,
                                        );
                                        this.schedule_mouse_hover_doc(
                                            event.position,
                                            event.modifiers,
                                            cx,
                                        );
                                    }
                                },
                            ))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if !hovered {
                                    this.clear_definition_hover(cx);
                                    this.cancel_mouse_hover_doc(false, cx);
                                }
                            }))
                            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                                this.clear_definition_hover(cx);
                                this.cancel_mouse_hover_doc(true, cx);
                            }))
                            .capture_any_mouse_down(cx.listener(|this, event, _, cx| {
                                this.jump_to_go_definition(event, cx);
                            }))
                            .child(view.clone()),
                    )
                    .render()
                }
                DocumentView::Conflict {
                    editor,
                    error,
                    scroll: _,
                } => {
                    let content = div()
                        .id("project-conflict-editor")
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .children(editor.clone())
                        .when_some(error.clone(), |body, error| {
                            body.child(div().p_3().child(error))
                        })
                        .when(editor.is_none() && error.is_none(), |body| {
                            body.child(
                                div().p_4().child(
                                    Skeleton::new("project-conflict-loading")
                                        .lines(5)
                                        .theme(self.theme),
                                ),
                            )
                        });
                    tabs.content(document.id, content).render()
                }
                DocumentView::Commit(view) => {
                    tabs.content(document.id, view.clone()).render()
                }
                DocumentView::Diff(diff) => {
                    let context_bar = self.diff_context_bar(diff, cx);
                    self.sync_diff_hunks(diff, cx);
                    let content = div()
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(context_bar)
                        .when_some(diff.card.clone(), |body, card| body.child(card))
                        .when_some(diff.fallback.clone(), |body, view| body.child(view))
                        .when_some(diff.error.clone(), |body, error| {
                            body.child(div().p_3().child(error))
                        })
                        .when(
                            diff.card.is_none() && diff.error.is_none() && diff.fallback.is_none(),
                            |body| {
                                body.child(
                                    div().p_4().child(
                                        Skeleton::new("project-commit-diff-loading")
                                            .lines(12)
                                            .height(12.)
                                            .gap(14.)
                                            .theme(self.theme),
                                    ),
                                )
                            },
                        );
                    tabs.content(document.id, content).render()
                }
            }
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.text_muted))
                .child(match self.mode {
                    ExplorerMode::Graph => "选择提交中的文件以查看差异",
                    ExplorerMode::Changes => "点击左侧文件查看未提交的差异",
                    ExplorerMode::Search => "从左侧搜索结果打开文件并定位",
                    ExplorerMode::Tree => "从左侧目录树打开文件",
                })
        };
        let weak = cx.entity().downgrade();
        let segments = SegmentedControl::new([
            SegmentOption::new("")
                .icon(Icon::Folders)
                .tooltip("文件目录")
                .debug_selector("project-directory-segment"),
            SegmentOption::new("")
                .icon(Icon::Search)
                .tooltip("项目搜索")
                .debug_selector("project-search-segment"),
            SegmentOption::new("")
                .icon(Icon::Workflow)
                .tooltip("Git Graph")
                .debug_selector("project-git-graph-segment"),
            SegmentOption::new("")
                .icon(Icon::GitBranch)
                .tooltip("变更")
                .status_dot(self.has_git_changes.then_some(p.accent))
                .debug_selector("project-git-changes-segment"),
        ])
        .id("project-explorer-mode")
        .compact()
        .selected(self.mode.index())
        .theme(self.theme)
        .on_change(move |index, window, cx| {
            let _ = weak.update(cx, |this, cx| match ExplorerMode::from_index(index) {
                ExplorerMode::Search => this.show_search(Some(window), cx),
                ExplorerMode::Graph => this.show_git_graph(cx),
                ExplorerMode::Changes => this.show_changes(cx),
                ExplorerMode::Tree => {
                    this.mode = ExplorerMode::Tree;
                    if this.tree_refresh_pending {
                        this.tree_refresh_pending = false;
                        this.refresh_tree_silent(cx);
                    }
                    if let Some(path) = this
                        .active
                        .and_then(|index| this.documents.get(index))
                        .filter(|doc| matches!(doc.view, DocumentView::File(_)))
                        .map(|doc| doc.path.clone())
                    {
                        this.tree.update(cx, |view, cx| view.set_selected_path(path, cx));
                    }
                    cx.notify();
                }
            });
        })
        .render_with_tooltips(cx);
        let navigation = match self.mode {
            ExplorerMode::Search => Some(self.search_sidebar_panel(cx)),
            ExplorerMode::Graph => self.graph.clone().map(IntoElement::into_any_element),
            ExplorerMode::Changes => self.changes.clone().map(IntoElement::into_any_element),
            ExplorerMode::Tree => Some(self.tree.clone().into_any_element()),
        };
        let weak = cx.entity().downgrade();
        let islands = self.theme.uses_floating_islands();
        let island_gap = self.theme.island_gap();
        let explorer_width = self
            .explorer_width
            .clamp(EXPLORER_MIN_WIDTH, self.explorer_maximum.get());
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                let primary = mods.platform || mods.control;
                if mods.alt && !mods.control && !mods.platform && !mods.shift {
                    if key == "left" {
                        this.navigate_history(false, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if key == "right" {
                        this.navigate_history(true, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("e") {
                    this.open_recent_files_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if (primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f12"))
                    || (primary && mods.shift && !mods.alt && key.eq_ignore_ascii_case("o"))
                {
                    this.open_symbol_outline_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f2") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Rename,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if mods.alt && !primary && !mods.shift && key == "enter" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::CodeAction,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("q") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Hover,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("p") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::SignatureHelp,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key == "space" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Completion,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if key == "escape"
                    && (this.lsp_ui.info_popup.is_some()
                        || this.lsp_ui.completion_popup.is_some()
                        || this.lsp_ui.code_action_popup.is_some()
                        || this.lsp_ui.rename_modal.is_some())
                {
                    this.lsp_ui.clear_overlays();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(false, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(true, cx);
                    cx.stop_propagation();
                }),
            )
            .on_children_prepainted(move |bounds, _, cx| {
                let available: f32 = bounds
                    .iter()
                    .take(3)
                    .map(|bounds| f32::from(bounds.size.width))
                    .sum();
                let maximum = (available - DOCUMENT_MIN_WIDTH - EXPLORER_DIVIDER_WIDTH)
                    .clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH);
                let _ = weak.update(cx, |this, cx| {
                    if this.explorer_maximum.replace(maximum) != maximum {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start, width)) = this.explorer_resize {
                    if event.dragging() {
                        this.explorer_width = (width + f32::from(event.position.x - start))
                            .clamp(EXPLORER_MIN_WIDTH, this.explorer_maximum.get());
                    } else {
                        this.explorer_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_y, height)) = this.git_log_resize {
                    if event.dragging() {
                        this.git_log_height = (height - f32::from(event.position.y - start_y))
                            .clamp(GIT_LOG_MIN_HEIGHT, GIT_LOG_MAX_HEIGHT);
                    } else {
                        this.git_log_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.explorer_resize = None;
                    this.git_log_resize = None;
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .when(self.show_explorer_panel(), |root| {
                use gpui::AnimationExt as _;
                let dragging = self.explorer_resize.is_some();
                let explorer_open = self.explorer_visible;
                let divider_w = if islands { island_gap } else { EXPLORER_DIVIDER_WIDTH };
                let total_w = explorer_width + divider_w;
                let sidebar = div()
                    .h_full()
                    .min_h_0()
                    .flex_shrink_0()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "project-explorer-sidebar".into())
                            .w(px(explorer_width))
                            .h_full()
                            .min_h_0()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(islands, |el| {
                                gpui_glint::components::ThemeSurfaceExt::island_surface(
                                    el,
                                    self.theme,
                                    gpui_glint::components::IslandSurface::Panel,
                                )
                            })
                            .when(!islands, |el| el.rounded_tl(px(15.)).bg(rgb(p.panel)))
                            .child(
                                div()
                                    .h(px(44.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .border_b_1()
                                    .border_color(rgb(if islands {
                                        self.theme.tokens().border_subtle
                                    } else {
                                        p.border
                                    }))
                                    .child(
                                        div()
                                            .debug_selector(|| "project-explorer-title".into())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child(self.mode.title()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .when(
                                                matches!(
                                                    self.mode,
                                                    ExplorerMode::Graph | ExplorerMode::Changes
                                                ),
                                                |actions| {
                                                    actions.child(
                                                        IconButton::new(Icon::Refresh, "刷新 Git")
                                                            .plain()
                                                            .theme(self.theme)
                                                            .render()
                                                            .debug_selector(|| {
                                                                "project-explorer-refresh".into()
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| match this.mode {
                                                                    ExplorerMode::Changes => {
                                                                        this.refresh_changes(cx)
                                                                    }
                                                                    _ => this.refresh_graph(cx),
                                                                },
                                                            )),
                                                    )
                                                },
                                            )
                                            .child(segments),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().children(navigation))
                            .when(self.mode == ExplorerMode::Changes, |column| {
                                column
                                    .children(self.stash_section(cx))
                                    .children(self.commit_footer(cx))
                            })
                            .when(islands, |el| el.child(island_corners(self.theme))),
                    )
                    .child(
                        div()
                            .id("project-explorer-resize")
                            .debug_selector(|| "project-explorer-resize".into())
                            .group("project-explorer-resize-group")
                            .w(px(divider_w))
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
                                    .when(dragging, |el| el.bg(rgb(p.accent)))
                                    .when(!dragging && !islands, |el| el.bg(rgb(p.border)))
                                    .group_hover("project-explorer-resize-group", move |style| {
                                        style.w(px(2.)).bg(rgb(p.accent))
                                    }),
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    this.explorer_resize = Some((event.position.x, explorer_width));
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                root.child(
                    div()
                        .overflow_hidden()
                        .h_full()
                        .flex_shrink_0()
                        .child(sidebar)
                        .with_animation(
                            if explorer_open {
                                "project-explorer-enter"
                            } else {
                                "project-explorer-exit"
                            },
                            gpui::Animation::new(Duration::from_millis(180))
                                .with_easing(gpui::ease_out_quint()),
                            move |view, t| {
                                let factor = if explorer_open { t } else { 1. - t };
                                view.w(px(total_w * factor))
                            },
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .when(islands, |row| row.gap(px(island_gap)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .h_full()
                                    .when(islands, |el| {
                                        gpui_glint::components::ThemeSurfaceExt::island_surface(
                                            el,
                                            self.theme,
                                            gpui_glint::components::IslandSurface::Workspace,
                                        )
                                    })
                                    .child(document_pane)
                                    .when(islands, |el| el.child(island_corners(self.theme))),
                            )
                            .children(self.render_split_pane(cx).map(|split| {
                                if islands {
                                    gpui_glint::components::ThemeSurfaceExt::island_surface(
                                        div().flex_1().min_w_0().min_h_0().h_full(),
                                        self.theme,
                                        gpui_glint::components::IslandSurface::Workspace,
                                    )
                                    .child(split)
                                    .child(island_corners(self.theme))
                                    .into_any_element()
                                } else {
                                    split.into_any_element()
                                }
                            })),
                    )
                    .children(self.render_problems_drawer(cx))
                    .children(self.render_notifications_drawer(cx))
                    .children(self.render_test_runner_drawer(cx))
                    .children(self.render_branch_manager_drawer(cx))
                    .children(self.render_local_history_drawer(cx))
                    .children({
                        let terminal = (!self.git_log_bottom)
                            .then(|| self.bottom_panel.take())
                            .flatten();
                        if terminal.is_none() && self.show_bottom_git_log() {
                            self.bottom_git_log_panel(cx).map(IntoElement::into_any_element)
                        } else {
                            terminal
                        }
                    }),
            ),
            )
            .when(!self.external_status_bar, |el| el.child(self.render_status_bar(cx)))
            .children(self.tab_context_menu(window, cx))
            .children(self.editor_tools_overlay(cx))
            .children(self.change_context_menu(window, cx))
            .children(self.stash_context_menu(cx))
            .children(self.change_action_dialog(cx))
            .children(self.render_quick_picker(cx))
            .children(self.render_lsp_overlays(cx))
    }
}



