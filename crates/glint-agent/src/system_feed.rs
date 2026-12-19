//! User-facing events share the transcript's width and scroll position, but
//! never become prompt messages or change conversation indices.
use super::*;
use chrono::{DateTime, Local};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ModelChange {
    at: DateTime<Local>,
    from: String,
    to: String,
}

pub(super) type Changes = std::collections::BTreeMap<usize, Vec<ModelChange>>;

pub(super) struct Selection {
    source: String,
    provider: String,
    model: String,
    label: String,
}

impl Selection {
    pub(super) fn compact_label(&self) -> String {
        truncate_chars(short_model_name(&self.label), 26)
    }

    fn display(&self, qualify: bool) -> String {
        if qualify && !self.provider.is_empty() {
            format!("{} · {}", self.provider, self.label)
        } else {
            self.label.clone()
        }
    }
}

enum Kind<'a> {
    Model(&'a ModelChange),
    Compact,
    Pause,
    Error(Option<&'a str>),
}

fn http_detail(detail: &str) -> (Option<&str>, &str) {
    if let Some((code, message)) = detail.split_once('：')
        && code
            .strip_prefix("HTTP ")
            .or_else(|| code.strip_prefix("ChatGPT HTTP "))
            .is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()))
        && !message.trim().is_empty()
    {
        return (Some(code), message.trim());
    }
    (None, detail)
}

impl AgentWorkspace {
    pub(super) fn feed_selection(&self) -> Option<Selection> {
        let id = self.history.active;
        if let Some(agent) = self.session_external_agent(id) {
            let model = self.session_external_model(id).unwrap_or_default();
            let label = self
                .external_agent_ui
                .catalog
                .agents
                .get(&agent)
                .and_then(|config| config.models.iter().find(|m| m.id == model))
                .map(|m| m.display_name().to_owned())
                .unwrap_or_else(|| {
                    if model.is_empty() {
                        "默认模型".into()
                    } else {
                        model.clone()
                    }
                });
            return Some(Selection {
                source: format!("external:{agent}"),
                provider: agent,
                model,
                label,
            });
        }
        let config = self.session_model(id, self.provider.clone()).ok()?;
        config.enabled.then(|| Selection {
            source: config.id.to_string(),
            provider: config.name,
            label: if config.model.is_empty() {
                "默认模型".into()
            } else {
                config.model.clone()
            },
            model: config.model,
        })
    }

    pub(super) fn record_model_change(
        &mut self,
        before: Option<Selection>,
        cx: &mut Context<Self>,
    ) {
        let (Some(before), Some(after)) = (before, self.feed_selection()) else {
            return;
        };
        if before.source == after.source && before.model == after.model {
            return;
        }
        let qualify = before.source != after.source;
        let session = self.history.active_mut();
        let boundary = session.messages.len();
        let changes = session.model_changes.entry(boundary).or_default();
        // Before the first prompt only the final selection is relevant.
        if boundary == 0 {
            changes.clear();
        }
        changes.push(ModelChange {
            at: Local::now(),
            from: before.display(qualify),
            to: after.display(qualify),
        });
        let id = session.id;
        self.save_session(id, cx);
        scroll_follow::follow_if_at_bottom(&self.layout.scroll);
        cx.notify();
    }

    fn system_heading(&self, kind: Kind<'_>, title: &str, time: Option<String>) -> gpui::Div {
        let p = self.theme.palette();
        let tokens = self.theme.tokens();
        let (icon, color) = match kind {
            Kind::Model(_) => (Icon::Shuffle, p.accent),
            Kind::Compact => (Icon::Collapse, p.text_muted),
            Kind::Pause => (Icon::Pause, p.text_muted),
            Kind::Error(_) => (Icon::Close, tokens.danger),
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(rgb(p.text_muted))
            .child(
                div()
                    .size(px(18.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(gpui::rgba((color << 8) | 0x16))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.render(12.).text_color(rgb(color))),
            )
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if matches!(kind, Kind::Error(_)) {
                        tokens.danger
                    } else {
                        tokens.text_secondary
                    }))
                    .child(title.to_owned()),
            )
            .map(|row| match kind {
                Kind::Model(change) => row
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.))
                            .child(change.from.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child("→")
                            .child(
                                div()
                                    .min_w_0()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .child(change.to.clone()),
                            ),
                    ),
                Kind::Error(Some(code)) => row.child(
                    div()
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .px_1p5()
                        .text_size(px(11.))
                        .bg(rgb(p.surface_subtle))
                        .child(code.to_owned()),
                ),
                _ => row,
            })
            .when_some(time, |row, time| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .child(format!("·  {time}")),
                )
            })
    }

    fn system_row(&self) -> gpui::Div {
        div()
            .w_full()
            .max_w(px(800.))
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .py_1()
    }

    pub(super) fn system_events(&self, boundary: usize, legacy: bool) -> Vec<gpui::Div> {
        let session = self.history.active();
        let compacted = boundary
            .checked_sub(1)
            .and_then(|index| session.messages.get(index))
            .and_then(|message| message.compacted_at);
        let mut rows = Vec::new();
        let mut insert_at = 0;
        if let Some(changes) = session.model_changes.get(&boundary) {
            for change in changes {
                if compacted.is_some_and(|at| change.at < at) {
                    insert_at += 1;
                }
                rows.push(
                    self.system_row()
                        .debug_selector(|| "system-model-change".into())
                        .child(self.system_heading(
                            Kind::Model(change),
                            "已切换模型",
                            Some(change.at.format("%H:%M").to_string()),
                        )),
                );
            }
        }
        if legacy || compacted.is_some() {
            let latest = legacy
                || session.messages[boundary..]
                    .iter()
                    .all(|m| m.compacted_at.is_none());
            let title = session
                .compaction
                .as_ref()
                .filter(|_| latest)
                .map(|summary| format!("已压缩前 {} 条消息的上下文", summary.through))
                .unwrap_or_else(|| "已压缩早期上下文".into());
            rows.insert(
                insert_at,
                self.system_row()
                    .debug_selector(|| "context-compacted".into())
                    .child(self.system_heading(
                        Kind::Compact,
                        &title,
                        compacted.map(|time| time.format("%H:%M").to_string()),
                    )),
            );
        }
        rows
    }

    pub(super) fn notice_card(
        &self,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let message = &self.history.active().messages[index];
        let (kind, title, detail) = if let Some(detail) = text.strip_prefix("请求失败：") {
            let (code, detail) = http_detail(detail);
            (Kind::Error(code), "回复失败", Some(detail))
        } else if let Some(detail) = text.strip_prefix("请求未启动：") {
            (Kind::Error(None), "未能发送消息", Some(detail))
        } else if message.checkpoint {
            (
                Kind::Pause,
                "已恢复检查点",
                Some("上次任务意外中断，请先核对工具执行结果再继续。"),
            )
        } else {
            (Kind::Pause, text, None)
        };
        self.system_row()
            .debug_selector(|| "system-notice".into())
            .child(self.system_heading(kind, title, Some(message.time.format("%H:%M").to_string())))
            .when_some(detail, |row, detail| {
                row.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(24.))
                        .child(self.markdown_text(
                            format!("{}:{index}:notice", self.history.active),
                            detail,
                            cx,
                        )),
                )
            })
    }

    pub(super) fn current_system_errors(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let mut rows = Vec::new();
        for (error, dismiss, selector) in [
            (&self.provider_error, true, "provider-error-banner"),
            (&self.storage_error, false, "storage-error-banner"),
        ] {
            let Some(error) = error else { continue };
            let (title, detail) = if !dismiss && error.starts_with("无法读取会话记录") {
                (
                    "会话读取失败",
                    error.strip_prefix("无法读取会话记录：").unwrap_or(error),
                )
            } else if !dismiss {
                (
                    "保存失败",
                    error.strip_prefix("会话保存失败：").unwrap_or(error),
                )
            } else if let Some(detail) = error.strip_prefix("会话压缩失败：") {
                ("上下文压缩失败", detail)
            } else {
                ("操作未完成", error.as_str())
            };
            rows.push(
                self.system_row()
                    .debug_selector(move || selector.into())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(self.system_heading(
                                Kind::Error(None),
                                title,
                                None,
                            )))
                            .when(!dismiss && self.storage_readable, |row| {
                                row.child(
                                    Button::new("立即重试")
                                        .icon(Icon::Refresh)
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .id("retry-session-save")
                                        .debug_selector(|| "retry-session-save".into())
                                        .on_click(cx.listener(|this, _, _, _| this.retry_save())),
                                )
                            })
                            .when(dismiss, |row| {
                                row.child(
                                    IconButton::new(Icon::Close, "关闭提示")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("dismiss-system-error")
                                        .debug_selector(|| "dismiss-system-error".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.provider_error = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pl(px(24.))
                            .whitespace_normal()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(self.theme.palette().text))
                            .child(detail.to_owned()),
                    ),
            );
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_status_is_separate_from_the_actionable_message() {
        assert_eq!(
            http_detail("HTTP 403：认证失败，请检查 API Key 与访问权限"),
            (Some("HTTP 403"), "认证失败，请检查 API Key 与访问权限")
        );
        assert_eq!(
            http_detail("连接失败：稍后重试"),
            (None, "连接失败：稍后重试")
        );
        assert_eq!(http_detail("HTTP 403："), (None, "HTTP 403："));
    }

    #[gpui::test]
    fn switch_is_display_only_and_preserves_failed_turn_recovery(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let host = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        host.update(cx, |host, cx| {
            let config = provider::Config {
                name: "Test".into(),
                model: "alpha".into(),
                models: vec!["alpha".into(), "beta".into()],
                kind: provider::Kind::ChatGpt,
                enabled: true,
                ..Default::default()
            };
            let id = config.id;
            host.catalog.providers = vec![config];
            host.catalog.activate(id, "alpha".into()).unwrap();
            host.provider = host.catalog.current();
            let session = host.history.active_mut();
            session.push(Role::User, "继续".into());
            session.push(Role::Notice, "请求失败：超时".into());
            let before = compaction::request_messages(session, provider::Protocol::OpenAi);
            host.choose_model(&format!("{id}:beta"), cx);
            host.choose_model(&format!("{id}:beta"), cx);
            host.choose_model(&format!("{id}:missing"), cx);
            assert!(host.provider_error.is_some());
            let session = host.history.active();
            assert_eq!(session.messages.len(), 2);
            assert_eq!(session.interrupted_turn(), Some((0, false)));
            assert_eq!(session.model_changes[&2].len(), 1);
            assert_eq!(session.model_changes[&2][0].from, "alpha");
            assert_eq!(session.model_changes[&2][0].to, "beta");
            assert_eq!(
                before,
                compaction::request_messages(session, provider::Protocol::OpenAi)
            );
            assert_eq!(session.retry_prefix(0).unwrap().model_changes[&0].len(), 1);
            host.history.save(&path).unwrap();
            let mut loaded = History::load(&path).unwrap();
            assert_eq!(loaded.active().model_changes[&2][0].to, "beta");
            loaded.fork_session(loaded.active, 0).unwrap();
            assert!(loaded.active().model_changes.is_empty());
        });
    }

    #[gpui::test]
    fn notices_align_in_order_and_transient_errors_can_be_dismissed(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.provider.enabled = true;
            host.provider.model = "gpt-6.1-sol".into();
            let session = host.history.active_mut();
            session.push(Role::User, "继续".into());
            session.push(
                Role::Notice,
                "请求失败：HTTP 403：认证失败，请检查 API Key 与访问权限".into(),
            );
            session.messages[1].compacted_at = Some(Local::now());
            session
                .model_changes
                .entry(2)
                .or_default()
                .push(ModelChange {
                    at: Local::now(),
                    from: "Magpie · our-free-model/trae/deepseek-v4.1-flash".into(),
                    to: "ChatGPT · gpt-6.1-sol".into(),
                });
            host.provider_error = Some("请先选择项目".into());
            host
        });
        for width in [1280., 760.] {
            window.simulate_resize(size(px(width), px(1000.)));
            window.run_until_parked();
            let conversation = window.debug_bounds("agent-chat-conversation").unwrap();
            let mut top = conversation.top();
            let mut left = None;
            for selector in [
                "system-notice",
                "context-compacted",
                "system-model-change",
                "provider-error-banner",
            ] {
                let row = window
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("missing {selector}"));
                assert!(
                    row.top() >= top && row.right() <= conversation.right(),
                    "{selector}: {row:?}, {conversation:?}"
                );
                assert_eq!(*left.get_or_insert(row.left()), row.left());
                top = row.bottom();
            }
            let retry = window.debug_bounds("recover-turn").unwrap();
            let edit = window.debug_bounds("edit-interrupted-turn").unwrap();
            let change = window.debug_bounds("system-model-change").unwrap();
            assert_eq!(retry.left(), change.left() + px(24.));
            assert!(retry.right() <= change.right() && edit.right() <= change.right());
            assert!(retry.top() >= change.bottom());
            assert!(retry.bottom() <= window.debug_bounds("provider-error-banner").unwrap().top());
            assert!(edit.left() >= retry.right() || edit.top() >= retry.bottom());
        }
        let close = window.debug_bounds("dismiss-system-error").unwrap();
        window.simulate_click(close.center(), Default::default());
        window.run_until_parked();
        assert!(host.read_with(window, |host, _| host.provider_error.is_none()));
        assert!(window.debug_bounds("system-notice").is_some());
    }
}
