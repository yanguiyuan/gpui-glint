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
        let name = name.trim();
        if name.is_empty() {
            return Err("名称不能为空".into());
        }
        if self.environments.iter().any(|entry| entry.name == name) {
            return Err("环境名称已存在".into());
        }
        self.environments.push(EnvironmentEntry {
            name: name.into(),
            variables: EnvironmentVariables::default(),
        });
        self.storage_dirty = true;
        Ok(self.environments.len() - 1)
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
            },
            arguments: crate::mcp_history::bounded(arguments),
            result: crate::mcp_history::bounded(output),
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
}
