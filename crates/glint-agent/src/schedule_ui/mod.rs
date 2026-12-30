mod host;
pub(super) use host::ScheduleHost;
#[cfg(test)]
mod tests;
mod views;

use super::*;
use chrono::{Local, TimeZone};
use gpui_glint::components::{Calendar, CalendarEvent, DatePicker, PromptEditor, TaskSlot};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) enum ScheduleEvent {
    // Resolve the current session and provider only when the user commits a new task.
    SaveRequested,
    StatusChanged,
}

impl gpui::EventEmitter<ScheduleEvent> for ScheduleView {}

pub(super) struct ScheduleDefaults {
    partner_id: Option<Uuid>,
    project: Option<PathBuf>,
    provider_id: Option<Uuid>,
    model: String,
}

pub(super) struct ScheduleView {
    path: PathBuf,
    calendar: Entity<Calendar>,
    calendar_refresh: TaskSlot,
    schedules: Arc<Mutex<schedules::ScheduleStore>>,
    tasks: Vec<schedules::Schedule>,
    partners: HashMap<Uuid, String>,
    editor: ScheduleInput,
    _calendar_subscription: Subscription,
}

pub(super) struct ScheduleSidebar {
    view: Entity<ScheduleView>,
    _observer: Subscription,
}

impl ScheduleSidebar {
    pub(super) fn new(view: Entity<ScheduleView>, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _observer: observer,
        }
    }
}

fn scheduled_on(task: &schedules::Schedule, date: chrono::NaiveDate) -> bool {
    task.run_at.date_naive() == date || task.last_run.is_some_and(|last| last.date_naive() == date)
}

struct ScheduleInput {
    open: bool,
    editing: Option<Uuid>,
    title: Entity<TextEntry>,
    prompt: Entity<PromptEditor>,
    date: Entity<DatePicker>,
    time: Entity<TextEntry>,
    repeat: usize,
    wake_mode: usize,
    notice: Option<String>,
}

impl ScheduleInput {
    fn new(cx: &mut Context<ScheduleView>) -> Self {
        Self {
            open: false,
            editing: None,
            title: cx.new(|cx| TextEntry::new(cx, "任务标题", "")),
            prompt: cx.new(|cx| PromptEditor::new(cx, "到时间后让 Agent 执行什么？").min_rows(3)),
            date: cx.new(|cx| DatePicker::new(cx).selected(Local::now().date_naive())),
            time: cx.new(|cx| TextEntry::new(cx, "HH:MM", "09:00")),
            repeat: 0,
            wake_mode: 0,
            notice: None,
        }
    }
}

impl ScheduleView {
    pub(super) fn new(
        path: PathBuf,
        schedules: Arc<Mutex<schedules::ScheduleStore>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let calendar = cx.new(Calendar::new);
        let subscription = cx.subscribe(&calendar, |this, _, event: &CalendarEvent, cx| {
            if matches!(event, CalendarEvent::DateSelected(_)) {
                this.editor.open = false;
                cx.emit(ScheduleEvent::StatusChanged);
                cx.notify();
            }
        });
        Self {
            path,
            calendar,
            calendar_refresh: TaskSlot::default(),
            schedules,
            tasks: Vec::new(),
            partners: HashMap::new(),
            editor: ScheduleInput::new(cx),
            _calendar_subscription: subscription,
        }
    }

    fn set_scheduler_error(&mut self, error: String, cx: &mut Context<Self>) {
        if self.editor.notice.as_ref() != Some(&error) {
            self.editor.notice = Some(error);
            cx.notify();
        }
    }

    fn selected_date(&self, cx: &App) -> chrono::NaiveDate {
        self.calendar
            .read(cx)
            .value()
            .unwrap_or_else(|| Local::now().date_naive())
    }

    pub(super) fn status_bar(&self, cx: &App) -> gpui_glint::components::WorkspaceStatusBar {
        let date = self.selected_date(cx);

        let count = self.tasks.iter().filter(|t| scheduled_on(t, date)).count();
        gpui_glint::components::WorkspaceStatusBar::text(
            format!("日历  ›  {date}"),
            format!("当日 {count} 个任务"),
        )
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let load = cx.background_executor().spawn(async move {
            let tasks = database::load_schedules(&path)?.unwrap_or_default();
            let partners = if tasks.iter().any(|task| task.partner_id.is_some()) {
                partners::Repository::new(path)
                    .list()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| (p.id, p.name))
                    .collect()
            } else {
                HashMap::new()
            };
            let mut titles: HashMap<_, Vec<String>> = Default::default();
            for task in &tasks {
                titles
                    .entry(task.run_at.date_naive())
                    .or_default()
                    .push(task.title.clone());
                if let Some(last) = task
                    .last_run
                    .filter(|last| last.date_naive() != task.run_at.date_naive())
                {
                    titles
                        .entry(last.date_naive())
                        .or_default()
                        .push(task.title.clone());
                }
            }

            Ok::<_, String>((tasks, titles, partners))
        });
        let generation = self.calendar_refresh.begin();
        let task = cx.spawn(async move |weak, cx| {
            let result = load.await;
            let _ = weak.update(cx, |this, cx| {
                if !this.calendar_refresh.finish(generation) {
                    return;
                }
                match result {
                    Ok((tasks, titles, partners)) => {
                        this.tasks = tasks;
                        this.partners = partners;
                        this.calendar
                            .update(cx, |calendar, cx| calendar.set_task_titles(titles, cx));
                        cx.emit(ScheduleEvent::StatusChanged);
                    }
                    Err(error) => this.set_scheduler_error(error, cx),
                }
                cx.notify();
            });
        });
        self.calendar_refresh.attach(generation, task);
    }

    fn remove_schedule(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let result = self
            .schedules
            .lock()
            .map_err(|_| "日程存储不可用".to_owned())
            .and_then(|mut store| store.remove(id));
        match result {
            Ok(()) => {
                self.editor.open = false;
                self.refresh(cx);
            }
            Err(error) => self.editor.notice = Some(error),
        }
        cx.notify();
    }

    fn new_schedule(&mut self, cx: &mut Context<Self>) {
        let date = self.selected_date(cx);
        self.editor.open = true;
        self.editor.editing = None;
        self.editor
            .time
            .update(cx, |time, cx| time.set_value("09:00", cx));
        self.editor.repeat = 0;
        self.editor.wake_mode = 0;
        self.editor.notice = None;
        self.editor
            .title
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.editor
            .prompt
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.editor
            .date
            .update(cx, |entry, cx| entry.set_selected(Some(date), cx));
        cx.notify();
    }

    pub(crate) fn edit_schedule(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let task = self
            .schedules
            .lock()
            .ok()
            .and_then(|store| store.tasks.iter().find(|task| task.id == id).cloned());
        if let Some(task) = task {
            self.editor.open = true;
            self.editor.editing = Some(id);
            self.editor.wake_mode = usize::from(task.wake_mode == schedules::WakeMode::Reflect);
            self.editor.notice = None;
            self.editor.repeat = match task.repeat {
                schedules::Repeat::Once => 0,
                schedules::Repeat::Daily => 1,
                schedules::Repeat::Weekly => 2,
            };
            self.editor
                .title
                .update(cx, |entry, cx| entry.set_value(task.title, cx));
            self.editor
                .prompt
                .update(cx, |entry, cx| entry.set_value(task.prompt, cx));
            self.editor.date.update(cx, |entry, cx| {
                entry.set_selected(Some(task.run_at.date_naive()), cx)
            });
            self.editor.time.update(cx, |entry, cx| {
                entry.set_value(task.run_at.format("%H:%M").to_string(), cx)
            });
        }
        cx.notify();
    }

    fn save_schedule(&mut self, defaults: ScheduleDefaults, cx: &mut Context<Self>) {
        let result = (|| {
            let date = self.editor.date.read(cx).value().ok_or("请选择日期")?;
            let time = chrono::NaiveTime::parse_from_str(
                self.editor.time.read(cx).value().trim(),
                "%H:%M",
            )
            .map_err(|_| "时间格式应为 HH:MM")?;
            let run_at = Local
                .from_local_datetime(&date.and_time(time))
                .single()
                .ok_or("该本地时间无效或有歧义")?;
            let mut store = self.schedules.lock().map_err(|_| "日程存储不可用")?;
            let existing = self
                .editor
                .editing
                .and_then(|id| store.tasks.iter().find(|task| task.id == id).cloned());
            if self.editor.editing.is_some() && existing.is_none() {
                return Err("日程已被删除".into());
            }
            if existing.as_ref().is_some_and(|task| task.running) {
                return Err("请等待任务执行完成".into());
            }
            let mut task = existing.unwrap_or_else(|| schedules::Schedule {
                wake_mode: schedules::WakeMode::Work,
                self_wake: false,
                partner_id: defaults.partner_id,
                partner_goal: None,
                id: Uuid::new_v4(),
                title: String::new(),
                prompt: String::new(),
                run_at,
                repeat: schedules::Repeat::Once,
                enabled: true,
                project: defaults.project,
                provider_id: defaults.provider_id,
                model: defaults.model,
                running: false,
                last_run: None,
                last_error: None,
            });
            task.title = self.editor.title.read(cx).value().trim().to_owned();
            task.prompt = self.editor.prompt.read(cx).value().trim().to_owned();
            task.run_at = run_at;
            task.enabled = true;
            task.wake_mode = if self.editor.wake_mode == 1 {
                schedules::WakeMode::Reflect
            } else {
                schedules::WakeMode::Work
            };
            task.repeat = match self.editor.repeat {
                1 => schedules::Repeat::Daily,
                2 => schedules::Repeat::Weekly,
                _ => schedules::Repeat::Once,
            };
            store.upsert(task)?;
            Ok::<_, String>(date)
        })();
        match result {
            Ok(date) => {
                self.editor.open = false;
                self.calendar
                    .update(cx, |calendar, cx| calendar.set_selected(date, cx));
                self.refresh(cx);
            }
            Err(error) => self.editor.notice = Some(error),
        }
        cx.notify();
    }
}
