mod env_and_system;
mod requests_and_workspace;
#[cfg(test)]
mod tests;

use super::*;
use serde_json::{Value, json};

pub type ExtraMcpToolHandler = std::sync::Arc<
    dyn Fn(&str, Value, &mut gpui::App) -> Option<Result<Value, String>> + Send + Sync,
>;

#[derive(Default)]
pub(crate) struct ServerState {
    pub(crate) server: Option<mcp::Server>,
    pub(crate) task: Option<Task<()>>,
    pub(crate) server_error: Option<String>,
    pub(crate) extra_handlers: Vec<ExtraMcpToolHandler>,
}

pub(super) enum McpOutcome {
    Handled(Value),
    EarlyReturn(Value),
    Unhandled,
}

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
use crate::workspace_service::redact;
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
                self.mcp_server.server = Some(server);
                self.mcp_server.task = Some(cx.spawn(async move |this, cx| {
                    while let Ok(call) = receiver.recv().await {
                        let _ = this.update(cx, |this, cx| {
                            this.execute_mcp_call(call, cx);
                        });
                    }
                }));
            }
            Err(error) => {
                self.mcp_server.server_error = Some(error);
            }
        }
        let status = mcp_history_ui::HostStatus {
            connected: self.mcp_server.server.is_some(),
            server_error: self.mcp_server.server_error.clone(),
        };
        self.mcp_history
            .update(cx, |view, cx| view.set_host_status(status, cx));
    }
    pub(super) fn execute_mcp_call(&mut self, call: mcp::Call, cx: &mut Context<Self>) {
        let result = self.execute_workspace_tool(
            crate::workspace_service::Invocation {
                metadata: call.metadata,
                name: call.name,
                arguments: call.arguments,
                deadline: call.deadline,
                rejection: call.rejection,
            },
            cx,
        );
        let _ = call.reply.send(result);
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
            if !self.ws.read(cx).active {
                self.mcp_idle()?;
            }
            self.choose(index, cx);
        }
        Ok(())
    }
    pub(super) fn mcp_environment_options(&mut self, selected: usize, cx: &mut Context<Self>) {
        self.oauth.update(cx, |view, _| view.reset_session());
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
    fn mcp_status(&self, index: usize, cx: &App) -> Value {
        let active = index == self.active;
        let record = &self.workspace.entries[index];
        let response = record.response.as_ref();
        let background = self.background_tasks.ws_background.get(&record.request.id);
        let ws = self.ws.read(cx);
        json!({"request_id":record.request.id,"active":active,"running":if active { self.sending.is_some() || ws.active } else { background.is_some_and(|state| state.active) },
            "websocket_connected":if active { ws.connected } else { background.is_some_and(|state| state.connected) },"sse":response.is_some_and(HttpResponse::is_event_stream),
            "status":response.map(|r| r.status),"bytes":response.map(|r| r.bytes),
            "notice":if active {Some(&self.notice)} else {None},"error":if active {self.error.as_ref()} else {None}})
    }
    pub(super) fn mcp_call(
        &mut self,
        tool: &str,
        args: Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let extra_handlers = self.mcp_server.extra_handlers.clone();
        for handler in &extra_handlers {
            if let Some(result) = handler(tool, args.clone(), cx) {
                return result;
            }
        }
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
        let mut result = match self.mcp_call_requests_and_workspace(operation, &args, cx)? {
            McpOutcome::Handled(value) => value,
            McpOutcome::EarlyReturn(value) => return Ok(value),
            McpOutcome::Unhandled => match self.mcp_call_env_and_system(operation, &args, cx)? {
                McpOutcome::Handled(value) => value,
                McpOutcome::EarlyReturn(value) => return Ok(value),
                McpOutcome::Unhandled => return Err("工具未实现".into()),
            },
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
    fn mcp_update_status(&self, cx: &App) -> Value {
        self.update.read(cx).mcp_status_json()
    }
}

