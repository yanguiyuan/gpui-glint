use super::*;

impl AgentWorkspace {
    pub(crate) fn terminal_host_context(&self, root: &Path) -> TerminalHostContext {
        TerminalHostContext {
            quick_commands_enabled: true,
            quick_commands: self.quick_commands_for_project(root),
            ai_provider: Some(self.catalog.terminal_current()),
        }
    }

    pub(crate) fn subscribe_terminal(
        &self,
        root: PathBuf,
        terminal: &Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe(terminal, |_, _, _: &StatusChanged, cx| cx.notify())
            .detach();
        let project = root.clone();
        cx.subscribe(terminal, move |this, _, _: &WorkspaceActivity, cx| {
            this.workspace_terminal_activity(&project, cx)
        })
        .detach();
        let project = root.clone();
        cx.subscribe(terminal, move |this, _, event: &OpenFile, cx| {
            this.open_terminal_output(&project, event, cx)
        })
        .detach();
        let project = root;
        cx.subscribe(terminal, move |this, _, event: &SendToChat, cx| {
            this.send_context_to_chat_for(
                Some(&project),
                event.label.clone(),
                event.content.clone(),
                cx,
            );
        })
        .detach();
        cx.subscribe(terminal, |_, _, event: &EditQuickCommand, cx| {
            let root = event.root.clone();
            let prefill = event.prefill.clone();
            let handle = event.window;
            let weak = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = weak.update(cx, |host, cx| {
                        host.edit_project_action_with_command(root, prefill, window, cx);
                    });
                });
            });
        })
        .detach();
    }

    pub(crate) fn running_terminal_tasks(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let roots: std::collections::HashSet<_> = self
            .terminal_ui
            .terminals
            .keys()
            .chain(self.terminal_ui.extra.keys())
            .collect();
        let mut tasks: Vec<_> = roots
            .into_iter()
            .filter_map(|root| {
                self.terminal_tabs(root)
                    .into_iter()
                    .filter(|(_, terminal)| {
                        !self
                            .project_action_terminal(root)
                            .is_some_and(|(_, action)| action == *terminal)
                    })
                    .find(|(_, terminal)| terminal.read(cx).busy())
                    .map(|(_, terminal)| (root.clone(), terminal.read(cx).status()))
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
        use gpui_glint::components::BackgroundTaskState as State;
        let states: Vec<_> = self
            .terminal_ui
            .terminals
            .get(root)
            .into_iter()
            .chain(
                self.terminal_ui
                    .extra
                    .get(root)
                    .into_iter()
                    .flatten()
                    .map(|(_, terminal)| terminal),
            )
            .map(|terminal| terminal.read(cx).background_task_state())
            .collect();
        for state in [
            State::Running,
            State::Failed,
            State::Cancelled,
            State::Completed,
        ] {
            if states.contains(&state) {
                return state;
            }
        }
        self.terminal_ui
            .terminals
            .get(root)
            .or_else(|| self.terminal_ui.finished.get(root))
            .map(|terminal| terminal.read(cx).background_task_state())
            .unwrap_or(gpui_glint::components::BackgroundTaskState::Finished)
    }
    pub(crate) fn restore_completed_terminal(&mut self, root: &std::path::Path) {
        if !self.terminal_ui.terminals.contains_key(root) {
            if let Some(terminal) = self.terminal_ui.finished.remove(root) {
                self.terminal_ui.terminals.insert(root.to_owned(), terminal);
            }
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
            .terminals
            .values()
            .chain(
                self.terminal_ui
                    .extra
                    .values()
                    .flatten()
                    .map(|(_, terminal)| terminal),
            )
            .any(|terminal| terminal.read(cx).busy())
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
        if !self.terminal_ui.terminals.contains_key(&root)
            && self.terminal_ui.extra.get(&root).is_none_or(Vec::is_empty)
        {
            if self.terminal_ui.terminals.len()
                + self.terminal_ui.extra.values().map(Vec::len).sum::<usize>()
                >= 16
            {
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
            let host_context = self.terminal_host_context(&root);
            let terminal = cx.new(|cx| {
                let mut view = TerminalView::new(root.clone(), cx);
                view.sync_host_context(host_context);
                view
            });
            self.subscribe_terminal(root.clone(), &terminal, cx);
            self.terminal_ui.terminals.insert(root.clone(), terminal);
            self.background_tasks(cx);
        }
        if self.page == crate::Page::Projects {
            self.terminal_ui.bottom = true;
        } else {
            self.page = crate::Page::Chat;
        }
        // Expanded project views keep their content above the terminal, even
        // when the user's usual terminal position is the right sidebar.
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
        let tabs = self.terminal_tabs(&root);
        let terminal = self
            .terminal_ui
            .active
            .get(&root)
            .and_then(|id| {
                tabs.iter()
                    .find(|(_, terminal)| terminal.entity_id() == *id)
            })
            .map(|(_, terminal)| terminal)
            .unwrap_or(
                &tabs
                    .first()
                    .expect("an open terminal has at least one tab")
                    .1,
            );
        window.focus(&terminal.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(crate) fn select_terminal_tab(&mut self, root: PathBuf, id: gpui::EntityId) {
        self.terminal_ui.active.insert(root, id);
    }

    pub(super) fn terminal_tabs(&self, root: &Path) -> Vec<(String, Entity<TerminalView>)> {
        let mut tabs = Vec::new();
        if let Some(terminal) = self.terminal_ui.terminals.get(root) {
            tabs.push(("终端 1".into(), terminal.clone()));
        }
        if let Some(extra) = self.terminal_ui.extra.get(root) {
            tabs.extend(
                extra
                    .iter()
                    .map(|(number, terminal)| (format!("终端 {number}"), terminal.clone())),
            );
        }
        tabs.extend(self.project_action_terminal(root));
        tabs
    }

    pub(crate) fn new_terminal_tab(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.terminal_ui.terminals.len()
            + self.terminal_ui.extra.values().map(Vec::len).sum::<usize>();
        if count >= 16 {
            self.git_ui.toasts.update(cx, |toasts, cx| {
                toasts.push(
                    gpui_glint::components::Toast::new(
                        "终端已达到 16 个，请先关闭不再使用的终端。",
                    ),
                    cx,
                );
            });
            return;
        }
        let host_context = self.terminal_host_context(&root);
        let terminal = cx.new(|cx| {
            let mut view = TerminalView::new(root.clone(), cx);
            view.sync_host_context(host_context);
            view
        });
        self.subscribe_terminal(root.clone(), &terminal, cx);
        if self.terminal_ui.terminals.contains_key(&root) {
            self.terminal_ui.next_number = self.terminal_ui.next_number.max(1) + 1;
            self.terminal_ui
                .extra
                .entry(root.clone())
                .or_default()
                .push((self.terminal_ui.next_number, terminal.clone()));
        } else {
            self.terminal_ui
                .terminals
                .insert(root.clone(), terminal.clone());
        }
        self.select_terminal_tab(root, terminal.entity_id());
        window.focus(&terminal.read(cx).focus_handle(cx), cx);
        self.background_tasks(cx);
        cx.notify();
    }

    pub(super) fn close_terminal_tab(
        &mut self,
        root: &Path,
        id: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.terminal_tabs(root);
        let Some(index) = tabs.iter().position(|(_, view)| view.entity_id() == id) else {
            return;
        };
        tabs[index].1.update(cx, |terminal, cx| terminal.stop(cx));
        if self
            .terminal_ui
            .terminals
            .get(root)
            .is_some_and(|terminal| terminal.entity_id() == id)
        {
            if let Some(terminal) = self.terminal_ui.terminals.remove(root) {
                self.terminal_ui.finished.insert(root.to_owned(), terminal);
            }
        } else if self
            .project_action_terminal(root)
            .is_some_and(|(_, terminal)| terminal.entity_id() == id)
        {
            self.close_project_action_terminal(root);
        } else if let Some(extra) = self.terminal_ui.extra.get_mut(root) {
            extra.retain(|(_, terminal)| terminal.entity_id() != id);
        }
        let remaining = self.terminal_tabs(root);
        if remaining.is_empty() {
            self.terminal_ui.active.remove(root);
            self.terminal_ui.open = false;
            self.project_actions.panel = false;
            window.focus(&self.focus, cx);
        } else if self.terminal_ui.active.get(root) == Some(&id) {
            let next = &remaining[index.min(remaining.len() - 1)].1;
            self.select_terminal_tab(root.to_owned(), next.entity_id());
            window.focus(&next.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn tabbed_terminal_panel(
        &self,
        root: Option<PathBuf>,
        action_panel: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let tabs = root
            .as_deref()
            .map(|root| self.terminal_tabs(root))
            .unwrap_or_default();
        let selected = root
            .as_ref()
            .and_then(|root| self.terminal_ui.active.get(root))
            .and_then(|id| {
                tabs.iter()
                    .find(|(_, terminal)| terminal.entity_id() == *id)
            })
            .or_else(|| {
                if action_panel {
                    tabs.last()
                } else {
                    tabs.first()
                }
            });
        let terminal = selected.map(|(_, terminal)| terminal.clone());
        let owner = cx.entity().downgrade();
        let close_owner = owner.clone();
        let add_owner = owner.clone();
        let select_root = root.clone();
        let close_root = root.clone();
        let add_root = root.clone();
        let mut tab_bar =
            gpui_glint::components::ClosableTabs::new(tabs.iter().map(|(label, view)| {
                let view_state = view.read(cx);
                let running = view_state.busy() && !view_state.stop_requested;
                let tab_label = if running {
                    label.clone()
                } else if terminal.as_ref() == Some(view) {
                    format!("{label} · {}", view_state.status())
                } else {
                    label.clone()
                };
                let tab =
                    gpui_glint::components::ClosableTab::new(view.entity_id().as_u64(), tab_label);
                if running {
                    tab.status_dot(0x22c55e)
                } else if view_state.completed_successfully() {
                    tab.icon(Icon::CheckCircle)
                } else {
                    tab.icon(Icon::Shell)
                }
            }))
            .selected(terminal.as_ref().map(|view| view.entity_id().as_u64()))
            .pills(true)
            .theme(self.theme(cx))
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, window, app| {
                let _ = owner.update(app, |this, cx| {
                    if let Some(root) = &select_root {
                        if let Some((_, view)) = this
                            .terminal_tabs(root)
                            .into_iter()
                            .find(|(_, view)| view.entity_id().as_u64() == id)
                        {
                            this.select_terminal_tab(root.clone(), view.entity_id());
                            window.focus(&view.read(cx).focus_handle(cx), cx);
                            cx.notify();
                        }
                    }
                });
            })
            .on_close(move |id, window, app| {
                let _ = close_owner.update(app, |this, cx| {
                    if let Some(root) = &close_root {
                        this.close_terminal_tab(root, id.into(), window, cx);
                    }
                });
            })
            .on_add(move |window, app| {
                let _ = add_owner.update(app, |this, cx| {
                    if let Some(root) = &add_root {
                        this.new_terminal_tab(root.clone(), window, cx);
                    }
                });
            });
        if let Some(view) = &terminal {
            let host_context = self.terminal_host_context(&view.read(cx).root);
            view.update(cx, |terminal, _| terminal.sync_host_context(host_context));
            tab_bar = tab_bar.content(view.entity_id().as_u64(), view.clone());
        }
        let copy_terminal = terminal.clone();
        let controls = div()
            .flex()
            .items_center()
            .gap_2()
            .when(!action_panel, |controls| {
                controls
                    .children(
                        self.repository_select(crate::panel_repositories::Panel::Terminal, cx),
                    )
                    .child(self.project_action_trigger(cx))
            })
            .child(
                IconButton::new(Icon::Copy, "复制输出")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(terminal) = &copy_terminal {
                            terminal.update(cx, |terminal, cx| terminal.copy_output(cx));
                        }
                    })),
            )
            .when(
                !action_panel && self.terminal_ui.bottom && self.page == crate::Page::Projects,
                |controls| {
                    controls.child(
                        gpui_glint::components::Tooltip::new(
                            IconButton::new(Icon::Workflow, "切换到 Git 日志")
                                .plain()
                                .theme(self.theme(cx))
                                .render()
                                .debug_selector(|| "project-terminal-switch-git-log".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.terminal_ui.open = false;
                                    this.terminal_ui.bottom_closing_until = None;
                                    this.terminal_ui.bottom_closing_task = None;
                                    this.project_files.update(cx, |files, cx| {
                                        if !files.is_git_log_bottom_open() {
                                            files.toggle_git_log_bottom(cx);
                                        }
                                    });
                                    cx.notify();
                                })),
                            "切换到 Git 日志",
                        )
                        .theme(self.theme(cx))
                        .render(cx),
                    )
                },
            )
            .when(!action_panel, |controls| {
                controls.child(
                    IconButton::new(
                        if self.terminal_ui.bottom {
                            Icon::Sidebar
                        } else {
                            Icon::ChevronDown
                        },
                        "切换终端位置",
                    )
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "project-terminal-dock".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_terminal_position(if this.terminal_ui.bottom {
                            Position::Right
                        } else {
                            Position::Bottom
                        });
                        cx.notify();
                    })),
                )
            })
            .child(
                IconButton::new(Icon::Close, "隐藏终端（继续运行）")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "project-terminal-hide".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if action_panel {
                            this.project_actions.panel = false;
                        } else {
                            this.terminal_ui.open = false;
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    })),
            );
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
                .h(px(if islands { 6. } else { TERMINAL_DIVIDER_HEIGHT }))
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
            tab_bar.trailing(controls),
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
        .child(tabs)
        .when(islands, |el| el.child(gpui_glint::components::island_corners(theme)));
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
    // Element state starts when the panel first appears or starts closing, so
    // opening slides it in once and closing slides it back down before unmount.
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
