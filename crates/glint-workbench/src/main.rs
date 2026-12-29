#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod api_tools;
mod app_icon;
mod background_tasks;
mod boot;
mod cli_open;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod desktop_adapter;
mod md_association;
mod modules;
mod navigation;
mod popout;
mod settings_ui;
mod shell;
mod split_view;
mod state;
mod switcher;

use gpui::{
    AnyElement, AnyView, App, AppContext, ClipboardItem, Context, Entity, EventEmitter,
    KeyBinding, MouseButton, MouseMoveEvent, Subscription, TitlebarOptions, Window,
    WindowOptions, actions, div, point, prelude::*, px, rgb, size,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, CommandPalette, CommandPaletteEvent,
        GlintAssets, Icon, IconButton, ResizableDivider, ShellRenderer, Skeleton,
    },
    theme::ThemePreset,
};
use navigation::{Action, ModuleKind, Navigation, Route};
use boot::{LaunchMarkdownQueue, WorkbenchHost};
use popout::ShellMode;
use shell::{IndicatorEvent, RouteIndicator, ShellRouteSlot, ShellTasksSlot, build_module_shell};
use std::collections::{HashMap, HashSet};

const MIN_SPLIT_RATIO: f32 = 0.28;
const MAX_SPLIT_RATIO: f32 = 0.72;
const DEFAULT_SPLIT_RATIO: f32 = 0.52;

actions!(
    glint_workbench,
    [
        OpenSwitcher,
        NavBack,
        NavForward,
        ToggleSplit,
        SwapSplitPanes,
        SwitchSlot1,
        SwitchSlot2,
        SwitchSlot3,
        SwitchSlot4,
        SwitchSlot5,
        SwitchSlot6,
        SwitchSlot7,
        SwitchSlot8,
        SwitchSlot9,
    ]
);

fn bind_workbench_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-shift-p", OpenSwitcher, None),
        KeyBinding::new("ctrl-shift-p", OpenSwitcher, None),
        KeyBinding::new("cmd-[", NavBack, None),
        KeyBinding::new("ctrl-[", NavBack, None),
        KeyBinding::new("cmd-]", NavForward, None),
        KeyBinding::new("ctrl-]", NavForward, None),
        KeyBinding::new("cmd-alt-\\", ToggleSplit, None),
        KeyBinding::new("ctrl-alt-\\", ToggleSplit, None),
        KeyBinding::new("cmd-alt-shift-\\", SwapSplitPanes, None),
        KeyBinding::new("ctrl-alt-shift-\\", SwapSplitPanes, None),
    ]);
    let slot_mod = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{slot_mod}-1"), SwitchSlot1, None),
        KeyBinding::new(&format!("{slot_mod}-2"), SwitchSlot2, None),
        KeyBinding::new(&format!("{slot_mod}-3"), SwitchSlot3, None),
        KeyBinding::new(&format!("{slot_mod}-4"), SwitchSlot4, None),
        KeyBinding::new(&format!("{slot_mod}-5"), SwitchSlot5, None),
        KeyBinding::new(&format!("{slot_mod}-6"), SwitchSlot6, None),
        KeyBinding::new(&format!("{slot_mod}-7"), SwitchSlot7, None),
        KeyBinding::new(&format!("{slot_mod}-8"), SwitchSlot8, None),
        KeyBinding::new(&format!("{slot_mod}-9"), SwitchSlot9, None),
    ]);
}


pub(crate) struct Workbench {
    vault: Entity<glint_vault::VaultPage>,
    _api_tools_task: gpui::Task<()>,
    plugin_host: Entity<glint_plugin_host::PluginHost>,
    plugins_page: Option<Entity<glint_plugin_host::PluginWorkspace>>,
    api: Entity<glint_api::Workbench>,
    agent: Entity<glint_agent::AgentWorkspace>,
    db: Option<Entity<glint_db::DbWorkspace>>,
    markdown: Option<Entity<glint_mdeditor::MarkdownWorkspace>>,
    req: Option<Entity<glint_req::ReqWorkspace>>,
    review: Option<Entity<glint_review::ReviewWorkspace>>,
    review_settings: Option<Entity<glint_review::ReviewSettingsView>>,
    settings: Option<Entity<settings_ui::SettingsWorkspace>>,
    web: Option<Entity<glint_web::WebWorkspace>>,
    apps: Option<Entity<glint_app::Applications>>,
    navigation: Entity<Navigation>,
    route_indicator: Entity<RouteIndicator>,
    task_menu_slot: ShellTasksSlot,
    shell_modes: popout::ShellModeMap,
    popouts: HashMap<ModuleKind, popout::PopoutHandle>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    main_window_handle: Option<gpui_glint::components::wry::raw_window_handle::RawWindowHandle>,
    switcher: Entity<CommandPalette>,
    route: Route,
    secondary_route: Option<Route>,
    split_ratio: f32,
    split_resizing: Option<(gpui::Pixels, f32)>,
    split_bounds_width: std::rc::Rc<std::cell::Cell<f32>>,
    route_back: Vec<Route>,
    route_forward: Vec<Route>,
    rail_menu: Option<(Route, gpui::Point<gpui::Pixels>)>,
    secondary_picker: Option<gpui::Point<gpui::Pixels>>,
    light_theme: ThemePreset,
    dark_theme: ThemePreset,
    toc_style: gpui_glint::components::DocumentTocStyle,
    content_width: gpui_glint::components::DocumentContentWidth,
    git_log_open: bool,
    terminal_open: bool,
    terminal_running: bool,
    tasks_menu_open: bool,
    customizer_open: bool,
    hidden_nav_ids: HashSet<String>,
    persisted_state: state::WorkbenchStateFile,
    last_plugin_fingerprint: u64,
    last_provider_fingerprint: u64,
    synced_syntax_plugins: Vec<gpui_glint::syntax::PluginSyntaxSpec>,
    synced_language_servers: Vec<glint_plugin_host::ResolvedLanguageServer>,
    synced_text_transforms: Vec<gpui_glint::text_transform::TextTransformSpec>,
    synced_web_sidebars: Vec<glint_api::ResolvedWebSidebar>,
    web_history_sidebars:
        std::collections::HashMap<String, Entity<glint_api::ToolHistorySidebar>>,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    fn from_preloaded(
        preloaded_api: glint_api::PreloadedWorkbench,
        preloaded_agent: glint_agent::PreloadedAgent,
        preloaded_plugins: glint_plugin_host::PreloadedPluginHost,
        saved_state: state::WorkbenchStateFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hidden_nav_ids: HashSet<String> = saved_state
            .hidden_nav_ids
            .iter()
            .filter(|id| navigation::is_toggleable_nav_id(id))
            .cloned()
            .collect();
        let initial_split_ratio = saved_state
            .split_ratio
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_SPLIT_RATIO)
            .clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        let navigation = cx.new(|_| Navigation::default());
        let task_menu = ShellTasksSlot::default();
        let route_slot = ShellRouteSlot::default();
        let shell_modes: popout::ShellModeMap = Default::default();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        let main_window_handle =
            gpui_glint::components::wry::raw_window_handle::HasWindowHandle::window_handle(&*window)
                .ok()
                .map(|h| h.as_raw());
        let wb_weak = cx.entity().downgrade();

        let make_shell = |kind: ModuleKind| {
            build_module_shell(
                kind,
                shell_modes.clone(),
                navigation.clone(),
                route_slot.clone(),
                task_menu.clone(),
                wb_weak.clone(),
            )
        };

        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(glint_vault::default_path(), cx)
        });
        let plugin_host =
            cx.new(|_| glint_plugin_host::PluginHost::from_preloaded(preloaded_plugins));
        let api_shell = make_shell(ModuleKind::Api);
        let api = cx.new(|cx| {
            glint_api::Workbench::hosted_with_preloaded(
                api_shell,
                preloaded_api,
                Some(vault.clone()),
                Some(plugin_host.clone()),
                cx,
            )
        });
        let (tools, api_tools_task, plugin_catalog_subscription) =
            api_tools::ApiTools::connect(&api, &plugin_host, cx);
        let agent_shell = make_shell(ModuleKind::Agent);
        let agent = cx.new(|cx| {
            let mut agent = glint_agent::AgentWorkspace::hosted_with_preloaded(
                agent_shell,
                preloaded_agent,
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
        let (initial_light, initial_dark, toc_style, content_width) = {
            let agent = agent.read(cx);
            (
                agent.host_light_theme(),
                agent.host_dark_theme(),
                agent.host_toc_style(),
                agent.host_content_width(),
            )
        };
        let route_indicator = cx.new(|_| RouteIndicator::new());
        route_slot.set(route_indicator.clone());
        let switcher = switcher::create_palette(cx);
        api.update(cx, |api, _| {
            api.set_host_theme_preferences(initial_light, initial_dark);
            api.set_host_background_tasks(true);
        });
        agent.update(cx, |agent, _| agent.set_host_background_tasks(true));
        let task_owner = cx.entity().downgrade();
        task_menu.set(
            cx.new(|cx| background_tasks::Tasks::new(api.clone(), agent.clone(), task_owner, cx)),
        );
        let initial_plugin_fp = plugin_host.read(cx).plugin_sync_fingerprint();
        let subscriptions = vec![
            plugin_catalog_subscription,
            cx.subscribe_in(
                &route_indicator,
                window,
                |this, _, event: &IndicatorEvent, window, cx| match event {
                    IndicatorEvent::Back => this.navigate_back(window, cx),
                    IndicatorEvent::Forward => this.navigate_forward(window, cx),
                    IndicatorEvent::ToggleSplit => this.toggle_split(window, cx),
                },
            ),
            cx.subscribe_in(
                &switcher,
                window,
                |this, _, event: &CommandPaletteEvent, window, cx| match event {
                    CommandPaletteEvent::Executed(id) => {
                        this.sync_web_occlusion(cx);
                        if let Some(cmd) = switcher::resolve_command(id.as_ref()) {
                            this.run_switcher_command(cmd, window, cx);
                        }
                        cx.notify();
                    }
                    CommandPaletteEvent::Dismissed => {
                        this.sync_web_occlusion(cx);
                        cx.notify();
                    }
                    CommandPaletteEvent::SearchChanged { .. } => {}
                },
            ),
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
            cx.observe(&plugin_host, |this, _, cx| {
                let fp = this.plugin_host.read(cx).plugin_sync_fingerprint();
                if fp != this.last_plugin_fingerprint {
                    this.last_plugin_fingerprint = fp;
                    this.sync_language_plugins(cx);
                    if let Some(req) = &this.req {
                        let host_ref = this.plugin_host.read(cx);
                        let providers = host_ref.requirements_provider_plugins();
                        let enrichers = host_ref.requirements_enricher_plugins();
                        req.update(cx, |req, cx| {
                            req.sync_managed_plugins(providers, cx);
                            req.sync_managed_enrichers(enrichers, cx);
                        });
                    }
                    this.sync_web_tweaks(cx);
                    this.sync_web_sidebars(cx);
                    this.sync_editor_actions(cx);
                    if let Some(apps) = &this.apps {
                        let tools = this.plugin_host.read(cx).managed_app_plugins();
                        apps.update(cx, |page, cx| page.sync_plugins(tools, cx));
                    }
                }
            }),
            cx.observe(&api, |this, _, cx| {
                let route = {
                    let api_ref = this.api.read(cx);
                    if matches!(this.route, Route::Api(_)) {
                        Route::Api(api_ref.page())
                    } else {
                        this.route
                    }
                };
                if route != this.route {
                    this.set_route_and_persist(route, false, cx);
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
                    let (
                        light_theme,
                        dark_theme,
                        toc_style,
                        content_width,
                        git_log_open,
                        terminal_open,
                        terminal_running,
                        active_project,
                        provider_fp,
                    ) = {
                        use std::hash::{Hash, Hasher};
                        let agent = this.agent.read(cx);
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        agent.available_review_models().hash(&mut hasher);
                        agent.provider_ids().hash(&mut hasher);
                        (
                            agent.host_light_theme(),
                            agent.host_dark_theme(),
                            agent.host_toc_style(),
                            agent.host_content_width(),
                            agent.project_git_log_open(cx),
                            agent.project_terminal_open(),
                            agent.project_terminal_running(cx),
                            agent.active_project_path(),
                            hasher.finish(),
                        )
                    };
                    if provider_fp != this.last_provider_fingerprint {
                        this.last_provider_fingerprint = provider_fp;
                        this.sync_review_model_options(cx);
                    }
                    if let Some(apps) = &this.apps {
                        apps.update(cx, |page, cx| page.set_workspace_root(active_project, cx));
                    }
                if light_theme != this.light_theme || dark_theme != this.dark_theme {
                    this.light_theme = light_theme;
                    this.dark_theme = dark_theme;
                    this.api.update(cx, |api, _| {
                        api.set_host_theme_preferences(light_theme, dark_theme);
                    });
                }
                if route != this.route
                    || toc_style != this.toc_style
                    || content_width != this.content_width
                    || git_log_open != this.git_log_open
                    || terminal_open != this.terminal_open
                    || terminal_running != this.terminal_running
                {
                    this.set_route_and_persist(route, false, cx);
                    this.git_log_open = git_log_open;
                    this.terminal_open = terminal_open;
                    this.terminal_running = terminal_running;
                    if toc_style != this.toc_style {
                        this.toc_style = toc_style;
                        if let Some(markdown) = &this.markdown {
                            markdown.update(cx, |md, cx| md.set_host_toc_style(toc_style, cx));
                        }
                    }
                    if content_width != this.content_width {
                        this.content_width = content_width;
                        if let Some(markdown) = &this.markdown {
                            markdown
                                .update(cx, |md, cx| md.set_host_content_width(content_width, cx));
                        }
                    }
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
        ];
        let mut workbench = Self {
            vault,
            _api_tools_task: api_tools_task,
            api,
            agent,
            db: None,
            markdown: None,
            req: None,
            review: None,
            review_settings: None,
            settings: None,
            web: None,
            apps: None,
            plugin_host,
            plugins_page: None,
            navigation,
            route_indicator,
            task_menu_slot: task_menu,
            shell_modes,
            popouts: HashMap::new(),
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            main_window_handle,
            switcher,
            route: Route::Agent(glint_agent::Page::Chat),
            secondary_route: None,
            split_ratio: initial_split_ratio,
            split_resizing: None,
            split_bounds_width: std::rc::Rc::new(std::cell::Cell::new(1200.0)),
            route_back: Vec::new(),
            route_forward: Vec::new(),
            rail_menu: None,
            secondary_picker: None,
            light_theme: initial_light,
            dark_theme: initial_dark,
            toc_style,
            content_width,
            git_log_open: false,
            terminal_open: false,
            terminal_running: false,
            tasks_menu_open: false,
            customizer_open: false,
            hidden_nav_ids,
            persisted_state: saved_state,
            last_plugin_fingerprint: initial_plugin_fp,
            last_provider_fingerprint: 0,
            synced_syntax_plugins: Vec::new(),
            synced_language_servers: Vec::new(),
            synced_text_transforms: Vec::new(),
            synced_web_sidebars: Vec::new(),
            web_history_sidebars: std::collections::HashMap::new(),
            _subscriptions: subscriptions,
        };
        workbench.sync_shell_modes(cx);
        workbench.sync_navigation(cx);
        workbench.sync_language_plugins(cx);
        workbench.sync_editor_actions(cx);
        workbench.install_editor_action_handler(cx);
        workbench
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::AnimationExt as _;
        let content = if let Some(sec_route) = self.secondary_route {
            self.render_split_view(sec_route, cx)
        } else if matches!(self.route, Route::Web) {
            self.render_pane_content(Route::Web, cx)
        } else {
            let route_key = match self.route {
                Route::Agent(_) => 0usize,
                Route::Api(_) => 1,
                Route::Db => 2,
                Route::Markdown => 3,
                Route::Requirements => 4,
                Route::Review => 8,
                Route::Web => 5,
                Route::Apps => 6,
                Route::Plugins => 7,
                Route::Settings => 9,
            };
            div()
                .size_full()
                .child(self.render_pane_content(self.route, cx))
                .with_animation(
                    ("workbench-route-enter", route_key),
                    gpui::Animation::new(std::time::Duration::from_millis(110))
                        .with_easing(gpui::ease_out_quint()),
                    |view, t| view.opacity(0.88 + 0.12 * t),
                )
                .into_any_element()
        };

        let switcher_overlay = self
            .switcher
            .read(cx)
            .is_open()
            .then(|| self.switcher.update(cx, |p, cx| p.overlay(cx)))
            .flatten();

        let theme = self.theme(cx);
        let customizer_overlay = self
            .customizer_open
            .then(|| switcher::render_rail_customizer(&self.hidden_nav_ids, theme, cx));

        let rail_menu_overlay = self.rail_menu.map(|(route, position)| {
            let is_popped = self.popouts.contains_key(&route.module());
            switcher::render_rail_context_menu(route, position, is_popped, theme, cx)
        });

        let secondary_picker_overlay = self.secondary_picker.zip(self.secondary_route).map(
            |(position, current_sec)| {
                switcher::render_secondary_picker_menu(
                    self.route,
                    current_sec,
                    position,
                    theme,
                    cx,
                )
            },
        );

        div()
            .relative()
            .size_full()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_ratio)) = this.split_resizing {
                    if event.dragging() {
                        let w = this.split_bounds_width.get().max(400.0);
                        let delta = f32::from(event.position.x - start_x) / w;
                        this.split_ratio = (start_ratio + delta).clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
                        cx.notify();
                    } else {
                        this.split_resizing = None;
                        this.persist_layout_state();
                    }
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.split_resizing.take().is_some() {
                        this.persist_layout_state();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &OpenSwitcher, window, cx| {
                this.open_switcher(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavBack, window, cx| {
                this.navigate_back(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavForward, window, cx| {
                this.navigate_forward(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSplit, window, cx| {
                this.toggle_split(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwapSplitPanes, window, cx| {
                this.swap_split_panes(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot1, window, cx| {
                this.switch_slot(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot2, window, cx| {
                this.switch_slot(2, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot3, window, cx| {
                this.switch_slot(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot4, window, cx| {
                this.switch_slot(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot5, window, cx| {
                this.switch_slot(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot6, window, cx| {
                this.switch_slot(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot7, window, cx| {
                this.switch_slot(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot8, window, cx| {
                this.switch_slot(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot9, window, cx| {
                this.switch_slot(9, window, cx);
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    if this.secondary_picker.is_some() {
                        this.close_secondary_picker(cx);
                        cx.stop_propagation();
                    } else if this.rail_menu.is_some() {
                        this.close_rail_menu(cx);
                        cx.stop_propagation();
                    } else if this.customizer_open {
                        this.set_customizer_open(false, cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .child(content)
            .children(switcher_overlay)
            .children(customizer_overlay)
            .children(rail_menu_overlay)
            .children(secondary_picker_overlay)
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
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let initial_md_files = match cli_open::parse_cli_args(std::env::args(), &cwd) {
        cli_open::CliAction::Help => {
            cli_open::print_help();
            return;
        }
        cli_open::CliAction::Version => {
            println!("Glint Workbench {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        cli_open::CliAction::RegisterMd => {
            match md_association::register_current_exe(true) {
                Ok(md_association::RegisterOutcome::Registered) => {
                    println!("已将 Glint Workbench 注册为 .md / .markdown 默认打开方式。");
                }
                Ok(md_association::RegisterOutcome::RegisteredNeedsUserChoice) => {
                    println!(
                        "已注册 Glint Workbench 文件关联，已打开 Windows 默认应用设置以便确认 .md 默认程序。"
                    );
                }
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
            return;
        }
        cli_open::CliAction::UnregisterMd => {
            if let Err(err) = md_association::unregister_current_exe() {
                eprintln!("{err}");
                std::process::exit(1);
            }
            println!("已取消 Glint Workbench 的 .md / .markdown 文件关联。");
            return;
        }
        cli_open::CliAction::Launch { markdown_files } => markdown_files,
    };

    #[cfg(all(target_os = "windows", feature = "webview"))]
    if std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none() {
        unsafe {
            std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
        }
    }

    glint_runtime::logging::init("glint-workbench");
    let ipc_endpoint = cli_open::ipc_endpoint_path();
    let _instance = match glint_api::workbench_guard() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            if cli_open::try_forward_to_running(&ipc_endpoint, &initial_md_files) {
                return;
            }
            tracing::warn!("api workspace lock already held by another instance");
            eprintln!("API 工作区已由 Glint API 或 Glint Workbench 打开。");
            return;
        }
        Err(error) => {
            tracing::error!(error = %error, "failed to acquire api workspace lock");
            eprintln!("无法锁定工作区：{error}");
            std::process::exit(1);
        }
    };
    let (_ipc_guard, ipc_tx, ipc_rx) = match cli_open::start_ipc_listener(ipc_endpoint) {
        Ok((guard, tx, rx)) => (Some(guard), Some(tx), Some(rx)),
        Err(error) => {
            tracing::warn!(error = %error, "failed to start single-instance open IPC");
            (None, None, None)
        }
    };
    let app = gpui_platform::application().with_assets(GlintAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(glint_agent::macos_desktop::reopen);
    if let Some(tx) = ipc_tx {
        app.on_open_urls(move |urls| {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
            let paths: Vec<std::path::PathBuf> = urls
                .iter()
                .filter_map(|url| cli_open::normalize_cli_path(url, &cwd))
                .filter(|path| cli_open::is_markdown_path(path))
                .collect();
            if !paths.is_empty() {
                let _ = tx.send_blocking(paths);
            }
        });
    }
    app.run(move |cx: &mut App| {
        app_icon::install();
        cx.set_global(LaunchMarkdownQueue {
            initial: initial_md_files,
            rx: ipc_rx,
        });
        gpui_glint::desktop::install_appearance_preferences(cx);
        glint_api::initialize(cx);
        glint_agent::initialize(cx);
        glint_mdeditor::bind_workspace_keys(cx);
        bind_workbench_keys(cx);
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        glint_agent::macos_desktop::install(
            cx,
            "Glint Workbench",
            open_workbench_window,
            |host, window, cx| host.ensure_ready_agent(window, cx),
            |host, cx| host.flush_before_close(None, cx),
        );
        #[cfg(not(target_os = "macos"))]
        open_workbench_window(cx);
        cx.activate(true);
    });
}

fn open_workbench_window(cx: &mut App) -> gpui::WindowHandle<WorkbenchHost> {
    let initial_theme = glint_agent::peek_active_theme();
    gpui_glint::desktop::set_active_theme(cx, initial_theme);
    let saved_state = state::load();
    let window_bounds = saved_state.resolve_window_bounds(cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(1100.), px(700.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Glint Workbench".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
            }),
            ..Default::default()
        },
        |window, cx| {
            let (initial_md_files, ipc_rx) = if cx.has_global::<LaunchMarkdownQueue>() {
                let queue = cx.global_mut::<LaunchMarkdownQueue>();
                (std::mem::take(&mut queue.initial), queue.rx.clone())
            } else {
                (Vec::new(), None)
            };
            let host = cx.new(|cx| {
                WorkbenchHost::new(initial_theme, initial_md_files, saved_state, window, cx)
            });
            let weak_close = host.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                weak_close
                    .update(cx, |host, cx| host.flush_before_close(Some(window), cx))
                    .unwrap_or(true)
            });
            if let Some(rx) = ipc_rx {
                let weak_host = host.downgrade();
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(paths) = rx.recv().await {
                            let _ = cx.update(|window, cx| {
                                let _ = weak_host.update(cx, |host, cx| {
                                    host.open_markdown_files(paths, window, cx);
                                });
                            });
                        }
                    })
                    .detach();
            }
            host
        },
    )
    .expect("无法打开 Glint Workbench 窗口")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_shortcuts_map_to_expected_routes() {
        assert_eq!(
            navigation::route_for_slot(1),
            Some(Route::Agent(glint_agent::Page::Chat))
        );
        assert_eq!(
            navigation::route_for_slot(2),
            Some(Route::Agent(glint_agent::Page::Projects))
        );
        assert_eq!(
            navigation::route_for_slot(3),
            Some(Route::Api(glint_api::Page::Requests))
        );
        assert_eq!(navigation::route_for_slot(4), Some(Route::Db));
        assert_eq!(navigation::route_for_slot(5), Some(Route::Markdown));
        assert_eq!(navigation::route_for_slot(6), Some(Route::Requirements));
        assert_eq!(navigation::route_for_slot(7), Some(Route::Web));
        assert_eq!(
            navigation::route_for_slot(8),
            Some(Route::Api(glint_api::Page::Vault))
        );
        assert_eq!(navigation::route_for_slot(9), Some(Route::Plugins));
    }

    #[gpui::test]
    fn bind_workbench_keys_registers_without_panic(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workbench_keys);
    }

    #[test]
    fn route_modules_group_subpages_correctly() {
        assert_eq!(
            Route::Agent(glint_agent::Page::Chat).module(),
            Route::Agent(glint_agent::Page::Projects).module()
        );
        assert_eq!(
            Route::Api(glint_api::Page::Requests).module(),
            Route::Api(glint_api::Page::Environments).module()
        );
        assert_ne!(Route::Db.module(), Route::Agent(glint_agent::Page::Projects).module());
    }
}
