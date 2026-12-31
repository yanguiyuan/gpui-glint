//! Top-level AgentWorkspace chrome: navigation rail, topbar, sidebar, status bar, and root Render.
use super::*;

impl AgentWorkspace {
    pub(crate) fn command_palette_trigger(
        &self,
        id: &'static str,
        selector: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme(cx).palette();
        let liquid = self.theme(cx).is_liquid_glass();
        let border_color = if liquid {
            gpui::rgba(self.theme(cx).glass_line())
        } else if self.theme(cx) == ThemePreset::JetBrainsLight {
            rgb(self.theme(cx).tokens().border_strong).into()
        } else if self.theme(cx) == ThemePreset::JetBrainsDark {
            gpui::rgba(0xffffff12)
        } else {
            rgb(p.border).into()
        };
        let bg_color = if liquid {
            gpui::rgba(self.theme(cx).panel_material())
        } else {
            rgb(if self.theme(cx).is_dark() {
                p.panel
            } else {
                p.surface
            })
            .into()
        };
        if self.host_split_pane {
            return div()
                .id(id)
                .debug_selector(move || selector.into())
                .w(px(68.))
                .h(px(26.))
                .flex_shrink_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_1p5()
                .px_2()
                .rounded(px(if liquid { 999. } else { 8. }))
                .border_1()
                .border_color(border_color)
                .bg(bg_color)
                .when(liquid, |el| el.shadow_xs())
                .text_color(rgb(p.text_muted))
                .text_size(px(11.5))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .child(Icon::Search.render(13.).flex_shrink_0())
                .child(div().whitespace_nowrap().child("搜索"))
                .on_click(cx.listener(|this, _, window, cx| this.open_commands(window, cx)));
        }
        div()
            .id(id)
            .debug_selector(move || selector.into())
            .min_w(px(140.))
            .w(px(210.))
            .h(px(28.))
            .flex_shrink_1()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .rounded(px(if liquid { 999. } else { 8. }))
            .border_1()
            .border_color(border_color)
            .bg(bg_color)
            .when(liquid, |el| el.shadow_xs())
            .text_color(rgb(p.text_muted))
            .text_size(px(11.5))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.surface_subtle)))
            .child(Icon::Search.render(14.))
            .child(div().flex_1().child("命令面板"))
            .child(if cfg!(target_os = "macos") {
                "⌘ K"
            } else {
                "Ctrl K"
            })
            .on_click(cx.listener(|this, _, window, cx| this.open_commands(window, cx)))
    }

    pub(crate) fn topbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.page == crate::Page::Projects {
            return self.projects_topbar(cx);
        }
        let p = self.theme(cx).palette();
        let show_project_tools = self.page != crate::Page::Calendar
            && self.page != crate::Page::Vault
            && self.page != crate::Page::Partners
            && self.page != crate::Page::Channels;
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
            .when(
                self.page == crate::Page::Settings || self.page == crate::Page::Vault,
                |bar| {
                    let back = IconButton::new(Icon::ArrowLeft, "返回会话")
                        .plain()
                        .theme(self.theme(cx))
                        .render()
                        .on_click(cx.listener(|this, _, window, cx| {
                            if matches!(this.page, crate::Page::Vault | crate::Page::Settings) {
                                this.page = crate::Page::Chat;
                            }
                            window.focus(&this.composer.focus_handle(cx), cx);
                            cx.notify();
                        }));
                    bar.child(Tooltip::new(back, "返回会话").theme(self.theme(cx)).render(cx))
                },
            )
            .child({
                let sidebar_btn = IconButton::new(Icon::Sidebar, "展开或收起侧栏")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.page == crate::Page::Settings || this.page == crate::Page::Calendar
                        {
                            this.layout.show_auxiliary_sidebar =
                                !this.layout.show_auxiliary_sidebar;
                        } else {
                            if this.page == crate::Page::Vault {
                                this.page = crate::Page::Chat;
                            }
                            this.layout.show_sessions = !this.layout.show_sessions;
                        }
                        cx.notify();
                    }));
                Tooltip::new(sidebar_btn, "展开或收起侧栏")
                    .theme(self.theme(cx))
                    .render(cx)
            })
            .when(self.page == crate::Page::Chat, |bar| {
                bar.child(self.project_selector_at(project_ui::WorkspacePicker::ChatProject, cx))
                    .child(div().text_color(rgb(p.text_muted)).opacity(0.45).child("/"))
                    .child(self.session_selector(cx))
            })
            .when(self.page != crate::Page::Chat, |bar| {
                let title = match self.page {
                    crate::Page::Partners => "伙伴".into(),
                    crate::Page::Channels => "频道".into(),
                    crate::Page::Workflows => "工作流".into(),
                    crate::Page::Vault => "密码箱".into(),
                    crate::Page::Calendar => "日程与定时任务".into(),
                    crate::Page::Settings => {
                        format!("设置  ›  {}", self.provider_settings.section.title())
                    }
                    _ => self.history.active().title.clone(),
                };
                bar.child(div().min_w_0().max_w(px(260.)).truncate().child(title))
            })
            .when(
                !matches!(
                    self.page,
                    crate::Page::Channels
                        | crate::Page::Partners
                        | crate::Page::Workflows
                        | crate::Page::Vault
                        | crate::Page::Settings
                        | crate::Page::Calendar
                ),
                |bar| bar.child(self.partner_switcher(cx)),
            )
            .child(window_drag_region())
            .when(show_project_tools, |bar| {
                bar.child(self.command_palette_trigger("topbar-search", "agent-topbar-search", cx))
            })
            .when(self.page == crate::Page::Chat, |bar| {
                let split_btn = IconButton::new(Icon::Box, "项目 + Agent 同屏")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .id("agent-open-projects-split")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate(crate::Page::Projects, window, cx);
                        this.set_project_agent_open(true, Some(window), cx);
                    }));
                bar.child(
                    Tooltip::new(split_btn, "项目 + Agent 同屏")
                        .theme(self.theme(cx))
                        .render(cx),
                )
            })
            .when(!self.background_tasks.host, |bar| {
                bar.child(self.background_tasks.view.clone())
            })
    }

    pub(crate) fn rail(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let terminal_open = self.project_terminal_open();
        let terminal_running = self.project_terminal_running(cx);
        let git_log_open = self.project_git_log_open(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .py_2()
            .child(
                IconButton::new(Icon::Plus, "新建会话")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, window, cx| this.new_session(window, cx))),
            )
            .child(
                IconButton::new(Icon::Clock, "会话记录")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(self.layout.show_sessions, |s| {
                        s.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.page == crate::Page::Vault {
                            this.page = crate::Page::Chat;
                        }
                        this.layout.show_sessions = !this.layout.show_sessions;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Search, "搜索会话")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, window, cx| this.open_commands(window, cx))),
            )
            .child(
                IconButton::new(Icon::User, "伙伴")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_partners(cx);
                    })),
            )
            .child(
                IconButton::new(Icon::Radio, "频道")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.open_channels(cx))),
            )
            .child(
                IconButton::new(Icon::Calendar, "日程与定时任务")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Calendar, |button| {
                        button.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Calendar;
                        this.refresh_calendar(cx);
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Play, "工作流")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Workflows, |button| {
                        button.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_workflows(cx);
                    })),
            )
            .child(
                IconButton::new(Icon::Key, "密码箱")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Vault, |button| {
                        button.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Vault;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                IconButton::new(Icon::Workflow, "底部 Git 日志")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "project-rail-git-log".into())
                    .when(git_log_open, |s| {
                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_project_git_log(window, cx);
                    })),
            )
            .child(
                IconButton::new(Icon::Shell, "项目终端")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(terminal_open, |s| {
                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.accent))
                    })
                    .when(terminal_running, |s| {
                        s.relative().child(
                            div()
                                .absolute()
                                .top(px(5.))
                                .right(px(5.))
                                .size(px(5.))
                                .rounded_full()
                                .bg(rgb(self.theme(cx).tokens().success)),
                        )
                    })
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_project_terminal(window, cx)),
                    ),
            )
            .child(
                IconButton::new(Icon::Settings, "设置 Provider")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Settings, |s| {
                        s.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
            .child(
                IconButton::new(Icon::HalfCircle, "切换明暗主题")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_host_theme(cx);
                    })),
            )
    }

    pub(crate) fn workspace_status(
        &self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui_glint::components::WorkspaceStatusBar> {
        use gpui_glint::components::WorkspaceStatusBar as Bar;
        Some(match self.page {
            Page::Chat => {
                let session = self.history.active();
                let title = session
                    .project
                    .as_deref()
                    .and_then(|path| path.file_name())
                    .map(|name| format!("{}  ›  {}", name.to_string_lossy(), session.title))
                    .unwrap_or_else(|| session.title.clone());
                let mut status = format!("{} 条消息", session.messages.len());
                if self.active_session_busy() {
                    status.push_str("  ·  生成中");
                }
                Bar::text(title, status)
            }
            Page::Projects => {
                let mut bar = if self.browser_project.is_some() {
                    self.project_files.update(cx, |files, cx| {
                        files.set_external_status_bar(true);
                        files.status_bar(cx)
                    })
                } else {
                    Bar::text("项目", format!("{} 个最近项目", self.history.projects.len()))
                };
                if self.on_open_review.is_some() {
                    let t = self.theme(cx).tokens();
                    let active = self.bottom_review_open;
                    let active_root = self.active_browser_project_root(cx);
                    let (running, count) = self
                        .review_status_provider
                        .as_ref()
                        .map(|f| f(active_root.as_deref(), cx))
                        .unwrap_or((false, 0));
                    let label = if running {
                        "代码审查 · 扫描中".to_owned()
                    } else if count > 0 {
                        format!("代码审查 ({count})")
                    } else {
                        "代码审查".to_owned()
                    };
                    let review_btn = div()
                        .id("status-bar-code-review")
                        .px_1p5()
                        .py(px(1.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(if active || running {
                            t.accent
                        } else {
                            t.text_secondary
                        }))
                        .when(active, |el| el.bg(rgb(t.surface_hover)))
                        .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(handler) = this.on_open_review.clone() {
                                let root = this.active_browser_project_root(cx);
                                // Defer out of `AgentWorkspace`'s active borrow so `Workbench`
                                // can safely toggle the docked bottom review panel.
                                window.defer(cx, move |window, cx| {
                                    handler(root, window, cx);
                                });
                            }
                        }))
                        .child(
                            gpui_glint::components::Icon::Shield
                                .render(11.5)
                                .text_color(rgb(t.accent)),
                        )
                        .child(label);
                    bar = bar.with_right_item(review_btn);
                }
                match self.project_status_metrics(viewport_width, cx) {
                    Some(metrics) => bar.with_right_item(metrics),
                    None => bar,
                }
            }
            Page::Partners => {
                Bar::text("伙伴", format!("{} 个伙伴", self.cached_partners(cx).len()))
            }
            Page::Channels => self.channels.status_bar(),
            Page::Calendar => self.schedule.view.read(cx).status_bar(cx),
            Page::Workflows => self.workflow_ui.read(cx).status_bar(),
            Page::Settings => Bar::text(
                format!("设置  ›  {}", self.provider_settings.section.title()),
                self.theme(cx).name(),
            ),
            Page::Vault => self.vault.read(cx).status_bar(),
        })
    }

    pub(crate) fn sidebar_column(&self, cx: &App) -> gpui::Div {
        // AppLayout paints the rounded island. GPUI clips child backgrounds
        // to a rectangle, so a second fill would cover the transparent corners.
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!self.theme(cx).uses_floating_islands(), |column| {
                column
                    .when(self.page != Page::Calendar, |el| el.rounded_tl(px(15.)))
                    .bg(rgb(self.theme(cx).palette().panel))
            })
    }

    pub(crate) fn sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let partners = self.cached_partners(cx);
        let search_query = self.search.read(cx).value().trim().to_owned();
        let mut groups = project_ui::session_groups_with_partners_themed(
            &self.history,
            &search_query,
            self.runs
                .iter()
                .filter_map(|(id, run)| run.busy().then_some(*id)),
            &partners,
            self.theme(cx),
        );
        self.mark_session_attention(&mut groups, cx);
        for group in &mut groups {
            if let Some(partner) = partners
                .iter()
                .find(|p| group.header.id.as_ref() == format!("partner:{}", p.id))
            {
                group.header.avatar = Some(self.partners_ui.view.read(cx).partner_avatar_model(partner));
            }
        }
        fn count_group_items(groups: &[gpui_glint::components::GroupListGroup]) -> usize {
            groups
                .iter()
                .map(|g| g.items.len() + count_group_items(&g.children))
                .sum()
        }
        let matched_count = (!search_query.is_empty()).then(|| count_group_items(&groups));
        self.group_list.update(cx, |list, cx| {
            list.set_groups(groups, cx);
            list.set_selected(Some(self.history.active.to_string().into()), cx);
            list.set_hide_single_group_header(self.history.group_by_project, cx);
        });
        let weak = cx.entity().downgrade();
        let empty_search = matched_count == Some(0);
        let open_project_btn = IconButton::new(Icon::Folder, "打开项目")
            .plain()
            .theme(self.theme(cx))
            .render()
            .on_click(cx.listener(|this, _, _, cx| this.open_project(cx)));
        let open_ssh_btn = IconButton::new(Icon::Globe, "打开 SSH 项目")
            .plain()
            .theme(self.theme(cx))
            .render()
            .debug_selector(|| "open-ssh-project".into())
            .on_click(cx.listener(|this, _, window, cx| this.open_ssh_project(window, cx)));
        let all_collapsed = self.group_list.read(cx).all_collapsed();
        let (toggle_icon, toggle_label) = if all_collapsed {
            (Icon::ChevronDown, "展开全部分组")
        } else {
            (Icon::ChevronUp, "收缩全部分组")
        };
        let toggle_groups_btn = IconButton::new(toggle_icon, toggle_label)
            .plain()
            .theme(self.theme(cx))
            .render()
            .debug_selector(|| "toggle-all-session-groups".into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if all_collapsed {
                    this.expand_all_session_groups(cx);
                } else {
                    this.collapse_all_session_groups(cx);
                }
            }));
        let new_session_btn = IconButton::new(Icon::Plus, "新建会话")
            .plain()
            .theme(self.theme(cx))
            .render()
            .on_click(cx.listener(|this, _, window, cx| this.new_session(window, cx)));
        self.sidebar_column(cx)
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("会话"),
                    )
                    .when_some(matched_count, |header, matched_count| {
                        header.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("{matched_count} / {}", self.history.sessions.len())),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Tooltip::new(open_project_btn, "打开项目")
                                    .theme(self.theme(cx))
                                    .render(cx),
                            )
                            .child(
                                Tooltip::new(open_ssh_btn, "打开 SSH 项目")
                                    .theme(self.theme(cx))
                                    .render(cx),
                            )
                            .child(
                                Tooltip::new(toggle_groups_btn, toggle_label)
                                    .theme(self.theme(cx))
                                    .render(cx),
                            )
                            .child(
                                Tooltip::new(new_session_btn, "新建会话")
                                    .theme(self.theme(cx))
                                    .render(cx),
                            ),
                    ),
            )
            .child(
                div().px_3().pt_2().pb_2().child(
                    SearchInput::new("搜索会话…")
                        .control(self.search.clone())
                        .theme(self.theme(cx))
                        .render()
                        .w_full(),
                ),
            )
            .child(
                div().px_3().pb_2().child(
                    SegmentedControl::new([
                        SegmentOption::new("按项目"),
                        SegmentOption::new("按伙伴"),
                        SegmentOption::new("按日期"),
                    ])
                    .id("session-grouping")
                    .compact()
                    .full_width()
                    .selected(if self.history.group_by_partner {
                        1
                    } else if self.history.group_by_project {
                        0
                    } else {
                        2
                    })
                    .theme(self.theme(cx))
                    .on_change(move |index, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.history.group_by_project = index == 0;
                            this.history.group_by_partner = index == 1;
                            this.save(cx);
                            cx.notify();
                        });
                    })
                    .render(),
                ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(if empty_search {
                        div()
                            .size_full()
                            .px_4()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(
                                Icon::Search
                                    .render(20.)
                                    .text_color(rgb(p.text_muted)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(p.text_muted))
                                    .child("没有匹配的会话"),
                            )
                            .child(
                                Button::new("清空搜索")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id("clear-session-search")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.search.update(cx, |entry, cx| entry.set_value("", cx));
                                        cx.notify();
                                    })),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .id("session-groups")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.layout.sessions_scroll)
                            .child(self.group_list.clone())
                            .into_any_element()
                    })
                    .when(!empty_search, |container| {
                        container.child(
                            gpui_glint::components::ScrollFade::new(p.panel)
                                .from_scroll(&self.layout.sessions_scroll)
                                .height(16.)
                                .render(),
                        )
                    }),
            )
    }
}

impl Render for AgentWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.bind_background_tasks(window, cx);
        self.sync_panel_repositories(window, cx);
        self.sync_terminal_theme(cx);
        self.sync_bottom_terminal_animation(cx);
        self.sync_workspace_watch(cx);
        self.sync_workspace_diff_prefetch(cx);
        self.sync_project_actions(cx);
        self.sync_system_metrics(cx);
        let preview_active = self.file_preview.open
            && (self.file_preview.expanded
                || !matches!(
                    self.page,
                    crate::Page::Channels
                        | crate::Page::Partners
                        | crate::Page::Workflows
                        | crate::Page::Vault
                        | crate::Page::Settings
                        | crate::Page::Calendar
                ));
        if self.file_preview.view.read(cx).is_active() != preview_active {
            self.file_preview.view.update(cx, |view, cx| {
                view.set_active(preview_active, cx);
            });
        }
        self.execute_pending_command(window, cx);
        self.refresh_git_repository(false, cx);
        if self.file_preview.open || self.edits_ui.open || self.terminal_ui.open {
            self.git_ui.open = false;
        }
        let command_overlay = self
            .commands
            .palette
            .update(cx, |palette, cx| palette.overlay(cx));
        let viewport = window.viewport_size();
        let image_lightbox = self
            .image_preview
            .read(cx)
            .is_open()
            .then(|| self.image_preview.clone().into_any_element());
        let maximum = (f32::from(viewport.width)
            - if self.layout.show_sessions {
                706.
            } else {
                446.
            })
        .clamp(240., 1000.);
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.clamp(240., maximum);
        div()
            .relative()
            .size_full()
            .key_context("AgentWorkspace")
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(
                |this, event: &gpui::ModifiersChangedEvent, window, cx| {
                    if this.page == crate::Page::Projects {
                        this.project_files.update(cx, |files, cx| {
                            files.update_definition_hover(
                                window.mouse_position(),
                                event.modifiers,
                                cx,
                            );
                        });
                    }
                },
            ))
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, window, cx| {
                    if let Some((start, width)) = this.edits_ui.navigation_resize {
                        if event.dragging() {
                            this.edits_ui.navigation_width = Some(
                                (width + f32::from(event.position.x - start))
                                    .clamp(180., this.edits_ui.navigation_maximum.get().max(180.)),
                            );
                        } else {
                            this.edits_ui.navigation_resize = None;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    if let Some((start, width)) = this.layout.right_sidebar_resize {
                        if event.dragging() {
                            let next =
                                (width + f32::from(start - event.position.x)).clamp(240., maximum);
                            if (this.layout.right_sidebar_width - next).abs() >= 1. {
                                this.layout.right_sidebar_width = next;
                                cx.notify();
                            }
                        } else {
                            this.layout.right_sidebar_resize = None;
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }
                    if let Some((start_y, height)) = this.terminal_ui.bottom_resize {
                        if event.dragging() {
                            let max_height = (f32::from(window.viewport_size().height) - 160.)
                                .clamp(
                                    terminal_ui::TERMINAL_MIN_HEIGHT,
                                    terminal_ui::TERMINAL_MAX_HEIGHT,
                                );
                            let next = (height + f32::from(start_y - event.position.y))
                                .clamp(terminal_ui::TERMINAL_MIN_HEIGHT, max_height);
                            if (this.terminal_ui.bottom_height() - next).abs() >= 1. {
                                this.terminal_ui.bottom_height = next;
                                cx.notify();
                            }
                        } else {
                            this.terminal_ui.bottom_resize = None;
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.edits_ui.navigation_resize.take().is_some() {
                        cx.notify();
                    }
                    if this.layout.right_sidebar_resize.take().is_some() {
                        cx.notify();
                    }
                    if this.terminal_ui.bottom_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.edits_ui.navigation_resize.take().is_some() {
                        cx.notify();
                    }
                    if this.layout.right_sidebar_resize.take().is_some() {
                        cx.notify();
                    }
                    if this.terminal_ui.bottom_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .text_size(px(12.))
            .on_action(cx.listener(|this, _: &NewSession, window, cx| this.new_session(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SearchSessions, window, cx| this.open_commands(window, cx)),
            )
            .child({
                let (sidebar_visible, sidebar_width) = match self.page {
                    Page::Chat => (self.layout.show_sessions, 260.),
                    Page::Calendar => (self.layout.show_auxiliary_sidebar, 260.),
                    Page::Settings => (self.layout.show_auxiliary_sidebar, 280.),
                    Page::Projects
                    | Page::Workflows
                    | Page::Vault
                    | Page::Partners
                    | Page::Channels => (false, 0.),
                };
                let has_right_drawer = self.file_preview.open
                    || self.edits_ui.open
                    || self.git_ui.open
                    || (self.terminal_ui.open && !self.terminal_ui.bottom);
                let chat_expanded_panel = self.page == crate::Page::Chat
                    && ((self.file_preview.open && self.file_preview.expanded)
                        || (self.edits_ui.open && self.edits_ui.expanded));
                let chat_multi_island = self.page == crate::Page::Chat
                    && self.theme(cx).uses_floating_islands()
                    && !chat_expanded_panel
                    && (has_right_drawer || self.show_bottom_terminal());
                let island_gap = self.theme(cx).island_gap();
                let slots = gpui_glint::components::WorkspaceSlots {
                    topbar: self.topbar(cx).into_any_element(),
                    sidebar: if !AppLayout::sidebar_needs_content(sidebar_visible) {
                        div().into_any_element()
                    } else if self.page == crate::Page::Settings {
                        self.settings_sidebar(cx).into_any_element()
                    } else if self.page == crate::Page::Calendar {
                        self.schedule.sidebar.clone().into_any_element()
                    } else if self.page == Page::Chat {
                        self.sidebar(cx).into_any_element()
                    } else {
                        div().into_any_element()
                    },
                    content: (if self.page == crate::Page::Projects {
                        self.expanded_project_panel(self.projects_page(cx), cx)
                    } else if self.page == crate::Page::Chat
                        && self.file_preview.open
                        && self.file_preview.expanded
                    {
                        let panel = self.file_preview_sidebar(cx);
                        self.expanded_project_panel(panel, cx)
                    } else if self.page == crate::Page::Chat
                        && self.edits_ui.open
                        && self.edits_ui.expanded
                    {
                        let panel = self.edits_sidebar(window, cx);
                        self.expanded_project_panel(panel, cx)
                    } else if self.page == crate::Page::Channels {
                        div().size_full().child(self.channels_page(cx))
                    } else if self.page == crate::Page::Partners {
                        self.partners_ui.render(cx)
                    } else if self.page == crate::Page::Vault {
                        div().size_full().child(self.vault.clone())
                    } else if self.page == crate::Page::Settings {
                        self.settings_page(cx)
                    } else if self.page == crate::Page::Calendar {
                        div().size_full().child(self.schedule.view.clone())
                    } else if self.page == crate::Page::Workflows {
                        div().size_full().child(self.workflow_ui.clone())
                    } else {
                        div()
                            .size_full()
                            .min_w_0()
                            .flex()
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
                                            .flex_col()
                                            .when(chat_multi_island, |el| {
                                                gpui_glint::components::ThemeSurfaceExt::island_surface(
                                                    el,
                                                    self.theme(cx),
                                                    gpui_glint::components::IslandSurface::Workspace,
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .w_full()
                                                    .child(self.content(cx)),
                                            )
                                            .when(self.project_actions.panel, |body| {
                                                body.child(self.project_action_panel(cx))
                                            })
                                            .when(chat_multi_island, |el| el.child(island_corners(self.theme(cx)))),
                                    )
                                    .when(
                                        self.show_bottom_terminal()
                                            && self.page != crate::Page::Projects,
                                        |body| body.child(self.project_terminal_sidebar(cx)),
                                    ),
                            )
                            .when(has_right_drawer, |body| {
                                let p = self.theme(cx).palette();
                                let dragging = self.layout.right_sidebar_resize.is_some();
                                body.child(
                                    div()
                                        .id("agent-right-sidebar-resize")
                                        .debug_selector(|| "agent-right-sidebar-resize".into())
                                        .group("agent-right-sidebar-resize-group")
                                        .w(px(if chat_multi_island { island_gap } else { 5. }))
                                        .h_full()
                                        .when(chat_multi_island, |el| el.py(px(island_gap)))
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
                                                } else if chat_multi_island {
                                                    0.
                                                } else {
                                                    1.
                                                }))
                                                .rounded_full()
                                                .when(dragging, |d| d.bg(rgb(p.accent)))
                                                .group_hover(
                                                    "agent-right-sidebar-resize-group",
                                                    move |s| s.w(px(2.)).bg(rgb(p.accent)),
                                                ),
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(
                                                |this, event: &gpui::MouseDownEvent, _, cx| {
                                                    this.layout.right_sidebar_resize = Some((
                                                        event.position.x,
                                                        this.layout.right_sidebar_width,
                                                    ));
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                },
                                            ),
                                        ),
                                )
                            })
                            .when(self.file_preview.open, |body| {
                                use gpui::AnimationExt as _;
                                body.child(
                                    div()
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(chat_multi_island, |el| {
                                            gpui_glint::components::ThemeSurfaceExt::island_surface(
                                                el,
                                                self.theme(cx),
                                                gpui_glint::components::IslandSurface::Panel,
                                            )
                                        })
                                        .child(self.file_preview_sidebar(cx))
                                        .when(chat_multi_island, |el| el.child(island_corners(self.theme(cx))))
                                        .with_animation(
                                            "agent-file-preview-enter",
                                            gpui::Animation::new(
                                                std::time::Duration::from_millis(180),
                                            )
                                            .with_easing(gpui::ease_out_quint()),
                                            |view, t| view.opacity(0.65 + 0.35 * t),
                                        ),
                                )
                            })
                            .when(self.edits_ui.open, |body| {
                                use gpui::AnimationExt as _;
                                body.child(
                                    div()
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(chat_multi_island, |el| {
                                            gpui_glint::components::ThemeSurfaceExt::island_surface(
                                                el,
                                                self.theme(cx),
                                                gpui_glint::components::IslandSurface::Panel,
                                            )
                                        })
                                        .child(self.edits_sidebar(window, cx))
                                        .when(chat_multi_island, |el| el.child(island_corners(self.theme(cx))))
                                        .with_animation(
                                            "agent-edits-sidebar-enter",
                                            gpui::Animation::new(
                                                std::time::Duration::from_millis(180),
                                            )
                                            .with_easing(gpui::ease_out_quint()),
                                            |view, t| view.opacity(0.65 + 0.35 * t),
                                        ),
                                )
                            })
                            .when(self.terminal_ui.open && !self.terminal_ui.bottom, |body| {
                                body.child(self.project_terminal_sidebar(cx))
                            })
                            .when(self.git_ui.open, |body| {
                                use gpui::AnimationExt as _;
                                body.child(
                                    div()
                                        .w(px(self.layout.right_sidebar_width))
                                        .min_w(px(240.))
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(chat_multi_island, |el| {
                                            gpui_glint::components::ThemeSurfaceExt::island_surface(
                                                el,
                                                self.theme(cx),
                                                gpui_glint::components::IslandSurface::Panel,
                                            )
                                        })
                                        .when(!chat_multi_island, |el| {
                                            el.border_l_1()
                                                .border_color(rgb(self.theme(cx).palette().border))
                                        })
                                        .child(self.git_sidebar_content(cx))
                                        .when(chat_multi_island, |el| el.child(island_corners(self.theme(cx))))
                                        .with_animation(
                                            "agent-git-sidebar-enter",
                                            gpui::Animation::new(
                                                std::time::Duration::from_millis(180),
                                            )
                                            .with_easing(gpui::ease_out_quint()),
                                            |view, t| view.opacity(0.65 + 0.35 * t),
                                        ),
                                )
                            })
                    })
                    .into_any_element(),
                    status_bar: self.workspace_status(f32::from(viewport.width), cx),
                    sidebar_width,
                    sidebar_visible,
                    sidebar_resize_handle: None,
                    content_manages_islands: self.page == crate::Page::Projects
                        || chat_multi_island,
                    theme: self.theme(cx),
                };
                if let Some(shell) = &self.host_shell {
                    shell(slots)
                } else {
                    AppLayout::from_slots(slots)
                        .navigation_rail(self.rail(cx))
                        .navigation_rail_width(46.)
                        .into_any_element()
                }
            })
            .when(self.ssh_dialog.read(cx).is_open(), |root| {
                root.child(self.ssh_dialog.clone())
            })
            .when(self.project_actions.editor.is_some(), |root| {
                root.child(self.project_action_editor(window, cx))
            })
            .when(self.git_ui.dialog.is_some(), |root| {
                root.child(self.worktree_dialog(cx))
            })
            .when(self.project_grouping.editing.is_some(), |root| {
                root.child(self.project_group_dialog(cx))
            })
            .when(self.project_grouping.removing.is_some(), |root| {
                root.child(self.remove_project_dialog(cx))
            })
            .when(self.provider_settings.confirming_remove.is_some(), |root| {
                root.child(self.provider_remove_dialog(cx))
            })
            .child(self.diff_file_overlays(window, cx))
            .children(self.session_list_context_menu(window, cx))
            .children(self.project_workspace_tab_context_menu(cx))
            .children(self.project_workspace_tabs_overflow_menu(cx))
            .children(command_overlay)
            .children(image_lightbox)
            .child(self.git_ui.toasts.clone())
    }
}
