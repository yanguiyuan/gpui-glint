mod host;
#[cfg(test)]
mod tests;

use super::*;
use gpui_glint::components::{
    BackgroundTask, BackgroundTaskInbox, BackgroundTaskState, BackgroundTasksMenu,
};

const SERVER_PREFIX: &str = "language-server:";

/// Aggregation and notifications stay active even when the workbench owns the menu.
pub(super) struct BackgroundTasksHost {
    pub(super) host: bool,
    pub(super) view: Entity<BackgroundTasksView>,
    inbox: std::cell::RefCell<BackgroundTaskInbox>,
    refresh: Option<Task<()>>,
    subscription: Option<Subscription>,
}

impl BackgroundTasksHost {
    pub(super) fn new(cx: &mut Context<AgentWorkspace>) -> Self {
        Self {
            host: false,
            view: cx.new(|_| BackgroundTasksView::default()),
            inbox: Default::default(),
            refresh: None,
            subscription: None,
        }
    }
}

enum BackgroundTasksEvent {
    Opened,
    Selected(String),
}

#[derive(Default)]
pub(super) struct BackgroundTasksView {
    open: bool,
    tasks: Vec<BackgroundTask>,
}

impl gpui::EventEmitter<BackgroundTasksEvent> for BackgroundTasksView {}

impl BackgroundTasksView {
    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        if open {
            cx.emit(BackgroundTasksEvent::Opened);
        }
        cx.notify();
    }

    fn set_tasks(&mut self, tasks: Vec<BackgroundTask>, cx: &mut Context<Self>) -> bool {
        if self.tasks == tasks {
            return false;
        }
        self.tasks = tasks;
        cx.notify();
        true
    }
}

impl Render for BackgroundTasksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let select = cx.weak_entity();
        let toggle = select.clone();
        BackgroundTasksMenu::new(self.tasks.clone())
            .theme(gpui_glint::theme::active_theme(cx))
            .open(self.open)
            .on_select(move |id, _, cx| {
                let _ = select.update(cx, |_, cx| {
                    cx.emit(BackgroundTasksEvent::Selected(id.to_owned()))
                });
            })
            .on_open_change(move |open, _, cx| {
                let _ = toggle.update(cx, |view, cx| view.set_open(open, cx));
            })
            .render()
    }
}
