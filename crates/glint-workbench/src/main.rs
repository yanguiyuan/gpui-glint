#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod api_tools;
mod app_icon;
mod background_tasks;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod desktop_adapter;
mod navigation;

use gpui::{
    App, AppContext, Bounds, Context, Entity, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, point, prelude::*, px, size,
};
use gpui_glint::{
    components::{AppLayout, GlintAssets, ShellRenderer},
    theme::ThemePreset,
};
use navigation::{Action, Navigation, Route};

struct Workbench {
    vault: Entity<glint_vault::VaultPage>,
    _api_tools_task: gpui::Task<()>,
    api: Entity<glint_api::Workbench>,
    agent: Entity<glint_agent::AgentWorkspace>,
    db: Entity<glint_db::DbWorkspace>,
    markdown: Entity<glint_mdeditor::MarkdownWorkspace>,
    navigation: Entity<Navigation>,
    route: Route,
    theme: ThemePreset,
    toc_style: gpui_glint::components::DocumentTocStyle,
    terminal_open: bool,
    terminal_running: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let navigation = cx.new(|_| Navigation::default());
        let rail = navigation.clone();
        let task_menu = std::rc::Rc::new(std::cell::RefCell::new(
            None::<Entity<background_tasks::Tasks>>,
        ));
        let shell_tasks = task_menu.clone();
        let shell: ShellRenderer = std::rc::Rc::new(move |mut slots| {
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap_3()
                .pl(px(if cfg!(target_os = "macos") { 80. } else { 16. }))
                .text_size(px(12.))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Glint Workbench"),
                )
                .child(div().flex_1().min_w_0().h_full().child(slots.topbar))
                .when_some(shell_tasks.borrow().clone(), |bar, tasks| {
                    bar.child(div().flex_shrink_0().pr_3().child(tasks))
                })
                .into_any_element();
            AppLayout::from_slots(slots)
                .navigation_rail(rail.clone())
                .navigation_rail_width(46.)
                .into_any_element()
        });
        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(glint_vault::default_path(), ThemePreset::Moonstone, cx)
        });
        let api = cx.new(|cx| {
            glint_api::Workbench::hosted_with_vault(shell.clone(), Some(vault.clone()), cx)
        });
        let db = cx.new(|cx| glint_db::DbWorkspace::hosted(shell.clone(), cx));
        let markdown = cx.new(|cx| {
            let mut markdown = glint_mdeditor::MarkdownWorkspace::hosted(shell.clone(), cx);
            markdown.set_host_theme(ThemePreset::Moonstone, cx);
            markdown
        });
        let (tools, api_tools_task, plugin_catalog_subscription) =
            api_tools::ApiTools::connect(&api, &db, cx);
        let agent = cx.new(|cx| {
            let mut agent = glint_agent::AgentWorkspace::hosted_with_vault(
                shell.clone(),
                Some(vault.clone()),
                cx,
            );
            agent.set_host_tools(tools);
            let source_api = api.clone();
            agent.set_wps_channel_credential_source(std::rc::Rc::new(move |cx| {
                source_api.read(cx).wps_channel_credentials(cx)
            }));
            agent
        });
        api.update(cx, |api, cx| {
            api.set_host_theme(ThemePreset::Moonstone, cx);
            api.set_host_background_tasks(true);
        });
        agent.update(cx, |agent, _| agent.set_host_background_tasks(true));
        let toc_style = agent.read(cx).host_toc_style();
        markdown.update(cx, |markdown, cx| {
            markdown.set_host_toc_style(toc_style, cx);
        });
        let workbench = cx.entity().downgrade();
        let agent_handle = agent.clone();
        markdown.update(cx, |markdown, _| {
            markdown.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
                let _ = workbench.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                        window,
                        cx,
                    );
                });
                agent_handle.update(cx, |agent, cx| {
                    agent.attach_document_context(&title, &content, window, cx);
                });
            }));
        });
        let task_owner = cx.entity().downgrade();
        *task_menu.borrow_mut() =
            Some(cx.new(|cx| {
                background_tasks::Tasks::new(api.clone(), agent.clone(), task_owner, cx)
            }));
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            let api_owner = api.downgrade();
            let panel = cx.new(|cx| {
                desktop_adapter::Panel::new(
                    agent.clone(),
                    (
                        include_bytes!("../adapters/dsh-pet/adapter.json"),
                        include_bytes!("../adapters/dsh-pet/bootstrap.cjs"),
                    ),
                    move |open, cx| {
                        let _ =
                            api_owner.update(cx, |api, cx| api.set_host_plugin_detail(open, cx));
                    },
                    cx,
                )
            });
            api.update(cx, |api, _| api.set_host_plugin_panel(panel.into()));
        }
        let subscriptions = vec![
            plugin_catalog_subscription,
            cx.subscribe_in(
                &vault,
                window,
                |this, _, _: &glint_vault::VaultEvent, window, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Api(glint_api::Page::Vault)),
                        window,
                        cx,
                    );
                },
            ),
            cx.subscribe_in(
                &navigation,
                window,
                |this, _, action: &Action, window, cx| {
                    this.dispatch(*action, window, cx);
                },
            ),
            cx.observe(&api, |this, _, cx| {
                let route = if matches!(this.route, Route::Api(_)) {
                    Route::Api(this.api.read(cx).page())
                } else {
                    this.route
                };
                let theme = this.api.read(cx).host_theme();
                if route != this.route || theme != this.theme {
                    this.route = route;
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
            cx.observe(&agent, |this, _, cx| {
                let route = if matches!(this.route, Route::Agent(_)) {
                    Route::Agent(this.agent.read(cx).page())
                } else {
                    this.route
                };
                let theme = this.agent.read(cx).host_theme();
                let toc_style = this.agent.read(cx).host_toc_style();
                let terminal_open = this.agent.read(cx).project_terminal_open();
                let terminal_running = this.agent.read(cx).project_terminal_running(cx);
                if route != this.route
                    || theme != this.theme
                    || toc_style != this.toc_style
                    || terminal_open != this.terminal_open
                    || terminal_running != this.terminal_running
                {
                    this.route = route;
                    this.terminal_open = terminal_open;
                    this.terminal_running = terminal_running;
                    if toc_style != this.toc_style {
                        this.toc_style = toc_style;
                        this.markdown
                            .update(cx, |md, cx| md.set_host_toc_style(toc_style, cx));
                    }
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
            cx.observe(&db, |this, _, cx| {
                let theme = this.db.read(cx).host_theme();
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
            cx.observe(&markdown, |this, _, cx| {
                let theme = this.markdown.read(cx).host_theme();
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
        ];
        Self {
            vault,
            _api_tools_task: api_tools_task,
            api,
            agent,
            db,
            markdown,
            navigation,
            route: Route::Agent(glint_agent::Page::Chat),
            theme: ThemePreset::Moonstone,
            toc_style,
            terminal_open: false,
            terminal_running: false,
            _subscriptions: subscriptions,
        }
    }

    fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Navigate(Route::Api(page)) => {
                self.route = Route::Api(page);
                self.api
                    .update(cx, |api, cx| api.navigate(page, window, cx));
            }
            Action::Navigate(Route::Agent(page)) => {
                if matches!(self.route, Route::Api(_)) {
                    self.api.update(cx, |api, cx| api.deactivate(window, cx));
                }
                self.route = Route::Agent(page);
                self.agent
                    .update(cx, |agent, cx| agent.navigate(page, window, cx));
            }
            Action::Navigate(Route::Db) => {
                if matches!(self.route, Route::Api(_)) {
                    self.api.update(cx, |api, cx| api.deactivate(window, cx));
                }
                self.route = Route::Db;
            }
            Action::Navigate(Route::Markdown) => {
                if matches!(self.route, Route::Api(_)) {
                    self.api.update(cx, |api, cx| api.deactivate(window, cx));
                }
                self.route = Route::Markdown;
                let focus = self.markdown.read(cx).focus.clone();
                window.focus(&focus, cx);
            }
            Action::NewSession => {
                self.dispatch(
                    Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                    window,
                    cx,
                );
                self.agent
                    .update(cx, |agent, cx| agent.create_session(window, cx));
            }
            Action::ToggleTerminal => {
                if !matches!(
                    self.route,
                    Route::Agent(glint_agent::Page::Chat | glint_agent::Page::Projects)
                ) {
                    if matches!(self.route, Route::Api(_)) {
                        self.api.update(cx, |api, cx| api.deactivate(window, cx));
                    }
                    self.route = Route::Agent(glint_agent::Page::Chat);
                    self.agent.update(cx, |agent, cx| {
                        agent.navigate(glint_agent::Page::Chat, window, cx)
                    });
                }
                self.agent
                    .update(cx, |agent, cx| agent.toggle_project_terminal(window, cx));
            }
            Action::ToggleTheme => {
                self.theme = if self.theme.is_dark() {
                    ThemePreset::Moonstone
                } else {
                    ThemePreset::DarkObsidian
                };
                self.api
                    .update(cx, |api, cx| api.set_host_theme(self.theme, cx));
                self.agent
                    .update(cx, |agent, cx| agent.set_host_theme(self.theme, cx));
                self.db
                    .update(cx, |db, cx| db.set_host_theme(self.theme, cx));
                self.markdown
                    .update(cx, |md, cx| md.set_host_theme(self.theme, cx));
            }
        }
        self.sync_navigation(cx);
        cx.notify();
    }

    fn sync_navigation(&self, cx: &mut Context<Self>) {
        self.vault.update(cx, |vault, cx| {
            vault.set_host_state(
                matches!(
                    self.route,
                    Route::Api(glint_api::Page::Vault) | Route::Agent(glint_agent::Page::Vault)
                ),
                self.theme,
                cx,
            );
        });
        let terminal_open = self.agent.read(cx).project_terminal_open();
        let terminal_running = self.agent.read(cx).project_terminal_running(cx);
        self.navigation.update(cx, |navigation, cx| {
            navigation.set_state(self.route, self.theme, cx);
            navigation.set_terminal_state(terminal_open, terminal_running, cx);
        });
    }

    fn sync_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        self.api.update(cx, |api, cx| {
            if api.host_theme() != theme {
                api.set_host_theme(theme, cx);
            }
        });
        self.agent.update(cx, |agent, cx| {
            if agent.host_theme() != theme {
                agent.set_host_theme(theme, cx);
            }
        });
        self.db.update(cx, |db, cx| {
            if db.host_theme() != theme {
                db.set_host_theme(theme, cx);
            }
        });
        self.markdown.update(cx, |md, cx| {
            if md.host_theme() != theme {
                md.set_host_theme(theme, cx);
            }
        });
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(match self.route {
                Route::Agent(_) => self.agent.clone().into_any_element(),
                Route::Api(_) => self.api.clone().into_any_element(),
                Route::Db => self.db.clone().into_any_element(),
                Route::Markdown => self.markdown.clone().into_any_element(),
            })
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--glint-code-mode-worker") {
        glint_agent::run_code_mode_worker();
        return;
    }
    if glint_api::handle_background_command() {
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("Glint Workbench {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let _instance = match glint_api::workbench_guard() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            eprintln!("API 工作区已由 Glint API 或 Glint Workbench 打开。");
            return;
        }
        Err(error) => {
            eprintln!("无法锁定工作区：{error}");
            std::process::exit(1);
        }
    };
    let app = gpui_platform::application().with_assets(GlintAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(glint_agent::macos_desktop::reopen);
    app.run(|cx: &mut App| {
            app_icon::install();
            gpui_glint::desktop::install_appearance_preferences(cx);
            glint_api::initialize(cx);
            glint_agent::initialize(cx);
            glint_mdeditor::bind_workspace_keys(cx);
            #[cfg(not(target_os = "macos"))]
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            #[cfg(target_os = "macos")]
            glint_agent::macos_desktop::install(
                cx, "Glint Workbench", open_workbench_window,
                |app, window, cx| {
                    app.dispatch(Action::Navigate(Route::Agent(glint_agent::Page::Chat)), window, cx);
                    app.agent.clone()
                },
                |app, cx| {
                    app.api.update(cx, |api, cx| api.flush(cx));
                    app.markdown.update(cx, |markdown, cx| markdown.flush(cx))
                },
            );
            #[cfg(not(target_os = "macos"))]
            open_workbench_window(cx);
            cx.activate(true);
        });
}

fn open_workbench_window(cx: &mut App) -> gpui::WindowHandle<Workbench> {
    let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1100.), px(700.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Glint Workbench".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| {
            let app = cx.new(|cx| Workbench::new(window, cx));
            let api = app.read(cx).api.downgrade();
            let markdown = app.read(cx).markdown.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = api.update(cx, |api, cx| api.flush(cx));
                markdown
                    .update(cx, |md, cx| md.flush(cx))
                    .unwrap_or(true)
            });
            app.update(cx, |app, cx| {
                app.dispatch(
                    Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                    window,
                    cx,
                );
            });
            app
        },
    )
    .expect("无法打开 Glint Workbench 窗口")
}
