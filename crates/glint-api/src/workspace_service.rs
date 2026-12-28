//! API workspace data and domain operations. This layer has no GPUI entities or window context.
use crate::{
    environment,
    environment::EnvironmentVariables,
    http::HttpResponse,
    model::{Draft, Request, RequestGroups, RequestSlice},
    storage, updater,
};
use indexmap::IndexMap;
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct RequestRecord {
    pub request: Request,
    pub response: Option<HttpResponse>,
    pub traces: Vec<TraceEntry>,
    pub sent_request: Option<String>,
    pub sent_curl: Option<String>,
}

impl RequestRecord {
    pub fn new(request: Request) -> Self {
        Self {
            request,
            response: None,
            traces: Vec::new(),
            sent_request: None,
            sent_curl: None,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct EnvironmentEntry {
    pub name: String,
    pub variables: EnvironmentVariables,
}

pub(crate) struct Invocation {
    pub metadata: CallMetadata,
    pub name: String,
    pub arguments: Value,
    pub deadline: std::time::Instant,
    pub rejection: Option<String>,
}

pub(crate) struct ApiWorkspace {
    pub storage: storage::Store,
    pub storage_error: Option<String>,
    pub storage_dirty: bool,
    pub entries: IndexMap<String, RequestRecord>,
    pub collections: Vec<RequestGroups>,
    pub environments: Vec<EnvironmentEntry>,
    pub proxies: Vec<environment::ProxyProfile>,
    pub update_source: Option<updater::UpdateSource>,
}

pub(crate) struct ToolCommand {
    pub operation: String,
    pub arguments: Value,
    pub read_only: bool,
}

impl ToolCommand {
    #[cfg(test)]
    pub fn parse(name: &str, arguments: Value) -> Result<Self, String> {
        Self::parse_for(name, arguments, false)
    }

    pub fn parse_for(name: &str, arguments: Value, include_vault: bool) -> Result<Self, String> {
        let spec = crate::mcp_tools::catalog_for(include_vault)
            .into_iter()
            .find(|spec| spec["name"] == name)
            .ok_or("未知 MCP 工具")?;
        crate::mcp_tools::validate(&spec["inputSchema"], &arguments)?;
        Ok(Self {
            operation: name.strip_prefix("glint_").ok_or("未知工具前缀")?.into(),
            arguments,
            read_only: spec["annotations"]["readOnlyHint"] == true,
        })
    }
}

impl ApiWorkspace {
    pub fn from_stored(
        storage: storage::Store,
        ws: storage::Workspace,
        storage_error: Option<String>,
        storage_dirty: bool,
    ) -> Self {
        let mut traces = ws.traces.into_iter();
        let mut responses = ws.responses.into_iter();
        let mut previews = ws.previews.into_iter();
        let mut curls = ws.curls.into_iter();
        let mut entries = IndexMap::with_capacity(ws.requests.len());
        for mut request in ws.requests {
            if request.id.is_empty() || entries.contains_key(&request.id) {
                request.id = fresh_request_id(&entries);
            }
            let id = request.id.clone();
            entries.insert(
                id,
                RequestRecord {
                    request,
                    response: responses.next().flatten(),
                    traces: traces.next().unwrap_or_default(),
                    sent_request: previews.next().flatten(),
                    sent_curl: curls.next().flatten(),
                },
            );
        }
        let mut variables = ws.variables.into_iter();
        let environments = ws
            .environments
            .into_iter()
            .map(|name| EnvironmentEntry {
                name,
                variables: variables.next().unwrap_or_default(),
            })
            .collect();
        Self {
            storage,
            storage_error,
            storage_dirty,
            entries,
            collections: ws.collections,
            environments,
            proxies: ws.proxies,
            update_source: ws.update_source,
        }
    }

    pub fn to_stored(&self, selected_environment: usize) -> storage::Workspace {
        let count = self.entries.len();
        let mut requests = Vec::with_capacity(count);
        let mut traces = Vec::with_capacity(count);
        let mut responses = Vec::with_capacity(count);
        let mut previews = Vec::with_capacity(count);
        let mut curls = Vec::with_capacity(count);
        for record in self.entries.values() {
            requests.push(record.request.clone());
            traces.push(record.traces.clone());
            responses.push(record.response.clone());
            previews.push(record.sent_request.clone());
            curls.push(record.sent_curl.clone());
        }
        storage::Workspace {
            update_source: self.update_source.clone(),
            selected_environment,
            requests,
            collections: self.collections.clone(),
            environments: self.environment_names(),
            variables: self
                .environments
                .iter()
                .map(|entry| entry.variables.clone())
                .collect(),
            proxies: self.proxies.clone(),
            traces,
            responses,
            previews,
            curls,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn record(&self, index: usize) -> Option<&RequestRecord> {
        self.entries.get_index(index).map(|(_, record)| record)
    }

    pub fn record_mut(&mut self, index: usize) -> Option<&mut RequestRecord> {
        self.entries.get_index_mut(index).map(|(_, record)| record)
    }

    pub fn request(&self, index: usize) -> Option<&Request> {
        self.record(index).map(|record| &record.request)
    }

    pub fn request_mut(&mut self, index: usize) -> Option<&mut Request> {
        self.record_mut(index).map(|record| &mut record.request)
    }

    pub fn record_by_id(&self, id: &str) -> Option<&RequestRecord> {
        self.entries.get(id)
    }

    pub fn record_by_id_mut(&mut self, id: &str) -> Option<&mut RequestRecord> {
        self.entries.get_mut(id)
    }

    pub fn index_of_id(&self, id: &str) -> Option<usize> {
        self.entries.get_index_of(id)
    }

    pub fn requests_iter(&self) -> impl ExactSizeIterator<Item = &Request> {
        self.entries.values().map(|record| &record.request)
    }

    pub fn requests_vec(&self) -> Vec<Request> {
        self.requests_iter().cloned().collect()
    }

    pub fn replace_from_stored(&mut self, ws: storage::Workspace) {
        let mut traces = ws.traces.into_iter();
        let mut responses = ws.responses.into_iter();
        let mut previews = ws.previews.into_iter();
        let mut curls = ws.curls.into_iter();
        self.entries.clear();
        self.entries.reserve(ws.requests.len());
        for mut request in ws.requests {
            if request.id.is_empty() || self.entries.contains_key(&request.id) {
                request.id = fresh_request_id(&self.entries);
            }
            let id = request.id.clone();
            self.entries.insert(
                id,
                RequestRecord {
                    request,
                    response: responses.next().flatten(),
                    traces: traces.next().unwrap_or_default(),
                    sent_request: previews.next().flatten(),
                    sent_curl: curls.next().flatten(),
                },
            );
        }
        let mut variables = ws.variables.into_iter();
        self.environments = ws
            .environments
            .into_iter()
            .map(|name| EnvironmentEntry {
                name,
                variables: variables.next().unwrap_or_default(),
            })
            .collect();
        self.collections = ws.collections;
        self.proxies = ws.proxies;
        self.storage_dirty = true;
    }

    pub fn push_request(&mut self, request: Request) -> usize {
        self.push_record(RequestRecord::new(request))
    }

    pub fn push_record(&mut self, mut record: RequestRecord) -> usize {
        if record.request.id.is_empty() || self.entries.contains_key(&record.request.id) {
            record.request.id = fresh_request_id(&self.entries);
        }
        let id = record.request.id.clone();
        let (index, _) = self.entries.insert_full(id, record);
        index
    }

    pub fn environment(&self, index: usize) -> Option<&EnvironmentEntry> {
        self.environments.get(index)
    }

    pub fn environment_index_by_name(&self, name: &str) -> Option<usize> {
        self.environments.iter().position(|entry| entry.name == name)
    }

    /// Ancestor chain ordered from top-most parent down to `index`, guarded against cycles.
    pub fn environment_chain(&self, index: usize) -> Vec<usize> {
        environment_chain(&self.environments, index)
    }

    pub fn is_environment_ancestor(&self, ancestor: usize, candidate: usize) -> bool {
        is_environment_ancestor(&self.environments, ancestor, candidate)
    }

    /// Depth-first ordering of user-defined environments (excluding index 0) as `(index, depth)`.
    #[cfg(test)]
    pub fn environment_tree_order(&self) -> Vec<(usize, usize)> {
        environment_tree_order(&self.environments)
    }

    pub fn effective_environment_values(
        &self,
        index: usize,
        collection: Option<&str>,
    ) -> environment::EnvironmentValues {
        effective_environment_values(&self.environments, &self.collections, index, collection)
    }

    /// Merged variables visible as fallback to triggers (all ancestor + current globals,
    /// plus ancestor collection variables, excluding current environment's own collection layer).
    pub fn merged_trigger_global_variables(
        &self,
        index: usize,
        collection: Option<&str>,
    ) -> EnvironmentVariables {
        let chain = self.environment_chain(index);
        let mut merged = EnvironmentVariables::default();
        let mut apply = |source: &EnvironmentVariables| {
            for var in &source.variables {
                let existing_id = merged
                    .variables
                    .iter()
                    .find(|v| v.name == var.name)
                    .map(|v| v.id);
                if let Ok(id) = merged.save(existing_id, &var.name, &var.value, var.secret) {
                    if let Some(entry) = merged.variables.iter_mut().find(|v| v.id == id) {
                        entry.expires_at = var.expires_at;
                    }
                }
            }
        };
        for &env_idx in &chain {
            apply(&self.environments[env_idx].variables);
        }
        if let Some(collection) = collection.and_then(|name| {
            self.collections.iter().find(|c| c.collection == name)
        }) {
            for &env_idx in &chain[..chain.len().saturating_sub(1)] {
                if let Some(local) = collection.environments.get(&self.environments[env_idx].name) {
                    apply(local);
                }
            }
        }
        merged
    }

    /// Variables inherited from ancestor environments (excluding `index` itself),
    /// paired with the nearest ancestor environment name that defines each variable.
    pub fn inherited_environment_variables(
        &self,
        index: usize,
        collection: Option<&str>,
    ) -> Vec<(String, environment::Variable)> {
        inherited_environment_variables(&self.environments, &self.collections, index, collection)
    }

    pub fn is_variable_secret_in_chain(&self, index: usize, name: &str) -> bool {
        let name = name.trim();
        self.environment_chain(index).into_iter().any(|env_idx| {
            self.environments[env_idx]
                .variables
                .variables
                .iter()
                .any(|v| v.name == name && v.secret)
        })
    }

    pub fn environment_names(&self) -> Vec<String> {
        self.environments
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    pub fn delete_request(&mut self, index: usize) -> Result<Request, String> {
        self.entries
            .shift_remove_index(index)
            .map(|(_, record)| {
                self.storage_dirty = true;
                record.request
            })
            .ok_or_else(|| "请求不存在".into())
    }

    pub fn append_version(
        &mut self,
        index: usize,
        draft: Draft,
        source: crate::model::VersionSource,
    ) {
        let Some(request) = self.entries.request_at_mut(index) else {
            return;
        };
        request.draft = draft.clone();
        request.versions.insert(
            0,
            crate::model::Record {
                id: crate::model::new_id(),
                tag: String::new(),
                source,
                environment_name: None,
                draft,
                label: format!("v{}", request.versions.len() + 1),
                time: record_time(),
                detail: if source == crate::model::VersionSource::Mcp {
                    "MCP 保存请求时生成的快照"
                } else {
                    "保存请求时生成的快照"
                }
                .into(),
                elapsed_ms: None,
                exchange: None,
            },
        );
        self.storage_dirty = true;
    }

    pub fn create_environment(&mut self, name: &str) -> Result<usize, String> {
        self.create_environment_with_parent(name, None)
    }

    pub fn create_environment_with_parent(
        &mut self,
        name: &str,
        parent: Option<&str>,
    ) -> Result<usize, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("名称不能为空".into());
        }
        if self.environments.iter().any(|entry| entry.name == name) {
            return Err("环境名称已存在".into());
        }
        let parent = match parent.map(str::trim).filter(|p| !p.is_empty()) {
            Some(parent_name) => {
                let Some(parent_idx) = self.environment_index_by_name(parent_name) else {
                    return Err("父环境不存在".into());
                };
                if parent_idx == 0 {
                    return Err("不能继承内置的不使用环境项".into());
                }
                Some(parent_name.to_owned())
            }
            None => None,
        };
        let mut variables = EnvironmentVariables::default();
        variables.parent = parent;
        self.environments.push(EnvironmentEntry {
            name: name.into(),
            variables,
        });
        self.storage_dirty = true;
        Ok(self.environments.len() - 1)
    }

    pub fn set_environment_parent(
        &mut self,
        index: usize,
        parent: Option<&str>,
    ) -> Result<(), String> {
        if index == 0 {
            return Err("不能修改内置的不使用环境项".into());
        }
        if index >= self.environments.len() {
            return Err("环境不存在".into());
        }
        let parent = match parent.map(str::trim).filter(|p| !p.is_empty()) {
            Some(parent_name) => {
                let Some(parent_idx) = self.environment_index_by_name(parent_name) else {
                    return Err("父环境不存在".into());
                };
                if parent_idx == 0 {
                    return Err("不能继承内置的不使用环境项".into());
                }
                if parent_idx == index || self.is_environment_ancestor(index, parent_idx) {
                    return Err("环境继承关系不能形成循环引用".into());
                }
                Some(parent_name.to_owned())
            }
            None => None,
        };
        self.environments[index].variables.parent = parent;
        self.storage_dirty = true;
        Ok(())
    }

    pub fn rename_environment(&mut self, index: usize, name: &str) -> Result<(), String> {
        if index == 0 {
            return Err("不能修改内置的不使用环境项".into());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("名称不能为空".into());
        }
        if self
            .environments
            .iter()
            .enumerate()
            .any(|(i, entry)| i != index && entry.name == name)
        {
            return Err("环境名称已存在".into());
        }
        let old = self
            .environments
            .get(index)
            .ok_or("环境不存在")?
            .name
            .clone();
        for collection in &mut self.collections {
            if let Some(variables) = collection.environments.remove(&old) {
                collection.environments.insert(name.into(), variables);
            }
        }
        for entry in &mut self.environments {
            if entry.variables.parent.as_deref() == Some(&old) {
                entry.variables.parent = Some(name.into());
            }
        }
        self.environments[index].name = name.into();
        self.storage_dirty = true;
        Ok(())
    }

    pub fn delete_environment(&mut self, index: usize) -> Result<(), String> {
        if index == 0 {
            return Err("不能修改内置的不使用环境项".into());
        }
        if index >= self.environments.len() {
            return Err("环境不存在".into());
        }
        let entry = self.environments.remove(index);
        let promoted_parent = entry.variables.parent.clone();
        for remaining in &mut self.environments {
            if remaining.variables.parent.as_deref() == Some(entry.name.as_str()) {
                remaining.variables.parent = promoted_parent.clone();
            }
        }
        for collection in &mut self.collections {
            collection.environments.remove(&entry.name);
        }
        self.storage_dirty = true;
        Ok(())
    }
    pub fn record_call(
        &mut self,
        call: &Invocation,
        result: &Result<Value, String>,
        secrets: &[String],
    ) -> Result<(), String> {
        let mut arguments = call.arguments.clone();
        if call.name == "glint_environment_variable_set" {
            if let Some(fields) = arguments.as_object_mut() {
                fields.insert("value".into(), json!("[REDACTED]"));
            }
        }
        let mut output = match result {
            Ok(value) => json!({"result":value}),
            Err(error) => json!({"error":error}),
        };
        redact(&mut arguments);
        redact(&mut output);
        scrub_values(&mut arguments, secrets);
        scrub_values(&mut output, secrets);
        let record = crate::mcp_history::Record {
            summary: crate::mcp_history::Summary {
                id: 0,
                started_at_ms: call.metadata.started_at_ms,
                client: call.metadata.client.clone(),
                rpc_id: call.metadata.rpc_id.clone(),
                tool: crate::mcp_history::clip(&call.name, 256),
                duration_ms: call
                    .metadata
                    .started
                    .elapsed()
                    .as_millis()
                    .min(u64::MAX as u128) as u64,
                success: result.is_ok(),
                source_id: crate::mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID.into(),
                external_id: String::new(),
                workspace: String::new(),
                session_id: String::new(),
                turn_id: String::new(),
                arg_preview: String::new(),
            },
            arguments: crate::mcp_history::bounded(arguments),
            result: crate::mcp_history::bounded(output),
            error: None,
            meta: None,
        };
        self.storage.append_mcp_call(&record).map(|_| ())
    }
    pub fn create_request(
        &mut self,
        collection: usize,
        group: &str,
        title: &str,
        draft: Draft,
        source: crate::model::VersionSource,
    ) -> Result<usize, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("名称不能为空".into());
        }
        let groups = self.collections.get(collection).ok_or("集合不存在")?;
        if !groups.contains(group) {
            return Err("目录不存在".into());
        }
        let index = self.push_request(Request {
            id: crate::model::new_id(),
            tree_order: 0,
            name: title.into(),
            collection: groups.collection.clone(),
            group: group.into(),
            draft: draft.clone(),
            versions: vec![crate::model::Record {
                id: crate::model::new_id(),
                tag: String::new(),
                source,
                environment_name: None,
                draft,
                label: "v1".into(),
                time: record_time(),
                detail: "初始版本".into(),
                elapsed_ms: None,
                exchange: None,
            }],
            history: vec![],
        });
        crate::model::move_node(
            &mut self.collections,
            &mut self.entries,
            &crate::model::TreeNode::Request(index),
            &crate::model::TreeNode::Directory {
                collection,
                path: group.into(),
            },
            crate::model::Placement::Inside,
        )?;
        self.storage_dirty = true;
        Ok(index)
    }
    pub fn snapshot(&self, selected_environment: usize) -> storage::Workspace {
        self.to_stored(selected_environment)
    }

    pub fn save(&mut self, selected_environment: usize) {
        let result = self.storage.save(&self.snapshot(selected_environment));
        self.storage_error = result.err();
        if self.storage_error.is_none() {
            self.storage_dirty = false;
        }
    }

    pub fn create_collection(&mut self, name: &str) -> Result<usize, String> {
        let collection = RequestGroups::create_collection(name, &self.collections)?;
        self.collections.push(collection);
        self.storage_dirty = true;
        Ok(self.collections.len() - 1)
    }

    pub fn rename_collection(&mut self, index: usize, name: &str) -> Result<(), String> {
        RequestGroups::rename_collection(index, name, &mut self.collections, &mut self.entries)?;
        self.storage_dirty = true;
        Ok(())
    }

    pub fn create_directory(
        &mut self,
        collection: usize,
        parent: &str,
        name: &str,
    ) -> Result<String, String> {
        let path = self
            .collections
            .get_mut(collection)
            .ok_or("集合不存在")?
            .add_child(parent, name)?;
        self.storage_dirty = true;
        Ok(path)
    }

    pub fn rename_directory(
        &mut self,
        collection: usize,
        path: &str,
        name: &str,
    ) -> Result<(), String> {
        self.collections
            .get_mut(collection)
            .ok_or("集合不存在")?
            .rename(path, name, &mut self.entries)?;
        self.storage_dirty = true;
        Ok(())
    }

    pub fn delete_directory(&mut self, collection: usize, path: &str) -> Result<(), String> {
        let groups = self.collections.get_mut(collection).ok_or("集合不存在")?;
        if path.is_empty() || !groups.contains(path) {
            return Err("目录不存在；删除集合请使用 collection_delete".into());
        }
        groups.remove(path, &mut self.entries);
        self.storage_dirty = true;
        Ok(())
    }

    pub fn patch_request(
        &mut self,
        index: usize,
        title: Option<String>,
        draft: Option<Draft>,
    ) -> Result<(), String> {
        let title = title
            .map(|title| {
                let title = title.trim();
                if title.is_empty() {
                    Err("名称不能为空".to_owned())
                } else {
                    Ok(title.to_owned())
                }
            })
            .transpose()?;
        let request = self.request_mut(index).ok_or("请求不存在")?;
        if let Some(title) = title {
            request.name = title;
        }
        if let Some(draft) = draft {
            request.draft = draft;
        }
        self.storage_dirty = true;
        Ok(())
    }

    pub fn request_summary(&self, index: usize) -> Result<Value, String> {
        let request = self.request(index).ok_or("请求不存在")?;
        let record = |record: &crate::model::Record| json!({"id":record.id,"tag":record.tag,"source":record.source,"label":record.label,"time":record.time,"detail":record.detail,"environment_name":record.environment_name,"elapsed_ms":record.elapsed_ms,"hash":crate::request_fingerprint::Fingerprint::new(&record.draft).hash});
        Ok(
            json!({"id":request.id,"name":request.name,"collection":request.collection,"path":request.group,"draft":request.draft,
            "versions":request.versions.iter().map(record).collect::<Vec<_>>(),"history":request.history.iter().map(record).collect::<Vec<_>>()}),
        )
    }
}

fn fresh_request_id(entries: &IndexMap<String, RequestRecord>) -> String {
    loop {
        let candidate = crate::model::new_id();
        if !entries.contains_key(&candidate) {
            return candidate;
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TraceEntry {
    pub elapsed_ms: u128,
    pub message: String,
}

pub(crate) fn record_time() -> String {
    chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn sensitive(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "token"
            | "password"
            | "notes"
            | "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-kso-authorization"
    )
}
pub(crate) fn redact(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            let secret = fields.get("secret").and_then(Value::as_bool) == Some(true)
                || ["key", "name"].iter().any(|key| {
                    fields
                        .get(*key)
                        .and_then(Value::as_str)
                        .is_some_and(sensitive)
                });
            for (key, value) in fields {
                if sensitive(key)
                    || secret && key == "value"
                    || matches!(key.as_str(), "curl" | "preview") && value.is_string()
                {
                    if !value.is_null() {
                        *value = json!("[REDACTED]");
                    }
                } else {
                    redact(value);
                }
            }
        }
        Value::Array(items) => {
            if items.len() == 2 && items[0].as_str().is_some_and(sensitive) {
                items[1] = json!("[REDACTED]");
            } else {
                for item in items {
                    redact(item);
                }
            }
        }
        _ => {}
    }
}
pub(crate) fn patch_draft(base: &Draft, patch: &Value) -> Result<Draft, String> {
    crate::mcp_tools::validate(&crate::mcp_tools::draft_schema(), patch)?;
    let mut value = serde_json::to_value(base).expect("serializable draft");
    for (key, item) in patch.as_object().ok_or("draft 必须是对象")? {
        value[key] = item.clone();
    }
    let mut draft: Draft =
        serde_json::from_value(value).map_err(|e| format!("请求配置无效：{e}"))?;
    if patch.get("oauth").is_none() && patch.get("auth").is_some() {
        draft.oauth = None;
    }
    if draft.oauth.is_some() {
        draft.auth = false;
        draft.token.clear();
    }
    Ok(draft)
}

impl ApiWorkspace {
    pub fn log_secrets(&self) -> Vec<String> {
        let mut values = self
            .environments
            .iter()
            .map(|entry| &entry.variables)
            .chain(
                self.collections
                    .iter()
                    .flat_map(|c| c.environments.values()),
            )
            .flat_map(|env| {
                env.variables
                    .iter()
                    .filter(|v| v.secret)
                    .map(|v| v.value.clone())
            })
            .collect::<Vec<_>>();
        for request in self.requests_iter() {
            values.push(request.draft.token.clone());
            values.extend(
                request
                    .draft
                    .cookies
                    .iter()
                    .map(|cookie| cookie.value.clone()),
            );
            values.extend(
                request
                    .draft
                    .headers
                    .iter()
                    .filter(|h| {
                        matches!(
                            h.key.to_ascii_lowercase().as_str(),
                            "authorization"
                                | "cookie"
                                | "x-kso-authorization"
                                | "proxy-authorization"
                        )
                    })
                    .map(|h| h.value.clone()),
            );
        }
        values.retain(|value| value.len() >= 4);
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        values
    }
}
fn scrub_values(value: &mut serde_json::Value, secrets: &[String]) {
    match value {
        serde_json::Value::String(text) => {
            for secret in secrets {
                if text.contains(secret) {
                    *text = text.replace(secret, "[REDACTED]");
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                scrub_values(item, secrets);
            }
        }
        serde_json::Value::Object(fields) => {
            for item in fields.values_mut() {
                scrub_values(item, secrets);
            }
        }
        _ => {}
    }
}

#[derive(Clone)]
pub struct CallMetadata {
    pub client: String,
    pub rpc_id: String,
    pub started_at_ms: i64,
    pub started: std::time::Instant,
}

pub(crate) fn environment_index_by_name(
    environments: &[EnvironmentEntry],
    name: &str,
) -> Option<usize> {
    environments.iter().position(|entry| entry.name == name)
}

pub(crate) fn environment_chain(environments: &[EnvironmentEntry], index: usize) -> Vec<usize> {
    if index == 0 || index >= environments.len() {
        return vec![index.min(environments.len().saturating_sub(1))];
    }
    let mut chain = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut current = Some(index);
    while let Some(i) = current {
        if i == 0 || !visited.insert(i) {
            break;
        }
        chain.push(i);
        current = environments
            .get(i)
            .and_then(|entry| entry.variables.parent.as_deref())
            .and_then(|name| environment_index_by_name(environments, name));
    }
    chain.reverse();
    chain
}

pub(crate) fn is_environment_ancestor(
    environments: &[EnvironmentEntry],
    ancestor: usize,
    candidate: usize,
) -> bool {
    if ancestor == 0 || candidate == 0 || ancestor == candidate {
        return false;
    }
    let chain = environment_chain(environments, candidate);
    chain.len() > 1 && chain[..chain.len() - 1].contains(&ancestor)
}

pub(crate) fn environment_tree_order(environments: &[EnvironmentEntry]) -> Vec<(usize, usize)> {
    let mut order = Vec::new();
    let mut visited = std::collections::HashSet::new();
    fn visit(
        environments: &[EnvironmentEntry],
        index: usize,
        depth: usize,
        visited: &mut std::collections::HashSet<usize>,
        order: &mut Vec<(usize, usize)>,
    ) {
        if !visited.insert(index) {
            return;
        }
        order.push((index, depth));
        let name = environments[index].name.as_str();
        for child in 1..environments.len() {
            if environments[child].variables.parent.as_deref() == Some(name) {
                visit(environments, child, depth + 1, visited, order);
            }
        }
    }
    for index in 1..environments.len() {
        let has_valid_parent = environments[index]
            .variables
            .parent
            .as_deref()
            .and_then(|name| environment_index_by_name(environments, name))
            .is_some_and(|parent| parent != 0 && parent != index);
        if !has_valid_parent {
            visit(environments, index, 0, &mut visited, &mut order);
        }
    }
    for index in 1..environments.len() {
        if !visited.contains(&index) {
            visit(environments, index, 0, &mut visited, &mut order);
        }
    }
    order
}

pub(crate) fn effective_environment_values(
    environments: &[EnvironmentEntry],
    collections: &[RequestGroups],
    index: usize,
    collection: Option<&str>,
) -> environment::EnvironmentValues {
    let mut values = environment::EnvironmentValues::new(std::collections::BTreeMap::new());
    let chain = environment_chain(environments, index);
    for &env_idx in &chain {
        values.0.extend(environments[env_idx].variables.values().0);
    }
    if let Some(collection) = collection.and_then(|name| {
        collections.iter().find(|c| c.collection == name)
    }) {
        for &env_idx in &chain {
            if let Some(local) = collection.environments.get(&environments[env_idx].name) {
                values.0.extend(local.values().0);
            }
        }
        values.1 = collection.file_variables.clone();
    }
    values
}

pub(crate) fn inherited_environment_variables(
    environments: &[EnvironmentEntry],
    collections: &[RequestGroups],
    index: usize,
    collection: Option<&str>,
) -> Vec<(String, environment::Variable)> {
    let chain = environment_chain(environments, index);
    if chain.len() <= 1 {
        return Vec::new();
    }
    let ancestors = &chain[..chain.len() - 1];
    let mut map: IndexMap<String, (String, environment::Variable)> = IndexMap::new();
    if let Some(collection) = collection.and_then(|name| {
        collections.iter().find(|c| c.collection == name)
    }) {
        for &env_idx in ancestors {
            let source = environments[env_idx].name.clone();
            if let Some(local) = collection.environments.get(&source) {
                for var in &local.variables {
                    map.insert(var.name.clone(), (source.clone(), var.clone()));
                }
            }
        }
    } else {
        for &env_idx in ancestors {
            let source = environments[env_idx].name.clone();
            for var in &environments[env_idx].variables.variables {
                map.insert(var.name.clone(), (source.clone(), var.clone()));
            }
        }
    }
    map.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(path: &std::path::Path) -> ApiWorkspace {
        let mut storage = storage::Store::open(path).unwrap();
        let data = storage.load().unwrap();
        ApiWorkspace::from_stored(storage, data, None, false)
    }

    #[test]
    fn workspace_domain_runs_without_gpui_and_persists_stable_ids() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let mut api = workspace(&path);
        let collection = api.create_collection("Service").unwrap();
        let environment = api.create_environment("Development").unwrap();
        api.collections[collection]
            .environments
            .insert("Development".into(), EnvironmentVariables::default());
        api.rename_environment(environment, "Production").unwrap();
        assert!(
            api.collections[collection]
                .environments
                .contains_key("Production")
        );
        assert!(api.delete_environment(0).is_err());
        api.delete_environment(environment).unwrap();
        assert!(
            !api.collections[collection]
                .environments
                .contains_key("Production")
        );
        assert_eq!(api.environments.len(), 1);
        api.create_directory(collection, "", "v1").unwrap();
        let draft = patch_draft(
            &Draft::default(),
            &json!({"method":"POST","url":"https://example.test/users"}),
        )
        .unwrap();
        let request = api
            .create_request(
                collection,
                "v1",
                "Create user",
                draft,
                crate::model::VersionSource::Mcp,
            )
            .unwrap();
        let id = api.request(request).unwrap().id.clone();
        assert_eq!(api.index_of_id(&id), Some(request));
        assert!(api.record_by_id(&id).is_some());
        api.rename_collection(collection, "Renamed").unwrap();
        api.rename_directory(collection, "v1", "v2").unwrap();
        assert_eq!(api.request(request).unwrap().collection, "Renamed");
        assert_eq!(api.request(request).unwrap().group, "v2");
        assert!(api.patch_request(request, Some("  ".into()), None).is_err());
        assert_eq!(api.request(request).unwrap().name, "Create user");
        api.patch_request(request, Some("Updated".into()), None)
            .unwrap();
        api.delete_directory(collection, "v2").unwrap();
        assert_eq!(api.request(request).unwrap().group, "");
        assert_eq!(api.request_summary(request).unwrap()["id"], id);
        api.save(0);
        assert!(api.storage_error.is_none());
        assert!(!api.storage_dirty);
        drop(api);
        let api = workspace(&path);
        assert_eq!(api.request(0).unwrap().id, id);
        assert_eq!(api.request(0).unwrap().name, "Updated");
        assert_eq!(
            api.request(0).unwrap().versions[0].source,
            crate::model::VersionSource::Mcp
        );
    }

    #[test]
    fn delete_request_preserves_indexmap_order_and_response_pairing() {
        let directory = tempfile::tempdir().unwrap();
        let mut api = workspace(&directory.path().join("workspace.sqlite3"));
        let collection = api.create_collection("Core").unwrap();
        let first = api
            .create_request(
                collection,
                "",
                "First",
                Draft::default(),
                crate::model::VersionSource::Manual,
            )
            .unwrap();
        let second = api
            .create_request(
                collection,
                "",
                "Second",
                Draft::default(),
                crate::model::VersionSource::Manual,
            )
            .unwrap();
        let third = api
            .create_request(
                collection,
                "",
                "Third",
                Draft::default(),
                crate::model::VersionSource::Manual,
            )
            .unwrap();
        api.record_mut(third).unwrap().sent_curl = Some("curl https://third".into());
        api.record_mut(third).unwrap().traces.push(TraceEntry {
            elapsed_ms: 12,
            message: "third trace".into(),
        });
        let third_id = api.request(third).unwrap().id.clone();

        let removed = api.delete_request(second).unwrap();
        assert_eq!(removed.name, "Second");
        assert!(api.record_by_id(&removed.id).is_none());
        assert_eq!(api.len(), 2);
        assert_eq!(api.request(first).unwrap().name, "First");
        assert_eq!(api.index_of_id(&third_id), Some(1));
        let third_record = api.record(1).unwrap();
        assert_eq!(third_record.request.name, "Third");
        assert_eq!(
            third_record.sent_curl.as_deref(),
            Some("curl https://third")
        );
        assert_eq!(third_record.traces.len(), 1);

        let stored = api.to_stored(0);
        assert_eq!(stored.requests.len(), 2);
        assert_eq!(stored.curls[1].as_deref(), Some("curl https://third"));
        let roundtrip = ApiWorkspace::from_stored(api.storage, stored, None, false);
        assert_eq!(roundtrip.index_of_id(&third_id), Some(1));
        assert_eq!(
            roundtrip
                .record_by_id(&third_id)
                .unwrap()
                .sent_curl
                .as_deref(),
            Some("curl https://third")
        );
    }

    #[test]
    fn service_validates_commands_and_redacts_audit_without_a_view() {
        let directory = tempfile::tempdir().unwrap();
        let mut api = workspace(&directory.path().join("workspace.sqlite3"));
        assert!(ToolCommand::parse("glint_missing", json!({})).is_err());
        assert!(ToolCommand::parse("glint_collection_create", json!({"name":42})).is_err());
        let command =
            ToolCommand::parse("glint_request_get", json!({"request_id":"test"})).unwrap();
        assert!(command.read_only);
        let call = Invocation {
            metadata: CallMetadata {
                client: "headless-test".into(),
                rpc_id: "1".into(),
                started_at_ms: 1,
                started: std::time::Instant::now(),
            },
            name: "glint_environment_variable_set".into(),
            arguments: json!({"value":"private-value"}),
            deadline: std::time::Instant::now(),
            rejection: None,
        };
        api.record_call(
            &call,
            &Err("failed: private-value".into()),
            &["private-value".into()],
        )
        .unwrap();
        let page = api
            .storage
            .mcp_call_page("headless-test", None, None, 10)
            .unwrap();
        let record = api.storage.mcp_call_record(page.rows[0].id).unwrap();
        assert!(!record.summary.success);
        assert!(!record.arguments.to_string().contains("private-value"));
        assert!(!record.result.to_string().contains("private-value"));
    }

    #[test]
    fn parent_child_environments_inherit_override_validate_and_maintain_links() {
        let directory = tempfile::tempdir().unwrap();
        let mut api = workspace(&directory.path().join("hierarchy.sqlite3"));
        api.create_collection("API").unwrap();

        let base = api.create_environment("Base").unwrap();
        let staging = api
            .create_environment_with_parent("Staging", Some("Base"))
            .unwrap();
        let feature = api
            .create_environment_with_parent("Feature", Some("Staging"))
            .unwrap();

        // Globals across 3 levels
        api.environments[base]
            .variables
            .save(None, "base_url", "https://base.test", false)
            .unwrap();
        api.environments[base]
            .variables
            .save(None, "shared", "from-base", false)
            .unwrap();
        api.environments[base]
            .variables
            .save(None, "api_token", "base-secret", true)
            .unwrap();

        api.environments[staging]
            .variables
            .save(None, "base_url", "https://staging.test", false)
            .unwrap();
        api.environments[staging]
            .variables
            .save(None, "staging_only", "s1", false)
            .unwrap();

        api.environments[feature]
            .variables
            .save(None, "feature_only", "f1", false)
            .unwrap();

        // Collection overrides on Base and Feature
        api.collections[0]
            .environments
            .entry("Base".into())
            .or_default()
            .save(None, "shared", "from-base-collection", false)
            .unwrap();
        api.collections[0]
            .environments
            .entry("Base".into())
            .or_default()
            .save(None, "col_only", "from-base-col", false)
            .unwrap();
        api.collections[0]
            .environments
            .entry("Feature".into())
            .or_default()
            .save(None, "col_only", "from-feature-col", false)
            .unwrap();

        // Global-only resolution
        let global_vals = api.effective_environment_values(feature, None);
        assert_eq!(global_vals.0["base_url"], "https://staging.test");
        assert_eq!(global_vals.0["shared"], "from-base");
        assert_eq!(global_vals.0["api_token"], "base-secret");
        assert_eq!(global_vals.0["staging_only"], "s1");
        assert_eq!(global_vals.0["feature_only"], "f1");

        // Collection resolution: ancestor global -> current global -> ancestor collection -> current collection
        let col_vals = api.effective_environment_values(feature, Some("API"));
        assert_eq!(col_vals.0["base_url"], "https://staging.test");
        assert_eq!(col_vals.0["shared"], "from-base-collection");
        assert_eq!(col_vals.0["col_only"], "from-feature-col");
        assert_eq!(col_vals.0["feature_only"], "f1");

        // Inherited list attributes nearest ancestor
        let inherited = api.inherited_environment_variables(feature, None);
        let base_url_entry = inherited
            .iter()
            .find(|(_, v)| v.name == "base_url")
            .unwrap();
        assert_eq!(base_url_entry.0, "Staging");
        assert_eq!(base_url_entry.1.value, "https://staging.test");
        let shared_entry = inherited.iter().find(|(_, v)| v.name == "shared").unwrap();
        assert_eq!(shared_entry.0, "Base");

        // Secret propagation and tree order
        assert!(api.is_variable_secret_in_chain(feature, "api_token"));
        assert!(!api.is_variable_secret_in_chain(feature, "shared"));
        assert_eq!(
            api.environment_tree_order(),
            vec![(base, 0), (staging, 1), (feature, 2)]
        );

        // Cycle & invalid parent guards
        assert!(api.set_environment_parent(base, Some("Base")).is_err());
        assert!(api.set_environment_parent(base, Some("Feature")).is_err());
        assert!(api.set_environment_parent(base, Some("不使用环境")).is_err());
        assert!(api.set_environment_parent(base, Some("Missing")).is_err());
        assert!(api.set_environment_parent(0, Some("Base")).is_err());

        // Storage validation accepts valid hierarchy and rejects cyclic/invalid ones
        let stored = api.to_stored(feature);
        stored.validate().unwrap();
        let mut cyclic = stored.clone();
        cyclic.variables[base].parent = Some("Feature".into());
        assert!(cyclic.validate().is_err());
        let mut col_parent = stored.clone();
        col_parent.collections[0]
            .environments
            .get_mut("Base")
            .unwrap()
            .parent = Some("Staging".into());
        assert!(col_parent.validate().is_err());

        // Rename parent updates child reference
        api.rename_environment(base, "Core").unwrap();
        assert_eq!(
            api.environments[staging].variables.parent.as_deref(),
            Some("Core")
        );

        // Delete middle parent promotes child to grandparent
        api.delete_environment(staging).unwrap();
        let new_feature = api.environment_index_by_name("Feature").unwrap();
        assert_eq!(
            api.environments[new_feature].variables.parent.as_deref(),
            Some("Core")
        );
        let after_delete = api.effective_environment_values(new_feature, None);
        assert_eq!(after_delete.0["base_url"], "https://base.test");
        assert_eq!(after_delete.0["feature_only"], "f1");
        assert!(!after_delete.0.contains_key("staging_only"));
        api.to_stored(new_feature).validate().unwrap();
    }
}
