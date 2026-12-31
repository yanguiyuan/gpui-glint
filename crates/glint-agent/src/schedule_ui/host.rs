use crate::*;
use chrono::Local;

/// The scheduler remains live while the calendar is unmounted.
pub(crate) struct ScheduleHost {
    pub(crate) schedules: std::sync::Arc<std::sync::Mutex<schedules::ScheduleStore>>,
    pub(crate) scheduler_task: Option<Task<()>>,
    pub(crate) view: Entity<schedule_ui::ScheduleView>,
    pub(crate) sidebar: Entity<schedule_ui::ScheduleSidebar>,
}

impl ScheduleHost {
    pub(crate) fn new(path: &std::path::Path, cx: &mut Context<AgentWorkspace>) -> Self {
        let schedule_path = path.with_file_name("schedules.json");
        let schedules = std::sync::Arc::new(std::sync::Mutex::new(
            schedules::ScheduleStore::open(schedule_path.clone())
                .unwrap_or_else(|_| schedules::ScheduleStore::unavailable(schedule_path)),
        ));
        let view =
            cx.new(|cx| schedule_ui::ScheduleView::new(path.to_owned(), schedules.clone(), cx));
        let sidebar = cx.new(|cx| schedule_ui::ScheduleSidebar::new(view.clone(), cx));
        Self {
            schedules,
            scheduler_task: None,
            view,
            sidebar,
        }
    }
}

impl AgentWorkspace {
    pub(crate) fn refresh_calendar(&mut self, cx: &mut Context<Self>) {
        self.schedule.view.update(cx, |view, cx| view.refresh(cx));
    }

    pub(crate) fn handle_schedule_event(
        &mut self,
        view: Entity<schedule_ui::ScheduleView>,
        event: &schedule_ui::ScheduleEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            schedule_ui::ScheduleEvent::SaveRequested => {
                let session = self.history.active();
                let defaults = schedule_ui::ScheduleDefaults {
                    partner_id: session.partner_id,
                    project: session.project.clone(),
                    provider_id: self.catalog.active,
                    model: self.catalog.active_model.clone(),
                };
                view.update(cx, |view, cx| view.save_schedule(defaults, cx));
            }
            schedule_ui::ScheduleEvent::StatusChanged => {
                if self.page == Page::Calendar {
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn start_scheduler(&mut self, cx: &mut Context<Self>) {
        self.schedule.scheduler_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let Ok(probe) = weak.read_with(cx, |this, _| {
                    if this.any_run_busy() || this.edits_ui.undo_task.is_some() {
                        None
                    } else {
                        let due_memory = this.memory_runtime.task.is_none()
                            && this
                                .memory_runtime
                                .last_probe
                                .is_none_or(|last| last.elapsed() >= std::time::Duration::from_secs(60));
                        Some((this.schedule.schedules.clone(), due_memory))
                    }
                }) else {
                    break;
                };
                let Some((schedules, due_memory)) = probe else {
                    continue;
                };
                let due = cx
                    .background_executor()
                    .spawn(async move {
                        schedules
                            .lock()
                            .map_err(|_| "日程存储不可用".to_owned())
                            .and_then(|mut store| {
                                store.refresh()?;
                                store.claim_due(Local::now())
                            })
                    })
                    .await;
                if matches!(due, Ok(None)) && !due_memory {
                    continue;
                }
                if weak
                    .update(cx, |this, cx| {
                        match due {
                            Ok(Some(task)) => {
                                let partner_config = task.partner_id
                                    .and_then(|id| this.history.partner_models.get(&id))
                                    .and_then(|selection| this.catalog.providers.iter()
                                        .find(|p| p.id == selection.provider_id).cloned());
                                let config = partner_config.or_else(|| match task.provider_id {
                                    Some(id) => this
                                        .catalog
                                        .providers
                                        .iter()
                                        .find(|provider| provider.id == id)
                                        .cloned(),
                                    None => this.catalog.active.map(|_| this.provider.clone()),
                                });
                                if let Some(mut config) = config {
                                    if !task.model.is_empty() {
                                        config.model = task.model.clone();
                                    }
                                    let mut session = model::Session::new();
                                    session.project = task.project.clone();
                                    session.partner_id = task.partner_id;
                                    session.partner_goal = task.partner_goal;
                                    session.wake_mode = Some(task.wake_mode);
                                    session.title = format!("定时任务 · {}", task.title);
                                    let id = session.id;
                                    this.history.sessions.insert(0, session);
                                    this.run_mut(id).running_schedule = Some(task.id);
                                    this.send_to(
                                        id,
                                        ComposerSubmission::text(format!("本次是日程唤醒，模式：{}。唤醒目的：{}\n先回顾自己的常驻记忆、近期经历和未完成目标，再判断现在是否仍需推进。完成后记录结果；若有必要，可用 schedule_create 自己选择下一次唤醒的时间、目的与 wake_mode，避免无进展的重复唤醒。{}", task.wake_mode.label(),task.prompt,if task.wake_mode==schedules::WakeMode::Reflect {"本次只允许阅读、回顾和更新自身记忆，以及安排自己的后续唤醒。"}else{"沿用当前工具权限执行实际工作。"})),
                                        config,
                                        false,
                                        cx,
                                    );
                                    if let Some(session) = this
                                        .history
                                        .sessions
                                        .iter_mut()
                                        .find(|session| session.id == id)
                                    {
                                        session.title = format!("定时任务 · {}", task.title);
                                    }
                                    this.save(cx);
                                    if !this.session_busy(id) {
                                        let error = this
                                            .provider_error
                                            .clone()
                                            .unwrap_or_else(|| "无法启动任务".into());
                                        let _ = this
                                            .schedule
                                            .schedules
                                            .lock()
                                            .map(|mut store| store.finish(task.id, Some(error)));
                                        this.runs.remove(&id);
                                    }
                                } else {
                                    let _ = this.schedule.schedules.lock().map(|mut store| {
                                        store.finish(task.id, Some("未配置可用的供应商".into()))
                                    });
                                }
                                this.refresh_calendar(cx);
                                this.save(cx);
                                cx.notify();
                            }
                            Err(error) => {
                                this.schedule.view.update(cx, |view, cx| view.set_scheduler_error(error, cx));
                            }
                            Ok(None) => this.tick_memory(false, cx),
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
}
