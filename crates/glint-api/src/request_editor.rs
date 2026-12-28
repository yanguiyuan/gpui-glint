//! Request drafts, naming, selection, persistence, and request management.

use super::*;

#[cfg(test)]
mod title_hit_tests {
    use super::*;
    #[gpui::test]
    fn blank_header_space_does_not_edit_title(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&dir.path().join("title.sqlite3")).unwrap(),
                cx,
            );
            host.workspace
                .collections
                .push(RequestGroups::create_collection("API", &[]).unwrap());
            host.add_request(cx);
            host
        });
        let title = window.debug_bounds("edit-request-name").unwrap();
        window.simulate_click(
            point(title.right() + px(50.), title.center().y),
            gpui::Modifiers::default(),
        );
        host.read_with(window, |host, _| assert!(!host.editing_request_name));
        window.simulate_click(title.center(), gpui::Modifiers::default());
        host.read_with(window, |host, _| assert!(host.editing_request_name));
    }
}

impl Workbench {
    pub(super) fn edit_request_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.workspace.request(self.active) else {
            return;
        };
        let name = request.name.clone();
        self.request_name
            .update(cx, |entry, cx| entry.set_value(name, cx));
        self.editing_request_name = true;
        self.request_name_error = None;
        window.focus(&self.request_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn cancel_request_name(&mut self, cx: &mut Context<Self>) {
        self.editing_request_name = false;
        self.request_name_error = None;
        cx.notify();
    }

    pub(super) fn save_request_name(&mut self, cx: &mut Context<Self>) {
        if !self.editing_request_name {
            return;
        }
        let name = self.request_name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.request_name_error = Some("请输入请求名称".into());
            cx.notify();
            return;
        }
        if let Some(request) = self.workspace.request_mut(self.active) {
            if request.name != name {
                request.name = name;
                self.workspace.storage_dirty = true;
            }
        }
        self.cancel_request_name(cx);
        self.sync_groups(cx);
        self.sync_commands(cx);
    }

    pub(super) fn request_name_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme(cx).palette();
        if self.editing_request_name {
            return div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "enter" => {
                            this.save_request_name(cx);
                            cx.stop_propagation();
                        }
                        "escape" => {
                            this.cancel_request_name(cx);
                            cx.stop_propagation();
                        }
                        _ => return,
                    }
                    if !this.editing_request_name {
                        window.focus(&this.focus, cx);
                    }
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(30.))
                                .px_2()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(p.accent))
                                .child(self.request_name.clone()),
                        )
                        .child(
                            IconButton::new(Icon::CheckCircle, "保存请求名称")
                                .theme(self.theme(cx))
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_request_name(cx);
                                    if !this.editing_request_name {
                                        window.focus(&this.focus, cx);
                                    }
                                })),
                        )
                        .child(
                            IconButton::new(Icon::Close, "取消重命名")
                                .theme(self.theme(cx))
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cancel_request_name(cx);
                                    window.focus(&this.focus, cx);
                                })),
                        ),
                )
                .when_some(self.request_name_error.clone(), |view, error| {
                    view.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(self.theme(cx).tokens().danger))
                            .child(error),
                    )
                })
                .into_any_element();
        }
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .child(
                div()
                    .id("edit-request-name")
                    .debug_selector(|| "edit-request-name".into())
                    .group("request-name")
                    .min_w_0()
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(p.accent)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.workspace.entries[self.active].request.name.clone()),
                    )
                    .child(
                        Icon::Pencil
                            .render(14.)
                            .flex_shrink_0()
                            .opacity(0.)
                            .group_hover("request-name", |style| style.opacity(1.)),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.edit_request_name(window, cx)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn capture_draft(&mut self, cx: &App) {
        if !self.workspace.is_empty() {
            let draft = self.snapshot(cx);
            if self.workspace.entries[self.active].request.draft != draft {
                self.workspace.entries[self.active].request.draft = draft;
                self.workspace.storage_dirty = true;
            }
        }
    }

    /// Input controls paint immediately; coalesce expensive snapshots and disk writes.
    pub(super) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if self.request_binding.is_some() {
            return;
        }
        self.autosave_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.persist(cx);
            });
        }));
    }

    pub(super) fn persist(&mut self, cx: &mut Context<Self>) {
        self.autosave_task = None;
        if self.request_binding.is_some() {
            self.capture_draft(cx);
            return;
        }
        self.flush_request_editors(cx);
        self.refresh_request_editors(cx);
        self.capture_draft(cx);
        self.workspace.storage_dirty |= self.selected_environment(cx) != self.saved_environment;
        if !self.workspace.storage_dirty {
            return;
        }
        let previous_error = self.workspace.storage_error.clone();
        let selected = self.selected_environment(cx);
        self.workspace.save(selected);
        if self.workspace.storage_error.is_none() {
            self.saved_environment = selected;
        }
        if previous_error != self.workspace.storage_error {
            cx.notify();
        }
    }

    pub(super) fn restore_response(&mut self, cx: &mut Context<Self>) {
        self.response_data = self
            .workspace
            .record(self.active)
            .and_then(|record| record.response.clone());
        self.status = self.response_data.as_ref().map(|r| r.status);
        self.response_json = self.response_data.as_ref().and_then(|r| r.json.clone());
        self.sync_request_preview(cx);
        self.update_response(cx);
    }

    pub(super) fn snapshot(&self, cx: &App) -> Draft {
        if let Some(editor) = self.shared_request_editor(self.active) {
            return editor.read(cx).snapshot(cx);
        }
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
        let (websocket_follow_latest, websocket_raw) = {
            let ws = self.ws.read(cx);
            (ws.follow_latest, ws.raw)
        };
        Draft {
            websocket_follow_latest,
            websocket_raw,
            event_decoder: self
                .workspace
                .request(self.active)
                .and_then(|r| r.draft.event_decoder.clone()),
            plugins: self
                .workspace
                .request(self.active)
                .map(|r| r.draft.plugins.clone())
                .unwrap_or_default(),
            method: self
                .endpoint
                .read(cx)
                .value()
                .selected
                .as_ref()
                .map(|s| s.to_string())
                .unwrap_or("GET".into()),
            url: self.endpoint.read(cx).value().text.to_string(),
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
            oauth: (self.authentication.read(cx).value().selected.as_deref() == Some("oauth2"))
                .then(|| self.oauth.read(cx).snapshot(cx)),
            auth_profile: self
                .authentication
                .read(cx)
                .value()
                .selected
                .as_deref()
                .and_then(|s| s.strip_prefix("profile:"))
                .map(str::to_owned),
            token: self.authentication.read(cx).value().text.to_string(),
            auth: self.authentication.read(cx).value().selected.as_deref() == Some("bearer"),
            skip_tls_verification: self.skip_tls_verification,
        }
    }

    pub(super) fn load(&mut self, draft: &Draft, cx: &mut Context<Self>) {
        self.pair_delete = None;
        let was_active = {
            let ws = self.ws.read(cx);
            ws.active || ws.commands.is_some()
        };
        if was_active {
            self.sending = None;
            self.ws.update(cx, |ws, _| {
                ws.commands = None;
                ws.active = false;
            });
        }
        self.ws_finish_history("WS 已结束", cx);
        let format_select = self.ws.update(cx, |ws, _| {
            ws.history = None;
            ws.connected = false;
            ws.environment = None;
            ws.follow_latest = draft.websocket_follow_latest;
            ws.raw = draft.websocket_raw;
            ws.format_select.clone()
        });
        self.clear_websocket_messages(cx);
        let raw = draft.websocket_raw;
        format_select.update(cx, |select, cx| {
            select.close(cx);
            select.set_selected(Some(if raw { "raw" } else { "pretty" }.into()), cx);
        });
        if let Some(request) = self.workspace.request_mut(self.active) {
            request.draft.plugins = draft.plugins.clone();
            request.draft.event_decoder = draft.event_decoder.clone();
        }
        self.ws_refresh_decoder_select(cx);
        let mut resolved = draft.clone();
        let _ = self.resolve_request_auth(&mut resolved);
        self.oauth.update(cx, |view, cx| {
            view.load(resolved.oauth.clone().unwrap_or_default(), cx);
            view.set_inherited_mode(if resolved.oauth.is_some() { 2 } else { 1 });
        });
        self.skip_tls_verification = draft.skip_tls_verification;
        let options = self.request_auth_options();
        self.authentication.update(cx, |field, cx| {
            field.set_options(options, cx);
            field.set_selected(
                Some(
                    if let Some(id) = &draft.auth_profile {
                        format!("profile:{id}")
                    } else if draft.oauth.is_some() {
                        "oauth2".into()
                    } else if draft.auth {
                        "bearer".into()
                    } else {
                        "none".into()
                    }
                    .into(),
                ),
                cx,
            );
            field.set_text(draft.token.clone(), cx);
            field.set_input_disabled(!draft.auth, cx);
        });
        self.refresh_auth_profiles(cx);
        self.endpoint.update(cx, |field, cx| {
            field.set_selected(Some(draft.method.clone().into()), cx);
            field.set_text(draft.url.clone(), cx);
        });
        self.body
            .update(cx, |editor, cx| editor.set_content(draft.body.clone(), cx));
        self.row_subscriptions.clear();
        self.params = draft.params.iter().map(|p| self.pair(p, cx)).collect();
        self.headers = draft.headers.iter().map(|p| self.pair(p, cx)).collect();
        self.cookies = draft.cookies.iter().map(|p| self.pair(p, cx)).collect();
        self.body_format = draft.body_format;
        self.binary_body = draft.binary_body.clone();
        self.binary_file_variable = draft.binary_file_variable.clone();
        self.form = draft.form.iter().map(|pair| self.pair(pair, cx)).collect();
        self.trigger_rows = draft
            .triggers
            .iter()
            .map(|trigger| {
                let model::TriggerCondition::VariableExpired { variable } = &trigger.condition;
                let model::TriggerAction::RunRequest { request_id } = &trigger.action;
                let mut pair = Pair::new(variable, request_id, "");
                pair.enabled = trigger.enabled;
                self.pair(&pair, cx)
            })
            .collect();
        self.extractors = draft
            .extractors
            .iter()
            .map(|p| self.extractor_input(p, cx))
            .collect();
        self.sync_pair_tables(cx);
        self.sync_reference_inputs(cx);
        cx.notify();
    }

    pub(super) fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        self.request_menu = None;
        self.duplicate_version = None;
        self.activity_panel
            .update(cx, |panel, _| panel.clear_popovers());
        self.tab_menu = None;
        self.directory_settings = None;
        self.tree_delete = None;
        if matches!(
            self.page,
            crate::Page::Proxies
                | crate::Page::Plugins
                | crate::Page::Environments
                | crate::Page::Mcp
        ) {
            self.page = crate::Page::Requests;
        }
        if index >= self.workspace.len() {
            return;
        }
        if !self.workspace.is_empty() {
            self.capture_draft(cx);
        }
        self.park_websocket(cx);
        if self.sending.take().is_some() {
            self.push_trace("切换请求，已取消等待中的请求", cx);
        }
        self.trace_started = None;
        self.tree_menu = None;
        self.cancel_request_name(cx);
        self.active = index;
        if let Some(collection) = self.workspace.collections.iter().position(|collection| {
            collection.collection == self.workspace.entries[index].request.collection
        }) {
            if self.current_collection != collection {
                self.group_edit = None;
                self.group_error = None;
            }
            self.current_collection = collection;
            self.current_directory = self.workspace.entries[index].request.group.clone();
            let mut path = self.current_directory.as_str();
            loop {
                self.collapsed_directories
                    .remove(&(collection, path.to_owned()));
                if path.is_empty() {
                    break;
                }
                path = RequestGroups::parent(path);
            }
        }
        self.sync_request_preview(cx);
        self.sync_groups(cx);
        if !self.tabs.contains(&index) {
            self.tabs.push(index);
        }
        let draft = self.workspace.entries[index].request.draft.clone();
        self.config = if matches!(draft.method.as_str(), "POST" | "PUT" | "PATCH" | "WS") {
            3
        } else {
            0
        };
        self.load(&draft, cx);
        self.restore_response(cx);
        self.error = None;
        self.unpark_websocket(cx);
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.shared_request_editor(self.active) {
            editor.update(cx, |editor, cx| editor.save(cx));
            return;
        }
        if self.curl.read(cx).is_open() {
            return;
        }
        if self.activity_panel.read(cx).has_version_tag_edit() {
            self.activity_panel
                .update(cx, |panel, cx| panel.commit_version_tag(cx));
            return;
        }
        if let Some(editor) = self.directory_settings.clone() {
            editor.update(cx, |editor, cx| editor.save(cx));
            return;
        }
        if self.workspace.is_empty() {
            return;
        }
        let draft = self.snapshot(cx);
        self.duplicate_version = None;
        let request = &self.workspace.entries[self.active].request;
        if let Some(index) = self.matching_version(self.active, &draft) {
            let record = &request.versions[index];
            self.duplicate_version = Some(version_history::DuplicateVersion {
                request_id: request.id.clone(),
                version_id: record.id.clone(),
                fingerprint: request_fingerprint::Fingerprint::new(&draft),
                focus: cx.focus_handle(),
            });
            cx.notify();
            return;
        }
        self.append_version(self.active, draft, model::VersionSource::Manual);
        self.notice = "已保存新版本".into();
        self.activity = 0;
        self.show_activity = true;
        cx.notify();
    }

    pub(super) fn add_request(&mut self, cx: &mut Context<Self>) {
        self.add_request_to(self.current_directory.clone(), cx);
    }

    pub(super) fn add_request_to(&mut self, group: String, cx: &mut Context<Self>) {
        if self.workspace.collections.is_empty() {
            self.group_edit = Some(GroupEdit::CreateCollection);
            self.group_error = None;
            cx.notify();
            return;
        }
        let draft = self.workspace.collections[self.current_collection].request_defaults(&group);
        if !self.workspace.collections[self.current_collection].contains(&group) {
            return;
        }
        let title = format!("新建请求 {}", self.workspace.len() + 1);
        let i = self
            .workspace
            .create_request(
                self.current_collection,
                &group,
                &title,
                draft,
                Default::default(),
            )
            .expect("validated collection and directory");
        self.current_versions.push(0);
        if i == 0 {
            self.load(&self.workspace.entries[0].request.draft.clone(), cx);
        }
        self.choose(i, cx);
    }

    pub(super) fn delete_request(&mut self, index: usize, cx: &mut Context<Self>) {
        self.request_menu = None;
        if let Some(request) = self.workspace.request(index) {
            if let Some(shared) = self.request_editors.remove(&request.id) {
                shared
                    .editor
                    .update(cx, |editor, cx| editor.detach_request_window(cx));
            }
        }
        self.duplicate_version = None;
        self.activity_panel
            .update(cx, |panel, _| panel.clear_popovers());
        self.tree_delete = None;
        if index >= self.workspace.len() {
            return;
        }
        self.cancel_request_name(cx);
        self.capture_draft(cx);
        if index != self.active {
            self.park_websocket(cx);
        }
        let deleted_id = self.workspace.entries[index].request.id.clone();
        self.background_tasks.ws_background.remove(&deleted_id);
        // Any removal changes captured indices in a pending response task.
        if self.sending.take().is_some() {
            self.push_trace("删除请求，已取消等待中的请求", cx);
        }
        self.trace_started = None;
        let removed_active = index == self.active;
        self.workspace.storage_dirty = true;
        let name = self
            .workspace
            .delete_request(index)
            .expect("validated request index")
            .name;
        self.current_versions.remove(index);
        self.tabs = self
            .tabs
            .iter()
            .filter_map(|&i| {
                if i == index {
                    None
                } else {
                    Some(i - usize::from(i > index))
                }
            })
            .collect();
        self.selected_history = self
            .selected_history
            .and_then(|(i, record)| (i != index).then(|| (i - usize::from(i > index), record)));
        if self.workspace.is_empty() {
            self.active = 0;
        } else if removed_active {
            self.active = self
                .tabs
                .first()
                .copied()
                .unwrap_or(index.min(self.workspace.len() - 1));
            if !self.tabs.contains(&self.active) {
                self.tabs.push(self.active);
            }
            self.load(
                &self.workspace.entries[self.active].request.draft.clone(),
                cx,
            );
            self.config = 0;
        } else if self.active > index {
            self.active -= 1;
        }
        if removed_active {
            self.restore_response(cx);
            self.error = None;
        }
        self.unpark_websocket(cx);
        self.sync_request_preview(cx);
        self.sync_groups(cx);
        self.notice = format!("已删除请求 {name}");
        self.persist(cx);
        cx.notify();
    }
}
