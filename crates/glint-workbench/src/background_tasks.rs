use super::*;
use gpui_glint::components::{BackgroundTask, BackgroundTasksMenu};
use std::time::{Duration, Instant};

const THROTTLE_INTERVAL: Duration = Duration::from_millis(150);

type TaskSignature = (
    Vec<(String, gpui_glint::components::BackgroundTaskState, String)>,
    ThemePreset,
);

pub(super) struct Tasks {
    api: gpui::WeakEntity<glint_api::Workbench>,
    agent: gpui::WeakEntity<glint_agent::AgentWorkspace>,
    apps: Option<gpui::WeakEntity<glint_app::Applications>>,
    owner: gpui::WeakEntity<Workbench>,
    open: bool,
    cached_tasks: Vec<BackgroundTask>,
    cached_theme: ThemePreset,
    last_signature: Option<TaskSignature>,
    last_refresh: Instant,
    pending_refresh: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Tasks {
    fn collect_snapshot(&self, cx: &App) -> (Vec<BackgroundTask>, TaskSignature, ThemePreset) {
        let mut tasks = Vec::new();
        let mut sig_items = Vec::new();
        if let Some(agent) = self.agent.upgrade() {
            for mut task in agent.read(cx).background_tasks(cx) {
                task.id = format!("agent/{}", task.id);
                sig_items.push((task.id.clone(), task.state, task.detail.clone()));
                tasks.push(task);
            }
        }
        let theme = if let Some(api) = self.api.upgrade() {
            let api_ref = api.read(cx);
            for mut task in api_ref.background_tasks(cx) {
                task.id = format!("api/{}", task.id);
                sig_items.push((task.id.clone(), task.state, task.detail.clone()));
                tasks.push(task);
            }
            api_ref.host_theme()
        } else {
            ThemePreset::default()
        };
        if let Some(apps) = self.apps.as_ref().and_then(|a| a.upgrade()) {
            for mut task in apps.read(cx).background_tasks() {
                task.id = format!("apps/{}", task.id);
                sig_items.push((task.id.clone(), task.state, task.detail.clone()));
                tasks.push(task);
            }
        }
        (tasks, (sig_items, theme), theme)
    }

    fn refresh_now(&mut self, cx: &mut Context<Self>) {
        self.pending_refresh = None;
        let (tasks, sig, theme) = self.collect_snapshot(cx);
        self.last_refresh = Instant::now();
        if self.last_signature.as_ref() != Some(&sig) || self.cached_theme != theme {
            self.cached_tasks = tasks;
            self.cached_theme = theme;
            self.last_signature = Some(sig);
            cx.notify();
        }
    }

    fn schedule_refresh(&mut self, cx: &mut Context<Self>) {
        let theme_changed = self
            .api
            .upgrade()
            .is_some_and(|api| api.read(cx).host_theme() != self.cached_theme);
        if self.open || theme_changed || self.last_refresh.elapsed() >= THROTTLE_INTERVAL {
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

    pub(super) fn set_apps(
        &mut self,
        apps: Entity<glint_app::Applications>,
        cx: &mut Context<Self>,
    ) {
        if self.apps.as_ref().and_then(|a| a.upgrade()).as_ref() == Some(&apps) {
            return;
        }
        self._subscriptions
            .push(cx.observe(&apps, |this, _, cx| {
                this.schedule_refresh(cx);
            }));
        self.apps = Some(apps.downgrade());
        self.refresh_now(cx);
    }

    pub(super) fn new(
        api: Entity<glint_api::Workbench>,
        agent: Entity<glint_agent::AgentWorkspace>,
        owner: gpui::WeakEntity<Workbench>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&api, |this, _, cx| {
                this.schedule_refresh(cx);
            }),
            cx.observe(&agent, |this, _, cx| {
                this.schedule_refresh(cx);
            }),
        ];
        let mut this = Self {
            api: api.downgrade(),
            agent: agent.downgrade(),
            apps: None,
            owner,
            open: false,
            cached_tasks: Vec::new(),
            cached_theme: ThemePreset::default(),
            last_signature: None,
            last_refresh: Instant::now(),
            pending_refresh: None,
            _subscriptions: subscriptions,
        };
        let (tasks, sig, theme) = this.collect_snapshot(cx);
        this.cached_tasks = tasks;
        this.cached_theme = theme;
        this.last_signature = Some(sig);
        this
    }
}

impl Render for Tasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = self.owner.clone();
        let owner_for_open = self.owner.clone();
        let weak = cx.entity().downgrade();
        BackgroundTasksMenu::new(self.cached_tasks.clone())
            .theme(self.cached_theme)
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open = open;
                    if open {
                        this.refresh_now(cx);
                    }
                    cx.notify();
                });
                let _ = owner_for_open.update(cx, |this, cx| {
                    this.set_tasks_menu_open(open, cx);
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
                        this.set_route_and_persist(Route::Api(this.api.read(cx).page()), false, cx);
                    } else if let Some(id) = id.strip_prefix("apps/") {
                        this.dispatch(Action::Navigate(Route::Apps), window, cx);
                        if let Some(apps) = &this.apps {
                            apps.update(cx, |page, cx| page.focus_background_task(id, cx));
                        }
                    } else if let Some(id) = id.strip_prefix("agent/") {
                        this.deactivate_leaving_route(
                            Route::Agent(glint_agent::Page::Chat),
                            window,
                            cx,
                        );
                        this.agent
                            .update(cx, |agent, cx| agent.focus_background_task(id, window, cx));
                        this.set_route_and_persist(Route::Agent(this.agent.read(cx).page()), false, cx);
                    }
                    this.sync_navigation(cx);
                    cx.notify();
                });
            })
            .render()
    }
}
