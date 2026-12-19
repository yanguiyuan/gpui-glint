//! A serialized background writer, independent from the view's lifetime.
use super::*;
use gpui_glint::components::{ComposerReference, PastedImage};

pub(super) struct DraftAttachments {
    pub images: Vec<PastedImage>,
    pub references: Vec<ComposerReference>,
}

pub(super) struct SaveState {
    pub sender: Option<async_channel::Sender<SaveRequest>>,
    pub worker: Option<Task<()>>,
    delay: Option<Task<()>>,
    deadline: Option<Task<()>>,
    persisted: u64,
    retry: Option<Task<()>>,
    failures: u32,
    pub revision: u64,
    pub full_pending: bool,
    pub dirty_sessions: std::collections::HashSet<Uuid>,
    pub drafts_pending: std::collections::HashMap<Uuid, String>,
    pub draft_attachments_pending: std::collections::HashMap<Uuid, DraftAttachments>,
}

impl SaveState {
    pub(super) fn status(&self) -> Option<&'static str> {
        if self.failures != 0 {
            Some("未保存")
        } else if self.delay.is_some() {
            Some("待保存")
        } else if self.persisted < self.revision {
            Some("保存中…")
        } else {
            None
        }
    }

    pub fn new(path: &std::path::Path) -> Self {
        Self {
            sender: None,
            worker: None,
            delay: None,
            deadline: None,
            persisted: 0,
            retry: None,
            failures: 0,
            revision: 0,
            full_pending: !path
                .parent()
                .is_some_and(|dir| dir.join("glint-agent.sqlite3").exists()),
            dirty_sessions: Default::default(),
            drafts_pending: Default::default(),
            draft_attachments_pending: Default::default(),
        }
    }
}

#[derive(Default)]
pub struct SaveRequest {
    pub history: Option<History>,
    pub dirty_sessions: Vec<(usize, crate::model::Session)>,
    pub session_order: Vec<Uuid>,
    pub drafts: Vec<(Uuid, String)>,
    draft_attachments: std::collections::HashMap<Uuid, DraftAttachments>,
    pub navigation: Option<(Uuid, Option<Uuid>)>,
    pub access_mode: Option<crate::tools::AccessMode>,
    pub revision: u64,
    pub complete: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
}

async fn write_requests(
    receiver: async_channel::Receiver<SaveRequest>,
    path: PathBuf,
    results: async_channel::Sender<(u64, Result<(), String>, bool)>,
) {
    while let Ok(mut request) = receiver.recv().await {
        let mut barriers = Vec::new();
        if let Some(complete) = request.complete.take() {
            barriers.push(complete);
        }
        while let Ok(mut next) = receiver.try_recv() {
            if let Some(complete) = next.complete.take() {
                barriers.push(complete);
            }
            if let Some(history) = next.history.take() {
                request.history = Some(history);
                request.dirty_sessions.clear();
                request.session_order.clear();
                request.drafts.clear();
                request.draft_attachments.clear();
                request.navigation = None;
                request.access_mode = None;
            } else if !next.dirty_sessions.is_empty() {
                request.session_order = next.session_order;
                for (ordinal, session) in next.dirty_sessions {
                    // A newer session snapshot supersedes pending draft patches.
                    request.drafts.retain(|(id, _)| *id != session.id);
                    request.draft_attachments.remove(&session.id);
                    request
                        .dirty_sessions
                        .retain(|(_, existing)| existing.id != session.id);
                    request.dirty_sessions.push((ordinal, session));
                }
            }
            request.drafts.extend(next.drafts);
            request.draft_attachments.extend(next.draft_attachments);
            if next.navigation.is_some() {
                request.navigation = next.navigation;
            }
            if next.access_mode.is_some() {
                request.access_mode = next.access_mode;
            }
            request.revision = next.revision;
        }
        let full = request.history.is_some();
        let result = if let Some(mut history) = request.history {
            // A dispatch can move a queued prompt into history while a full
            // snapshot is waiting. Commit both sides from the newest session.
            if !request.dirty_sessions.is_empty() {
                for (_, session) in request.dirty_sessions {
                    if let Some(slot) = history.sessions.iter_mut().find(|s| s.id == session.id) {
                        *slot = session;
                    } else {
                        history.sessions.push(session);
                    }
                }
                let order: std::collections::HashMap<_, _> = request
                    .session_order
                    .iter()
                    .enumerate()
                    .map(|(index, id)| (*id, index))
                    .collect();
                history
                    .sessions
                    .sort_by_key(|s| order.get(&s.id).copied().unwrap_or(usize::MAX));
            }
            for (id, draft) in request.drafts {
                if let Some(session) = history.sessions.iter_mut().find(|s| s.id == id) {
                    session.draft = draft;
                }
            }
            for (id, attachments) in request.draft_attachments {
                if let Some(session) = history.sessions.iter_mut().find(|s| s.id == id) {
                    session.draft_images = attachments.images;
                    session.draft_references = attachments.references;
                }
            }
            if let Some((active, partner)) = request.navigation {
                history.active = active;
                history.preferred_partner = partner;
            }
            if let Some(access_mode) = request.access_mode {
                history.access_mode = access_mode;
            }
            history
                .save_snapshot(&path)
                .map_err(|error| error.to_string())
        } else if !request.dirty_sessions.is_empty() {
            let mut prep_err = None;
            for (_, session) in &mut request.dirty_sessions {
                if let Err(err) = crate::model::prepare_session_for_save(session, &path) {
                    prep_err = Some(err.to_string());
                    break;
                }
            }
            if let Some(err) = prep_err {
                Err(err)
            } else {
                database::save_dirty_sessions(
                    &path,
                    &request.session_order,
                    &request.dirty_sessions,
                    &request.drafts,
                    request.draft_attachments,
                    request.navigation,
                    request.access_mode,
                )
            }
        } else {
            database::save_ui_state(
                &path,
                &request.drafts,
                request.draft_attachments,
                request.navigation,
                request.access_mode,
            )
        };
        for complete in barriers {
            let _ = complete.send(result.clone());
        }
        let _ = results.try_send((request.revision, result, full));
    }
}

impl SessionRun {
    /// Only decorate the detached persistence copy. Final replies and manual
    /// stops overwrite the same ordinal through the normal SQLite transaction.
    fn checkpoint_session(&self, session: &mut model::Session) {
        if self.pending.is_none()
            || !session
                .messages
                .last()
                .is_some_and(|m| m.role == Role::User)
        {
            return;
        }
        // A steering message splits one run into several visible turns. Keep
        // completed segments in place and attach pending work before the new user.
        for message in session.messages.iter_mut().skip(self.checkpoint_start) {
            if message.role == Role::Agent && !message.tools.is_empty() {
                message.checkpoint = true;
            }
        }
        session.push(Role::Notice, model::CHECKPOINT_NOTICE.into());
        let mut index = session.messages.len() - 1;
        session.messages[index].checkpoint = true;
        if self.steering_waiting {
            if let Some(previous) = self.steering_message {
                index = previous;
            } else if let Some(anchor) = self.steering_anchor
                && (self.transcript.len() > self.segment_start
                    || self.tool_activity.len() > self.segment_tool_start)
            {
                session.push(Role::Agent, String::new());
                let previous = session.messages.pop().unwrap();
                session.messages.insert(anchor, previous);
                index = anchor;
            } else {
                return;
            }
        }
        let notice = &mut session.messages[index];
        notice.checkpoint = true;
        notice.blocks = self.transcript[self.segment_start.min(self.transcript.len())..].to_vec();
        notice.tools =
            self.tool_activity[self.segment_tool_start.min(self.tool_activity.len())..].to_vec();
        notice.thinking_ms = self.segment_timings();
        if self.steering_waiting {
            notice.text = crate::steering_ui::block_text(&notice.blocks);
        }
        // A crash may occur between dispatch and delivery of Started. Do not
        // claim an unacknowledged operation was never run.
        notice.blocks.retain(|block| {
            !matches!(block, generation::ContentBlock::ToolCall(call)
            if call.id.is_empty() || call.name.is_empty())
        });
        let mut known: std::collections::HashSet<_> =
            notice.tools.iter().map(|r| r.call.id.clone()).collect();
        known.extend(notice.blocks.iter().filter_map(|b| match b {
            generation::ContentBlock::ToolResult(r) => Some(r.call.id.clone()),
            _ => None,
        }));
        for block in &notice.blocks {
            if let generation::ContentBlock::ToolCall(call) = block
                && known.insert(call.id.clone())
            {
                notice.tools.push(tools::rejected(
                    call.clone(),
                    "执行结果未确认，请先核对实际状态。".into(),
                ));
            }
        }
        generation::close_unfinished_tools(
            &mut notice.blocks,
            &mut notice.tools,
            "检查点之后的执行状态未知",
        );
    }
}

impl AgentWorkspace {
    /// Fixed deadlines, independent of the draft debounce. A tool boundary
    /// advances an existing text deadline without delaying earlier tool events.
    pub(super) fn schedule_checkpoint(&mut self, id: Uuid, boundary: bool, cx: &mut Context<Self>) {
        let run = self.run(id);
        if !self.storage_readable
            || run.pending.is_none()
            || run
                .checkpoint
                .as_ref()
                .is_some_and(|(urgent, _)| *urgent || !boundary)
        {
            return;
        }
        let task = cx.spawn(async move |weak, cx| {
            let delay = if boundary { 250 } else { 3000 };
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay))
                .await;
            let _ = weak.update(cx, |this, _| {
                let Some(run) = this.runs.get_mut(&id) else {
                    return;
                };
                run.checkpoint = None;
                if run.pending.is_some() && this.storage_readable {
                    this.save.dirty_sessions.insert(id);
                    this.save.revision += 1;
                    this.enqueue_save(None);
                }
            });
        });
        self.run_mut(id).checkpoint = Some((boundary, task));
    }

    fn start_writer(&mut self, cx: &mut Context<Self>) {
        let (sender, receiver) = async_channel::unbounded::<SaveRequest>();
        let (results, completed) = async_channel::unbounded();
        self.save.sender = Some(sender);
        let path = self.path.clone();
        cx.background_executor()
            .spawn(async move {
                write_requests(receiver, path, results).await;
            })
            .detach();
        self.save.worker = Some(cx.spawn(async move |weak, cx| {
            while let Ok((revision, result, full)) = completed.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    this.save_completed(revision, result, full, cx)
                });
            }
            let _ = weak.update(cx, |this, cx| {
                if this.storage_readable && this.save.sender.as_ref().is_some_and(|s| s.is_closed())
                {
                    this.start_writer(cx);
                    this.save_completed(
                        this.save.revision,
                        Err("后台写入已中断".into()),
                        false,
                        cx,
                    );
                }
            });
        }));
    }

    pub fn start_storage(&mut self, cx: &mut Context<Self>) {
        self.start_writer(cx);
        self._subscriptions.push(cx.on_app_quit(|this, cx| {
            let sessions: Vec<_> = this.runs.keys().copied().collect();
            for id in sessions {
                this.stop_session(id, false, cx);
            }
            this.save.retry = None;
            let (send, receive) = tokio::sync::oneshot::channel();
            let readable = this.storage_readable;
            if readable {
                this.capture_draft(cx);
                this.save.full_pending = true;
                this.enqueue_save(Some(send));
            }
            let anchor = this.path.clone();
            async move {
                crate::command_runner::shutdown(anchor).await;
                if readable {
                    match receive.await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::error!(%error,"final session save failed"),
                        Err(_) => tracing::error!("session writer closed before final save"),
                    }
                }
            }
        }));
        self._subscriptions.push(cx.on_release(|this, _| {
            crate::command_runner::cancel_anchor(&this.path);
            if this.storage_readable {
                this.save.full_pending = true;
                this.enqueue_save(None);
            }
        }));
    }

    fn save_completed(
        &mut self,
        revision: u64,
        result: Result<(), String>,
        full: bool,
        cx: &mut Context<Self>,
    ) {
        let before = self.save.status();
        let error = match result {
            Err(error) => {
                // A later draft-only write cannot repair an earlier failed session.
                self.save.full_pending = true;
                let seconds = 1u64 << self.save.failures.min(5);
                self.save.failures = self.save.failures.saturating_add(1);
                if self.storage_readable && self.save.retry.is_none() {
                    self.save.retry = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(seconds))
                            .await;
                        let _ = weak.update(cx, |this, _| {
                            this.retry_save();
                        });
                    }));
                }
                Some(format!(
                    "会话保存失败：{error}。修改尚未写入磁盘，将自动重试。"
                ))
            }
            Ok(()) if full => {
                self.save.retry = None;
                self.save.failures = 0;
                None
            }
            Ok(()) if self.save.failures != 0 => return,
            Ok(()) => None,
        };
        if error.is_none() {
            self.save.persisted = self.save.persisted.max(revision);
        }
        if self.storage_error != error || before != self.save.status() {
            self.storage_error = error;
            cx.notify();
        }
    }

    pub(super) fn retry_save(&mut self) {
        self.save.retry = None;
        if self.storage_readable && self.save.full_pending && self.save.failures != 0 {
            self.enqueue_save(None);
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        crate::macos_desktop::recent_projects(self, cx);
        self.save.full_pending = true;
        self.save_draft(cx);
    }

    // Continuous typing in another session must not leave a completed
    // run represented by its crash checkpoint on disk.
    pub(super) fn save_finished_session(&mut self, id: Uuid) {
        if self.storage_readable {
            self.save.dirty_sessions.insert(id);
            self.save.revision += 1;
            self.save
                .drafts_pending
                .insert(self.history.active, self.history.active().draft.clone());
            self.enqueue_save(None);
        }
    }

    pub fn save_session(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.save.dirty_sessions.insert(id);
        self.save_draft(cx);
    }

    pub fn save_draft(&mut self, cx: &mut Context<Self>) {
        if !self.storage_readable {
            return;
        }
        self.save
            .drafts_pending
            .insert(self.history.active, self.history.active().draft.clone());
        self.save.revision += 1;
        // Keep the first deadline even when typing keeps resetting the idle timer.
        if self.save.deadline.is_none() {
            self.save.deadline = Some(Self::draft_timer(2000, cx));
            cx.notify();
        }
        self.save.delay = Some(Self::draft_timer(300, cx));
    }

    fn draft_timer(ms: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(ms))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.enqueue_save(None);
                cx.notify();
            });
        })
    }

    pub(super) fn save_draft_attachments(&mut self, cx: &mut Context<Self>) {
        if !self.storage_readable {
            return;
        }
        let session = self.history.active();
        self.save.draft_attachments_pending.insert(
            session.id,
            DraftAttachments {
                images: session.draft_images.clone(),
                references: session.draft_references.clone(),
            },
        );
        self.save_draft(cx);
    }

    fn enqueue_save(&mut self, complete: Option<tokio::sync::oneshot::Sender<Result<(), String>>>) {
        self.save.delay = None;
        self.save.deadline = None;
        if let Some(sender) = &self.save.sender {
            let (history, dirty_sessions, session_order) = if self.save.full_pending {
                self.save.dirty_sessions.clear();
                self.save.drafts_pending.clear();
                self.save.draft_attachments_pending.clear();
                let mut history = self.history.clone();
                for session in &mut history.sessions {
                    if let Some(run) = self.runs.get(&session.id) {
                        run.checkpoint_session(session);
                    }
                }
                (Some(history), Vec::new(), Vec::new())
            } else if !self.save.dirty_sessions.is_empty() {
                // A final draft capture can be newer than a pending patch.
                self.save
                    .drafts_pending
                    .retain(|id, _| !self.save.dirty_sessions.contains(id));
                self.save
                    .draft_attachments_pending
                    .retain(|id, _| !self.save.dirty_sessions.contains(id));
                let dirty: Vec<_> = self
                    .history
                    .sessions
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| self.save.dirty_sessions.contains(&s.id))
                    .map(|(ordinal, s)| {
                        let mut session = s.clone();
                        if let Some(run) = self.runs.get(&s.id) {
                            run.checkpoint_session(&mut session);
                        }
                        (ordinal, session)
                    })
                    .collect();
                let order: Vec<_> = self.history.sessions.iter().map(|s| s.id).collect();
                self.save.dirty_sessions.clear();
                (None, dirty, order)
            } else {
                (None, Vec::new(), Vec::new())
            };
            let result = sender.try_send(SaveRequest {
                history,
                dirty_sessions,
                session_order,
                drafts: self.save.drafts_pending.drain().collect(),
                draft_attachments: std::mem::take(&mut self.save.draft_attachments_pending),
                navigation: Some((self.history.active, self.history.preferred_partner)),
                access_mode: Some(self.history.access_mode),
                revision: self.save.revision,
                complete,
            });
            // A closed writer is restarted by the completion listener.
            self.save.full_pending = result.is_err();
            if let Err(error) = result {
                if let Some(complete) = error.into_inner().complete {
                    let _ = complete.send(Err("后台写入已中断".into()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn pending_steering_keeps_prior_tools_before_the_new_user(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        workspace.update(cx, |w, cx| {
            let id = w.history.active;
            w.history.active_mut().push(Role::User, "original".into());
            w.run_mut(id).pending = Some((
                id,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            w.begin_steering_turn(id);
            w.history.active_mut().push(Role::User, "steer".into());
            let call = tools::ToolCall {
                id: "late".into(),
                name: "write_file".into(),
                arguments: serde_json::json!({}),
            };
            w.run_mut(id)
                .transcript
                .push(generation::ContentBlock::ToolCall(call));
            let mut copy = w.history.active().clone();
            w.run(id).checkpoint_session(&mut copy);
            assert_eq!(copy.interrupted_turn(), Some((2, true)));
            assert_eq!(copy.messages[2].text, "steer");
            assert!(copy.messages[3].blocks.is_empty());
            assert_eq!(w.history.active().messages.len(), 2);
            let request = crate::compaction::request_messages(&copy, provider::Protocol::Anthropic);
            assert_eq!(request[1]["content"][0]["id"], "late");
            assert_eq!(request[2]["content"][0]["tool_use_id"], "late");
            assert!(
                request[2]["content"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains("未确认")
            );
            assert_eq!(request[3]["content"], "steer");
        });
    }

    #[gpui::test]
    fn live_checkpoint_round_trips_and_final_reply_replaces_it(cx: &mut gpui::TestAppContext) {
        use generation::ContentBlock;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let workspace = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        let (sender, receiver) = async_channel::unbounded();
        let persist = |request: SaveRequest| {
            let (tx, rx) = async_channel::unbounded();
            let (results, completed) = async_channel::unbounded();
            tx.try_send(request).unwrap();
            drop(tx);
            provider::runtime()
                .unwrap()
                .block_on(write_requests(rx, path.clone(), results));
            completed.try_recv().unwrap().1.unwrap();
            History::load(&path).unwrap()
        };
        let call = |id: &str| tools::ToolCall {
            id: id.into(),
            name: "write_file".into(),
            arguments: serde_json::json!({"path":"a"}),
        };
        let id = workspace.update(cx, |w, cx| {
            w.save.sender = Some(sender);
            w.save.full_pending = true;
            let id = w.history.active;
            w.history.active_mut().push(Role::User, "更新文件".into());
            let run = w.run_mut(id);
            run.pending = Some((
                id,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            run.transcript.push(ContentBlock::Text("开始".into()));
            w.schedule_checkpoint(id, false, cx);
            id
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_secs(3));
        cx.run_until_parked();
        let first = persist(receiver.try_recv().unwrap());
        assert_eq!(first.active().interrupted_turn(), Some((0, true)));
        assert!(first.active().retry_prefix(0).is_err());
        workspace.update(cx, |w, cx| {
            assert_eq!(w.history.active().messages.len(), 1);
            let run = w.run_mut(id);
            run.transcript.push(ContentBlock::ToolCall(call("a")));
            run.transcript.push(ContentBlock::ToolCall(call("b")));
            let mut done = tools::rejected(call("a"), "已写入".into());
            done.success = true;
            run.tool_activity.push(done);
            run.tool_activity
                .push(tools::rejected(call("b"), "执行中…".into()));
            w.schedule_checkpoint(id, false, cx);
            w.schedule_checkpoint(id, true, cx);
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(250));
        cx.run_until_parked();
        let history = persist(receiver.try_recv().unwrap());
        let notice = &history.active().messages[1];
        assert!(notice.tools[0].success);
        assert!(notice.tools[1].result.contains("尚未确认"));
        let messages =
            crate::compaction::request_messages(history.active(), provider::Protocol::OpenAi);
        assert_eq!(messages[1]["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(messages[2]["content"], "已写入");
        assert_eq!(messages[3]["tool_call_id"], "b");
        workspace.update(cx, |w, _| {
            assert_eq!(w.run(id).tool_activity[1].result, "执行中…");
            w.runs.remove(&id);
            w.history.active_mut().push(Role::Agent, "完成".into());
            w.save_finished_session(id);
        });
        let final_history = persist(receiver.try_recv().unwrap());
        assert_eq!(final_history.active().messages.len(), 2);
        assert_eq!(final_history.active().messages[1].text, "完成");
        assert!(final_history.active().interrupted_turn().is_none());
    }

    #[gpui::test]
    fn typing_flushes_at_deadline_and_old_ack_does_not_clear_new_edits(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        let (sender, receiver) = async_channel::unbounded();
        workspace.update(cx, |w, _| {
            w.save.sender = Some(sender);
            w.save.full_pending = false;
        });
        for i in 0..10 {
            assert!(receiver.is_empty());
            workspace.update(cx, |w, cx| {
                w.history.active_mut().draft = i.to_string();
                w.save_draft(cx);
                assert_eq!(w.save.status(), Some("待保存"));
            });
            cx.run_until_parked();
            cx.background_executor
                .advance_clock(std::time::Duration::from_millis(200));
            cx.run_until_parked();
        }
        let first = receiver.try_recv().unwrap();
        assert_eq!(first.drafts[0].1, "9");
        workspace.update(cx, |w, cx| {
            assert_eq!(w.save.status(), Some("保存中…"));
            w.history.active_mut().draft = "next".into();
            w.save_draft(cx);
            w.save_completed(first.revision, Ok(()), false, cx);
            assert_eq!(w.save.status(), Some("待保存"));
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        let next = receiver.try_recv().unwrap();
        assert_eq!(next.drafts[0].1, "next");
        workspace.update(cx, |w, cx| {
            w.save_completed(next.revision, Ok(()), false, cx);
            assert_eq!(w.save.status(), None);
        });
        cx.background_executor
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        assert!(receiver.is_empty());
    }

    #[gpui::test]
    fn manual_retry_writes_latest_capture_after_disk_error(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let workspace = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        let db = directory.path().join("glint-agent.sqlite3");
        let connection = rusqlite::Connection::open(db).unwrap();
        connection
            .execute_batch(
                "CREATE TRIGGER fail_save BEFORE INSERT ON sessions
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        let (send, mut barrier) = tokio::sync::oneshot::channel();
        workspace.update(cx, |w, cx| {
            w.history.active_mut().draft = "old".into();
            w.save_draft(cx);
            w.save.full_pending = true;
            w.enqueue_save(Some(send));
        });
        cx.run_until_parked();
        assert!(
            barrier
                .try_recv()
                .unwrap()
                .unwrap_err()
                .contains("simulated write failure")
        );
        connection.execute_batch("DROP TRIGGER fail_save").unwrap();
        workspace.update(cx, |w, cx| {
            assert_eq!(w.save.status(), Some("未保存"));
            w.save_draft(cx);
            w.history.active_mut().draft = "last capture".into();
            w.retry_save();
            assert!(w.save.retry.is_none());
        });
        cx.run_until_parked();
        assert_eq!(History::load(&path).unwrap().active().draft, "last capture");
        workspace.update(cx, |w, _| {
            assert!(w.storage_error.is_none());
            assert_eq!(w.save.status(), None);
        });
    }

    #[gpui::test]
    fn closed_writer_recovers_with_full_snapshot(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let workspace = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        workspace.update(cx, |w, cx| {
            w.save.sender.as_ref().unwrap().close();
            w.history.active_mut().draft = "recovered".into();
            w.save_draft(cx);
            w.enqueue_save(None);
            assert!(w.save.full_pending);
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(History::load(&path).unwrap().active().draft, "recovered");
    }

    #[gpui::test]
    fn failure_retries_latest_full_snapshot_without_more_edits(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        let (sender, receiver) = async_channel::unbounded();
        workspace.update(cx, |w, cx| {
            w.save.sender = Some(sender);
            w.save.revision = 2;
            w.history.active_mut().draft = "latest".into();
            w.save_completed(1, Err("disk busy".into()), true, cx);
            w.save_completed(2, Ok(()), false, cx);
            assert!(w.storage_error.is_some());
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let retry = receiver.try_recv().unwrap();
        assert_eq!(retry.history.unwrap().active().draft, "latest");
        workspace.update(cx, |w, cx| {
            w.save_completed(2, Ok(()), true, cx);
            assert!(w.storage_error.is_none());
            assert_eq!(w.save.failures, 0);
        });
    }

    #[gpui::test]
    fn adding_and_removing_composer_images_only_queues_the_active_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        let (sender, receiver) = async_channel::unbounded();
        let (id, composer) = workspace.update(cx, |workspace, _| {
            workspace.save.full_pending = false;
            workspace.save.sender = Some(sender);
            (workspace.history.active, workspace.composer.clone())
        });
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        composer.update(cx, |composer, cx| {
            composer.set_draft("draft", vec![image.clone()], cx);
            cx.emit(ComposerEvent::AttachmentsChanged);
        });
        workspace.update(cx, |workspace, _| workspace.enqueue_save(None));
        let request = receiver.try_recv().unwrap();
        assert!(request.history.is_none());
        assert_eq!(request.draft_attachments[&id].images, vec![image]);

        composer.update(cx, |composer, cx| composer.clear_attachments(cx));
        workspace.update(cx, |workspace, _| workspace.enqueue_save(None));
        let request = receiver.try_recv().unwrap();
        assert!(request.history.is_none());
        assert!(request.draft_attachments[&id].images.is_empty());
    }

    #[gpui::test]
    fn switching_saves_only_navigation_and_all_pending_drafts(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let workspace =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        let (sender, receiver) = async_channel::unbounded();
        workspace.update(cx, |workspace, cx| {
            let first = workspace.history.active;
            workspace
                .history
                .active_mut()
                .push(Role::User, "large history".repeat(10000));
            workspace.history.new_session_for(None);
            let second = workspace.history.active;
            workspace.history.active = first;
            workspace
                .composer
                .update(cx, |composer, cx| composer.set_value("outgoing draft", cx));
            workspace.save.full_pending = false;
            workspace.save.sender = Some(sender);
            workspace.switch(second, cx);
            assert!(
                !workspace.save.full_pending,
                "navigation must not request a historical snapshot"
            );
            workspace.save.delay = None;
            workspace.enqueue_save(None);
            let request = receiver.try_recv().unwrap();
            assert!(request.history.is_none());
            assert_eq!(request.navigation, Some((second, None)));
            assert!(request.drafts.contains(&(first, "outgoing draft".into())));
            assert!(request.drafts.contains(&(second, String::new())));
        });
    }

    #[tokio::test]
    async fn lightweight_navigation_preserves_messages_and_coalesces_with_snapshots() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        history
            .active_mut()
            .push(Role::User, "large history".repeat(10000));
        let first = history.active;
        history.new_session_for(None);
        history
            .active_mut()
            .push(Role::Agent, "second message".into());
        let second = history.active;
        history.active = first;
        history.save(&path).unwrap();
        for full in [false, true] {
            let (sender, receiver) = async_channel::unbounded();
            let (results, completed) = async_channel::unbounded();
            if full {
                sender
                    .try_send(SaveRequest {
                        history: Some(history.clone()),
                        revision: 1,
                        ..Default::default()
                    })
                    .unwrap();
            }
            sender
                .try_send(SaveRequest {
                    drafts: vec![
                        (first, "first draft".into()),
                        (second, "second draft".into()),
                    ],
                    navigation: Some((second, None)),
                    revision: 2,
                    ..Default::default()
                })
                .unwrap();
            drop(sender);
            write_requests(receiver, path.clone(), results).await;
            completed.recv().await.unwrap().1.unwrap();
            let saved = History::load(&path).unwrap();
            assert_eq!(saved.active, second);
            assert_eq!(saved.active().draft, "second draft");
            let previous = saved.sessions.iter().find(|s| s.id == first).unwrap();
            assert_eq!(previous.draft, "first draft");
            assert_eq!(previous.messages[0].text, "large history".repeat(10000));
            assert_eq!(saved.active().messages[0].text, "second message");
        }
    }

    #[tokio::test]
    async fn newer_dispatch_supersedes_full_queue_snapshot_in_one_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let mut history = History::default();
        let id = history.active;
        let queued = crate::model::QueuedPrompt::new(
            7,
            &Default::default(),
            &ComposerSubmission::text("只发送一次"),
        );
        history.active_mut().queued.push(queued);
        let mut sent = history.active().clone();
        sent.queued.clear();
        sent.push(Role::User, "只发送一次".into());
        let (sender, receiver) = async_channel::unbounded();
        let (results, completed) = async_channel::unbounded();
        sender
            .try_send(SaveRequest {
                history: Some(history),
                revision: 1,
                ..Default::default()
            })
            .unwrap();
        sender
            .try_send(SaveRequest {
                dirty_sessions: vec![(0, sent)],
                session_order: vec![id],
                revision: 2,
                ..Default::default()
            })
            .unwrap();
        drop(sender);
        write_requests(receiver, path.clone(), results).await;
        completed.recv().await.unwrap().1.unwrap();
        let saved = History::load(&path).unwrap();
        assert!(saved.active().queued.is_empty());
        assert_eq!(saved.active().messages.len(), 1);
        assert_eq!(saved.active().messages[0].text, "只发送一次");
    }

    #[tokio::test]
    async fn draft_updates_preserve_messages_and_follow_full_snapshots() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        history
            .active_mut()
            .push(Role::User, "large history".repeat(1000));
        let id = history.active;
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        let reference = ComposerReference::file("src/main.rs", false);
        let (sender, receiver) = async_channel::unbounded();
        let (results, completed) = async_channel::unbounded();
        sender
            .try_send(SaveRequest {
                history: Some(history),
                revision: 1,
                ..Default::default()
            })
            .unwrap();
        sender
            .try_send(SaveRequest {
                drafts: vec![(id, "new draft".into())],
                draft_attachments: [(
                    id,
                    DraftAttachments {
                        images: vec![image.clone()],
                        references: vec![reference.clone()],
                    },
                )]
                .into(),
                revision: 2,
                ..Default::default()
            })
            .unwrap();
        drop(sender);
        write_requests(receiver, path.clone(), results).await;
        completed.recv().await.unwrap().1.unwrap();
        let saved = History::load(&path).unwrap();
        assert_eq!(saved.active().draft, "new draft");
        assert_eq!(saved.active().draft_images, vec![image]);
        assert_eq!(saved.active().draft_references, vec![reference]);
        assert_eq!(
            saved.active().messages[0].text,
            "large history".repeat(1000)
        );

        // A later standalone draft uses the UPDATE path, without any history snapshot.
        let (sender, receiver) = async_channel::unbounded();
        let (results, completed) = async_channel::unbounded();
        sender
            .try_send(SaveRequest {
                drafts: vec![(id, "latest".into())],
                draft_attachments: [(
                    id,
                    DraftAttachments {
                        images: vec![],
                        references: vec![],
                    },
                )]
                .into(),
                revision: 3,
                ..Default::default()
            })
            .unwrap();
        drop(sender);
        write_requests(receiver, path.clone(), results).await;
        completed.recv().await.unwrap().1.unwrap();
        let saved = History::load(&path).unwrap();
        assert_eq!(saved.active().draft, "latest");
        assert!(saved.active().draft_images.is_empty());
        assert!(saved.active().draft_references.is_empty());
        assert_eq!(
            saved.active().messages[0].text,
            "large history".repeat(1000)
        );
    }

    #[tokio::test]
    async fn writer_coalesces_snapshots_and_flushes_the_latest_revision() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let (sender, receiver) = async_channel::unbounded();
        let (results, completed) = async_channel::unbounded();
        let mut history = History::default();
        history.active_mut().draft = "old".into();
        let (done_one, flushed_one) = tokio::sync::oneshot::channel();
        sender
            .try_send(SaveRequest {
                history: Some(history.clone()),
                revision: 1,
                complete: Some(done_one),
                ..Default::default()
            })
            .unwrap();
        history.active_mut().draft = "latest".into();
        let (done_two, flushed_two) = tokio::sync::oneshot::channel();
        sender
            .try_send(SaveRequest {
                history: Some(history),
                revision: 2,
                complete: Some(done_two),
                ..Default::default()
            })
            .unwrap();
        drop(sender);
        write_requests(receiver, path.clone(), results).await;
        flushed_one.await.unwrap().unwrap();
        flushed_two.await.unwrap().unwrap();
        let (revision, result, full) = completed.recv().await.unwrap();
        assert!(full);
        assert_eq!(revision, 2);
        result.unwrap();
        assert!(completed.try_recv().is_err());
        assert_eq!(History::load(&path).unwrap().active().draft, "latest");
    }

    #[gpui::test]
    fn incremental_session_save_only_clones_dirty_session_and_persists_to_sqlite(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut initial = History::default();
        initial
            .active_mut()
            .push(Role::User, "existing large history".repeat(500));
        let first_id = initial.active;
        initial.save(&path).unwrap();

        let workspace = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        let (sender, receiver) = async_channel::unbounded();
        let (new_id, composer) = workspace.update(cx, |workspace, cx| {
            assert!(!workspace.save.full_pending);
            workspace.save.sender = Some(sender);
            workspace.history.new_default_session();
            let new_id = workspace.history.active;
            workspace.save_session(new_id, cx);
            (new_id, workspace.composer.clone())
        });
        composer.update(cx, |composer, cx| {
            composer.set_draft("hello", Vec::new(), cx);
            cx.emit(ComposerEvent::Changed("hello".into()));
        });
        workspace.update(cx, |workspace, _| workspace.enqueue_save(None));
        let request = receiver.try_recv().unwrap();
        assert!(
            request.history.is_none(),
            "save_session must not clone full history on the main thread"
        );
        assert_eq!(request.dirty_sessions.len(), 1);
        assert_eq!(request.dirty_sessions[0].1.id, new_id);

        let (results, completed) = async_channel::unbounded();
        let (tx, rx) = async_channel::unbounded();
        tx.try_send(request).unwrap();
        drop(tx);
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(write_requests(rx, path.clone(), results));
        completed.try_recv().unwrap().1.unwrap();

        let loaded = History::load(&path).unwrap();
        assert_eq!(loaded.active, new_id);
        assert_eq!(loaded.sessions.len(), 2);
        let first = loaded.sessions.iter().find(|s| s.id == first_id).unwrap();
        assert_eq!(first.messages[0].text, "existing large history".repeat(500));
    }
}
