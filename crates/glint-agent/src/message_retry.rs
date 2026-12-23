//! Recover the latest interrupted turn without discarding subsequent work.
use super::*;
use base64::Engine as _;
use gpui_glint::components::{PastedImage, Tooltip};

pub(super) struct Edit {
    pub session: Uuid,
    pub index: usize,
    composer: Entity<Composer>,
    pub error: Option<String>,
    _subscription: Subscription,
}

fn original_submission(message: &model::Message) -> Result<ComposerSubmission, &'static str> {
    let images = message
        .images
        .iter()
        .map(|image| {
            let format = gpui::ImageFormat::from_mime_type(&image.media_type)
                .ok_or("无法识别原消息的图片格式")?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(image.data.as_bytes())
                .map_err(|_| "无法读取原消息的图片")?;
            Ok::<_, &str>(PastedImage::new(format, bytes))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let text = message
        .display
        .as_ref()
        .map_or_else(|| message.text.clone(), |display| display.text.clone());
    let references = message
        .display
        .as_ref()
        .map(|display| display.attachments.clone())
        .unwrap_or_default();
    Ok(ComposerSubmission {
        text: text.into(),
        images,
        references,
    })
}

impl AgentWorkspace {
    pub(super) fn recovery_actions(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let session = self.history.active();
        if index + 1 != session.messages.len()
            || self.session_busy(session.id)
            || session.channel_group_member
            || self
                .message_edit
                .as_ref()
                .is_some_and(|e| e.session == session.id)
        {
            return None;
        }
        let (user, progress) = session.interrupted_turn()?;
        let p = self.theme.palette();
        let id = session.id;
        let action = |key: &'static str, label: String, kind: ButtonKind, icon: Icon| {
            Button::new(label)
                .icon(icon)
                .kind(kind)
                .size(ButtonSize::Small)
                .truncate_label()
                .theme(self.theme)
                .render()
                .id((key, index))
                .debug_selector(move || key.into())
        };
        let (label, icon) = if progress {
            ("继续任务", Icon::ArrowUp)
        } else {
            ("重新发送", Icon::Refresh)
        };
        let label = if session.model_changes.contains_key(&(index + 1))
            && let Some(model) = self.feed_selection(cx)
        {
            let verb = if progress { "继续" } else { "重试" };
            format!("用 {} {verb}", model.compact_label())
        } else {
            label.to_owned()
        };
        let recover = action("recover-turn", label, ButtonKind::Tinted, icon).on_click(
            cx.listener(move |this, _, _, cx| {
                if this.history.active != id
                    || this.history.active().interrupted_turn() != Some((user, progress))
                {
                    return;
                }
                if let Err(error) = this.recover_turn(user, progress, cx) {
                    this.provider_error = Some(error);
                    cx.notify();
                }
            }),
        );
        let row = div()
            .w_full()
            .min_w_0()
            .pl(px(24.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(recover);
        Some(if progress {
            row.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("保留已有记录，接着处理"),
            )
        } else {
            row.child(
                action(
                    "edit-interrupted-turn",
                    "编辑后发送".into(),
                    ButtonKind::Ghost,
                    Icon::Pencil,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.history.active == id {
                        this.start_message_edit(user, window, cx);
                    }
                })),
            )
        })
    }

    fn recover_turn(
        &mut self,
        user: usize,
        progress: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let session = self.history.active();
        let submission = if session.messages.last().is_some_and(|m| m.checkpoint) {
            ComposerSubmission::text(
                "请从最近的检查点继续上次任务。先核对已保存的工具结果、任务清单和实际状态。中断前的最后操作可能已经生效，结果未确认时先检查，不能确认的有副作用操作请先询问我，避免重复执行。",
            )
        } else if progress {
            ComposerSubmission::text(
                "请从上次中断处继续。先核对已有结果和当前状态，避免重复执行已完成的操作。",
            )
        } else {
            original_submission(&session.messages[user])?
        };
        self.try_send_replacing(
            session.id,
            submission,
            self.provider.clone(),
            false,
            (!progress).then_some(user),
            cx,
        )
    }

    pub(super) fn is_editing_message(&self, index: usize) -> bool {
        self.message_edit
            .as_ref()
            .is_some_and(|edit| edit.session == self.history.active && edit.index == index)
    }

    fn start_message_edit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.history.active();
        if self.session_busy(session.id)
            || session.channel_group_member
            || !session.can_retry_message(index)
        {
            return;
        }
        let message = &session.messages[index];
        let submission = match original_submission(message) {
            Ok(submission) => submission,
            Err(error) => {
                self.provider_error = Some(error.into());
                cx.notify();
                return;
            }
        };
        let id = session.id;
        let composer = cx.new(|cx| {
            let mut composer = Composer::new("编辑这条消息…", cx)
                .theme(self.theme)
                .clear_on_submit(false);
            composer.set_draft(submission.text.to_string(), submission.images, cx);
            composer.set_references(submission.references, cx);
            composer
        });
        let subscription = cx.subscribe(
            &composer,
            |this, _, event: &ComposerEvent, cx| match event {
                ComposerEvent::Submitted(submission) => {
                    this.retry_edited_message(submission.clone(), cx)
                }
                ComposerEvent::AttachmentError(error) => {
                    if let Some(edit) = &mut this.message_edit {
                        edit.error = Some(error.to_string());
                    }
                    cx.notify();
                }
                _ => {}
            },
        );
        window.focus(&composer.focus_handle(cx), cx);
        self.message_edit = Some(Edit {
            session: id,
            index,
            composer,
            error: None,
            _subscription: subscription,
        });
        self.sync_composer_run(cx);
        cx.notify();
    }

    fn retry_edited_message(&mut self, submission: ComposerSubmission, cx: &mut Context<Self>) {
        let Some(edit) = self.message_edit.as_ref() else {
            return;
        };
        let (id, index) = (edit.session, edit.index);
        if id != self.history.active || self.session_busy(id) {
            return;
        }
        if let Some(edit) = &mut self.message_edit {
            edit.error = None;
        }
        if let Err(error) = self.try_send_replacing(
            id,
            submission,
            self.provider.clone(),
            false,
            Some(index),
            cx,
        ) {
            if let Some(edit) = &mut self.message_edit {
                edit.error = Some(error);
            }
        }
        cx.notify();
    }

    pub(super) fn message_retry_action(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let session = self.history.active();
        if self.session_busy(session.id)
            || session.channel_group_member
            || self.is_editing_message(index)
            || !session.can_retry_message(index)
        {
            return None;
        }
        let button = IconButton::new(Icon::Pencil, "编辑并重新发送")
            .id(("edit-failed-message", index))
            .plain()
            .theme(self.theme)
            .render()
            .debug_selector(move || format!("edit-failed-message-{index}"))
            .on_click(
                cx.listener(move |this, _, window, cx| this.start_message_edit(index, window, cx)),
            );
        Some(
            div()
                .flex()
                .items_center()
                .h(px(24.))
                .opacity(0.)
                .group_hover(
                    SharedString::from(format!("message-actions-{index}")),
                    |style| style.opacity(1.),
                )
                .child(
                    Tooltip::new(button, "编辑并重新发送")
                        .theme(self.theme)
                        .render(cx),
                ),
        )
    }

    pub(super) fn message_fork_action(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let session = self.history.active();
        if session.channel_group_member
            || self.is_editing_message(index)
            || session
                .messages
                .get(index)
                .is_none_or(|message| message.role != Role::Agent)
        {
            return None;
        }
        let button = IconButton::new(Icon::GitBranch, "从此处 Fork 新会话")
            .id(("fork-session-message", index))
            .plain()
            .theme(self.theme)
            .render()
            .debug_selector(move || format!("fork-session-message-{index}"))
            .on_click(cx.listener(move |this, _, _, cx| this.fork_session_at(index, cx)));
        Some(
            div().flex().items_center().h(px(24.)).child(
                Tooltip::new(button, "从此处 Fork 新会话")
                    .theme(self.theme)
                    .render(cx),
            ),
        )
    }

    pub(super) fn fork_session_at(&mut self, index: usize, cx: &mut Context<Self>) {
        self.capture_draft(cx);
        self.confirm_rollback = None;
        let source_id = self.history.active;
        if self.history.fork_session(source_id, index).is_some() {
            self.restore_draft(cx);
            self.page = crate::Page::Chat;
            self.open_conversation_at_latest();
            self.sync_skill_context(cx);
            self.save(cx);
            cx.notify();
        }
    }

    pub(super) fn message_rollback_action(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let session = self.history.active();
        if self.any_run_busy()
            || !self.queued_requests.is_empty()
            || self.edits_ui.undo_task.is_some()
            || session.channel_group_member
            || self.is_editing_message(index)
            || index + 1 >= session.messages.len()
        {
            return None;
        }
        let message = session.messages.get(index)?;
        if !matches!(message.role, Role::User | Role::Agent) {
            return None;
        }
        let session_id = session.id;
        let p = self.theme.palette();
        if self.confirm_rollback == Some((session_id, index)) {
            let file_count = self.checkpoint_rollback_file_count(index);
            let label = if file_count > 0 {
                format!("确认回滚 ({file_count} 个文件)")
            } else {
                "确认回滚".to_owned()
            };
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(24.))
                    .child(
                        div()
                            .id(("confirm-rollback-checkpoint", index))
                            .debug_selector(move || format!("confirm-rollback-checkpoint-{index}"))
                            .px_2()
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(rgb(0xdc2626))
                            .text_size(px(11.))
                            .text_color(rgb(0xffffff))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.rollback_checkpoint_at(index, cx);
                            }))
                            .child(label),
                    )
                    .child(
                        div()
                            .id(("cancel-rollback-checkpoint", index))
                            .debug_selector(move || format!("cancel-rollback-checkpoint-{index}"))
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_rollback = None;
                                cx.notify();
                            }))
                            .child("取消"),
                    ),
            );
        }
        let button = IconButton::new(Icon::Clock, "回滚到此检查点")
            .id(("rollback-checkpoint-message", index))
            .plain()
            .theme(self.theme)
            .render()
            .debug_selector(move || format!("rollback-checkpoint-message-{index}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.confirm_rollback = Some((session_id, index));
                cx.notify();
            }));
        Some(
            div().flex().items_center().h(px(24.)).child(
                Tooltip::new(button, "回滚代码与对话到此节点")
                    .theme(self.theme)
                    .render(cx),
            ),
        )
    }

    pub(super) fn message_copy_action(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let session = self.history.active();
        if self.is_editing_message(index) {
            return None;
        }
        let message = session.messages.get(index)?;
        message.copyable_markdown(session.id, index)?;
        let tooltip = match message.role {
            Role::User => "复制消息",
            Role::Agent => "复制总结",
            Role::Notice => return None,
        };
        let button = IconButton::new(Icon::Copy, tooltip)
            .id(("copy-message", index))
            .plain()
            .theme(self.theme)
            .render()
            .debug_selector(move || format!("copy-message-{index}"))
            .on_click(cx.listener(move |this, _, _, cx| this.copy_message_markdown(index, cx)));
        Some(
            div()
                .flex()
                .items_center()
                .h(px(24.))
                .child(Tooltip::new(button, tooltip).theme(self.theme).render(cx)),
        )
    }

    pub(super) fn copy_message_markdown(&mut self, index: usize, cx: &mut Context<Self>) {
        let session = self.history.active();
        let Some((role, markdown)) = session.messages.get(index).and_then(|message| {
            message
                .copyable_markdown(session.id, index)
                .map(|text| (message.role.clone(), text))
        }) else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(markdown));
        let toast = match role {
            Role::User => "已复制消息",
            Role::Agent | Role::Notice => "已复制总结",
        };
        self.git_ui.toasts.update(cx, |toasts, cx| {
            toasts.push(gpui_glint::components::Toast::new(toast), cx);
        });
    }

    pub(super) fn message_retry_editor(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let edit = self
            .message_edit
            .as_ref()
            .filter(|_| self.is_editing_message(index))?;
        let busy = self.session_busy(edit.session);
        let tokens = self.theme.tokens();
        edit.composer.update(cx, |composer, cx| {
            composer.set_theme(self.theme, cx);
            composer.set_disabled(busy, cx);
        });
        Some(
            div().child(
                div()
                    .id(("message-retry-editor", index))
                    .on_mouse_down_out(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                        if event.button == gpui::MouseButton::Left
                            && !this.session_busy(this.history.active)
                        {
                            this.message_edit = None;
                            this.sync_composer_run(cx);
                            cx.notify();
                        }
                    }))
                    .debug_selector(move || format!("message-retry-editor-{index}"))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(edit.composer.clone())
                    .when(!busy, |panel| {
                        panel.child(
                            div().flex().justify_end().child(
                                Button::new("取消")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .id(("cancel-message-edit", index))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.message_edit = None;
                                        this.sync_composer_run(cx);
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                    .when_some(edit.error.clone(), |panel, error| {
                        panel.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(8.))
                                .bg(rgb(tokens.danger_tint))
                                .text_size(px(12.))
                                .text_color(rgb(tokens.danger))
                                .child(error),
                        )
                    }),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_never_discards_partial_work_or_later_turns() {
        let mut session = model::Session::new();
        session.push(Role::User, "原始请求".into());
        session.push(Role::Notice, "请求失败：超时".into());
        session.draft = "下一条草稿".into();
        let prefix = session.retry_prefix(0).unwrap();
        assert!(prefix.messages.is_empty());
        assert_eq!(prefix.draft, "下一条草稿");
        session.push(Role::User, "新的请求".into());
        session.push(Role::Notice, "已停止回复。".into());
        assert!(session.retry_prefix(0).is_err());
        assert!(session.can_retry_message(2));
        session.messages[3]
            .blocks
            .push(generation::ContentBlock::Text("部分结果".into()));
        assert_eq!(session.interrupted_turn(), Some((2, true)));
        assert!(session.retry_prefix(2).is_err());
        session.messages[3].blocks = vec![generation::ContentBlock::ToolCall(tools::ToolCall {
            id: "call".into(),
            name: "write_file".into(),
            arguments: serde_json::json!({}),
        })];
        assert!(session.retry_prefix(2).is_err());
        session.push(Role::Agent, "完成".into());
        assert_eq!(session.interrupted_turn(), None);
    }

    #[gpui::test]
    fn reopened_checkpoint_only_allows_continuation(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let mut history = History::default();
        history.active_mut().push(Role::User, "检查任务".into());
        history
            .active_mut()
            .push(Role::Notice, model::CHECKPOINT_NOTICE.into());
        history.active_mut().messages[1].checkpoint = true;
        history.save(&path).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| AgentWorkspace::with_path(path, cx));
        window.run_until_parked();
        assert!(window.debug_bounds("recover-turn").is_some());
        assert!(window.debug_bounds("edit-interrupted-turn").is_none());
        host.update(window, |host, _| {
            assert!(!host.any_run_busy());
            assert!(host.history.active().retry_prefix(0).is_err());
        });
    }

    #[gpui::test]
    fn recovery_shows_edit_only_before_progress_and_keeps_history_on_validation_error(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("s.json"), cx));
        host.update(window, |host, cx| {
            let session = host.history.active_mut();
            session.project = None;
            session.push(Role::User, "检查改动".into());
            session.push(Role::Notice, "请求失败：超时".into());
            cx.notify();
        });
        window.run_until_parked();
        let button = window.debug_bounds("recover-turn").unwrap();
        assert!(window.debug_bounds("edit-interrupted-turn").is_some());
        window.simulate_click(button.center(), Default::default());
        host.update(window, |host, cx| {
            assert!(host.provider_error.is_some());
            let session = host.history.active_mut();
            assert_eq!(session.messages.len(), 2);
            session.messages[1]
                .blocks
                .push(generation::ContentBlock::Text("部分结果".into()));
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("recover-turn").is_some());
        assert!(window.debug_bounds("edit-interrupted-turn").is_none());
    }

    #[gpui::test]
    fn fork_button_creates_new_session_up_to_selected_agent_message(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("s.json"), cx));
        let source_id = host.update(window, |host, cx| {
            host.history.active_mut().push(Role::User, "Q1".into());
            host.history.active_mut().push(Role::Agent, "A1".into());
            host.history.active_mut().push(Role::User, "Q2".into());
            host.history.active_mut().push(Role::Agent, "A2".into());
            host.history.active_mut().title = "原始会话".into();
            let id = host.history.active;
            cx.notify();
            id
        });
        window.run_until_parked();

        let fork_bounds = window.debug_bounds("fork-session-message-1").unwrap();
        window.simulate_click(fork_bounds.center(), gpui::Modifiers::default());
        host.read_with(window, |host, _| {
            assert_ne!(host.history.active, source_id);
            let forked = host.history.active();
            assert_eq!(forked.title, "原始会话 (Fork)");
            assert_eq!(forked.messages.len(), 2);
            assert_eq!(forked.messages[0].text, "Q1");
            assert_eq!(forked.messages[1].text, "A1");
        });
    }

    #[gpui::test]
    fn copy_button_copies_agent_summary_markdown_only(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("s.json"), cx));
        host.update(window, |host, cx| {
            let session = host.history.active_mut();
            session.push(Role::User, "Q1".into());
            session.push(
                Role::Agent,
                "先查看代码\n\n## 任务总结\n- 完成 `A`\n- 验证 `B`".into(),
            );
            session.messages.last_mut().unwrap().blocks = vec![
                crate::generation::ContentBlock::Thinking("分析中".into()),
                crate::generation::ContentBlock::Text("先查看代码".into()),
                crate::generation::ContentBlock::ToolCall(crate::tools::ToolCall {
                    id: "call_1".into(),
                    name: "read".into(),
                    arguments: serde_json::json!({}),
                }),
                crate::generation::ContentBlock::Text("## 任务总结\n- 完成 `A`\n- 验证 `B`".into()),
            ];
            cx.notify();
        });
        window.run_until_parked();

        let user_copy_bounds = window.debug_bounds("copy-message-0").unwrap();
        window.simulate_click(user_copy_bounds.center(), gpui::Modifiers::default());
        assert_eq!(
            window
                .read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("Q1")
        );

        let copy_bounds = window.debug_bounds("copy-message-1").unwrap();
        window.simulate_click(copy_bounds.center(), gpui::Modifiers::default());
        assert_eq!(
            window
                .read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("## 任务总结\n- 完成 `A`\n- 验证 `B`")
        );
    }

    #[gpui::test]
    fn checkpoint_rollback_restores_modified_and_created_files_and_truncates_messages(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let existing = project.join("app.rs");
        let created = project.join("extra.rs");
        std::fs::write(&existing, "fn main() { /* v2 */ }\n").unwrap();
        std::fs::write(&created, "// created in turn 2\n").unwrap();

        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("s.json"), cx));
        host.update(window, |host, cx| {
            let session = host.history.active_mut();
            session.project = Some(project.clone());
            session.push(Role::User, "Turn 1".into());
            session.push(Role::Agent, "Done 1".into());
            session.push(Role::User, "Turn 2".into());
            session.push(Role::Agent, "Done 2".into());
            let c1 = crate::undo::tests::change(
                existing.clone(),
                Some("fn main() { /* v1 */ }\n"),
                "fn main() { /* v2 */ }\n",
            );
            let c2 = crate::undo::tests::change(
                created.clone(),
                None,
                "// created in turn 2\n",
            );
            session.messages[3].tools = vec![
                crate::tools::ToolRecord {
                    call: crate::tools::ToolCall {
                        id: "edit-1".into(),
                        name: "replace_in_file".into(),
                        arguments: serde_json::json!({}),
                    },
                    result: "ok".into(),
                    success: true,
                    change: Some(c1),
                    subagent: None,
                    elapsed_ms: 5,
                    live_output: None,
                    nested_tools: Default::default(),
                },
                crate::tools::ToolRecord {
                    call: crate::tools::ToolCall {
                        id: "write-2".into(),
                        name: "write_file".into(),
                        arguments: serde_json::json!({}),
                    },
                    result: "ok".into(),
                    success: true,
                    change: Some(c2),
                    subagent: None,
                    elapsed_ms: 5,
                    live_output: None,
                    nested_tools: Default::default(),
                },
            ];
            cx.notify();
        });
        window.run_until_parked();

        // First click opens inline confirmation; last message has no rollback button.
        assert!(window.debug_bounds("rollback-checkpoint-message-3").is_none());
        let rollback_btn = window.debug_bounds("rollback-checkpoint-message-1").unwrap();
        window.simulate_click(rollback_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let confirm_btn = window.debug_bounds("confirm-rollback-checkpoint-1").unwrap();
        window.simulate_click(confirm_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        assert_eq!(
            std::fs::read_to_string(&existing).unwrap(),
            "fn main() { /* v1 */ }\n"
        );
        assert!(!created.exists());
        host.read_with(window, |host, _| {
            let session = host.history.active();
            assert_eq!(session.messages.len(), 2);
            assert_eq!(session.messages[0].text, "Turn 1");
            assert_eq!(session.messages[1].text, "Done 1");
            assert!(host.provider_error.is_none());
        });
    }

    #[gpui::test]
    fn checkpoint_rollback_aborts_without_truncating_on_external_file_conflict(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let existing = project.join("app.rs");
        // Disk content differs from recorded `after` (simulating external edit).
        std::fs::write(&existing, "fn main() { /* external edit */ }\n").unwrap();

        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("s.json"), cx));
        host.update(window, |host, cx| {
            let session = host.history.active_mut();
            session.project = Some(project.clone());
            session.push(Role::User, "Turn 1".into());
            session.push(Role::Agent, "Done 1".into());
            session.push(Role::User, "Turn 2".into());
            session.push(Role::Agent, "Done 2".into());
            let c1 = crate::undo::tests::change(
                existing.clone(),
                Some("fn main() { /* v1 */ }\n"),
                "fn main() { /* v2 */ }\n",
            );
            session.messages[3].tools = vec![crate::tools::ToolRecord {
                call: crate::tools::ToolCall {
                    id: "edit-1".into(),
                    name: "replace_in_file".into(),
                    arguments: serde_json::json!({}),
                },
                result: "ok".into(),
                success: true,
                change: Some(c1),
                subagent: None,
                elapsed_ms: 5,
                live_output: None,
                nested_tools: Default::default(),
            }];
            cx.notify();
        });
        window.run_until_parked();

        let rollback_btn = window.debug_bounds("rollback-checkpoint-message-1").unwrap();
        window.simulate_click(rollback_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let confirm_btn = window.debug_bounds("confirm-rollback-checkpoint-1").unwrap();
        window.simulate_click(confirm_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        // External edit must NOT be overwritten, and conversation must NOT be truncated.
        assert_eq!(
            std::fs::read_to_string(&existing).unwrap(),
            "fn main() { /* external edit */ }\n"
        );
        host.read_with(window, |host, _| {
            assert_eq!(host.history.active().messages.len(), 4);
            assert!(host.provider_error.is_some());
        });
    }
}
