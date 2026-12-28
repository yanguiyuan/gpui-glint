use super::*;

pub(super) struct LaunchMarkdownQueue {
    pub(super) initial: Vec<std::path::PathBuf>,
    pub(super) rx: Option<async_channel::Receiver<Vec<std::path::PathBuf>>>,
}

impl gpui::Global for LaunchMarkdownQueue {}


enum WorkbenchState {
    Loading {
        theme: ThemePreset,
        pending_md_files: Vec<std::path::PathBuf>,
    },
    Failed {
        theme: ThemePreset,
        message: String,
    },
    Ready(Entity<Workbench>),
}

pub(super) struct WorkbenchHost {
    state: WorkbenchState,
    saved_state: state::WorkbenchStateFile,
    _boot_task: Option<gpui::Task<()>>,
}

impl WorkbenchHost {
    fn spawn_boot(window: &mut Window, cx: &mut Context<Self>) -> gpui::Task<()> {
        let api_task = cx
            .background_executor()
            .spawn(async { glint_api::preload_workbench() });
        let agent_task = cx
            .background_executor()
            .spawn(async { glint_agent::preload_workspace() });
        let plugin_task = cx.background_executor().spawn(async {
            glint_plugin_host::preload(
                glint_api::bundled_plugins(),
                std::sync::Arc::new(glint_api::validate_plugin_manifest),
            )
        });
        let weak = cx.entity().downgrade();
        window.spawn(cx, async move |cx| {
            let preloaded_api = api_task.await;
            let preloaded_agent = agent_task.await;
            let preloaded_plugins = plugin_task.await;
            let _ = weak.update_in(cx, |host, window, cx| {
                host.finish_boot(preloaded_api, preloaded_agent, preloaded_plugins, window, cx);
            });
        })
    }

    pub(super) fn new(
        theme: ThemePreset,
        initial_md_files: Vec<std::path::PathBuf>,
        saved_state: state::WorkbenchStateFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let boot_task = Self::spawn_boot(window, cx);
        Self {
            state: WorkbenchState::Loading {
                theme,
                pending_md_files: initial_md_files,
            },
            saved_state,
            _boot_task: Some(boot_task),
        }
    }

    fn retry_boot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = match &self.state {
            WorkbenchState::Failed { theme, .. } => *theme,
            _ => return,
        };
        self.state = WorkbenchState::Loading {
            theme,
            pending_md_files: Vec::new(),
        };
        self._boot_task = Some(Self::spawn_boot(window, cx));
        cx.notify();
    }

    fn finish_boot(
        &mut self,
        preloaded_api: Result<glint_api::PreloadedWorkbench, String>,
        preloaded_agent: glint_agent::PreloadedAgent,
        preloaded_plugins: Result<glint_plugin_host::PreloadedPluginHost, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (theme, pending_md_files) = match &mut self.state {
            WorkbenchState::Loading {
                theme,
                pending_md_files,
            } => (*theme, std::mem::take(pending_md_files)),
            _ => return,
        };
        let preloaded_api = match preloaded_api {
            Ok(api) => api,
            Err(message) => {
                self.state = WorkbenchState::Failed { theme, message };
                cx.notify();
                return;
            }
        };
        let preloaded_plugins = match preloaded_plugins {
            Ok(plugins) => plugins,
            Err(message) => {
                self.state = WorkbenchState::Failed { theme, message };
                cx.notify();
                return;
            }
        };
        let initial_route = self
            .saved_state
            .last_route
            .as_deref()
            .and_then(state::route_from_id)
            .unwrap_or(Route::Agent(glint_agent::Page::Chat));
        let initial_secondary = self
            .saved_state
            .secondary_route
            .as_deref()
            .and_then(state::route_from_id)
            .filter(|sec| sec.module() != initial_route.module());
        let saved_state = self.saved_state.clone();
        let app = cx.new(|cx| {
            Workbench::from_preloaded(
                preloaded_api,
                preloaded_agent,
                preloaded_plugins,
                saved_state,
                window,
                cx,
            )
        });
        app.update(cx, |app, cx| {
            if !pending_md_files.is_empty() {
                app.open_markdown_files(pending_md_files, window, cx);
            } else {
                app.dispatch(Action::Navigate(initial_route), window, cx);
                if let Some(sec) = initial_secondary {
                    app.open_in_split(sec, window, cx);
                }
            }
        });
        self.state = WorkbenchState::Ready(app);
        self._boot_task = None;
        cx.notify();
    }

    pub(super) fn open_markdown_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &mut self.state {
            WorkbenchState::Ready(app) => {
                app.update(cx, |workbench, cx| {
                    workbench.open_markdown_files(paths, window, cx);
                });
            }
            WorkbenchState::Loading {
                pending_md_files, ..
            } => {
                pending_md_files.extend(paths);
                window.activate_window();
                cx.activate(true);
            }
            WorkbenchState::Failed { .. } => {}
        }
    }

    pub(super) fn flush_before_close(&self, window: Option<&Window>, cx: &mut App) -> bool {
        let WorkbenchState::Ready(app) = &self.state else {
            return true;
        };
        app.update(cx, |workbench, cx| {
            if let Some(window) = window {
                workbench.persisted_state.capture_window_bounds(window);
            }
            workbench.persist_layout_state();
            workbench.close_all_popouts(cx);
        });
        let api = app.read(cx).api.clone();
        api.update(cx, |api, cx| api.flush(cx));
        let markdown = app.read(cx).markdown.clone();
        markdown
            .as_ref()
            .is_none_or(|md| md.update(cx, |md, cx| md.flush(cx)))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn ensure_ready_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<glint_agent::AgentWorkspace> {
        if !matches!(self.state, WorkbenchState::Ready(_)) {
            let api = glint_api::preload_workbench();
            let agent = glint_agent::preload_workspace();
            let plugins = glint_plugin_host::preload(
                glint_api::bundled_plugins(),
                std::sync::Arc::new(glint_api::validate_plugin_manifest),
            );
            self.finish_boot(api, agent, plugins, window, cx);
        }
        let WorkbenchState::Ready(app) = &self.state else {
            panic!("Glint Workbench 初始化失败");
        };
        app.update(cx, |workbench, cx| {
            workbench.dispatch(
                Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                window,
                cx,
            );
            workbench.agent.clone()
        })
    }
}

fn render_boot_skeleton(theme: ThemePreset) -> gpui::AnyElement {
    let p = theme.palette();
    let rail = div()
        .w(px(46.))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(12.))
        .gap_3()
        .children((0usize..5).map(|i| {
            Skeleton::new(("boot-rail", i))
                .theme(theme)
                .width(26.)
                .height(26.)
                .rounded(7.)
        }));
    let sidebar = div()
        .w(px(252.))
        .h_full()
        .rounded(px(12.))
        .bg(rgb(p.panel))
        .border_1()
        .border_color(rgb(p.border))
        .p(px(14.))
        .flex()
        .flex_col()
        .gap_4()
        .child(
            Skeleton::new("boot-sidebar-search")
                .theme(theme)
                .height(30.)
                .rounded(8.),
        )
        .child(
            Skeleton::new("boot-sidebar-items")
                .theme(theme)
                .lines(6)
                .height(14.)
                .gap(16.)
                .rounded(6.),
        );
    let main_area = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(px(12.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .p(px(28.))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(720.))
                .w_full()
                .mx_auto()
                .pt(px(24.))
                .child(
                    Skeleton::new("boot-chat-title")
                        .theme(theme)
                        .width(220.)
                        .height(18.)
                        .rounded(6.),
                )
                .child(
                    Skeleton::new("boot-chat-body")
                        .theme(theme)
                        .lines(4)
                        .height(12.)
                        .gap(12.)
                        .rounded(6.),
                ),
        )
        .child(
            div()
                .max_w(px(720.))
                .w_full()
                .mx_auto()
                .h(px(92.))
                .rounded(px(12.))
                .bg(rgb(p.panel))
                .border_1()
                .border_color(rgb(p.border))
                .p(px(14.))
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    Skeleton::new("boot-composer-hint")
                        .theme(theme)
                        .width(180.)
                        .height(11.)
                        .rounded(5.),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Skeleton::new("boot-composer-chip-1")
                                        .theme(theme)
                                        .width(64.)
                                        .height(22.)
                                        .rounded(6.),
                                )
                                .child(
                                    Skeleton::new("boot-composer-chip-2")
                                        .theme(theme)
                                        .width(86.)
                                        .height(22.)
                                        .rounded(6.),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("正在加载工作区…"),
                        ),
                ),
        );
    div()
        .size_full()
        .bg(rgb(p.canvas))
        .text_color(rgb(p.text))
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(40.))
                .w_full()
                .flex()
                .items_center()
                .pl(px(if cfg!(target_os = "macos") { 80. } else { 16. }))
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .window_control_area(gpui::WindowControlArea::Drag)
                .when(!cfg!(target_os = "windows"), |region| {
                    region.on_mouse_down(MouseButton::Left, |event, window, _| {
                        if event.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                })
                .child("Glint Workbench"),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .gap(px(8.))
                .px(px(8.))
                .pb(px(8.))
                .child(rail)
                .child(sidebar)
                .child(main_area),
        )
        .into_any_element()
}

impl Render for WorkbenchHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            WorkbenchState::Loading { theme, .. } => render_boot_skeleton(*theme),
            WorkbenchState::Failed { theme, message } => {
                let p = theme.palette();
                let theme = *theme;
                let error_text = message.clone();
                div()
                    .size_full()
                    .bg(rgb(p.canvas))
                    .text_color(rgb(p.text))
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .child(
                        div()
                            .max_w(px(500.))
                            .w_full()
                            .rounded(px(12.))
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .p(px(20.))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("工作区加载失败"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(error_text.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_2()
                                    .pt(px(4.))
                                    .child(
                                        Button::new("复制错误信息")
                                            .kind(ButtonKind::Gray)
                                            .theme(theme)
                                            .render()
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    error_text.clone(),
                                                ));
                                            }),
                                    )
                                    .child(
                                        Button::new("重试加载")
                                            .kind(ButtonKind::Primary)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.retry_boot(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element()
            }
            WorkbenchState::Ready(app) => app.clone().into_any_element(),
        }
    }
}

