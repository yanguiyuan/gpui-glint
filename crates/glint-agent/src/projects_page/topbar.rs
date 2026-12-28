use super::*;
use crate::*;

impl AgentWorkspace {
    pub(crate) fn projects_topbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let explorer_visible = self.project_files.read(cx).is_explorer_visible();
        let branch_selector = self.git_branch_selector(cx);
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(if self.host_shell.is_some() {
                0.
            } else if cfg!(target_os = "macos") {
                80.
            } else {
                16.
            }))
            .when(self.host_split_pane, |bar| bar.pr_1())
            .when(!self.host_split_pane, |bar| bar.pr_3())
            .text_size(px(12.))
            .debug_selector(|| "projects-topbar".into())
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起文件目录")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-topbar-sidebar".into())
                    .when(explorer_visible, |button| button.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project_files
                            .update(cx, |files, cx| files.toggle_explorer(cx));
                    })),
            )
            .child(self.project_selector_at(project_ui::WorkspacePicker::BrowserProject, cx))
            .when_some(self.browser_repositories.select.clone(), |bar, select| {
                if select.read(cx).theme_preset() != self.theme {
                    select.update(cx, |select, cx| select.set_theme(self.theme, cx));
                }
                bar.child(div().text_color(rgb(p.text_muted)).child("关联项目"))
                    .child(
                        div()
                            .debug_selector(|| "browser-repository-select".into())
                            .child(select),
                    )
            })
            .children(branch_selector)
            .when(self.project_workspaces.len() > 1, |bar| {
                let active_root = self.project_files.read(cx).root().map(PathBuf::from);
                let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
                let cur_x = f32::from(self.project_tabs_ui.scroll.offset().x);
                let can_scroll_left = max_x > 1.0 && -cur_x > 1.0;
                let can_scroll_right = max_x > 1.0 && -cur_x < max_x - 1.0;
                let has_overflow = can_scroll_left || can_scroll_right;
                self.project_tabs_ui
                    .scroll_state
                    .set((can_scroll_left, can_scroll_right));
                let weak_prepaint = cx.entity().downgrade();
                let tabs_scroll_for_prepaint = self.project_tabs_ui.scroll.clone();
                bar.child(div().w(px(1.)).h(px(14.)).flex_shrink_0().bg(rgb(p.border)))
                    .when(can_scroll_left, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-prev")
                                    .debug_selector(|| "project-workspace-tabs-prev".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_project_tabs_by_step(1., cx);
                                    }))
                                    .child(
                                        Icon::ChevronRight
                                            .render(13.)
                                            .with_transformation(gpui::Transformation::rotate(
                                                gpui::percentage(0.5),
                                            )),
                                    ),
                                "向左滚动项目标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        div()
                            .id("project-workspace-tabs")
                            .debug_selector(|| "project-workspace-tabs".into())
                            .track_scroll(&self.project_tabs_ui.scroll)
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .flex_shrink_1()
                            .overflow_x_scroll()
                            .on_scroll_wheel(cx.listener(
                                |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                    let max_x = f32::from(
                                        this.project_tabs_ui.scroll.max_offset().x,
                                    )
                                    .max(0.);
                                    if max_x <= 1.0 {
                                        return;
                                    }
                                    let delta = event.delta.pixel_delta(px(28.));
                                    this.project_tabs_ui.scroll_anim = None;
                                    if delta.x.abs() <= px(0.01) && delta.y.abs() > px(0.01) {
                                        let cur_x =
                                            f32::from(this.project_tabs_ui.scroll.offset().x);
                                        let next_x =
                                            (cur_x + f32::from(delta.y)).clamp(-max_x, 0.);
                                        this.project_tabs_ui
                                            .scroll
                                            .set_offset(gpui::point(px(next_x), px(0.)));
                                        cx.stop_propagation();
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_children_prepainted(move |children, _, cx| {
                                        let max_x = f32::from(
                                            tabs_scroll_for_prepaint.max_offset().x,
                                        )
                                        .max(0.);
                                        let cur_x =
                                            f32::from(tabs_scroll_for_prepaint.offset().x);
                                        let next_state = (
                                            max_x > 1.0 && -cur_x > 1.0,
                                            max_x > 1.0 && -cur_x < max_x - 1.0,
                                        );
                                        let viewport = tabs_scroll_for_prepaint.bounds();
                                        let mut reveal_target: Option<f32> = None;
                                        let mut needs_notify = false;
                                        if let Some(entity) = weak_prepaint.upgrade() {
                                            let ws = entity.read(cx);
                                            if ws.project_tabs_ui.scroll_state.get() != next_state {
                                                ws.project_tabs_ui.scroll_state.set(next_state);
                                                needs_notify = true;
                                            }
                                            if let Some(target_root) =
                                                ws.project_tabs_ui.pending_reveal.take()
                                                && max_x > 1.0
                                                && let Some(idx) = ws
                                                    .project_workspaces
                                                    .iter()
                                                    .position(|tab| tab.root == target_root)
                                                && let Some(item) = children.get(idx)
                                            {
                                                if item.left() < viewport.left() {
                                                    reveal_target = Some(
                                                        (cur_x
                                                            + f32::from(
                                                                viewport.left() - item.left(),
                                                            )
                                                            + 8.)
                                                            .clamp(-max_x, 0.),
                                                    );
                                                } else if item.right() > viewport.right() {
                                                    reveal_target = Some(
                                                        (cur_x
                                                            - f32::from(
                                                                item.right() - viewport.right(),
                                                            )
                                                            - 8.)
                                                            .clamp(-max_x, 0.),
                                                    );
                                                }
                                            }
                                        }
                                        if let Some(target_x) = reveal_target {
                                            let weak = weak_prepaint.clone();
                                            cx.defer(move |cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.animate_project_tabs_scroll_to(
                                                        target_x, cx,
                                                    );
                                                });
                                            });
                                        } else if needs_notify {
                                            let weak = weak_prepaint.clone();
                                            cx.defer(move |cx| {
                                                let _ = weak.update(cx, |_, cx| cx.notify());
                                            });
                                        }
                                    })
                                    .children(self.project_workspaces.iter().enumerate().map(
                                        |(idx, tab)| {
                                            let is_active =
                                                active_root.as_ref() == Some(&tab.root);
                                            let label = project_grouping::project_label(
                                                &self.history,
                                                &tab.root,
                                            );
                                            let icon = project_grouping::project_icon(
                                                &self.history,
                                                &tab.root,
                                            );
                                            let (unsaved, has_changes) = tab
                                                .files
                                                .as_ref()
                                                .map(|files| {
                                                    let f = files.read(cx);
                                                    (
                                                        f.has_unsaved_files(cx),
                                                        f.has_git_changes(),
                                                    )
                                                })
                                                .unwrap_or((false, false));
                                            let switch_root = tab.root.clone();
                                            let middle_close_root = tab.root.clone();
                                            let menu_root = tab.root.clone();
                                            let close_root = tab.root.clone();
                                            div()
                                                .id(("project-workspace-tab", idx))
                                                .debug_selector(move || {
                                                    format!("project-workspace-tab:{idx}")
                                                })
                                                .h(px(24.))
                                                .px_2()
                                                .rounded(px(6.))
                                                .border_1()
                                                .border_color(if is_active {
                                                    if self.theme == ThemePreset::JetBrainsDark {
                                                        gpui::rgba(0xffffff14)
                                                    } else {
                                                        rgb(p.border).into()
                                                    }
                                                } else {
                                                    gpui::rgba(0x00000000)
                                                })
                                                .bg(if is_active {
                                                    if self.theme == ThemePreset::JetBrainsDark {
                                                        gpui::rgba(0xffffff0c)
                                                    } else {
                                                        rgb(p.surface_subtle).into()
                                                    }
                                                } else {
                                                    gpui::rgba(0x00000000)
                                                })
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.switch_project_workspace(
                                                        switch_root.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .on_mouse_down(
                                                    gpui::MouseButton::Middle,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.close_project_workspace(
                                                            &middle_close_root,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .on_mouse_down(
                                                    gpui::MouseButton::Right,
                                                    cx.listener(
                                                        move |this,
                                                              event: &gpui::MouseDownEvent,
                                                              window,
                                                              cx| {
                                                            cx.stop_propagation();
                                                            this.session_context_menu = None;
                                                            this.project_tabs_ui.overflow_menu =
                                                                None;
                                                            let focus = cx.focus_handle();
                                                            window.focus(&focus, cx);
                                                            this.project_tabs_ui.tab_menu =
                                                                Some(ProjectTabMenu {
                                                                    root: menu_root.clone(),
                                                                    position: event.position,
                                                                    focus,
                                                                });
                                                            cx.notify();
                                                        },
                                                    ),
                                                )
                                                .child(
                                                    icon.render(12.).flex_shrink_0().text_color(
                                                        rgb(if is_active {
                                                            p.text
                                                        } else {
                                                            p.text_muted
                                                        }),
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .max_w(px(120.))
                                                        .truncate()
                                                        .text_size(px(11.5))
                                                        .when(is_active, |d| {
                                                            d.font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(p.text))
                                                        })
                                                        .when(!is_active, |d| {
                                                            d.text_color(rgb(p.text_muted))
                                                        })
                                                        .child(label),
                                                )
                                                .when(unsaved || has_changes, |row| {
                                                    let tip = match (unsaved, has_changes) {
                                                        (true, true) => {
                                                            "存在未保存文件和 Git 变更"
                                                        }
                                                        (true, false) => "存在未保存文件",
                                                        (false, true) => "存在 Git 变更",
                                                        (false, false) => unreachable!(),
                                                    };
                                                    row.child(
                                                        gpui_glint::components::Tooltip::new(
                                                            div()
                                                                .id((
                                                                    "project-workspace-tab-status",
                                                                    idx,
                                                                ))
                                                                .p(px(2.))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(
                                                                    div()
                                                                        .size(px(5.))
                                                                        .rounded_full()
                                                                        .flex_shrink_0()
                                                                        .bg(rgb(if unsaved {
                                                                            self.theme
                                                                                .color(0xd97706)
                                                                        } else {
                                                                            p.accent
                                                                        })),
                                                                ),
                                                            tip,
                                                        )
                                                        .theme(self.theme)
                                                        .render(cx),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id(("project-workspace-tab-close", idx))
                                                        .debug_selector(move || {
                                                            format!(
                                                                "project-workspace-tab-close:{idx}"
                                                            )
                                                        })
                                                        .size(px(16.))
                                                        .flex_shrink_0()
                                                        .rounded(px(4.))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_color(rgb(p.text_muted))
                                                        .hover(|s| {
                                                            s.bg(rgb(p.border))
                                                                .text_color(rgb(p.text))
                                                        })
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.close_project_workspace(
                                                                    &close_root,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(Icon::Close.render(10.)),
                                                )
                                        },
                                    )),
                            ),
                    )
                    .when(can_scroll_right, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-next")
                                    .debug_selector(|| "project-workspace-tabs-next".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_project_tabs_by_step(-1., cx);
                                    }))
                                    .child(Icon::ChevronRight.render(13.)),
                                "向右滚动项目标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .when(has_overflow, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-overflow")
                                    .debug_selector(|| "project-workspace-tabs-overflow".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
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
                                                this.session_context_menu = None;
                                                this.project_tabs_ui.tab_menu = None;
                                                if this.project_tabs_ui.overflow_menu.is_some() {
                                                    this.project_tabs_ui.overflow_menu = None;
                                                } else {
                                                    let focus = cx.focus_handle();
                                                    window.focus(&focus, cx);
                                                    this.project_tabs_ui.overflow_menu =
                                                        Some(ProjectTabsOverflowMenu {
                                                            position: gpui::point(
                                                                event.position.x,
                                                                event.position.y + px(14.),
                                                            ),
                                                            focus,
                                                        });
                                                }
                                                cx.notify();
                                            },
                                        ),
                                    )
                                    .child(Icon::ChevronDown.render(12.)),
                                "查看全部已打开项目",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
            })
            .when_some(self.browser_repositories.error.clone(), |bar, error| {
                bar.child(
                    gpui_glint::components::Tooltip::new(
                        div()
                            .id("browser-repository-error")
                            .size(px(18.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(self.theme.color(0xd97706)))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(self.theme.color(0xd97706)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("!"),
                        error,
                    )
                    .theme(self.theme)
                    .render(cx),
                )
            })
            .child(window_drag_region())
            .child(self.command_palette_trigger(
                "project-command-trigger",
                "project-topbar-search",
                cx,
            ))
            .child(
                IconButton::new(Icon::Refresh, "刷新项目")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_browser_project(cx);
                        this.project_files.update(cx, |files, cx| {
                            files.refresh(cx);
                            files.refresh_graph(cx);
                        });
                    })),
            )
            .child({
                let agent_open = self.layout.project_agent_open;
                let tip = if agent_open {
                    "收起 Agent 侧栏"
                } else {
                    "打开 Agent 侧栏"
                };
                let btn = IconButton::new(Icon::MessageCircle, tip)
                    .plain()
                    .theme(self.theme)
                    .render()
                    .id("project-agent-sidebar-toggle")
                    .debug_selector(|| "project-agent-sidebar-toggle".into())
                    .when(agent_open, |b| {
                        b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_project_agent_sidebar(Some(window), cx);
                    }));
                gpui_glint::components::Tooltip::new(btn, tip)
                    .theme(self.theme)
                    .render(cx)
            })
            .when(!self.background_tasks.host, |bar| {
                bar.child(self.background_tasks_menu(cx))
            })
    }

}
