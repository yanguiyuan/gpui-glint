pub(crate) use crate::application::MODULES;
use crate::application::ModuleDescriptor;
use gpui::{Context, EventEmitter, ScrollHandle, Window, prelude::*};
use gpui_glint::components::Icon;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModuleKind {
    #[cfg(feature = "agent")]
    Agent,
    #[cfg(feature = "api")]
    Api,
    #[cfg(feature = "db")]
    Db,
    #[cfg(feature = "markdown")]
    Markdown,
    #[cfg(feature = "req")]
    Requirements,
    #[cfg(feature = "review")]
    Review,
    #[cfg(feature = "web")]
    Web,
    #[cfg(feature = "apps")]
    Apps,
    #[cfg(all(feature = "vault", not(feature = "api")))]
    Vault,
    Plugins,
    Settings,
}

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
    #[allow(dead_code)]
    ProjectAgent,
    Navigate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    #[cfg(feature = "api")]
    Api(glint_api::Page),
    #[cfg(feature = "agent")]
    Agent(glint_agent::Page),
    #[cfg(feature = "db")]
    Db,
    #[cfg(feature = "markdown")]
    Markdown,
    #[cfg(feature = "req")]
    Requirements,
    #[cfg(feature = "review")]
    Review,
    #[cfg(feature = "web")]
    Web,
    #[cfg(feature = "apps")]
    Apps,
    #[cfg(all(feature = "vault", not(feature = "api")))]
    Vault,
    Plugins,
    Settings,
}

pub fn default_home_route() -> Route {
    MODULES[0].home
}

impl Route {
    pub fn split_with(self, target: Self) -> SplitTarget {
        if self.module() != target.module() {
            return SplitTarget::SeparatePane;
        }
        #[cfg(feature = "agent")]
        {
            use glint_agent::Page::{Chat, Projects};
            if matches!(
                (self, target),
                (Self::Agent(Chat), Self::Agent(Projects))
                    | (Self::Agent(Projects), Self::Agent(Chat))
            ) {
                return SplitTarget::ProjectAgent;
            }
        }
        SplitTarget::Navigate
    }

    pub fn module(self) -> ModuleKind {
        match self {
            #[cfg(feature = "agent")]
            Self::Agent(_) => ModuleKind::Agent,
            #[cfg(feature = "api")]
            Self::Api(_) => ModuleKind::Api,
            #[cfg(feature = "db")]
            Self::Db => ModuleKind::Db,
            #[cfg(feature = "markdown")]
            Self::Markdown => ModuleKind::Markdown,
            #[cfg(feature = "req")]
            Self::Requirements => ModuleKind::Requirements,
            #[cfg(feature = "review")]
            Self::Review => ModuleKind::Review,
            #[cfg(feature = "web")]
            Self::Web => ModuleKind::Web,
            #[cfg(feature = "apps")]
            Self::Apps => ModuleKind::Apps,
            #[cfg(all(feature = "vault", not(feature = "api")))]
            Self::Vault => ModuleKind::Vault,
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

pub fn nav_entries() -> &'static [NavEntry] {
    static ENTRIES: std::sync::LazyLock<Vec<NavEntry>> = std::sync::LazyLock::new(|| {
        glint_platform::collect_navigation(MODULES, Route::module)
            .expect("invalid built-in navigation")
            .into_iter()
            .map(|page| {
                let group = match page.route {
                    #[cfg(feature = "agent")]
                    Route::Agent(_) => NavGroup::Agent,
                    #[cfg(feature = "api")]
                    Route::Api(glint_api::Page::Mcp | glint_api::Page::Vault) => NavGroup::Tools,
                    #[cfg(feature = "api")]
                    Route::Api(_) => NavGroup::Api,
                    Route::Plugins | Route::Settings => NavGroup::Footer,
                    #[allow(unreachable_patterns)]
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
        #[cfg(all(feature = "agent", feature = "api"))]
        Route::Agent(glint_agent::Page::Vault) => Route::Api(glint_api::Page::Vault),
        #[cfg(all(feature = "agent", feature = "vault", not(feature = "api")))]
        Route::Agent(glint_agent::Page::Vault) => Route::Vault,
        #[cfg(all(feature = "agent", not(feature = "vault"), not(feature = "api")))]
        Route::Agent(glint_agent::Page::Vault) => Route::Settings,
        #[cfg(feature = "agent")]
        Route::Agent(glint_agent::Page::Settings) => Route::Settings,
        #[cfg(feature = "api")]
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
    ShowTabs,
    ToggleGitLog,
    ToggleTerminal,
    ToggleRailCustomizer,
    ToggleTheme,
}

pub struct Navigation {
    tabs_visible: bool,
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
            tabs_visible: false,
            route: default_home_route(),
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
    pub fn set_state(&mut self, route: Route, tabs_visible: bool, cx: &mut Context<Self>) {
        if self.route != route || self.tabs_visible != tabs_visible {
            self.tabs_visible = tabs_visible;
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
        let mut tools = group_items(NavGroup::Tools);
        tools.insert(0, NavigationItem::new("nav-tabs", "工作区标签页", Icon::Folders));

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

        let selected = if self.tabs_visible {
            "nav-tabs"
        } else {
            entry_for_route(self.route).id
        };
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
                    "nav-tabs" => cx.emit(Action::ShowTabs),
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
                #[cfg(feature = "agent")]
                "agent:chat",
                #[cfg(feature = "agent")]
                "agent:projects",
                #[cfg(feature = "agent")]
                "agent:partners",
                #[cfg(feature = "agent")]
                "agent:channels",
                #[cfg(feature = "agent")]
                "agent:calendar",
                #[cfg(feature = "agent")]
                "agent:workflows",
                #[cfg(feature = "api")]
                "api:requests",
                #[cfg(feature = "api")]
                "api:environments",
                #[cfg(feature = "api")]
                "api:proxies",
                #[cfg(feature = "api")]
                "api:history",
                #[cfg(feature = "api")]
                "api:mcp",
                #[cfg(feature = "db")]
                "db",
                #[cfg(feature = "markdown")]
                "markdown",
                #[cfg(feature = "req")]
                "requirements",
                #[cfg(feature = "review")]
                "review",
                #[cfg(feature = "web")]
                "web",
                #[cfg(feature = "apps")]
                "apps",
                #[cfg(feature = "api")]
                "api:vault",
                #[cfg(all(feature = "vault", not(feature = "api")))]
                "vault",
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
                #[cfg(feature = "agent")]
                (1, "agent:chat"),
                #[cfg(feature = "agent")]
                (2, "agent:projects"),
                #[cfg(feature = "api")]
                (3, "api:requests"),
                #[cfg(feature = "db")]
                (4, "db"),
                #[cfg(feature = "markdown")]
                (5, "markdown"),
                #[cfg(feature = "req")]
                (6, "requirements"),
                #[cfg(feature = "web")]
                (7, "web"),
                #[cfg(feature = "api")]
                (8, "api:vault"),
                #[cfg(all(feature = "vault", not(feature = "api")))]
                (8, "vault"),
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
        #[cfg(feature = "agent")]
        assert_eq!(ModuleKind::Agent.label(), "Agent");
        #[cfg(feature = "api")]
        assert_eq!(ModuleKind::Api.label(), "API 工作台");
        #[cfg(feature = "db")]
        assert_eq!(ModuleKind::Db.label(), "数据库管理");
    }

    #[cfg(all(feature = "agent", feature = "api", feature = "db", feature = "web"))]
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

    #[cfg(all(feature = "agent", feature = "api", feature = "db", feature = "web"))]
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
        #[allow(dead_code)]
        last: Option<Action>,
        _subscription: Subscription,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Keep every rail item clickable in the dispatch harness without scrolling.
            div().w(px(46.)).h(px(752.)).child(self.navigation.clone())
        }
    }

    #[cfg(all(
        feature = "agent",
        feature = "api",
        feature = "db",
        feature = "req",
        feature = "review",
        feature = "web",
        feature = "apps"
    ))]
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
            #[cfg(feature = "markdown")]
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
            ("nav-tabs", Action::ShowTabs),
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
    fn tabs_and_current_route_are_both_reachable_without_open_items(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, cx| {
            let navigation = cx.new(|_| Navigation::default());
            let subscription = cx.subscribe(&navigation, |host: &mut Harness, rail, action: &Action, cx| {
                host.last = Some(*action);
                rail.update(cx, |nav, cx| match action {
                    Action::ShowTabs => nav.set_state(nav.route, true, cx),
                    Action::Navigate(route) => nav.set_state(*route, false, cx),
                    _ => {}
                });
            });
            Harness {
                navigation,
                last: None,
                _subscription: subscription,
            }
        });
        for (selector, visible) in [("nav-tabs", true), ("nav-settings", false), ("nav-tabs", true)] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
            host.read_with(window, |host, cx| {
                let nav = host.navigation.read(cx);
                assert_eq!(nav.tabs_visible, visible);
                if !visible {
                    assert_eq!(nav.route, Route::Settings);
                }
            });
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
        #[cfg(feature = "agent")]
        assert!(window.debug_bounds("nav-agent").is_some());
        assert!(window.debug_bounds("nav-settings").is_some());
        assert!(window.debug_bounds("nav-db").is_none());
        assert!(window.debug_bounds("nav-plugins").is_none());
    }

    #[test]
    fn git_log_and_mcp_use_distinct_icons_and_enabled_slots_are_stable() {
        #[cfg(feature = "api")]
        {
            let mcp = nav_entries().iter().find(|e| e.id == "nav-mcp").unwrap();
            assert_ne!(mcp.icon, Icon::GitBranch);
        }
        for slot in 1..=9 {
            let expected = match slot {
                1 | 2 => cfg!(feature = "agent"),
                3 => cfg!(feature = "api"),
                4 => cfg!(feature = "db"),
                5 => cfg!(feature = "markdown"),
                6 => cfg!(feature = "review"),
                7 => cfg!(feature = "req"),
                8 => cfg!(feature = "web"),
                9 => true,
                _ => false,
            };
            assert_eq!(route_for_slot(slot).is_some(), expected, "slot {slot}");
        }
        assert!(route_for_slot(10).is_none());
        assert!(!is_toggleable_nav_id("nav-agent"));
        assert!(!is_toggleable_nav_id("nav-settings"));
        #[cfg(feature = "db")]
        assert!(is_toggleable_nav_id("nav-db"));
    }
}
