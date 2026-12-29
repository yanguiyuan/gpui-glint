use super::*;

impl Workbench {
    pub(crate) fn ws_host_context(&self) -> WebSocketHostContext {
        WebSocketHostContext {
            sending: self.sending.is_some(),
        }
    }

    pub(crate) fn handle_ws_event(&mut self, event: &WebSocketEvent, cx: &mut Context<Self>) {
        match event {
            WebSocketEvent::FormatChanged => {
                self.capture_draft(cx);
                cx.notify();
            }
            WebSocketEvent::DecoderSelected(value) => {
                let binding = if value.is_empty() {
                    None
                } else {
                    let Some((_, binding, _)) = decoder_bindings(&self.enabled_plugin_catalog(cx))
                        .into_iter()
                        .find(|(v, _, _)| v == value.as_ref())
                    else {
                        return;
                    };
                    Some(binding)
                };
                if let Some(request) = self.workspace.request_mut(self.active) {
                    request.draft.event_decoder = binding;
                }
                let decoder_select = self.ws.read(cx).decoder_select.clone();
                decoder_select.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                self.workspace.storage_dirty = true;
                self.ws_invalidate_titles(cx);
                self.ws_select_sync(cx);
                cx.notify();
            }
            WebSocketEvent::SelectSyncRequested => {
                self.ws_select_sync(cx);
                cx.notify();
            }
            WebSocketEvent::DetailTabChanged => {
                self.ws_refresh_decoder_select(cx);
                self.ws_select_sync(cx);
                cx.notify();
            }
            WebSocketEvent::RetryDecode => {
                self.ws_start_decode(cx);
                cx.notify();
            }
            WebSocketEvent::ClearMessages => {
                cx.notify();
            }
            WebSocketEvent::CopyNotice(msg) => {
                self.notice = msg.to_string();
                cx.notify();
            }
            WebSocketEvent::OpenWindow(display_id) => {
                self.open_request_window_on_display(self.active, *display_id, cx);
            }
            WebSocketEvent::SendMessage => {
                self.send_websocket_message(cx);
            }
        }
    }

    pub(crate) fn set_ws_follow_latest(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.ws.update(cx, |ws, cx| ws.set_follow_latest(follow, cx));
        if follow {
            self.ws_select_sync(cx);
        }
        self.capture_draft(cx);
        cx.notify();
    }

    pub(crate) fn ws_refresh_decoder_select(&mut self, cx: &mut Context<Self>) {
        let mut options = decoder_options(&self.enabled_plugin_catalog(cx));
        if let Some(binding) = self
            .workspace
            .request(self.active)
            .and_then(|r| r.draft.event_decoder.as_ref())
        {
            if let Some(plugin) = self
                .plugin_host
                .read(cx)
                .catalog()
                .iter()
                .find(|p| p.identity() == binding.id && !self.plugin_enabled(p, cx))
            {
                options.push(
                    SelectOption::new(
                        format!("{}#{}", binding.id, binding.action_id),
                        format!("{}（已禁用）", plugin.manifest.name),
                    )
                    .disabled(true),
                );
            }
        }
        let selected = self
            .workspace
            .request(self.active)
            .and_then(|r| r.draft.event_decoder.as_ref())
            .map(|b| format!("{}#{}", b.id, b.action_id))
            .unwrap_or_default();
        let decoder_select = self.ws.read(cx).decoder_select.clone();
        decoder_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(Some(selected.into()), cx);
        });
    }

    pub(crate) fn ws_select_sync(&mut self, cx: &mut Context<Self>) {
        let detail_tab = self.ws.update(cx, |ws, _| {
            ws.decode_generation = ws.decode_generation.saturating_add(1);
            ws.decrypted = None;
            ws.detail_tab
        });
        if detail_tab == 1
            || self
                .workspace
                .request(self.active)
                .is_some_and(|request| request.draft.event_decoder.is_some())
        {
            self.ws_start_decode(cx);
        } else {
            self.ws_sync_detail(cx);
        }
    }

    fn ws_start_decode(&mut self, cx: &mut Context<Self>) {
        let has_task = self.ws.update(cx, |ws, _| {
            ws.decode_generation = ws.decode_generation.saturating_add(1);
            ws.decrypted = None;
            ws.decode_task.is_some()
        });
        if has_task {
            self.ws_sync_detail(cx);
            return;
        }
        let Some(binding) = self
            .workspace
            .request(self.active)
            .and_then(|r| r.draft.event_decoder.clone())
        else {
            self.ws.update(cx, |ws, _| {
                ws.decrypted = Some(Err(
                    "请选择事件解密插件；WPS 插件读取当前环境的 wps_app_id、wps_app_key。".into(),
                ));
            });
            self.ws_sync_detail(cx);
            return;
        };
        if !binding.enabled || self.plugin_identity_disabled(&binding.id, cx) {
            self.ws.update(cx, |ws, _| {
                ws.decrypted = Some(Err("事件解密插件已禁用，请在插件管理中启用。".into()));
            });
            self.ws_sync_detail(cx);
            return;
        }
        let selected_info = self
            .ws
            .read(cx)
            .selected_event()
            .map(|event| (event.id, event.kind));
        let Some((event_id, kind)) = selected_info else {
            self.ws.update(cx, |ws, _| {
                ws.decrypted = Some(Err("选择接收事件后查看解密结果。".into()));
            });
            self.ws_sync_detail(cx);
            return;
        };
        if kind != MessageKind::Received {
            self.ws.update(cx, |ws, _| {
                ws.decrypted = Some(Err(
                    "仅对接收到的文本事件执行解密；状态、发送及二进制消息请查看原始事件。".into(),
                ));
            });
            self.ws_sync_detail(cx);
            return;
        }
        self.ws_decode_message(event_id, cx);
    }

    pub(crate) fn ws_invalidate_titles(&mut self, cx: &mut Context<Self>) {
        self.ws.update(cx, |ws, _| ws.invalidate_titles());
    }

    fn ws_decode_next(&mut self, cx: &mut Context<Self>) {
        let next_id = {
            let ws = self.ws.read(cx);
            if ws.decode_task.is_some() {
                return;
            }
            ws.log
                .iter()
                .find(|event| event.kind == MessageKind::Received && !event.title_decoded)
                .map(|event| event.id)
        };
        if let Some(id) = next_id {
            self.ws_decode_message(id, cx);
        }
    }

    fn ws_decode_message(&mut self, event_id: u64, cx: &mut Context<Self>) {
        if self.ws.read(cx).decode_task.is_some() {
            return;
        }
        let Some(binding) = self
            .workspace
            .request(self.active)
            .and_then(|request| request.draft.event_decoder.clone())
        else {
            return;
        };
        if !binding.enabled || self.plugin_identity_disabled(&binding.id, cx) {
            return;
        }
        let (payload, generation) = {
            let ws = self.ws.read(cx);
            let Some(event) = ws.log.iter().find(|event| event.id == event_id) else {
                return;
            };
            (event.payload.clone(), ws.decode_generation)
        };
        let catalog = self.enabled_plugin_catalog(cx);
        let variables = self.websocket_variables(cx);
        let request_id = self.workspace.entries[self.active].request.id.clone();
        let expected_binding = binding.clone();
        let expected_variables = variables.0.clone();
        self.ws_sync_detail(cx);
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    plugins::decode_event_presentation(&binding, &catalog, &variables, &payload)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws_request(&request_id, cx, |this, cx| {
                    if this
                        .workspace
                        .request(this.active)
                        .and_then(|request| request.draft.event_decoder.as_ref())
                        != Some(&expected_binding)
                        || this.plugin_identity_disabled(&expected_binding.id, cx)
                        || this.websocket_variables(cx).0 != expected_variables
                    {
                        this.ws.update(cx, |ws, _| {
                            ws.decode_task = None;
                            ws.invalidate_titles();
                        });
                        this.ws_decode_next(cx);
                        return;
                    }
                    this.ws_finish_decode(generation, event_id, result, cx);
                });
            });
        });
        self.ws.update(cx, |ws, _| ws.decode_task = Some(task));
    }

    pub(super) fn ws_finish_decode(
        &mut self,
        generation: u64,
        event_id: u64,
        result: Result<plugins::DecodedEvent, String>,
        cx: &mut Context<Self>,
    ) {
        let history = self.ws.update(cx, |ws, _| {
            ws.decode_task = None;
            if let Some(event) = ws.log.iter_mut().find(|event| event.id == event_id) {
                event.title_decoded = true;
                event.title = result.as_ref().ok().and_then(|event| event.title.clone());
            }
            ws.history.clone()
        });
        if let Some((request_id, record_id, _)) = &history {
            if let Some(event) = self
                .workspace
                .record_by_id_mut(request_id)
                .and_then(|entry| {
                    entry
                        .request
                        .history
                        .iter_mut()
                        .find(|record| &record.id == record_id)
                })
                .and_then(|record| record.exchange.as_mut())
                .and_then(|exchange| {
                    exchange
                        .websocket_events
                        .iter_mut()
                        .find(|event| event.id == event_id)
                })
            {
                event.title = result.as_ref().ok().and_then(|result| result.title.clone());
                self.workspace.storage_dirty = true;
            }
        }
        let action = self.ws.update(cx, |ws, _| {
            if ws.decode_generation == generation && ws.selected == Some(event_id) {
                ws.decrypted = Some(result.map(|event| event.data));
                1
            } else if ws.detail_tab == 1 && ws.decrypted.is_none() {
                2
            } else {
                0
            }
        });
        match action {
            1 => self.ws_sync_detail(cx),
            2 => self.ws_start_decode(cx),
            _ => {}
        }
        self.ws_decode_next(cx);
        cx.notify();
    }

    pub(crate) fn ws_append(&mut self, text: String, cx: &mut Context<Self>) {
        self.ws_push(MessageKind::Status, text, cx);
    }

    pub(crate) fn ws_push(&mut self, kind: MessageKind, payload: String, cx: &mut Context<Self>) {
        let should_sync = self.ws.update(cx, |ws, _| {
            ws.sequence = ws.sequence.saturating_add(1);
            let summary = if payload.is_empty() {
                "（空消息）".into()
            } else {
                let mut text = payload
                    .chars()
                    .take(100)
                    .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
                    .collect::<String>();
                if payload.chars().take(101).count() > 100 {
                    text.push('…');
                }
                text
            };
            ws.log.push_back(WsMessage {
                id: ws.sequence,
                time: chrono::Local::now().format("%H:%M:%S").to_string(),
                kind,
                payload,
                summary,
                title: None,
                title_decoded: false,
            });
            while ws.log.len() > 500
                || ws
                    .log
                    .iter()
                    .map(|event| event.payload.len())
                    .sum::<usize>()
                    > 8 * 1024 * 1024
            {
                ws.log.pop_front();
            }
            if ws.follow
                || !ws.log.iter().any(|event| Some(event.id) == ws.selected)
            {
                ws.selected = ws.log.back().map(|event| event.id);
                if ws.follow {
                    ws.scroll.scroll_to_item(ws.log.len().saturating_sub(1));
                }
                true
            } else {
                false
            }
        });
        self.ws_record_event(cx);
        if should_sync {
            self.ws_select_sync(cx);
        }
        self.ws_decode_next(cx);
        cx.notify();
    }

    pub(crate) fn ws_sync_detail(&mut self, cx: &mut Context<Self>) {
        let background_update = self.background_tasks.ws_background_update;
        self.ws
            .update(cx, |ws, cx| ws.sync_detail(background_update, cx));
    }

    pub(crate) fn clear_websocket_messages(&mut self, cx: &mut Context<Self>) {
        self.ws.update(cx, |ws, cx| ws.clear_messages(cx));
        cx.notify();
    }

    pub(super) fn ws_begin_history(&mut self, draft: &Draft, cx: &mut Context<Self>) {
        self.ws_finish_history("WS 已结束", cx);
        self.ws.update(cx, |ws, _| ws.history = None);
        self.clear_websocket_messages(cx);
        if let Some(entry) = self.workspace.record_mut(self.active) {
            entry.sent_request = None;
        }
        let Some(request) = self.workspace.request(self.active) else {
            return;
        };
        let request_id = request.id.clone();
        let record_id = model::new_id();
        self.prepend_history(
            self.active,
            Record {
                id: record_id.clone(),
                tag: String::new(),
                source: Default::default(),
                environment_name: Some(
                    self.environment_name(self.selected_environment(cx))
                        .to_owned(),
                ),
                draft: draft.clone(),
                label: "WS 连接中".into(),
                time: record_time(),
                detail: "WebSocket 会话 · 0 条事件".into(),
                elapsed_ms: None,
                exchange: Some(model::Exchange {
                    websocket_connected: false,
                    websocket_events: vec![],
                    curl: None,
                    response: None,
                    error: None,
                    preview: None,
                    traces: vec![],
                }),
            },
            cx,
        );
        self.ws
            .update(cx, |ws, _| ws.history = Some((request_id, record_id, Instant::now())));
        self.workspace.storage_dirty = true;
    }

    fn ws_record_event(&mut self, cx: &App) {
        let (history, event, connected) = {
            let ws = self.ws.read(cx);
            let Some(history) = ws.history.clone() else {
                return;
            };
            let Some(event) = ws.log.back().cloned() else {
                return;
            };
            (history, event, ws.connected)
        };
        let (request_id, record_id, _) = history;
        let preview = self
            .workspace
            .record_by_id(&request_id)
            .and_then(|entry| entry.sent_request.clone());
        let Some(entry) = self.workspace.record_by_id_mut(&request_id) else {
            return;
        };
        let Some(record) = entry
            .request
            .history
            .iter_mut()
            .find(|r| r.id == record_id)
        else {
            return;
        };
        let Some(exchange) = &mut record.exchange else {
            return;
        };
        exchange.preview = preview;
        if event.kind == MessageKind::Error {
            exchange.error = Some(event.payload.clone());
            record.label = "WS 失败".into();
        } else if connected {
            record.label = "WS 已连接".into();
        }
        exchange.websocket_connected |= event.was_connected();
        exchange.websocket_events.push(event);
        while exchange.websocket_events.len() > 500
            || exchange
                .websocket_events
                .iter()
                .map(|event| event.payload.len())
                .sum::<usize>()
                > 8 * 1024 * 1024
        {
            exchange.websocket_events.remove(0);
        }
        record.detail = format!(
            "WebSocket 会话 · {} 条事件",
            exchange.websocket_events.len()
        );
        self.workspace.storage_dirty = true;
    }

    pub(crate) fn ws_finish_history(&mut self, label: &str, cx: &App) {
        let Some((request_id, record_id, started)) = self.ws.read(cx).history.clone() else {
            return;
        };
        if let Some(record) = self
            .workspace
            .record_by_id_mut(&request_id)
            .and_then(|entry| {
                entry
                    .request
                    .history
                    .iter_mut()
                    .find(|record| record.id == record_id)
            })
        {
            record.elapsed_ms = Some(started.elapsed().as_millis());
            if record
                .exchange
                .as_ref()
                .is_none_or(|exchange| exchange.error.is_none())
            {
                record.label = label.into();
            }
            self.workspace.storage_dirty = true;
        }
    }

    pub(crate) fn restore_ws_history(&mut self, events: &[WsMessage], cx: &mut Context<Self>) {
        self.ws.update(cx, |ws, _| {
            ws.history = None;
            ws.log = events.iter().cloned().collect();
            ws.sequence = ws
                .sequence
                .max(events.iter().map(|event| event.id).max().unwrap_or(0));
            ws.selected = ws.log.back().map(|event| event.id);
        });
        self.ws_select_sync(cx);
    }

    pub(crate) fn connect_websocket(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.shared_request_editor(self.active) {
            editor.update(cx, |editor, cx| editor.connect_websocket(cx));
            return;
        }
        let mut draft = self.snapshot(cx);
        if let Err(error) = self.resolve_request_auth(&mut draft) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        self.ws_begin_history(&draft, cx);
        let environment_index = self.selected_environment(cx);
        let proxy = self.effective_proxy(environment_index);
        let variables = self.active_environment_values(cx);
        self.ws
            .update(cx, |ws, _| ws.environment = Some(variables.clone()));
        let request_id = self.workspace.entries[self.active].request.id.clone();
        let prepared = PreparedRequest::new(&draft, &variables)
            .and_then(|request| self.oauth_attach(request, &draft, cx))
            .and_then(|request| request.with_proxy(&proxy))
            .and_then(|request| {
                if !matches!(request.url.scheme(), "ws" | "wss") {
                    return Err("WebSocket 地址必须使用 ws:// 或 wss://".into());
                }
                plugins::validate_variables(
                    &self.enabled_before_actions(&draft.plugins, cx),
                    self.plugin_host.read(cx).catalog(),
                    &variables,
                )?;
                Ok(request)
            });
        let request = match prepared {
            Ok(request) => request,
            Err(error) => {
                self.error = Some(error.clone());
                self.notice = error.clone();
                self.ws_push(MessageKind::Error, error, cx);
                self.ws_finish_history("WS 失败", cx);
                self.ws.update(cx, |ws, _| ws.history = None);
                return;
            }
        };
        self.capture_draft(cx);
        self.request_config
            .update(cx, |cfg, cx| cfg.set_config(3, cx));
        let entry = &mut self.workspace.entries[self.active];
        entry.sent_curl = None;
        entry.sent_request = Some(request.preview.clone());
        self.sync_request_preview(cx);
        self.error = None;
        self.workspace.entries[self.active].response = None;
        self.response_data = None;
        self.response_json = None;
        self.status = None;
        self.ws.update(cx, |ws, _| {
            ws.connected = false;
            ws.active = true;
        });
        self.notice = "正在连接 WebSocket…".into();
        self.ws_append(self.notice.clone(), cx);
        let ids = self.enabled_before_actions(&draft.plugins, cx);
        let catalog = self.plugin_host.read(cx).catalog().to_vec();
        self.sending = Some(cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move { plugins::apply(request, &ids, &catalog, &variables) })
                .await;
            if let Ok(request) = &prepared {
                let _ = this.update(cx, |this, cx| {
                    this.with_ws_request(&request_id, cx, |this, cx| {
                        this.workspace.entries[this.active].sent_request =
                            Some(request.preview.clone());
                        if !this.background_tasks.ws_background_update {
                            this.sync_request_preview(cx);
                        }
                    });
                });
            }
            let result = prepared.and_then(websocket::start);
            match result {
                Ok(session) => {
                    let _ = this.update(cx, |this, cx| {
                        this.with_ws_request(&request_id, cx, |this, cx| {
                            this.ws
                                .update(cx, |ws, _| ws.commands = Some(session.commands.clone()));
                            cx.notify();
                        });
                    });
                    while let Ok(event) = session.events.recv().await {
                        if this
                            .update(cx, |this, cx| {
                                this.with_ws_request(&request_id, cx, |this, cx| {
                                    let (kind, payload) = match event {
                                        websocket::Event::Connected => {
                                            this.ws.update(cx, |ws, _| ws.connected = true);
                                            this.notice = "WebSocket 已连接".into();
                                            (MessageKind::Status, "已连接".into())
                                        }
                                        websocket::Event::Sent(text) => (MessageKind::Sent, text),
                                        websocket::Event::Text(text) => {
                                            (MessageKind::Received, text)
                                        }
                                        websocket::Event::Binary(bytes) => {
                                            use base64::Engine;
                                            (
                                                MessageKind::Binary,
                                                base64::engine::general_purpose::STANDARD
                                                    .encode(bytes),
                                            )
                                        }
                                        websocket::Event::Closed(reason) => {
                                            this.notice = reason.clone();
                                            (MessageKind::Status, reason)
                                        }
                                        websocket::Event::Error(error) => {
                                            this.error = Some(error.clone());
                                            this.notice = format!("WebSocket 失败：{error}");
                                            (MessageKind::Error, this.notice.clone())
                                        }
                                    };
                                    this.ws_push(kind, payload, cx);
                                })
                            })
                            .ok()
                            .flatten()
                            .is_none()
                        {
                            return;
                        }
                    }
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.with_ws_request(&request_id, cx, |this, cx| {
                            this.error = Some(error.clone());
                            this.notice = format!("WebSocket 失败：{error}");
                            this.ws_push(MessageKind::Error, this.notice.clone(), cx);
                        });
                    });
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.with_ws_request(&request_id, cx, |this, cx| {
                    this.ws_finish_history("WS 已断开", cx);
                    this.ws.update(cx, |ws, _| {
                        ws.history = None;
                        ws.connected = false;
                        ws.active = false;
                        ws.commands = None;
                    });
                    this.sending = None;
                    cx.notify();
                });
            });
        }));
        cx.notify();
    }

    pub(crate) fn disconnect_websocket(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.shared_request_editor(self.active) {
            editor.update(cx, |editor, cx| editor.disconnect_websocket(cx));
            return;
        }
        let (commands, connected) = {
            let ws = self.ws.read(cx);
            (ws.commands.clone(), ws.connected)
        };
        if commands.is_none() || !connected {
            self.sending = None;
            self.ws.update(cx, |ws, _| {
                ws.active = false;
                ws.commands = None;
                ws.connected = false;
            });
            self.ws_finish_history("WS 已取消", cx);
            self.ws.update(cx, |ws, _| ws.history = None);
            self.notice = "已取消 WebSocket 连接".into();
            cx.notify();
            return;
        }
        if let Some(sender) = &commands {
            if sender.try_send(websocket::Command::Close).is_err() {
                self.sending = None;
                self.ws.update(cx, |ws, _| {
                    ws.commands = None;
                    ws.active = false;
                });
            }
        }
        self.ws.update(cx, |ws, _| ws.connected = false);
        self.notice = "正在断开 WebSocket…".into();
        cx.notify();
    }

    pub(crate) fn send_websocket_message(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.shared_request_editor(self.active) {
            editor.update(cx, |editor, cx| editor.send_websocket_message(cx));
            return;
        }
        let (connected, commands) = {
            let ws = self.ws.read(cx);
            (ws.connected, ws.commands.clone())
        };
        if !connected {
            return;
        }
        let draft = self.snapshot(cx);
        let values = self.active_environment_values(cx);
        let message = template::TemplateResolver::for_request(&values, &draft)
            .and_then(|resolver| resolver.resolve(&draft.body))
            .and_then(|text| {
                if text.len() > 1024 * 1024 {
                    return Err("发送消息不能超过 1 MiB".into());
                }
                commands
                    .as_ref()
                    .ok_or("WebSocket 尚未连接")?
                    .try_send(websocket::Command::Text(text))
                    .map_err(|_| "消息队列已满或连接已断开".to_owned())
            });
        if let Err(error) = message {
            self.ws_push(MessageKind::Error, error, cx);
        }
    }
}
