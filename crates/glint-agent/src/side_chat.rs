//! Non-blocking side-channel Q&A (`/btw` and toolbar toggle) that answers
//! questions from a read-only snapshot of the current session and live run
//! without interrupting, queueing behind, or mutating the main conversation.
use super::*;
use gpui::AnimationExt;
use gpui_glint::components::ChainScroll;
use serde_json::{Value, json};

const MAX_TOOL_RECORDS: usize = 24;
const MAX_ARGS_CHARS: usize = 160;
const MAX_RESULT_CHARS: usize = 260;
const MAX_TRANSCRIPT_CHARS: usize = 2400;

#[derive(Default)]
pub struct State {
    pub active_id: Option<Uuid>,
    pub question: String,
    pub answer: Option<String>,
    pub error: Option<String>,
    pub loading: bool,
    pub task: Option<Task<()>>,
    pub scroll: ScrollHandle,
}

impl State {
    pub fn visible(&self) -> bool {
        !self.question.is_empty() || self.loading || self.answer.is_some() || self.error.is_some()
    }
}

pub(super) fn side_mode_chip(active: bool) -> ComposerChip {
    ComposerChip::new("side_mode")
        .icon(Icon::MessageCircle)
        .label("旁路")
        .active(active)
}

impl AgentWorkspace {
    pub(super) fn toggle_side_mode(&mut self, cx: &mut Context<Self>) {
        self.side_mode = !self.side_mode;
        self.sync_side_mode_composer(cx);
        cx.notify();
    }

    pub(super) fn sync_side_mode_composer(&self, cx: &mut Context<Self>) {
        let active = self.side_mode;
        let placeholder = if active {
            "旁路提问（不中断当前任务）…"
        } else {
            "描述任务，或继续追问…"
        };
        self.composer.update(cx, |composer, cx| {
            composer.set_side_mode(active, cx);
            composer.set_chip(side_mode_chip(active), cx);
            composer.set_placeholder(placeholder, cx);
        });
    }

    pub(super) fn dismiss_side_chat(&mut self, session: Uuid, cx: &mut Context<Self>) {
        self.side_chats.remove(&session);
        self.markdown_views
            .borrow_mut()
            .retain(|key, _| !key.starts_with(&format!("side-chat:{session}:")));
        cx.notify();
    }

    pub(super) fn ask_side_question(
        &mut self,
        submission: ComposerSubmission,
        cx: &mut Context<Self>,
    ) {
        let session_id = self.history.active;
        let prompt = submission.prompt_text();
        let prompt = prompt.trim().to_owned();
        let display_question = submission.text.trim().to_owned();
        if prompt.is_empty() && submission.images.is_empty() {
            return;
        }
        let images = match images::prepare(&submission.images) {
            Ok(images) => images,
            Err(error) => {
                let entry = self.side_chats.entry(session_id).or_default();
                entry.question = if display_question.is_empty() {
                    "（图片提问）".into()
                } else {
                    display_question
                };
                entry.loading = false;
                entry.answer = None;
                entry.error = Some(error);
                entry.task = None;
                cx.notify();
                return;
            }
        };

        let question_label = if display_question.is_empty() {
            "（图片提问）".into()
        } else {
            display_question
        };

        let config = match self.side_chat_provider(session_id) {
            Ok(config) => config,
            Err(error) => {
                let entry = self.side_chats.entry(session_id).or_default();
                entry.question = question_label;
                entry.loading = false;
                entry.answer = None;
                entry.error = Some(error);
                entry.task = None;
                cx.notify();
                return;
            }
        };

        let key = if config.kind == provider::Kind::ChatGpt {
            String::new()
        } else {
            match config.key() {
                Ok(key) => key,
                Err(error) => {
                    let entry = self.side_chats.entry(session_id).or_default();
                    entry.question = question_label;
                    entry.loading = false;
                    entry.answer = None;
                    entry.error = Some(error);
                    entry.task = None;
                    cx.notify();
                    return;
                }
            }
        };

        let Some(session) = self.history.sessions.iter().find(|s| s.id == session_id) else {
            return;
        };
        let run = self.run(session_id);
        let messages = build_messages(session, run, config.protocol, &prompt, &images);

        let request =
            match provider::Request::start(config, key, messages, provider::Thinking::Off) {
                Ok(request) => request,
                Err(error) => {
                    let entry = self.side_chats.entry(session_id).or_default();
                    entry.question = question_label;
                    entry.loading = false;
                    entry.answer = None;
                    entry.error = Some(error);
                    entry.task = None;
                    cx.notify();
                    return;
                }
            };

        let request_id = Uuid::new_v4();
        let entry = self.side_chats.entry(session_id).or_default();
        entry.active_id = Some(request_id);
        entry.question = question_label;
        entry.answer = None;
        entry.error = None;
        entry.loading = true;
        entry.scroll = ScrollHandle::new();

        let task = cx.spawn(async move |this, cx| {
            let result = request.response().await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.side_chats.get_mut(&session_id) else {
                    return;
                };
                if state.active_id != Some(request_id) {
                    return;
                }
                state.loading = false;
                state.task = None;
                match result {
                    Ok(completion) => {
                        let text = completion.text.trim().to_owned();
                        if text.is_empty() {
                            state.answer = Some("（模型未返回正文内容）".into());
                        } else {
                            state.answer = Some(text);
                        }
                        state.error = None;
                    }
                    Err(error) => {
                        state.error = Some(error);
                    }
                }
                cx.notify();
            });
        });

        if let Some(state) = self.side_chats.get_mut(&session_id) {
            state.task = Some(task);
        }
        cx.notify();
    }

    fn side_chat_provider(&self, session: Uuid) -> Result<provider::Config, String> {
        if let Ok(config) = self.session_model(session, self.provider.clone()) {
            if config.enabled && config.validate().is_ok() {
                return Ok(config);
            }
        }
        if self.provider.enabled && self.provider.validate().is_ok() {
            return Ok(self.provider.clone());
        }
        self.catalog
            .providers
            .iter()
            .find(|p| p.enabled && p.validate().is_ok())
            .cloned()
            .ok_or_else(|| "旁路提问需要可用的内置模型 Provider，请先在设置中启用。".into())
    }

    pub(super) fn side_chat_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let session = self.history.active;
        let state = self.side_chats.get(&session).filter(|s| s.visible())?;
        let p = self.theme(cx).palette();
        let dark = self.theme(cx).is_dark();
        let active_id = state.active_id.unwrap_or(Uuid::nil());
        let scroll = state.scroll.clone();

        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.accent))
                    .child(Icon::MessageCircle.render(13.))
                    .child("旁路问答"),
            )
            .child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(999.))
                    .bg(if dark {
                        gpui::rgba(0xffffff10)
                    } else {
                        rgb(p.surface_subtle)
                    })
                    .text_size(px(10.5))
                    .text_color(rgb(p.text_muted))
                    .child("不中断当前任务 · 不写入主对话"),
            )
            .child(div().flex_1())
            .when(state.loading, |row| {
                row.child(div().text_color(rgb(p.text_muted)).child(
                    Icon::Spinner.render(13.).with_animation(
                        "side-chat-spinner",
                        gpui::Animation::new(std::time::Duration::from_millis(900)).repeat(),
                        |spinner, delta| {
                            spinner.with_transformation(gpui::Transformation::rotate(
                                gpui::radians(std::f32::consts::TAU * delta),
                            ))
                        },
                    ),
                ))
            })
            .child(
                div()
                    .id("side-chat-close")
                    .debug_selector(|| "side-chat-close".into())
                    .size(px(22.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(rgb(p.text_muted))
                    .hover(move |s| {
                        s.bg(if dark {
                            gpui::rgba(0xffffff14)
                        } else {
                            rgb(p.surface_subtle)
                        })
                        .text_color(rgb(p.text))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dismiss_side_chat(session, cx);
                    }))
                    .child(Icon::Close.render(12.)),
            );

        let question_row = div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(if dark {
                gpui::rgba(0xffffff08)
            } else {
                rgb(p.surface_subtle)
            })
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .child(format!("问：{}", state.question));

        let body = if state.loading {
            div()
                .py(px(4.))
                .text_size(px(12.5))
                .text_color(rgb(p.text_muted))
                .child(
                    ShimmerText::new("side-chat-loading", "正在结合当前任务进展回答…")
                        .theme(self.theme(cx)),
                )
                .into_any_element()
        } else if let Some(error) = &state.error {
            div()
                .py(px(2.))
                .text_size(px(12.))
                .text_color(rgb(self.theme(cx).tokens().danger))
                .child(error.clone())
                .into_any_element()
        } else if let Some(answer) = &state.answer {
            div()
                .id("side-chat-answer")
                .max_h(px(220.))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .chain_scroll_y(&scroll)
                .child(self.markdown_text(format!("side-chat:{session}:{active_id}"), answer, cx))
                .into_any_element()
        } else {
            div().into_any_element()
        };

        Some(
            div()
                .debug_selector(|| "side-chat-panel".into())
                .w_full()
                .max_w(px(800.))
                .px(px(12.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.panel))
                .child(header)
                .child(question_row)
                .child(body),
        )
    }
}

pub(super) fn build_messages(
    session: &model::Session,
    run: &SessionRun,
    protocol: provider::Protocol,
    question: &str,
    images: &[model::MessageImage],
) -> Vec<Value> {
    let mut messages = compaction::request_messages(session, protocol);
    let snapshot = build_live_snapshot(session, run);
    let mut system = String::from(
        "当前是一次**旁路只读提问**（类似 /btw）。主对话任务仍在后台独立执行，不会因本次回答而暂停、修改或记录到主历史中。\n\
         请严格基于已有对话上下文和下方的实时任务进展快照，直接、简洁、准确地回答用户问题。\n\
         注意：你当前没有工具调用权限，不要声称执行了新命令或修改了文件，也不要输出冗长客套话。",
    );
    if !snapshot.is_empty() {
        system.push_str("\n\n");
        system.push_str(&snapshot);
    }
    messages.push(json!({
        "role": "system",
        "content": system,
    }));
    messages.push(json!({
        "role": "user",
        "content": provider::user_content(question, images, protocol),
    }));
    messages
}

fn build_live_snapshot(session: &model::Session, run: &SessionRun) -> String {
    let mut sections = Vec::new();
    let status = if run.busy() {
        "主任务状态：正在执行中"
    } else {
        "主任务状态：当前空闲"
    };
    sections.push(status.to_owned());

    let todos = run
        .todo_live
        .lock()
        .ok()
        .map(|items| items.clone())
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| session.todos.clone());
    if !todos.is_empty() {
        let mut lines = vec!["当前任务清单：".to_owned()];
        for item in &todos {
            let tag = match item.status {
                todo::Status::InProgress => "进行中",
                todo::Status::Completed => "已完成",
                todo::Status::Pending => "待处理",
            };
            lines.push(format!("- [{tag}] {}", item.content));
        }
        sections.push(lines.join("\n"));
    }

    if !run.tool_activity.is_empty() {
        let total = run.tool_activity.len();
        let start = total.saturating_sub(MAX_TOOL_RECORDS);
        let mut lines = vec![if start > 0 {
            format!("实时工具执行记录（共 {total} 条，展示最近 {} 条）：", total - start)
        } else {
            format!("实时工具执行记录（共 {total} 条）：")
        }];
        for record in &run.tool_activity[start..] {
            let args = truncate_chars(
                &serde_json::to_string(&record.call.arguments).unwrap_or_default(),
                MAX_ARGS_CHARS,
            );
            if record.result == "执行中…" {
                let mut line = format!("- [运行中] {} {}", record.call.name, args);
                if let Some(live) = &record.live_output {
                    let tail = tail_chars(live.trim(), MAX_RESULT_CHARS);
                    if !tail.is_empty() {
                        line.push_str(&format!("\n  实时输出尾部：{tail}"));
                    }
                }
                lines.push(line);
            } else {
                let state = if record.success { "成功" } else { "失败" };
                let result = truncate_chars(record.result.trim(), MAX_RESULT_CHARS);
                lines.push(format!(
                    "- [{state} · {}ms] {} {} => {}",
                    record.elapsed_ms, record.call.name, args, result
                ));
            }
        }
        sections.push(lines.join("\n"));
    }

    if !run.transcript.is_empty() {
        let mut texts = Vec::new();
        let mut last_thinking = None;
        for block in &run.transcript {
            match block {
                generation::ContentBlock::Text(text) if !text.trim().is_empty() => {
                    texts.push(text.trim());
                }
                generation::ContentBlock::Thinking(thinking) if !thinking.trim().is_empty() => {
                    last_thinking = Some(thinking.trim());
                }
                _ => {}
            }
        }
        if !texts.is_empty() {
            let joined = tail_chars(&texts.join("\n"), MAX_TRANSCRIPT_CHARS);
            sections.push(format!("主任务已生成的阶段性文本：\n{joined}"));
        } else if let Some(thinking) = last_thinking {
            let excerpt = tail_chars(thinking, MAX_TRANSCRIPT_CHARS / 2);
            sections.push(format!("主任务最近的思考摘要：\n{excerpt}"));
        }
    }

    sections.join("\n\n")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let single_line = text.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_owned();
    }
    let skipped = total - max_chars;
    let tail: String = text.chars().skip(skipped).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_snapshot_includes_running_and_completed_tools_and_todos() {
        let mut session = model::Session::new();
        session.push(Role::User, "排查 mysql slow 阻塞原因".into());

        let mut run = SessionRun::default();
        *run.todo_live.lock().unwrap() = vec![
            todo::Item {
                content: "核查 mysql-slow 日志".into(),
                status: todo::Status::Completed,
            },
            todo::Item {
                content: "定位阻塞源头".into(),
                status: todo::Status::InProgress,
            },
        ];
        run.tool_activity.push(tools::ToolRecord {
            nested_tools: Default::default(),
            change: None,
            subagent: None,
            call: tools::ToolCall {
                id: "t1".into(),
                name: "run_command".into(),
                arguments: json!({"command": "check slow log"}),
            },
            result: "found 30 slow queries".into(),
            success: true,
            elapsed_ms: 1500,
            live_output: None,
        });
        run.tool_activity.push(tools::ToolRecord {
            nested_tools: Default::default(),
            change: None,
            subagent: None,
            call: tools::ToolCall {
                id: "t2".into(),
                name: "run_command".into(),
                arguments: json!({"command": "inspect lock waits"}),
            },
            result: "执行中…".into(),
            success: true,
            elapsed_ms: 0,
            live_output: Some("checking innodb lock waits...".into()),
        });
        run.transcript.push(generation::ContentBlock::Text(
            "初步定位到 11:39:11 附近存在全表阻塞".into(),
        ));

        let messages = build_messages(
            &session,
            &run,
            provider::Protocol::OpenAi,
            "当前进展如何了",
            &[],
        );

        assert!(messages.len() >= 3);
        let system = messages[messages.len() - 2]["content"].as_str().unwrap();
        assert!(system.contains("旁路只读提问"));
        assert!(system.contains("[已完成] 核查 mysql-slow 日志"));
        assert!(system.contains("[进行中] 定位阻塞源头"));
        assert!(system.contains("[成功 · 1500ms] run_command"));
        assert!(system.contains("[运行中] run_command"));
        assert!(system.contains("checking innodb lock waits..."));
        assert!(system.contains("初步定位到 11:39:11 附近存在全表阻塞"));

        let user = &messages[messages.len() - 1];
        assert_eq!(user["role"], "user");
        assert_eq!(user["content"], "当前进展如何了");
    }
}
