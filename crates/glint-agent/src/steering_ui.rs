//! Keep visible conversation turns aligned with steering applied at model boundaries.
use super::*;
use generation::ContentBlock;

impl SessionRun {
    pub(super) fn visible_transcript(&self) -> &[ContentBlock] {
        if self.steering_waiting {
            &[]
        } else {
            &self.transcript[self.segment_start.min(self.transcript.len())..]
        }
    }
    pub(super) fn visible_tools(&self) -> &[tools::ToolRecord] {
        if self.steering_waiting {
            &[]
        } else {
            self.segment_tools()
        }
    }
    pub(super) fn segment_tools(&self) -> &[tools::ToolRecord] {
        &self.tool_activity[self.segment_tool_start.min(self.tool_activity.len())..]
    }
    pub(super) fn is_live_steering_message(&self, index: usize) -> bool {
        self.steering_waiting && self.steering_message == Some(index)
    }
    pub(super) fn segment_timings(&self) -> std::collections::BTreeMap<usize, u64> {
        self.thinking_timings
            .snapshot()
            .into_iter()
            .filter(|(index, _)| *index < self.transcript.len())
            .filter_map(|(index, ms)| {
                index
                    .checked_sub(self.segment_start)
                    .map(|index| (index, ms))
            })
            .collect()
    }
}

impl AgentWorkspace {
    pub(super) fn begin_steering_turn(&mut self, id: Uuid) {
        if self.run(id).steering_waiting {
            return;
        }
        let run = self.run(id);
        let blocks = run.visible_transcript().to_vec();
        let tools = run.visible_tools().to_vec();
        let timings = run.segment_timings();
        let anchor = self
            .history
            .sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.messages.len());
        let mut message_index = None;
        if !blocks.is_empty() || !tools.is_empty() {
            if let Some(session) = self
                .history
                .sessions
                .iter_mut()
                .find(|session| session.id == id)
            {
                session.push(Role::Agent, block_text(&blocks));
                let index = session.messages.len() - 1;
                let message = &mut session.messages[index];
                message.steered = true;
                message.blocks = blocks;
                message.tools = tools;
                message.thinking_ms = timings;
                message_index = Some(index);
            }
        }
        let run = self.run_mut(id);
        run.steering_message = message_index;
        run.steering_anchor = anchor;
        run.steering_waiting = true;
    }

    pub(super) fn refresh_steering_turn(&mut self, id: Uuid) {
        let run = self.run(id);
        let Some(index) = run.steering_message.or(run.steering_anchor) else {
            return;
        };
        let insert = run.steering_message.is_none();
        let blocks = run.transcript[run.segment_start.min(run.transcript.len())..].to_vec();
        let tools =
            run.tool_activity[run.segment_tool_start.min(run.tool_activity.len())..].to_vec();
        let timings = run.segment_timings();
        if insert && blocks.is_empty() && tools.is_empty() {
            return;
        }
        if let Some(session) = self.history.sessions.iter_mut().find(|s| s.id == id) {
            if insert {
                session.push(Role::Agent, String::new());
                let message = session.messages.pop().unwrap();
                session.messages.insert(index, message);
            }
            if let Some(message) = session.messages.get_mut(index) {
                message.steered = true;
                message.text = block_text(&blocks);
                message.blocks = blocks;
                message.tools = tools;
                message.thinking_ms = timings;
                let key = format!("{id}:{index}");
                if insert {
                    self.process_panels.borrow_mut().remove(&key);
                } else if let Some(entry) = self.process_panels.borrow_mut().get_mut(&key) {
                    entry.invalidate_completed_cache();
                }
            }
            self.run_mut(id).steering_message = Some(index);
        }
    }

    pub(super) fn steering_applied(&mut self, id: Uuid, blocks: Vec<ContentBlock>) {
        self.run_mut(id).thinking_timings.observe(&blocks);
        self.run_mut(id).thinking_timings.finish();
        self.run_mut(id).transcript = blocks;
        self.refresh_steering_turn(id);
        let run = self.run_mut(id);
        run.segment_start = run.transcript.len();
        run.segment_tool_start = run.tool_activity.len();
        run.steering_message = None;
        run.steering_anchor = None;
        run.steering_waiting = false;
    }

    pub(super) fn finish_pending_steering(&mut self, id: Uuid) {
        if self.run(id).steering_waiting {
            let blocks = self.run(id).transcript.clone();
            self.steering_applied(id, blocks);
        }
    }
}

pub(super) fn block_text(blocks: &[ContentBlock]) -> String {
    blocks
        .iter()
        .filter_map(|block| {
            if let ContentBlock::Text(text) = block {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn steering_before_first_output_still_places_preceding_work_before_the_new_user(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let host =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        host.update(cx, |host, _| {
            let id = host.history.active;
            host.history
                .active_mut()
                .push(Role::User, "first task".into());
            host.begin_steering_turn(id);
            host.history
                .active_mut()
                .push(Role::User, "new instruction".into());
            host.steering_applied(id, vec![ContentBlock::Text("first response".into())]);
            let messages = &host.history.active().messages;
            assert_eq!(messages.len(), 3);
            assert_eq!(messages[1].text, "first response");
            assert!(matches!(messages[1].role, Role::Agent));
            assert_eq!(messages[2].text, "new instruction");
        });
    }

    #[gpui::test]
    fn steering_creates_distinct_turns_and_retains_tool_records_after_reload(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let host =
            cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
        host.update(cx, |host, cx| {
            host.storage_readable = false;
            let id = host.history.active;
            host.history.active_mut().push(Role::User, "first task".into());
            let old = tools::rejected(tools::ToolCall { id: "old-tool".into(), name: "read_file".into(), arguments: serde_json::json!({"path":"old.rs"}) }, "old result".into());
            let new = tools::rejected(tools::ToolCall { id: "new-tool".into(), name: "read_file".into(), arguments: serde_json::json!({"path":"new.rs"}) }, "new result".into());
            let prefix = vec![ContentBlock::Thinking("old thinking".into()), ContentBlock::ToolResult(old.clone()), ContentBlock::Text("old answer".into())];
            host.run_mut(id).transcript = prefix.clone();
            host.run_mut(id).tool_activity = vec![old.clone()];
            host.begin_steering_turn(id);
            host.history.active_mut().push(Role::User, "steered task".into());
            assert!(host.run(id).visible_transcript().is_empty(), "pending steering must not duplicate the preceding work below the new user message");
            assert_eq!(host.history.active().messages.len(), 3);
            assert_eq!(host.history.active().messages[1].tools[0].call.id, "old-tool");
            host.steering_applied(id, prefix.clone());
            let mut blocks = prefix;
            blocks.extend([ContentBlock::Thinking("new thinking".into()), ContentBlock::ToolResult(new.clone()), ContentBlock::Text("new answer".into())]);
            host.run_mut(id).transcript = blocks.clone();
            host.run_mut(id).tool_activity.push(new);
            assert!(matches!(&host.run(id).visible_transcript()[0], ContentBlock::Thinking(text) if text == "new thinking"));
            assert_eq!(host.run(id).visible_tools().len(), 1);
            assert_eq!(host.run(id).visible_tools()[0].call.id, "new-tool");
            host.begin_steering_turn(id);
            host.history.active_mut().push(Role::User, "third task".into());
            host.steering_applied(id, blocks);
            let messages = &host.history.active().messages;
            assert_eq!(messages.len(), 5);
            assert!(matches!(messages[0].role, Role::User));
            assert!(matches!(messages[1].role, Role::Agent));
            assert!(matches!(messages[2].role, Role::User));
            assert!(matches!(messages[3].role, Role::Agent));
            assert!(matches!(messages[4].role, Role::User));
            assert_eq!(messages[3].text, "new answer");
            assert_eq!(messages[3].tools.len(), 1);
            assert_eq!(messages[3].tools[0].call.id, "new-tool");
            let path = directory.path().join("saved/sessions.json");
            host.history.save(&path).unwrap();
            let history = History::load(&path).unwrap();
            assert_eq!(history.active().messages.len(), 5);
            assert_eq!(history.active().messages[1].text, "old answer");
            assert_eq!(history.active().messages[3].text, "new answer");
            assert!(history.active().messages[1].steered);
            assert!(history.active().messages[3].steered);
            assert!(!history.active().messages[1].checkpoint);
            assert!(!history.active().messages[3].checkpoint);

            let openai = provider::messages(&history.active().messages, provider::Protocol::OpenAi);
            assert!(
                openai.iter().any(|m| m["role"] == "assistant"
                    && m["tool_calls"][0]["id"] == "old-tool"
                    && m["tool_calls"][0]["function"]["name"] == "read_file"),
                "steered segment must replay pre-steering tool_calls in OpenAI protocol: {openai:?}"
            );
            assert!(
                openai.iter().any(|m| m["role"] == "tool"
                    && m["tool_call_id"] == "old-tool"
                    && m["content"] == "old result"),
                "steered segment must replay pre-steering tool result in OpenAI protocol: {openai:?}"
            );
            assert!(
                openai.iter().any(|m| m["role"] == "tool"
                    && m["tool_call_id"] == "new-tool"
                    && m["content"] == "new result"),
                "second steered segment must replay its tool result in OpenAI protocol: {openai:?}"
            );

            let anthropic =
                provider::messages(&history.active().messages, provider::Protocol::Anthropic);
            assert!(
                anthropic.iter().any(|m| m["role"] == "assistant"
                    && m["content"].as_array().is_some_and(|parts| parts
                        .iter()
                        .any(|p| p["type"] == "tool_use" && p["id"] == "old-tool"))),
                "steered segment must replay pre-steering tool_use in Anthropic protocol: {anthropic:?}"
            );
            assert!(
                anthropic.iter().any(|m| m["role"] == "user"
                    && m["content"].as_array().is_some_and(|parts| parts
                        .iter()
                        .any(|p| p["type"] == "tool_result"
                            && p["tool_use_id"] == "old-tool"
                            && p["content"] == "old result"))),
                "steered segment must replay pre-steering tool_result in Anthropic protocol: {anthropic:?}"
            );
            let _ = cx;
        });
    }

    #[gpui::test]
    fn steering_during_running_command_keeps_live_panel_and_streams_output(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(directory.path().join("sessions.json"), cx)
        });
        let (events_tx, events_rx) = async_channel::unbounded();
        let call = tools::ToolCall {
            id: "cmd-1".into(),
            name: "run_command".into(),
            arguments: serde_json::json!({"command": "cargo test"}),
        };
        let (session_id, key) = workspace.update(window, |host, cx| {
            host.storage_readable = false;
            let id = host.history.active;
            host.history
                .active_mut()
                .push(Role::User, "run tests".into());
            host.run_mut(id).pending = Some((id, cx.spawn(async move |_, _| {})));
            host.run_mut(id).transcript = vec![ContentBlock::ToolCall(call.clone())];
            host.run_mut(id).tool_activity = vec![tools::ToolRecord {
                call: call.clone(),
                result: "执行中…".into(),
                success: false,
                elapsed_ms: 0,
                live_output: Some("compiling…".into()),
                nested_tools: Default::default(),
                subagent: None,
                change: None,
            }];
            host.watch_tools(id, events_rx.clone(), cx);
            cx.notify();
            (id, format!("{id}:1"))
        });
        let _ = window.refresh();
        assert!(
            window.debug_bounds("stop-running-command").is_some(),
            "running command must render stop button before steering"
        );
        let initial_panel_id = workspace.read_with(window, |host, cx| {
            let entry = &host.process_panels.borrow()[&key];
            assert!(!entry.is_complete());
            assert!(entry.panel().read(cx).is_expanded());
            entry.panel().entity_id()
        });

        // Steer while the command is still running.
        workspace.update(window, |host, cx| {
            host.begin_steering_turn(session_id);
            host.history
                .active_mut()
                .push(Role::User, "after tests, check warnings".into());
            cx.notify();
        });
        let _ = window.refresh();
        assert!(
            window.debug_bounds("stop-running-command").is_some(),
            "running command must stay live (not marked interrupted) while steering is pending"
        );
        workspace.read_with(window, |host, cx| {
            let entry = &host.process_panels.borrow()[&key];
            assert_eq!(
                entry.panel().entity_id(),
                initial_panel_id,
                "steering must keep the same CollapsePanel entity alive"
            );
            assert!(!entry.is_complete());
            assert!(entry.panel().read(cx).is_expanded());
        });

        // Streaming command output must refresh the live steering turn without replacing the panel.
        events_tx
            .try_send(tools::ToolEvent::Output {
                call_id: call.id.clone(),
                output: "running 12 tests…".into(),
            })
            .unwrap();
        window.run_until_parked();
        let _ = window.refresh();
        workspace.read_with(window, |host, cx| {
            let msg = &host.history.active().messages[1];
            assert_eq!(
                msg.tools[0].live_output.as_deref(),
                Some("running 12 tests…")
            );
            let entry = &host.process_panels.borrow()[&key];
            assert_eq!(entry.panel().entity_id(), initial_panel_id);
            assert!(!entry.is_complete());
            assert!(entry.panel().read(cx).is_expanded());
        });

        // Once the command completes and steering is applied, the preceding turn finalizes cleanly.
        let finished = tools::ToolRecord {
            call: call.clone(),
            result: "exit: 0\nok".into(),
            success: true,
            elapsed_ms: 420,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        let final_blocks = vec![
            ContentBlock::ToolCall(call.clone()),
            ContentBlock::ToolResult(finished.clone()),
        ];
        events_tx
            .try_send(tools::ToolEvent::Completed(finished))
            .unwrap();
        events_tx
            .try_send(tools::ToolEvent::SteeringApplied(final_blocks))
            .unwrap();
        window.run_until_parked();
        let _ = window.refresh();
        assert!(
            window.debug_bounds("stop-running-command").is_none(),
            "completed command must clear stop button once steering is applied"
        );
        workspace.read_with(window, |host, cx| {
            assert!(!host.run(session_id).steering_waiting);
            let msg = &host.history.active().messages[1];
            assert!(msg.tools[0].success);
            let entry = &host.process_panels.borrow()[&key];
            assert!(entry.is_complete());
            assert!(!entry.panel().read(cx).is_expanded());
        });
    }
}
