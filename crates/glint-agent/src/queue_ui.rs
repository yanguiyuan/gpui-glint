//! Queue ownership passes to conversation history only when the request starts.
use super::*;

pub(super) const MISSING_IMAGES: &str = "排队图片缺失，请取回消息补充附件后再发送。";

impl AgentWorkspace {
    pub(super) fn load_paused_queues(&mut self, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            for session in &mut self.history.sessions {
                for item in &mut session.queued {
                    let submission = ComposerSubmission {
                        text: item.text.clone().into(),
                        references: item.references.clone(),
                        images: item.images.clone(),
                    };
                    let label = if item.missing_images() {
                        Some("图片缺失".into())
                    } else if session.partner_id.is_none()
                        && session.external_agent.is_none()
                        && !item.model.is_empty()
                    {
                        Some(item.model.clone().into())
                    } else {
                        None
                    };
                    item.id = composer.load_paused_submission(
                        &session.id.to_string(),
                        submission,
                        label,
                        cx,
                    );
                    item.restored = true;
                    // Resolve the actual provider only on explicit resume. A profile
                    // can be reconnected after launch while this queue is paused.
                    let config = provider::Config {
                        id: item.provider,
                        model: item.model.clone(),
                        enabled: false,
                        ..Default::default()
                    };
                    self.queued_requests.insert(item.id, (session.id, config));
                }
            }
        });
    }

    pub(super) fn remember_queued(
        &mut self,
        id: u64,
        submission: &ComposerSubmission,
        cx: &mut Context<Self>,
    ) {
        let session = self.history.active;
        self.capture_draft(cx);
        self.queued_requests
            .insert(id, (session, self.provider.clone()));
        let item = model::QueuedPrompt::new(id, &self.provider, submission);
        self.history.active_mut().queued.push(item);
        self.save_session(session, cx);
    }

    pub(super) fn edit_queued(
        &mut self,
        id: u64,
        submission: &ComposerSubmission,
        cx: &mut Context<Self>,
    ) {
        let Some(&(session, _)) = self.queued_requests.get(&id) else {
            return;
        };
        if let Some(item) = self
            .history
            .sessions
            .iter_mut()
            .find(|s| s.id == session)
            .and_then(|s| s.queued.iter_mut().find(|q| q.id == id))
        {
            item.text = submission.text.to_string();
            item.references = submission.references.clone();
            self.save_session(session, cx);
        }
    }

    pub(super) fn move_queued(&mut self, source: u64, target: u64, cx: &mut Context<Self>) {
        let Some(&(session, _)) = self.queued_requests.get(&source) else {
            return;
        };
        let Some(s) = self.history.sessions.iter_mut().find(|s| s.id == session) else {
            return;
        };
        let Some(from) = s.queued.iter().position(|q| q.id == source) else {
            return;
        };
        let Some(to) = s.queued.iter().position(|q| q.id == target) else {
            return;
        };
        let item = s.queued.remove(from);
        s.queued.insert(to, item);
        self.save_session(session, cx);
    }

    pub(super) fn forget_queued(&mut self, id: u64) -> Option<Uuid> {
        let (session, _) = self.queued_requests.remove(&id)?;
        if let Some(s) = self.history.sessions.iter_mut().find(|s| s.id == session) {
            s.queued.retain(|q| q.id != id);
        }
        Some(session)
    }

    pub(super) fn missing_queue_images(&self, session: Uuid, id: u64) -> bool {
        self.history
            .sessions
            .iter()
            .find(|s| s.id == session)
            .and_then(|s| s.queued.iter().find(|q| q.id == id))
            .is_some_and(model::QueuedPrompt::missing_images)
    }

    fn queued_config(
        &self,
        session: Uuid,
        id: u64,
        config: provider::Config,
    ) -> Result<provider::Config, String> {
        let Some(s) = self.history.sessions.iter().find(|s| s.id == session) else {
            return Err("会话已删除".into());
        };
        let Some(item) = s.queued.iter().find(|q| q.id == id && q.restored) else {
            return Ok(config);
        };
        if item.missing_images() {
            return Err(MISSING_IMAGES.into());
        }
        if s.external_agent.is_some()
            || s.partner_id
                .is_some_and(|partner| self.history.partner_models.contains_key(&partner))
        {
            return Ok(config);
        }
        let mut selected = self
            .catalog
            .providers
            .iter()
            .find(|p| p.id == item.provider && p.enabled)
            .cloned()
            .ok_or("原供应商不可用，请重新连接或取回消息后再发送。")?;
        if !selected.models.contains(&item.model)
            && !(selected.kind == provider::Kind::ChatGpt && item.model.is_empty())
        {
            return Err("原模型不可用，请取回消息并重新选择模型。".into());
        }
        selected.model = item.model.clone();
        Ok(selected)
    }

    pub(super) fn dispatch_queued(
        &mut self,
        queue_id: u64,
        submission: ComposerSubmission,
        cx: &mut Context<Self>,
    ) {
        let Some((session, config)) = self.queued_requests.get(&queue_id).cloned() else {
            return;
        };
        let start = self
            .queued_config(session, queue_id, config)
            .and_then(|config| self.try_send_to(session, submission.clone(), config, false, cx));
        match start {
            Ok(()) => self.run_mut(session).preparing_queue = Some((queue_id, submission)),
            Err(error) => {
                self.composer.update(cx, |composer, cx| {
                    composer.restore_scoped_submission(
                        &session.to_string(),
                        queue_id,
                        submission,
                        format!("未启动 · {error}"),
                        cx,
                    );
                });
                if session == self.history.active {
                    self.provider_error = Some(error);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn hold_failed_queue(
        &mut self,
        session: Uuid,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        let pending = self
            .runs
            .get_mut(&session)
            .and_then(|run| run.preparing_queue.take());
        let scope = session.to_string();
        self.composer.update(cx, |composer, cx| {
            if let Some((id, submission)) = pending {
                composer.restore_scoped_submission(
                    &scope,
                    id,
                    submission,
                    format!("未启动 · {reason}"),
                    cx,
                );
            } else {
                // A started request may have committed changes. Never replay it.
                composer.pause_scoped_queue(&scope, reason.to_owned(), cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn submission() -> ComposerSubmission {
        ComposerSubmission {
            text: "保留排队任务".into(),
            images: vec![],
            references: vec![],
        }
    }

    #[gpui::test]
    fn restart_keeps_edits_order_attachments_and_binding_without_dispatch(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui_glint::components::{ComposerReference, PastedImage};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let config = provider::Config {
            enabled: true,
            model: "original".into(),
            models: vec!["original".into(), "other".into()],
            base_url: "https://not-in-queue.invalid".into(),
            ..Default::default()
        };
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        let reference = ComposerReference::file("/project/file.rs", false);
        let mut first = ComposerSubmission::text("first");
        first.images.push(image.clone());
        let workspace = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        let session = workspace.update(cx, |w, cx| {
            w.provider = config.clone();
            w.history.active_mut().project = Some(dir.path().to_owned());
            w.remember_queued(8, &first, cx);
            w.remember_queued(9, &ComposerSubmission::text("second"), cx);
            first.text = "edited".into();
            first.references = vec![reference.clone()];
            w.edit_queued(8, &first, cx);
            w.move_queued(9, 8, cx);
            w.history.active_mut().draft = "unrelated".into();
            w.history.save(&path).unwrap();
            w.history.active
        });
        let raw = database::load_history(&path).unwrap().unwrap().to_string();
        assert!(!raw.contains("not-in-queue"));
        assert!(!raw.contains(&config.credential_id.to_string()));
        let restored = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        let (composer, first_id) = restored.update(cx, |w, cx| {
            w.sync_composer_run(cx);
            w.composer
                .update(cx, |c, cx| c.submit_scoped_queue(&session.to_string(), cx));
            let s = w.history.active();
            assert_eq!(s.draft, "unrelated");
            assert_eq!(s.queued[0].text, "second");
            let q = &s.queued[1];
            assert_eq!(q.text, "edited");
            assert_eq!(q.images, vec![image]);
            assert_eq!(q.references, vec![reference]);
            assert!(s.messages.is_empty());
            assert_eq!(w.composer.read(cx).queue_len(), 2);
            let id = q.id;
            assert_ne!(s.queued[0].id, id);
            let original = w.queued_requests[&id].1.clone();
            assert!(w.queued_config(session, id, original.clone()).is_err());
            let mut reconnected = config.clone();
            reconnected.model = "other".into();
            w.catalog.providers.push(reconnected);
            assert_eq!(
                w.queued_config(session, id, original).unwrap().model,
                "original"
            );
            (w.composer.clone(), id)
        });
        composer.update(cx, |c, cx| c.remove_queued(first_id, cx));
        restored.update(cx, |w, _| {
            assert_eq!(w.queued_requests.len(), 1);
            assert_eq!(w.history.active().queued.len(), 1);
            assert_eq!(w.history.active().queued[0].text, "second");
        });
    }

    #[gpui::test]
    fn missing_queue_image_blocks_dispatch_and_survives_resave(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let mut history = History::default();
        let mut message = submission();
        message
            .images
            .push(gpui_glint::components::PastedImage::new(
                gpui::ImageFormat::Png,
                vec![1, 2, 3],
            ));
        history.active_mut().queued.push(model::QueuedPrompt::new(
            3,
            &Default::default(),
            &message,
        ));
        history.save(&path).unwrap();
        let image_file = std::fs::read_dir(path.with_extension("images"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::remove_file(image_file).unwrap();
        let w = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        w.update(cx, |w, _| {
            let q = &w.history.active().queued[0];
            assert!(w.missing_queue_images(history.active, q.id));
            assert_eq!(
                w.queued_config(history.active, q.id, Default::default())
                    .err()
                    .unwrap(),
                MISSING_IMAGES
            );
            w.history.save(&path).unwrap();
        });
        assert!(History::load(&path).unwrap().active().queued[0].missing_images());
    }

    #[gpui::test]
    fn dispatch_validation_failure_keeps_model_and_never_creates_a_turn(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
        workspace.update(cx, |workspace, cx| {
            let session = workspace.history.active;
            let config = provider::Config {
                enabled: false,
                ..Default::default()
            };
            let provider = config.id;
            workspace.queued_requests.insert(1, (session, config));
            workspace.dispatch_queued(1, submission(), cx);
            workspace.sync_composer_run(cx);
            assert_eq!(workspace.queued_requests[&1].1.id, provider);
            assert_eq!(workspace.composer.read(cx).queue_len(), 1);
            assert!(workspace.history.active().messages.is_empty());
            assert!(!workspace.session_busy(session));
        });
    }

    #[gpui::test]
    fn invalid_image_or_stop_during_preparation_holds_the_unsent_turn(
        cx: &mut gpui::TestAppContext,
    ) {
        for stop in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let workspace =
                cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
            workspace.update(cx, |workspace, cx| {
                workspace.history.active_mut().project = Some(dir.path().to_owned());
                let session = workspace.history.active;
                workspace.queued_requests.insert(
                    1,
                    (
                        session,
                        provider::Config {
                            enabled: true,
                            ..Default::default()
                        },
                    ),
                );
                let mut queued = submission();
                queued.images.push(gpui_glint::components::PastedImage::new(
                    gpui::ImageFormat::Png,
                    vec![1, 2, 3],
                ));
                workspace.dispatch_queued(1, queued, cx);
                assert!(workspace.session_busy(session));
                if stop {
                    workspace.stop(cx);
                }
            });
            cx.run_until_parked();
            workspace.update(cx, |workspace, cx| {
                let session = workspace.history.active;
                assert!(!workspace.session_busy(session));
                assert!(workspace.history.active().messages.is_empty());
                assert_eq!(workspace.composer.read(cx).queue_len(), 1);
                assert!(workspace.queued_requests.contains_key(&1));
                if !stop {
                    assert!(
                        workspace
                            .provider_error
                            .as_deref()
                            .is_some_and(|e| e.contains("图片"))
                    );
                }
            });
        }
    }

    #[gpui::test]
    fn interrupted_preparation_restores_once_and_started_failures_never_replay(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
        workspace.update(cx, |workspace, cx| {
            let session = workspace.history.active;
            workspace
                .queued_requests
                .insert(1, (session, Default::default()));
            workspace.run_mut(session).preparing_queue = Some((1, submission()));
            workspace.fail_preparation(session, "图片读取失败".into(), cx);
            workspace.sync_composer_run(cx);
            assert_eq!(workspace.composer.read(cx).queue_len(), 1);
            assert!(workspace.history.active().messages.is_empty());
            workspace
                .composer
                .update(cx, |composer, cx| composer.remove_queued(1, cx));
            workspace
                .history
                .active_mut()
                .push(Role::User, "已经发出".into());
            workspace.finish_run_ui(session, Some("连接中断".into()), cx);
            assert_eq!(workspace.composer.read(cx).queue_len(), 0);
            assert_eq!(workspace.history.active().messages.len(), 1);
        });
    }
}
