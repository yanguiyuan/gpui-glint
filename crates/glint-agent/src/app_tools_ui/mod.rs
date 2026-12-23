use super::*;
use gpui::{StyledText, TextRun};
use gpui_glint::components::ChainScroll;
use std::hash::{Hash, Hasher};

mod interactions;
mod presentation;
mod tool_panel;
mod transcript;
#[cfg(test)]
mod tests;

pub(crate) use presentation::{latest_working_action_label, tool_succeeded, tool_summary};
use presentation::*;

pub struct MarkdownView {
    source: SharedString,
    theme: ThemePreset,
    editor: Entity<gpui_glint::components::DocumentEditor>,
    root: Option<PathBuf>,
    fallback_roots: Vec<PathBuf>,
    last_used: std::time::Instant,
    follow_tail: bool,
    _link_subscription: Subscription,
}

pub struct ToolPanel {
    active: bool,
    task_panel: Option<Entity<gpui_glint::components::CollapsePanel>>,
    output_panel: Option<Entity<gpui_glint::components::CollapsePanel>>,
    cmd_scroll: ScrollHandle,
    output_scroll: ScrollHandle,
    output_scrollbar: gpui_glint::components::ScrollbarState,
    diff_scroll: ScrollHandle,
    signature: String,
    theme: ThemePreset,
    last_used: std::time::Instant,
    panel: Entity<gpui_glint::components::CollapsePanel>,
}

pub struct ProcessPanel {
    pub(super) review: std::cell::OnceCell<trajectory::ReviewCounts>,
    rows: std::rc::Rc<std::cell::RefCell<Option<Entity<crate::history_rows::HistoryRows>>>>,
    signature: u64,
    completed_source: Option<(usize, u64)>,
    theme: ThemePreset,
    complete: bool,
    last_used: std::time::Instant,
    panel: Entity<gpui_glint::components::CollapsePanel>,
}

impl ProcessPanel {
    pub(crate) fn invalidate_completed_cache(&mut self) {
        self.completed_source = None;
    }

    #[cfg(test)]
    pub(crate) fn is_complete(&self) -> bool {
        self.complete
    }

    #[cfg(test)]
    pub(crate) fn panel(&self) -> &Entity<gpui_glint::components::CollapsePanel> {
        &self.panel
    }
}

pub struct Question {
    pub request: crate::ask_question::Request,
    pub input: Entity<TextEntry>,
}

pub struct Approval {
    pub agent_id: Option<Uuid>,
    pub call: tools::ToolCall,
    pub respond: tokio::sync::oneshot::Sender<bool>,
}


impl AgentWorkspace {
    pub fn watch_tools(
        &mut self,
        id: Uuid,
        receiver: async_channel::Receiver<tools::ToolEvent>,
        cx: &mut Context<Self>,
    ) {
        let run = self.run_mut(id);
        run.tool_activity.clear();
        run.transcript.clear();
        run.thinking_timings = Default::default();
        run.tool_listener = Some(cx.spawn(async move |weak, cx| {
            while let Ok(event) = receiver.recv().await {
                let mut batch = vec![event];
                for _ in 0..255 {
                    match receiver.try_recv() {
                        Ok(event) => batch.push(event),
                        Err(_) => break,
                    }
                }
                let events = coalesce_tool_snapshots(batch);
                if weak
                    .update(cx, |this, cx| {
                        if !this.session_busy(id) {
                            return;
                        }
                        let is_active = id == this.history.active;
                        let mut should_notify = is_active;
                        let mut checkpoint = false;
                        let mut boundary = false;
                        for event in events {
                            match &event {
                                tools::ToolEvent::Started(_)
                                | tools::ToolEvent::Completed(_)
                                | tools::ToolEvent::SteeringApplied(_) => boundary = true,
                                tools::ToolEvent::Transcript(_)
                                | tools::ToolEvent::TranscriptAppend { .. }
                                | tools::ToolEvent::Output { .. }
                                | tools::ToolEvent::BatchProgress { .. } => checkpoint = true,
                                _ => {}
                            }
                            // Follow on the next layout only if the reader is still
                            // at the bottom of the previous layout. Scrolling back
                            // through history detaches until they return to the end.
                            if is_active
                                && !matches!(
                                    &event,
                                    tools::ToolEvent::ContextUsage { .. }
                                        | tools::ToolEvent::SubagentUpdated
                                )
                                && this.subagent_ui.selected.is_none()
                            {
                                scroll_follow::follow_if_at_bottom(&this.layout.scroll);
                            }
                            if !matches!(
                                &event,
                                tools::ToolEvent::Transcript(_)
                                    | tools::ToolEvent::TranscriptAppend { .. }
                                    | tools::ToolEvent::Output { .. }
                                    | tools::ToolEvent::ContextUsage { .. }
                                    | tools::ToolEvent::BatchProgress { .. }
                            ) {
                                should_notify = true;
                            }
                            match event {
                                tools::ToolEvent::SteeringApplied(blocks) => {
                                    this.steering_applied(id, blocks);
                                }
                                tools::ToolEvent::SteeringFailed(error) => {
                                    if is_active {
                                        this.provider_error = Some(format!(
                                            "引导未生效：{error}。补充要求已保存到会话。"
                                        ));
                                    }
                                }
                                tools::ToolEvent::TodoUpdated(todos) => {
                                    if let Some(session) = this
                                        .history
                                        .sessions
                                        .iter_mut()
                                        .find(|session| session.id == id)
                                    {
                                        session.todos = todos;
                                    }
                                    this.sync_todos(cx);
                                    this.save_session(id, cx);
                                }
                                tools::ToolEvent::SubagentUpdated => {
                                    let run = this.run_mut(id);
                                    if run
                                        .approval
                                        .as_ref()
                                        .and_then(|approval| approval.agent_id)
                                        .is_some_and(|agent_id| {
                                            run.subagents.lock().ok().is_some_and(|traces| {
                                                traces.iter().any(|trace| {
                                                    trace.id == agent_id && !trace.status.active()
                                                })
                                            })
                                        })
                                    {
                                        run.approval = None;
                                    }
                                    if is_active
                                        && this
                                            .selected_subagent()
                                            .is_some_and(|trace| trace.status.active())
                                    {
                                        if let Some(scroll) = this.selected_subagent_scroll() {
                                            scroll_follow::follow_if_at_bottom(&scroll);
                                        }
                                    }
                                }
                                tools::ToolEvent::BatchProgress { call_id, tools } => {
                                    if let Some(record) = this
                                        .run_mut(id)
                                        .tool_activity
                                        .iter_mut()
                                        .find(|r| r.call.id == call_id)
                                    {
                                        record.nested_tools = tools.into();
                                        this.refresh_steering_turn(id);
                                    }
                                }
                                tools::ToolEvent::Question(request) => {
                                    if !request.respond.is_closed() {
                                        let theme = this.theme;
                                        let input = cx.new(|cx| {
                                            TextEntry::new(cx, "输入回答…", "").theme(theme)
                                        });
                                        this.run_mut(id)
                                            .questions
                                            .push(Question { request, input });
                                    }
                                }
                                tools::ToolEvent::QuestionResolved(question_id) => {
                                    this.run_mut(id)
                                        .questions
                                        .retain(|q| q.request.id != question_id);
                                }
                                tools::ToolEvent::ApprovalResolved => {
                                    if this
                                        .run_mut(id)
                                        .approval
                                        .as_ref()
                                        .is_some_and(|a| a.respond.is_closed())
                                    {
                                        this.run_mut(id).approval = None;
                                    }
                                }
                                tools::ToolEvent::ContextUsage {
                                    provider_id,
                                    model,
                                    used_tokens,
                                    capacity_tokens,
                                } => {
                                    if let Some(session) = this
                                        .history
                                        .sessions
                                        .iter_mut()
                                        .find(|session| session.id == id)
                                    {
                                        session.context = Some(context_usage::ContextSnapshot {
                                            provider_id,
                                            model,
                                            used_tokens,
                                            capacity_tokens,
                                        });
                                    }
                                    this.sync_context_usage(cx);
                                }
                                tools::ToolEvent::RetryStatus(status) => {
                                    let changed = this.run(id).retry_status != status;
                                    this.run_mut(id).retry_status = status;
                                    if changed {
                                        should_notify = true;
                                    }
                                }
                                tools::ToolEvent::TranscriptAppend { index, suffix } => {
                                    let run = this.run_mut(id);
                                    generation::append_transcript(
                                        &mut run.transcript,
                                        index,
                                        &suffix,
                                    );
                                    this.refresh_steering_turn(id);
                                }
                                tools::ToolEvent::Transcript(blocks) => {
                                    let run = this.run_mut(id);
                                    if run.retry_status.is_some() {
                                        should_notify = true;
                                    }
                                    run.retry_status = None;
                                    run.thinking_timings.observe(&blocks);
                                    run.transcript = blocks;
                                    this.refresh_steering_turn(id);
                                }
                                tools::ToolEvent::Started(call) => {
                                    this.run_mut(id).tool_activity.push(tools::ToolRecord {
                                        call,
                                        result: "执行中…".into(),
                                        success: false,
                                        elapsed_ms: 0,
                                        live_output: None,
                                        nested_tools: Default::default(),
                                        subagent: None,
                                        change: None,
                                    });
                                    this.refresh_steering_turn(id);
                                }
                                tools::ToolEvent::Output { call_id, output } => {
                                    if let Some(record) =
                                        this.run_mut(id).tool_activity.iter_mut().find(|record| {
                                            record.call.id == call_id && record.result == "执行中…"
                                        })
                                    {
                                        record.live_output = Some(output);
                                        this.refresh_steering_turn(id);
                                    }
                                }
                                tools::ToolEvent::Approval {
                                    call,
                                    respond,
                                    agent_id,
                                } => {
                                    if *this.access.lock().unwrap() != tools::AccessMode::Ask {
                                        let _ = respond.send(true);
                                    } else {
                                        this.run_mut(id).approval = Some(Approval {
                                            call,
                                            respond,
                                            agent_id,
                                        });
                                    }
                                }
                                tools::ToolEvent::Completed(record) => {
                                    if record.call.name.starts_with("schedule_") {
                                        this.refresh_calendar(cx);
                                    }
                                    if record.success {
                                        let mut edited_paths = Vec::new();
                                        collect_edited_paths(&record, &mut edited_paths);
                                        if !edited_paths.is_empty() {
                                            this.reload_previews_after_external_change(
                                                &edited_paths,
                                                cx,
                                            );
                                        }
                                    }

                                    if let Some(existing) = this
                                        .run_mut(id)
                                        .tool_activity
                                        .iter_mut()
                                        .find(|item| item.call.id == record.call.id)
                                    {
                                        *existing = record;
                                    } else {
                                        this.run_mut(id).tool_activity.push(record);
                                    }
                                    this.refresh_steering_turn(id);
                                }
                            }
                        }
                        if checkpoint || boundary {
                            this.schedule_checkpoint(id, boundary, cx);
                        }
                        if should_notify {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    fn prune_tool_panels(
        &self,
        cache: &mut std::collections::HashMap<String, ToolPanel>,
        keep_key: &str,
    ) {
        const CAP: usize = 256;
        if cache.len() <= CAP {
            return;
        }
        let active_prefix = format!("{}:", self.history.active);
        let stale: Vec<_> = cache
            .keys()
            .filter(|k| k.as_str() != keep_key && !k.starts_with(&active_prefix))
            .cloned()
            .collect();
        for key in stale {
            if cache.len() <= CAP {
                break;
            }
            cache.remove(&key);
        }
        if cache.len() > CAP {
            let mut by_age: Vec<_> = cache
                .iter()
                .filter(|(k, _)| k.as_str() != keep_key)
                .map(|(k, v)| (v.last_used, k.clone()))
                .collect();
            by_age.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in by_age.into_iter().take(cache.len() - CAP) {
                cache.remove(&key);
            }
        }
    }

    fn prune_process_panels(
        &self,
        cache: &mut std::collections::HashMap<String, ProcessPanel>,
        keep_key: &str,
    ) {
        const CAP: usize = 64;
        if cache.len() <= CAP {
            return;
        }
        let active_prefix = format!("{}:", self.history.active);
        let stale: Vec<_> = cache
            .keys()
            .filter(|k| k.as_str() != keep_key && !k.starts_with(&active_prefix))
            .cloned()
            .collect();
        for key in stale {
            if cache.len() <= CAP {
                break;
            }
            cache.remove(&key);
        }
        if cache.len() > CAP {
            let mut by_age: Vec<_> = cache
                .iter()
                .filter(|(k, _)| k.as_str() != keep_key)
                .map(|(k, v)| (v.last_used, k.clone()))
                .collect();
            by_age.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in by_age.into_iter().take(cache.len() - CAP) {
                cache.remove(&key);
            }
        }
    }

    pub fn tool_records(
        &self,
        key: &str,
        records: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div().w_full().min_w_0().flex().flex_col().gap_1().children(
            records
                .iter()
                .map(|record| self.tool_panel(key, record, cx)),
        )
    }
}
