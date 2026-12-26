#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod api_tools;
mod app_icon;
mod background_tasks;
mod cli_open;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod desktop_adapter;
mod md_association;
mod navigation;
mod state;
mod switcher;

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, EventEmitter, KeyBinding, Subscription,
    TitlebarOptions, Window, WindowOptions, actions, div, point, prelude::*, px, rgb, size,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, CommandPalette, CommandPaletteEvent, GlintAssets,
        ShellRenderer, Skeleton,
    },
    theme::ThemePreset,
};
use navigation::{Action, Navigation, Route};
use std::collections::HashSet;

actions!(
    glint_workbench,
    [
        OpenSwitcher,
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

#[derive(Clone, Default)]
struct ShellTasksSlot(std::rc::Rc<std::cell::RefCell<Option<Entity<background_tasks::Tasks>>>>);

impl ShellTasksSlot {
    fn set(&self, tasks: Entity<background_tasks::Tasks>) {
        *self.0.borrow_mut() = Some(tasks);
    }

    fn get(&self) -> Option<Entity<background_tasks::Tasks>> {
        self.0.borrow().clone()
    }
}

#[derive(Clone, Default)]
struct ShellRouteSlot(std::rc::Rc<std::cell::RefCell<Option<Entity<RouteIndicator>>>>);

impl ShellRouteSlot {
    fn set(&self, indicator: Entity<RouteIndicator>) {
        *self.0.borrow_mut() = Some(indicator);
    }

    fn get(&self) -> Option<Entity<RouteIndicator>> {
        self.0.borrow().clone()
    }
}

struct RouteIndicator {
    route: Route,
    theme: ThemePreset,
}

impl EventEmitter<()> for RouteIndicator {}

impl RouteIndicator {
    fn new(route: Route, theme: ThemePreset) -> Self {
        Self { route, theme }
    }

    fn set_state(&mut self, route: Route, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.route != route || self.theme != theme {
            self.route = route;
            self.theme = theme;
            cx.notify();
        }
    }
}

impl Render for RouteIndicator {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entry = navigation::entry_for_route(self.route);
        let p = self.theme.palette();
        div()
            .id("workbench-route-indicator")
            .h(px(22.))
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .bg(rgb(p.surface_subtle))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(p.accent)).text_color(rgb(p.text)))
            .child(entry.icon.render(12.).text_color(rgb(p.text_muted)))
            .child(
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .child(entry.title),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(switcher::switcher_shortcut_hint()),
            )
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(());
            }))
    }
}

struct LaunchMarkdownQueue {
    initial: Vec<std::path::PathBuf>,
    rx: Option<async_channel::Receiver<Vec<std::path::PathBuf>>>,
}

impl gpui::Global for LaunchMarkdownQueue {}

struct Workbench {
    vault: Entity<glint_vault::VaultPage>,
    _api_tools_task: gpui::Task<()>,
    shell: ShellRenderer,
    api: Entity<glint_api::Workbench>,
    agent: Entity<glint_agent::AgentWorkspace>,
    db: Option<Entity<glint_db::DbWorkspace>>,
    markdown: Option<Entity<glint_mdeditor::MarkdownWorkspace>>,
    req: Option<Entity<glint_req::ReqWorkspace>>,
    web: Option<Entity<glint_web::WebWorkspace>>,
    navigation: Entity<Navigation>,
    route_indicator: Entity<RouteIndicator>,
    switcher: Entity<CommandPalette>,
    route: Route,
    theme: ThemePreset,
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
    synced_syntax_plugins: Vec<gpui_glint::syntax::PluginSyntaxSpec>,
    synced_language_servers: Vec<glint_api::ResolvedLanguageServer>,
    synced_text_transforms: Vec<gpui_glint::text_transform::TextTransformSpec>,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    fn from_preloaded(
        preloaded_api: glint_api::PreloadedWorkbench,
        preloaded_agent: glint_agent::PreloadedAgent,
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
        let navigation = cx.new(|_| Navigation::default());
        let rail = navigation.clone();
        let task_menu = ShellTasksSlot::default();
        let shell_tasks = task_menu.clone();
        let route_slot = ShellRouteSlot::default();
        let shell_route = route_slot.clone();
        let shell: ShellRenderer = std::rc::Rc::new(move |mut slots| {
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap_3()
                .text_size(px(12.))
                .child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .pl(px(if cfg!(target_os = "macos") { 80. } else { 16. }))
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .items_center()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .window_control_area(gpui::WindowControlArea::Drag)
                                .when(!cfg!(target_os = "windows"), |region| {
                                    region.on_mouse_down(
                                        gpui::MouseButton::Left,
                                        |event, window, _| {
                                            if event.click_count == 2 {
                                                window.zoom_window();
                                            } else {
                                                window.start_window_move();
                                            }
                                        },
                                    )
                                })
                                .child("Glint Workbench"),
                        )
                        .when_some(shell_route.get(), |header, indicator| {
                            header.child(indicator)
                        }),
                )
                .child(div().flex_1().min_w_0().h_full().child(slots.topbar))
                .when_some(shell_tasks.get(), |bar, tasks| {
                    bar.child(div().flex_shrink_0().pr_3().child(tasks))
                })
                .into_any_element();
            AppLayout::from_slots(slots)
                .navigation_rail(rail.clone())
                .navigation_rail_width(46.)
                .into_any_element()
        });
        gpui_glint::desktop::set_active_theme(cx, ThemePreset::Moonstone);
        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(glint_vault::default_path(), ThemePreset::Moonstone, cx)
        });
        let api = cx.new(|cx| {
            glint_api::Workbench::hosted_with_preloaded(
                shell.clone(),
                preloaded_api,
                Some(vault.clone()),
                cx,
            )
        });
        let (tools, api_tools_task, plugin_catalog_subscription) =
            api_tools::ApiTools::connect(&api, cx);
        let agent = cx.new(|cx| {
            let mut agent = glint_agent::AgentWorkspace::hosted_with_preloaded(
                shell.clone(),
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
        let (initial_theme, initial_light, initial_dark, toc_style, content_width) = {
            let agent = agent.read(cx);
            (
                agent.host_theme(),
                agent.host_light_theme(),
                agent.host_dark_theme(),
                agent.host_toc_style(),
                agent.host_content_width(),
            )
        };
        let route_indicator =
            cx.new(|_| RouteIndicator::new(Route::Agent(glint_agent::Page::Chat), initial_theme));
        route_slot.set(route_indicator.clone());
        let switcher = switcher::create_palette(initial_theme, cx);
        gpui_glint::desktop::set_active_theme(cx, initial_theme);
        api.update(cx, |api, cx| {
            api.set_host_theme_preferences(initial_light, initial_dark);
            api.set_host_theme(initial_theme, cx);
            api.set_host_background_tasks(true);
        });
        agent.update(cx, |agent, _| agent.set_host_background_tasks(true));
        let task_owner = cx.entity().downgrade();
        task_menu.set(
            cx.new(|cx| background_tasks::Tasks::new(api.clone(), agent.clone(), task_owner, cx)),
        );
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
        let initial_plugin_fp = api.read(cx).plugin_sync_fingerprint();
        let subscriptions = vec![
            plugin_catalog_subscription,
            cx.subscribe_in(
                &route_indicator,
                window,
                |this, _, _: &(), window, cx| {
                    this.open_switcher(window, cx);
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
            cx.observe(&api, |this, _, cx| {
                let (fp, route, theme) = {
                    let api_ref = this.api.read(cx);
                    let route = if matches!(this.route, Route::Api(_)) {
                        Route::Api(api_ref.page())
                    } else {
                        this.route
                    };
                    (api_ref.plugin_sync_fingerprint(), route, api_ref.host_theme())
                };
                if fp != this.last_plugin_fingerprint {
                    this.last_plugin_fingerprint = fp;
                    this.sync_language_plugins(cx);
                    if let Some(req) = &this.req {
                        let api_ref = this.api.read(cx);
                        let providers = api_ref.requirements_provider_plugins();
                        let enrichers = api_ref.requirements_enricher_plugins();
                        req.update(cx, |req, cx| {
                            req.sync_managed_plugins(providers, cx);
                            req.sync_managed_enrichers(enrichers, cx);
                        });
                    }
                    this.sync_web_tweaks(cx);
                }
                if route != this.route || theme != this.theme {
                    this.set_route_and_persist(route, cx);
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
                let (
                    theme,
                    light_theme,
                    dark_theme,
                    toc_style,
                    content_width,
                    git_log_open,
                    terminal_open,
                    terminal_running,
                ) = {
                    let agent = this.agent.read(cx);
                    (
                        agent.host_theme(),
                        agent.host_light_theme(),
                        agent.host_dark_theme(),
                        agent.host_toc_style(),
                        agent.host_content_width(),
                        agent.project_git_log_open(cx),
                        agent.project_terminal_open(),
                        agent.project_terminal_running(cx),
                    )
                };
                if light_theme != this.light_theme || dark_theme != this.dark_theme {
                    this.light_theme = light_theme;
                    this.dark_theme = dark_theme;
                    this.api.update(cx, |api, _| {
                        api.set_host_theme_preferences(light_theme, dark_theme);
                    });
                }
                if route != this.route
                    || theme != this.theme
                    || toc_style != this.toc_style
                    || content_width != this.content_width
                    || git_log_open != this.git_log_open
                    || terminal_open != this.terminal_open
                    || terminal_running != this.terminal_running
                {
                    this.set_route_and_persist(route, cx);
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
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }),
        ];
        let mut workbench = Self {
            vault,
            _api_tools_task: api_tools_task,
            shell,
            api,
            agent,
            db: None,
            markdown: None,
            req: None,
            web: None,
            navigation,
            route_indicator,
            switcher,
            route: Route::Agent(glint_agent::Page::Chat),
            theme: initial_theme,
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
            synced_syntax_plugins: Vec::new(),
            synced_language_servers: Vec::new(),
            synced_text_transforms: Vec::new(),
            _subscriptions: subscriptions,
        };
        workbench.sync_navigation(cx);
        workbench.sync_language_plugins(cx);
        workbench
    }

    pub(crate) fn set_route_and_persist(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.route != route {
            self.route = route;
            let id = state::route_to_id(route);
            if self.persisted_state.last_route.as_deref() != Some(id) {
                self.persisted_state.last_route = Some(id.to_owned());
                state::save(&self.persisted_state);
            }
            let _ = cx;
        }
    }

    pub(crate) fn toggle_nav_visibility(&mut self, id: &str, cx: &mut Context<Self>) {
        if !navigation::is_toggleable_nav_id(id) {
            return;
        }
        if !self.hidden_nav_ids.remove(id) {
            self.hidden_nav_ids.insert(id.to_owned());
        }
        self.persist_hidden_nav_ids();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn reset_rail_visibility(&mut self, cx: &mut Context<Self>) {
        if self.hidden_nav_ids.is_empty() {
            return;
        }
        self.hidden_nav_ids.clear();
        self.persist_hidden_nav_ids();
        self.sync_navigation(cx);
        cx.notify();
    }

    fn persist_hidden_nav_ids(&mut self) {
        let mut ids: Vec<String> = self.hidden_nav_ids.iter().cloned().collect();
        ids.sort();
        self.persisted_state.hidden_nav_ids = ids;
        state::save(&self.persisted_state);
    }

    pub(crate) fn set_customizer_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.customizer_open != open {
            self.customizer_open = open;
            self.sync_web_occlusion(cx);
            self.sync_navigation(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_tasks_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.tasks_menu_open != open {
            self.tasks_menu_open = open;
            self.sync_web_occlusion(cx);
        }
    }

    fn sync_web_occlusion(&self, cx: &mut Context<Self>) {
        let occluded =
            self.tasks_menu_open || self.customizer_open || self.switcher.read(cx).is_open();
        if let Some(web) = &self.web {
            web.update(cx, |web, cx| web.set_host_occluded(occluded, cx));
        }
    }

    pub(crate) fn deactivate_leaving_route(
        &self,
        next: Route,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.route, Route::Web) && !matches!(next, Route::Web) {
            if let Some(web) = &self.web {
                web.update(cx, |web, cx| web.deactivate(window, cx));
            }
        }
        if matches!(self.route, Route::Api(_)) && !matches!(next, Route::Api(_)) {
            self.api.update(cx, |api, cx| api.deactivate(window, cx));
        }
    }

    fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.customizer_open {
            self.customizer_open = false;
            self.sync_navigation(cx);
        }
        self.switcher.update(cx, |palette, cx| {
            if palette.is_open() {
                palette.close(window, cx);
            } else {
                palette.open(window, cx);
            }
        });
        self.sync_web_occlusion(cx);
        cx.notify();
    }

    fn run_switcher_command(
        &mut self,
        cmd: switcher::SwitcherCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            switcher::SwitcherCommand::Navigate(route) => {
                self.dispatch(Action::Navigate(route), window, cx);
            }
            switcher::SwitcherCommand::ToggleGitLog => {
                self.dispatch(Action::ToggleGitLog, window, cx);
            }
            switcher::SwitcherCommand::ToggleTerminal => {
                self.dispatch(Action::ToggleTerminal, window, cx);
            }
            switcher::SwitcherCommand::ToggleTheme => {
                self.dispatch(Action::ToggleTheme, window, cx);
            }
            switcher::SwitcherCommand::ToggleRailCustomizer => {
                self.dispatch(Action::ToggleRailCustomizer, window, cx);
            }
            switcher::SwitcherCommand::ResetRailVisibility => {
                self.reset_rail_visibility(cx);
            }
        }
    }

    fn switch_slot(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(route) = navigation::route_for_slot(slot) {
            self.dispatch(Action::Navigate(route), window, cx);
        }
    }

    fn sync_language_plugins(&mut self, cx: &mut Context<Self>) {
        let (syntax_specs, language_servers, text_transforms) = {
            let api_ref = self.api.read(cx);
            (
                api_ref.syntax_language_plugins(),
                api_ref.language_server_plugins(),
                api_ref.text_transform_plugins(),
            )
        };
        if syntax_specs != self.synced_syntax_plugins {
            gpui_glint::syntax::set_plugin_languages(&syntax_specs);
            self.synced_syntax_plugins = syntax_specs;
            self.agent
                .update(cx, |agent, cx| agent.refresh_syntax_highlighting(cx));
        }
        if language_servers != self.synced_language_servers {
            let tools: Vec<glint_agent::PluginLanguageTool> = language_servers
                .iter()
                .map(|server| glint_agent::PluginLanguageTool {
                    language: server.language.clone(),
                    extensions: server.extensions.clone(),
                    command: server.command.clone(),
                    formatter: server.formatter.clone(),
                })
                .collect();
            self.synced_language_servers = language_servers;
            self.agent.update(cx, |agent, cx| {
                agent.set_plugin_language_tools(tools, cx)
            });
        }
        if text_transforms != self.synced_text_transforms {
            gpui_glint::text_transform::set_plugin_transforms(&text_transforms);
            self.synced_text_transforms = text_transforms;
        }
    }

    pub(crate) fn ensure_db(&mut self, cx: &mut Context<Self>) -> Entity<glint_db::DbWorkspace> {
        if let Some(db) = &self.db {
            return db.clone();
        }
        let db = cx.new(|cx| {
            let mut db = glint_db::DbWorkspace::hosted(self.shell.clone(), cx);
            db.set_host_theme(self.theme, cx);
            db
        });
        let sub = cx.observe(&db, |this, _, cx| {
            if let Some(db) = &this.db {
                let theme = db.read(cx).host_theme();
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }
        });
        self._subscriptions.push(sub);
        self.db = Some(db.clone());
        db
    }

    fn ensure_markdown(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<glint_mdeditor::MarkdownWorkspace> {
        if let Some(markdown) = &self.markdown {
            return markdown.clone();
        }
        let workbench = cx.entity().downgrade();
        let agent_handle = self.agent.clone();
        let theme = self.theme;
        let toc_style = self.toc_style;
        let content_width = self.content_width;
        let markdown = cx.new(|cx| {
            let mut markdown = glint_mdeditor::MarkdownWorkspace::hosted(self.shell.clone(), cx);
            markdown.set_host_theme(theme, cx);
            markdown.set_host_toc_style(toc_style, cx);
            markdown.set_host_content_width(content_width, cx);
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
            #[cfg(target_os = "windows")]
            markdown.set_register_default_app(std::rc::Rc::new(|_, _| {
                match md_association::register_current_exe(true)? {
                    md_association::RegisterOutcome::Registered => {
                        Ok("已将 Glint Workbench 绑定为 .md / .markdown 默认打开方式".to_owned())
                    }
                    md_association::RegisterOutcome::RegisteredNeedsUserChoice => Ok(
                        "已注册 .md 文件关联，请在打开的 Windows 默认应用设置中确认设为默认"
                            .to_owned(),
                    ),
                }
            }));
            markdown
        });
        let sub = cx.observe(&markdown, |this, _, cx| {
            if let Some(markdown) = &this.markdown {
                let (theme, content_width) = {
                    let md = markdown.read(cx);
                    (md.host_theme(), md.host_content_width())
                };
                let mut changed = false;
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    changed = true;
                }
                if content_width != this.content_width {
                    this.content_width = content_width;
                    this.agent
                        .update(cx, |agent, cx| agent.set_host_content_width(content_width, cx));
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }
        });
        self._subscriptions.push(sub);
        self.markdown = Some(markdown.clone());
        markdown
    }

    fn ensure_req(&mut self, cx: &mut Context<Self>) -> Entity<glint_req::ReqWorkspace> {
        if let Some(req) = &self.req {
            return req.clone();
        }
        let workbench = cx.entity().downgrade();
        let workbench_for_plugins = workbench.clone();
        let agent_handle = self.agent.clone();
        let theme = self.theme;
        let api_ref = self.api.read(cx);
        let providers = api_ref.requirements_provider_plugins();
        let enrichers = api_ref.requirements_enricher_plugins();
        let req = cx.new(|cx| {
            let mut req = glint_req::ReqWorkspace::hosted(self.shell.clone(), cx);
            req.set_host_theme(theme, cx);
            req.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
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
            req.set_open_plugins(std::rc::Rc::new(move |window, cx| {
                let _ = workbench_for_plugins.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Api(glint_api::Page::Plugins)),
                        window,
                        cx,
                    );
                });
            }));
            req.sync_managed_plugins(providers, cx);
            req.sync_managed_enrichers(enrichers, cx);
            req
        });
        let sub = cx.observe(&req, |this, _, cx| {
            if let Some(req) = &this.req {
                let theme = req.read(cx).host_theme();
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }
        });
        self._subscriptions.push(sub);
        self.req = Some(req.clone());
        req
    }

    fn resolve_web_tweaks(&self, cx: &App) -> Vec<glint_web::model::WebTweakSpec> {
        self.api
            .read(cx)
            .web_tweak_plugins()
            .into_iter()
            .map(|t| glint_web::model::WebTweakSpec {
                plugin_id: t.plugin_id,
                contribution_id: t.contribution_id,
                title: t.title,
                app_ids: t.app_ids,
                url_patterns: t.url_patterns,
                hide_selectors: t.hide_selectors,
                css: t.css,
                js: t.js,
                allowed_script_hosts: t.allowed_script_hosts,
                settings: t.settings,
                toolbar_actions: t
                    .toolbar_actions
                    .into_iter()
                    .map(|a| glint_web::model::WebTweakToolbarAction {
                        id: a.id,
                        title: a.title,
                        icon: a.icon,
                    })
                    .collect(),
            })
            .collect()
    }

    fn sync_web_tweaks(&self, cx: &mut Context<Self>) {
        if let Some(web) = &self.web {
            let tweaks = self.resolve_web_tweaks(cx);
            web.update(cx, |web, cx| web.sync_managed_tweaks(tweaks, cx));
        }
    }

    fn ensure_web(&mut self, cx: &mut Context<Self>) -> Entity<glint_web::WebWorkspace> {
        if let Some(web) = &self.web {
            return web.clone();
        }
        let workbench = cx.entity().downgrade();
        let workbench_for_plugins = workbench.clone();
        let agent_handle = self.agent.clone();
        let theme = self.theme;
        let tweaks = self.resolve_web_tweaks(cx);
        let web = cx.new(|cx| {
            let mut web = glint_web::WebWorkspace::hosted(self.shell.clone(), cx);
            web.set_host_theme(theme, cx);
            web.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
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
            web.set_open_plugins(std::rc::Rc::new(move |window, cx| {
                let _ = workbench_for_plugins.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Api(glint_api::Page::Plugins)),
                        window,
                        cx,
                    );
                });
            }));
            web.sync_managed_tweaks(tweaks, cx);
            web
        });
        let sub = cx.observe(&web, |this, _, cx| {
            if let Some(web) = &this.web {
                let theme = web.read(cx).host_theme();
                if theme != this.theme {
                    this.sync_theme(theme, cx);
                    this.sync_navigation(cx);
                    cx.notify();
                }
            }
        });
        self._subscriptions.push(sub);
        self.web = Some(web.clone());
        web
    }

    fn open_markdown_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !paths.is_empty() {
            self.deactivate_leaving_route(Route::Markdown, window, cx);
            self.set_route_and_persist(Route::Markdown, cx);
            let markdown = self.ensure_markdown(cx);
            for path in paths {
                glint_mdeditor::open_external(&markdown, path, cx);
            }
            let focus = markdown.read(cx).focus.clone();
            window.focus(&focus, cx);
            self.sync_navigation(cx);
            cx.notify();
        }
        window.activate_window();
        cx.activate(true);
    }

    fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Navigate(next) => {
                self.deactivate_leaving_route(next, window, cx);
                match next {
                    Route::Api(page) => {
                        self.api
                            .update(cx, |api, cx| api.navigate(page, window, cx));
                    }
                    Route::Agent(page) => {
                        self.agent
                            .update(cx, |agent, cx| agent.navigate(page, window, cx));
                    }
                    Route::Db => {
                        self.ensure_db(cx);
                    }
                    Route::Markdown => {
                        let focus = self.ensure_markdown(cx).read(cx).focus.clone();
                        window.focus(&focus, cx);
                    }
                    Route::Requirements => {
                        self.ensure_req(cx);
                    }
                    Route::Web => {
                        let web = self.ensure_web(cx);
                        web.update(cx, |web, cx| web.activate(window, cx));
                    }
                }
                self.set_route_and_persist(next, cx);
            }
            Action::ToggleGitLog => {
                let next = Route::Agent(glint_agent::Page::Projects);
                self.deactivate_leaving_route(next, window, cx);
                self.set_route_and_persist(next, cx);
                self.agent
                    .update(cx, |agent, cx| agent.toggle_project_git_log(window, cx));
            }
            Action::ToggleTerminal => {
                if !matches!(
                    self.route,
                    Route::Agent(glint_agent::Page::Chat | glint_agent::Page::Projects)
                ) {
                    let next = Route::Agent(glint_agent::Page::Chat);
                    self.deactivate_leaving_route(next, window, cx);
                    self.set_route_and_persist(next, cx);
                    self.agent.update(cx, |agent, cx| {
                        agent.navigate(glint_agent::Page::Chat, window, cx)
                    });
                }
                self.agent
                    .update(cx, |agent, cx| agent.toggle_project_terminal(window, cx));
            }
            Action::ToggleRailCustomizer => {
                self.set_customizer_open(!self.customizer_open, cx);
                return;
            }
            Action::ToggleTheme => {
                let next = self
                    .agent
                    .update(cx, |agent, cx| agent.toggle_host_theme(cx));
                self.sync_theme(next, cx);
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
        self.route_indicator.update(cx, |indicator, cx| {
            indicator.set_state(self.route, self.theme, cx);
        });
        let git_log_open = self.agent.read(cx).project_git_log_open(cx);
        let terminal_open = self.agent.read(cx).project_terminal_open();
        let terminal_running = self.agent.read(cx).project_terminal_running(cx);
        self.navigation.update(cx, |navigation, cx| {
            navigation.set_state(self.route, self.theme, cx);
            navigation.set_git_log_open(git_log_open, cx);
            navigation.set_terminal_state(terminal_open, terminal_running, cx);
            navigation.set_customizer_open(self.customizer_open, cx);
            navigation.set_hidden_ids(&self.hidden_nav_ids, cx);
        });
    }

    fn sync_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        gpui_glint::desktop::set_active_theme(cx, theme);
        self.switcher.update(cx, |palette, cx| {
            palette.set_theme(theme, cx);
        });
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
        if let Some(db) = &self.db {
            db.update(cx, |db, cx| {
                if db.host_theme() != theme {
                    db.set_host_theme(theme, cx);
                }
            });
        }
        if let Some(markdown) = &self.markdown {
            markdown.update(cx, |md, cx| {
                if md.host_theme() != theme {
                    md.set_host_theme(theme, cx);
                }
            });
        }
        if let Some(req) = &self.req {
            req.update(cx, |req, cx| {
                if req.host_theme() != theme {
                    req.set_host_theme(theme, cx);
                }
            });
        }
        if let Some(web) = &self.web {
            web.update(cx, |web, cx| {
                if web.host_theme() != theme {
                    web.set_host_theme(theme, cx);
                }
            });
        }
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::AnimationExt as _;
        let content = if matches!(self.route, Route::Web) {
            self.ensure_web(cx).into_any_element()
        } else {
            let route_key = match self.route {
                Route::Agent(_) => 0usize,
                Route::Api(_) => 1,
                Route::Db => 2,
                Route::Markdown => 3,
                Route::Requirements => 4,
                Route::Web => 5,
            };
            div()
                .size_full()
                .child(match self.route {
                    Route::Agent(_) => self.agent.clone().into_any_element(),
                    Route::Api(_) => self.api.clone().into_any_element(),
                    Route::Db => self.ensure_db(cx).into_any_element(),
                    Route::Markdown => self.ensure_markdown(cx).into_any_element(),
                    Route::Requirements => self.ensure_req(cx).into_any_element(),
                    Route::Web => self.ensure_web(cx).into_any_element(),
                })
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

        let customizer_overlay = self
            .customizer_open
            .then(|| switcher::render_rail_customizer(&self.hidden_nav_ids, self.theme, cx));

        div()
            .relative()
            .size_full()
            .on_action(cx.listener(|this, _: &OpenSwitcher, window, cx| {
                this.open_switcher(window, cx);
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
                if this.customizer_open && event.keystroke.key == "escape" {
                    this.set_customizer_open(false, cx);
                    cx.stop_propagation();
                }
            }))
            .child(content)
            .children(switcher_overlay)
            .children(customizer_overlay)
    }
}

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

struct WorkbenchHost {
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
        let weak = cx.entity().downgrade();
        window.spawn(cx, async move |cx| {
            let preloaded_api = api_task.await;
            let preloaded_agent = agent_task.await;
            let _ = weak.update_in(cx, |host, window, cx| {
                host.finish_boot(preloaded_api, preloaded_agent, window, cx);
            });
        })
    }

    fn new(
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
        let initial_route = self
            .saved_state
            .last_route
            .as_deref()
            .and_then(state::route_from_id)
            .unwrap_or(Route::Agent(glint_agent::Page::Chat));
        let saved_state = self.saved_state.clone();
        let app = cx.new(|cx| {
            Workbench::from_preloaded(preloaded_api, preloaded_agent, saved_state, window, cx)
        });
        app.update(cx, |app, cx| {
            if !pending_md_files.is_empty() {
                app.open_markdown_files(pending_md_files, window, cx);
            } else {
                app.dispatch(Action::Navigate(initial_route), window, cx);
            }
        });
        self.state = WorkbenchState::Ready(app);
        self._boot_task = None;
        cx.notify();
    }

    fn open_markdown_files(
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

    fn flush_before_close(&self, window: Option<&Window>, cx: &mut App) -> bool {
        let WorkbenchState::Ready(app) = &self.state else {
            return true;
        };
        app.update(cx, |workbench, _| {
            if let Some(window) = window {
                workbench.persisted_state.capture_window_bounds(window);
            }
            state::save(&workbench.persisted_state);
        });
        let api = app.read(cx).api.clone();
        api.update(cx, |api, cx| api.flush(cx));
        let markdown = app.read(cx).markdown.clone();
        markdown
            .as_ref()
            .is_none_or(|md| md.update(cx, |md, cx| md.flush(cx)))
    }

    #[cfg(target_os = "macos")]
    fn ensure_ready_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<glint_agent::AgentWorkspace> {
        if !matches!(self.state, WorkbenchState::Ready(_)) {
            let api = glint_api::preload_workbench();
            let agent = glint_agent::preload_workspace();
            self.finish_boot(api, agent, window, cx);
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
                    region.on_mouse_down(gpui::MouseButton::Left, |event, window, _| {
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
        // SAFETY: runs at startup on the main thread before spawning worker threads
        // or initializing GPUI's Windows platform. GPUI's DirectComposition target uses
        // `CreateTargetForHwnd(hwnd, true)` (`topmost = true`), which composites GPUI's
        // swap chain above WS_CHILD WebView2 windows and hides embedded webviews.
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
        assert_eq!(
            navigation::route_for_slot(9),
            Some(Route::Api(glint_api::Page::Plugins))
        );
    }

    #[gpui::test]
    fn bind_workbench_keys_registers_without_panic(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workbench_keys);
    }
}
