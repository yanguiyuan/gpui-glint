use super::*;

pub(super) const MAX_JOB: u64 = 12 * 1024 * 1024;
pub(super) const MAX_OUTPUT: u64 = 64 * 1024;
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
#[derive(Serialize, Deserialize)]
pub struct Job {
    pub plugin: Plugin,
    #[serde(default)]
    pub action_id: String,
    pub request: Value,
    pub variables: BTreeMap<String, String>,
}


#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct HttpWorkerConfig {
    #[serde(default)]
    skip_tls_verification: bool,
    #[serde(default)]
    proxy_url: Option<String>,
    #[serde(default)]
    proxy_skip_tls_verification: bool,
}

pub(super) fn execute_worker_http_request(
    options: &Value,
    http_cfg: &HttpWorkerConfig,
) -> Result<Value, PluginError> {
    let obj = options
        .as_object()
        .ok_or_else(|| PluginError("Invalid http.request options".into()))?;
    let raw_url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 4096)
        .ok_or_else(|| PluginError("Invalid http.request url".into()))?;
    let parsed_url =
        reqwest::Url::parse(raw_url).map_err(|_| PluginError("Invalid http.request url".into()))?;
    if !matches!(parsed_url.scheme(), "http" | "https") || parsed_url.host_str().is_none() {
        return Err(PluginError("Only http/https URLs are allowed".into()));
    }
    let method_str = obj
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .trim()
        .to_ascii_uppercase();
    let method = match method_str.as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "DELETE" => reqwest::Method::DELETE,
        "PATCH" => reqwest::Method::PATCH,
        "HEAD" => reqwest::Method::HEAD,
        _ => return Err(PluginError("Unsupported HTTP method".into())),
    };
    let timeout_ms = obj
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(10_000)
        .clamp(100, 15_000);
    let follow_redirects = obj
        .get("followRedirects")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let skip_tls = obj
        .get("skipTlsVerification")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || http_cfg.skip_tls_verification
        || (http_cfg.proxy_url.is_some() && http_cfg.proxy_skip_tls_verification);

    let host_str = parsed_url.host_str().unwrap_or_default();
    let is_private_or_ip =
        host_str == "localhost" || host_str.parse::<std::net::IpAddr>().is_ok();

    let mut client_builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .danger_accept_invalid_certs(skip_tls)
        .redirect(if follow_redirects {
            reqwest::redirect::Policy::limited(5)
        } else {
            reqwest::redirect::Policy::none()
        });
    if let Some(proxy_url) = http_cfg.proxy_url.as_deref().filter(|s| !s.trim().is_empty()) {
        let proxy = reqwest::Proxy::all(proxy_url)
            .map_err(|_| PluginError("Invalid proxy configuration".into()))?;
        client_builder = client_builder.proxy(proxy);
    } else if is_private_or_ip {
        client_builder = client_builder.no_proxy();
    }
    let client = client_builder
        .build()
        .map_err(|_| PluginError("Failed to build HTTP client".into()))?;

    let mut req = client.request(method, parsed_url);
    if let Some(headers_obj) = obj.get("headers").and_then(Value::as_object) {
        if headers_obj.len() > 64 {
            return Err(PluginError("Too many HTTP request headers".into()));
        }
        for (name, val) in headers_obj {
            let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| PluginError("Invalid HTTP header name".into()))?;
            let val_str = val
                .as_str()
                .ok_or_else(|| PluginError("Invalid HTTP header value".into()))?;
            let header_val = reqwest::header::HeaderValue::from_str(val_str)
                .map_err(|_| PluginError("Invalid HTTP header value".into()))?;
            req = req.header(header_name, header_val);
        }
    }
    if let Some(body) = obj.get("body") {
        if !body.is_null() {
            let body_text = match body {
                Value::String(s) => s.clone(),
                other => serde_json::to_string(other)
                    .map_err(|_| PluginError("Invalid HTTP request body".into()))?,
            };
            if body_text.len() > 2 * 1024 * 1024 {
                return Err(PluginError("HTTP request body too large".into()));
            }
            req = req.body(body_text);
        }
    }
    let resp = req
        .send()
        .map_err(|e| PluginError(format!("HTTP request failed: {e}")))?;
    let status = resp.status().as_u16();
    let mut headers = serde_json::Map::new();
    let mut set_cookies = Vec::new();
    let mut cookies = serde_json::Map::new();
    for (name, val) in resp.headers().iter() {
        let Ok(text) = val.to_str() else { continue };
        let lower = name.as_str().to_ascii_lowercase();
        if lower == "set-cookie" {
            set_cookies.push(Value::String(text.to_owned()));
            let pair = text.split(';').next().unwrap_or_default();
            if let Some((cookie_name, cookie_val)) = pair.split_once('=') {
                let cookie_name = cookie_name.trim();
                let cookie_val = cookie_val.trim();
                if !cookie_name.is_empty() {
                    if cookie_val.is_empty() {
                        cookies.remove(cookie_name);
                    } else {
                        cookies.insert(cookie_name.to_owned(), Value::String(cookie_val.to_owned()));
                    }
                }
            }
        }
        headers.insert(lower, Value::String(text.to_owned()));
    }
    let mut bytes = Vec::new();
    resp.take(1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| PluginError(format!("Failed to read HTTP response: {e}")))?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(json!({
        "status": status,
        "headers": headers,
        "setCookies": set_cookies,
        "cookies": cookies,
        "body": body,
    }))
}

#[cfg(test)]
pub fn run_job(job: Job) -> Result<Value, String> {
    run_job_with_session(job).map(|(output, _)| output)
}

pub(crate) fn run_job_with_session(
    job: Job,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    validate(&job.plugin).map_err(|e| e.to_string())?;
    if let Some(tool) = job
        .plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == job.action_id && c.kind == AGENT_TOOL)
    {
        if !job.request.is_object() {
            return Err("Agent 插件工具参数必须为 JSON 对象".into());
        }
        let mut runtime = PluginRuntime::activate(
            &job.plugin,
            HostRegistry::default(),
            BTreeSet::new(),
            Limits::default(),
        )
        .map_err(|e| format!("无法初始化 Agent 插件：{e}"))?;
        let output = runtime
            .invoke(&tool.hook, &job.request)
            .map_err(|e| format!("Agent 插件工具执行失败：{e}"))?;
        return Ok((output, BTreeMap::new()));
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
            if let Some(setting_id) = k.strip_prefix(SETTING_IPC_PREFIX) {
                if plugin_settings.contains_key(setting_id) {
                    plugin_settings.insert(setting_id.to_owned(), v.clone());
                }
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
    // Per-name access is checked here, beyond the generic host-call capability gate.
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
        if let Some(setting_id) = k.strip_prefix(SETTING_IPC_PREFIX) {
            if plugin_settings.contains_key(setting_id) {
                plugin_settings.insert(setting_id.to_owned(), v.clone());
            }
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
        execute_worker_http_request(options, &http_cfg)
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
    // Windows gives the executable's main thread only 1 MiB. Boa initialization
    // exceeds that in debug builds; VM recursion limits cannot guard native stack use.
    match std::thread::Builder::new()
        .name("plugin-worker".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(worker_inner)
    {
        Ok(thread) => thread.join().unwrap_or_else(|_| {
            print!("{}", json!({"error":"插件执行线程异常终止"}));
            false
        }),
        Err(error) => {
            print!(
                "{}",
                json!({"error":format!("无法启动插件执行线程：{error}")})
            );
            false
        }
    }
}
pub(super) fn worker_inner() -> bool {
    let mut text = String::new();
    let mut limit = MAX_OUTPUT;
    let result = crate::updater::ensure_not_installing().and_then(|_| {
        std::io::stdin()
            .take(MAX_JOB + 1)
            .read_to_string(&mut text)
            .map_err(|_| "无法读取插件任务".to_owned())
            .and_then(|_| {
                if text.len() as u64 > MAX_JOB {
                    Err("插件任务过大".into())
                } else {
                    serde_json::from_str::<Job>(&text).map_err(|_| "插件任务无效".into())
                }
            })
            .and_then(|job| {
                limit = output_limit(&job);
                run_job_with_session(job)
            })
    });
    let response = match result {
        Ok((data, session_updates)) if session_updates.is_empty() => json!({"ok": data}),
        Ok((data, session_updates)) => json!({"ok": data, "sessionUpdates": session_updates}),
        // run_job only returns credential-safe diagnostics from PluginError;
        // JavaScript exceptions and request/environment values never cross here.
        Err(error) => json!({"error":error}),
    };
    let text = serde_json::to_string(&response).expect("JSON data");
    if text.len() as u64 > limit {
        print!("{{\"error\":\"插件输出过大\"}}");
        return false;
    }
    print!("{text}");
    true
}
pub(super) struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
/// Wall-clock watchdog covers parsing, regex and host calls, unlike VM loop limits.
pub(crate) fn isolated(job: &Job) -> Result<Value, String> {
    isolated_with_session(job).map(|(output, _)| output)
}

pub(crate) fn isolated_with_session(
    job: &Job,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    let executable = std::env::current_exe().map_err(|_| "无法定位插件执行器")?;
    let timeout = if job.plugin.manifest.capabilities.contains("http.request") {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(3)
    };
    isolated_at_with_session(job, &executable, timeout)
}

#[cfg(test)]
pub(crate) fn isolated_at(
    job: &Job,
    executable: &std::path::Path,
    timeout: Duration,
) -> Result<Value, String> {
    isolated_at_with_session(job, executable, timeout).map(|(output, _)| output)
}

pub(crate) fn isolated_at_with_session(
    job: &Job,
    executable: &std::path::Path,
    timeout: Duration,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    let limit = output_limit(job);
    let input = serde_json::to_vec(job).map_err(|_| "无法编码插件任务")?;
    if input.len() as u64 > MAX_JOB {
        return Err("插件任务过大".into());
    }
    let mut command = Command::new(executable);
    command
        .arg("--plugin-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = ChildGuard(
        command
            .spawn()
            .map_err(|error| format!("无法启动插件执行器：{error}"))?,
    );
    let mut stdin = child.0.stdin.take().ok_or("插件输入通道不可用")?;
    let stdout = child.0.stdout.take().ok_or("插件输出通道不可用")?;
    let writer = std::thread::spawn(move || {
        let result = stdin.write_all(&input);
        drop(stdin);
        result
    });
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        stdout
            .take(limit + 1)
            .read_to_string(&mut text)
            .map(|_| text)
    });
    let status = child
        .0
        .wait_timeout(timeout)
        .map_err(|_| "无法等待插件执行器")?;
    if status.is_none() {
        let _ = child.0.kill();
        let _ = child.0.wait();
    }
    let wrote = writer.join().map_err(|_| "插件输入失败")?;
    let text = reader
        .join()
        .map_err(|_| "插件输出失败")?
        .map_err(|_| "插件输出无效")?;
    if status.is_none() {
        return Err(format!(
            "插件执行超时（{} 毫秒），执行器已终止",
            timeout.as_millis()
        ));
    }
    if text.len() as u64 > limit {
        return Err("插件输出过大".into());
    }
    let status = status.expect("worker exited");
    if !status.success() {
        return parse_worker_response_with_session(status, &text);
    }
    wrote.map_err(|_| "插件输入失败")?;
    parse_worker_response_with_session(status, &text)
}

#[cfg(test)]
pub(super) fn parse_worker_response(status: std::process::ExitStatus, text: &str) -> Result<Value, String> {
    parse_worker_response_with_session(status, text).map(|(output, _)| output)
}

pub(super) fn parse_worker_response_with_session(
    status: std::process::ExitStatus,
    text: &str,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    if !status.success() {
        let reason = match status.code() {
            Some(code) if code as u32 == 0xC00000FD => {
                "插件执行器栈溢出（0xC00000FD），签名或解密未完成，请更新应用后重试".into()
            }
            Some(code) => format!(
                "插件执行器异常退出（退出码 {code} / 0x{:08X}）",
                code as u32
            ),
            None => format!("插件执行器被系统终止（{status}）"),
        };
        // A controlled worker failure can still return a useful JSON diagnostic.
        if let Ok(response) = serde_json::from_str::<Value>(text)
            && let Some(error) = response.get("error").and_then(Value::as_str)
        {
            return Err(format!("{reason}：{error}"));
        }
        return Err(reason);
    }
    let response: Value = serde_json::from_str(text).map_err(|_| {
        if text.is_empty() {
            "插件执行器未返回结果"
        } else {
            "插件执行器返回的结果不是有效 JSON"
        }
    })?;
    if let Some(error) = response.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    let ok = response
        .get("ok")
        .cloned()
        .ok_or_else(|| "插件执行器返回的结果缺少 ok / error 字段".to_owned())?;
    let session_updates: BTreeMap<String, Option<Value>> = response
        .get("sessionUpdates")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok((ok, session_updates))
}
/// Validate declared environment inputs without running plugin code or exposing values.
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
    {
        if let Some(value) = variables.0.get(custom) {
            return (custom, Some(value));
        }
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
        if ctx.auth_expired {
            if let Some(obj) = req_payload.as_object_mut() {
                obj.insert("authExpired".to_owned(), Value::Bool(true));
            }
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
/// An event decoder runs in the same isolated worker, with its own pinned approval.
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
