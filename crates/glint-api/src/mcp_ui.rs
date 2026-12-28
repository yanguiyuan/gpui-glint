use super::*;
use serde_json::{Value, json};

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .ok_or_else(|| format!("缺少字符串参数 {key}"))
}
fn optional_text<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("")
}
fn flag(args: &Value, key: &str) -> bool {
    args[key].as_bool().unwrap_or(false)
}
fn encode(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("serializable workbench data")
}
use crate::workspace_service::{patch_draft, redact};
fn name(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        Err("名称不能为空".into())
    } else {
        Ok(value.into())
    }
}
fn record_summary(record: &Record) -> Value {
    json!({"id":record.id,"tag":record.tag,"source":record.source,"label":record.label,"time":record.time,"detail":record.detail,"environment_name":record.environment_name,"elapsed_ms":record.elapsed_ms,"hash":request_fingerprint::Fingerprint::new(&record.draft).hash})
}
impl Workbench {
    pub(super) fn start_mcp(&mut self, cx: &mut Context<Self>) {
        let hosted_workbench = self.host_shell.is_some();
        let result = mcp::discovery_path()
            .and_then(|path| mcp::Server::bind_with_options(path, hosted_workbench));
        match result {
            Ok((server, receiver)) => {
                self.mcp_history.server = Some(server);
                self.mcp_history.task = Some(cx.spawn(async move |this, cx| {
                    while let Ok(call) = receiver.recv().await {
                        let _ = this.update(cx, |this, cx| {
                            this.execute_mcp_call(call, cx);
                        });
                    }
                }));
            }
            Err(error) => {
                self.mcp_history.server_error = Some(error);
            }
        }
    }
    fn mcp_workspace(&mut self, cx: &App) -> storage::Workspace {
        self.capture_draft(cx);
        self.workspace.snapshot(self.selected_environment(cx))
    }
    fn mcp_request_index(&self, args: &Value) -> Result<usize, String> {
        let id = text(args, "request_id")?;
        self.workspace
            .index_of_id(id)
            .ok_or_else(|| "请求 ID 不存在，请刷新 workspace_get".into())
    }
    fn mcp_collection(&self, args: &Value) -> Result<usize, String> {
        let collection = text(args, "collection")?;
        self.workspace
            .collections
            .iter()
            .position(|c| c.collection == collection)
            .ok_or_else(|| "集合不存在".into())
    }
    fn mcp_plugin_bindings(
        &self,
        bindings: &[Value],
        cx: &App,
    ) -> Result<Vec<model::BeforeAction>, String> {
        bindings
            .iter()
            .map(|binding| {
                let identity = text(binding, "identity")?;
                let plugin = self
                    .plugin_host
                    .read(cx)
                    .catalog()
                    .iter()
                    .find(|p| p.identity() == identity)
                    .ok_or("已安装插件不存在")?;
                let action = optional_text(binding, "action_id");
                if !plugin.manifest.contributions.is_empty()
                    && !plugin
                        .manifest
                        .contributions
                        .iter()
                        .any(|c| c.id == action && c.kind == plugins::HOOK)
                {
                    return Err("插件动作不存在".into());
                }
                Ok(model::BeforeAction {
                    environment_bindings: Default::default(),
                    approval: gpui_glint::plugins::Approval::for_plugin(plugin),
                    action_id: action.into(),
                    enabled: binding["enabled"] != false,
                })
            })
            .collect()
    }
    fn mcp_environment(&self, args: &Value) -> Result<usize, String> {
        let environment = text(args, "environment")?;
        self.workspace
            .environments
            .iter()
            .position(|e| e.name == environment)
            .ok_or_else(|| "环境不存在".into())
    }
    fn mcp_idle(&self) -> Result<(), String> {
        if self.sending.is_some() {
            Err("请求正在执行，请先 request_cancel；不会自动中断当前请求".into())
        } else {
            Ok(())
        }
    }
    fn mcp_select(&mut self, index: usize, cx: &mut Context<Self>) -> Result<(), String> {
        if index != self.active {
            if !self.ws.active {
                self.mcp_idle()?;
            }
            self.choose(index, cx);
        }
        Ok(())
    }
    pub(super) fn mcp_environment_options(&mut self, selected: usize, cx: &mut Context<Self>) {
        self.oauth.cancel();
        self.oauth.ready = None;
        let options = self.environment_select_options();
        self.environment.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(Some(selected.to_string().into()), cx);
        });
        self.sync_reference_inputs(cx);
    }
    fn mcp_node(&self, value: &Value) -> Result<model::TreeNode, String> {
        if value.get("request_id").is_some() {
            if value.get("collection").is_some() || value.get("path").is_some() {
                return Err("节点不能同时指定 request_id 和 collection/path".into());
            }
            return Ok(model::TreeNode::Request(self.mcp_request_index(value)?));
        }
        let collection = self.mcp_collection(value)?;
        let path = optional_text(value, "path");
        if !self.workspace.collections[collection].contains(path) {
            return Err("目录不存在".into());
        }
        Ok(model::TreeNode::Directory {
            collection,
            path: path.into(),
        })
    }
    fn mcp_status(&self, index: usize) -> Value {
        let active = index == self.active;
        let record = &self.workspace.entries[index];
        let response = record.response.as_ref();
        let background = self.background_tasks.ws_background.get(&record.request.id);
        json!({"request_id":record.request.id,"active":active,"running":if active { self.sending.is_some() || self.ws.active } else { background.is_some_and(|state| state.active) },
            "websocket_connected":if active { self.ws.connected } else { background.is_some_and(|state| state.connected) },"sse":response.is_some_and(HttpResponse::is_event_stream),
            "status":response.map(|r| r.status),"bytes":response.map(|r| r.bytes),
            "notice":if active {Some(&self.notice)} else {None},"error":if active {self.error.as_ref()} else {None}})
    }
    pub(super) fn mcp_call(
        &mut self,
        tool: &str,
        args: Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let command = crate::workspace_service::ToolCommand::parse_for(
            tool,
            args,
            self.host_shell.is_some(),
        )?;
        let read_only = command.read_only;
        let args = command.arguments;
        let operation = command.operation.as_str();
        if !matches!(operation, "request_select" | "request_delete" | "tree_move") {
            if let Some(shared) = args["request_id"]
                .as_str()
                .and_then(|id| self.request_editors.get(id))
            {
                let editor = shared.editor.clone();
                let mut result =
                    editor.update(cx, |editor, cx| editor.mcp_call(tool, args.clone(), cx));
                if let Ok(value) = &mut result {
                    if value.get("active").is_some() {
                        value["active"] = json!(
                            self.workspace.request(self.active).is_some_and(
                                |r| Some(r.id.as_str()) == args["request_id"].as_str()
                            )
                        );
                    }
                }
                self.flush_request_editors(cx);
                self.persist(cx);
                cx.notify();
                if let Some(error) = &self.workspace.storage_error {
                    return Err(format!("操作已应用但持久化失败：{error}"));
                }
                return result;
            }
        }
        self.flush_request_editors(cx);
        self.capture_draft(cx);
        let mut result = match operation {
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
                    return Ok(json!({"status":"locked","message":"请先在应用中解锁密码箱"}));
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
                    return Ok(json!({"status":"locked","message":"请先在应用中解锁密码箱"}));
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
                json!({"version":updater::VERSION,"workspace_id":self.workspace.storage.workspace_id,"workspace_name":self.workspace_label(),"active_request_id":self.workspace.request(self.active).map(|r| &r.id),
                "selected_environment":self.environment_name(self.selected_environment(cx)),"environments":self.workspace.environment_names(),
                "collections":self.workspace.collections.iter().map(|c| json!({"name":c.collection,"directories":c.names})).collect::<Vec<_>>(),
                "requests":self.workspace.requests_iter().map(|r| json!({"id":r.id,"name":r.name,"collection":r.collection,"path":r.group,"method":r.draft.method,"url":r.draft.url})).collect::<Vec<_>>(),
                "running":!self.running_request_tasks().is_empty(),"background_tasks":self.running_request_tasks().into_iter().map(|(request_id,label)|json!({"request_id":request_id,"label":label})).collect::<Vec<_>>(),"notice":self.notice,"error":self.error,"storage_error":self.workspace.storage_error,"mcp_error":self.mcp_history.server_error,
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
                self.ws.commands = None;
                self.ws.active = false;
                self.ws.connected = false;
                let selected_environment = workspace.selected_environment;
                self.workspace.replace_from_stored(workspace);
                self.variables.editing_collection = None;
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
                self.tree_menu = None;
                self.tree_delete = None;
                self.version_tag_edit = None;
                self.history_delete = None;
                self.collapsed_directories.clear();
                self.variables.rows = (0..self.workspace.environments.len())
                    .map(|_| vec![])
                    .collect();
                self.proxy.inputs.clear();
                self.variables.parent_inputs.clear();
                self.variables.editing_environment = 0;
                self.reset_variable_rows(cx);
                self.mcp_environment_options(selected_environment, cx);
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
                if self.variables.editing_collection.as_deref() == Some(&old) {
                    self.variables.editing_collection = Some(next.clone());
                }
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
                if self.variables.editing_collection.as_deref() == Some(&old) {
                    self.variables.editing_collection = None;
                    self.reset_variable_rows(cx);
                }
                self.directory_settings = None;
                self.collapsed_directories.clear();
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
                        self.collapsed_directories.clear();
                        json!({"renamed":true})
                    }
                    _ => {
                        let path = text(&args, "path")?;
                        self.workspace.delete_directory(c, path)?;
                        self.current_directory.clear();
                        self.collapsed_directories.clear();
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
                if i == self.active || !self.ws.active {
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
                self.curl.show_import = false;
                self.send(cx);
                if self.sending.is_none() {
                    return Err(self.error.clone().unwrap_or_else(|| self.notice.clone()));
                }
                self.mcp_status(i)
            }
            "request_cancel" => {
                let i = self.mcp_request_index(&args)?;
                if i != self.active {
                    let id = self.workspace.entries[i].request.id.clone();
                    self.with_ws_request(&id, cx, |this, cx| this.disconnect_websocket(cx))
                        .ok_or("该请求没有正在执行的操作")?;
                    return Ok(self.mcp_status(i));
                }
                if self.sending.is_some() {
                    if self.ws.active {
                        self.disconnect_websocket(cx);
                    } else {
                        self.sending = None;
                        self.trace_started = None;
                        self.push_trace("Agent 已取消请求", cx);
                        self.notice = "已取消请求".into();
                    }
                }
                self.mcp_status(i)
            }
            "request_status" => {
                let i = self.mcp_request_index(&args)?;
                self.mcp_status(i)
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
            "environment_create" => {
                let title = name(text(&args, "name")?)?;
                let parent = args.get("parent").and_then(Value::as_str);
                let selected = self.selected_environment(cx);
                self.workspace.create_environment_with_parent(&title, parent)?;
                self.variables.rows.push(vec![]);
                self.add_proxy_input(cx);
                self.sync_parent_binding_options(cx);
                self.mcp_environment_options(selected, cx);
                json!({"environment":title,"parent":parent})
            }
            "environment_parent_set" => {
                let i = self.mcp_environment(&args)?;
                if self.has_unsaved_environment(cx) {
                    return Err("环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into());
                }
                let parent = match args.get("parent") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) if s.trim().is_empty() => None,
                    Some(Value::String(s)) => Some(s.as_str()),
                    _ => return Err("parent 须为环境名称或 null".into()),
                };
                self.workspace.set_environment_parent(i, parent)?;
                self.reset_environment_rows(i, cx);
                self.sync_parent_binding_options(cx);
                let selected = self.selected_environment(cx);
                self.mcp_environment_options(selected, cx);
                json!({"environment":self.workspace.environments[i].name,"parent":self.workspace.environments[i].variables.parent})
            }
            "environment_get" => {
                let i = self.mcp_environment(&args)?;
                let scope = args["collection"].as_str();
                let variables = if let Some(name) = scope {
                    let collection = self
                        .workspace
                        .collections
                        .iter()
                        .find(|c| c.collection == name)
                        .ok_or("集合不存在")?;
                    collection
                        .environments
                        .get(self.environment_name(i))
                        .cloned()
                        .unwrap_or_default()
                } else {
                    self.workspace.environments[i].variables.clone()
                };
                let inherited: Vec<Value> = self
                    .workspace
                    .inherited_environment_variables(i, scope)
                    .into_iter()
                    .map(|(source, var)| {
                        json!({"source": source, "name": var.name, "value": var.value, "secret": var.secret, "expires_at": var.expires_at})
                    })
                    .collect();
                json!({"name":self.workspace.environments[i].name,"parent":self.workspace.environments[i].variables.parent,"collection":scope,"variables":variables.variables,"inherited_variables":inherited,"proxy_id":self.workspace.environments[i].variables.proxy_id,"proxy":self.effective_proxy(i),"available_proxies":self.workspace.proxies,"editor":if self.variables.editing_collection.as_deref()==scope { self.mcp_environment_editor(i,cx) } else { Value::Null }})
            }
            "environment_select" => {
                let i = self.mcp_environment(&args)?;
                self.mcp_environment_options(i, cx);
                json!({"environment":self.workspace.environments[i].name})
            }
            "environment_rename" | "environment_delete" => {
                let i = self.mcp_environment(&args)?;
                if i == 0 {
                    return Err("不能修改内置的不使用环境项".into());
                }
                if self.has_unsaved_environment(cx) {
                    return Err("环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into());
                }
                let selected = self.selected_environment(cx);
                if operation.ends_with("rename") {
                    let title = name(text(&args, "name")?)?;
                    self.workspace.rename_environment(i, &title)?;
                    for (idx, input) in self.variables.parent_inputs.iter_mut().enumerate() {
                        input.parent = self.workspace.environments[idx].variables.parent.clone();
                    }
                    self.sync_parent_binding_options(cx);
                    self.mcp_environment_options(selected, cx);
                } else {
                    // Running HTTP post-actions capture environment indices.
                    self.mcp_idle()?;
                    self.workspace.delete_environment(i)?;
                    self.variables.rows.remove(i);
                    self.proxy.inputs.remove(i);
                    if i < self.variables.parent_inputs.len() {
                        self.variables.parent_inputs.remove(i);
                    }
                    for (idx, input) in self.variables.parent_inputs.iter_mut().enumerate() {
                        input.parent = self.workspace.environments[idx].variables.parent.clone();
                    }
                    self.sync_parent_binding_options(cx);
                    self.variables.editing_environment = 0;
                    self.mcp_environment_options(
                        if selected == i {
                            0
                        } else {
                            selected - usize::from(selected > i)
                        },
                        cx,
                    );
                    self.sync_variable_table(cx);
                }
                json!({"updated":true})
            }
            "environment_variable_set"
            | "environment_variable_delete"
            | "environment_variables_replace"
            | "environment_proxy_set"
            | "environment_draft" => {
                let i = self.mcp_environment(&args)?;
                let scope = args["collection"].as_str().map(str::to_owned);
                if scope.as_ref().is_some_and(|name| {
                    !self
                        .workspace
                        .collections
                        .iter()
                        .any(|c| &c.collection == name)
                }) {
                    return Err("集合不存在".into());
                }
                if i == 0 && scope.is_none() {
                    return Err("不使用环境时不能设置变量或代理".into());
                }
                if operation == "environment_draft" {
                    self.set_variable_scope(scope.clone(), cx)?;
                    if text(&args, "action")? == "save" {
                        self.variables.editing_environment = i;
                        self.save_environment_variables(cx);
                        if let Some(error) = &self.variables.error {
                            return Err(error.clone());
                        }
                    } else {
                        self.reset_environment_rows(i, cx);
                    }
                } else {
                    if self.has_unsaved_environment(cx) {
                        return Err(
                            "环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into()
                        );
                    }
                    let saved = self.scoped_environment_mut(i, scope.as_deref())?.clone();
                    match operation {
                        "environment_variable_set" => {
                            let variable_name = text(&args, "name")?;
                            let id = args["variable_id"].as_u64().or_else(|| {
                                saved
                                    .variables
                                    .iter()
                                    .find(|v| v.name == variable_name)
                                    .map(|v| v.id)
                            });
                            let secret = args["secret"].as_bool().unwrap_or_else(|| {
                                saved
                                    .variables
                                    .iter()
                                    .find(|v| Some(v.id) == id)
                                    .is_some_and(|v| v.secret)
                            });
                            self.scoped_environment_mut(i, scope.as_deref())?.save(
                                id,
                                variable_name,
                                text(&args, "value")?,
                                secret,
                            )?;
                        }
                        "environment_variable_delete" => {
                            let variable_name = text(&args, "name")?;
                            let position = saved
                                .variables
                                .iter()
                                .position(|v| v.name == variable_name)
                                .ok_or("变量不存在")?;
                            self.scoped_environment_mut(i, scope.as_deref())?
                                .variables
                                .remove(position);
                        }
                        "environment_variables_replace" => {
                            let rows = args["variables"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|v| {
                                    Ok((
                                        text(v, "name")?.into(),
                                        text(v, "value")?.into(),
                                        flag(v, "secret"),
                                    ))
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            self.scoped_environment_mut(i, scope.as_deref())?
                                .replace(&rows)?;
                        }
                        _ => {
                            if let Some(binding) = args.get("proxy_id") {
                                let id = if binding.is_null() {
                                    None
                                } else {
                                    Some(
                                        binding
                                            .as_str()
                                            .ok_or("proxy_id 必须为字符串或 null")?
                                            .to_owned(),
                                    )
                                };
                                if id.as_ref().is_some_and(|id| {
                                    !self.workspace.proxies.iter().any(|p| &p.id == id)
                                }) {
                                    return Err("代理不存在".into());
                                }
                                self.workspace.environments[i].variables.proxy_id = id;
                                self.workspace.environments[i].variables.proxy = Default::default();
                            } else {
                                let proxy = environment::ProxySettings {
                                    enabled: flag(&args, "enabled"),
                                    built_in: flag(&args, "built_in"),
                                    mappings: serde_json::from_value(
                                        args.get("mappings").cloned().unwrap_or(json!([])),
                                    )
                                    .map_err(|e| e.to_string())?,
                                    url: args
                                        .get("url")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .into(),
                                    skip_tls_verification: flag(&args, "skip_tls_verification"),
                                    listener: Default::default(),
                                };
                                proxy.validate()?;
                                if self.has_unsaved_proxies(cx) {
                                    return Err("代理管理中有未保存修改，请先保存或丢弃".into());
                                }
                                let id = self.workspace.environments[i]
                                    .variables
                                    .proxy_id
                                    .clone()
                                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                                if let Some(profile) =
                                    self.workspace.proxies.iter_mut().find(|p| p.id == id)
                                {
                                    profile.settings = proxy;
                                } else {
                                    self.workspace.proxies.push(environment::ProxyProfile {
                                        id: id.clone(),
                                        name: format!(
                                            "{} 代理 {}",
                                            self.workspace.environments[i].name,
                                            &id[..8]
                                        ),
                                        settings: proxy,
                                    });
                                }
                                self.workspace.environments[i].variables.proxy_id = Some(id);
                                self.workspace.environments[i].variables.proxy = Default::default();
                                self.reset_proxy_profiles(cx);
                            }
                        }
                    }
                    if self.variables.editing_collection == scope {
                        self.reset_environment_rows(i, cx);
                    }
                }
                self.sync_reference_inputs(cx);
                json!({"saved":true})
            }
            "websocket_send" | "websocket_read" | "websocket_clear" => {
                let i = self.mcp_request_index(&args)?;
                let request_id = self.workspace.entries[i].request.id.clone();
                self.with_ws_request(&request_id, cx, |this, cx| -> Result<Value, String> {
                Ok(match operation {
                    "websocket_send" => {
                        if !this.ws.connected {
                            return Err("WebSocket 尚未连接".into());
                        }
                        let message = text(&args, "text")?;
                        let message = if args["resolve_templates"] != false {
                            template::TemplateResolver::for_request(
                                &this.websocket_variables(cx),
                                &if this.background_tasks.ws_background_update { this.workspace.entries[this.active].request.draft.clone() } else { this.snapshot(cx) },
                            )?
                            .resolve(message)?
                        } else {
                            message.into()
                        };
                        if message.len() > 1024 * 1024 {
                            return Err("消息超过 1 MiB".into());
                        }
                        this.ws.commands
                            .as_ref()
                            .ok_or("WebSocket 未连接")?
                            .try_send(websocket::Command::Text(message))
                            .map_err(|_| "发送队列已满或连接已关闭")?;
                        json!({"queued":true})
                    }
                    "websocket_read" => {
                        let after = args["after"].as_u64().unwrap_or(0);
                        json!({"connected":this.ws.connected,"next_after":this.ws.sequence,"messages":this.ws.log.iter().filter(|event| event.id > after).map(|event| event.mcp_value()).collect::<Vec<_>>()})
                    }
                    _ => {
                        this.clear_websocket_messages(cx);
                        json!({"cleared":true})
                    }
                })
                }).ok_or("该请求没有 WebSocket 会话")??
            }
            "plugins_list" => {
                let host = self.plugin_host.read(cx);
                let reg = self.plugin_workspace.read(cx).registry_snapshot();
                json!({"plugins":host.catalog().iter().map(|p|json!({"identity":p.identity(),"manifest":p.manifest,"origin":p.origin,"enabled":host.plugin_enabled(p)})).collect::<Vec<_>>(),"errors":host.errors(),"sources":reg.sources,"releases":reg.releases,"running":reg.running,"message":reg.message})
            }
            "plugin_bind" | "plugin_bindings_reorder" => {
                let i = self.mcp_request_index(&args)?;
                if i == self.active {
                    self.mcp_idle()?;
                }
                if operation == "plugin_bind" {
                    let identity = text(&args, "identity")?;
                    let action = optional_text(&args, "action_id");
                    let bindings = &mut self.workspace.entries[i].request.draft.plugins;
                    let existing = bindings
                        .iter()
                        .position(|b| b.id == identity && b.action_id == action);
                    if flag(&args, "remove") {
                        let position = existing.ok_or("绑定不存在")?;
                        bindings.remove(position);
                    } else {
                        let plugin = self
                            .plugin_host
                            .read(cx)
                            .catalog()
                            .iter()
                            .find(|p| p.identity() == identity)
                            .cloned()
                            .ok_or("已安装插件不存在")?;
                        if !plugin.manifest.contributions.is_empty()
                            && !plugin
                                .manifest
                                .contributions
                                .iter()
                                .any(|c| c.id == action && c.kind == plugins::HOOK)
                        {
                            return Err("插件动作不存在".into());
                        }
                        let binding = model::BeforeAction {
                            environment_bindings: existing
                                .and_then(|position| bindings.get(position))
                                .map(|binding| binding.environment_bindings.clone())
                                .unwrap_or_default(),
                            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
                            action_id: action.into(),
                            enabled: args["enabled"] != false,
                        };
                        if let Some(position) = existing {
                            bindings[position] = binding;
                        } else {
                            bindings.push(binding);
                        }
                    }
                } else {
                    let order = args["order"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_u64().unwrap() as usize)
                        .collect::<Vec<_>>();
                    let mut sorted = order.clone();
                    sorted.sort_unstable();
                    if sorted
                        != (0..self.workspace.entries[i].request.draft.plugins.len())
                            .collect::<Vec<_>>()
                    {
                        return Err("order 必须包含所有现有索引且不重复".into());
                    }
                    let plugins = &mut self.workspace.entries[i].request.draft.plugins;
                    *plugins = order.iter().map(|&j| plugins[j].clone()).collect();
                }
                json!({"bindings":self.workspace.entries[i].request.draft.plugins})
            }
            "registry_source_add" | "registry_source_remove" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                let store = plugins::registry_store()?;
                let mut removed = None;
                if operation.ends_with("add") {
                    store.add_source(glint_plugin_registry::Source {
                        name: text(&args, "name")?.into(),
                        url: text(&args, "url")?.into(),
                        public_key: text(&args, "public_key")?.into(),
                        allow_http: flag(&args, "allow_http"),
                    })?;
                } else {
                    let name = text(&args, "name")?;
                    store.remove_source(name)?;
                    removed = Some(name.to_owned());
                }
                let sources = store.sources()?;
                self.plugin_workspace.update(cx, |ws, cx| {
                    ws.set_registry_sources(sources.clone(), removed.as_deref(), cx);
                });
                json!({"sources":sources})
            }
            "registry_refresh" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                self.plugin_workspace
                    .update(cx, |ws, cx| ws.trigger_registry_refresh(cx));
                json!({"started":true})
            }
            "plugin_install" | "plugin_uninstall" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                let source = text(&args, "source")?.to_owned();
                let id = text(&args, "plugin_id")?.to_owned();
                let version = text(&args, "version")?.to_owned();
                let install = operation == "plugin_install";
                let store = plugins::registry_store()?;
                let configured = if install {
                    Some(store.source(&source)?)
                } else {
                    None
                };
                self.plugin_workspace.update(cx, |ws, cx| {
                    ws.run_registry_operation(
                        move || {
                            if install {
                                store.install(
                                    &glint_plugin_registry::Client::new()?,
                                    configured.as_ref().unwrap(),
                                    &id,
                                    &version,
                                    "glint-api",
                                    updater::VERSION,
                                )?;
                            } else {
                                store.uninstall(&source, &id, &version)?;
                            }
                            Ok(vec![])
                        },
                        true,
                        cx,
                    );
                });
                json!({"started":true})
            }
            "ui_set" => {
                if let Some(theme) = args["theme"].as_str() {
                    self.set_theme(
                        if theme == "dark" {
                            ThemePreset::DEFAULT_DARK
                        } else {
                            ThemePreset::Moonstone
                        },
                        cx,
                    );
                }
                if let Some(section) = args["section"].as_str() {
                    self.page = match section {
                        "proxies" => crate::Page::Proxies,
                        "mcp" => crate::Page::Mcp,
                        "plugins" => crate::Page::Plugins,
                        "environments" => crate::Page::Environments,
                        _ => crate::Page::Requests,
                    };
                    self.directory_settings = None;
                    if self.page == crate::Page::Mcp {
                        self.reload_mcp_history(cx);
                    }
                }
                if let Some(tab) = args["config_tab"].as_u64() {
                    self.config = tab as usize;
                }
                if let Some(tab) = args["response_tab"].as_u64() {
                    self.response_tab = tab as usize;
                }
                if let Some(show) = args["show_activity"].as_bool() {
                    self.show_activity = show;
                }
                if let Some(activity) = args["activity"].as_u64() {
                    self.activity = activity as usize;
                }
                if let Some(filter) = args["filter"].as_str() {
                    self.filter
                        .update(cx, |input, cx| input.set_value(filter, cx));
                }
                json!({"updated":true})
            }
            "update_check" => {
                self.check_for_updates(false, cx);
                json!({"started":true})
            }
            "update_status" => self.mcp_update_status(),
            "update_download" => {
                let update = match &self.update.state {
                    update_ui::UpdateState::Available(update) => update.clone(),
                    _ => return Err("没有可下载的更新".into()),
                };
                if !updater::can_install() {
                    return Err("此构建不支持应用内安装更新".into());
                }
                self.download_update(update, cx);
                self.mcp_update_status()
            }
            "update_cancel" => {
                self.update.task = None;
                self.update.state = update_ui::UpdateState::Idle;
                json!({"cancelled":true})
            }
            "update_install" => {
                if !matches!(self.update.state, update_ui::UpdateState::Ready { .. }) {
                    return Err("更新尚未下载完成".into());
                }
                self.install_update(cx);
                if let Some(error) = &self.update.error {
                    return Err(error.clone());
                }
                json!({"restarting":true})
            }
            _ => return Err("工具未实现".into()),
        };
        if (operation == "request_update" && args.get("draft").is_some())
            || matches!(operation, "plugin_bind" | "plugin_bindings_reorder")
        {
            let i = self.mcp_request_index(&args)?;
            let (version, created) = self.save_mcp_version(i);
            result["saved"] = json!(true);
            result["version_created"] = json!(created);
            result["version"] =
                record_summary(&self.workspace.entries[i].request.versions[version]);
        }
        if !read_only {
            if !matches!(
                operation,
                "ui_set"
                    | "request_cancel"
                    | "websocket_read"
                    | "websocket_clear"
                    | "websocket_send"
                    | "request_status"
                    | "update_status"
            ) {
                self.workspace.storage_dirty = true;
            }
            self.sync_commands(cx);
            self.sync_groups(cx);
            self.persist(cx);
            cx.notify();
            if let Some(error) = &self.workspace.storage_error {
                return Err(format!("操作已应用但持久化失败，请重试保存：{error}"));
            }
        }
        if !flag(&args, "include_secrets") {
            redact(&mut result);
        }
        Ok(result)
    }
    fn mcp_update_status(&self) -> Value {
        use update_ui::UpdateState;
        let state = match &self.update.state {
            UpdateState::Idle => json!({"state":"idle"}),
            UpdateState::Checking => json!({"state":"checking"}),
            UpdateState::Current => json!({"state":"current"}),
            UpdateState::Available(update) => {
                json!({"state":"available","version":update.version.to_string(),"url":update.release_url()})
            }
            UpdateState::Downloading { received, total } => {
                json!({"state":"downloading","received":received,"total":total})
            }
            UpdateState::Ready { update, .. } => {
                json!({"state":"ready","version":update.version.to_string()})
            }
            UpdateState::Failed(error) => json!({"state":"failed","error":error}),
        };
        json!({"current_version":updater::VERSION,"update":state,"error":self.update.error})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call(
        host: &mut Workbench,
        operation: &str,
        args: Value,
        cx: &mut Context<Workbench>,
    ) -> Value {
        host.mcp_call(&format!("glint_{operation}"), args, cx)
            .unwrap_or_else(|e| panic!("{operation}: {e}"))
    }
    #[gpui::test]
    fn mcp_collection_environment_scopes_preview_and_lifecycle(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("scopes.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(cx, |host,cx| {
            for name in ["A","B"] { call(host,"collection_create",json!({"name":name}),cx); }
            call(host,"environment_create",json!({"name":"Dev"}),cx);
            call(host,"environment_select",json!({"environment":"Dev"}),cx);
            call(host,"environment_variable_set",json!({"environment":"Dev","name":"host","value":"https://global.test"}),cx);
            call(host,"environment_variable_set",json!({"environment":"Dev","collection":"A","name":"host","value":"https://a.test"}),cx);
            call(host,"environment_variable_set",json!({"environment":"Dev","collection":"A","name":"opaque","value":"private-value","secret":true}),cx);
            let hidden = call(host,"environment_get",json!({"environment":"Dev","collection":"A"}),cx);
            assert_eq!(hidden["variables"][1]["value"],"[REDACTED]");
            assert!(call(host,"environment_get",json!({"environment":"Dev","collection":"B"}),cx)["variables"].as_array().unwrap().is_empty());
            for (collection,url) in [("A","https://a.test"),("B","https://global.test")] {
                let request = call(host,"request_create",json!({"collection":collection,"name":"GET","draft":{"url":"{{host}}/api"}}),cx);
                let preview = call(host,"request_preview",json!({"request_id":request["request_id"],"include_secrets":true}),cx);
                assert!(preview["preview"].as_str().unwrap().contains(url));
            }
            call(host,"environment_rename",json!({"environment":"Dev","name":"Development"}),cx);
            assert!(host.workspace.collections[0].environments.contains_key("Development"));
            assert!(!host.workspace.collections[0].environments.contains_key("Dev"));
            call(host,"collection_rename",json!({"collection":"A","name":"Renamed"}),cx);
            assert_eq!(host.environment_values(1,Some("Renamed")).0["host"],"https://a.test");
            call(host,"environment_variable_delete",json!({"environment":"Development","collection":"Renamed","name":"host"}),cx);
            assert_eq!(host.environment_values(1,Some("Renamed")).0["host"],"https://global.test");
            call(host,"environment_delete",json!({"environment":"Development"}),cx);
            assert!(host.workspace.collections.iter().all(|c| c.environments.is_empty()));
        });
    }
    #[gpui::test]
    fn mcp_crud_uses_live_gui_and_stable_ids_across_save_and_reopen(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        let (request_id,version_id)=host.update(cx,|host,cx|{
            call(host,"collection_create",json!({"name":"API"}),cx);
            call(host,"directory_create",json!({"collection":"API","name":"A"}),cx);
            call(host,"directory_create",json!({"collection":"API","parent":"A","name":"B"}),cx);
            call(host,"directory_defaults_set",json!({"collection":"API","sections":["endpoint"],"draft":{"url":"http://localhost/echo","method":"POST"}}),cx);
            let created=call(host,"request_create",json!({"collection":"API","path":"A","name":"Echo","draft":{"headers":[{"key":"X-Test","value":"hello"}]}}),cx);
            let id=created["request_id"].as_str().unwrap().to_owned();
            assert_eq!(host.snapshot(cx).url,"http://localhost/echo");
            assert_eq!(host.snapshot(cx).headers[0].note,"");
            call(host,"environment_create",json!({"name":"Dev"}),cx);
            call(host,"environment_variable_set",json!({"environment":"Dev","name":"api_token","value":"secret-value","secret":true}),cx);
            call(host,"environment_variable_set",json!({"environment":"Dev","name":"api_token","value":"new-secret"}),cx);
            let hidden=call(host,"environment_get",json!({"environment":"Dev"}),cx);
            assert_eq!(hidden["variables"][0]["value"],"[REDACTED]");
            assert_eq!(hidden["editor"]["variables"][0]["value"],"[REDACTED]");
            let revealed=call(host,"environment_get",json!({"environment":"Dev","include_secrets":true}),cx);
            assert_eq!(revealed["variables"][0]["value"],"new-secret");
            assert_eq!(revealed["variables"][0]["secret"],true);
            call(host,"environment_select",json!({"environment":"Dev"}),cx);
            assert_eq!(host.selected_environment(cx),1);
            call(host,"request_update",json!({"request_id":id,"draft":{"body":"{\"hello\":true}"}}),cx);
            let version=call(host,"version_save",json!({"request_id":id,"tag":"baseline"}),cx);
            let version_id=version["id"].as_str().unwrap().to_owned();
            assert_eq!(version["duplicate"],true);
            call(host,"record_tag",json!({"request_id":id,"record_id":version_id,"tag":"baseline"}),cx);
            call(host,"request_update",json!({"request_id":id,"draft":{"body":"changed"}}),cx);
            call(host,"record_restore",json!({"request_id":id,"record_id":version_id}),cx);
            assert_eq!(host.body.read(cx).content(),"{\"hello\":true}");
            let other=call(host,"request_create",json!({"collection":"API","path":"A/B","name":"Other"}),cx)["request_id"].as_str().unwrap().to_owned();
            call(host,"tree_move",json!({"source":{"request_id":id},"target":{"collection":"API","path":"A/B"},"placement":"inside"}),cx);
            call(host,"directory_rename",json!({"collection":"API","path":"A","name":"Renamed"}),cx);
            call(host,"request_delete",json!({"request_id":other}),cx);
            assert_eq!(host.workspace.len(), 1);
            let read=call(host,"request_get",json!({"request_id":id}),cx);
            assert_eq!(read["path"],"Renamed/B");
            assert_eq!(read["id"],id);
            let export=call(host,"workspace_export",json!({"include_secrets":true}),cx);
            call(host,"workspace_import",json!({"workspace":export["workspace"],"replace":true}),cx);
            assert_eq!(host.snapshot(cx).body,"{\"hello\":true}");
            (id,version_id)
        });
        let reopened = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(cx, |host, cx| {
            assert_eq!(host.workspace.entries[0].request.id, request_id);
            let record = call(
                host,
                "record_get",
                json!({"request_id":request_id,"record_id":version_id}),
                cx,
            );
            assert_eq!(record["tag"], "baseline");
            assert_eq!(
                host.workspace.environments[1].variables.variables[0].value,
                "new-secret"
            );
        });
    }
    #[gpui::test]
    fn mcp_rejects_invalid_mutations_and_does_not_interrupt_running_work(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        host.update(cx, |host, cx| {
            call(host, "collection_create", json!({"name":"API"}), cx);
            let id = call(
                host,
                "request_create",
                json!({"collection":"API","name":"One"}),
                cx,
            )["request_id"]
                .as_str()
                .unwrap()
                .to_owned();
            let second = call(
                host,
                "request_create",
                json!({"collection":"API","name":"Two"}),
                cx,
            )["request_id"]
                .as_str()
                .unwrap()
                .to_owned();
            let before = encode(host.mcp_workspace(cx));
            for (tool, args) in [
                (
                    "request_update",
                    json!({"request_id":id,"draft":{"method":"INVALID"}}),
                ),
                ("request_create", json!({"collection":"API","name":""})),
                ("collection_delete", json!({"collection":"API"})),
                ("request_delete", json!({"request_id":"missing"})),
                ("workspace_import", json!({"workspace":{},"replace":true})),
            ] {
                assert!(host.mcp_call(&format!("glint_{tool}"), args, cx).is_err());
                assert_eq!(encode(host.mcp_workspace(cx)), before);
            }
            host.sending = Some(cx.spawn(async |_, _| std::future::pending::<()>().await));
            assert!(
                host.mcp_call("glint_request_send", json!({"request_id":id}), cx)
                    .is_err()
            );
            assert!(
                host.mcp_call("glint_request_select", json!({"request_id":id}), cx)
                    .is_err()
            );
            assert!(host.sending.is_some());
            call(host, "request_get", json!({"request_id":id}), cx);
            assert_eq!(
                host.workspace.entries[host.active].request.id, second,
                "reading another request must not change the active execution"
            );
            call(host, "request_cancel", json!({"request_id":second}), cx);
            assert!(host.sending.is_none());
        });
    }
    #[gpui::test]
    fn mcp_ws_commands_cursors_plugin_grants_and_response_slices(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        host.update(cx,|host,cx|{
            call(host,"collection_create",json!({"name":"API"}),cx);
            let id=call(host,"request_create",json!({"collection":"API","name":"WS","draft":{"method":"WS","url":"ws://localhost/"}}),cx)["request_id"].as_str().unwrap().to_owned();
            let plugin=host.plugin_host.read(cx).catalog().iter().find(|p|p.manifest.id=="com.wps.kso1").unwrap().clone();
            let identity=plugin.identity();let action=plugin.manifest.contributions.first().map(|c|c.id.clone()).unwrap_or_default();
            let result=call(host,"plugin_bind",json!({"request_id":id,"identity":identity,"action_id":action}),cx);
            assert_eq!(result["bindings"][0]["enabled"],true);
            assert_eq!(result["version_created"],true);
            assert_eq!(result["version"]["source"],"mcp");
            assert!(!host.version_modified(host.active,&host.snapshot(cx)));
            assert!(host.workspace.entries[0].request.draft.plugins[0].approval.matches(host.plugin_host.read(cx).catalog().iter().find(|p|p.identity()==identity).unwrap()));
            call(host,"plugin_bind",json!({"request_id":id,"identity":identity,"action_id":action,"remove":true}),cx);
            assert!(host.workspace.entries[0].request.draft.plugins.is_empty());
            assert_eq!(host.workspace.entries[0].request.versions.len(),2);
            assert_eq!(host.current_versions[0],1);
            assert!(!host.version_modified(host.active,&host.snapshot(cx)));
            let (sender,receiver)=async_channel::bounded(16);host.ws.commands=Some(sender);host.ws.connected=true;host.ws.active=true;
            call(host,"websocket_send",json!({"request_id":id,"text":"hello"}),cx);
            assert!(matches!(receiver.try_recv().unwrap(),websocket::Command::Text(text) if text=="hello"));
            host.ws.sequence=7;host.ws_append("received".into(),cx);
            let log=call(host,"websocket_read",json!({"request_id":id,"after":7}),cx);
            assert_eq!(log["messages"][0]["sequence"],8);
            assert!(call(host,"websocket_read",json!({"request_id":id,"after":8}),cx)["messages"].as_array().unwrap().is_empty());
            call(host,"websocket_clear",json!({"request_id":id}),cx);
            assert_eq!(host.ws.sequence,8);
            host.ws.active=false;host.ws.connected=false;host.ws.commands=None;
            host.workspace.entries[0].response=Some(HttpResponse{status:200,headers:vec![("Set-Cookie".into(),"secret-session".into())],text:"你好world".into(),bytes:11,json:None});
            let response=call(host,"response_read",json!({"request_id":id,"offset":1,"limit":4}),cx);
            assert_eq!(response["text"],"好w");assert_eq!(response["offset"],3);
            assert_eq!(response["headers"][0][1],"[REDACTED]");
        });
    }

    #[gpui::test]
    fn mcp_autosave_versions_persist_sources_and_reuse_existing_configs(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("autosave.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        host.update(cx, |h, cx| {
            call(h, "collection_create", json!({"name":"API"}), cx);
            h.add_request(cx);
            let id = h.workspace.entries[0].request.id.clone();
            h.workspace.entries[0].request.versions[0].tag = "人工基线".into();
            let baseline_id = h.workspace.entries[0].request.versions[0].id.clone();
            let result = call(
                h,
                "request_update",
                json!({"request_id":id,"draft":{"url":"https://example.test/mcp"}}),
                cx,
            );
            assert_eq!(result["saved"], true);
            assert_eq!(result["version_created"], true);
            assert_eq!(result["version"]["source"], "mcp");
            assert_eq!(h.workspace.entries[0].request.versions.len(), 2);
            assert!(!h.version_modified(0, &h.snapshot(cx)));
            let version_id = result["version"]["id"].clone();
            call(
                h,
                "record_tag",
                json!({"request_id":id,"record_id":version_id,"tag":"联调通过"}),
                cx,
            );
            let unchanged = call(
                h,
                "request_update",
                json!({"request_id":id,"draft":{"url":"https://example.test/mcp"}}),
                cx,
            );
            assert_eq!(unchanged["version_created"], false);
            assert_eq!(unchanged["version"]["id"], version_id);
            assert_eq!(unchanged["version"]["tag"], "联调通过");
            let inactive = call(
                h,
                "request_update",
                json!({"request_id":id,"draft":{"token":"inactive"}}),
                cx,
            );
            assert_eq!(inactive["version_created"], false);
            assert!(!h.version_modified(0, &h.snapshot(cx)));
            let restored = call(
                h,
                "request_update",
                json!({"request_id":id,"draft":{"url":""}}),
                cx,
            );
            assert_eq!(restored["version_created"], false);
            assert_eq!(restored["version"]["id"], baseline_id);
            assert_eq!(restored["version"]["source"], "manual");
            assert_eq!(restored["version"]["tag"], "人工基线");
            assert_eq!(h.current_versions[0], 1);
            assert!(!h.version_modified(0, &h.snapshot(cx)));
            assert!(h.duplicate_version.is_none());
            call(
                h,
                "request_update",
                json!({"request_id":id,"name":"renamed"}),
                cx,
            );
            assert_eq!(h.workspace.entries[0].request.versions.len(), 2);
            let stored = storage::Store::open(&path).unwrap().load().unwrap();
            assert_eq!(
                stored.requests[0].versions[0].source,
                model::VersionSource::Mcp
            );
            assert_eq!(stored.requests[0].versions[0].tag, "联调通过");
            assert_eq!(
                stored.requests[0].versions[1].source,
                model::VersionSource::Manual
            );
            let mut legacy = encode(&stored.requests[0].versions[1]);
            legacy.as_object_mut().unwrap().remove("source");
            assert_eq!(
                serde_json::from_value::<Record>(legacy).unwrap().source,
                model::VersionSource::Manual
            );
        });
        let reopened = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(cx, |h, cx| {
            assert_eq!(h.current_versions[0], 1);
            assert!(!h.version_modified(0, &h.snapshot(cx)));
        });
    }

    #[gpui::test]
    fn mcp_saves_inactive_requests_and_explicit_saves_do_not_change_editors(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| {
            Workbench::with_store(
                storage::Store::open(&directory.path().join("inactive.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(cx, |h, cx| {
            call(h, "collection_create", json!({"name":"API"}), cx);
            let first = call(h, "request_create", json!({"collection":"API","name":"first"}), cx);
            assert_eq!(first["version"]["source"], "mcp");
            call(h, "request_create", json!({"collection":"API","name":"second"}), cx);
            h.endpoint.update(cx, |e, cx| e.set_text("https://example.test/user-unsaved", cx));
            let active_draft = h.snapshot(cx);
            let updated = call(h, "request_update", json!({"request_id":first["request_id"],"draft":{"body":"inactive draft"}}), cx);
            assert_eq!(updated["version_created"], true);
            assert_eq!(h.active, 1);
            assert_eq!(h.snapshot(cx), active_draft);
            assert_eq!(h.workspace.entries[0].request.versions[0].draft.body, "inactive draft");
            h.curl.show_import = true;
            h.version_tag_edit = Some((1,"v1".into()));
            let saved = call(h, "version_save", json!({"request_id":first["request_id"]}), cx);
            assert_eq!(saved["duplicate"], true);
            assert_eq!(saved["confirmation_required"], false);
            assert_eq!(h.active, 1);
            assert!(h.curl.show_import);
            assert!(h.version_tag_edit.is_some());
            assert!(h.duplicate_version.is_none());
            h.curl.show_import = false;
            h.version_tag_edit = None;
            let saved = call(h, "version_save", json!({"request_id":h.workspace.entries[1].request.id,"tag":"explicit save"}), cx);
            assert_eq!(saved["source"], "mcp");
            assert_eq!(saved["version_created"], true);
            assert_eq!(saved["tag"], "explicit save");
            let imported = call(h, "curl_import", json!({"collection":"API","name":"imported","curl":"curl https://example.test/import"}), cx);
            assert_eq!(imported["version"]["source"], "mcp");
            assert_eq!(h.workspace.entries[2].request.versions.len(), 1);
        });
    }

    #[gpui::test]
    fn mcp_generated_versions_show_a_separate_source_badge(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = Workbench::with_store(
                storage::Store::open(&directory.path().join("badge.sqlite3")).unwrap(),
                cx,
            );
            call(&mut h, "collection_create", json!({"name":"API"}), cx);
            h.add_request(cx);
            let id = h.workspace.entries[0].request.id.clone();
            call(
                &mut h,
                "request_update",
                json!({"request_id":id,"draft":{"body":"MCP body"}}),
                cx,
            );
            let record = h.workspace.entries[0].request.versions[0].id.clone();
            call(
                &mut h,
                "record_tag",
                json!({"request_id":id,"record_id":record,"tag":"自定义标签"}),
                cx,
            );
            h.show_activity = true;
            h.activity = 0;
            h
        });
        assert!(window.debug_bounds("version-source-0").is_some());
        assert!(window.debug_bounds("version-source-1").is_none());
        host.update(window, |h, cx| {
            assert_eq!(h.workspace.entries[0].request.versions[0].tag, "自定义标签");
            assert_eq!(
                h.workspace.entries[0].request.versions[0].source,
                model::VersionSource::Mcp
            );
            assert!(!h.version_modified(0, &h.snapshot(cx)));
            h.endpoint.update(cx, |e, cx| {
                e.set_text("https://example.test/manual-edit", cx)
            });
            assert!(h.version_modified(0, &h.snapshot(cx)));
        });
    }

    #[gpui::test]
    fn mcp_triggers_id_alias_and_directory_reorder(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&directory.path().join("reorder.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(window, |h, cx| {
            call(h, "collection_create", json!({"name":"API"}), cx);
            call(
                h,
                "directory_create",
                json!({"collection":"API","name":"Group"}),
                cx,
            );
            let auth_req = call(
                h,
                "request_create",
                json!({"collection":"API","path":"Group","name":"Token"}),
                cx,
            );
            assert_eq!(auth_req["id"], auth_req["request_id"]);
            let auth_id = auth_req["id"].as_str().unwrap().to_owned();

            let r1 = call(
                h,
                "request_create",
                json!({
                    "collection":"API",
                    "path":"Group",
                    "name":"First",
                    "draft":{
                        "method":"POST",
                        "url":"https://example.test/first",
                        "triggers":[{
                            "enabled":true,
                            "condition":{"kind":"variable_expired","variable":"access_token"},
                            "action":{"kind":"run_request","request_id":auth_id}
                        }]
                    }
                }),
                cx,
            );
            assert_eq!(r1["id"], r1["request_id"]);
            let r1_id = r1["id"].as_str().unwrap().to_owned();
            let got = call(h, "request_get", json!({"request_id":r1_id}), cx);
            assert_eq!(got["draft"]["triggers"].as_array().unwrap().len(), 1);
            assert_eq!(
                got["draft"]["triggers"][0]["condition"]["variable"],
                "access_token"
            );

            let r2 = call(
                h,
                "request_create",
                json!({"collection":"API","path":"Group","name":"Second"}),
                cx,
            );
            let r2_id = r2["id"].as_str().unwrap().to_owned();

            let reordered = call(
                h,
                "directory_reorder",
                json!({
                    "collection":"API",
                    "path":"Group",
                    "order":[{"request_id":r2_id},{"request_id":r1_id}]
                }),
                cx,
            );
            assert_eq!(reordered["reordered"], true);
            assert_eq!(reordered["count"], 3);

            let i_r2 = h.workspace.index_of_id(&r2_id).unwrap();
            let i_r1 = h.workspace.index_of_id(&r1_id).unwrap();
            let i_auth = h.workspace.index_of_id(&auth_id).unwrap();
            assert!(h.workspace.entries[i_r2].request.tree_order < h.workspace.entries[i_r1].request.tree_order);
            assert!(h.workspace.entries[i_r1].request.tree_order < h.workspace.entries[i_auth].request.tree_order);
        });
    }
}
