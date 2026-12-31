use super::*;
use gpui_glint::components::{BackgroundTask, BackgroundTasksMenu};
use std::time::{Duration, Instant};

#[allow(dead_code)]
const THROTTLE_INTERVAL: Duration = Duration::from_millis(150);

pub(super) enum BackgroundTasksEvent {
    OpenChanged(bool),
    Selected(String),
}

impl EventEmitter<BackgroundTasksEvent> for BackgroundTasksView {}

pub(super) struct BackgroundTasksView {
    #[cfg(feature = "api")]
    api: gpui::WeakEntity<glint_api::ApiView>,
    #[cfg(feature = "agent")]
    agent: gpui::WeakEntity<glint_agent::AgentWorkspace>,
    #[cfg(feature = "apps")]
    apps: Option<gpui::WeakEntity<glint_app::Applications>>,
    open: bool,
    cached_tasks: Vec<BackgroundTask>,
    last_refresh: Instant,
    pending_refresh: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl BackgroundTasksView {
    fn collect_snapshot(&self, cx: &App) -> Vec<BackgroundTask> {
        #[allow(unused_mut)]
        let mut tasks = Vec::new();
        let _ = cx;
        #[cfg(feature = "agent")]
        if let Some(agent) = self.agent.upgrade() {
            for mut task in agent.read(cx).background_tasks(cx) {
                task.id = format!("agent/{}", task.id);
                tasks.push(task);
            }
        }
        #[cfg(feature = "api")]
        if let Some(api) = self.api.upgrade() {
            let api_ref = api.read(cx);
            for mut task in api_ref.background_tasks(cx) {
                task.id = format!("api/{}", task.id);
                tasks.push(task);
            }
        }
        #[cfg(feature = "apps")]
        if let Some(apps) = self.apps.as_ref().and_then(|a| a.upgrade()) {
            for mut task in apps.read(cx).background_tasks() {
                task.id = format!("apps/{}", task.id);
                tasks.push(task);
            }
        }
        tasks
    }

    fn refresh_now(&mut self, cx: &mut Context<Self>) {
        self.pending_refresh = None;
        let tasks = self.collect_snapshot(cx);
        self.last_refresh = Instant::now();
        if self.cached_tasks != tasks {
            self.cached_tasks = tasks;
            cx.notify();
        }
    }

    #[allow(dead_code)]
    fn schedule_refresh(&mut self, cx: &mut Context<Self>) {
        if self.open || self.last_refresh.elapsed() >= THROTTLE_INTERVAL {
            self.refresh_now(cx);
            return;
        }
        if self.pending_refresh.is_some() {
            return;
        }
        let remaining = THROTTLE_INTERVAL.saturating_sub(self.last_refresh.elapsed());
        let weak = cx.entity().downgrade();
        self.pending_refresh = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = weak.update(cx, |this, cx| {
                this.refresh_now(cx);
            });
        }));
    }

    #[cfg(feature = "apps")]
    pub(super) fn set_apps(
        &mut self,
        apps: Entity<glint_app::Applications>,
        cx: &mut Context<Self>,
    ) {
        if self.apps.as_ref().and_then(|a| a.upgrade()).as_ref() == Some(&apps) {
            return;
        }
        self._subscriptions.push(cx.observe(&apps, |this, _, cx| {
            this.schedule_refresh(cx);
        }));
        self.apps = Some(apps.downgrade());
        self.refresh_now(cx);
    }

    pub(super) fn new(
        #[cfg(feature = "api")] api: Entity<glint_api::ApiView>,
        #[cfg(feature = "agent")] agent: Entity<glint_agent::AgentWorkspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        #[allow(unused_mut)]
        let mut subscriptions = Vec::new();
        #[cfg(feature = "api")]
        subscriptions.push(cx.observe(&api, |this, _, cx| {
            this.schedule_refresh(cx);
        }));
        #[cfg(feature = "agent")]
        subscriptions.push(cx.observe(&agent, |this, _, cx| {
            this.schedule_refresh(cx);
        }));
        let mut this = Self {
            #[cfg(feature = "api")]
            api: api.downgrade(),
            #[cfg(feature = "agent")]
            agent: agent.downgrade(),
            #[cfg(feature = "apps")]
            apps: None,
            open: false,
            cached_tasks: Vec::new(),
            last_refresh: Instant::now(),
            pending_refresh: None,
            _subscriptions: subscriptions,
        };
        this.cached_tasks = this.collect_snapshot(cx);
        this
    }
}

impl Render for BackgroundTasksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let select = cx.weak_entity();
        let weak = cx.entity().downgrade();
        BackgroundTasksMenu::new(self.cached_tasks.clone())
            .theme(gpui_glint::theme::active_theme(cx))
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open = open;
                    if open {
                        this.refresh_now(cx);
                    }
                    cx.emit(BackgroundTasksEvent::OpenChanged(open));
                    cx.notify();
                });
            })
            .on_select(move |id, _, cx| {
                let _ = select.update(cx, |_, cx| {
                    cx.emit(BackgroundTasksEvent::Selected(id.to_owned()));
                });
            })
            .render()
    }
}
