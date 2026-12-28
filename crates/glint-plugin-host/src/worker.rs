use crate::{AGENT_TOOL, HostRegistry, Limits, Plugin, PluginError, PluginRuntime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub const SETTING_IPC_PREFIX: &str = "\0glint-setting::";
pub const SESSION_IPC_KEY: &str = "\0glint-session::cache";
pub const HTTP_CONFIG_IPC_KEY: &str = "\0glint-http::config";
pub const MAX_JOB: u64 = 12 * 1024 * 1024;
pub const MAX_OUTPUT: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
pub struct Job {
    pub plugin: Plugin,
    #[serde(default)]
    pub action_id: String,
    pub request: Value,
    pub variables: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct HttpWorkerConfig {
    #[serde(default)]
    pub skip_tls_verification: bool,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub proxy_skip_tls_verification: bool,
}

pub fn execute_worker_http_request(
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
    if let Some(body) = obj.get("body")
        && !body.is_null()
    {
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

/// Executes an `agent.tool` contribution if `job.action_id` targets one.
pub fn run_agent_tool_job(job: &Job) -> Option<Result<Value, String>> {
    let tool = job
        .plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == job.action_id && c.kind == AGENT_TOOL)?;
    if !job.request.is_object() {
        return Some(Err("Agent 插件工具参数必须为 JSON 对象".into()));
    }
    let mut runtime = match PluginRuntime::activate(
        &job.plugin,
        HostRegistry::default(),
        BTreeSet::new(),
        Limits::default(),
    ) {
        Ok(rt) => rt,
        Err(e) => return Some(Err(format!("无法初始化 Agent 插件：{e}"))),
    };
    Some(
        runtime
            .invoke(&tool.hook, &job.request)
            .map_err(|e| format!("Agent 插件工具执行失败：{e}")),
    )
}

/// Early CLI worker entry: runs on an 8 MiB stack because Windows defaults to 1 MiB.
pub fn run_worker_process(
    preflight: impl FnOnce() -> Result<(), String> + Send + 'static,
    output_limit: impl Fn(&Job) -> u64 + Send + 'static,
    runner: impl FnOnce(Job) -> Result<(Value, BTreeMap<String, Option<Value>>), String> + Send + 'static,
) -> bool {
    match std::thread::Builder::new()
        .name("plugin-worker".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || worker_inner(preflight, output_limit, runner))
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

fn worker_inner(
    preflight: impl FnOnce() -> Result<(), String>,
    output_limit: impl Fn(&Job) -> u64,
    runner: impl FnOnce(Job) -> Result<(Value, BTreeMap<String, Option<Value>>), String>,
) -> bool {
    let mut text = String::new();
    let mut limit = MAX_OUTPUT;
    let result = preflight().and_then(|_| {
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
                runner(job)
            })
    });
    let response = match result {
        Ok((data, session_updates)) if session_updates.is_empty() => json!({"ok": data}),
        Ok((data, session_updates)) => json!({"ok": data, "sessionUpdates": session_updates}),
        Err(error) => json!({"error": error}),
    };
    let text = serde_json::to_string(&response).expect("JSON data");
    if text.len() as u64 > limit {
        print!("{{\"error\":\"插件输出过大\"}}");
        return false;
    }
    print!("{text}");
    true
}

struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn isolated(job: &Job, output_limit: u64) -> Result<Value, String> {
    isolated_with_session(job, output_limit).map(|(output, _)| output)
}

pub fn isolated_with_session(
    job: &Job,
    output_limit: u64,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
    let executable = std::env::current_exe().map_err(|_| "无法定位插件执行器")?;
    let timeout = if job.plugin.manifest.capabilities.contains("http.request") {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(3)
    };
    isolated_at_with_session(job, &executable, timeout, output_limit)
}

pub fn isolated_at(
    job: &Job,
    executable: &Path,
    timeout: Duration,
    output_limit: u64,
) -> Result<Value, String> {
    isolated_at_with_session(job, executable, timeout, output_limit).map(|(output, _)| output)
}

pub fn isolated_at_with_session(
    job: &Job,
    executable: &Path,
    timeout: Duration,
    output_limit: u64,
) -> Result<(Value, BTreeMap<String, Option<Value>>), String> {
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
            .take(output_limit + 1)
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
    if text.len() as u64 > output_limit {
        return Err("插件输出过大".into());
    }
    let status = status.expect("worker exited");
    if !status.success() {
        return parse_worker_response_with_session(status, &text);
    }
    wrote.map_err(|_| "插件输入失败")?;
    parse_worker_response_with_session(status, &text)
}

pub fn parse_worker_response_with_session(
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
