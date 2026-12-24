use gpui::{Context, EventEmitter, Window, prelude::*};
use gpui_glint::{components::Icon, theme::ThemePreset};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Api(glint_api::Page),
    Agent(glint_agent::Page),
    Db,
    Markdown,
    Requirements,
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Navigate(Route),
    ToggleGitLog,
    ToggleTerminal,
    ToggleTheme,
}

pub struct Navigation {
    route: Route,
    theme: ThemePreset,
    git_log_open: bool,
    terminal_open: bool,
    terminal_running: bool,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            route: Route::Agent(glint_agent::Page::Chat),
            theme: ThemePreset::Moonstone,
            git_log_open: false,
            terminal_open: false,
            terminal_running: false,
        }
    }
}

impl EventEmitter<Action> for Navigation {}

impl Navigation {
    pub fn set_state(&mut self, route: Route, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.route != route || self.theme != theme {
            self.route = route;
            self.theme = theme;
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
}

impl Render for Navigation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use glint_agent::Page as Agent;
        use glint_api::Page as Api;
        use gpui_glint::components::{NavigationGroup, NavigationItem, NavigationRail};
        let routes = [
            (
                "nav-agent",
                Icon::MessageCircle,
                "Agent 会话",
                Route::Agent(Agent::Chat),
            ),
            (
                "nav-partners",
                Icon::Users,
                "伙伴",
                Route::Agent(Agent::Partners),
            ),
            (
                "nav-channels",
                Icon::Radio,
                "频道",
                Route::Agent(Agent::Channels),
            ),
            (
                "nav-calendar",
                Icon::Calendar,
                "日程与定时任务",
                Route::Agent(Agent::Calendar),
            ),
            (
                "nav-workflows",
                Icon::Play,
                "工作流",
                Route::Agent(Agent::Workflows),
            ),
            ("nav-api", Icon::Send, "API 请求", Route::Api(Api::Requests)),
            (
                "nav-environments",
                Icon::Globe,
                "环境变量",
                Route::Api(Api::Environments),
            ),
            (
                "nav-proxies",
                Icon::Shuffle,
                "代理管理",
                Route::Api(Api::Proxies),
            ),
            (
                "nav-history",
                Icon::Clock,
                "请求历史",
                Route::Api(Api::History),
            ),
            (
                "nav-mcp",
                Icon::Workflow,
                "MCP 调用历史",
                Route::Api(Api::Mcp),
            ),
            ("nav-db", Icon::Database, "数据库管理", Route::Db),
            (
                "nav-markdown",
                Icon::Markdown,
                "Markdown 文档",
                Route::Markdown,
            ),
            (
                "nav-req",
                Icon::ClipboardCheck,
                "需求管理",
                Route::Requirements,
            ),
            ("nav-web", Icon::Compass, "AI 网页", Route::Web),
            ("nav-vault", Icon::Key, "密码箱", Route::Api(Api::Vault)),
            (
                "nav-plugins",
                Icon::Puzzle,
                "插件管理",
                Route::Api(Api::Plugins),
            ),
            (
                "nav-settings",
                Icon::Settings,
                "Agent 设置",
                Route::Agent(Agent::Settings),
            ),
        ];
        let item = |(id, icon, title, _): &(&'static str, Icon, &'static str, Route)| {
            NavigationItem::new(*id, *title, *icon)
        };
        let mut agent: Vec<_> = routes[..3].iter().map(item).collect();
        agent.insert(1, NavigationItem::new("nav-projects", "项目", Icon::Box));
        agent.push(item(&routes[3]));
        agent.push(item(&routes[4]));
        let tools: Vec<_> = routes[9..15].iter().map(item).collect();
        let git_log_item = NavigationItem::new("nav-git-log", "底部 Git 日志", Icon::Workflow)
            .active(self.git_log_open);
        let terminal_item = NavigationItem::new("nav-terminal", "项目终端", Icon::Shell)
            .active(self.terminal_open)
            .status_dot(self.terminal_running.then_some(self.theme.tokens().success));
        let footer = vec![
            git_log_item,
            terminal_item,
            item(&routes[15]),
            item(&routes[16]),
            NavigationItem::new("nav-theme", "切换明暗主题", Icon::HalfCircle),
        ];
        let selected = if self.route == Route::Agent(Agent::Projects) {
            "nav-projects"
        } else {
            routes
                .iter()
                .find(|(_, _, _, route)| *route == self.route)
                .map(|entry| entry.0)
                .unwrap_or("nav-agent")
        };
        NavigationRail::new([])
            .groups([
                NavigationGroup::new("nav-agent", agent),
                NavigationGroup::new("nav-api-agent", routes[5..9].iter().map(item)),
                NavigationGroup::new("nav-tools", tools),
            ])
            .footer_group(NavigationGroup::new("nav-common", footer))
            .selected(selected)
            .theme(self.theme)
            .on_select(
                cx.listener(move |_, id: &gpui::SharedString, _, cx| match id.as_ref() {
                    "nav-projects" => cx.emit(Action::Navigate(Route::Agent(Agent::Projects))),
                    "nav-git-log" => cx.emit(Action::ToggleGitLog),
                    "nav-terminal" => cx.emit(Action::ToggleTerminal),
                    "nav-theme" => cx.emit(Action::ToggleTheme),
                    _ => {
                        if let Some((_, _, _, route)) =
                            routes.iter().find(|(entry, _, _, _)| *entry == id.as_ref())
                        {
                            cx.emit(Action::Navigate(*route));
                        }
                    }
                }),
            )
            .render(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Entity, Subscription, div, px};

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
                Action::Navigate(Route::Api(glint_api::Page::Plugins)),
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
            ("nav-web", Action::Navigate(Route::Web)),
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
                Action::Navigate(Route::Agent(glint_agent::Page::Settings)),
            ),
            (
                "nav-vault",
                Action::Navigate(Route::Api(glint_api::Page::Vault)),
            ),
            ("nav-terminal", Action::ToggleTerminal),
            ("nav-theme", Action::ToggleTheme),
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
            host.read_with(window, |host, _| assert_eq!(host.last, Some(action)));
        }
    }
}
