//! Built-in business tool window adapters (API Collections, API History,
//! Project Terminal, Git Log) registered into `glint_workbench_core::dock::DockLayout`.

use glint_platform::dock::ToolWindowHandle;
use glint_platform::snapshot::DockSide;
use glint_workbench_core::dock::DockLayout;
use gpui::{
    AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, px, rgb,
};

pub const TOOL_API_COLLECTIONS: &str = "api.collections";
pub const TOOL_API_HISTORY: &str = "api.history";
pub const TOOL_PROJECT_TERMINAL: &str = "tool.terminal";
pub const TOOL_GIT_LOG: &str = "tool.git_log";

struct ToolBridgeView {
    title: SharedString,
    status: Box<dyn Fn(&App) -> String>,
}

impl Render for ToolBridgeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let summary = (self.status)(cx);
        div()
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(summary),
            )
    }
}

pub(crate) struct BuiltInToolWindow {
    id: &'static str,
    title: SharedString,
    view: AnyView,
    running_check: Option<Box<dyn Fn(&App) -> bool>>,
    on_terminate: Option<Box<dyn Fn(&mut App)>>,
}

impl BuiltInToolWindow {
    pub(crate) fn new(
        id: &'static str,
        title: impl Into<SharedString>,
        view: AnyView,
        running_check: Option<Box<dyn Fn(&App) -> bool>>,
        on_terminate: Option<Box<dyn Fn(&mut App)>>,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            view,
            running_check,
            on_terminate,
        }
    }
}

impl ToolWindowHandle for BuiltInToolWindow {
    fn id(&self) -> &'static str {
        self.id
    }

    fn title(&self, _cx: &App) -> SharedString {
        self.title.clone()
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }

    fn has_running_process(&self, cx: &App) -> bool {
        self.running_check.as_ref().is_some_and(|check| check(cx))
    }

    fn terminate_process(&self, cx: &mut App) {
        if let Some(terminate) = &self.on_terminate {
            terminate(cx);
        }
    }
}

/// Register the four built-in business tool windows into `DockLayout`:
/// - Left dock: API Collections (`api.collections`), API History (`api.history`)
/// - Bottom dock: Project Terminal (`tool.terminal`), Git Log (`tool.git_log`)
pub(crate) fn register_builtin_tool_windows(
    docks: &mut DockLayout,
    api: Entity<glint_api::ApiView>,
    agent: Entity<glint_agent::AgentWorkspace>,
    cx: &mut App,
) {
    let api_for_collections = api.clone();
    let collections_view: AnyView = cx
        .new(|_| ToolBridgeView {
            title: "集合".into(),
            status: Box::new(move |cx| {
                format!("API 页面: {:?}", api_for_collections.read(cx).page())
            }),
        })
        .into();
    docks.dock_tool(
        DockSide::Left,
        Box::new(BuiltInToolWindow::new(
            TOOL_API_COLLECTIONS,
            "集合",
            collections_view,
            None,
            None,
        )),
    );

    let api_for_history = api;
    let history_view: AnyView = cx
        .new(|_| ToolBridgeView {
            title: "历史".into(),
            status: Box::new(move |cx| format!("API 页面: {:?}", api_for_history.read(cx).page())),
        })
        .into();
    docks.dock_tool(
        DockSide::Left,
        Box::new(BuiltInToolWindow::new(
            TOOL_API_HISTORY,
            "历史",
            history_view,
            None,
            None,
        )),
    );

    let agent_for_term_status = agent.clone();
    let terminal_view: AnyView = cx
        .new(|_| ToolBridgeView {
            title: "项目终端".into(),
            status: Box::new(move |cx| {
                let agent_ref = agent_for_term_status.read(cx);
                if agent_ref.project_terminal_running(cx) {
                    "终端进程运行中".to_owned()
                } else if agent_ref.project_terminal_open() {
                    "终端已打开（空闲）".to_owned()
                } else {
                    "终端未启动".to_owned()
                }
            }),
        })
        .into();
    let agent_for_term_running = agent.clone();
    docks.dock_tool(
        DockSide::Bottom,
        Box::new(BuiltInToolWindow::new(
            TOOL_PROJECT_TERMINAL,
            "项目终端",
            terminal_view,
            Some(Box::new(move |cx| {
                agent_for_term_running.read(cx).project_terminal_running(cx)
            })),
            None,
        )),
    );

    let agent_for_git = agent;
    let git_log_view: AnyView = cx
        .new(|_| ToolBridgeView {
            title: "Git 日志".into(),
            status: Box::new(move |cx| {
                if agent_for_git.read(cx).project_git_log_open(cx) {
                    "Git 日志面板已激活".to_owned()
                } else {
                    "点击底栏展开 Git 日志".to_owned()
                }
            }),
        })
        .into();
    docks.dock_tool(
        DockSide::Bottom,
        Box::new(BuiltInToolWindow::new(
            TOOL_GIT_LOG,
            "Git 日志",
            git_log_view,
            None,
            None,
        )),
    );
}
