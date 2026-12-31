//! Active document tabs bar and document surface rendering for `ProjectFiles`.

use super::*;

impl ProjectFiles {
    pub(super) fn render_document_pane(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme(cx).palette();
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
                            .icon_color(self.theme(cx).tokens().danger)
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
                            .icon_color(self.theme(cx).tokens().accent)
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
            .theme(self.theme(cx))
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
                    let any_tool_active = self.lsp_view.read(cx).is_problems_open()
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
                                    .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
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
                                        .theme(self.theme(cx))
                                        .render(cx),
                                    )
                                },
                            )
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-symbol-outline-toggle")
                                        .debug_selector(|| "project-symbol-outline-toggle".into())
                                        .size(px(24.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_color(rgb(if self.symbol_outline_open {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .when(self.symbol_outline_open, |b| {
                                            b.bg(rgb(p.accent_tint))
                                        })
                                        .hover(|s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_symbol_outline(cx);
                                        }))
                                        .child(Icon::List.render(14.)),
                                    if cfg!(target_os = "macos") {
                                        "符号大纲 (⌘⇧O)"
                                    } else {
                                        "符号大纲 (Ctrl+F12)"
                                    },
                                )
                                .theme(self.theme(cx))
                                .render(cx),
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
                                .theme(self.theme(cx))
                                .render(cx),
                            )
                            .when(is_dirty, |row| {
                                row.child(
                                    Button::new("保存")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Tinted)
                                        .theme(self.theme(cx))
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
                    .into_any_element()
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
                                        .theme(self.theme(cx)),
                                ),
                            )
                        });
                    tabs.content(document.id, content).into_any_element()
                }
                DocumentView::Commit(view) => {
                    tabs.content(document.id, view.clone()).into_any_element()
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
                                            .theme(self.theme(cx)),
                                    ),
                                )
                            },
                        );
                    tabs.content(document.id, content).into_any_element()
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
                .into_any_element()
        };
        document_pane
    }
}
