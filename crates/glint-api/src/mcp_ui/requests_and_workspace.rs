use super::super::*;
use super::{McpOutcome, encode, flag, name, optional_text, record_summary, text};
use crate::workspace_service::patch_draft;
use serde_json::{Value, json};

impl Workbench {
    pub(super) fn mcp_call_requests_and_workspace(
        &mut self,
        operation: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<McpOutcome, String> {
        let value = match operation {
            "mcp_history_list" => {
                let success = match args["outcome"].as_str() {
                    Some("success") => Some(true),
                    Some("error") => Some(false),
                    _ => None,
                };
                let page = self.workspace.storage.mcp_call_page(
                    optional_text(&args, "query"),
                    success,
                    args["before_id"].as_i64(),
                    args["limit"].as_u64().unwrap_or(100) as usize,
                )?;
                json!({"total":page.total,"has_more":page.has_more,"next_before_id":page.rows.last().map(|r|r.id),"calls":page.rows.iter().map(|r|json!({"id":r.id,"date":r.date(),"time":r.time(),"started_at_ms":r.started_at_ms,"client":r.client,"rpc_id":r.rpc_id,"tool":r.tool,"success":r.success,"duration_ms":r.duration_ms})).collect::<Vec<_>>()})
            }
            "mcp_history_get" => serde_json::to_value(
                self.workspace
                    .storage
                    .mcp_call_record(args["id"].as_i64().ok_or("调用 ID 无效")?)?,
            )
            .map_err(|e| e.to_string())?,
            "vault_list" => {
                let entries = self.vault.read(cx).environment().entries();
                let Some(entries) = entries else {
                    return Ok(McpOutcome::EarlyReturn(json!({"status":"locked","message":"请先在应用中解锁密码箱"})));
                };
                let query = optional_text(&args, "query").trim().to_lowercase();
                let filtered: Vec<_> = entries
                    .into_iter()
                    .filter(|entry| {
                        query.is_empty()
                            || [
                                &entry.id,
                                &entry.title,
                                &entry.username,
                                &entry.website,
                                &entry.env_identifier,
                                entry.env_name.as_deref().unwrap_or(""),
                            ]
                            .iter()
                            .any(|value| value.to_lowercase().contains(&query))
                    })
                    .collect();
                let total = filtered.len();
                let offset = (args["offset"].as_u64().unwrap_or(0) as usize).min(total);
                let limit = args["limit"].as_u64().unwrap_or(50) as usize;
                let end = offset.saturating_add(limit).min(total);
                json!({
                    "status": "unlocked",
                    "entries": &filtered[offset..end],
                    "total": total,
                    "next_offset": (end < total).then_some(end),
                })
            }
            "vault_get" => {
                let entry_id = text(&args, "entry_id")?;
                let include_secrets = flag(&args, "include_secrets");
                let Some(entries) = self.vault.read(cx).unlocked_entries() else {
                    return Ok(McpOutcome::EarlyReturn(json!({"status":"locked","message":"请先在应用中解锁密码箱"})));
                };
                let entry = entries
                    .into_iter()
                    .find(|entry| entry.id == entry_id)
                    .ok_or("密码箱条目不存在")?;
                let env_name = (!entry.env_identifier.is_empty())
                    .then(|| format!("GLINT_{}_PWD", entry.env_identifier.to_ascii_uppercase()));
                json!({
                    "status": "unlocked",
                    "redacted": !include_secrets,
                    "entry": {
                        "id": entry.id,
                        "title": entry.title,
                        "username": entry.username,
                        "website": entry.website,
                        "env_identifier": entry.env_identifier,
                        "env_name": env_name,
                        "password": if include_secrets { json!(entry.password) } else { json!("[REDACTED]") },
                        "notes": if include_secrets { json!(entry.notes) } else { json!("[REDACTED]") },
                        "updated_at": entry.updated_at,
                    }
                })
            }
            "workspace_get" => {
                json!({"version":updater::VERSION,"workspace_id":self.workspace.storage.workspace_id,"workspace_name":self.workspace_label(cx),"active_request_id":self.workspace.request(self.active).map(|r| &r.id),
                "selected_environment":self.environment_name(self.selected_environment(cx)),"environments":self.workspace.environment_names(),
                "collections":self.workspace.collections.iter().map(|c| json!({"name":c.collection,"directories":c.names})).collect::<Vec<_>>(),
                "requests":self.workspace.requests_iter().map(|r| json!({"id":r.id,"name":r.name,"collection":r.collection,"path":r.group,"method":r.draft.method,"url":r.draft.url})).collect::<Vec<_>>(),
                "running":!self.running_request_tasks(cx).is_empty(),"background_tasks":self.running_request_tasks(cx).into_iter().map(|(request_id,label)|json!({"request_id":request_id,"label":label})).collect::<Vec<_>>(),"notice":self.notice,"error":self.error,"storage_error":self.workspace.storage_error,"mcp_error":self.mcp_server.server_error,
                "registry_running":self.plugin_workspace.read(cx).is_registry_running()})
            }
            "workspace_export" => {
                json!({"workspace":self.mcp_workspace(cx),"redacted":!flag(&args,"include_secrets")})
            }
            "workspace_import" => {
                if !flag(&args, "replace") {
                    return Err("替换工作区必须显式设置 replace=true".into());
                }
                let mut workspace: storage::Workspace =
                    serde_json::from_value(args["workspace"].clone()).map_err(|e| e.to_string())?;
                workspace.validate()?;
                workspace.migrate_proxies();
                for (_, shared) in self.request_editors.drain() {
                    shared
                        .editor
                        .update(cx, |editor, cx| editor.detach_request_window(cx));
                }
                self.sending = None;
                self.background_tasks.ws_background.clear();
                self.ws.update(cx, |ws, _| {
                    ws.commands = None;
                    ws.active = false;
                    ws.connected = false;
                });
                let selected_environment = workspace.selected_environment;
                self.workspace.replace_from_stored(workspace);
                self.reset_proxy_profiles(cx);
                self.active = 0;
                self.current_collection = 0;
                self.current_directory.clear();
                self.tabs = if self.workspace.is_empty() {
                    vec![]
                } else {
                    vec![0]
                };
                self.current_versions = vec![0; self.workspace.len()];
                self.selected_history = None;
                self.directory_settings = None;
                self.group_edit = None;
                self.collection_tree
                    .update(cx, |tree, cx| tree.clear_all_state(cx));
                self.activity_panel
                    .update(cx, |panel, _| panel.clear_popovers());
                self.mcp_environment_options(selected_environment, cx);
                let snapshot = self.environment_snapshot(cx);
                self.variables
                    .update(cx, |view, cx| view.reset_all(snapshot, true, true, cx));
                let draft = self
                    .workspace
                    .request(0)
                    .map(|r| r.draft.clone())
                    .unwrap_or_default();
                self.load(&draft, cx);
                self.restore_response(cx);
                self.sync_request_preview(cx);
                self.error = None;
                self.trace_started = None;
                self.cancel_request_name(cx);
                self.sync_commands(cx);
                self.sync_groups(cx);
                json!({"imported_requests":self.workspace.len(),"imported_collections":self.workspace.collections.len()})
            }
            "collection_create" => {
                self.current_collection = self.workspace.create_collection(text(&args, "name")?)?;
                self.current_directory.clear();
                json!({"collection":self.workspace.collections[self.current_collection].collection})
            }
            "collection_rename" => {
                let index = self.mcp_collection(&args)?;
                let old = self.workspace.collections[index].collection.clone();
                let next = text(&args, "name")?.trim().to_owned();
                self.workspace.rename_collection(index, &next)?;
                self.variables.update(cx, |view, cx| {
                    view.rename_editing_collection(&old, &next, cx);
                });
                self.directory_settings = None;
                self.sync_commands(cx);
                json!({"collection":next})
            }
            "collection_delete" => {
                self.mcp_idle()?;
                let index = self.mcp_collection(&args)?;
                let old = self.workspace.collections[index].collection.clone();
                let indices = self
                    .workspace
                    .requests_iter()
                    .enumerate()
                    .filter_map(|(i, r)| (r.collection == old).then_some(i))
                    .collect::<Vec<_>>();
                if !indices.is_empty() && !flag(&args, "delete_requests") {
                    return Err("集合非空，请显式设置 delete_requests=true".into());
                }
                for i in indices.into_iter().rev() {
                    self.delete_request(i, cx);
                }
                self.workspace.collections.remove(index);
                if self.variables.read(cx).editing_collection() == Some(old.as_str()) {
                    let snapshot = self.environment_snapshot(cx);
                    self.variables
                        .update(cx, |view, cx| view.reset_all(snapshot, true, false, cx));
                }
                self.directory_settings = None;
                self.collection_tree
                    .update(cx, |tree, cx| tree.expand_all(cx));
                self.current_collection = 0;
                self.current_directory.clear();
                json!({"deleted":old})
            }
            "directory_create" | "directory_rename" | "directory_delete" => {
                let c = self.mcp_collection(&args)?;
                self.directory_settings = None;
                match operation {
                    "directory_create" => {
                        let path = self.workspace.create_directory(
                            c,
                            optional_text(&args, "parent"),
                            text(&args, "name")?,
                        )?;
                        json!({"path":path})
                    }
                    "directory_rename" => {
                        let old = text(&args, "path")?;
                        self.workspace
                            .rename_directory(c, old, text(&args, "name")?)?;
                        self.current_directory.clear();
                        self.collection_tree
                            .update(cx, |tree, cx| tree.expand_all(cx));
                        json!({"renamed":true})
                    }
                    _ => {
                        let path = text(&args, "path")?;
                        self.workspace.delete_directory(c, path)?;
                        self.current_directory.clear();
                        self.collection_tree
                            .update(cx, |tree, cx| tree.expand_all(cx));
                        json!({"deleted":path,"requests_preserved":true})
                    }
                }
            }
            "directory_defaults_get" | "directory_defaults_set" => {
                let c = self.mcp_collection(&args)?;
                let path = optional_text(&args, "path");
                if !self.workspace.collections[c].contains(path) {
                    return Err("目录不存在".into());
                }
                if operation.ends_with("set") {
                    let sections = serde_json::from_value(args["sections"].clone())
                        .map_err(|e| e.to_string())?;
                    let mut draft = patch_draft(&Draft::default(), &args["draft"])?;
                    if let Some(bindings) = args["plugin_bindings"].as_array() {
                        draft.plugins = self.mcp_plugin_bindings(bindings, cx)?;
                    }
                    let auth_profiles = self.workspace.collections[c]
                        .defaults
                        .get(path)
                        .map(|d| d.auth_profiles.clone())
                        .unwrap_or_default();
                    self.workspace.collections[c].defaults.insert(
                        path.into(),
                        model::DirectoryDefaults {
                            sections,
                            draft,
                            auth_profiles,
                        },
                    );
                    self.directory_settings = None;
                }
                json!({"explicit":self.workspace.collections[c].defaults.get(path),"resolved":self.workspace.collections[c].request_defaults(path)})
            }
            "directory_reorder" => {
                let c = self.mcp_collection(&args)?;
                let path = optional_text(&args, "path");
                if !self.workspace.collections[c].contains(path) {
                    return Err("目录不存在".into());
                }
                let nodes = args["order"]
                    .as_array()
                    .ok_or("order 必须是数组")?
                    .iter()
                    .map(|item| self.mcp_node(item))
                    .collect::<Result<Vec<_>, String>>()?;
                let count = model::reorder_directory(
                    &mut self.workspace.collections,
                    &mut self.workspace.entries,
                    c,
                    path,
                    &nodes,
                )?;
                json!({"reordered":true,"count":count})
            }
            "tree_move" => {
                let source = self.mcp_node(&args["source"])?;
                let target = self.mcp_node(&args["target"])?;
                let placement = match text(&args, "placement")? {
                    "before" => model::Placement::Before,
                    "after" => model::Placement::After,
                    _ => model::Placement::Inside,
                };
                if !matches!((&source,&target), (model::TreeNode::Directory{path:a,..},model::TreeNode::Directory{path:b,..}) if a.is_empty()&&b.is_empty()&&placement!=model::Placement::Inside)
                {
                    model::move_node(
                        &mut self.workspace.collections.clone(),
                        &mut self.workspace.requests_vec(),
                        &source,
                        &target,
                        placement,
                    )?;
                }
                self.drop_tree_node(&source, &target, placement, cx);
                json!({"moved":true})
            }
            "request_create" | "curl_import" => {
                self.mcp_idle()?;
                let c = self.mcp_collection(&args)?;
                let path = optional_text(&args, "path");
                let title = name(text(&args, "name")?)?;
                if !self.workspace.collections[c].contains(path) {
                    return Err("目录不存在".into());
                }
                let mut draft = if operation == "curl_import" {
                    curl::parse(text(&args, "curl")?)?
                } else {
                    patch_draft(
                        &self.workspace.collections[c].request_defaults(path),
                        args.get("draft").unwrap_or(&json!({})),
                    )?
                };
                if operation == "request_create" {
                    if let Some(bindings) = args["plugin_bindings"].as_array() {
                        for binding in self.mcp_plugin_bindings(bindings, cx)? {
                            if let Some(existing) = draft
                                .plugins
                                .iter_mut()
                                .find(|p| p.id == binding.id && p.action_id == binding.action_id)
                            {
                                *existing = binding;
                            } else {
                                draft.plugins.push(binding);
                            }
                        }
                    }
                }
                self.current_collection = c;
                let index = self.workspace.create_request(
                    c,
                    path,
                    &title,
                    draft.clone(),
                    model::VersionSource::Mcp,
                )?;
                self.current_versions.push(0);
                if index == 0 {
                    self.load(&draft, cx);
                }
                self.choose(index, cx);
                self.workspace.entries[index].request.versions[0].detail =
                    "MCP 创建的初始版本".into();
                let id = self.workspace.entries[self.active].request.id.clone();
                json!({"id":id,"request_id":id,"saved":true,"version_created":true,"version":record_summary(&self.workspace.entries[self.active].request.versions[0])})
            }
            "request_get" => {
                let i = self.mcp_request_index(&args)?;
                self.workspace.request_summary(i)?
            }
            "request_update" => {
                let i = self.mcp_request_index(&args)?;
                if i == self.active {
                    self.mcp_idle()?;
                }
                let title = args
                    .get("name")
                    .map(|v| name(v.as_str().unwrap()))
                    .transpose()?;
                let draft = args
                    .get("draft")
                    .map(|patch| patch_draft(&self.workspace.entries[i].request.draft, patch))
                    .transpose()?;
                self.workspace.patch_request(i, title, draft.clone())?;
                if let Some(draft) = draft {
                    if i == self.active {
                        self.load(&draft, cx);
                    }
                }
                let id = self.workspace.entries[i].request.id.clone();
                json!({"id":id,"request_id":id})
            }
            "request_select" => {
                let i = self.mcp_request_index(&args)?;
                self.mcp_select(i, cx)?;
                let id = self.workspace.entries[i].request.id.clone();
                json!({"id":id,"request_id":id})
            }
            "request_delete" => {
                self.mcp_idle()?;
                let i = self.mcp_request_index(&args)?;
                self.delete_request(i, cx);
                json!({"deleted":true})
            }
            "request_send" => {
                let i = self.mcp_request_index(&args)?;
                if i == self.active || !self.ws.read(cx).active {
                    self.mcp_idle()?;
                }
                if self
                    .background_tasks
                    .ws_background
                    .get(&self.workspace.entries[i].request.id)
                    .is_some_and(|state| state.active)
                {
                    return Err("该请求的 WebSocket 已在后台运行".into());
                }
                let selected = args
                    .get("environment")
                    .map(|_| self.mcp_environment(&args))
                    .transpose()?;
                self.mcp_select(i, cx)?;
                if let Some(index) = selected {
                    self.mcp_environment_options(index, cx);
                }
                self.directory_settings = None;
                self.curl.update(cx, |dialog, cx| dialog.close(cx));
                self.send(cx);
                if self.sending.is_none() {
                    return Err(self.error.clone().unwrap_or_else(|| self.notice.clone()));
                }
                self.mcp_status(i, cx)
            }
            "request_cancel" => {
                let i = self.mcp_request_index(&args)?;
                if i != self.active {
                    let id = self.workspace.entries[i].request.id.clone();
                    self.with_ws_request(&id, cx, |this, cx| this.disconnect_websocket(cx))
                        .ok_or("该请求没有正在执行的操作")?;
                    return Ok(McpOutcome::EarlyReturn(self.mcp_status(i, cx)));
                }
                if self.sending.is_some() {
                    if self.ws.read(cx).active {
                        self.disconnect_websocket(cx);
                    } else {
                        self.sending = None;
                        self.trace_started = None;
                        self.push_trace("Agent 已取消请求", cx);
                        self.notice = "已取消请求".into();
                    }
                }
                self.mcp_status(i, cx)
            }
            "request_status" => {
                let i = self.mcp_request_index(&args)?;
                self.mcp_status(i, cx)
            }
            "request_preview" => {
                let i = self.mcp_request_index(&args)?;
                let source = &self.workspace.entries[i].request;
                let mut draft = source.draft.clone();
                if draft.auth_profile.is_some() {
                    self.workspace
                        .collections
                        .iter()
                        .find(|g| g.collection == source.collection)
                        .ok_or("授权所属集合不存在")?
                        .resolve_auth(&source.group, &mut draft)?;
                }
                let proxy = self.effective_proxy(self.selected_environment(cx));
                let mut request = PreparedRequest::new(
                    &draft,
                    &self.environment_values(
                        self.selected_environment(cx),
                        Some(&source.collection),
                    ),
                )?
                .with_proxy(&proxy)?;
                if draft.oauth.is_some() {
                    request = request.with_oauth_token("[已隐藏]")?;
                }
                json!({"preview":request.preview,"curl":if source.draft.method!="WS" {request.to_curl().ok()} else {None},"plugins_applied":false})
            }
            "response_read" => {
                let i = self.mcp_request_index(&args)?;
                let record = &self.workspace.entries[i];
                let response = if let Some(id) = args["record_id"].as_str() {
                    record
                        .request
                        .history
                        .iter()
                        .chain(&record.request.versions)
                        .find(|r| r.id == id)
                        .ok_or("记录不存在")?
                        .exchange
                        .as_ref()
                        .and_then(|e| e.response.as_ref())
                } else {
                    record.response.as_ref()
                }
                .ok_or("尚无响应")?;
                let mut offset = args["offset"].as_u64().unwrap_or(0) as usize;
                offset = offset.min(response.text.len());
                while !response.text.is_char_boundary(offset) {
                    offset += 1;
                }
                let mut end = (offset + args["limit"].as_u64().unwrap_or(65536) as usize)
                    .min(response.text.len());
                while !response.text.is_char_boundary(end) {
                    end -= 1;
                }
                if end == offset && end < response.text.len() {
                    end += 1;
                    while !response.text.is_char_boundary(end) {
                        end += 1;
                    }
                }
                json!({"status":response.status,"headers":response.headers,"bytes":response.bytes,"sse":response.is_event_stream(),
                    "text":&response.text[offset..end],"offset":offset,"next_offset":end,"snapshot_bytes":response.text.len(),"has_more":end<response.text.len()})
            }
            "curl_export" => {
                let i = self.mcp_request_index(&args)?;
                json!({"curl":self.workspace.entries[i].sent_curl.as_ref().ok_or("尚无已发送的 HTTP 请求快照")?})
            }
            "traces_read" => {
                let i = self.mcp_request_index(&args)?;
                let entry = &self.workspace.entries[i];
                json!({"traces":entry.traces,"preview":entry.sent_request})
            }
            "response_clear" => {
                let i = self.mcp_request_index(&args)?;
                if i == self.active {
                    self.mcp_idle()?;
                }
                let entry = &mut self.workspace.entries[i];
                entry.response = None;
                entry.traces.clear();
                entry.sent_request = None;
                entry.sent_curl = None;
                if i == self.active {
                    self.restore_response(cx);
                    self.sync_request_preview(cx);
                    self.error = None;
                    self.status = None;
                }
                json!({"cleared":true})
            }
            "version_save" => {
                self.mcp_idle()?;
                let i = self.mcp_request_index(&args)?;
                let (version, created) = self.save_mcp_version(i);
                if created {
                    if let Some(tag) = args["tag"].as_str() {
                        self.workspace.entries[i].request.versions[version].tag = tag.trim().into();
                    }
                }
                let mut summary =
                    record_summary(&self.workspace.entries[i].request.versions[version]);
                summary["duplicate"] = json!(!created);
                summary["confirmation_required"] = json!(false);
                summary["saved"] = json!(true);
                summary["version_created"] = json!(created);
                summary
            }
            "record_get" | "record_restore" | "record_tag" | "record_delete" => {
                let i = self.mcp_request_index(&args)?;
                let id = text(&args, "record_id")?;
                let request_ref = &self.workspace.entries[i].request;
                let version = request_ref.versions.iter().position(|r| r.id == id);
                let history = request_ref.history.iter().position(|r| r.id == id);
                let record = version
                    .map(|v| request_ref.versions[v].clone())
                    .or_else(|| history.map(|h| request_ref.history[h].clone()))
                    .ok_or("版本或历史 ID 不存在")?;
                match operation {
                    "record_get" => {
                        let mut value = encode(&record);
                        if let Some(exchange) = value["exchange"].as_object_mut() {
                            exchange.remove("response");
                        }
                        value
                    }
                    "record_restore" => {
                        self.mcp_idle()?;
                        self.mcp_select(i, cx)?;
                        self.duplicate_version = None;
                        self.load(&record.draft, cx);
                        self.capture_draft(cx);
                        if let Some(v) = version {
                            self.current_versions[i] = v;
                            self.selected_history = None;
                            self.workspace.entries[i].response = None;
                            self.error = None;
                            self.restore_response(cx);
                        }
                        if let Some(h) = history {
                            self.selected_history = Some((i, h));
                            let entry = &mut self.workspace.entries[i];
                            entry.response =
                                record.exchange.as_ref().and_then(|e| e.response.clone());
                            entry.sent_request =
                                record.exchange.as_ref().and_then(|e| e.preview.clone());
                            entry.sent_curl = record.exchange.as_ref().and_then(|e| e.curl.clone());
                            entry.traces = record
                                .exchange
                                .as_ref()
                                .map(|e| e.traces.clone())
                                .unwrap_or_default();
                            self.restore_response(cx);
                            self.sync_request_preview(cx);
                            self.error = record.exchange.as_ref().and_then(|e| e.error.clone());
                        }
                        json!({"restored":record.id})
                    }
                    "record_tag" => {
                        let v = version.ok_or("仅版本支持标签")?;
                        let request = &mut self.workspace.entries[i].request;
                        request.versions[v].tag = optional_text(&args, "tag").trim().into();
                        record_summary(&request.versions[v])
                    }
                    _ => {
                        self.duplicate_version = None;
                        if let Some(v) = version {
                            self.workspace.entries[i].request.versions.remove(v);
                            self.current_versions[i] = 0;
                        } else {
                            self.delete_history_record(i, history.unwrap(), cx);
                        }
                        json!({"deleted":record.id})
                    }
                }
            }
            _ => return Ok(McpOutcome::Unhandled),
        };
        Ok(McpOutcome::Handled(value))
    }
}
