//! Narrow host-bridge trait decoupling IDE views (`ProjectFiles`, editors, diff views)
//! from `AgentWorkspace` so IDE capabilities can run independently without `glint-agent`.

use gpui::{App, Window};
use gpui_glint::components::DocumentTocStyle;
use std::rc::Rc;

/// Narrow interface through which IDE views collaborate with an optional Agent host.
pub trait AgentBridge: 'static {
    /// Send a file, selection, or diff snippet to the Agent conversation composer.
    fn send_context_to_chat(&self, label: String, content: String, cx: &mut App);

    /// Hide the host's bottom terminal when the IDE opens a competing bottom drawer (e.g. Git log).
    fn hide_bottom_terminal(&self, cx: &mut App);

    /// Open or focus the host's bottom terminal.
    fn open_bottom_terminal(&self, window: &mut Window, cx: &mut App);

    /// Persist a Markdown TOC style change triggered from an IDE preview tab.
    fn on_toc_style_changed(&self, style: DocumentTocStyle, cx: &mut App);

    /// Notify the host workspace to re-render after an IDE panel state transition.
    fn notify_host(&self, cx: &mut App);
}

pub type AgentBridgeHandle = Rc<dyn AgentBridge>;

/// No-op bridge for standalone IDE mode or when AI collaboration is disabled.
#[derive(Default)]
pub struct NoopAgentBridge;

impl AgentBridge for NoopAgentBridge {
    fn send_context_to_chat(&self, _label: String, _content: String, _cx: &mut App) {}
    fn hide_bottom_terminal(&self, _cx: &mut App) {}
    fn open_bottom_terminal(&self, _window: &mut Window, _cx: &mut App) {}
    fn on_toc_style_changed(&self, _style: DocumentTocStyle, _cx: &mut App) {}
    fn notify_host(&self, _cx: &mut App) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct RecordingBridge {
        events: Rc<RefCell<Vec<String>>>,
    }

    impl AgentBridge for RecordingBridge {
        fn send_context_to_chat(&self, label: String, content: String, _cx: &mut App) {
            self.events
                .borrow_mut()
                .push(format!("chat:{label}:{}", content.len()));
        }
        fn hide_bottom_terminal(&self, _cx: &mut App) {
            self.events.borrow_mut().push("hide_term".into());
        }
        fn open_bottom_terminal(&self, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("open_term".into());
        }
        fn on_toc_style_changed(&self, _style: DocumentTocStyle, _cx: &mut App) {
            self.events.borrow_mut().push("toc".into());
        }
        fn notify_host(&self, _cx: &mut App) {
            self.events.borrow_mut().push("notify".into());
        }
    }

    #[test]
    fn noop_and_recording_bridges_implement_handle() {
        let noop: AgentBridgeHandle = Rc::new(NoopAgentBridge);
        let events = Rc::new(RefCell::new(Vec::new()));
        let rec: AgentBridgeHandle = Rc::new(RecordingBridge {
            events: events.clone(),
        });
        assert!(Rc::strong_count(&noop) == 1);
        assert!(Rc::strong_count(&rec) == 1);
        assert!(events.borrow().is_empty());
    }
}
