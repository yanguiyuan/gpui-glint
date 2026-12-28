use super::*;
use gpui::{EventEmitter, SharedString};

mod host;
mod views;

#[cfg(test)]
mod tests;

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct WebSocketHostContext {
    pub(crate) sending: bool,
}

pub(crate) enum WebSocketEvent {
    FormatChanged,
    DecoderSelected(SharedString),
    SelectSyncRequested,
    DetailTabChanged,
    RetryDecode,
    ClearMessages,
    CopyNotice(SharedString),
    OpenWindow(Option<gpui::DisplayId>),
    SendMessage,
}

pub(crate) struct WebSocketView {
    pub(crate) environment: Option<environment::EnvironmentValues>,
    pub(crate) sequence: u64,
    pub(crate) history: Option<(String, String, Instant)>,
    pub(crate) commands: Option<async_channel::Sender<websocket::Command>>,
    pub(crate) connected: bool,
    pub(crate) active: bool,
    pub(crate) log: std::collections::VecDeque<WsMessage>,
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) detail_scroll: gpui::ScrollHandle,
    pub(crate) selected: Option<u64>,
    pub(crate) follow: bool,
    pub(crate) follow_latest: bool,
    pub(crate) raw: bool,
    pub(crate) detail_tab: usize,
    pub(crate) menu: Option<WsMenu>,
    pub(crate) decoder_select: Entity<Select>,
    pub(crate) format_select: Entity<Select>,
    pub(crate) decrypted: Option<Result<String, String>>,
    pub(crate) decode_task: Option<Task<()>>,
    pub(crate) decode_generation: u64,
    pub(crate) output: Entity<CodeCard>,
    pub(super) host: WebSocketHostContext,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WebSocketEvent> for WebSocketView {}

impl WebSocketView {
    pub(crate) fn new(
        available_plugins: &[gpui_glint::plugins::Plugin],
        cx: &mut Context<Self>,
    ) -> Self {
        let format_select = cx.new(|cx| {
            Select::new(
                [
                    SelectOption::new("pretty", "格式化"),
                    SelectOption::new("raw", "原文"),
                ],
                cx,
            )
            .selected("pretty")
            .width(90.)
        });
        let decoder_select = cx.new(|cx| {
            Select::new(decoder_options(available_plugins), cx)
                .selected("")
                .width(210.)
        });
        let subscriptions = vec![
            cx.subscribe(
                &format_select,
                |this: &mut Self, select, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(value) = event;
                    this.raw = value.as_ref() == "raw";
                    select.update(cx, |select, cx| {
                        select.set_selected(Some(value.clone()), cx)
                    });
                    this.sync_detail(false, cx);
                    cx.emit(WebSocketEvent::FormatChanged);
                    cx.notify();
                },
            ),
            cx.subscribe(
                &decoder_select,
                |_this: &mut Self, _select, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(value) = event;
                    cx.emit(WebSocketEvent::DecoderSelected(value.clone()));
                },
            ),
        ];
        let output = cx.new(|cx| {
            CodeCard::new(cx, "text", "")
                .read_only(true)
                .show_header(false)
                .prose(true)
                .viewport()
        });
        Self {
            environment: None,
            sequence: 0,
            history: None,
            commands: None,
            connected: false,
            active: false,
            log: Default::default(),
            scroll: gpui::ScrollHandle::new(),
            detail_scroll: gpui::ScrollHandle::new(),
            selected: None,
            follow: true,
            follow_latest: true,
            raw: false,
            detail_tab: 0,
            menu: None,
            decoder_select,
            format_select,
            decrypted: None,
            decode_task: None,
            decode_generation: 0,
            output,
            host: WebSocketHostContext::default(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn sync_host_context(&mut self, host: WebSocketHostContext) {
        self.host = host;
    }

    pub(crate) fn swap_session(&mut self, state: &mut crate::background_tasks_ui::WsSessionState) {
        std::mem::swap(&mut self.sequence, &mut state.sequence);
        std::mem::swap(&mut self.history, &mut state.history);
        std::mem::swap(&mut self.commands, &mut state.commands);
        std::mem::swap(&mut self.connected, &mut state.connected);
        std::mem::swap(&mut self.active, &mut state.active);
        std::mem::swap(&mut self.log, &mut state.log);
        std::mem::swap(&mut self.scroll, &mut state.scroll);
        std::mem::swap(&mut self.detail_scroll, &mut state.detail_scroll);
        std::mem::swap(&mut self.selected, &mut state.selected);
        std::mem::swap(&mut self.follow, &mut state.follow);
        std::mem::swap(&mut self.follow_latest, &mut state.follow_latest);
        std::mem::swap(&mut self.raw, &mut state.raw);
        std::mem::swap(&mut self.detail_tab, &mut state.detail_tab);
        std::mem::swap(&mut self.menu, &mut state.menu);
        std::mem::swap(&mut self.decrypted, &mut state.decrypted);
        std::mem::swap(&mut self.decode_task, &mut state.decode_task);
        std::mem::swap(&mut self.decode_generation, &mut state.decode_generation);
        std::mem::swap(&mut self.environment, &mut state.environment);
        std::mem::swap(&mut self.output, &mut state.output);
    }

    pub(crate) fn set_follow_latest(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.follow_latest = follow;
        self.follow = follow;
        if follow {
            self.selected = self.log.back().map(|event| event.id);
            self.scroll.scroll_to_item(self.log.len().saturating_sub(1));
        }
        cx.notify();
    }

    pub(crate) fn clear_messages(&mut self, cx: &mut Context<Self>) {
        self.decode_generation = self.decode_generation.saturating_add(1);
        self.decode_task = None;
        self.decrypted = None;
        self.menu = None;
        self.log.clear();
        self.selected = None;
        self.follow = self.follow_latest;
        self.output
            .update(cx, |output, cx| output.set_content("", cx));
        cx.notify();
    }

    pub(crate) fn sync_detail(&mut self, background_update: bool, cx: &mut Context<Self>) {
        if !background_update {
            let raw = self.raw;
            self.format_select.update(cx, |select, cx| {
                select.set_selected(Some(if raw { "raw" } else { "pretty" }.into()), cx)
            });
        }
        self.detail_scroll.set_offset(gpui::point(px(0.), px(0.)));
        let original = self.selected_event().map(|event| event.payload.as_str()).unwrap_or("");
        let payload = if self.detail_tab == 1 {
            match &self.decrypted {
                Some(Ok(text)) | Some(Err(text)) => text.as_str(),
                None => "正在解密事件…",
            }
        } else {
            original
        };
        let formatted = if self.raw {
            None
        } else {
            serde_json::from_str::<serde_json::Value>(payload)
                .ok()
                .and_then(|json| serde_json::to_string_pretty(&json).ok())
        };
        let content = formatted.as_deref().unwrap_or(payload).to_owned();
        let is_formatted = formatted.is_some();
        self.output.update(cx, |output, cx| {
            output.set_prose(!is_formatted, cx);
            output.set_json_folding(is_formatted, cx);
            output.set_language(if is_formatted { "json" } else { "text" }, cx);
            output.set_content(content, cx);
        });
    }

    pub(crate) fn invalidate_titles(&mut self) {
        for event in &mut self.log {
            event.title = None;
            event.title_decoded = false;
        }
    }

    pub(crate) fn selected_event(&self) -> Option<&WsMessage> {
        self.log.iter().find(|event| Some(event.id) == self.selected)
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.active || self.connected
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsMenu {
    Content,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MessageKind {
    Status,
    Sent,
    Received,
    Binary,
    Error,
}

impl MessageKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Status => "状态",
            Self::Sent => "发送",
            Self::Received => "接收",
            Self::Binary => "二进制",
            Self::Error => "错误",
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct WsMessage {
    pub(crate) id: u64,
    pub(super) time: String,
    pub(super) kind: MessageKind,
    pub(super) payload: String,
    pub(super) summary: String,
    #[serde(default)]
    pub(super) title: Option<String>,
    #[serde(skip)]
    pub(super) title_decoded: bool,
}

impl WsMessage {
    pub(crate) fn mcp_value(&self) -> serde_json::Value {
        serde_json::json!({
            "sequence": self.id,
            "message": self.log_text(),
            "title": self.title,
            "payload": self.payload,
            "direction": self.kind.label(),
            "time": self.time,
        })
    }

    pub(crate) fn was_connected(&self) -> bool {
        self.kind == MessageKind::Status && self.payload == "已连接"
    }

    pub(super) fn byte_len(&self) -> usize {
        if self.kind == MessageKind::Binary {
            self.payload.len() / 4 * 3
                - self
                    .payload
                    .bytes()
                    .rev()
                    .take_while(|&ch| ch == b'=')
                    .count()
        } else {
            self.payload.len()
        }
    }

    pub(crate) fn log_text(&self) -> String {
        let prefix = match self.kind {
            MessageKind::Sent => "发送 → ",
            MessageKind::Received => "接收 ← ",
            MessageKind::Binary => "接收 ← 二进制 · Base64: ",
            _ => "",
        };
        format!("[{}] {prefix}{}", self.time, self.payload)
    }
}

pub(crate) fn decoder_bindings(
    catalog: &[gpui_glint::plugins::Plugin],
) -> Vec<(String, model::BeforeAction, String)> {
    catalog
        .iter()
        .flat_map(|plugin| {
            plugin
                .manifest
                .contributions
                .iter()
                .filter(|c| c.kind == plugins::EVENT_DECODE)
                .map(move |action| {
                    (
                        format!("{}#{}", plugin.identity(), action.id),
                        model::BeforeAction {
                            environment_bindings: Default::default(),
                            approval: gpui_glint::plugins::Approval::for_plugin(plugin),
                            action_id: action.id.clone(),
                            enabled: true,
                        },
                        action.title.clone(),
                    )
                })
        })
        .collect()
}

pub(crate) fn decoder_options(catalog: &[gpui_glint::plugins::Plugin]) -> Vec<SelectOption> {
    std::iter::once(SelectOption::new("", "不使用解密插件"))
        .chain(
            decoder_bindings(catalog)
                .into_iter()
                .map(|(value, _, label)| SelectOption::new(value, label)),
        )
        .collect()
}
