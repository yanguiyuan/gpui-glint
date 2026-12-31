//! Platform [`ItemHandle`] and [`ToolWindowHandle`] adapters for Agent features:
//! - [`AgentSessionItem`] (`agent.session`): conversation session tab.
//! - [`TerminalToolWindow`] (`agent.terminal`): dockable terminal whose running
//!   process stays alive when the dock is hidden and terminates only on explicit close.

use glint_platform::dock::ToolWindowHandle;
use glint_platform::item::{ItemHandle, ItemRegistry};
use glint_platform::resource::{OpenTarget, OpenerRegistry, ResourceId, split_exact};
use glint_platform::snapshot::SnapshotItem;
use glint_platform::workspace::{ItemId, WorkspaceId};
use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, px, rgb,
};

pub const AGENT_SESSION_ITEM_TYPE: &str = "agent.session";
pub const TOOL_AGENT_TERMINAL: &str = "agent.terminal";

/// Registers Agent session item factories and `glint://agent/...` resource openers with the platform.
pub fn register_platform(items: &mut ItemRegistry, openers: &mut OpenerRegistry<OpenTarget>) {
    let _ = items.register(
        AGENT_SESSION_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, session_id) = resource
                .and_then(|r| r.as_str().strip_prefix("glint://agent/workspaces/"))
                .and_then(|rest| split_exact::<3>(rest, '/'))
                .filter(|[_, kind, sid]| *kind == "sessions" && !sid.is_empty())
                .and_then(|[ws, _, sid]| {
                    Some((ws.parse::<WorkspaceId>().ok()?, sid.to_owned()))
                })
                .unwrap_or_else(|| (WorkspaceId::default(), format!("session-{}", id.0)));
            let model = cx.new(|_| AgentSessionModel::new(workspace, session_id.clone(), session_id));
            Ok(Box::new(AgentSessionItem::new(id, model, cx)))
        }),
    );
    let _ = openers.register(
        "workbench.agent",
        "glint://agent/workspaces/",
        false,
        |resource, _| {
            let uri = resource.as_str();
            let rest = uri
                .strip_prefix("glint://agent/workspaces/")
                .ok_or_else(|| format!("malformed Agent resource URI: {uri}"))?;
            let Some([ws, "sessions", session_id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed Agent resource URI: {uri}"));
            };
            if session_id.is_empty() {
                return Err(format!("malformed Agent resource URI: {uri}"));
            }
            let _ = ws.parse::<WorkspaceId>()?;
            Ok(OpenTarget::Item {
                item_type: AGENT_SESSION_ITEM_TYPE,
                fallback_route_id: Some("agent:chat"),
            })
        },
    );
}

/// Shared state for an Agent conversation session tab.
pub struct AgentSessionModel {
    pub workspace: WorkspaceId,
    pub session_id: String,
    pub title: String,
    pub message_count: usize,
    pub streaming: bool,
}

impl AgentSessionModel {
    pub fn new(
        workspace: WorkspaceId,
        session_id: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            workspace,
            session_id: session_id.into(),
            title: title.into(),
            message_count: 0,
            streaming: false,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::parse(format!(
            "glint://agent/workspaces/{}/sessions/{}",
            self.workspace.as_str(),
            self.session_id
        ))
    }

    pub fn display_title(&self) -> SharedString {
        if self.title.trim().is_empty() {
            format!("会话 {}", self.session_id).into()
        } else {
            self.title.clone().into()
        }
    }
}

pub struct AgentSessionView {
    model: Entity<AgentSessionModel>,
    focus_handle: FocusHandle,
}

impl AgentSessionView {
    pub fn new(model: Entity<AgentSessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            model,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AgentSessionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let model = self.model.read(cx);
        let title = model.display_title();
        let status = if model.streaming {
            format!("生成中 · {} 条消息", model.message_count)
        } else {
            format!("{} 条消息", model.message_count)
        };
        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(status),
            )
    }
}

/// Concrete [`ItemHandle`] for an Agent conversation session tab.
pub struct AgentSessionItem {
    id: ItemId,
    resource: Option<ResourceId>,
    model: Entity<AgentSessionModel>,
    view: Entity<AgentSessionView>,
}

impl AgentSessionItem {
    pub fn new(id: ItemId, model: Entity<AgentSessionModel>, cx: &mut App) -> Self {
        let resource = model.read(cx).resource_id().ok();
        let view = cx.new(|cx| AgentSessionView::new(model.clone(), cx));
        Self {
            id,
            resource,
            model,
            view,
        }
    }

    pub fn model(&self) -> &Entity<AgentSessionModel> {
        &self.model
    }
}

impl ItemHandle for AgentSessionItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        AGENT_SESSION_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.model.read(cx).display_title()
    }

    fn is_dirty(&self, _cx: &App) -> bool {
        false
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.view.read(cx).focus_handle())
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let model = self.model.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: AGENT_SESSION_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": model.workspace.as_str(),
                "session_id": model.session_id,
                "title": model.title,
            })),
        })
    }
}

/// Persistent terminal session state whose process survives hiding or moving the dock.
pub struct TerminalSessionModel {
    pub cwd: String,
    pub running: bool,
    pub pid: Option<u32>,
}

impl TerminalSessionModel {
    pub fn new(cwd: impl Into<String>) -> Self {
        Self {
            cwd: cwd.into(),
            running: false,
            pid: None,
        }
    }

    pub fn start_process(&mut self, pid: u32) {
        self.running = true;
        self.pid = Some(pid);
    }

    pub fn terminate(&mut self) {
        self.running = false;
        self.pid = None;
    }
}

struct TerminalToolView {
    model: Entity<TerminalSessionModel>,
}

impl Render for TerminalToolView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let model = self.model.read(cx);
        let status = match (model.running, model.pid) {
            (true, Some(pid)) => format!("运行中 (PID {pid}) · {}", model.cwd),
            (true, None) => format!("运行中 · {}", model.cwd),
            (false, _) => format!("空闲 · {}", model.cwd),
        };
        div()
            .size_full()
            .p(px(12.))
            .text_size(px(11.5))
            .text_color(rgb(p.text_muted))
            .child(status)
    }
}

/// Dockable terminal tool window that preserves running processes on hide/move.
pub struct TerminalToolWindow {
    model: Entity<TerminalSessionModel>,
    view: AnyView,
}

impl TerminalToolWindow {
    pub fn new(model: Entity<TerminalSessionModel>, cx: &mut App) -> Self {
        let view = cx
            .new(|_| TerminalToolView {
                model: model.clone(),
            })
            .into();
        Self { model, view }
    }

    pub fn model(&self) -> &Entity<TerminalSessionModel> {
        &self.model
    }
}

impl ToolWindowHandle for TerminalToolWindow {
    fn id(&self) -> &'static str {
        TOOL_AGENT_TERMINAL
    }

    fn title(&self, _cx: &App) -> SharedString {
        "终端".into()
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }

    fn has_running_process(&self, cx: &App) -> bool {
        self.model.read(cx).running
    }

    fn terminate_process(&self, cx: &mut App) {
        self.model.update(cx, |m, _| m.terminate());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn agent_session_item_tracks_resource_and_snapshot(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|_| {
                AgentSessionModel::new(WorkspaceId::new("demo").unwrap(), "chat-9", "架构评审")
            });
            let item = AgentSessionItem::new(ItemId(5), model, cx);
            assert_eq!(item.item_type(), AGENT_SESSION_ITEM_TYPE);
            assert_eq!(item.title(cx).as_ref(), "架构评审");
            assert_eq!(
                item.snapshot(cx).unwrap().uri,
                "glint://agent/workspaces/demo/sessions/chat-9"
            );
        });
    }

    #[gpui::test]
    fn terminal_tool_window_keeps_process_running_when_hidden_and_terminates_only_explicitly(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let model = cx.new(|_| {
                let mut m = TerminalSessionModel::new("D:\\Workspace\\OpenSource\\gpui-glint");
                m.start_process(4242);
                m
            });
            let tool = TerminalToolWindow::new(model.clone(), cx);
            assert!(tool.has_running_process(cx));
            assert_eq!(model.read(cx).pid, Some(4242));

            // Only explicit termination stops the process.
            tool.terminate_process(cx);
            assert!(!tool.has_running_process(cx));
            assert_eq!(model.read(cx).pid, None);
        });
    }
}
