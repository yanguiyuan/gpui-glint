//! Adapter implementing `glint_ide::bridge::AgentBridge` for `AgentWorkspace`.

use crate::AgentWorkspace;
use glint_ide::bridge::{AgentBridge, AgentBridgeHandle};
use gpui::{App, WeakEntity, Window};
use gpui_glint::components::DocumentTocStyle;
use std::rc::Rc;

pub(crate) struct WorkspaceAgentBridge {
    owner: WeakEntity<AgentWorkspace>,
}

impl WorkspaceAgentBridge {
    pub(crate) fn new(owner: WeakEntity<AgentWorkspace>) -> AgentBridgeHandle {
        Rc::new(Self { owner })
    }
}

impl AgentBridge for WorkspaceAgentBridge {
    fn send_context_to_chat(&self, label: String, content: String, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.send_context_to_chat(label, content, cx);
        });
    }

    fn hide_bottom_terminal(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.hide_bottom_terminal_immediately();
            cx.notify();
        });
    }

    fn open_bottom_terminal(&self, window: &mut Window, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.terminal_ui.bottom = true;
            host.open_project_terminal(window, cx);
        });
    }

    fn on_toc_style_changed(&self, style: DocumentTocStyle, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.history.toc_style = style;
            host.apply_toc_style(cx);
            host.save(cx);
        });
    }

    fn notify_host(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |_, cx| cx.notify());
    }
}
