use crate::model::{
    EnrichResult, EnricherPlugin, ListRequest, ListResponse, MutateRequest, PluginDescriptor,
    PluginSettingField, ProviderMeta, SourceConfig, SourceKind, WorkItem, WorkItemDetail,
};
use crate::storage;
use glint_plugin::{HostRegistry, Limits, Plugin, PluginError, PluginRuntime};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use uuid::Uuid;

pub const CONTRIBUTION_PROVIDER: &str = "requirements.provider";
pub const CONTRIBUTION_SETTING: &str = "plugin.setting";
pub const HOOK_META: &str = "requirements.meta";
pub const HOOK_LIST: &str = "requirements.list";
pub const HOOK_DETAIL: &str = "requirements.detail";
pub const HOOK_MUTATE: &str = "requirements.mutate";

static SESSION_STORE: OnceLock<Mutex<HashMap<Uuid, BTreeMap<String, Value>>>> = OnceLock::new();

fn session_map() -> &'static Mutex<HashMap<Uuid, BTreeMap<String, Value>>> {
    SESSION_STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn inspect_plugin(plugin_dir: &str) -> Result<PluginDescriptor, String> {
    let trimmed = plugin_dir.trim();
    if trimmed.is_empty() {
        return Err("插件目录不能为空".into());
    }
    let plugin = Plugin::load(Path::new(trimmed)).map_err(|e| format!("加载插件失败：{e}"))?;
    let has_provider = plugin
        .manifest
        .contributions
        .iter()
        .any(|c| c.kind == CONTRIBUTION_PROVIDER);
    if !has_provider {
        return Err(format!(
            "插件 {} 未声明 `{CONTRIBUTION_PROVIDER}` 贡献点",
            plugin.manifest.name
        ));
    }
    let settings = extract_setting_fields(&plugin);
    Ok(PluginDescriptor {
        id: plugin.manifest.id,
        name: plugin.manifest.name,
        version: plugin.manifest.version,
        settings,
    })
}

fn extract_setting_fields(plugin: &Plugin) -> Vec<PluginSettingField> {
    plugin
        .manifest
        .contributions
        .iter()
        .filter(|c| c.kind == CONTRIBUTION_SETTING)
        .map(|c| {
            let data = c.data.as_ref();
            PluginSettingField {
                id: c.id.clone(),
                title: c.title.clone(),
                default: data
                    .and_then(|d| d.get("default"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                description: data
                    .and_then(|d| d.get("description"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                placeholder: data
                    .and_then(|d| d.get("placeholder"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            }
        })
        .collect()
}

fn resolved_settings(plugin: &Plugin, overrides: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for field in extract_setting_fields(plugin) {
        map.insert(field.id, field.default);
    }
    for (k, v) in overrides {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            map.insert(k.clone(), trimmed.to_owned());
        }
    }
    map
}

fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut cur = err.source();
    while let Some(src) = cur {
        let s = src.to_string();
        if !parts.last().is_some_and(|p| p == &s) {
            parts.push(s);
        }
        cur = src.source();
    }
    parts.join(" -> ")
}

fn execute_http_request(options: &Value) -> Result<Value, PluginError> {
    let url = options
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .ok_or_else(|| PluginError("Invalid http.request url".into()))?;
    let method_str = options
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let method = reqwest::Method::from_bytes(method_str.as_bytes())
        .map_err(|_| PluginError("Invalid http.request method".into()))?;
    let timeout_ms = options
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(15_000)
        .clamp(1_000, 60_000);
    let skip_tls = options
        .get("skipTlsVerify")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .danger_accept_invalid_certs(skip_tls)
        .build()
        .map_err(|_| PluginError("Failed to build HTTP client".into()))?;

    let mut header_pairs: Vec<(String, String)> = Vec::new();
    let mut req = client.request(method, url);
    if let Some(headers) = options.get("headers").and_then(Value::as_object) {
        for (k, v) in headers {
            if let Some(val) = v.as_str() {
                req = req.header(k.as_str(), val);
                header_pairs.push((k.clone(), val.to_owned()));
            }
        }
    }
    #[cfg(target_os = "windows")]
    let mut body_bytes: Option<Vec<u8>> = None;
    if let Some(body) = options.get("body") {
        match body {
            Value::Null => {}
            Value::String(s) => {
                req = req.body(s.clone());
                #[cfg(target_os = "windows")]
                {
                    body_bytes = Some(s.as_bytes().to_vec());
                }
            }
            other => {
                let text = other.to_string();
                req = req
                    .header("content-type", "application/json")
                    .body(text.clone());
                header_pairs.push(("content-type".into(), "application/json".into()));
                #[cfg(target_os = "windows")]
                {
                    body_bytes = Some(text.into_bytes());
                }
            }
        }
    }

    let resp = match req.send() {
        Ok(resp) => resp,
        Err(e) => {
            #[cfg(target_os = "windows")]
            if let Ok(fallback) = execute_windows_curl_fallback(
                &method_str,
                url,
                &header_pairs,
                body_bytes.as_deref(),
                timeout_ms,
                skip_tls,
            ) {
                return Ok(fallback);
            }
            return Ok(json!({
                "status": 0,
                "headers": {},
                "body": "",
                "error": format!("HTTP 请求失败：{}", format_error_chain(&e)),
            }));
        }
    };
    let status = resp.status().as_u16();
    let mut resp_headers = serde_json::Map::new();
    for (k, v) in resp.headers() {
        if let Ok(s) = v.to_str() {
            resp_headers.insert(k.as_str().to_ascii_lowercase(), Value::String(s.to_owned()));
        }
    }
    let body = resp
        .text()
        .map_err(|_| PluginError("Failed to read HTTP response body".into()))?;
    Ok(json!({
        "status": status,
        "headers": Value::Object(resp_headers),
        "body": body,
    }))
}

#[cfg(target_os = "windows")]
fn execute_windows_curl_fallback(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout_ms: u64,
    skip_tls: bool,
) -> Result<Value, String> {
    use std::io::Write;
    use std::process::Stdio;

    let sys_curl = Path::new(r"C:\Windows\System32\curl.exe");
    let bin = if sys_curl.is_file() {
        sys_curl.as_os_str()
    } else {
        std::ffi::OsStr::new("curl.exe")
    };

    let timeout_secs = (timeout_ms / 1000).max(1).to_string();
    let mut cmd = gpui_glint::process::background_command(bin);
    cmd.arg("-sS")
        .arg("--compressed")
        .arg("-X")
        .arg(method)
        .arg("--max-time")
        .arg(&timeout_secs)
        .arg("-w")
        .arg("\n%{http_code}");
    if skip_tls {
        cmd.arg("-k");
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    if body.is_some() {
        cmd.arg("--data-binary").arg("@-");
    }
    cmd.arg(url)
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    if let Some(bytes) = body {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("curl exited with {}", output.status)
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some((body_text, code_str)) = stdout.rsplit_once('\n') else {
        return Err("Unexpected curl output".into());
    };
    let status: u16 = code_str.trim().parse().map_err(|_| "Invalid HTTP status".to_owned())?;
    if status == 0 {
        return Err("curl returned status 0".into());
    }
    Ok(json!({
        "status": status,
        "headers": {},
        "body": body_text,
    }))
}

fn invoke_plugin_hook(
    source: &SourceConfig,
    hook: &str,
    input: Value,
) -> Result<Value, String> {
    let plugin = if let Some(managed) = &source.managed_plugin {
        managed.clone()
    } else {
        let trimmed = source.plugin_dir.trim();
        if trimmed.is_empty() {
            return Err("数据源未配置插件目录".into());
        }
        Plugin::load(Path::new(trimmed)).map_err(|e| format!("加载插件失败：{e}"))?
    };
    let settings = resolved_settings(&plugin, &source.settings);
    invoke_loaded_plugin_hook(plugin, source.id, settings, hook, input)
}

fn invoke_loaded_plugin_hook(
    plugin: Plugin,
    session_id: uuid::Uuid,
    settings: std::collections::BTreeMap<String, String>,
    hook: &str,
    input: Value,
) -> Result<Value, String> {
    let hook = hook.to_owned();
    // Boa requires a larger stack than Windows' default 1 MiB thread stack in debug builds.
    let handle = std::thread::Builder::new()
        .name(format!("glint-req-plugin-{hook}"))
        .stack_size(8 * 1024 * 1024)
        .spawn(move || invoke_plugin_hook_inner(&plugin, session_id, &settings, &hook, input))
        .map_err(|e| format!("无法启动插件执行线程：{e}"))?;
    handle
        .join()
        .map_err(|_| "插件执行线程异常终止".to_owned())?
}

fn invoke_plugin_hook_inner(
    plugin: &Plugin,
    session_id: uuid::Uuid,
    settings: &std::collections::BTreeMap<String, String>,
    hook: &str,
    input: Value,
) -> Result<Value, String> {
    if !plugin.manifest.hooks.contains(hook) {
        return Err(format!("插件 {} 未实现钩子 {hook}", plugin.manifest.name));
    }

    let settings = Arc::new(settings.clone());
    let mut host = HostRegistry::default().with_crypto();

    let settings_ref = Arc::clone(&settings);
    host.register("setting.get", "http.request", move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        Ok(settings_ref
            .get(key)
            .cloned()
            .map(Value::String)
            .unwrap_or(Value::Null))
    })
    .map_err(|e| e.to_string())?;

    let source_id = session_id;
    host.register("session.get", "session.cache", move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| PluginError("Invalid session key".into()))?;
        let guard = session_map()
            .lock()
            .map_err(|_| PluginError("Session lock poisoned".into()))?;
        Ok(guard
            .get(&source_id)
            .and_then(|m| m.get(key))
            .cloned()
            .unwrap_or(Value::Null))
    })
    .map_err(|e| e.to_string())?;

    host.register("session.set", "session.cache", move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| PluginError("Invalid session key".into()))?;
        let value = args.get(1).cloned().unwrap_or(Value::Null);
        let mut guard = session_map()
            .lock()
            .map_err(|_| PluginError("Session lock poisoned".into()))?;
        let map = guard.entry(source_id).or_default();
        if value.is_null() {
            map.remove(key);
        } else {
            map.insert(key.to_owned(), value);
        }
        Ok(Value::Bool(true))
    })
    .map_err(|e| e.to_string())?;

    host.register("http.request", "http.request", |args| {
        let options = args
            .get(0)
            .ok_or_else(|| PluginError("Missing http.request options".into()))?;
        execute_http_request(options)
    })
    .map_err(|e| e.to_string())?;

    let grants = plugin.manifest.capabilities.clone();
    let limits = Limits {
        loop_iterations: 500_000,
        recursion: 128,
        max_payload_bytes: 8 * 1024 * 1024,
    };
    let mut runtime = PluginRuntime::activate(&plugin, host, grants, limits)
        .map_err(|e| format!("初始化插件运行时失败：{e}"))?;
    runtime
        .invoke(hook, &input)
        .map_err(|e| format!("执行插件钩子 {hook} 失败：{e}"))
}

// --- Public High-level Provider Operations ---

pub fn fetch_meta(source: &SourceConfig) -> Result<ProviderMeta, String> {
    match source.kind {
        SourceKind::Local => Ok(storage::local_meta()),
        SourceKind::Plugin => {
            let val = invoke_plugin_hook(source, HOOK_META, json!({}))?;
            serde_json::from_value(val).map_err(|e| format!("解析插件元数据失败：{e}"))
        }
    }
}

pub fn fetch_list(
    db_path: &Path,
    source: &SourceConfig,
    req: &ListRequest,
) -> Result<ListResponse, String> {
    let resp = read_list(db_path, source, req)?;
    if source.kind == SourceKind::Plugin {
        let _ = storage::save_cached_list(db_path, source.id, &req.view_id, &resp);
    }
    Ok(resp)
}

/// UI callers must verify the request is current before updating the shared cache.
pub(crate) fn read_list(
    db_path: &Path,
    source: &SourceConfig,
    req: &ListRequest,
) -> Result<ListResponse, String> {
    match source.kind {
        SourceKind::Local => storage::local_list(db_path, source.id, &req.view_id),
        SourceKind::Plugin => {
            let input = serde_json::to_value(req).map_err(|e| e.to_string())?;
            let val = invoke_plugin_hook(source, HOOK_LIST, input)?;
            serde_json::from_value(val).map_err(|e| format!("解析工作项列表失败：{e}"))
        }
    }
}

pub fn fetch_detail(
    db_path: &Path,
    source: &SourceConfig,
    item_id: &str,
) -> Result<WorkItemDetail, String> {
    match source.kind {
        SourceKind::Local => storage::local_detail(db_path, source.id, item_id),
        SourceKind::Plugin => {
            let val = invoke_plugin_hook(source, HOOK_DETAIL, json!({ "item_id": item_id }))?;
            serde_json::from_value(val).map_err(|e| format!("解析工作项详情失败：{e}"))
        }
    }
}

pub fn mutate_item(
    db_path: &Path,
    source: &SourceConfig,
    req: &MutateRequest,
) -> Result<Value, String> {
    match source.kind {
        SourceKind::Local => match req {
            MutateRequest::Create {
                title,
                description,
                item_type,
                priority_level,
                parent_id,
            } => {
                let item = storage::local_create(
                    db_path,
                    source.id,
                    title,
                    description,
                    item_type,
                    *priority_level,
                    parent_id.as_deref(),
                )?;
                serde_json::to_value(item).map_err(|e| e.to_string())
            }
            MutateRequest::Transition {
                item_id,
                transition_id,
                target_status_id,
            } => {
                let target = target_status_id.as_deref().unwrap_or(transition_id.as_str());
                storage::local_transition(db_path, source.id, item_id, target)?;
                Ok(json!({ "ok": true }))
            }
            MutateRequest::Comment { item_id, body } => {
                storage::local_comment(db_path, source.id, item_id, body)?;
                Ok(json!({ "ok": true }))
            }
        },
        SourceKind::Plugin => {
            let input = serde_json::to_value(req).map_err(|e| e.to_string())?;
            invoke_plugin_hook(source, HOOK_MUTATE, input)
        }
    }
}

pub fn clear_session_cache(session_id: uuid::Uuid) {
    if let Ok(mut guard) = session_map().lock() {
        guard.remove(&session_id);
    }
}

pub fn enrich_item(enrichers: &[EnricherPlugin], item: &WorkItem) -> (Vec<EnrichResult>, Vec<String>) {
    let mut results = Vec::new();
    let mut errors = Vec::new();
    let Ok(item_val) = serde_json::to_value(item) else {
        return (results, errors);
    };
    for enricher in enrichers {
        let settings = resolved_settings(&enricher.plugin, &enricher.settings);
        match invoke_loaded_plugin_hook(
            enricher.plugin.clone(),
            enricher.session_id,
            settings,
            &enricher.hook,
            json!({ "item": item_val }),
        ) {
            Ok(val) => match serde_json::from_value::<EnrichResult>(val) {
                Ok(parsed) => {
                    if let Some(err) = parsed.error.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        errors.push(format!(
                            "关联插件「{}」：{}",
                            enricher.plugin.manifest.name, err
                        ));
                    }
                    if !parsed.web_links.is_empty() || !parsed.fields.is_empty() {
                        results.push(parsed);
                    }
                }
                Err(err) => {
                    errors.push(format!(
                        "关联插件「{}」返回格式错误：{err}",
                        enricher.plugin.manifest.name
                    ));
                }
            },
            Err(err) => {
                errors.push(format!(
                    "关联插件「{}」执行失败：{err}",
                    enricher.plugin.manifest.name
                ));
            }
        }
    }
    (results, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PriorityLevel;

    #[test]
    fn local_provider_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("req.db");
        let source = SourceConfig::local_default();
        let meta = fetch_meta(&source).unwrap();
        assert!(meta.supports_write);
        assert!(!meta.views.is_empty());

        mutate_item(
            &db,
            &source,
            &MutateRequest::Create {
                title: "支持插件化需求数据源".into(),
                description: "测试正文".into(),
                item_type: "需求".into(),
                priority_level: PriorityLevel::High,
                parent_id: None,
            },
        )
        .unwrap();

        let list = fetch_list(
            &db,
            &source,
            &ListRequest {
                view_id: "active".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].key, "REQ-1");

        let detail = fetch_detail(&db, &source, &list.items[0].id).unwrap();
        assert_eq!(detail.description, "测试正文");

        mutate_item(
            &db,
            &source,
            &MutateRequest::Transition {
                item_id: list.items[0].id.clone(),
                transition_id: "done".into(),
                target_status_id: Some("done".into()),
            },
        )
        .unwrap();

        let active_after = fetch_list(
            &db,
            &source,
            &ListRequest {
                view_id: "active".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(active_after.items.is_empty());
    }

    #[test]
    fn plugin_provider_executes_in_boa_runtime() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("glint-plugin.json"),
            r#"{
                "id": "test.mock-req",
                "name": "Mock Provider",
                "version": "1.0.0",
                "api_version": 1,
                "entry": "main.js",
                "capabilities": ["http.request"],
                "hooks": ["requirements.meta", "requirements.list", "requirements.detail"],
                "contributions": [
                    {
                        "id": "mock",
                        "kind": "requirements.provider",
                        "title": "Mock",
                        "hook": "requirements.meta"
                    },
                    {
                        "id": "prefix",
                        "kind": "plugin.setting",
                        "title": "Key 前缀",
                        "data": { "default": "MOCK" }
                    }
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("main.js"),
            r#"
            glint.on("requirements.meta", function () {
                return {
                    provider_name: "Mock",
                    supports_hierarchy: false,
                    supports_write: false,
                    views: [{ id: "all", name: "全部" }],
                    statuses: []
                };
            });
            glint.on("requirements.list", function () {
                const prefix = glint.host.call("setting.get", "prefix") || "MOCK";
                return {
                    items: [{
                        id: "1",
                        key: prefix + "-1",
                        title: "插件测试需求",
                        item_type: "需求",
                        status_id: "open",
                        status_name: "进行中",
                        status_category: "in_progress",
                        priority_level: "high",
                        priority_label: "较高"
                    }]
                };
            });
            glint.on("requirements.detail", function (req) {
                return {
                    item: { id: req.item_id, key: "MOCK-1", title: "插件测试需求" },
                    description: "来自插件的正文"
                };
            });
            "#,
        )
        .unwrap();

        let plugin_dir = dir.path().to_string_lossy().to_string();
        let desc = inspect_plugin(&plugin_dir).unwrap();
        assert_eq!(desc.id, "test.mock-req");
        assert_eq!(desc.settings.len(), 1);

        let mut settings = BTreeMap::new();
        settings.insert("prefix".into(), "ONES".into());
        let source = SourceConfig {
            id: Uuid::new_v4(),
            name: "Mock".into(),
            kind: SourceKind::Plugin,
            plugin_dir,
            settings,
            enabled: true,
            managed_identity: None,
            managed_plugin: None,
        };
        let meta = fetch_meta(&source).unwrap();
        assert_eq!(meta.provider_name, "Mock");

        let db = dir.path().join("cache.db");
        let list = fetch_list(
            &db,
            &source,
            &ListRequest {
                view_id: "all".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].key, "ONES-1");

        let detail = fetch_detail(&db, &source, "1").unwrap();
        assert_eq!(detail.description, "来自插件的正文");
    }

    #[test]
    fn enricher_plugin_executes_in_boa_runtime() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("glint-plugin.json"),
            r#"{
                "id": "test.mock-enricher",
                "name": "Mock Enricher",
                "version": "1.0.0",
                "api_version": 1,
                "entry": "main.js",
                "capabilities": ["http.request", "session.cache"],
                "hooks": ["requirements.enrich"],
                "contributions": [
                    {
                        "id": "mock-enricher",
                        "kind": "requirements.enricher",
                        "title": "Mock Enricher",
                        "hook": "requirements.enrich"
                    },
                    {
                        "id": "base-url",
                        "kind": "plugin.setting",
                        "title": "Base URL",
                        "data": { "default": "https://example.com" }
                    }
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("main.js"),
            r##"
            glint.on("requirements.enrich", function (req) {
                const base = glint.host.call("setting.get", "base-url");
                const now = Math.floor(Date.now() / 1000);
                const encoded = encodeURIComponent(String(req.item.key || ""));
                const m = String(req.item.key || "").match(/^#?(\d+)$/);
                if (!m || !now || !encoded) return { web_links: [], fields: [] };
                glint.host.call("session.set", "k", JSON.stringify({ n: m[1] }), 60);
                const cached = JSON.parse(String(glint.host.call("session.get", "k")));
                return {
                    web_links: [{ label: "发版登记 #5751", url: base + "/detail?id=" + cached.n }],
                    fields: [{ name: "发版登记", value: "#5751 · 已提测", kind: "text" }]
                };
            });
            "##,
        )
        .unwrap();

        let plugin = Plugin::load(dir.path()).unwrap();
        let enricher = EnricherPlugin {
            identity: plugin.identity(),
            session_id: Uuid::new_v4(),
            plugin,
            settings: BTreeMap::new(),
            hook: "requirements.enrich".into(),
        };
        let item = WorkItem {
            id: "task-1".into(),
            key: "#2483180".into(),
            title: "测试需求".into(),
            ..Default::default()
        };
        let (results, errors) = enrich_item(&[enricher], &item);
        assert!(errors.is_empty(), "unexpected enrich errors: {errors:?}");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].web_links.len(), 1);
        assert_eq!(results[0].web_links[0].url, "https://example.com/detail?id=2483180");
        assert_eq!(results[0].fields.len(), 1);
    }
}
