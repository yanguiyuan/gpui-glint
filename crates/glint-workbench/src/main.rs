#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(feature = "agent")]
mod api_tools;
mod app_icon;
mod application;
mod background_tasks_ui;
mod boot;
mod cli_open;
#[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "agent"))]
mod desktop_adapter;
#[cfg(feature = "markdown")]
mod md_association;
mod items;
mod modules;
mod destination;
mod navigation;
mod popout;
mod resources;
mod settings_ui;
mod shell;
mod split_view;
mod state;
mod switcher;
mod tab_bar_ui;
mod tool_windows_ui;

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
use destination::Destination;
use navigation::{Action, ModuleKind, Navigation, Route};
use boot::{LaunchMarkdownQueue, WorkbenchHost};
use popout::ShellMode;
use shell::{IndicatorEvent, RouteIndicator, ShellRouteSlot, ShellTasksSlot, build_module_shell};
use std::collections::{HashMap, HashSet};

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
        #[cfg(feature = "markdown")]
        KeyBinding::new(&format!("{slot_mod}-5"), SwitchSlot5, None),
        KeyBinding::new(&format!("{slot_mod}-6"), SwitchSlot6, None),
        KeyBinding::new(&format!("{slot_mod}-7"), SwitchSlot7, None),
        KeyBinding::new(&format!("{slot_mod}-8"), SwitchSlot8, None),
        KeyBinding::new(&format!("{slot_mod}-9"), SwitchSlot9, None),
    ]);
}


/// Compile-time typed shared host services owned by the composition root.
pub(crate) struct HostServices {
    #[cfg(feature = "vault")]
    pub vault: Entity<glint_vault::VaultPage>,
    pub plugin_host: Entity<glint_plugin_host::PluginHost>,
}

pub(crate) struct Workbench {
    #[cfg(feature = "agent")]
    _api_tools_task: gpui::Task<()>,
    services: HostServices,
    views: glint_workbench_core::WindowViews<ModuleKind>,
    platform: items::PlatformHostState,
    #[cfg(feature = "api")]
    api: Entity<glint_api::ApiView>,
    #[cfg(feature = "agent")]
    agent: Entity<glint_agent::AgentWorkspace>,
    #[cfg(feature = "review")]
    review_settings: Option<Entity<glint_review::ReviewSettingsView>>,
    navigation: Entity<Navigation>,
    route_indicator: Entity<RouteIndicator>,
    task_menu_slot: ShellTasksSlot,
    shell_modes: popout::ShellModeMap,
    popouts: HashMap<ModuleKind, popout::PopoutHandle>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    #[allow(dead_code)]
    main_window_handle: Option<gpui_glint::components::wry::raw_window_handle::RawWindowHandle>,
    switcher: Entity<CommandPalette>,
    panes: glint_platform::panes::PaneGroup<Route>,
    split_resizing: Option<(gpui::Pixels, f32)>,
    split_bounds_width: std::rc::Rc<std::cell::Cell<f32>>,
    rail_menu: Option<(Route, gpui::Point<gpui::Pixels>)>,
    secondary_picker: Option<gpui::Point<gpui::Pixels>>,
    light_theme: ThemePreset,
    dark_theme: ThemePreset,
    #[allow(dead_code)]
    toc_style: gpui_glint::components::DocumentTocStyle,
    #[allow(dead_code)]
    content_width: gpui_glint::components::DocumentContentWidth,
    #[allow(dead_code)]
    git_log_open: bool,
    #[allow(dead_code)]
    terminal_open: bool,
    #[allow(dead_code)]
    terminal_running: bool,
    tasks_menu_open: bool,
    customizer_open: bool,
    hidden_nav_ids: HashSet<String>,
    persisted_state: state::WorkbenchStateFile,
    last_plugin_fingerprint: u64,
    #[allow(dead_code)]
    last_provider_fingerprint: u64,
    synced_syntax_plugins: Vec<gpui_glint::syntax::PluginSyntaxSpec>,
    synced_language_servers: Vec<glint_plugin_host::ResolvedLanguageServer>,
    synced_text_transforms: Vec<gpui_glint::text_transform::TextTransformSpec>,
    #[cfg(feature = "api")]
    #[allow(dead_code)]
    synced_web_sidebars: Vec<glint_api::ResolvedWebSidebar>,
    #[cfg(feature = "api")]
    #[allow(dead_code)]
    web_history_sidebars:
        std::collections::HashMap<String, Entity<glint_api::ToolHistorySidebar>>,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    fn from_preloaded(
        preloaded: application::Preloaded,
        saved_state: state::WorkbenchStateFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preloaded_plugins = preloaded.plugins;
        #[cfg(feature = "api")]
        let preloaded_api = preloaded.api;
        #[cfg(feature = "agent")]
        let preloaded_agent = preloaded.agent;
        let hidden_nav_ids: HashSet<String> = saved_state
            .hidden_nav_ids
            .iter()
            .filter(|id| navigation::is_toggleable_nav_id(id))
            .cloned()
            .collect();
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

        #[cfg(feature = "vault")]
        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(glint_vault::default_path(), cx)
        });
        #[cfg(all(feature = "vault", any(feature = "api", feature = "agent")))]
        let vault_handle = Some(glint_vault::VaultPage::handle(vault.clone()));
        #[cfg(all(not(feature = "vault"), any(feature = "api", feature = "agent")))]
        let vault_handle: Option<glint_platform::vault::VaultHandle> = None;

        #[cfg(all(feature = "agent", feature = "review"))]
        glint_agent::set_workflow_review_handler(std::sync::Arc::new(|input| {
            Box::pin(glint_review::workflow_runner::run_workflow_review(
                glint_review::workflow_runner::WorkflowReviewRequest {
                    repo_root: input.repo_root,
                    target: input.target,
                    include_ai: input.include_ai,
                    fail_on_error: input.fail_on_error,
                    extra_focus: input.extra_focus,
                    timeout_seconds: input.timeout_seconds,
                    stage_name: input.stage_name,
                    ai_model_label: input.ai_model_label,
                    ai_cache_identity: input.ai_cache_identity,
                    ai_unavailable_reason: input.ai_unavailable_reason,
                    ai_complete: input.ai_complete,
                },
            ))
        }));
        let plugin_host =
            cx.new(|_| glint_plugin_host::PluginHost::from_preloaded(preloaded_plugins));
        #[cfg(feature = "api")]
        let api = {
            let api_shell = make_shell(ModuleKind::Api);
            cx.new(|cx| {
                glint_api::ApiView::hosted_with_preloaded(
                    api_shell,
                    preloaded_api,
                    vault_handle.clone(),
                    Some(plugin_host.clone()),
                    cx,
                )
            })
        };
        #[cfg(feature = "agent")]
        let (tools, api_tools_task, plugin_catalog_subscription) = {
            #[cfg(feature = "api")]
            let api_opt = Some(&api);
            #[cfg(not(feature = "api"))]
            let api_opt: Option<()> = None;
            api_tools::ApiTools::connect(api_opt, &plugin_host, cx)
        };
        #[cfg(feature = "agent")]
        let agent = {
            let agent_shell = make_shell(ModuleKind::Agent);
            cx.new(|cx| {
                let mut agent = glint_agent::AgentWorkspace::hosted_with_preloaded(
                    agent_shell,
                    preloaded_agent,
                    vault_handle.clone(),
                    cx,
                );
                agent.set_host_tools(tools);
                #[cfg(feature = "api")]
                {
                    let source_api = api.clone();
                    agent.set_wps_channel_credential_source(std::rc::Rc::new(move |cx| {
                        source_api.read(cx).wps_channel_credentials(cx)
                    }));
                }
                agent
            })
        };
        #[cfg(feature = "agent")]
        let (initial_light, initial_dark, toc_style, content_width) = {
            let agent = agent.read(cx);
            (
                agent.host_light_theme(),
                agent.host_dark_theme(),
                agent.host_toc_style(),
                agent.host_content_width(),
            )
        };
        #[cfg(not(feature = "agent"))]
        let (initial_light, initial_dark, toc_style, content_width) = (
            ThemePreset::default(),
            ThemePreset::default(),
            gpui_glint::components::DocumentTocStyle::default(),
            gpui_glint::components::DocumentContentWidth::default(),
        );
        let route_indicator = cx.new(|_| RouteIndicator::new());
        route_slot.set(route_indicator.clone());
        let switcher = switcher::create_palette(cx);
        #[cfg(feature = "api")]
        api.update(cx, |api, _| {
            api.set_host_theme_preferences(initial_light, initial_dark);
            api.set_host_background_tasks(true);
        });
        #[cfg(feature = "agent")]
        agent.update(cx, |agent, _| agent.set_host_background_tasks(true));
        let tasks = cx.new(|cx| {
            background_tasks_ui::BackgroundTasksView::new(
                #[cfg(feature = "api")]
                api.clone(),
                #[cfg(feature = "agent")]
                agent.clone(),
                cx,
            )
        });
        task_menu.set(tasks.clone());
        let initial_plugin_fp = plugin_host.read(cx).plugin_sync_fingerprint();
        #[allow(unused_mut)]
        let mut subscriptions = vec![
            cx.subscribe_in(&tasks, window, Self::handle_background_tasks_event),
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
                        let ctx = glint_platform::command::CommandContext {
                            active_scope: glint_platform::command::CommandScope::Window,
                            caller: glint_platform::command::CommandCaller::User,
                            workspace: Some(
                                this.platform.workspace_session.epoch().workspace.clone(),
                            ),
                        };
                        match switcher::authorize_command(id.as_ref(), &ctx) {
                            glint_platform::command::CommandDecision::Allowed(&cmd)
                            | glint_platform::command::CommandDecision::NeedsConfirmation {
                                action: &cmd,
                                ..
                            } => {
                                this.run_switcher_command(cmd, window, cx);
                            }
                            glint_platform::command::CommandDecision::Denied(reason) => {
                                tracing::warn!(command = %id, reason = %reason, "command denied");
                            }
                            glint_platform::command::CommandDecision::NotFound => {}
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
                &navigation,
                window,
                |this, _, action: &Action, window, cx| {
                    this.dispatch(*action, window, cx);
                },
            ),
            cx.observe(&plugin_host, |this, _, cx| {
                let fp = this.services.plugin_host.read(cx).plugin_sync_fingerprint();
                if fp != this.last_plugin_fingerprint {
                    this.last_plugin_fingerprint = fp;
                    this.sync_disabled_plugins(cx);
                    this.sync_language_plugins(cx);
                    #[cfg(feature = "req")]
                    if let Some(req) = this.views.get::<glint_req::ReqWorkspace>(ModuleKind::Requirements) {
                        let host_ref = this.services.plugin_host.read(cx);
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
                    #[cfg(feature = "apps")]
                    if let Some(apps) = this.views.get::<glint_app::Applications>(ModuleKind::Apps) {
                        let tools = this.services.plugin_host.read(cx).managed_app_plugins();
                        apps.update(cx, |page, cx| page.sync_plugins(tools, cx));
                    }
                }
            }),
        ];
        #[cfg(feature = "agent")]
        subscriptions.push(plugin_catalog_subscription);
        #[cfg(feature = "vault")]
        subscriptions.push(cx.subscribe_in(
            &vault,
            window,
            |this, _, _: &glint_vault::VaultEvent, window, cx| {
                #[cfg(feature = "api")]
                let target = Route::Api(glint_api::Page::Vault);
                #[cfg(not(feature = "api"))]
                let target = Route::Vault;
                this.dispatch(Action::Navigate(target), window, cx);
            },
        ));
        #[cfg(feature = "api")]
        subscriptions.push(cx.observe(&api, |this, _, cx| {
            let workspace = this.api.read(cx).active_workspace_id();
            if workspace != this.platform.workspace_session.epoch().workspace.as_str()
                && let Ok(target) = workspace.parse()
                && matches!(this.platform.switch_workspace(target, |_| Ok(()), cx),
                    glint_platform::workspace::SwitchOutcome::Switched { .. })
            {
                this.platform.history = destination::NavigationHistory::new(this.panes.primary);
                this.sync_navigation(cx);
                this.sync_web_occlusion(cx);
                cx.notify();
            }
            let route = {
                let api_ref = this.api.read(cx);
                if matches!(this.panes.primary, Route::Api(_)) {
                    Route::Api(api_ref.page())
                } else {
                    this.panes.primary
                }
            };
            if route != this.panes.primary {
                this.sync_route_and_persist(route, false, cx);
                this.sync_navigation(cx);
                cx.notify();
            }
        }));
        #[cfg(feature = "agent")]
        subscriptions.push(cx.observe(&agent, |this, _, cx| {
            let route = if matches!(this.panes.primary, Route::Agent(_)) {
                Route::Agent(this.agent.read(cx).page())
            } else {
                this.panes.primary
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
                #[cfg(feature = "review")]
                this.sync_review_model_options(cx);
            }
            #[cfg(feature = "apps")]
            if let Some(apps) = this.views.get::<glint_app::Applications>(ModuleKind::Apps) {
                apps.update(cx, |page, cx| page.set_workspace_root(active_project, cx));
            }
            #[cfg(not(feature = "apps"))]
            let _ = active_project;
            if light_theme != this.light_theme || dark_theme != this.dark_theme {
                this.light_theme = light_theme;
                this.dark_theme = dark_theme;
                #[cfg(feature = "api")]
                this.api.update(cx, |api, _| {
                    api.set_host_theme_preferences(light_theme, dark_theme);
                });
            }
            if route != this.panes.primary
                || toc_style != this.toc_style
                || content_width != this.content_width
                || git_log_open != this.git_log_open
                || terminal_open != this.terminal_open
                || terminal_running != this.terminal_running
            {
                this.sync_route_and_persist(route, false, cx);
                this.git_log_open = git_log_open;
                this.terminal_open = terminal_open;
                this.terminal_running = terminal_running;
                if toc_style != this.toc_style {
                    this.toc_style = toc_style;
                    #[cfg(feature = "markdown")]
                    if let Some(markdown) = this.views.get::<application::markdown::MarkdownWorkspace>(ModuleKind::Markdown) {
                        markdown.update(cx, |md, cx| md.set_host_toc_style(toc_style, cx));
                    }
                }
                if content_width != this.content_width {
                    this.content_width = content_width;
                    #[cfg(feature = "markdown")]
                    if let Some(markdown) = this.views.get::<application::markdown::MarkdownWorkspace>(ModuleKind::Markdown) {
                        markdown
                            .update(cx, |md, cx| md.set_host_content_width(content_width, cx));
                    }
                }
                this.sync_navigation(cx);
                cx.notify();
            }
        }));
        let owner = cx.entity().downgrade();
        let services = application::Services {
            #[cfg(feature = "api")]
            api: api.clone(),
            #[cfg(feature = "agent")]
            agent: agent.clone(),
            #[cfg(all(feature = "vault", not(feature = "api")))]
            vault: vault.clone(),
            plugins: plugin_host.clone(),
            navigate: std::rc::Rc::new(move |route, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.dispatch(Action::Navigate(route), window, cx);
                });
            }),
        };
        let views = glint_workbench_core::WindowViews::new(application::MODULES.iter().map(|module| {
            let kind = module.home.module();
            (kind, (module.mount)(&services, make_shell(kind)))
        })).expect("unique module registrations");
        static WINDOWS: glint_platform::workspace::IdGenerator =
            glint_platform::workspace::IdGenerator::new(0);
        let mut platform = items::PlatformHostState::new(WINDOWS.next_window());
        #[cfg(feature = "api")]
        {
            let owner = cx.entity().downgrade();
            api.update(cx, |api, cx| {
                if let Ok(target) = api.active_workspace_id().parse() {
                    platform.switch_workspace(target, |_| Ok(()), cx);
                }
                api.set_workspace_guard(move |cx| {
                    if let Some(host) = owner.upgrade() {
                        host.read(cx).platform.check_workspace_switch(cx)?;
                    }
                    Ok(())
                });
            });
        }
        tool_windows_ui::register_builtin_tool_windows(
            &mut platform.docks,
            cx.entity().downgrade(),
            #[cfg(feature = "api")]
            api.clone(),
            #[cfg(feature = "agent")]
            agent.clone(),
            cx,
        );
        let mut workbench = Self {
            views,
            platform,
            services: HostServices {
                #[cfg(feature = "vault")]
                vault,
                plugin_host,
            },
            #[cfg(feature = "agent")]
            _api_tools_task: api_tools_task,
            #[cfg(feature = "api")]
            api,
            #[cfg(feature = "agent")]
            agent,
            #[cfg(feature = "review")]
            review_settings: None,
            navigation,
            route_indicator,
            task_menu_slot: task_menu,
            shell_modes,
            popouts: HashMap::new(),
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            main_window_handle,
            switcher,
            panes: glint_platform::panes::PaneGroup::new(
                navigation::default_home_route(),
                saved_state.split_ratio,
            ),
            split_resizing: None,
            split_bounds_width: std::rc::Rc::new(std::cell::Cell::new(1200.0)),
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
            #[cfg(feature = "api")]
            synced_web_sidebars: Vec::new(),
            #[cfg(feature = "api")]
            web_history_sidebars: std::collections::HashMap::new(),
            _subscriptions: subscriptions,
        };
        workbench.sync_shell_modes(cx);
        workbench.sync_navigation(cx);
        workbench.sync_language_plugins(cx);
        workbench.sync_editor_actions(cx);
        #[cfg(feature = "agent")]
        workbench.install_editor_action_handler(cx);
        workbench
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        let content = self.render_destination(theme, cx);

        let switcher_overlay = self
            .switcher
            .read(cx)
            .is_open()
            .then(|| self.switcher.update(cx, |p, cx| p.overlay(cx)))
            .flatten();

        let customizer_overlay = self
            .customizer_open
            .then(|| switcher::render_rail_customizer(&self.hidden_nav_ids, theme, cx));

        let close_confirm_overlay = self
            .platform
            .pending_close
            .as_ref()
            .map(|prompt| tab_bar_ui::render_close_confirm_modal(prompt, theme, cx));

        let rail_menu_overlay = self.rail_menu.map(|(route, position)| {
            let is_popped = self.popouts.contains_key(&route.module());
            switcher::render_rail_context_menu(route, position, is_popped, theme, cx)
        });

        let secondary_picker_overlay = self.secondary_picker.zip(self.panes.secondary).map(
            |(position, current_sec)| {
                switcher::render_secondary_picker_menu(
                    self.panes.primary,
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
                if this.platform.split_drag.is_some() {
                    if event.dragging() {
                        if this.platform.update_split_drag(
                            f32::from(event.position.x),
                            f32::from(event.position.y),
                        ) {
                            cx.notify();
                        }
                    } else {
                        this.platform.split_drag = None;
                    }
                    cx.stop_propagation();
                } else if let Some((start_x, start_ratio)) = this.split_resizing {
                    if event.dragging() {
                        let w = this.split_bounds_width.get().max(400.0);
                        let delta = f32::from(event.position.x - start_x) / w;
                        this.panes.resize(start_ratio + delta);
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
                cx.listener(|this, _, _, cx| {
                    if this.platform.split_drag.take().is_some() {
                        cx.notify();
                    }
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
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this.platform.pending_close.is_some() {
                        tab_bar_ui::confirm_close_tab(
                            this,
                            glint_platform::item::CloseAction::Cancel,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    } else if this.secondary_picker.is_some() {
                        this.close_secondary_picker(cx);
                        cx.stop_propagation();
                    } else if this.rail_menu.is_some() {
                        this.close_rail_menu(cx);
                        cx.stop_propagation();
                    } else if this.customizer_open {
                        this.set_customizer_open(false, cx);
                        cx.stop_propagation();
                    }
                } else if event.keystroke.key == "enter"
                    && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                    && this.platform.pending_close.is_none()
                    && this.secondary_picker.is_none()
                    && this.rail_menu.is_none()
                    && !this.customizer_open
                    && !this.switcher.read(cx).is_open()
                    && this.platform.history.in_workspace()
                    && this.platform.dispatch_primary_action(window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .child(content)
            .children(switcher_overlay)
            .children(customizer_overlay)
            .children(rail_menu_overlay)
            .children(secondary_picker_overlay)
            .children(close_confirm_overlay)
    }
}


fn main() {
    application::run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_shortcuts_map_to_expected_routes() {
        #[cfg(feature = "agent")]
        assert_eq!(
            navigation::route_for_slot(1),
            Some(Route::Agent(glint_agent::Page::Chat))
        );
        #[cfg(feature = "agent")]
        assert_eq!(
            navigation::route_for_slot(2),
            Some(Route::Agent(glint_agent::Page::Projects))
        );
        #[cfg(feature = "api")]
        assert_eq!(
            navigation::route_for_slot(3),
            Some(Route::Api(glint_api::Page::Requests))
        );
        #[cfg(feature = "db")]
        assert_eq!(navigation::route_for_slot(4), Some(Route::Db));
        #[cfg(feature = "markdown")]
        assert_eq!(navigation::route_for_slot(5), Some(Route::Markdown));
        #[cfg(feature = "req")]
        assert_eq!(navigation::route_for_slot(6), Some(Route::Requirements));
        #[cfg(feature = "web")]
        assert_eq!(navigation::route_for_slot(7), Some(Route::Web));
        #[cfg(feature = "api")]
        assert_eq!(
            navigation::route_for_slot(8),
            Some(Route::Api(glint_api::Page::Vault))
        );
        #[cfg(all(feature = "vault", not(feature = "api")))]
        assert_eq!(navigation::route_for_slot(8), Some(Route::Vault));
        assert_eq!(navigation::route_for_slot(9), Some(Route::Plugins));
    }

    #[gpui::test]
    fn bind_workbench_keys_registers_without_panic(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workbench_keys);
    }

    #[cfg(all(feature = "agent", feature = "api", feature = "db"))]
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
