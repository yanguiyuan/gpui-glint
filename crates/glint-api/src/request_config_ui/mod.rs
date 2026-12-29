//! Standalone request configuration panel: params, headers, cookies, auth (OAuth),
//! body (raw / urlencoded / binary), settings, before-actions, and post-actions (extractors).

use super::*;
use gpui::EventEmitter;
use std::sync::Arc;

mod host;
mod pairs;
mod views;

#[cfg(test)]
mod tests;

pub(crate) fn binary_body_description(body: Option<&model::BinaryBody>) -> String {
    body.map_or_else(|| "未选择文件".into(), model::BinaryBody::description)
}

pub(crate) fn choose_binary_file<T: 'static>(
    cx: &mut Context<T>,
    set_body: impl FnOnce(&mut T, Result<Option<model::BinaryBody>, String>, &mut Context<T>) + 'static,
) {
    choose_request_file(cx, |path| model::BinaryBody::read(&path), set_body);
}

pub(crate) fn choose_request_file<T: 'static, F: Send + 'static>(
    cx: &mut Context<T>,
    read: impl FnOnce(std::path::PathBuf) -> Result<F, String> + Send + 'static,
    set_file: impl FnOnce(&mut T, Result<Option<F>, String>, &mut Context<T>) + 'static,
) {
    let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("选择二进制请求体文件".into()),
    });
    cx.spawn(async move |this, cx| {
        let result = async {
            let paths = picker
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                return Ok(None);
            };
            cx.background_executor()
                .spawn(async move { read(path) })
                .await
                .map(Some)
        }
        .await;
        let _ = this.update(cx, |this, cx| match result {
            Ok(Some(file)) => set_file(this, Ok(Some(file)), cx),
            Ok(None) => {}
            Err(error) => set_file(this, Err(error), cx),
        });
    })
    .detach();
}

pub(crate) fn binary_body_editor<T: 'static>(
    body: Option<&model::BinaryBody>,
    theme: ThemePreset,
    set_body: impl Fn(&mut T, Result<Option<model::BinaryBody>, String>, &mut Context<T>)
    + Clone
    + 'static,
    cx: &mut Context<T>,
) -> gpui::Div {
    let choose = set_body.clone();
    div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("选择文件")
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        choose_binary_file(cx, choose.clone());
                    })),
            )
            .when(body.is_some(), |row| {
                row.child(
                    Button::new("移除")
                        .kind(ButtonKind::Plain)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| set_body(this, Ok(None), cx))),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(binary_body_description(body)),
            ),
    )
}

pub(crate) struct RequestConfigDraftFields {
    pub(crate) body: String,
    pub(crate) body_format: BodyFormat,
    pub(crate) binary_body: Option<model::BinaryBody>,
    pub(crate) binary_file_variable: Option<String>,
    pub(crate) form: Vec<Pair>,
    pub(crate) params: Vec<Pair>,
    pub(crate) headers: Vec<Pair>,
    pub(crate) cookies: Vec<Pair>,
    pub(crate) extractors: Vec<Pair>,
    pub(crate) triggers: Vec<model::Trigger>,
    pub(crate) skip_tls_verification: bool,
}

#[derive(Clone, Default)]
pub(crate) struct PairTableContext {
    pub(crate) response_json: Option<Arc<serde_json::Value>>,
    pub(crate) secret_names: Arc<HashSet<String>>,
    pub(crate) trigger_options: Vec<(String, String)>,
}

#[derive(Clone, Default)]
pub(crate) struct RequestConfigHostContext {
    pub(crate) active_request_id: String,
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) auth_is_oauth: bool,
    pub(crate) sending: bool,
    pub(crate) ws_follow_latest: bool,
    /// Only populated when `config == 3 && body_format == BodyFormat::Binary`.
    pub(crate) collection_file_variables: Vec<String>,
    /// Only populated when `(config == 3 && body_format == BodyFormat::Raw) || config == 6`.
    pub(crate) upload_plugins: Vec<plugins::PresignedUploadEntry>,
    /// Only populated when `(config == 3 && body_format == BodyFormat::Raw) || config == 6`
    /// and matching `active_request_id`.
    pub(crate) presigned_upload_status: Option<presigned_upload::UploadStatus>,
}

pub(crate) enum RequestConfigEvent {
    SyncReferenceInputs,
    StartJsonPick(usize),
    CancelJsonPick,
    StartPresignedUpload(plugins::PresignedUploadEntry),
    DismissPresignedUploadStatus,
    SetWsFollowLatest(bool),
    CopyText { text: String, notice: String },
    Notice(String),
    FocusRoot,
}

pub(crate) struct RequestConfigView {
    pub(crate) config: usize,
    pub(crate) skip_tls_verification: bool,
    pub(crate) pair_delete: Option<(usize, gpui::EntityId)>,
    pub(crate) params: Vec<PairInput>,
    pub(crate) headers: Vec<PairInput>,
    pub(crate) cookies: Vec<PairInput>,
    pub(crate) extractors: Vec<PairInput>,
    pub(crate) extractor_cells: Vec<Entity<json_picker_ui::ExtractorCell>>,
    pub(crate) extractors_table: Entity<DataTable>,
    pub(crate) trigger_rows: Vec<PairInput>,
    pub(crate) trigger_requests: Option<Vec<model::Request>>,
    pub(crate) triggers_table: Entity<DataTable>,
    pub(crate) params_table: Entity<DataTable>,
    pub(crate) headers_table: Entity<DataTable>,
    pub(crate) cookies_table: Entity<DataTable>,
    pub(crate) body: Entity<CodeCard>,
    pub(crate) body_format: BodyFormat,
    pub(crate) binary_body: Option<model::BinaryBody>,
    pub(crate) binary_file_variable: Option<String>,
    pub(crate) form: Vec<PairInput>,
    pub(crate) form_table: Entity<DataTable>,
    pub(crate) presigned_upload_overrides: HashMap<(String, String), bool>,
    pub(crate) row_subscriptions: Vec<Subscription>,
    pub(super) table_subscriptions: Vec<Subscription>,
    pub(super) oauth: Entity<oauth_ui::OAuthView>,
    pub(super) ws: Entity<websocket_ui::WebSocketView>,
    pub(super) host: RequestConfigHostContext,
    pub(super) pair_ctx: PairTableContext,
    pub(super) before_actions_view: Option<gpui::AnyElement>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RequestConfigEvent> for RequestConfigView {}

impl RequestConfigView {
    pub(crate) fn new(
        initial_body: String,
        oauth: Entity<oauth_ui::OAuthView>,
        ws: Entity<websocket_ui::WebSocketView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let body = cx.new(|cx| CodeCard::new(cx, "json", initial_body));
        let make_table = |cx: &mut Context<DataTable>| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("", 48.),
                    TableColumn::new("键", 120.).flexible(),
                    TableColumn::new("值", 120.).flexible(),
                    TableColumn::new("说明", 140.),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .add_row("添加空行")
        };
        let params_table = cx.new(|cx| make_table(cx).empty_row("暂无请求参数。"));
        let headers_table = cx.new(|cx| make_table(cx).empty_row("暂无请求头。"));
        let cookies_table = cx.new(|cx| {
            make_table(cx)
                .empty_row("暂无 Cookie 字段覆盖。")
                .add_row("添加 Cookie 字段覆盖")
        });
        let form_table = cx.new(|cx| {
            make_table(cx)
                .empty_row("暂无表单字段。")
                .add_row("添加表单字段")
        });
        let triggers_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("启用", 48.),
                    TableColumn::new("条件", 130.),
                    TableColumn::new("变量名", 140.).flexible(),
                    TableColumn::new("动作", 110.),
                    TableColumn::new("目标请求（同集合）", 220.).flexible(),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无规则触发器。")
            .add_row("添加规则触发器")
        });
        let extractors_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("", 48.),
                    TableColumn::new("环境变量名", 160.).flexible(),
                    TableColumn::new("JSONPath", 240.).flexible(),
                    TableColumn::new("有效期 JSONPath（秒）", 180.),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无提取规则。")
            .add_row("添加提取规则")
        });
        let mut subscriptions = vec![cx.observe(&body, |_, _, cx| cx.notify())];
        for (kind, table) in [
            (0, &params_table),
            (1, &headers_table),
            (2, &cookies_table),
            (3, &extractors_table),
            (4, &form_table),
            (5, &triggers_table),
        ] {
            subscriptions.push(cx.subscribe(
                table,
                move |this: &mut Self, _, event: &TableEvent, cx| {
                    if let TableEvent::AddRow = event {
                        let row = if kind == 3 {
                            this.extractor_input(&Pair::new("", "", ""), cx)
                        } else {
                            this.pair(&Pair::new("", "", ""), None, cx)
                        };
                        match kind {
                            1 => this.headers.push(row),
                            2 => this.cookies.push(row),
                            3 => this.extractors.push(row),
                            4 => this.form.push(row),
                            5 => this.trigger_rows.push(row),
                            _ => this.params.push(row),
                        }
                        this.rebuild_pair_tables(cx);
                        cx.emit(RequestConfigEvent::SyncReferenceInputs);
                        cx.notify();
                    }
                },
            ));
        }
        Self {
            config: 0,
            skip_tls_verification: false,
            pair_delete: None,
            params: vec![],
            headers: vec![],
            cookies: vec![],
            extractors: vec![],
            extractor_cells: vec![],
            extractors_table,
            trigger_rows: vec![],
            trigger_requests: None,
            triggers_table,
            params_table,
            headers_table,
            cookies_table,
            body,
            body_format: BodyFormat::Raw,
            binary_body: None,
            binary_file_variable: None,
            form: vec![],
            form_table,
            presigned_upload_overrides: HashMap::new(),
            row_subscriptions: vec![],
            table_subscriptions: vec![],
            oauth,
            ws,
            host: RequestConfigHostContext::default(),
            pair_ctx: PairTableContext::default(),
            before_actions_view: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn sync_host_context(&mut self, host: RequestConfigHostContext) {
        self.host = host;
    }

    pub(crate) fn set_before_actions_view(&mut self, view: Option<gpui::AnyElement>) {
        self.before_actions_view = view;
    }

    pub(crate) fn set_config(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.config = tab;
        self.pair_delete = None;
        cx.notify();
    }

    pub(crate) fn default_height(&self, auth_is_oauth: bool) -> f32 {
        if self.config == 1 && auth_is_oauth {
            408.
        } else if matches!(self.config, 5 | 6) {
            360.
        } else {
            218.
        }
    }

    pub(crate) fn presigned_upload_active(
        &self,
        request_id: &str,
        method: &str,
        url: &str,
        entry: &plugins::PresignedUploadEntry,
    ) -> bool {
        if let Some(&override_enabled) = self
            .presigned_upload_overrides
            .get(&(request_id.to_owned(), entry.key.clone()))
        {
            override_enabled
        } else {
            entry.spec.matches_request(method, url)
        }
    }

    pub(crate) fn dismiss_pair_delete(&mut self, cx: &mut Context<Self>) -> bool {
        if self.pair_delete.take().is_none() {
            return false;
        }
        self.rebuild_pair_tables(cx);
        cx.emit(RequestConfigEvent::SyncReferenceInputs);
        cx.notify();
        true
    }

    pub(crate) fn snapshot_fields(&self, cx: &App) -> RequestConfigDraftFields {
        let pairs = |rows: &[PairInput]| {
            rows.iter()
                .map(|r| Pair {
                    enabled: r.enabled,
                    key: r.key.read(cx).value().into(),
                    value: r.value.read(cx).value().into(),
                    note: r.note.read(cx).value().into(),
                    expires_in: r.expires_in.read(cx).value().into(),
                })
                .collect()
        };
        RequestConfigDraftFields {
            body: self.body.read(cx).content().into(),
            body_format: self.body_format,
            binary_body: self.binary_body.clone(),
            binary_file_variable: self.binary_file_variable.clone(),
            form: pairs(&self.form),
            params: pairs(&self.params),
            headers: pairs(&self.headers),
            cookies: pairs(&self.cookies),
            extractors: pairs(&self.extractors),
            triggers: self
                .trigger_rows
                .iter()
                .map(|row| model::Trigger {
                    enabled: row.enabled,
                    condition: model::TriggerCondition::VariableExpired {
                        variable: row.key.read(cx).value().to_owned(),
                    },
                    action: model::TriggerAction::RunRequest {
                        request_id: row.value.read(cx).value().to_owned(),
                    },
                })
                .collect(),
            skip_tls_verification: self.skip_tls_verification,
        }
    }

    pub(crate) fn load_draft(
        &mut self,
        draft: &Draft,
        resolver: &TextReferenceResolver,
        pair_ctx: PairTableContext,
        cx: &mut Context<Self>,
    ) {
        self.pair_delete = None;
        self.skip_tls_verification = draft.skip_tls_verification;
        self.body
            .update(cx, |editor, cx| editor.set_content(draft.body.clone(), cx));
        self.row_subscriptions.clear();
        self.params = draft
            .params
            .iter()
            .map(|p| self.pair(p, Some(resolver), cx))
            .collect();
        self.headers = draft
            .headers
            .iter()
            .map(|p| self.pair(p, Some(resolver), cx))
            .collect();
        self.cookies = draft
            .cookies
            .iter()
            .map(|p| self.pair(p, Some(resolver), cx))
            .collect();
        self.body_format = draft.body_format;
        self.binary_body = draft.binary_body.clone();
        self.binary_file_variable = draft.binary_file_variable.clone();
        self.form = draft
            .form
            .iter()
            .map(|p| self.pair(p, Some(resolver), cx))
            .collect();
        self.trigger_rows = draft
            .triggers
            .iter()
            .map(|trigger| {
                let model::TriggerCondition::VariableExpired { variable } = &trigger.condition;
                let model::TriggerAction::RunRequest { request_id } = &trigger.action;
                let mut pair = Pair::new(variable, request_id, "");
                pair.enabled = trigger.enabled;
                self.pair(&pair, Some(resolver), cx)
            })
            .collect();
        self.extractors = draft
            .extractors
            .iter()
            .map(|p| self.extractor_input(p, cx))
            .collect();
        self.pair_ctx = pair_ctx;
        self.rebuild_pair_tables(cx);
        cx.notify();
    }

    pub(crate) fn set_reference_inputs(
        &self,
        resolver: TextReferenceResolver,
        completions: Vec<TextCompletion>,
        cx: &mut Context<Self>,
    ) {
        for row in self
            .params
            .iter()
            .chain(self.headers.iter())
            .chain(self.cookies.iter())
            .chain(self.form.iter())
        {
            for entry in [&row.key, &row.value] {
                entry.update(cx, |entry, cx| {
                    entry.set_reference_resolver(Some(resolver.clone()), cx);
                    entry.set_completions(completions.clone(), cx)
                });
            }
        }
        self.body.update(cx, |body, cx| {
            body.set_reference_resolver(Some(resolver.clone()), cx);
            body.set_completions(completions.clone(), cx);
        });
    }

    pub(crate) fn sync_extractor_cells(
        &mut self,
        response_json: Option<Arc<serde_json::Value>>,
        secret_names: Arc<HashSet<String>>,
        cx: &mut Context<Self>,
    ) {
        self.pair_ctx.response_json = response_json.clone();
        self.pair_ctx.secret_names = secret_names.clone();
        if self.extractor_cells.is_empty() {
            return;
        }
        for cell in &self.extractor_cells {
            let json = response_json.clone();
            let secrets = secret_names.clone();
            cell.update(cx, |cell, cx| cell.set_context(json, secrets, cx));
        }
    }

    pub(crate) fn assign_json_node(
        &mut self,
        node: &json_path::JsonNode,
        target: Option<usize>,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let index = target
            .filter(|index| *index < self.extractors.len())
            .or_else(|| {
                self.extractors
                    .iter()
                    .position(|row| row.value.read(cx).value() == node.path)
            })
            .or_else(|| {
                self.extractors.iter().position(|row| {
                    row.key.read(cx).value().trim().is_empty()
                        && row.value.read(cx).value().trim().is_empty()
                })
            })
            .unwrap_or_else(|| {
                let input = self.extractor_input(&Pair::new("", "", ""), cx);
                self.extractors.push(input);
                self.extractors.len() - 1
            });
        let row = &self.extractors[index];
        if row.key.read(cx).value().trim().is_empty() {
            row.key.update(cx, |entry, cx| {
                entry.set_value(json_path::suggested_name(&node.name), cx)
            });
        }
        row.value
            .update(cx, |entry, cx| entry.set_value(node.path.clone(), cx));
        let focus = row.key.focus_handle(cx);
        self.config = 6;
        self.rebuild_pair_tables(cx);
        cx.notify();
        focus
    }
}
