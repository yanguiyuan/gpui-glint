use super::*;
pub use glint_plugin_host::worker::{
    HTTP_CONFIG_IPC_KEY, HttpWorkerConfig, Job, MAX_OUTPUT, SESSION_IPC_KEY, SETTING_IPC_PREFIX,
};
#[cfg(test)]
pub(super) use glint_plugin_host::worker::parse_worker_response_with_session;

#[cfg(test)]
pub(super) fn parse_worker_response(
    status: std::process::ExitStatus,
    text: &str,
) -> Result<Value, String> {
    parse_worker_response_with_session(status, text).map(|(output, _)| output)
}

pub(super) fn output_limit(job: &Job) -> u64 {
    let kind = |kind: &str| {
        job.plugin
            .manifest
            .contributions
            .iter()
            .any(|c| c.id == job.action_id && c.kind == kind)
    };
    if kind(COLLECTION_IMPORT) {
        8 * 1024 * 1024
    } else if kind(EVENT_DECODE) {
        2 * 1024 * 1024
    } else if kind(HEADER_ACTION) {
        1024 * 1024
    } else {
        MAX_OUTPUT
    }
}

#[cfg(test)]
pub fn run_job(job: Job) -> Result<Value, String> {
    run_job_with_session(job).map(|(output, _)| output)
}

pub(crate) fn run_job_with_session(
    job: Job,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    validate(&job.plugin).map_err(|e| e.to_string())?;
    if let Some(res) = glint_plugin_host::worker::run_agent_tool_job(&job) {
        return res.map(|v| (v, BTreeMap::new()));
    }
    if let Some(import_action) = job
        .plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == job.action_id && c.kind == COLLECTION_IMPORT)
    {
        let mut plugin_settings = resolved_plugin_settings(&job.plugin, &BTreeMap::new());
        for (k, v) in &job.variables {
            if let Some(setting_id) = k.strip_prefix(SETTING_IPC_PREFIX)
                && plugin_settings.contains_key(setting_id)
            {
                plugin_settings.insert(setting_id.to_owned(), v.clone());
            }
        }
        let mut host = HostRegistry::default();
        host.register("setting.get", COLLECTION_IMPORT, move |args| {
            let key = args
                .get(0)
                .and_then(Value::as_str)
                .ok_or_else(|| PluginError("Invalid setting name".into()))?;
            Ok(plugin_settings
                .get(key)
                .cloned()
                .map(Value::String)
                .unwrap_or(Value::Null))
        })
        .map_err(|e| e.to_string())?;
        let grants = BTreeSet::from([COLLECTION_IMPORT.to_owned()]);
        let limits = Limits {
            loop_iterations: 500_000,
            recursion: 256,
            max_payload_bytes: 8 * 1024 * 1024,
        };
        let mut runtime = PluginRuntime::activate(&job.plugin, host, grants, limits)
            .map_err(|e| format!("初始化集合导入插件失败：{e}"))?;
        let output = runtime
            .invoke(&import_action.hook, &job.request)
            .map_err(|e| format!("执行集合导入插件失败：{e}"))?;
        return Ok((output, BTreeMap::new()));
    }
    let event_hook = job
        .plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == job.action_id && c.kind == EVENT_DECODE);
    let header_hook = job
        .plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == job.action_id && c.kind == HEADER_ACTION);
    let (hook, read_capability) = if let Some(action) = header_hook {
        (action.hook.as_str(), HEADER_READ)
    } else if let Some(action) = event_hook {
        (action.hook.as_str(), "event.read")
    } else {
        (action_hook(&job.plugin, &job.action_id)?, "request.read")
    };
    let allowed: BTreeSet<String> = job
        .plugin
        .manifest
        .capabilities
        .iter()
        .filter_map(|c| c.strip_prefix("environment.read.").map(str::to_owned))
        .collect();
    let mut host = HostRegistry::default().with_crypto();
    let variables = job.variables;
    let initial_session: BTreeMap<String, Value> = variables
        .get(SESSION_IPC_KEY)
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let http_cfg: HttpWorkerConfig = variables
        .get(HTTP_CONFIG_IPC_KEY)
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let session_store = std::sync::Arc::new(std::sync::Mutex::new(initial_session));
    let session_updates: std::sync::Arc<std::sync::Mutex<BTreeMap<String, Option<Value>>>> =
        std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let mut plugin_settings = resolved_plugin_settings(&job.plugin, &BTreeMap::new());
    for (k, v) in &variables {
        if let Some(setting_id) = k.strip_prefix(SETTING_IPC_PREFIX)
            && plugin_settings.contains_key(setting_id)
        {
            plugin_settings.insert(setting_id.to_owned(), v.clone());
        }
    }
    host.register("environment.get", read_capability, move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .ok_or_else(|| PluginError("Invalid variable name".into()))?;
        if !allowed.contains(key) {
            return Err(PluginError("Variable access denied".into()));
        }
        variables
            .get(key)
            .cloned()
            .map(Value::String)
            .ok_or_else(|| PluginError("Missing environment variable".into()))
    })
    .map_err(|e| e.to_string())?;
    host.register("setting.get", read_capability, move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .ok_or_else(|| PluginError("Invalid setting name".into()))?;
        Ok(plugin_settings
            .get(key)
            .cloned()
            .map(Value::String)
            .unwrap_or(Value::Null))
    })
    .map_err(|e| e.to_string())?;
    let session_get_store = std::sync::Arc::clone(&session_store);
    host.register("session.get", "session.cache", move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty() && k.len() <= 300)
            .ok_or_else(|| PluginError("Invalid session key".into()))?;
        let guard = session_get_store
            .lock()
            .map_err(|_| PluginError("Session lock poisoned".into()))?;
        Ok(guard.get(key).cloned().unwrap_or(Value::Null))
    })
    .map_err(|e| e.to_string())?;
    let session_set_store = std::sync::Arc::clone(&session_store);
    let session_set_updates = std::sync::Arc::clone(&session_updates);
    host.register("session.set", "session.cache", move |args| {
        let key = args
            .get(0)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty() && k.len() <= 300)
            .ok_or_else(|| PluginError("Invalid session key".into()))?;
        let value = args.get(1).cloned().unwrap_or(Value::Null);
        let mut store = session_set_store
            .lock()
            .map_err(|_| PluginError("Session lock poisoned".into()))?;
        let mut updates = session_set_updates
            .lock()
            .map_err(|_| PluginError("Session lock poisoned".into()))?;
        if value.is_null() {
            store.remove(key);
            updates.insert(key.to_owned(), None);
            return Ok(Value::Bool(true));
        }
        if store.len() >= 64 && !store.contains_key(key) {
            return Err(PluginError("Too many session keys".into()));
        }
        let encoded = serde_json::to_string(&value)
            .map_err(|_| PluginError("Invalid session value".into()))?;
        if encoded.len() > 32 * 1024 {
            return Err(PluginError("Session value too large".into()));
        }
        store.insert(key.to_owned(), value.clone());
        updates.insert(key.to_owned(), Some(value));
        Ok(Value::Bool(true))
    })
    .map_err(|e| e.to_string())?;
    host.register("http.request", "http.request", move |args| {
        let options = args
            .get(0)
            .ok_or_else(|| PluginError("Missing http.request options".into()))?;
        glint_plugin_host::worker::execute_worker_http_request(options, &http_cfg)
    })
    .map_err(|e| e.to_string())?;
    let grants = job.plugin.manifest.capabilities.clone();
    let mut runtime = PluginRuntime::activate(&job.plugin, host, grants, Limits::default())
        .map_err(|e| format!("初始化插件运行时或加载脚本失败：{e}"))?;
    let output = runtime
        .invoke(hook, &job.request)
        .map_err(|e| format!("执行插件钩子 {hook} 失败：{e}"))?;
    let updates = session_updates
        .lock()
        .map_err(|_| "插件会话状态异常".to_owned())?
        .clone();
    Ok((output, updates))
}

/// Early CLI path: no GPUI initialization, database access, or credential-bearing diagnostics.
pub fn worker() -> bool {
    glint_plugin_host::worker::run_worker_process(
        crate::updater::ensure_not_installing,
        output_limit,
        run_job_with_session,
    )
}

pub(crate) fn isolated(job: &Job) -> Result<Value, String> {
    glint_plugin_host::worker::isolated(job, output_limit(job))
}

pub(crate) fn isolated_with_session(
    job: &Job,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    glint_plugin_host::worker::isolated_with_session(job, output_limit(job))
}

#[cfg(test)]
pub(crate) fn isolated_at(
    job: &Job,
    executable: &std::path::Path,
    timeout: std::time::Duration,
) -> Result<Value, String> {
    glint_plugin_host::worker::isolated_at(job, executable, timeout, output_limit(job))
}

pub(super) fn resolve_variable<'a>(
    binding: &'a crate::model::BeforeAction,
    name: &'a str,
    variables: &'a crate::environment::EnvironmentValues,
) -> (&'a str, Option<&'a String>) {
    if let Some(custom) = binding
        .environment_bindings
        .get(name)
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        && let Some(value) = variables.0.get(custom)
    {
        return (custom, Some(value));
    }
    (name, variables.0.get(name))
}

pub(super) fn environment_inputs(
    binding: &crate::model::BeforeAction,
    plugin: &Plugin,
    variables: &crate::environment::EnvironmentValues,
) -> BTreeMap<String, String> {
    plugin
        .manifest
        .capabilities
        .iter()
        .filter_map(|capability| {
            let name = capability.strip_prefix("environment.read.")?;
            resolve_variable(binding, name, variables)
                .1
                .map(|value| (name.to_owned(), value.clone()))
        })
        .collect()
}

pub fn validate_variables(
    ids: &[crate::model::BeforeAction],
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
) -> Result<(), String> {
    for approval in ids.iter().filter(|action| action.enabled) {
        let plugin = catalog
            .iter()
            .find(|plugin| plugin.identity() == approval.id)
            .ok_or("启用的前置动作所属插件已被移除，请重新选择动作")?;
        action_hook(plugin, &approval.action_id)?;
        let title = plugin
            .manifest
            .contributions
            .iter()
            .find(|action| action.id == approval.action_id)
            .map(|action| action.title.as_str())
            .unwrap_or(&plugin.manifest.name);
        let mut missing = vec![];
        let mut empty = vec![];
        for name in plugin
            .manifest
            .capabilities
            .iter()
            .filter_map(|permission| permission.strip_prefix("environment.read."))
        {
            let (resolved_name, value) = resolve_variable(approval, name, variables);
            match value {
                None => missing.push(resolved_name),
                Some(value) if value.trim().is_empty() => empty.push(resolved_name),
                _ => {}
            }
        }
        let mut reasons = vec![];
        if !missing.is_empty() {
            reasons.push(format!("缺少环境变量：{}", missing.join("、")));
        }
        if !empty.is_empty() {
            reasons.push(format!("环境变量未填写：{}", empty.join("、")));
        }
        if !reasons.is_empty() {
            return Err(format!(
                "前置动作「{title}」{}。请在当前环境中配置后重试",
                reasons.join("；")
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct ApplyContext<'a> {
    pub plugin_settings: &'a BTreeMap<String, String>,
    pub sessions: &'a BTreeMap<String, BTreeMap<String, Value>>,
    pub auth_expired: bool,
    pub skip_tls_verification: bool,
    pub proxy_url: Option<&'a str>,
    pub proxy_skip_tls_verification: bool,
}

pub struct ApplyOutcome {
    pub request: crate::http::PreparedRequest,
    pub refresh_policy: Option<crate::http::RefreshPolicy>,
    pub session_updates: Vec<(String, String, Option<Value>)>,
}

pub fn apply(
    request: crate::http::PreparedRequest,
    ids: &[crate::model::BeforeAction],
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
) -> Result<crate::http::PreparedRequest, String> {
    apply_with_settings(request, ids, catalog, variables, &BTreeMap::new())
}

pub fn apply_with_settings(
    request: crate::http::PreparedRequest,
    ids: &[crate::model::BeforeAction],
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
    plugin_settings: &BTreeMap<String, String>,
) -> Result<crate::http::PreparedRequest, String> {
    let empty_sessions = BTreeMap::new();
    apply_with_context(
        request,
        ids,
        catalog,
        variables,
        &ApplyContext {
            plugin_settings,
            sessions: &empty_sessions,
            auth_expired: false,
            skip_tls_verification: false,
            proxy_url: None,
            proxy_skip_tls_verification: false,
        },
    )
    .map(|outcome| outcome.request)
}

pub fn apply_with_context(
    mut request: crate::http::PreparedRequest,
    ids: &[crate::model::BeforeAction],
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
    ctx: &ApplyContext<'_>,
) -> Result<ApplyOutcome, String> {
    validate_variables(ids, catalog, variables)?;
    let mut seen = BTreeSet::new();
    let mut families = BTreeMap::new();
    let mut combined_refresh: Option<crate::http::RefreshPolicy> = None;
    let mut session_updates: Vec<(String, String, Option<Value>)> = Vec::new();
    let mut working_sessions = ctx.sessions.clone();

    for approval in ids.iter().filter(|a| a.enabled) {
        let id = &approval.id;
        if !seen.insert((id, &approval.action_id)) {
            return Err("请求重复启用了同一插件".into());
        }
        let plugin = catalog
            .iter()
            .find(|p| &p.identity() == id)
            .ok_or("启用的插件已被移除，停止发送")?;
        validate(plugin).map_err(|e| e.to_string())?;
        if families
            .insert(plugin.family_identity(), id)
            .is_some_and(|previous| previous != id)
        {
            return Err("同一插件不能同时启用多个版本".into());
        }
        if !approval.matches(plugin) {
            return Err("插件内容或权限已变化，请在插件页重新授权后发送".into());
        }
        let mut job_variables = environment_inputs(approval, plugin, variables);
        for (setting_id, value) in resolved_plugin_settings(plugin, ctx.plugin_settings) {
            job_variables.insert(format!("{SETTING_IPC_PREFIX}{setting_id}"), value);
        }
        if plugin.manifest.capabilities.contains("session.cache") {
            let plugin_session = working_sessions
                .get(&plugin.manifest.id)
                .cloned()
                .unwrap_or_default();
            if let Ok(encoded) = serde_json::to_string(&plugin_session) {
                job_variables.insert(SESSION_IPC_KEY.to_owned(), encoded);
            }
        }
        if plugin.manifest.capabilities.contains("http.request") {
            let http_cfg = HttpWorkerConfig {
                skip_tls_verification: ctx.skip_tls_verification,
                proxy_url: ctx.proxy_url.map(str::to_owned),
                proxy_skip_tls_verification: ctx.proxy_skip_tls_verification,
            };
            if let Ok(encoded) = serde_json::to_string(&http_cfg) {
                job_variables.insert(HTTP_CONFIG_IPC_KEY.to_owned(), encoded);
            }
        }
        let mut req_payload = request.plugin_payload()?;
        if ctx.auth_expired
            && let Some(obj) = req_payload.as_object_mut()
        {
            obj.insert("authExpired".to_owned(), Value::Bool(true));
        }
        let job = Job {
            plugin: plugin.clone(),
            action_id: approval.action_id.clone(),
            request: req_payload,
            variables: job_variables,
        };
        let title = plugin
            .manifest
            .contributions
            .iter()
            .find(|action| action.id == approval.action_id)
            .map(|action| action.title.as_str())
            .unwrap_or(&plugin.manifest.name);
        let (output, updates) = isolated_with_session(&job)
            .map_err(|error| format!("前置动作「{title}」失败：{error}"))?;
        if !updates.is_empty() {
            let entry = working_sessions
                .entry(plugin.manifest.id.clone())
                .or_default();
            for (k, v) in updates {
                match &v {
                    Some(val) => {
                        entry.insert(k.clone(), val.clone());
                    }
                    None => {
                        entry.remove(&k);
                    }
                }
                session_updates.push((plugin.manifest.id.clone(), k, v));
            }
        }
        if let Some(policy) = request
            .apply_plugin_headers_with_refresh(&output, &plugin.manifest.capabilities)
            .map_err(|error| format!("前置动作「{title}」无法应用请求头：{error}"))?
        {
            let target = combined_refresh.get_or_insert_with(Default::default);
            for status in policy.statuses {
                if !target.statuses.contains(&status) {
                    target.statuses.push(status);
                }
            }
            for needle in policy.body_contains {
                if !target.body_contains.contains(&needle) {
                    target.body_contains.push(needle);
                }
            }
        }
    }
    Ok(ApplyOutcome {
        request,
        refresh_policy: combined_refresh,
        session_updates,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedEvent {
    pub data: String,
    pub title: Option<String>,
}
impl From<String> for DecodedEvent {
    fn from(data: String) -> Self {
        Self { data, title: None }
    }
}
#[cfg(test)]
pub fn decode_event(
    binding: &crate::model::BeforeAction,
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
    text: &str,
) -> Result<String, String> {
    decode_event_presentation(binding, catalog, variables, text).map(|event| event.data)
}
pub fn decode_event_presentation(
    binding: &crate::model::BeforeAction,
    catalog: &[Plugin],
    variables: &crate::environment::EnvironmentValues,
    text: &str,
) -> Result<DecodedEvent, String> {
    let plugin = catalog
        .iter()
        .find(|p| p.identity() == binding.id)
        .ok_or("事件解密插件已被移除，请重新选择")?;
    if !binding.enabled || !binding.matches(plugin) {
        return Err("事件解密插件或权限已变化，请重新选择插件".into());
    }
    if !plugin
        .manifest
        .contributions
        .iter()
        .any(|c| c.id == binding.action_id && c.kind == EVENT_DECODE)
    {
        return Err("插件不支持事件解密".into());
    }
    let mut inputs = BTreeMap::new();
    for key in plugin
        .manifest
        .capabilities
        .iter()
        .filter_map(|c| c.strip_prefix("environment.read."))
    {
        let (resolved_name, value) = resolve_variable(binding, key, variables);
        let value = value
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("请在当前环境配置 {resolved_name}"))?;
        inputs.insert(key.to_owned(), value.clone());
    }
    let request = serde_json::from_str(text).map_err(|_| "接收消息不是有效 JSON，无法解密")?;
    let output = isolated(&Job {
        plugin: plugin.clone(),
        action_id: binding.action_id.clone(),
        request,
        variables: inputs,
    })?;
    event_presentation(output)
}
#[cfg(test)]
pub(super) fn event_output(output: Value) -> Result<String, String> {
    event_presentation(output).map(|event| event.data)
}
pub(super) fn event_presentation(output: Value) -> Result<DecodedEvent, String> {
    if let Some(error) = output.get("error").and_then(Value::as_str) {
        return Err(error.chars().take(300).collect());
    }
    let data = output.get("data").ok_or("事件解密插件没有返回 data")?;
    let title = output
        .get("title")
        .and_then(Value::as_str)
        .map(|title| {
            title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect::<String>()
        })
        .filter(|title| !title.is_empty());
    Ok(DecodedEvent {
        data: serde_json::to_string(data).map_err(|_| "无法读取事件解密结果")?,
        title,
    })
}
