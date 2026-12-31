use super::*;
use gpui_glint::components::{
    TerminalPanel, TerminalPanelConfig, TerminalPanelEvent, TerminalToolbarItem,
};

impl AgentWorkspace {
    pub(crate) fn ensure_terminal_panel(
        &mut self,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalPanel> {
        if let Some(panel) = self.terminal_ui.panels.get(&root) {
            return panel.clone();
        }
        let host_weak = cx.entity().downgrade();
        let host_for_custom = host_weak.clone();
        let live_tabs_for_limit = self.terminal_ui.live_tab_ids.clone();
        let live_tabs_for_events = self.terminal_ui.live_tab_ids.clone();
        let custom_root = root.clone();

        let cfg = TerminalPanelConfig {
            working_directory: root.clone(),
            max_tabs: 16,
            default_tab_prefix: "终端".into(),
            show_copy_button: true,
            show_clear_button: false,
            auto_create_first_tab: false,
            launch_env: Vec::new(),
            shell: None,
            theme: None,
            launch_resolver: Some(std::rc::Rc::new(|dir, command, token| {
                session::resolve_launch_config(dir, command, token)
            })),
            view_customizer: Some(std::rc::Rc::new(move |view, cx| {
                attach_agent_hooks(view, custom_root.clone(), host_for_custom.clone(), cx);
            })),
            can_add_tab: Some(std::rc::Rc::new(move |_| {
                live_tabs_for_limit.borrow().len() < 16
            })),
        };

        let panel = cx.new(|cx| {
            let mut panel = TerminalPanel::with_config(cfg, cx);
            // Register top-right business controls once using WeakEntity closures so
            // TerminalPanel::render never mutates AgentWorkspace during AgentWorkspace::render.
            let host_controls = host_weak.clone();
            panel.register_toolbar_item(
                TerminalToolbarItem::custom("agent-terminal-controls", move |theme, _, cx| {
                    host_controls
                        .update(cx, |this, cx| this.render_terminal_toolbar_controls(theme, cx))
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .order(50),
                cx,
            );
            panel
        });

        let project = root.clone();
        cx.subscribe(&panel, move |this, _, event: &TerminalPanelEvent, cx| {
            match event {
                TerminalPanelEvent::StatusChanged | TerminalPanelEvent::ActiveTabChanged { .. } => {
                    cx.notify();
                }
                TerminalPanelEvent::Activity => {
                    this.workspace_terminal_activity(&project, cx);
                }
                TerminalPanelEvent::OpenFile { path, line } => {
                    this.open_terminal_output(
                        &project,
                        &OpenFile {
                            path: path.clone(),
                            line: *line,
                        },
                        cx,
                    );
                }
                TerminalPanelEvent::TabClosed { tab_id } => {
                    live_tabs_for_events.borrow_mut().remove(tab_id);
                    this.terminal_ui
                        .ai_bars
                        .retain(|id, _| id.as_u64() != *tab_id);
                    if this
                        .project_action_terminal(&project)
                        .is_some_and(|(_, term)| term.entity_id().as_u64() == *tab_id)
                    {
                        this.close_project_action_terminal(&project);
                    }
                    cx.notify();
                }
                TerminalPanelEvent::AllTabsClosed => {
                    this.terminal_ui.open = false;
                    this.project_actions.panel = false;
                    cx.notify();
                }
                TerminalPanelEvent::MaxTabsReached { .. } => {
                    this.git_ui.toasts.update(cx, |toasts, cx| {
                        toasts.push(
                            gpui_glint::components::Toast::new(
                                "终端已达到 16 个，请先关闭不再使用的终端。",
                            ),
                            cx,
                        );
                    });
                    cx.notify();
                }
                TerminalPanelEvent::TabAdded { tab_id } => {
                    live_tabs_for_events.borrow_mut().insert(*tab_id);
                    this.background_tasks(cx);
                    cx.notify();
                }
            }
        })
        .detach();

        self.terminal_ui.panels.insert(root, panel.clone());
        panel
    }

    pub(crate) fn running_terminal_tasks(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let mut tasks: Vec<_> = self
            .terminal_ui
            .panels
            .iter()
            .filter_map(|(root, panel)| {
                let action_term = self.project_action_terminal(root).map(|(_, t)| t);
                panel
                    .read(cx)
                    .tabs()
                    .into_iter()
                    .filter(|(_, _, term)| action_term.as_ref() != Some(term))
                    .find(|(_, _, term)| term.read(cx).is_running())
                    .map(|(_, _, term)| (root.clone(), term.read(cx).status_label()))
            })
            .collect();
        tasks.sort_by(|a, b| a.0.cmp(&b.0));
        tasks
    }

    pub(crate) fn terminal_task_outcome(
        &self,
        root: &std::path::Path,
        cx: &App,
    ) -> gpui_glint::components::BackgroundTaskState {
        use gpui_glint::components::BackgroundTaskState as TaskState;
        let mut states = Vec::new();
        if let Some(panel) = self.terminal_ui.panels.get(root) {
            for (_, _, term) in panel.read(cx).tabs() {
                states.push(term.read(cx).background_task_state());
            }
        }
        for state in [
            TaskState::Running,
            TaskState::Failed,
            TaskState::Cancelled,
            TaskState::Completed,
        ] {
            if states.contains(&state) {
                return state;
            }
        }
        self.terminal_ui
            .finished
            .get(root)
            .map(|term| term.read(cx).background_task_state())
            .unwrap_or(TaskState::Finished)
    }

    #[cfg(test)]
    pub(crate) fn restore_completed_terminal_in(
        &mut self,
        root: &Path,
        cx: &mut Context<Self>,
    ) {
        if let Some(terminal) = self.terminal_ui.finished.remove(root) {
            let panel = self.ensure_terminal_panel(root.to_path_buf(), cx);
            panel.update(cx, |p, cx| {
                p.attach_tab("终端 1", terminal, None, cx);
            });
        }
    }

    pub(crate) fn expanded_project_panel(
        &self,
        panel: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(panel),
            )
            .when(
                self.show_bottom_terminal() && self.page != crate::Page::Projects,
                |body| body.child(self.project_terminal_sidebar(cx)),
            )
    }

    pub(crate) fn set_terminal_position(&mut self, position: Position) {
        self.terminal_ui.bottom =
            self.page == crate::Page::Projects || position == Position::Bottom;
        if self.terminal_ui.open {
            if self.terminal_ui.bottom {
                self.project_actions.panel = false;
            } else {
                self.file_preview.open = false;
                self.edits_ui.open = false;
                self.git_ui.open = false;
            }
        }
    }

    pub fn project_terminal_running(&self, cx: &App) -> bool {
        self.terminal_ui
            .panels
            .values()
            .any(|panel| panel.read(cx).is_running(cx))
    }

    pub(crate) fn sync_terminal_theme(&self, _cx: &mut Context<Self>) {}

    pub(crate) fn open_terminal_output(
        &mut self,
        root: &Path,
        event: &OpenFile,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = event.preview_target(root) {
            if self.page == crate::Page::Projects {
                let path = event.path.to_string_lossy().into_owned();
                let line = event.line;
                self.project_files
                    .update(cx, |files, cx| files.open_at(path, line, cx));
            } else {
                self.open_file_preview(target, cx);
            }
        } else {
            cx.reveal_path(&event.path);
        }
    }

    pub(crate) fn open_project_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bottom_review_open = false;
        let Some(root) = self.panel_repository_root(crate::panel_repositories::Panel::Terminal)
        else {
            return;
        };
        let panel = self.ensure_terminal_panel(root.clone(), cx);
        if panel.read(cx).tab_count() == 0 {
            if self.terminal_ui.total_tab_count(cx) >= 16 {
                self.git_ui.toasts.update(cx, |toasts, cx| {
                    toasts.push(
                        gpui_glint::components::Toast::new("项目终端已达到 16 个")
                            .description("请先结束不再使用的项目终端。")
                            .kind(gpui_glint::components::ToastKind::Error),
                        cx,
                    );
                });
                cx.notify();
                return;
            }
            if let Some(finished) = self.terminal_ui.finished.remove(&root) {
                panel.update(cx, |p, cx| {
                    p.attach_tab("终端 1", finished, Some(window), cx);
                });
            } else {
                panel.update(cx, |p, cx| {
                    p.new_tab(Some(window), cx);
                });
            }
            self.background_tasks(cx);
        }
        if self.page == crate::Page::Projects {
            self.terminal_ui.bottom = true;
        } else {
            self.page = crate::Page::Chat;
        }
        if (self.file_preview.open && self.file_preview.expanded)
            || (self.edits_ui.open && self.edits_ui.expanded)
        {
            self.terminal_ui.bottom = true;
        }
        if !self.terminal_ui.bottom {
            self.file_preview.open = false;
            self.edits_ui.open = false;
        } else {
            self.project_files
                .update(cx, |files, cx| files.close_git_log_bottom(cx));
        }
        self.git_ui.open = false;
        self.terminal_ui.open = true;
        self.project_actions.panel = false;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(500.);
        if let Some(active) = panel.read(cx).active_terminal() {
            window.focus(&active.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn select_terminal_tab_in(
        &mut self,
        root: &Path,
        id: gpui::EntityId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.terminal_ui.panels.get(root).cloned() {
            panel.update(cx, |p, cx| p.select_tab(id.as_u64(), window, cx));
        }
    }

    #[cfg(test)]
    pub(super) fn terminal_tabs(
        &self,
        root: &Path,
        cx: &App,
    ) -> Vec<(String, Entity<TerminalView>)> {
        self.terminal_ui
            .panels
            .get(root)
            .map(|p| {
                p.read(cx)
                    .tabs()
                    .into_iter()
                    .map(|(_, label, view)| (label.to_string(), view))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn primary_terminal(&self, root: &Path, cx: &App) -> Option<Entity<TerminalView>> {
        self.terminal_ui
            .panels
            .get(root)
            .and_then(|p| p.read(cx).first_tab_view())
    }

    #[cfg(test)]
    pub(crate) fn new_terminal_tab(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.ensure_terminal_panel(root, cx);
        panel.update(cx, |p, cx| {
            p.new_tab(Some(window), cx);
        });
        self.background_tasks(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn close_terminal_tab(
        &mut self,
        root: &Path,
        id: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.terminal_ui.panels.get(root).cloned() {
            panel.update(cx, |p, cx| p.close_tab(id.as_u64(), Some(window), cx));
        }
    }

    fn render_terminal_toolbar_controls(
        &self,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let host_git = cx.entity().downgrade();
        let host_dock = cx.entity().downgrade();
        let host_hide = cx.entity().downgrade();
        let action_panel = self.project_actions.panel;
        let is_bottom = self.terminal_ui.bottom;
        let is_projects = self.page == crate::Page::Projects;

        let repo_select = if !action_panel {
            self.repository_select(crate::panel_repositories::Panel::Terminal, cx)
        } else {
            None
        };
        let action_trigger = if !action_panel {
            Some(self.project_action_trigger(cx).into_any_element())
        } else {
            None
        };
        let git_log_btn = if !action_panel && is_bottom && is_projects {
            Some(
                gpui_glint::components::Tooltip::new(
                    IconButton::new(Icon::Workflow, "切换到 Git 日志")
                        .plain()
                        .theme(theme)
                        .render()
                        .debug_selector(|| "project-terminal-switch-git-log".into())
                        .on_click(move |_, _, cx| {
                            let _ = host_git.update(cx, |this, cx| {
                                this.terminal_ui.open = false;
                                this.terminal_ui.bottom_closing_until = None;
                                this.terminal_ui.bottom_closing_task = None;
                                this.project_files.update(cx, |files, cx| {
                                    if !files.is_git_log_bottom_open() {
                                        files.toggle_git_log_bottom(cx);
                                    }
                                });
                                cx.notify();
                            });
                        }),
                    "切换到 Git 日志",
                )
                .theme(theme)
                .render(cx),
            )
        } else {
            None
        };

        div()
            .flex()
            .items_center()
            .gap_2()
            .when_some(repo_select, |el, s| el.child(s))
            .when_some(action_trigger, |el, trigger| el.child(trigger))
            .when_some(git_log_btn, |el, btn| el.child(btn))
            .when(!action_panel, |el| {
                el.child(
                    IconButton::new(
                        if is_bottom {
                            Icon::Sidebar
                        } else {
                            Icon::ChevronDown
                        },
                        "切换终端位置",
                    )
                    .plain()
                    .theme(theme)
                    .render()
                    .debug_selector(|| "project-terminal-dock".into())
                    .on_click(move |_, _, cx| {
                        let _ = host_dock.update(cx, |this, cx| {
                            this.set_terminal_position(if this.terminal_ui.bottom {
                                Position::Right
                            } else {
                                Position::Bottom
                            });
                            cx.notify();
                        });
                    }),
                )
            })
            .child(
                IconButton::new(Icon::Close, "隐藏终端（继续运行）")
                    .plain()
                    .theme(theme)
                    .render()
                    .debug_selector(|| "project-terminal-hide".into())
                    .on_click(move |_, window, cx| {
                        let _ = host_hide.update(cx, |this, cx| {
                            if this.project_actions.panel {
                                this.project_actions.panel = false;
                            } else {
                                this.terminal_ui.open = false;
                            }
                            window.focus(&this.focus, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn tabbed_terminal_panel(
        &self,
        root: Option<PathBuf>,
        action_panel: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme(cx);
        let body: gpui::AnyElement = root
            .as_ref()
            .and_then(|r| self.terminal_ui.panels.get(r))
            .cloned()
            .map(|panel| panel.into_any_element())
            .unwrap_or_else(|| {
                let p = theme.palette();
                let controls = self.render_terminal_toolbar_controls(theme, cx);
                let add_owner = cx.entity().downgrade();
                let has_root = root.is_some();
                gpui_glint::components::ClosableTabs::new(Vec::new())
                    .pills(true)
                    .theme(theme)
                    .fill_height()
                    .content_padding(0.)
                    .trailing(controls)
                    .on_add(move |window, app| {
                        if has_root {
                            let _ = add_owner.update(app, |this, cx| {
                                this.open_project_terminal(window, cx);
                            });
                        }
                    })
                    .empty_content(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("暂无打开的终端会话"),
                    )
                    .into_any_element()
            });

        let bottom = action_panel || self.terminal_ui.bottom;
        let height = self.terminal_ui.bottom_height();
        let dragging = self.terminal_ui.bottom_resize.is_some();
        let islands = self.theme(cx).uses_floating_islands();
        let resize_handle = bottom.then(|| {
            let p = self.theme(cx).palette();
            div()
                .id("project-terminal-resize")
                .debug_selector(|| "project-terminal-resize".into())
                .group("project-terminal-resize-group")
                .w_full()
                .h(px(if islands {
                    6.
                } else {
                    TERMINAL_DIVIDER_HEIGHT
                }))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor(gpui::CursorStyle::ResizeUpDown)
                .child(
                    div()
                        .w_full()
                        .h(px(if dragging { 2. } else { 1. }))
                        .when(dragging, |el| el.bg(rgb(p.accent)))
                        .when(!dragging && !islands, |el| el.bg(rgb(p.border)))
                        .group_hover("project-terminal-resize-group", move |style| {
                            style.h(px(2.)).bg(rgb(p.accent))
                        }),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        this.terminal_ui.bottom_resize =
                            Some((event.position.y, this.terminal_ui.bottom_height()));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        });
        terminal_panel(
            body,
            self.theme(cx),
            bottom,
            self.layout.right_sidebar_width,
            height,
            resize_handle,
            if action_panel {
                self.project_actions.panel
            } else {
                self.terminal_ui.open
            },
        )
    }

    pub(crate) fn sync_bottom_terminal_animation(&mut self, cx: &mut Context<Self>) {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(200);
        let open_bottom = self.terminal_ui.open && self.terminal_ui.bottom;
        if open_bottom {
            self.terminal_ui.was_bottom_open = true;
            self.terminal_ui.bottom_closing_until = None;
            self.terminal_ui.bottom_closing_task = None;
            return;
        }
        self.terminal_ui.bottom_resize = None;
        if self.terminal_ui.was_bottom_open {
            self.terminal_ui.was_bottom_open = false;
            if self.terminal_ui.bottom {
                self.terminal_ui.bottom_closing_until = Some(std::time::Instant::now() + CLOSE);
                self.terminal_ui.bottom_closing_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(CLOSE).await;
                    let _ = this.update(cx, |this, cx| {
                        this.terminal_ui.bottom_closing_until = None;
                        cx.notify();
                    });
                }));
            } else {
                self.terminal_ui.bottom_closing_until = None;
                self.terminal_ui.bottom_closing_task = None;
            }
        }
    }

    pub(crate) fn hide_bottom_terminal_immediately(&mut self) {
        self.bottom_review_open = false;
        if self.terminal_ui.bottom && self.terminal_ui.open {
            self.terminal_ui.open = false;
            self.terminal_ui.bottom_closing_until = None;
            self.terminal_ui.bottom_closing_task = None;
        }
    }

    pub(crate) fn show_bottom_terminal(&self) -> bool {
        self.terminal_ui.bottom
            && (self.terminal_ui.open
                || self
                    .terminal_ui
                    .bottom_closing_until
                    .is_some_and(|until| until > std::time::Instant::now()))
    }

    pub(crate) fn project_terminal_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.tabbed_terminal_panel(
            self.panel_repository_root(crate::panel_repositories::Panel::Terminal),
            false,
            cx,
        )
        .debug_selector(|| "project-terminal-sidebar".into())
    }
}

/// Both dock positions and project actions use this same PTY view and frame.
pub(crate) fn terminal_panel(
    tabs: impl IntoElement,
    theme: ThemePreset,
    bottom: bool,
    width: f32,
    height: f32,
    resize_handle: Option<gpui::Stateful<gpui::Div>>,
    open: bool,
) -> gpui::Div {
    use gpui::AnimationExt as _;
    let p = theme.palette();
    let has_resize = resize_handle.is_some();
    let islands = theme.uses_floating_islands();
    let (outer_resize, inner_resize) = if islands && bottom {
        (resize_handle, None)
    } else {
        (None, resize_handle)
    };
    let panel_card = div()
        .min_h_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .when(islands, |el| {
            gpui_glint::components::ThemeSurfaceExt::island_surface(
                el,
                theme,
                gpui_glint::components::IslandSurface::Panel,
            )
        })
        .when(!islands, |el| el.bg(rgb(p.panel)))
        .when(islands && bottom, |view| {
            let card_h = (height - if has_resize { 6. } else { 0. }).max(80.);
            view.w_full().h(px(card_h))
        })
        .when(!islands && bottom, |view| {
            view.w_full()
                .h(px(height))
                .border_color(rgb(p.border))
                .when(!has_resize, |view| view.border_t_1())
        })
        .when(!bottom, |view| {
            view.w(px(width))
                .h_full()
                .when(!islands, |view| view.border_l_1().border_color(rgb(p.border)))
        })
        .children(inner_resize)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(tabs),
        )
        .when(islands, |el| {
            el.child(gpui_glint::components::island_corners(theme))
        });
    let panel = if islands && bottom {
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .children(outer_resize)
            .child(panel_card)
    } else {
        panel_card
    };
    let reveal = div()
        .overflow_hidden()
        .flex_shrink_0()
        .when(bottom, |view| view.w_full())
        .when(!bottom, |view| view.h_full())
        .child(panel)
        .with_animation(
            if bottom {
                if open {
                    "terminal-panel-enter-bottom"
                } else {
                    "terminal-panel-exit-bottom"
                }
            } else {
                "terminal-panel-enter-side"
            },
            gpui::Animation::new(std::time::Duration::from_millis(200))
                .with_easing(gpui::ease_out_quint()),
            move |view, t| {
                let factor = if bottom && !open { 1. - t } else { t };
                if bottom {
                    view.h(px(height * factor))
                } else {
                    view.w(px(width * factor))
                }
            },
        );
    div()
        .min_h_0()
        .flex_shrink_0()
        .when(bottom, |view| view.w_full())
        .when(!bottom, |view| view.h_full())
        .child(reveal)
}
