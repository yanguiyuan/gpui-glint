use super::*;

pub(crate) struct PartnerHost {
    pub(crate) view: Entity<PartnerView>,
    sidebar: Entity<PartnerSidebar>,
    delete_dialog: Entity<deletion::PartnerDeleteDialog>,
    worker: Option<Task<()>>,
}

impl PartnerHost {
    pub(crate) fn new(
        path: PathBuf,
        schedules: std::sync::Arc<std::sync::Mutex<schedules::ScheduleStore>>,
        focus: gpui::FocusHandle,
        composer_focus: gpui::FocusHandle,
        cx: &mut Context<AgentWorkspace>,
    ) -> Self {
        let view = cx.new(|cx| PartnerView::new(path, schedules, focus, composer_focus, cx));
        let sidebar = cx.new(|cx| PartnerSidebar::new(view.clone(), cx));
        let delete_dialog = cx.new(|cx| deletion::PartnerDeleteDialog::new(view.clone(), cx));
        Self {
            view,
            sidebar,
            delete_dialog,
            worker: None,
        }
    }

    pub(crate) fn render(&self, cx: &App) -> gpui::Div {
        let palette = gpui_glint::theme::active_theme(cx).palette();
        div()
            .relative()
            .size_full()
            .flex()
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.text))
            .child(self.sidebar.clone())
            .child(self.view.clone())
            .child(self.delete_dialog.clone())
    }
}

impl AgentWorkspace {
    pub(crate) fn handle_partner_event(
        &mut self,
        view: Entity<PartnerView>,
        event: &PartnerEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            PartnerEvent::CatalogChanged => self.sync_skill_context(cx),
            PartnerEvent::ModelChanged(id, selection) => {
                if let Some(selection) = selection {
                    self.history.partner_models.insert(*id, selection.clone());
                } else {
                    self.history.partner_models.remove(id);
                }
                self.save(cx);
            }
            PartnerEvent::Chat(id) => self.chat_with_partner(*id, cx),
            PartnerEvent::OpenSession(id) => {
                if self
                    .history
                    .sessions
                    .iter()
                    .any(|s| s.id == *id && s.project == self.history.active().project)
                {
                    self.switch(*id, cx);
                }
            }
            PartnerEvent::Delete(id) => self.delete_partner(*id, cx),
            PartnerEvent::CalendarChanged => self.refresh_calendar(cx),
            PartnerEvent::EditSchedule(id) => {
                self.page = crate::Page::Calendar;
                self.layout.show_auxiliary_sidebar = true;
                self.schedule
                    .view
                    .update(cx, |view, cx| view.edit_schedule(*id, cx));
                self.refresh_calendar(cx);
            }
            PartnerEvent::StartGoal(id, goal) => {
                let result = self.partner_repo().start_goal(
                    *id,
                    self.history.active().project.as_deref(),
                    *goal,
                    &self.provider,
                );
                view.update(cx, |v, cx| v.set_notice(result.err(), cx));
                self.refresh_calendar(cx);
            }
            PartnerEvent::SetProactive(id, enabled) => {
                let result = self.partner_repo().set_proactive(
                    *id,
                    *enabled,
                    self.history.active().project.as_deref(),
                    &self.provider,
                );
                view.update(cx, |v, cx| v.set_notice(result.err(), cx));
                self.refresh_calendar(cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn cached_partners(
        &self,
        cx: &mut Context<Self>,
    ) -> std::sync::Arc<Vec<partners::Partner>> {
        self.partners_ui
            .view
            .update(cx, |view, cx| view.cached_partners(cx))
    }

    pub(super) fn partner_repo(&self) -> partners::Repository {
        partners::Repository::new(self.path.clone())
    }

    pub(crate) fn open_partners(&mut self, cx: &mut Context<Self>) {
        self.show_partner(None, cx);
    }

    pub(crate) fn open_partner_settings(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.show_partner(Some(id), cx);
    }

    fn show_partner(&mut self, settings: Option<Uuid>, cx: &mut Context<Self>) {
        let model_options = self.partner_model_options();
        let project = self.history.active().project.clone();
        let preferred = self
            .history
            .active()
            .partner_id
            .or(self.history.preferred_partner);
        let result = self.partners_ui.view.update(cx, |view, cx| {
            let sessions = self
                .history
                .sessions
                .iter()
                .filter(|s| s.project == project)
                .map(|s| s.id)
                .collect();
            view.set_context(
                project,
                sessions,
                model_options,
                &self.history.partner_models,
            );
            view.open(settings, preferred, cx)
        });
        if let Err(error) = result {
            if settings.is_some() {
                self.provider_error = Some(error);
                cx.notify();
                return;
            }
            self.partners_ui
                .view
                .update(cx, |view, cx| view.set_notice(Some(error), cx));
        }
        self.page = crate::Page::Partners;
        cx.notify();
    }

    fn delete_partner(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let busy = self.runs.iter().any(|(sid, run)| {
            (run.busy()
                && self
                    .history
                    .sessions
                    .iter()
                    .any(|s| s.id == *sid && s.partner_id == Some(id)))
                || run
                    .subagents
                    .lock()
                    .map(|traces| {
                        traces
                            .iter()
                            .any(|trace| trace.partner_id == Some(id) && trace.status.active())
                    })
                    .unwrap_or(true)
        });
        let result = if busy {
            Err("伙伴正在执行任务，请先停止再删除".into())
        } else {
            self.partner_repo().remove_partner(id)
        };
        if let Err(error) = result {
            self.partners_ui
                .view
                .update(cx, |v, cx| v.set_notice(Some(error), cx));
            return;
        }
        for session in &mut self.history.sessions {
            if session.partner_id == Some(id) {
                self.memory_runtime
                    .recall_runner
                    .update(cx, |runner, _| runner.cancel(session.id));
                session.partner_id = None;
                session.partner_goal = None;
            }
        }
        if self.history.preferred_partner == Some(id) {
            self.history.preferred_partner = None;
        }
        self.history.partner_models.remove(&id);
        self.partners_ui
            .view
            .update(cx, |view, cx| view.partner_deleted(id, cx));
        self.refresh_calendar(cx);
        self.save(cx);
    }

    pub(crate) fn start_partner_worker(&mut self, cx: &mut Context<Self>) {
        self.partners_ui.worker = Some(cx.spawn(async move |weak, cx| {
            loop {
                let Ok((repo, config, readable)) = weak.update(cx, |this, _| {
                    (
                        this.partner_repo(),
                        this.provider.clone(),
                        this.storage_readable,
                    )
                }) else {
                    break;
                };
                if readable && config.enabled {
                    let check_repo = repo.clone();
                    let has_pending = cx
                        .background_executor()
                        .spawn(async move {
                            check_repo
                                .queue_status()
                                .is_ok_and(|(pending, _)| pending > 0)
                        })
                        .await;
                    if has_pending {
                        let result =
                            match provider::Job::start(
                                async move { repo.process_one(config).await },
                            ) {
                                Ok(job) => job.result().await,
                                Err(error) => Err(error),
                            };
                        let did_work = matches!(result, Ok(true));
                        let _ = weak.update(cx, |this, cx| {
                            if let Err(error) = result {
                                this.partners_ui.view.update(cx, |view, cx| {
                                    view.set_notice(
                                        Some(format!("经历整理暂未完成，将自动重试：{error}")),
                                        cx,
                                    )
                                });
                            } else if did_work {
                                this.partners_ui.view.update(cx, |view, cx| {
                                    view.refresh_partner_snapshot(cx);
                                    view.set_notice(None, cx);
                                });
                            }
                            if this.page == crate::Page::Partners {
                                cx.notify();
                            }
                        });
                        if did_work {
                            continue;
                        }
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
            }
        }));
    }
    pub(crate) fn partner_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_partner = self.history.active().partner_id;
        let partner = active_partner.and_then(|target| {
            self.cached_partners(cx)
                .iter()
                .find(|partner| partner.id == target)
                .cloned()
        });
        let p = self.theme(cx).palette();
        let name = partner
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "选择伙伴".into());
        div()
            .id("chat-partner")
            .debug_selector(|| "chat-partner".into())
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .max_w(px(220.))
            .px_2()
            .py_1()
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(rgb(if partner.is_some() {
                p.text
            } else {
                p.text_muted
            }))
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(if let Some(partner) = partner.as_ref() {
                self.partners_ui
                    .view
                    .read(cx)
                    .partner_avatar(partner, 18., cx)
                    .debug_selector(|| "chat-partner-avatar".into())
                    .into_any_element()
            } else {
                Icon::User
                    .render(14.)
                    .text_color(rgb(p.text_muted))
                    .flex_shrink_0()
                    .into_any_element()
            })
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .debug_selector(|| "chat-partner-name".into())
                    .child(name),
            )
            .child(
                Icon::disclosure(11., false)
                    .text_color(rgb(p.text_muted))
                    .flex_shrink_0(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_partners(cx);
            }))
    }
    fn chat_with_partner(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.capture_draft(cx);
        let mut session = model::Session::new();
        session.project = self.history.active().project.clone();
        session.partner_id = Some(id);
        self.history.preferred_partner = Some(id);
        self.history.active = session.id;
        self.history.sessions.insert(0, session);
        self.page = crate::Page::Chat;
        self.restore_draft(cx);
        self.save(cx);
        cx.notify();
    }
}
