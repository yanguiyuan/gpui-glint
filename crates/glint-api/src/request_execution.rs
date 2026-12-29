//! HTTP request execution, cancellation, streaming, and trace recording.

use super::*;

impl Workbench {
    pub(super) fn start_presigned_upload(
        &mut self,
        entry: plugins::PresignedUploadEntry,
        cx: &mut Context<Self>,
    ) {
        if self.sending.is_some()
            || self.ws.read(cx).active
            || self.curl.read(cx).is_open()
            || self.directory_settings.is_some()
            || self.workspace.is_empty()
        {
            return;
        }
        let algorithm = entry.spec.checksum_algorithm;
        let prompt = format!("选择要上传的文件 · {}", entry.title);
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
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
                    .spawn(async move { presigned_upload::inspect_file(path, algorithm) })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(meta)) => {
                    let existing = this
                        .request_config
                        .read(cx)
                        .body
                        .read(cx)
                        .content()
                        .to_owned();
                    match presigned_upload::merge_request_body(
                        &existing,
                        &entry.spec.request_fields,
                        &meta,
                    ) {
                        Ok(merged) => {
                            this.request_config.update(cx, |cfg, cx| {
                                cfg.body_format = BodyFormat::Raw;
                                cfg.body
                                    .update(cx, |editor, cx| editor.set_content(merged, cx));
                            });
                            this.presigned_upload_status = Some(presigned_upload::UploadStatus {
                                request_id: this.workspace.entries[this.active].request.id.clone(),
                                title: entry.title.clone(),
                                file_name: meta.file_name.clone(),
                                file_size: meta.file_size,
                                state: presigned_upload::UploadPhase::Uploading,
                            });
                            this.send_with_presigned_upload(
                                Some(presigned_upload::PendingUpload {
                                    title: entry.title,
                                    spec: entry.spec,
                                    file: meta,
                                }),
                                cx,
                            );
                        }
                        Err(error) => {
                            this.notice = error.clone();
                            this.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("无法生成上传请求体")
                                        .kind(ToastKind::Error)
                                        .description(error)
                                        .duration(Some(std::time::Duration::from_secs(8))),
                                    cx,
                                );
                            });
                            cx.notify();
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = format!("读取文件失败：{error}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("无法读取待上传文件")
                                .kind(ToastKind::Error)
                                .description(error)
                                .duration(Some(std::time::Duration::from_secs(8))),
                            cx,
                        );
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn send(&mut self, cx: &mut Context<Self>) {
        self.send_with_presigned_upload(None, cx);
    }

    fn send_with_presigned_upload(
        &mut self,
        presigned: Option<presigned_upload::PendingUpload>,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.shared_request_editor(self.active) {
            editor.update(cx, |editor, cx| editor.send(cx));
            return;
        }
        if self.curl.read(cx).is_open() {
            return;
        }
        if self.directory_settings.is_some() {
            return;
        }
        if self.workspace.is_empty() {
            return;
        }
        if self.ws.read(cx).active {
            self.disconnect_websocket(cx);
            return;
        }
        if self.sending.take().is_some() {
            self.push_trace("已取消请求", cx);
            self.trace_started = None;
            self.notice = "已取消请求".into();
            cx.notify();
            return;
        }
        if self.oauth_before_send(cx) {
            return;
        }
        if self.snapshot(cx).method == "WS" {
            self.connect_websocket(cx);
            return;
        }
        self.workspace.entries[self.active].sent_curl = None;
        let mut draft = self.snapshot(cx);
        if let Err(error) = self.resolve_request_auth(&mut draft) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        let extraction_collection = self
            .workspace
            .collections
            .iter()
            .find(|c| c.collection == self.workspace.entries[self.active].request.collection)
            .map(|c| c.id.clone())
            .unwrap_or_default();
        let environment_index = self.selected_environment(cx);
        let environment_name = self.environment_name(environment_index).to_owned();
        self.trace_started = Some(Instant::now());
        self.workspace.entries[self.active].traces.clear();
        self.push_trace(
            format!("准备 {} 请求 · {}", draft.method, environment_name),
            cx,
        );
        self.response_view
            .update(cx, |panel, cx| panel.clear_for_send(cx));
        self.response_json = None;
        self.sync_extractor_cells(cx);
        self.response_data = None;
        self.status = None;
        self.error = None;
        let proxy = self.effective_proxy(environment_index);
        let variables = self.active_environment_values(cx);
        let refresh = if draft.triggers.iter().any(|r| r.enabled) {
            let collection = self.workspace.entries[self.active]
                .request
                .collection
                .clone();
            let local = self
                .workspace
                .collections
                .iter()
                .find(|c| c.collection == collection)
                .and_then(|c| c.environments.get(&environment_name))
                .cloned()
                .unwrap_or_default();
            let requests = self
                .request_config
                .read(cx)
                .trigger_requests
                .clone()
                .unwrap_or_else(|| self.workspace.requests_vec())
                .into_iter()
                .map(|mut request| {
                    request.draft.plugins = self.enabled_before_actions(&request.draft.plugins, cx);
                    request
                })
                .collect();
            let global = self
                .workspace
                .merged_trigger_global_variables(environment_index, Some(&collection));
            Some(triggers::TriggerContext {
                collections: self.workspace.collections.clone(),
                requests,
                collection,
                local,
                files: variables.clone(),
                global,
                proxy: proxy.clone(),
                catalog: self.plugin_host.read(cx).catalog().to_vec(),
                completed: vec![],
            })
        } else {
            None
        };
        let request = if refresh.is_some() {
            None
        } else {
            let request = match PreparedRequest::new(&draft, &variables)
                .and_then(|request| self.oauth_attach(request, &draft, cx))
                .and_then(|request| request.with_proxy(&proxy))
                .and_then(|request| {
                    plugins::validate_variables(
                        &self.enabled_before_actions(&draft.plugins, cx),
                        self.plugin_host.read(cx).catalog(),
                        &variables,
                    )?;
                    Ok(request)
                }) {
                Ok(request) => request,
                Err(error) => {
                    self.push_trace(format!("校验失败：{error}"), cx);
                    self.trace_started = None;
                    self.request_error_toast("无法发送请求", &environment_name, &error, cx);
                    self.error = Some(error);
                    self.notice = "请求配置有误".into();
                    cx.notify();
                    return;
                }
            };
            self.workspace.entries[self.active].sent_request = Some(request.preview.clone());
            self.sync_request_preview(cx);
            Some(request)
        };
        self.push_trace(
            if refresh.is_some() {
                "检查变量过期刷新规则"
            } else {
                "URL、环境变量与请求头校验通过"
            },
            cx,
        );
        if draft
            .cookies
            .iter()
            .any(|p| p.enabled && !p.key.trim().is_empty())
        {
            self.push_trace("已合并 Cookie 覆盖表格到请求头", cx);
        }
        self.push_trace(
            if draft.plugins.iter().any(|action| action.enabled) {
                "执行发送前动作"
            } else {
                "准备发送 HTTP 请求"
            },
            cx,
        );
        self.workspace.entries[self.active].request.draft = draft.clone();
        self.notice = "正在发送 HTTP 请求".into();
        let index = self.active;
        let request_id = self.workspace.entries[index].request.id.clone();
        let skip_tls_verification = draft.skip_tls_verification;
        let upload_proxy = proxy.clone();
        let started = Instant::now();
        let plugin_ids = self.enabled_before_actions(&draft.plugins, cx);
        let (plugin_catalog, plugin_settings, plugin_sessions) = {
            let host = self.plugin_host.read(cx);
            (
                host.catalog().to_vec(),
                host.settings().clone(),
                host.sessions().clone(),
            )
        };
        let plugin_proxy_url = proxy.enabled.then(|| proxy.url.clone());
        let plugin_proxy_skip_tls = proxy.enabled && proxy.skip_tls_verification;
        let plugin_variables = variables.clone();
        let refresh_draft = draft.clone();
        let refresh_request_id = request_id.clone();
        let refresh_collection_id = extraction_collection.clone();
        self.sending = Some(cx.spawn(async move |this, cx| {
            let refreshed = if let Some(mut refresh) = refresh {
                let root = refresh_request_id.clone();
                let outcome = cx
                    .background_executor()
                    .spawn(async move {
                        let result = refresh.run(&refresh_draft, vec![root]).await;
                        result.map(|_| refresh.completed)
                    })
                    .await;
                match outcome {
                    Ok(completed) => this
                        .update(cx, |this, cx| {
                            this.with_request_executor(&refresh_request_id, cx, |this, cx| {
                                let collection_name = this
                                    .workspace
                                    .collections
                                    .iter()
                                    .find(|c| c.id == refresh_collection_id)
                                    .map(|c| c.collection.clone())
                                    .ok_or("刷新请求所属集合已不存在")?;
                                for (name, environment, names) in completed {
                                    let local = this.scoped_environment_mut(
                                        environment_index,
                                        Some(&collection_name),
                                    )?;
                                    for name in &names {
                                        let value = environment
                                            .variables
                                            .iter()
                                            .find(|v| &v.name == name)
                                            .ok_or("刷新变量不存在")?;
                                        let id = local
                                            .variables
                                            .iter()
                                            .find(|v| v.name == value.name)
                                            .map(|v| v.id);
                                        let id = local.save(
                                            id,
                                            &value.name,
                                            &value.value,
                                            value.secret,
                                        )?;
                                        local
                                            .variables
                                            .iter_mut()
                                            .find(|v| v.id == id)
                                            .unwrap()
                                            .expires_at = value.expires_at;
                                    }
                                    this.merge_extracted_variables(
                                        environment_index,
                                        &collection_name,
                                        &names,
                                        cx,
                                    );
                                    this.sync_reference_inputs(cx);
                                    this.push_trace(format!("前置刷新完成 · {name}"), cx);
                                }
                                let mut variables = this.environment_values(
                                    environment_index,
                                    Some(&this.workspace.entries[this.active].request.collection),
                                );
                                // Keep file bytes and metadata consistent with the prerequisite requests.
                                variables.share_files_from(&plugin_variables);
                                let prepared = PreparedRequest::new(&draft, &variables)
                                    .and_then(|r| this.oauth_attach(r, &draft, cx))
                                    .and_then(|r| r.with_proxy(&proxy))?;
                                plugins::validate_variables(
                                    &plugin_ids,
                                    &plugin_catalog,
                                    &variables,
                                )?;
                                Ok((prepared, variables))
                            })
                            .ok_or_else(|| "当前请求已不存在".to_owned())?
                        })
                        .map_err(|_| "当前窗口已关闭".to_owned())
                        .and_then(|r| r),
                    Err(error) => Err(format!("前置刷新失败：{error}")),
                }
            } else {
                Ok((request.unwrap(), plugin_variables))
            };
            let retry_context = refreshed.as_ref().ok().cloned();
            let mut all_session_updates: Vec<(String, String, Option<serde_json::Value>)> =
                Vec::new();
            let applied = match refreshed {
                Ok((request, variables)) => {
                    let ids = plugin_ids.clone();
                    let catalog = plugin_catalog.clone();
                    let settings = plugin_settings.clone();
                    let sessions = plugin_sessions.clone();
                    let proxy_url = plugin_proxy_url.clone();
                    cx.background_executor()
                        .spawn(async move {
                            plugins::apply_with_context(
                                request,
                                &ids,
                                &catalog,
                                &variables,
                                &plugins::ApplyContext {
                                    plugin_settings: &settings,
                                    sessions: &sessions,
                                    auth_expired: false,
                                    skip_tls_verification,
                                    proxy_url: proxy_url.as_deref(),
                                    proxy_skip_tls_verification: plugin_proxy_skip_tls,
                                },
                            )
                        })
                        .await
                }
                Err(error) => Err(error),
            };
            let failure_title = if applied.is_ok() {
                "请求失败"
            } else {
                "无法发送请求"
            };
            let mut refresh_policy = None;
            let mut result = match applied {
                Ok(outcome) => {
                    refresh_policy = outcome.refresh_policy;
                    all_session_updates.extend(outcome.session_updates);
                    let request = outcome.request;
                    let _ = this.update(cx, |this, cx| {
                        this.with_request_executor(&request_id, cx, |this, cx| {
                            let index = this.active;
                            this.push_trace("发送 HTTP 请求，等待服务器响应", cx);
                            this.workspace.entries[index].sent_request =
                                Some(request.preview.clone());
                            this.workspace.entries[index].sent_curl = request.to_curl().ok();
                            if this.active == index {
                                this.sync_request_preview(cx);
                            }
                            cx.notify();
                        });
                    });
                    let (progress, updates) = async_channel::bounded(1);
                    let execution = cx
                        .background_executor()
                        .spawn(http::execute_stream(request, Some(progress)));
                    while let Ok(response) = updates.recv().await {
                        if this
                            .update(cx, |this, cx| {
                                this.with_request_executor(&request_id, cx, |this, cx| {
                                    this.apply_stream_response(this.active, response, cx)
                                })
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    execution.await
                }
                Err(error) => Err(error),
            };
            if let Ok(ref response) = result
                && !response.is_event_stream()
                && refresh_policy
                    .as_ref()
                    .is_some_and(|policy| policy.matches(response.status, &response.text))
                && let Some((base_request, variables)) = retry_context
            {
                let _ = this.update(cx, |this, cx| {
                    this.with_request_executor(&request_id, cx, |this, cx| {
                        this.push_trace("检测到登录态失效，正在自动刷新凭证并重试", cx);
                    });
                });
                let mut retry_sessions = plugin_sessions.clone();
                for (plugin_id, key, val) in &all_session_updates {
                    let entry = retry_sessions.entry(plugin_id.clone()).or_default();
                    match val {
                        Some(v) => {
                            entry.insert(key.clone(), v.clone());
                        }
                        None => {
                            entry.remove(key);
                        }
                    }
                }
                let retry_applied = cx
                    .background_executor()
                    .spawn(async move {
                        plugins::apply_with_context(
                            base_request,
                            &plugin_ids,
                            &plugin_catalog,
                            &variables,
                            &plugins::ApplyContext {
                                plugin_settings: &plugin_settings,
                                sessions: &retry_sessions,
                                auth_expired: true,
                                skip_tls_verification,
                                proxy_url: plugin_proxy_url.as_deref(),
                                proxy_skip_tls_verification: plugin_proxy_skip_tls,
                            },
                        )
                    })
                    .await;
                result = match retry_applied {
                    Ok(outcome) => {
                        all_session_updates.extend(outcome.session_updates);
                        let retry_request = outcome.request;
                        let _ = this.update(cx, |this, cx| {
                            this.with_request_executor(&request_id, cx, |this, cx| {
                                let index = this.active;
                                this.push_trace("凭证已刷新，重新发送 HTTP 请求", cx);
                                this.workspace.entries[index].sent_request =
                                    Some(retry_request.preview.clone());
                                this.workspace.entries[index].sent_curl =
                                    retry_request.to_curl().ok();
                                if this.active == index {
                                    this.sync_request_preview(cx);
                                }
                                cx.notify();
                            });
                        });
                        let (progress, updates) = async_channel::bounded(1);
                        let execution = cx
                            .background_executor()
                            .spawn(http::execute_stream(retry_request, Some(progress)));
                        while let Ok(response) = updates.recv().await {
                            if this
                                .update(cx, |this, cx| {
                                    this.with_request_executor(&request_id, cx, |this, cx| {
                                        this.apply_stream_response(this.active, response, cx)
                                    })
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        execution.await
                    }
                    Err(error) => Err(error),
                };
            }
            let elapsed_ms = started.elapsed().as_millis();
            let mut next_upload: Option<(
                presigned_upload::PendingUpload,
                presigned_upload::UploadTarget,
            )> = None;
            let _ = this.update(cx, |this, cx| {
                this.with_request_executor(&request_id, cx, |this, cx| {
                    for (plugin_id, key, val) in all_session_updates {
                        let _ = this.plugin_host.update(cx, |host, cx| {
                            host.set_plugin_session(&plugin_id, &key, val.as_ref(), cx)
                        });
                    }
                    let index = this.active;
                    let (label, detail) = match &result {
                        Ok(response) => (
                            status_label(response.status),
                            format!(
                                "{elapsed_ms} ms · {} · {} B",
                                environment_name, response.bytes
                            ),
                        ),
                        Err(error) => ("请求失败".into(), format!("{elapsed_ms} ms · {error}")),
                    };
                    if let Ok(response) = &result {
                        this.push_trace(
                            format!(
                                "收到响应 · {} · {} B",
                                status_label(response.status),
                                response.bytes
                            ),
                            cx,
                        );
                    }
                    let extraction = result
                        .as_ref()
                        .ok()
                        .filter(|response| !response.is_event_stream())
                        .map(|response| {
                            this.apply_extractors_for_id(
                                &draft,
                                environment_index,
                                &extraction_collection,
                                response,
                                cx,
                            )
                        });
                    this.workspace.storage_dirty = true;
                    this.prepend_history(
                        index,
                        Record {
                            id: crate::model::new_id(),
                            tag: String::new(),
                            source: Default::default(),
                            environment_name: Some(environment_name),
                            draft,
                            label,
                            detail,
                            time: record_time(),
                            elapsed_ms: Some(elapsed_ms),
                            exchange: Some(model::Exchange {
                                websocket_connected: false,
                                websocket_events: vec![],
                                curl: this.workspace.entries[index].sent_curl.clone(),
                                response: result.as_ref().ok().cloned().or_else(|| {
                                    this.response_data
                                        .clone()
                                        .filter(HttpResponse::is_event_stream)
                                }),
                                error: result.as_ref().err().cloned(),
                                preview: this.workspace.entries[index].sent_request.clone(),
                                traces: vec![],
                            }),
                        },
                        cx,
                    );
                    match result {
                        Ok(response) => {
                            this.push_trace(
                                if response.status < 400 {
                                    "请求完成"
                                } else {
                                    "请求完成 · HTTP 错误状态"
                                },
                                cx,
                            );
                            this.workspace.entries[index].response = Some(response.clone());
                            this.status = Some(response.status);
                            this.response_json = response.json.clone();
                            this.response_data = Some(response.clone());
                            this.update_response(cx);
                            this.notice = match extraction {
                                Some(Ok(count)) if count > 0 => {
                                    format!("请求完成 · 已提取 {count} 个环境变量")
                                }
                                Some(Err(error)) => format!("请求完成 · 后置动作失败：{error}"),
                                _ => "请求完成".into(),
                            };
                            if let Some(pending) = presigned.clone() {
                                if response.status >= 400 {
                                    let message = format!(
                                        "获取预签名上传地址失败（HTTP {}）",
                                        response.status
                                    );
                                    this.push_trace(format!("预签名上传中止：{message}"), cx);
                                    this.presigned_upload_status =
                                        Some(presigned_upload::UploadStatus {
                                            request_id: request_id.clone(),
                                            title: pending.title,
                                            file_name: pending.file.file_name,
                                            file_size: pending.file.file_size,
                                            state: presigned_upload::UploadPhase::Failed(
                                                message.clone(),
                                            ),
                                        });
                                    this.notice = message;
                                } else if let Some(json) = response.json.as_ref() {
                                    match presigned_upload::parse_upload_target(
                                        json,
                                        &pending.spec.response,
                                    ) {
                                        Ok(target) => {
                                            this.push_trace(
                                                format!(
                                                    "预签名获取成功，开始 {} 上传 · {} ({})",
                                                    target.method,
                                                    pending.file.file_name,
                                                    presigned_upload::format_file_size(
                                                        pending.file.file_size
                                                    )
                                                ),
                                                cx,
                                            );
                                            this.notice = format!(
                                                "正在上传文件 · {}",
                                                pending.file.file_name
                                            );
                                            next_upload = Some((pending, target));
                                        }
                                        Err(error) => {
                                            this.push_trace(
                                                format!("解析预签名上传地址失败：{error}"),
                                                cx,
                                            );
                                            this.presigned_upload_status =
                                                Some(presigned_upload::UploadStatus {
                                                    request_id: request_id.clone(),
                                                    title: pending.title,
                                                    file_name: pending.file.file_name,
                                                    file_size: pending.file.file_size,
                                                    state: presigned_upload::UploadPhase::Failed(
                                                        error.clone(),
                                                    ),
                                                });
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("无法解析预签名上传地址")
                                                        .kind(ToastKind::Error)
                                                        .description(error.clone())
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(10),
                                                        )),
                                                    cx,
                                                );
                                            });
                                            this.notice = format!("快速上传失败：{error}");
                                        }
                                    }
                                } else {
                                    let message =
                                        "第一步响应不是有效 JSON，无法提取上传地址".to_owned();
                                    this.push_trace(format!("预签名上传中止：{message}"), cx);
                                    this.presigned_upload_status =
                                        Some(presigned_upload::UploadStatus {
                                            request_id: request_id.clone(),
                                            title: pending.title,
                                            file_name: pending.file.file_name,
                                            file_size: pending.file.file_size,
                                            state: presigned_upload::UploadPhase::Failed(
                                                message.clone(),
                                            ),
                                        });
                                    this.notice = message;
                                }
                            }
                        }
                        Err(error) => {
                            let environment = this.workspace.entries[index].request.history[0]
                                .environment_name
                                .clone()
                                .unwrap_or_default();
                            this.request_error_toast(failure_title, &environment, &error, cx);
                            this.push_trace(format!("请求失败：{error}"), cx);
                            if let Some(pending) = presigned.clone() {
                                this.presigned_upload_status =
                                    Some(presigned_upload::UploadStatus {
                                        request_id: request_id.clone(),
                                        title: pending.title,
                                        file_name: pending.file.file_name,
                                        file_size: pending.file.file_size,
                                        state: presigned_upload::UploadPhase::Failed(error.clone()),
                                    });
                            }
                            this.error = Some(error);
                            if !this
                                .response_data
                                .as_ref()
                                .is_some_and(HttpResponse::is_event_stream)
                            {
                                this.workspace.entries[index].response = None;
                                this.response_data = None;
                                this.response_json = None;
                                this.status = None;
                            }
                            this.update_response(cx);
                            this.notice = "请求失败".into();
                        }
                    }
                    let traces = this.workspace.entries[index].traces.clone();
                    this.workspace.entries[index].request.history[0]
                        .exchange
                        .as_mut()
                        .unwrap()
                        .traces = traces;
                    if next_upload.is_none() {
                        this.trace_started = None;
                        this.sending = None;
                    }
                    cx.notify();
                });
            });
            if let Some((pending, target)) = next_upload {
                let result_label = pending.spec.result_label().to_owned();
                let result_value = target.result_value.clone();
                let upload_skip_tls = skip_tls_verification
                    || (upload_proxy.enabled && upload_proxy.skip_tls_verification);
                let upload_proxy = upload_proxy.enabled.then_some(upload_proxy);
                let upload_result = cx
                    .background_executor()
                    .spawn(http::execute_file_upload(
                        target.method,
                        target.url,
                        target.headers,
                        pending.file.path.clone(),
                        pending.file.file_size,
                        upload_skip_tls,
                        upload_proxy,
                    ))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.with_request_executor(&request_id, cx, |this, cx| {
                        let index = this.active;
                        match upload_result {
                            Ok(response) if response.status < 400 => {
                                let trace_msg = match &result_value {
                                    Some(value) => format!(
                                        "文件上传完成 · {} · {result_label} = {value}",
                                        status_label(response.status)
                                    ),
                                    None => {
                                        format!("文件上传完成 · {}", status_label(response.status))
                                    }
                                };
                                this.push_trace(trace_msg, cx);
                                if let Some(value) = &result_value {
                                    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                                }
                                let description = match &result_value {
                                    Some(value) => format!(
                                        "{}（{}）\n已复制 {result_label}：{value}",
                                        pending.file.file_name,
                                        presigned_upload::format_file_size(pending.file.file_size)
                                    ),
                                    None => format!(
                                        "{}（{}）· HTTP {}",
                                        pending.file.file_name,
                                        presigned_upload::format_file_size(pending.file.file_size),
                                        response.status
                                    ),
                                };
                                this.toasts.update(cx, |host, cx| {
                                    host.push(
                                        Toast::new("快速上传完成")
                                            .kind(ToastKind::Success)
                                            .description(description)
                                            .duration(Some(std::time::Duration::from_secs(8))),
                                        cx,
                                    );
                                });
                                this.notice = match &result_value {
                                    Some(_) => format!("快速上传完成 · 已复制 {result_label}"),
                                    None => format!("快速上传完成 · {}", pending.file.file_name),
                                };
                                this.presigned_upload_status =
                                    Some(presigned_upload::UploadStatus {
                                        request_id: request_id.clone(),
                                        title: pending.title,
                                        file_name: pending.file.file_name,
                                        file_size: pending.file.file_size,
                                        state: presigned_upload::UploadPhase::Succeeded {
                                            status: response.status,
                                            result_label,
                                            result_value,
                                        },
                                    });
                            }
                            Ok(response) => {
                                let detail = response.text.trim();
                                let message = if detail.is_empty() {
                                    format!("上传接口返回 HTTP {}", response.status)
                                } else {
                                    let snippet: String = detail.chars().take(180).collect();
                                    format!("上传接口返回 HTTP {}：{snippet}", response.status)
                                };
                                this.push_trace(format!("文件上传失败：{message}"), cx);
                                this.toasts.update(cx, |host, cx| {
                                    host.push(
                                        Toast::new("文件上传失败")
                                            .kind(ToastKind::Error)
                                            .description(message.clone())
                                            .duration(Some(std::time::Duration::from_secs(10))),
                                        cx,
                                    );
                                });
                                this.notice = format!("文件上传失败 · HTTP {}", response.status);
                                this.presigned_upload_status =
                                    Some(presigned_upload::UploadStatus {
                                        request_id: request_id.clone(),
                                        title: pending.title,
                                        file_name: pending.file.file_name,
                                        file_size: pending.file.file_size,
                                        state: presigned_upload::UploadPhase::Failed(message),
                                    });
                            }
                            Err(error) => {
                                this.push_trace(format!("文件上传失败：{error}"), cx);
                                this.toasts.update(cx, |host, cx| {
                                    host.push(
                                        Toast::new("文件上传失败")
                                            .kind(ToastKind::Error)
                                            .description(error.clone())
                                            .duration(Some(std::time::Duration::from_secs(10))),
                                        cx,
                                    );
                                });
                                this.notice = format!("文件上传失败：{error}");
                                this.presigned_upload_status =
                                    Some(presigned_upload::UploadStatus {
                                        request_id: request_id.clone(),
                                        title: pending.title,
                                        file_name: pending.file.file_name,
                                        file_size: pending.file.file_size,
                                        state: presigned_upload::UploadPhase::Failed(error),
                                    });
                            }
                        }
                        let traces = this.workspace.entries[index].traces.clone();
                        if let Some(exchange) = this.workspace.entries[index]
                            .request
                            .history
                            .first_mut()
                            .and_then(|record| record.exchange.as_mut())
                        {
                            exchange.traces = traces;
                        }
                        this.trace_started = None;
                        this.sending = None;
                        cx.notify();
                    });
                });
            }
        }));
        self.background_tasks(cx);
        cx.notify();
    }

    pub(super) fn request_error_toast(
        &mut self,
        title: &str,
        environment: &str,
        error: &str,
        cx: &mut Context<Self>,
    ) {
        self.toasts.update(cx, |host, cx| {
            host.push(
                Toast::new(title.to_owned())
                    .kind(ToastKind::Error)
                    .description(format!("环境：{environment}\n{error}"))
                    .duration(Some(std::time::Duration::from_secs(10))),
                cx,
            );
        });
    }

    pub(super) fn push_trace(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.workspace.storage_dirty = true;
        self.workspace.entries[self.active].traces.push(TraceEntry {
            elapsed_ms: self
                .trace_started
                .map(|start| start.elapsed().as_millis())
                .unwrap_or(0),
            message: message.into(),
        });
        cx.notify();
    }

    pub(super) fn apply_stream_response(
        &mut self,
        index: usize,
        response: HttpResponse,
        cx: &mut Context<Self>,
    ) {
        let first = !self
            .response_data
            .as_ref()
            .is_some_and(HttpResponse::is_event_stream);
        self.workspace.entries[index].response = Some(response.clone());
        self.status = Some(response.status);
        self.response_json = None;
        self.response_data = Some(response);
        if first {
            self.push_trace("收到 SSE 响应，开始持续接收事件", cx);
            self.update_response(cx);
        } else {
            let content = self.response_content(cx);
            self.response_view
                .update(cx, |panel, cx| panel.update_stream_content(content, cx));
        }
        self.notice = "SSE 接收中 · 点击取消可断开 · 显示最近 1 MiB".into();
        cx.notify();
    }
}
