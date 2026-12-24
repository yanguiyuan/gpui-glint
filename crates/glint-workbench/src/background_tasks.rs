use super::*;
use gpui_glint::components::{BackgroundTask, BackgroundTasksMenu};

type TaskSignature = (Vec<(String, gpui_glint::components::BackgroundTaskState, String)>, ThemePreset);

pub(super) struct Tasks {
    api: gpui::WeakEntity<glint_api::Workbench>,
    agent: gpui::WeakEntity<glint_agent::AgentWorkspace>,
    owner: gpui::WeakEntity<Workbench>,
    open: bool,
    last_signature: Option<TaskSignature>,
    _subscriptions: Vec<Subscription>,
}
impl Tasks {
    fn snapshot_signature(&self, cx: &App) -> TaskSignature {
        let mut items = Vec::new();
        if let Some(agent) = self.agent.upgrade() {
            for task in agent.read(cx).background_tasks(cx) {
                items.push((format!("agent/{}", task.id), task.state, task.detail));
            }
        }
        let theme = if let Some(api) = self.api.upgrade() {
            let api_ref = api.read(cx);
            for task in api_ref.background_tasks(cx) {
                items.push((format!("api/{}", task.id), task.state, task.detail));
            }
            api_ref.host_theme()
        } else {
            ThemePreset::default()
        };
        (items, theme)
    }

    pub(super) fn new(
        api: Entity<glint_api::Workbench>,
        agent: Entity<glint_agent::AgentWorkspace>,
        owner: gpui::WeakEntity<Workbench>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&api, |this, _, cx| {
                let sig = this.snapshot_signature(cx);
                if this.last_signature.as_ref() != Some(&sig) {
                    this.last_signature = Some(sig);
                    cx.notify();
                }
            }),
            cx.observe(&agent, |this, _, cx| {
                let sig = this.snapshot_signature(cx);
                if this.last_signature.as_ref() != Some(&sig) {
                    this.last_signature = Some(sig);
                    cx.notify();
                }
            }),
        ];
        Self {
            api: api.downgrade(),
            agent: agent.downgrade(),
            owner,
            open: false,
            last_signature: None,
            _subscriptions: subscriptions,
        }
    }
}
impl Render for Tasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let api = self
            .api
            .upgrade()
            .expect("task menu outlived API workspace");
        let agent = self
            .agent
            .upgrade()
            .expect("task menu outlived Agent workspace");
        let mut tasks: Vec<BackgroundTask> = agent
            .read(cx)
            .background_tasks(cx)
            .into_iter()
            .map(|mut task| {
                task.id = format!("agent/{}", task.id);
                task
            })
            .collect();
        tasks.extend(
            api.read(cx)
                .background_tasks(cx)
                .into_iter()
                .map(|mut task| {
                    task.id = format!("api/{}", task.id);
                    task
                }),
        );
        let owner = self.owner.clone();
        let owner_for_open = self.owner.clone();
        let weak = cx.entity().downgrade();
        BackgroundTasksMenu::new(tasks)
            .theme(api.read(cx).host_theme())
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open = open;
                    cx.notify();
                });
                let _ = owner_for_open.update(cx, |this, cx| {
                    this.set_web_occluded(open, cx);
                });
            })
            .on_select(move |id, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(id) = id.strip_prefix("api/") {
                        this.dispatch(
                            Action::Navigate(Route::Api(glint_api::Page::Requests)),
                            window,
                            cx,
                        );
                        this.api
                            .update(cx, |api, cx| api.focus_background_task(id, window, cx));
                        this.route = Route::Api(this.api.read(cx).page());
                    } else if let Some(id) = id.strip_prefix("agent/") {
                        if matches!(this.route, Route::Api(_)) {
                            this.api.update(cx, |api, cx| api.deactivate(window, cx));
                        }
                        this.agent
                            .update(cx, |agent, cx| agent.focus_background_task(id, window, cx));
                        this.route = Route::Agent(this.agent.read(cx).page());
                    }
                    this.sync_navigation(cx);
                    cx.notify();
                });
            })
            .render()
    }
}
