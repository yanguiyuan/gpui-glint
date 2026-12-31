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
}

impl ModuleDescriptor {
    const fn new(home: Route) -> Self {
        Self {
            home,
            split_fallback: Route::Agent(glint_agent::Page::Chat),
            window_title: None,
        }
    }
}

// Also defines the fallback order after moving a module to a separate window.
pub const MODULES: &[ModuleDescriptor] = &[
    ModuleDescriptor {
        home: Route::Agent(glint_agent::Page::Chat),
        split_fallback: Route::Db,
        window_title: Some("Agent"),
    },
    ModuleDescriptor {
        home: Route::Api(glint_api::Page::Requests),
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        window_title: Some("API 工作台"),
    },
    ModuleDescriptor {
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        ..ModuleDescriptor::new(Route::Db)
    },
    ModuleDescriptor::new(Route::Markdown),
    ModuleDescriptor::new(Route::Requirements),
    ModuleDescriptor::new(Route::Review),
    ModuleDescriptor::new(Route::Web),
    ModuleDescriptor::new(Route::Apps),
    ModuleDescriptor::new(Route::Plugins),
    ModuleDescriptor::new(Route::Settings),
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
    pub id: &'static str,
    pub saved_id: &'static str,
    pub icon: Icon,
    pub title: &'static str,
    pub keywords: &'static str,
    pub shortcut_slot: Option<u8>,
    pub route: Route,
    pub group: NavGroup,
    pub toggleable: bool,
}

pub const NAV_ENTRIES: &[NavEntry] = &[
    NavEntry {
        id: "nav-agent",
        icon: Icon::MessageCircle,
        title: "Agent 会话",
        keywords: "agent chat session conversation ai 对话 聊天 会话",
        shortcut_slot: Some(1),
        route: Route::Agent(glint_agent::Page::Chat),
        saved_id: "agent:chat",
        group: NavGroup::Agent,
        toggleable: false,
    },
    NavEntry {
        id: "nav-projects",
        icon: Icon::Box,
        title: "项目",
        keywords: "projects ide code files editor repo git 项目 代码 文件",
        shortcut_slot: Some(2),
        route: Route::Agent(glint_agent::Page::Projects),
        saved_id: "agent:projects",
        group: NavGroup::Agent,
        toggleable: true,
    },
    NavEntry {
        id: "nav-partners",
        icon: Icon::Users,
        title: "伙伴",
        keywords: "partners personas agents 伙伴 角色 助手",
        shortcut_slot: None,
        route: Route::Agent(glint_agent::Page::Partners),
        saved_id: "agent:partners",
        group: NavGroup::Agent,
        toggleable: true,
    },
    NavEntry {
        id: "nav-channels",
        icon: Icon::Radio,
        title: "频道",
        keywords: "channels wps im messaging 频道 消息 通知",
        shortcut_slot: None,
        route: Route::Agent(glint_agent::Page::Channels),
        saved_id: "agent:channels",
        group: NavGroup::Agent,
        toggleable: true,
    },
    NavEntry {
        id: "nav-calendar",
        icon: Icon::Calendar,
        title: "日程与定时任务",
        keywords: "calendar schedule cron timer 日程 定时 任务 计划",
        shortcut_slot: None,
        route: Route::Agent(glint_agent::Page::Calendar),
        saved_id: "agent:calendar",
        group: NavGroup::Agent,
        toggleable: true,
    },
    NavEntry {
        id: "nav-workflows",
        icon: Icon::Play,
        title: "工作流",
        keywords: "workflows automation pipeline 工作流 自动化 编排",
        shortcut_slot: None,
        route: Route::Agent(glint_agent::Page::Workflows),
        saved_id: "agent:workflows",
        group: NavGroup::Agent,
        toggleable: true,
    },
    NavEntry {
        id: "nav-api",
        icon: Icon::Send,
        title: "API 请求",
        keywords: "api http rest request websocket postman 接口 请求 调试",
        shortcut_slot: Some(3),
        route: Route::Api(glint_api::Page::Requests),
        saved_id: "api:requests",
        group: NavGroup::Api,
        toggleable: true,
    },
    NavEntry {
        id: "nav-environments",
        icon: Icon::Globe,
        title: "环境变量",
        keywords: "env environment variables 环境变量 变量 配置",
        shortcut_slot: None,
        route: Route::Api(glint_api::Page::Environments),
        saved_id: "api:environments",
        group: NavGroup::Api,
        toggleable: true,
    },
    NavEntry {
        id: "nav-proxies",
        icon: Icon::Shuffle,
        title: "代理管理",
        keywords: "proxy mock capture network 代理 抓包 网络",
        shortcut_slot: None,
        route: Route::Api(glint_api::Page::Proxies),
        saved_id: "api:proxies",
        group: NavGroup::Api,
        toggleable: true,
    },
    NavEntry {
        id: "nav-history",
        icon: Icon::Clock,
        title: "请求历史",
        keywords: "history log requests 历史 请求记录",
        shortcut_slot: None,
        route: Route::Api(glint_api::Page::History),
        saved_id: "api:history",
        group: NavGroup::Api,
        toggleable: true,
    },
    NavEntry {
        id: "nav-mcp",
        icon: Icon::Workflow,
        title: "MCP 调用历史",
        keywords: "mcp tools audit history 调用 历史 工具",
        shortcut_slot: None,
        route: Route::Api(glint_api::Page::Mcp),
        saved_id: "api:mcp",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-db",
        icon: Icon::Database,
        title: "数据库管理",
        keywords: "database db sql sqlite postgres mysql 数据库 查询 表",
        shortcut_slot: Some(4),
        route: Route::Db,
        saved_id: "db",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-markdown",
        icon: Icon::Markdown,
        title: "Markdown 文档",
        keywords: "markdown md docs notes editor 文档 笔记 编辑器",
        shortcut_slot: Some(5),
        route: Route::Markdown,
        saved_id: "markdown",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-req",
        icon: Icon::ClipboardCheck,
        title: "需求管理",
        keywords: "requirements issues tasks specs 需求 任务 工单",
        shortcut_slot: Some(6),
        route: Route::Requirements,
        saved_id: "requirements",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-review",
        icon: Icon::Shield,
        title: "代码审查",
        keywords: "code review cr lint rules diff audit 代码审查 规则 检视",
        shortcut_slot: None,
        route: Route::Review,
        saved_id: "review",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-web",
        icon: Icon::Compass,
        title: "AI 网页",
        keywords: "web browser webview sites 网页 浏览器",
        shortcut_slot: Some(7),
        route: Route::Web,
        saved_id: "web",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-apps",
        icon: Icon::Download,
        title: "应用管理",
        keywords: "apps tools xcode 命令行工具 mise winget homebrew python go rust nodejs bun java dotnet zig uv pnpm yarn git gh git-lfs lazygit jq yq ripgrep fd fzf bat eza zoxide starship neovim cmake ninja just shellcheck sqlite kubectl helm k9s terraform 应用 工具 安装 更新 卸载",
        shortcut_slot: None,
        route: Route::Apps,
        saved_id: "apps",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-vault",
        icon: Icon::Key,
        title: "密码箱",
        keywords: "vault password secrets credentials 密码箱 密钥 凭据",
        shortcut_slot: Some(8),
        route: Route::Api(glint_api::Page::Vault),
        saved_id: "api:vault",
        group: NavGroup::Tools,
        toggleable: true,
    },
    NavEntry {
        id: "nav-plugins",
        icon: Icon::Puzzle,
        title: "插件管理",
        keywords: "plugins extensions registry marketplace 插件 扩展",
        shortcut_slot: Some(9),
        route: Route::Plugins,
        saved_id: "plugins",
        group: NavGroup::Footer,
        toggleable: true,
    },
    NavEntry {
        id: "nav-settings",
        icon: Icon::Settings,
        title: "设置",
        keywords: "settings preferences config provider theme code review 审查 设置 偏好 模型 主题",
        shortcut_slot: None,
        route: Route::Settings,
        saved_id: "settings",
        group: NavGroup::Footer,
        toggleable: false,
    },
];

pub fn entry_for_route(route: Route) -> &'static NavEntry {
    let canonical = match route {
        Route::Agent(glint_agent::Page::Vault) => Route::Api(glint_api::Page::Vault),
        Route::Agent(glint_agent::Page::Settings) => Route::Settings,
        Route::Api(glint_api::Page::Plugins) => Route::Plugins,
        other => other,
    };
    NAV_ENTRIES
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
    NAV_ENTRIES
        .iter()
        .find(|entry| entry.shortcut_slot == Some(slot))
        .map(|entry| entry.route)
}

pub fn is_toggleable_nav_id(id: &str) -> bool {
    NAV_ENTRIES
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
            NAV_ENTRIES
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
                        if let Some(entry) = NAV_ENTRIES.iter().find(|entry| entry.id == id.as_ref())
                        {
                            cx.emit(Action::Navigate(entry.route));
                        }
                    }
                }),
            )
            .on_alt_select(cx.listener(|_, id: &gpui::SharedString, _, cx| {
                if let Some(entry) = NAV_ENTRIES.iter().find(|entry| entry.id == id.as_ref()) {
                    cx.emit(Action::OpenInSplit(entry.route));
                }
            }))
            .on_secondary_click({
                let entity = cx.entity().downgrade();
                move |id: &gpui::SharedString, position: gpui::Point<gpui::Pixels>, _, cx| {
                    if let Some(entry) = NAV_ENTRIES.iter().find(|entry| entry.id == id.as_ref()) {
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
        for entry in NAV_ENTRIES {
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
            (
                "nav-plugins",
                Action::Navigate(Route::Plugins),
            ),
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
            (
                "nav-settings",
                Action::Navigate(Route::Settings),
            ),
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
        let mcp = NAV_ENTRIES.iter().find(|e| e.id == "nav-mcp").unwrap();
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
