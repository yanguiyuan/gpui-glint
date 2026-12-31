//! Dock contributions backed by the existing project workspace.
//! The project owns the PTYs. Detaching a status view never tears down a shell.
use crate::AgentWorkspace;
use glint_platform::{dock::ToolWindowHandle, snapshot::DockSide};
use gpui::{
    AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, px, rgb,
};

pub const TOOL_PROJECT_TERMINAL: &str = "tool.terminal";
pub const TOOL_GIT_LOG: &str = "tool.git_log";

#[derive(Clone, Copy)]
enum ProjectTool {
    Terminal,
    GitLog,
}

impl ProjectTool {
    fn title(self) -> &'static str {
        match self {
            Self::Terminal => "项目终端",
            Self::GitLog => "Git 日志",
        }
    }

    fn status(self, agent: &AgentWorkspace, cx: &App) -> &'static str {
        match self {
            Self::Terminal if agent.project_terminal_running(cx) => "终端进程运行中",
            Self::Terminal if agent.project_terminal_open() => "终端已打开（空闲）",
            Self::Terminal => "终端未启动",
            Self::GitLog if agent.project_git_log_open(cx) => "Git 日志面板已激活",
            Self::GitLog => "点击底栏展开 Git 日志",
        }
    }
}

struct ProjectToolView {
    tool: ProjectTool,
    status: &'static str,
}

impl Render for ProjectToolView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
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
                    .child(self.tool.title()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(self.status),
            )
    }
}

struct ProjectToolWindow {
    tool: ProjectTool,
    agent: Entity<AgentWorkspace>,
    view: Entity<ProjectToolView>,
}

impl ToolWindowHandle for ProjectToolWindow {
    fn id(&self) -> &'static str {
        match self.tool {
            ProjectTool::Terminal => TOOL_PROJECT_TERMINAL,
            ProjectTool::GitLog => TOOL_GIT_LOG,
        }
    }

    fn title(&self, _cx: &App) -> SharedString {
        self.tool.title().into()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn has_running_process(&self, cx: &App) -> bool {
        matches!(self.tool, ProjectTool::Terminal)
            && self.agent.read(cx).project_terminal_running(cx)
    }
}

pub fn register_tool_windows(
    agent: Entity<AgentWorkspace>,
    cx: &mut App,
    mut register: impl FnMut(DockSide, Box<dyn ToolWindowHandle>),
) {
    for tool in [ProjectTool::Terminal, ProjectTool::GitLog] {
        let view = cx.new(|cx: &mut Context<ProjectToolView>| {
            cx.observe(&agent, |view, agent, cx| {
                let status = view.tool.status(agent.read(cx), cx);
                if status != view.status {
                    view.status = status;
                    cx.notify();
                }
            })
            .detach();
            ProjectToolView {
                tool,
                status: tool.status(agent.read(cx), cx),
            }
        });
        register(
            DockSide::Bottom,
            Box::new(ProjectToolWindow {
                tool,
                agent: agent.clone(),
                view,
            }),
        );
    }
}
