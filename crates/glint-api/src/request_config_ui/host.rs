//! Thin L1 coordinator bridging `Workbench` and `RequestConfigView`.

use super::*;

impl Workbench {
    pub(crate) fn active_request_identity(&self, cx: &App) -> (String, String, String) {
        let request_id = self
            .workspace
            .request(self.active)
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let endpoint = self.endpoint.read(cx).value();
        let method = endpoint
            .selected
            .as_ref()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "GET".into());
        let url = endpoint.text.to_string();
        (request_id, method, url)
    }

    pub(crate) fn pair_table_context(&self, cx: &App) -> PairTableContext {
        let response_json = self.response_json.clone().map(Arc::new);
        let secret_names = self.extractor_secret_names(cx);
        let collection = self
            .workspace
            .request(self.active)
            .map(|r| r.collection.as_str());
        let active_id = self.workspace.request(self.active).map(|r| &r.id);
        let trigger_requests = self.request_config.read(cx).trigger_requests.clone();
        let trigger_options = if let Some(requests) = trigger_requests.as_deref() {
            requests
                .iter()
                .filter(|r| {
                    Some(&r.id) != active_id
                        && Some(r.collection.as_str()) == collection
                        && r.draft.method != "WS"
                })
                .map(|r| (r.id.clone(), format!("{} / {}", r.group, r.name)))
                .collect()
        } else {
            self.workspace
                .requests_iter()
                .filter(|r| {
                    Some(&r.id) != active_id
                        && Some(r.collection.as_str()) == collection
                        && r.draft.method != "WS"
                })
                .map(|r| (r.id.clone(), format!("{} / {}", r.group, r.name)))
                .collect()
        };
        PairTableContext {
            response_json,
            secret_names,
            trigger_options,
        }
    }

    pub(crate) fn request_config_host_context(&self, cx: &App) -> RequestConfigHostContext {
        let (config, body_format) = {
            let cfg = self.request_config.read(cx);
            (cfg.config, cfg.body_format)
        };
        let (active_request_id, method, url) = self.active_request_identity(cx);
        let needs_uploads = (config == 3 && body_format == BodyFormat::Raw) || config == 6;
        let collection_file_variables = if config == 3 && body_format == BodyFormat::Binary {
            self.workspace
                .request(self.active)
                .and_then(|request| {
                    self.workspace
                        .collections
                        .iter()
                        .find(|c| c.collection == request.collection)
                })
                .map(|c| c.file_variables.keys().cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let upload_plugins = if needs_uploads {
            let host = self.plugin_host.read(cx);
            plugins::presigned_uploads(host.catalog(), host.disabled(), host.settings())
        } else {
            Vec::new()
        };
        let presigned_upload_status = if needs_uploads {
            self.presigned_upload_status
                .as_ref()
                .filter(|u| u.request_id == active_request_id)
                .cloned()
        } else {
            None
        };
        RequestConfigHostContext {
            active_request_id,
            method,
            url,
            auth_is_oauth: self.auth_is_oauth(cx),
            sending: self.sending.is_some(),
            ws_follow_latest: self.ws.read(cx).follow_latest,
            collection_file_variables,
            upload_plugins,
            presigned_upload_status,
        }
    }

    pub(crate) fn handle_request_config_event(
        &mut self,
        event: &RequestConfigEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            RequestConfigEvent::SyncReferenceInputs => self.sync_reference_inputs(cx),
            RequestConfigEvent::StartJsonPick(row) => self.start_json_pick(*row, cx),
            RequestConfigEvent::CancelJsonPick => {
                self.response_view
                    .update(cx, |panel, cx| panel.cancel_json_pick(cx));
            }
            RequestConfigEvent::StartPresignedUpload(entry) => {
                self.start_presigned_upload(entry.clone(), cx);
            }
            RequestConfigEvent::DismissPresignedUploadStatus => {
                self.presigned_upload_status = None;
                cx.notify();
            }
            RequestConfigEvent::SetWsFollowLatest(follow) => {
                self.set_ws_follow_latest(*follow, cx);
            }
            RequestConfigEvent::CopyText { text, notice } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.notice = notice.clone();
                cx.notify();
            }
            RequestConfigEvent::Notice(msg) => {
                self.notice = msg.clone();
                cx.notify();
            }
            RequestConfigEvent::FocusRoot => {
                self.pending_focus_root = true;
                cx.notify();
            }
        }
    }

    pub(crate) fn sync_pair_tables(&mut self, cx: &mut Context<Self>) {
        let pair_ctx = self.pair_table_context(cx);
        self.request_config
            .update(cx, |cfg, cx| cfg.sync_pair_tables(pair_ctx, cx));
        self.sync_reference_inputs(cx);
    }

    pub(crate) fn default_configuration_height(&self, cx: &App) -> f32 {
        self.request_config
            .read(cx)
            .default_height(self.auth_is_oauth(cx))
    }

    pub(crate) fn configuration_height(&self, cx: &App) -> f32 {
        self.request_config_height
            .unwrap_or_else(|| self.default_configuration_height(cx))
    }

    pub(crate) fn configuration(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let config = self.request_config.read(cx).config;
        let is_oauth = config == 1 && self.auth_is_oauth(cx);
        if config == 1 {
            let ctx = self.oauth_host_context(cx);
            self.oauth.update(cx, |view, _| view.sync_host_context(ctx));
        } else if config == 5 {
            let ctx = self.before_actions_host_context(cx);
            self.before_actions
                .update(cx, |view, _| view.sync_host_context(ctx));
        }
        let host_context = self.request_config_host_context(cx);
        self.request_config.update(cx, |cfg, _| {
            cfg.sync_host_context(host_context);
        });
        div()
            .id("configuration")
            .debug_selector(|| "request-config-scroll".into())
            .h(px(self.configuration_height(cx)))
            .flex_shrink_0()
            .when(is_oauth, |view| view.flex().flex_col().overflow_hidden())
            .when(!is_oauth, |view| view.overflow_y_scroll())
            .px_5()
            .py_3()
            .child(self.request_config.clone())
    }
}
