use gpui::{Context, EventEmitter, ScrollHandle, Window, prelude::*};
use gpui_glint::components::Icon;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModuleKind {
    Agent,
    Api,
    Db,
    Markdown,
    Requirements,
    Review,
    Web,
    Apps,
    Plugins,
    Settings,
}

/// One entry per independently mountable workspace. Agent/API have multiple
/// navigation pages but each shares a single entity and popout window.
#[derive(Clone, Copy, Debug)]
pub struct ModuleDescriptor {
    pub home: Route,
    pub split_fallback: Route,
    window_title: Option<&'static str>,
    register: fn(&mut glint_platform::FeatureRegistry<Route>),
    pub(super) mount: fn(&mut crate::Workbench, &mut Context<crate::Workbench>) -> gpui::AnyView,
}

// Also defines the fallback order after moving a module to a separate window.
pub const MODULES: &[ModuleDescriptor] = &[
    ModuleDescriptor {
        home: Route::Agent(glint_agent::Page::Chat),
        split_fallback: Route::Db,
        window_title: Some("Agent"),
        register: |registry| registry.register(glint_agent::NAVIGATION, Route::Agent),
        mount: |host, _cx| host.agent.clone().into(),
    },
    ModuleDescriptor {
        home: Route::Api(glint_api::Page::Requests),
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        window_title: Some("API 工作台"),
        register: |registry| registry.register(glint_api::NAVIGATION, Route::Api),
        mount: |host, _cx| host.api.clone().into(),
    },
    ModuleDescriptor {
        home: Route::Db,
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        window_title: None,
        register: |registry| registry.register(glint_db::NAVIGATION, |_| Route::Db),
        mount: |host, cx| host.ensure_db(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Markdown,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_mdeditor::NAVIGATION, |_| Route::Markdown),
        mount: |host, cx| host.ensure_markdown(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Requirements,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_req::NAVIGATION, |_| Route::Requirements),
        mount: |host, cx| host.ensure_req(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Review,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_review::NAVIGATION, |_| Route::Review),
        mount: |host, cx| host.ensure_review(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Web,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_web::NAVIGATION, |_| Route::Web),
        mount: |host, cx| host.ensure_web(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Apps,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_app::NAVIGATION, |_| Route::Apps),
        mount: |host, cx| host.ensure_apps(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Plugins,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(&[PLUGINS], std::convert::identity),
        mount: |host, cx| host.ensure_plugins(cx).into(),
    },
    ModuleDescriptor {
        home: Route::Settings,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(&[SETTINGS], std::convert::identity),
        mount: |host, cx| host.ensure_settings(cx).into(),
    },
];

impl ModuleKind {
    pub fn descriptor(self) -> &'static ModuleDescriptor {
        MODULES
            .iter()
            .find(|entry| entry.home.module() == self)
            .expect("module must have a registered home page")
    }

    pub fn label(self) -> &'static str {
        let entry = self.descriptor();
        entry
            .window_title
            .unwrap_or_else(|| entry_for_route(entry.home).title)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitTarget {
    SeparatePane,
    ProjectAgent,
    Navigate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Api(glint_api::Page),
    Agent(glint_agent::Page),
    Db,
    Markdown,
    Requirements,
    Review,
    Web,
    Apps,
    Plugins,
    Settings,
}

impl Route {
    pub fn split_with(self, target: Self) -> SplitTarget {
        use glint_agent::Page::{Chat, Projects};
        if self.module() != target.module() {
            SplitTarget::SeparatePane
        } else if matches!(
            (self, target),
            (Self::Agent(Chat), Self::Agent(Projects)) | (Self::Agent(Projects), Self::Agent(Chat))
        ) {
            SplitTarget::ProjectAgent
        } else {
            SplitTarget::Navigate
        }
    }

    pub fn module(self) -> ModuleKind {
        match self {
            Self::Agent(_) => ModuleKind::Agent,
            Self::Api(_) => ModuleKind::Api,
            Self::Db => ModuleKind::Db,
            Self::Markdown => ModuleKind::Markdown,
            Self::Requirements => ModuleKind::Requirements,
            Self::Review => ModuleKind::Review,
            Self::Web => ModuleKind::Web,
            Self::Apps => ModuleKind::Apps,
            Self::Plugins => ModuleKind::Plugins,
            Self::Settings => ModuleKind::Settings,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavGroup {
    Agent,
    Api,
    Tools,
    Footer,
}

#[derive(Clone, Copy, Debug)]
pub struct NavEntry {
    page: glint_platform::NavEntry<Route>,
    pub group: NavGroup,
}

impl std::ops::Deref for NavEntry {
    type Target = glint_platform::NavEntry<Route>;
    fn deref(&self) -> &Self::Target {
        &self.page
    }
}

const PLUGINS: glint_platform::NavEntry<Route> = glint_platform::NavEntry {
    id: "nav-plugins",
    icon: Icon::Puzzle,
    title: "插件管理",
    keywords: "plugins extensions registry marketplace 插件 扩展",
    shortcut_slot: Some(9),
    route: Route::Plugins,
    saved_id: "plugins",
    order: 190,
    toggleable: true,
};

const SETTINGS: glint_platform::NavEntry<Route> = glint_platform::NavEntry {
    id: "nav-settings",
    icon: Icon::Settings,
    title: "设置",
    keywords: "settings preferences config provider theme code review 审查 设置 偏好 模型 主题",
    shortcut_slot: None,
    route: Route::Settings,
    saved_id: "settings",
    order: 200,
    toggleable: false,
};

pub fn nav_entries() -> &'static [NavEntry] {
    static ENTRIES: std::sync::LazyLock<Vec<NavEntry>> = std::sync::LazyLock::new(|| {
        let mut registry = glint_platform::FeatureRegistry::new();
        for module in MODULES {
            (module.register)(&mut registry);
        }
        registry
            .finish()
            .expect("invalid built-in navigation")
            .into_iter()
            .map(|page| {
                let group = match page.route {
                    Route::Agent(_) => NavGroup::Agent,
                    Route::Api(glint_api::Page::Mcp | glint_api::Page::Vault) => NavGroup::Tools,
                    Route::Api(_) => NavGroup::Api,
                    Route::Plugins | Route::Settings => NavGroup::Footer,
                    _ => NavGroup::Tools,
                };
                NavEntry { page, group }
            })
            .collect()
    });
    &ENTRIES
}

pub fn entry_for_route(route: Route) -> &'static NavEntry {
    let canonical = match route {
        Route::Agent(glint_agent::Page::Vault) => Route::Api(glint_api::Page::Vault),
        Route::Agent(glint_agent::Page::Settings) => Route::Settings,
        Route::Api(glint_api::Page::Plugins) => Route::Plugins,
        other => other,
    };
    nav_entries()
        .iter()
        .find(|entry| entry.route == canonical)
        .expect("route must have a registered navigation entry")
}

/// Keep the secondary entity mounted only once. Promote it if every other
/// module already has a separate window.
pub fn popout_fallback(
    history: &[Route],
    secondary: Option<Route>,
    popped: impl Fn(ModuleKind) -> bool,
) -> Option<Route> {
    history
        .iter()
        .rev()
        .copied()
        .chain(MODULES.iter().map(|entry| entry.home))
        .find(|route| {
            Some(route.module()) != secondary.map(Route::module) && !popped(route.module())
        })
        .or_else(|| secondary.filter(|route| !popped(route.module())))
}

pub fn route_for_slot(slot: u8) -> Option<Route> {
    nav_entries()
        .iter()
        .find(|entry| entry.shortcut_slot == Some(slot))
        .map(|entry| entry.route)
}

pub fn is_toggleable_nav_id(id: &str) -> bool {
    nav_entries()
        .iter()
        .any(|entry| entry.id == id && entry.toggleable)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Navigate(Route),
    OpenInSplit(Route),
    OpenRailMenu {
        route: Route,
        position: gpui::Point<gpui::Pixels>,
    },
    ToggleGitLog,
    ToggleTerminal,
    ToggleRailCustomizer,
    ToggleTheme,
}

pub struct Navigation {
    route: Route,
    secondary_route: Option<Route>,
    popped_modules: HashSet<ModuleKind>,
    git_log_open: bool,
    terminal_open: bool,
    terminal_running: bool,
    customizer_open: bool,
    hidden_ids: HashSet<String>,
    scroll: ScrollHandle,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            route: Route::Agent(glint_agent::Page::Chat),
            secondary_route: None,
            popped_modules: HashSet::new(),
            git_log_open: false,
            terminal_open: false,
            terminal_running: false,
            customizer_open: false,
            hidden_ids: HashSet::new(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl EventEmitter<Action> for Navigation {}

impl Navigation {
    pub fn set_state(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.route != route {
            self.route = route;
            cx.notify();
        }
    }

    pub fn set_terminal_state(&mut self, open: bool, running: bool, cx: &mut Context<Self>) {
        if self.terminal_open != open || self.terminal_running != running {
            self.terminal_open = open;
            self.terminal_running = running;
            cx.notify();
        }
    }

    pub fn set_git_log_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.git_log_open != open {
            self.git_log_open = open;
            cx.notify();
        }
    }

    pub fn set_customizer_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.customizer_open != open {
            self.customizer_open = open;
            cx.notify();
        }
    }

    pub fn set_hidden_ids(&mut self, ids: &HashSet<String>, cx: &mut Context<Self>) {
        if self.hidden_ids != *ids {
            self.hidden_ids = ids.clone();
            cx.notify();
        }
    }

    pub fn set_multi_context_state(
        &mut self,
        secondary_route: Option<Route>,
        popped_modules: &HashSet<ModuleKind>,
        cx: &mut Context<Self>,
    ) {
        if self.secondary_route != secondary_route || self.popped_modules != *popped_modules {
            self.secondary_route = secondary_route;
            self.popped_modules = popped_modules.clone();
            cx.notify();
        }
    }

    fn is_visible(&self, entry: &NavEntry) -> bool {
        !entry.toggleable || !self.hidden_ids.contains(entry.id)
    }
}

impl Render for Navigation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_glint::components::{NavigationGroup, NavigationItem, NavigationRail};

        let theme = gpui_glint::theme::active_theme(cx);
        let secondary_id = self.secondary_route.map(|r| entry_for_route(r).id);
        let accent_dot = theme.palette().accent;
        let warning_dot = theme.tokens().warning;
        let to_item = |entry: &NavEntry| {
            let is_secondary = secondary_id == Some(entry.id);
            let is_popped = self.popped_modules.contains(&entry.route.module());
            let dot = if is_popped {
                Some(warning_dot)
            } else if is_secondary {
                Some(accent_dot)
            } else {
                None
            };
            NavigationItem::new(entry.id, entry.title, entry.icon)
                .active(is_secondary || is_popped)
                .status_dot(dot)
        };
        let group_items = |group: NavGroup| -> Vec<NavigationItem> {
            nav_entries()
                .iter()
                .filter(|entry| entry.group == group && self.is_visible(entry))
                .map(to_item)
                .collect()
        };

        let agent = group_items(NavGroup::Agent);
        let api = group_items(NavGroup::Api);
        let tools = group_items(NavGroup::Tools);

        let git_log_item = NavigationItem::new("nav-git-log", "底部 Git 日志", Icon::GitBranch)
            .active(self.git_log_open);
        let terminal_item = NavigationItem::new("nav-terminal", "项目终端", Icon::Shell)
            .active(self.terminal_open)
            .status_dot(self.terminal_running.then_some(theme.tokens().success));
        let mut footer = vec![git_log_item, terminal_item];
        footer.extend(group_items(NavGroup::Footer));
        footer.push(
            NavigationItem::new("nav-customize", "自定义侧栏模块", Icon::Filter)
                .active(self.customizer_open),
        );
        footer.push(NavigationItem::new(
            "nav-theme",
            "切换明暗主题",
            Icon::HalfCircle,
        ));

        let selected = entry_for_route(self.route).id;
        NavigationRail::new([])
            .groups([
                NavigationGroup::new("nav-agent", agent),
                NavigationGroup::new("nav-api-agent", api),
                NavigationGroup::new("nav-tools", tools),
            ])
            .footer_group(NavigationGroup::new("nav-common", footer))
            .selected(selected)
            .theme(theme)
            .compact(true)
            .scroll_handle(self.scroll.clone())
            .on_select(
                cx.listener(|_, id: &gpui::SharedString, _, cx| match id.as_ref() {
                    "nav-git-log" => cx.emit(Action::ToggleGitLog),
                    "nav-terminal" => cx.emit(Action::ToggleTerminal),
                    "nav-customize" => cx.emit(Action::ToggleRailCustomizer),
                    "nav-theme" => cx.emit(Action::ToggleTheme),
                    _ => {
                        if let Some(entry) =
                            nav_entries().iter().find(|entry| entry.id == id.as_ref())
                        {
                            cx.emit(Action::Navigate(entry.route));
                        }
                    }
                }),
            )
            .on_alt_select(cx.listener(|_, id: &gpui::SharedString, _, cx| {
                if let Some(entry) = nav_entries().iter().find(|entry| entry.id == id.as_ref()) {
                    cx.emit(Action::OpenInSplit(entry.route));
                }
            }))
            .on_secondary_click({
                let entity = cx.entity().downgrade();
                move |id: &gpui::SharedString, position: gpui::Point<gpui::Pixels>, _, cx| {
                    if let Some(entry) = nav_entries().iter().find(|entry| entry.id == id.as_ref())
                    {
                        let route = entry.route;
                        let _ = entity.update(cx, |_, cx| {
                            cx.emit(Action::OpenRailMenu { route, position });
                        });
                    }
                }
            })
            .render(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Entity, Subscription, div, px};

    #[test]
    fn built_in_navigation_keeps_the_saved_order_and_shortcuts() {
        let ids: Vec<_> = nav_entries().iter().map(|entry| entry.saved_id).collect();
        assert_eq!(
            ids,
            [
                "agent:chat",
                "agent:projects",
                "agent:partners",
                "agent:channels",
                "agent:calendar",
                "agent:workflows",
                "api:requests",
                "api:environments",
                "api:proxies",
                "api:history",
                "api:mcp",
                "db",
                "markdown",
                "requirements",
                "review",
                "web",
                "apps",
                "api:vault",
                "plugins",
                "settings"
            ]
        );
        let shortcuts: Vec<_> = nav_entries()
            .iter()
            .filter_map(|entry| entry.shortcut_slot.map(|slot| (slot, entry.saved_id)))
            .collect();
        assert_eq!(
            shortcuts,
            [
                (1, "agent:chat"),
                (2, "agent:projects"),
                (3, "api:requests"),
                (4, "db"),
                (5, "markdown"),
                (6, "requirements"),
                (7, "web"),
                (8, "api:vault"),
                (9, "plugins")
            ]
        );
    }

    #[test]
    fn registry_homes_and_navigation_ids_are_unique() {
        let mut modules = HashSet::new();
        for descriptor in MODULES {
            let kind = descriptor.home.module();
            assert!(modules.insert(kind));
            assert_eq!(entry_for_route(descriptor.home).route, descriptor.home);
            assert_ne!(kind, descriptor.split_fallback.module());
            assert!(!kind.label().is_empty());
        }
        let mut nav_ids = HashSet::new();
        let mut saved_ids = HashSet::new();
        let mut slots = HashSet::new();
        for entry in nav_entries() {
            assert!(modules.contains(&entry.route.module()));
            assert!(nav_ids.insert(entry.id));
            assert!(saved_ids.insert(entry.saved_id));
            assert_eq!(entry_for_route(entry.route).id, entry.id);
            if let Some(slot) = entry.shortcut_slot {
                assert!(slots.insert(slot));
            }
        }
        assert_eq!(ModuleKind::Agent.label(), "Agent");
        assert_eq!(ModuleKind::Api.label(), "API 工作台");
        assert_eq!(ModuleKind::Db.label(), "数据库管理");
    }

    #[test]
    fn split_selection_preserves_shared_entity_constraints() {
        use glint_agent::Page::{Chat, Projects};
        let chat = Route::Agent(Chat);
        let projects = Route::Agent(Projects);
        let requests = Route::Api(glint_api::Page::Requests);
        let history = Route::Api(glint_api::Page::History);
        assert_eq!(chat.split_with(projects), SplitTarget::ProjectAgent);
        assert_eq!(projects.split_with(chat), SplitTarget::ProjectAgent);
        assert_eq!(requests.split_with(history), SplitTarget::Navigate);
        assert_eq!(chat.split_with(chat), SplitTarget::Navigate);
        assert_eq!(projects.split_with(requests), SplitTarget::SeparatePane);
        assert_eq!(ModuleKind::Agent.descriptor().split_fallback, Route::Db);
        assert_eq!(ModuleKind::Db.descriptor().split_fallback, projects);
        assert_eq!(ModuleKind::Api.descriptor().split_fallback, projects);
        assert_eq!(ModuleKind::Web.descriptor().split_fallback, chat);
    }

    #[test]
    fn popout_prefers_recent_routes_then_available_module_homes() {
        let chat = Route::Agent(glint_agent::Page::Chat);
        let api = Route::Api(glint_api::Page::Requests);
        let popped = |m| matches!(m, ModuleKind::Agent | ModuleKind::Api);
        let history = [Route::Db, Route::Web, chat, api];
        assert_eq!(popout_fallback(&history, None, popped), Some(Route::Web));
        assert_eq!(
            popout_fallback(&[], None, |m| m == ModuleKind::Agent),
            Some(api)
        );
        assert_eq!(
            popout_fallback(&[], None, |m| m == ModuleKind::Api),
            Some(chat)
        );
        assert_eq!(popout_fallback(&[], None, popped), Some(Route::Db));
        assert_eq!(popout_fallback(&history, None, |_| true), None);
        assert_eq!(
            popout_fallback(&history, Some(Route::Web), popped),
            Some(Route::Db)
        );
        assert_eq!(
            popout_fallback(&history, Some(api), |m| m != ModuleKind::Api),
            Some(api)
        );
    }

    struct Harness {
        navigation: Entity<Navigation>,
        last: Option<Action>,
        _subscription: Subscription,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(46.)).h(px(720.)).child(self.navigation.clone())
        }
    }

    #[gpui::test]
    fn unified_rail_dispatches_routes_and_shared_actions(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, cx| {
            let navigation = cx.new(|_| Navigation::default());
            let subscription =
                cx.subscribe(&navigation, |this: &mut Harness, _, action: &Action, cx| {
                    this.last = Some(*action);
                    cx.notify();
                });
            Harness {
                navigation,
                last: None,
                _subscription: subscription,
            }
        });
        host.read_with(window, |host, cx| {
            assert_eq!(
                host.navigation.read(cx).route,
                Route::Agent(glint_agent::Page::Chat)
            );
        });
        let agent = window.debug_bounds("nav-agent").unwrap();
        let calendar = window.debug_bounds("nav-calendar").unwrap();
        let api = window.debug_bounds("nav-api").unwrap();
        let vault = window.debug_bounds("nav-vault").unwrap();
        let plugins = window.debug_bounds("nav-plugins").unwrap();
        let settings = window.debug_bounds("nav-settings").unwrap();
        assert!(window.debug_bounds("nav-new-session").is_none());
        assert!(agent.top() < calendar.top());
        assert!(calendar.top() < api.top());
        assert!(vault.bottom() < plugins.top());
        assert!(plugins.top() < settings.top());
        for (selector, action) in [
            (
                "nav-projects",
                Action::Navigate(Route::Agent(glint_agent::Page::Projects)),
            ),
            (
                "nav-api",
                Action::Navigate(Route::Api(glint_api::Page::Requests)),
            ),
            (
                "nav-environments",
                Action::Navigate(Route::Api(glint_api::Page::Environments)),
            ),
            (
                "nav-proxies",
                Action::Navigate(Route::Api(glint_api::Page::Proxies)),
            ),
            ("nav-plugins", Action::Navigate(Route::Plugins)),
            (
                "nav-history",
                Action::Navigate(Route::Api(glint_api::Page::History)),
            ),
            (
                "nav-mcp",
                Action::Navigate(Route::Api(glint_api::Page::Mcp)),
            ),
            ("nav-db", Action::Navigate(Route::Db)),
            ("nav-markdown", Action::Navigate(Route::Markdown)),
            ("nav-req", Action::Navigate(Route::Requirements)),
            ("nav-review", Action::Navigate(Route::Review)),
            ("nav-web", Action::Navigate(Route::Web)),
            ("nav-apps", Action::Navigate(Route::Apps)),
            (
                "nav-agent",
                Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
            ),
            (
                "nav-partners",
                Action::Navigate(Route::Agent(glint_agent::Page::Partners)),
            ),
            (
                "nav-channels",
                Action::Navigate(Route::Agent(glint_agent::Page::Channels)),
            ),
            (
                "nav-calendar",
                Action::Navigate(Route::Agent(glint_agent::Page::Calendar)),
            ),
            (
                "nav-workflows",
                Action::Navigate(Route::Agent(glint_agent::Page::Workflows)),
            ),
            ("nav-settings", Action::Navigate(Route::Settings)),
            (
                "nav-vault",
                Action::Navigate(Route::Api(glint_api::Page::Vault)),
            ),
            ("nav-git-log", Action::ToggleGitLog),
            ("nav-terminal", Action::ToggleTerminal),
            ("nav-customize", Action::ToggleRailCustomizer),
            ("nav-theme", Action::ToggleTheme),
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
            host.read_with(window, |host, _| assert_eq!(host.last, Some(action)));
        }
    }

    #[gpui::test]
    fn hidden_ids_only_hide_toggleable_entries(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, cx| {
            let navigation = cx.new(|cx| {
                let mut nav = Navigation::default();
                let mut hidden = HashSet::new();
                hidden.insert("nav-agent".to_owned());
                hidden.insert("nav-settings".to_owned());
                hidden.insert("nav-db".to_owned());
                hidden.insert("nav-plugins".to_owned());
                nav.set_hidden_ids(&hidden, cx);
                nav
            });
            let subscription = cx.subscribe(&navigation, |_, _, _, _| {});
            Harness {
                navigation,
                last: None,
                _subscription: subscription,
            }
        });
        let _ = host;
        window.run_until_parked();
        assert!(window.debug_bounds("nav-agent").is_some());
        assert!(window.debug_bounds("nav-settings").is_some());
        assert!(window.debug_bounds("nav-db").is_none());
        assert!(window.debug_bounds("nav-plugins").is_none());
    }

    #[test]
    fn git_log_and_mcp_use_distinct_icons_and_slots_cover_one_through_nine() {
        let mcp = nav_entries().iter().find(|e| e.id == "nav-mcp").unwrap();
        assert_ne!(mcp.icon, Icon::GitBranch);
        for slot in 1..=9 {
            assert!(route_for_slot(slot).is_some(), "missing slot {slot}");
        }
        assert!(route_for_slot(10).is_none());
        assert!(!is_toggleable_nav_id("nav-agent"));
        assert!(!is_toggleable_nav_id("nav-settings"));
        assert!(is_toggleable_nav_id("nav-db"));
    }
}
