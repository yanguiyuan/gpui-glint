use crate::*;

impl AgentWorkspace {
    pub(crate) fn toggle_project_agent_sidebar(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.layout.project_agent_open = !self.layout.project_agent_open;
        if self.layout.project_agent_open {
            self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
            if let Some(root) = self
                .browser_repositories
                .selected_root()
                .or_else(|| self.browser_project.clone())
            {
                self.ensure_project_agent_session(&root, cx);
            }
            let focus = self.composer.focus_handle(cx);
            if let Some(window) = window {
                window.focus(&focus, cx);
            } else if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn project_agent_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme(cx).palette();
        let tokens = self.theme(cx).tokens();
        let islands = self.theme(cx).uses_floating_islands();
        let new_session = IconButton::new(Icon::Plus, "新建会话")
            .plain()
            .theme(self.theme(cx))
            .render()
            .id("project-agent-new-session")
            .debug_selector(|| "project-agent-new-session".into())
            .on_click(cx.listener(|this, _, window, cx| {
                let root = this
                    .browser_repositories
                    .selected_root()
                    .or_else(|| this.browser_project.clone());
                this.new_project_agent_session(root, cx);
                window.focus(&this.composer.focus_handle(cx), cx);
            }));
        let expand = IconButton::new(Icon::Expand, "在 Agent 页中打开")
            .plain()
            .theme(self.theme(cx))
            .render()
            .id("project-agent-expand")
            .debug_selector(|| "project-agent-expand".into())
            .on_click(cx.listener(|this, _, window, cx| {
                this.navigate(crate::Page::Chat, window, cx);
            }));
        let close = IconButton::new(Icon::Close, "收起 Agent 侧栏")
            .plain()
            .theme(self.theme(cx))
            .render()
            .id("project-agent-close")
            .debug_selector(|| "project-agent-close".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.layout.project_agent_open = false;
                cx.notify();
            }));
        let card = div()
            .id("project-agent-sidebar")
            .debug_selector(|| "project-agent-sidebar".into())
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(islands, |el| {
                gpui_glint::components::ThemeSurfaceExt::island_surface(
                    el,
                    self.theme(cx),
                    gpui_glint::components::IslandSurface::Panel,
                )
            })
            .when(!islands, |el| {
                el.border_l_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.workspace))
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(if islands { 44. } else { 36. }))
                    .flex_shrink_0()
                    .px(px(if islands { 12. } else { 10. }))
                    .border_b_1()
                    .border_color(rgb(if islands {
                        tokens.border_subtle
                    } else {
                        p.border
                    }))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.session_selector(cx))
                    .child(div().flex_1())
                    .child(
                        gpui_glint::components::Tooltip::new(new_session, "新建会话")
                            .theme(self.theme(cx))
                            .render(cx),
                    )
                    .child(
                        gpui_glint::components::Tooltip::new(expand, "在 Agent 页中打开")
                            .theme(self.theme(cx))
                            .render(cx),
                    )
                    .child(
                        gpui_glint::components::Tooltip::new(close, "收起 Agent 侧栏")
                            .theme(self.theme(cx))
                            .render(cx),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.content(cx)))
            .when(islands, |el| {
                el.child(gpui_glint::components::island_corners(self.theme(cx)))
            });
        div()
            .w(px(self.layout.right_sidebar_width))
            .min_w(px(320.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(card)
    }

    pub(crate) fn projects_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let main = div().flex_1().min_w_0().min_h_0().h_full();
        let main = if self.browser_project.is_some() {
            let bottom_panel = if self.bottom_review_open {
                self.bottom_review_view
                    .clone()
                    .map(IntoElement::into_any_element)
            } else if self.show_bottom_terminal() {
                Some(self.project_terminal_sidebar(cx).into_any_element())
            } else {
                None
            };
            self.project_files.update(cx, |files, _cx| {
                files.set_external_status_bar(true);
                files.set_bottom_panel(bottom_panel);
            });
            main.child(self.project_files.clone())
        } else {
            let p = self.theme(cx).palette();
            let islands = self.theme(cx).uses_floating_islands();
            let recent: Vec<PathBuf> = self.history.projects.iter().take(6).cloned().collect();
            let empty_panel = div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .when(islands, |el| {
                    gpui_glint::components::ThemeSurfaceExt::island_surface(
                        el,
                        self.theme(cx),
                        gpui_glint::components::IslandSurface::Workspace,
                    )
                })
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.text_muted))
                        .child("选择项目以浏览目录和文件"),
                )
                .child(
                    Button::new("打开项目目录…")
                        .theme(self.theme(cx))
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.open_project(cx))),
                )
                .when(!recent.is_empty(), |col| {
                    col.child(
                        div()
                            .w(px(360.))
                            .mt_2()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("最近项目"),
                            )
                            .children(recent.into_iter().enumerate().map(|(idx, root)| {
                                let label = project_grouping::project_label(&self.history, &root);
                                let icon = project_grouping::project_icon(&self.history, &root);
                                let path_text = root.to_string_lossy().into_owned();
                                let open_root = root.clone();
                                div()
                                    .id(("projects-empty-recent", idx))
                                    .debug_selector(move || {
                                        format!("projects-empty-recent:{idx}")
                                    })
                                    .w_full()
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.surface))
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.choose_project(open_root.clone(), cx);
                                    }))
                                    .child(
                                        icon.render(14.)
                                            .flex_shrink_0()
                                            .text_color(rgb(p.text_muted)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text))
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(p.text_muted))
                                                    .child(path_text),
                                            ),
                                    )
                            })),
                    )
                })
                .when(islands, |el| {
                    el.child(gpui_glint::components::island_corners(self.theme(cx)))
                });
            main.flex().flex_col().child(empty_panel)
        };
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .child(main)
            .when(self.layout.project_agent_open, |row| {
                let p = self.theme(cx).palette();
                let islands = self.theme(cx).uses_floating_islands();
                let island_gap = self.theme(cx).island_gap();
                let dragging = self.layout.right_sidebar_resize.is_some();
                row.child(
                    div()
                        .id("project-agent-sidebar-resize")
                        .debug_selector(|| "project-agent-sidebar-resize".into())
                        .group("project-agent-sidebar-resize-group")
                        .w(px(if islands { island_gap } else { 5. }))
                        .h_full()
                        .when(islands, |el| el.py(px(island_gap)))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(gpui::CursorStyle::ResizeLeftRight)
                        .child(
                            div()
                                .h_full()
                                .w(px(if dragging {
                                    2.
                                } else if islands {
                                    0.
                                } else {
                                    1.
                                }))
                                .rounded_full()
                                .when(dragging, |d| d.bg(rgb(p.accent)))
                                .group_hover("project-agent-sidebar-resize-group", move |s| {
                                    s.w(px(2.)).bg(rgb(p.accent))
                                }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                this.layout.right_sidebar_resize = Some((
                                    event.position.x,
                                    this.layout.right_sidebar_width,
                                ));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(self.project_agent_sidebar(cx))
            })
    }
}
