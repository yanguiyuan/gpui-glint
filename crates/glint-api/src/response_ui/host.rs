//! Thin L1 coordinator bridging `Workbench` and `ResponsePanel`.

use super::*;

impl Workbench {
    pub(crate) fn response_panel_host_context(&self, cx: &App) -> ResponsePanelHostContext {
        let (tab, header_menu_index) = {
            let panel = self.response_view.read(cx);
            (
                panel.response_tab,
                panel.response_header_menu.map(|(index, _)| index),
            )
        };
        let is_html = self
            .response_data
            .as_ref()
            .is_some_and(|r| r.language() == "html");
        let is_event_stream = self
            .response_data
            .as_ref()
            .is_some_and(HttpResponse::is_event_stream);
        let bytes = self.response_data.as_ref().map_or(0, |r| r.bytes);
        let elapsed_ms = self
            .trace_started
            .filter(|_| self.sending.is_some())
            .map(|started| started.elapsed().as_millis())
            .or_else(|| {
                self.workspace
                    .record(self.active)
                    .and_then(|entry| {
                        entry.request.history.get(
                            self.selected_history
                                .filter(|(request, _)| *request == self.active)
                                .map_or(0, |(_, index)| index),
                        )
                    })
                    .and_then(|r| r.elapsed_ms)
                    .map(u128::from)
            })
            .unwrap_or(0);
        let traces = if tab == 3 {
            self.workspace
                .record(self.active)
                .map(|entry| entry.traces.clone())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let sent_request = if tab == 4 {
            self.workspace
                .record(self.active)
                .and_then(|record| record.sent_request.clone())
        } else {
            None
        };
        let (header_menu_target, header_menu_actions) = if let Some(index) = header_menu_index {
            if let Some((name, value)) = self
                .response_data
                .as_ref()
                .and_then(|r| r.headers.get(index))
                .cloned()
            {
                let actions = plugins::header_menu(
                    &self.enabled_plugin_catalog(cx),
                    self.plugin_host.read(cx).settings(),
                    &name,
                    &value,
                    self.status,
                );
                (Some((name, value)), actions)
            } else {
                (None, Vec::new())
            }
        } else {
            (None, Vec::new())
        };
        let html_text = if is_html {
            self.response_data.as_ref().map(|r| r.text.clone())
        } else {
            None
        };
        ResponsePanelHostContext {
            has_response: self.response_data.is_some(),
            is_json: self.response_json.is_some(),
            is_html,
            is_event_stream,
            status: self.status,
            bytes,
            elapsed_ms,
            sending: self.sending.is_some(),
            error: self.error.clone(),
            has_sent_curl: self
                .workspace
                .record(self.active)
                .and_then(|record| record.sent_curl.as_ref())
                .is_some(),
            traces,
            sent_request,
            header_menu_target,
            header_menu_actions,
            html_text,
        }
    }

    pub(crate) fn handle_response_panel_event(
        &mut self,
        event: &ResponsePanelEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            ResponsePanelEvent::CopyResponseCurl => self.copy_response_curl(cx),
            ResponsePanelEvent::CopyResponse => {
                if self.response_data.is_some() {
                    let content = self.response_content(cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(content));
                    self.notice = "已复制响应".into();
                    cx.notify();
                }
            }
            ResponsePanelEvent::CopyText { text, notice } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.notice = notice.clone();
                cx.notify();
            }
            ResponsePanelEvent::RunHeaderAction { index, entry } => {
                self.run_response_header_action(*index, entry.clone(), cx);
            }
            ResponsePanelEvent::AssignJsonNode {
                node,
                target,
                window,
            } => {
                self.assign_json_node(node, *target, Some(*window), cx);
            }
            ResponsePanelEvent::FormatChanged => self.update_response(cx),
            ResponsePanelEvent::SyncExtractorCells => self.sync_extractor_cells(cx),
            ResponsePanelEvent::Notice(notice) => {
                self.notice = notice.clone();
                cx.notify();
            }
            ResponsePanelEvent::FocusRoot => {
                self.pending_focus_root = true;
                cx.notify();
            }
        }
    }

    pub(crate) fn response_content(&self, cx: &App) -> String {
        let Some(response) = &self.response_data else {
            return String::new();
        };
        if self.response_view.read(cx).pretty {
            if let Some(value) = &response.json {
                return serde_json::to_string_pretty(value).unwrap();
            }
        }
        response.text.clone()
    }

    pub(crate) fn update_response(&mut self, cx: &mut Context<Self>) {
        let headers = self
            .response_data
            .as_ref()
            .map(|response| response.headers.clone())
            .unwrap_or_default();
        let content = self.response_content(cx);
        let language = self
            .response_data
            .as_ref()
            .map(HttpResponse::language)
            .unwrap_or("text");
        let is_json = self.response_json.is_some();
        self.response_view
            .update(cx, |panel, cx| panel.apply_response(&headers, content, language, is_json, cx));
        self.sync_extractor_cells(cx);
    }

    pub(crate) fn sync_request_preview(&mut self, cx: &mut Context<Self>) {
        let content = self
            .workspace
            .record(self.active)
            .and_then(|record| record.sent_request.as_ref())
            .cloned()
            .unwrap_or_default();
        self.response_view
            .update(cx, |panel, cx| panel.set_request_preview(content, cx));
    }

    pub(crate) fn response_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.snapshot(cx).method == "WS" || self.ws.read(cx).active {
            let host_context = self.ws_host_context();
            self.ws
                .update(cx, |view, _| view.sync_host_context(host_context));
            return div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .child(self.ws.clone());
        }
        let host_context = self.response_panel_host_context(cx);
        self.response_view
            .update(cx, |panel, _| panel.sync_host_context(host_context));
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.response_view.clone())
    }

    fn run_response_header_action(
        &mut self,
        index: usize,
        entry: plugins::HeaderEntry,
        cx: &mut Context<Self>,
    ) {
        let Some((name, value)) = self
            .response_data
            .as_ref()
            .and_then(|response| response.headers.get(index))
            .cloned()
        else {
            return;
        };
        let status = self.status;
        let catalog = self.enabled_plugin_catalog(cx);
        let settings = self.plugin_host.read(cx).settings().clone();
        let variables = self.active_environment_values(cx);
        let header = name.clone();
        self.notice = "正在执行响应头插件动作…".into();
        // Same supervised worker, timeout and output limits as every other plugin hook.
        self.response_header_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    plugins::run_header_action(
                        &catalog, &settings, &entry, &header, &value, status, &variables,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.response_header_action_finished(name, result, cx)
            });
        }));
        cx.notify();
    }

    fn response_header_action_finished(
        &mut self,
        name: String,
        result: Result<plugins::HeaderAction, String>,
        cx: &mut Context<Self>,
    ) {
        self.response_header_task = None;
        match result {
            Ok(plugins::HeaderAction::Copy(text)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.notice = format!("已复制插件返回的 {name}");
            }
            Ok(plugins::HeaderAction::OpenUrl(url)) => {
                cx.open_url(&url);
                self.notice = format!("已在浏览器打开 {name}");
            }
            Err(error) => self.notice = format!("响应头插件动作失败：{error}"),
        }
        cx.notify();
    }
}
