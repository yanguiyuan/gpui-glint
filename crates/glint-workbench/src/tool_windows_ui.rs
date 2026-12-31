//! Built-in business tool window adapters (API Collections, API History,
//! Project Terminal, Git Log) registered into `glint_workbench_core::dock::DockLayout`.

use crate::Workbench;
#[cfg(feature = "api")]
use crate::tab_bar_ui;
use glint_platform::dock::ToolWindowHandle;
#[cfg(any(feature = "api", feature = "agent"))]
use glint_platform::snapshot::DockSide;
use glint_workbench_core::dock::DockLayout;
#[cfg(feature = "api")]
use gpui::{
    AnyView, App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window,
    div, px, rgb,
};
#[cfg(not(feature = "api"))]
use gpui::{
    AnyView, App, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    WeakEntity, Window, div, px, rgb,
};
#[cfg(all(feature = "agent", not(feature = "api")))]
use gpui::{AppContext, Entity};

#[allow(dead_code)]
pub const TOOL_API_COLLECTIONS: &str = "api.collections";
#[allow(dead_code)]
pub const TOOL_API_HISTORY: &str = "api.history";
#[allow(dead_code)]
pub const TOOL_PROJECT_TERMINAL: &str = "tool.terminal";
#[allow(dead_code)]
pub const TOOL_GIT_LOG: &str = "tool.git_log";

#[cfg(feature = "api")]
struct ApiCollectionsToolView {
    api: Entity<glint_api::ApiView>,
    workbench: WeakEntity<Workbench>,
}

#[cfg(feature = "api")]
impl Render for ApiCollectionsToolView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let summaries = self.api.read(cx).collection_request_summaries();
        let workbench = self.workbench.clone();

        if summaries.is_empty() {
            return div()
                .id("dock-api-collections-list")
                .size_full()
                .p(px(12.))
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .child("暂无已保存的 API 请求");
        }

        let rows = summaries.into_iter().enumerate().map(|(idx, item)| {
            let wb_weak = workbench.clone();
            let workspace = item.workspace.clone();
            let request_id = item.request_id.clone();
            let name = item.name.clone();
            let method = item.method.clone();
            let url = item.url.clone();
            let subtitle = if item.collection.is_empty() {
                item.url.clone()
            } else {
                format!("{} · {}", item.collection, item.url)
            };
            div()
                .id(("dock-api-collection-row", idx))
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if event.click_count >= 2 {
                        let _ = wb_weak.update(cx, |wb, cx| {
                            tab_bar_ui::open_api_request_tab(
                                wb,
                                crate::items::ApiRequestTarget {
                                    workspace: &workspace,
                                    request_id: &request_id,
                                    name: &name,
                                    method: &method,
                                    url: &url,
                                },
                                window,
                                cx,
                            );
                        });
                    }
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.accent))
                                .child(item.method),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(item.name),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .truncate()
                        .child(subtitle),
                )
        });

        div()
            .id("dock-api-collections-list")
            .size_full()
            .p(px(8.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(rows)
    }
}

#[cfg(feature = "api")]
struct ApiHistoryToolView {
    api: Entity<glint_api::ApiView>,
    workbench: WeakEntity<Workbench>,
}

#[cfg(feature = "api")]
impl Render for ApiHistoryToolView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let summaries = self.api.read(cx).recent_history_summaries(40);
        let workbench = self.workbench.clone();

        if summaries.is_empty() {
            return div()
                .id("dock-api-history-list")
                .size_full()
                .p(px(12.))
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .child("暂无请求执行历史");
        }

        let rows = summaries.into_iter().enumerate().map(|(idx, item)| {
            let wb_weak = workbench.clone();
            let workspace = item.workspace.clone();
            let request_id = item.request_id.clone();
            let name = item.name.clone();
            let method = item.method.clone();
            let url = item.url.clone();
            let meta = format!("{} · {}", item.status_label, item.time);
            div()
                .id(("dock-api-history-row", idx))
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if event.click_count >= 2 {
                        let _ = wb_weak.update(cx, |wb, cx| {
                            tab_bar_ui::open_api_request_tab(
                                wb,
                                crate::items::ApiRequestTarget {
                                    workspace: &workspace,
                                    request_id: &request_id,
                                    name: &name,
                                    method: &method,
                                    url: &url,
                                },
                                window,
                                cx,
                            );
                        });
                    }
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.accent))
                                .child(item.method),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(item.name),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .truncate()
                        .child(meta),
                )
        });

        div()
            .id("dock-api-history-list")
            .size_full()
            .p(px(8.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(rows)
    }
}

#[allow(dead_code)]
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

#[allow(dead_code)]
pub(crate) struct BuiltInToolWindow {
    id: &'static str,
    title: SharedString,
    view: AnyView,
    running_check: Option<Box<dyn Fn(&App) -> bool>>,
    on_terminate: Option<Box<dyn Fn(&mut App)>>,
}

impl BuiltInToolWindow {
    #[allow(dead_code)]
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
    workbench: WeakEntity<Workbench>,
    #[cfg(feature = "api")] api: Entity<glint_api::ApiView>,
    #[cfg(feature = "agent")] agent: Entity<glint_agent::AgentWorkspace>,
    cx: &mut App,
) {
    let _ = (&docks, &workbench, &cx);
    #[cfg(feature = "api")]
    {
        let collections_view: AnyView = cx
            .new(|_| ApiCollectionsToolView {
                api: api.clone(),
                workbench: workbench.clone(),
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

        let history_view: AnyView = cx
            .new(|_| ApiHistoryToolView { api, workbench })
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
    }
    #[cfg(feature = "ide")]
    {
        docks.dock_tool(
            DockSide::Left,
            Box::new(glint_ide::items::ProjectTreeToolWindow::new("当前工作区", cx)),
        );
        docks.dock_tool(
            DockSide::Left,
            Box::new(glint_ide::items::GitToolWindow::new("Git 变更", cx)),
        );
    }

    #[cfg(feature = "agent")]
    {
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
}
