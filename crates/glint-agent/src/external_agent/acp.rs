//! Pure-Rust ACP (Agent Client Protocol) client over NDJSON JSON-RPC 2.0 stdio.
use super::{ExternalAgentConfig, ExternalModelOption, ProbeInfo};
use crate::{
    generation::{ContentBlock, GenerationStats, close_unfinished_tools},
    tools::{AccessMode, ToolCall, ToolEvent, ToolRecord},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
};

const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const MAX_STDERR_TAIL_BYTES: usize = 8 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const CANCEL_GRACE: Duration = Duration::from_millis(500);
const MAX_WARM_SESSIONS: usize = 4;
const HANDOFF_BUDGET_BYTES: usize = 12_000;

static SESSION_POOL: OnceLock<Mutex<Vec<(uuid::Uuid, LiveAcpSession)>>> = OnceLock::new();

fn session_pool() -> &'static Mutex<Vec<(uuid::Uuid, LiveAcpSession)>> {
    SESSION_POOL.get_or_init(Default::default)
}

struct ProcessGroupGuard {
    pid: u32,
}

impl ProcessGroupGuard {
    fn terminate(&self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.pid as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            let _ = crate::child_process::command("taskkill")
                .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                .output();
        }
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        self.terminate();
    }
}

struct IncomingRequest {
    id: Value,
    method: String,
    params: Value,
}

struct IncomingNotification {
    method: String,
    params: Value,
}

#[derive(Clone)]
struct AcpTransport {
    outgoing: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    next_id: Arc<AtomicU64>,
    stderr_tail: Arc<Mutex<String>>,
}

impl AcpTransport {
    fn spawn<R, W>(
        reader: R,
        mut writer: W,
        stderr_tail: Arc<Mutex<String>>,
    ) -> (
        Self,
        mpsc::UnboundedReceiver<IncomingRequest>,
        mpsc::UnboundedReceiver<IncomingNotification>,
        tokio::task::JoinHandle<()>,
        tokio::task::JoinHandle<()>,
    )
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (req_tx, req_rx) = mpsc::unbounded_channel::<IncomingRequest>();
        let (notif_tx, notif_rx) = mpsc::unbounded_channel::<IncomingNotification>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> =
            Default::default();

        let writer_task = tokio::spawn(async move {
            while let Some(line) = out_rx.recv().await {
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if writer.write_all(b"\n").await.is_err() {
                    break;
                }
                if writer.flush().await.is_err() {
                    break;
                }
            }
        });

        let pending_reader = pending.clone();
        let stderr_reader = stderr_tail.clone();
        let reader_task = tokio::spawn(async move {
            let mut buffered = BufReader::new(reader);
            let mut line_bytes = Vec::with_capacity(4096);
            let close_reason = loop {
                line_bytes.clear();
                match read_bounded_line(&mut buffered, &mut line_bytes, MAX_LINE_BYTES).await {
                    Ok(0) => break "外部代理进程已关闭输出流".to_owned(),
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&line_bytes);
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                            append_tail(&stderr_reader, trimmed);
                            continue;
                        };
                        let method = message.get("method").and_then(Value::as_str);
                        let id = message.get("id").filter(|v| !v.is_null()).cloned();
                        match (id, method) {
                            (Some(id), None) => {
                                if let Some(numeric_id) = json_rpc_numeric_id(&id) {
                                    let sender = pending_reader
                                        .lock()
                                        .ok()
                                        .and_then(|mut map| map.remove(&numeric_id));
                                    if let Some(sender) = sender {
                                        let outcome = if let Some(error) = message.get("error") {
                                            Err(format_rpc_error(error))
                                        } else {
                                            Ok(message
                                                .get("result")
                                                .cloned()
                                                .unwrap_or(Value::Null))
                                        };
                                        let _ = sender.send(outcome);
                                    }
                                }
                            }
                            (Some(id), Some(method)) => {
                                let params =
                                    message.get("params").cloned().unwrap_or_else(|| json!({}));
                                let _ = req_tx.send(IncomingRequest {
                                    id,
                                    method: method.to_owned(),
                                    params,
                                });
                            }
                            (None, Some(method)) => {
                                let params =
                                    message.get("params").cloned().unwrap_or_else(|| json!({}));
                                let _ = notif_tx.send(IncomingNotification {
                                    method: method.to_owned(),
                                    params,
                                });
                            }
                            (None, None) => {}
                        }
                    }
                    Err(error) => break error,
                }
            };
            let suffix = stderr_reader
                .lock()
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .map(|s| format!("（stderr: {s}）"))
                .unwrap_or_default();
            let reason = format!("{close_reason}{suffix}");
            if let Ok(mut map) = pending_reader.lock() {
                for (_, sender) in map.drain() {
                    let _ = sender.send(Err(reason.clone()));
                }
            }
        });

        (
            Self {
                outgoing: out_tx,
                pending,
                next_id: Arc::new(AtomicU64::new(1)),
                stderr_tail,
            },
            req_rx,
            notif_rx,
            reader_task,
            writer_task,
        )
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| "ACP 请求状态锁定失败")?
            .insert(id, tx);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        if self.outgoing.send(encoded).is_err() {
            let _ = self.pending.lock().map(|mut map| map.remove(&id));
            return Err(self.eof_error("无法写入 ACP 请求"));
        }
        rx.await.map_err(|_| self.eof_error("ACP 连接已中断"))?
    }

    fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        self.outgoing
            .send(encoded)
            .map_err(|_| self.eof_error("无法发送 ACP 通知"))
    }

    fn respond_result(&self, id: Value, result: Value) {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        });
        if let Ok(encoded) = serde_json::to_string(&payload) {
            let _ = self.outgoing.send(encoded);
        }
    }

    fn respond_error(&self, id: Value, code: i64, message: &str) {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message,
            },
        });
        if let Ok(encoded) = serde_json::to_string(&payload) {
            let _ = self.outgoing.send(encoded);
        }
    }

    fn eof_error(&self, prefix: &str) -> String {
        let tail = self
            .stderr_tail
            .lock()
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        match tail {
            Some(tail) => format!("{prefix}（stderr: {tail}）"),
            None => prefix.to_owned(),
        }
    }
}

async fn read_bounded_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    buf: &mut Vec<u8>,
    limit: usize,
) -> Result<usize, String> {
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|e| format!("读取 ACP 输出失败：{e}"))?;
        if available.is_empty() {
            return Ok(buf.len());
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len().saturating_add(take) > limit {
                return Err("ACP 单行消息超过 16 MiB 限制".into());
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(buf.len());
        }
        let len = available.len();
        if buf.len().saturating_add(len) > limit {
            return Err("ACP 单行消息超过 16 MiB 限制".into());
        }
        buf.extend_from_slice(available);
        reader.consume(len);
    }
}

fn json_rpc_numeric_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()))
}

fn format_rpc_error(error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("ACP 返回错误");
    match code {
        Some(code) => format!("ACP 错误 ({code}): {message}"),
        None => format!("ACP 错误: {message}"),
    }
}

fn append_tail(tail: &Arc<Mutex<String>>, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if let Ok(mut guard) = tail.lock() {
        if !guard.is_empty() {
            guard.push('\n');
        }
        guard.push_str(text);
        if guard.len() > MAX_STDERR_TAIL_BYTES {
            let mut cut = guard.len() - MAX_STDERR_TAIL_BYTES;
            while cut < guard.len() && !guard.is_char_boundary(cut) {
                cut += 1;
            }
            guard.drain(..cut);
        }
    }
}

fn strip_windows_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            format!(r"\\{}", &rest[4..])
        } else {
            rest.to_owned()
        }
    } else {
        raw.to_owned()
    }
}

fn normalize_cwd(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(strip_windows_verbatim_prefix(&path.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

fn spawn_child(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<
    (
        tokio::process::Child,
        Option<ProcessGroupGuard>,
        tokio::process::ChildStdout,
        tokio::process::ChildStdin,
        Arc<Mutex<String>>,
    ),
    String,
> {
    let mut command = crate::child_process::async_command(&config.command);
    command
        .args(&config.args)
        .envs(&config.env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    if let Some(dir) = cwd
        .map(normalize_cwd)
        .filter(|p| !crate::ssh_project::is_remote(p) && p.is_dir())
    {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动外部代理 `{}`：{e}", config.command))?;
    let guard = child.id().map(|pid| ProcessGroupGuard { pid });
    let stdout = child.stdout.take().ok_or("外部代理缺少 stdout 管道")?;
    let stdin = child.stdin.take().ok_or("外部代理缺少 stdin 管道")?;
    let stderr = child.stderr.take();
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = stderr {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            while let Ok(n) = read_bounded_line(&mut reader, &mut buf, 64 * 1024).await {
                if n == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&buf);
                append_tail(&tail, line.trim_end());
                buf.clear();
            }
        });
    }
    Ok((child, guard, stdout, stdin, stderr_tail))
}

fn summarize_capabilities(init: &Value) -> Vec<String> {
    let mut caps = Vec::new();
    let Some(obj) = init.get("agentCapabilities").and_then(Value::as_object) else {
        return caps;
    };
    for (key, value) in obj {
        match value {
            Value::Bool(true) => caps.push(key.clone()),
            Value::Object(nested) => {
                for (sub, sub_val) in nested {
                    if sub_val == &Value::Bool(true) {
                        caps.push(format!("{key}.{sub}"));
                    }
                }
            }
            _ => {}
        }
    }
    caps.sort();
    caps
}

fn parse_initialize_info(init: &Value) -> ProbeInfo {
    let protocol_version = init
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    let agent_info = init.get("agentInfo");
    let agent_name = agent_info
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let agent_version = agent_info
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let auth_methods = init
        .get("authMethods")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    ProbeInfo {
        protocol_version,
        agent_name,
        agent_version,
        capabilities: summarize_capabilities(init),
        auth_methods,
    }
}

async fn send_initialize(transport: &AcpTransport) -> Result<Value, String> {
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        transport.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {
                    "name": "glint-agent",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        ),
    )
    .await
    .map_err(|_| "外部代理 initialize 握手超时".to_owned())?
}

async fn send_authenticate(transport: &AcpTransport, method_id: &str) -> Result<(), String> {
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        transport.request("authenticate", json!({ "methodId": method_id })),
    )
    .await
    .map_err(|_| "外部代理 authenticate 超时".to_owned())??;
    Ok(())
}

fn looks_like_auth_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("auth")
        || lower.contains("login")
        || lower.contains("unauthenticated")
        || error.contains("-32000")
}

/// Strictly passive probe: sends only `initialize`, never `session/new`.
pub async fn probe(config: &ExternalAgentConfig, cwd: Option<&Path>) -> Result<ProbeInfo, String> {
    let (mut child, _guard, stdout, stdin, stderr_tail) = spawn_child(config, cwd)?;
    let result = probe_over_streams(stdout, stdin, stderr_tail).await;
    let _ = child.kill().await;
    result
}

pub async fn discover_models(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<(ProbeInfo, Vec<ExternalModelOption>, Option<String>), String> {
    let fallback_cwd = std::env::temp_dir();
    let effective_cwd = normalize_cwd(
        cwd.filter(|p| !crate::ssh_project::is_remote(p) && p.is_dir())
            .unwrap_or(fallback_cwd.as_path()),
    );
    let (mut child, _guard, stdout, stdin, stderr_tail) =
        spawn_child(config, Some(&effective_cwd))?;
    let result = discover_models_over_streams(
        &effective_cwd,
        config.auth_method.as_deref(),
        stdout,
        stdin,
        stderr_tail,
    )
    .await;
    let _ = child.kill().await;
    result
}

pub(crate) async fn discover_models_over_streams<R, W>(
    cwd: &Path,
    auth_method: Option<&str>,
    reader: R,
    writer: W,
    stderr_tail: Arc<Mutex<String>>,
) -> Result<(ProbeInfo, Vec<ExternalModelOption>, Option<String>), String>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (transport, _req_rx, mut notif_rx, reader_task, writer_task) =
        AcpTransport::spawn(reader, writer, stderr_tail);
    let result = async {
        let init = send_initialize(&transport).await?;
        let info = parse_initialize_info(&init);
        let configured_auth = auth_method.map(str::trim).filter(|s| !s.is_empty());
        if let Some(method_id) = configured_auth {
            send_authenticate(&transport, method_id).await?;
        }
        let (session_id, _, config_state) =
            establish_session(&transport, &mut notif_rx, &init, cwd, configured_auth, None).await?;
        if capability_enabled(&init, &["sessionCapabilities", "close"]) {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                transport.request("session/close", json!({ "sessionId": session_id })),
            )
            .await;
        }
        Ok((info, config_state.models, config_state.current_model))
    }
    .await;
    reader_task.abort();
    writer_task.abort();
    result
}

pub(crate) async fn probe_over_streams<R, W>(
    reader: R,
    writer: W,
    stderr_tail: Arc<Mutex<String>>,
) -> Result<ProbeInfo, String>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (transport, _req_rx, _notif_rx, reader_task, writer_task) =
        AcpTransport::spawn(reader, writer, stderr_tail);
    let init = send_initialize(&transport).await;
    reader_task.abort();
    writer_task.abort();
    init.map(|value| parse_initialize_info(&value))
}

#[derive(Default, Clone, Debug)]
struct SessionConfigState {
    model_config_id: Option<String>,
    current_model: Option<String>,
    models: Vec<ExternalModelOption>,
    uses_legacy_models: bool,
    thought_config_id: Option<String>,
    current_thought: Option<String>,
    thought_options: Vec<String>,
}

fn collect_select_options(options: Option<&Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(arr) = options.and_then(Value::as_array) else {
        return out;
    };
    for item in arr {
        if let Some(nested) = item.get("options") {
            out.extend(collect_select_options(Some(nested)));
            continue;
        }
        let Some(value) = item
            .get("value")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        out.push((value.to_owned(), name));
    }
    out
}

impl SessionConfigState {
    fn from_session_response(resp: &Value) -> Self {
        let mut state = Self::default();
        state.merge_config_options(resp);
        if state.models.is_empty()
            && let Some(models_obj) = resp.get("models")
        {
            if let Some(arr) = models_obj.get("availableModels").and_then(Value::as_array) {
                for item in arr {
                    let Some(id) = item
                        .get("modelId")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .to_owned();
                    state.models.push(ExternalModelOption {
                        id: id.to_owned(),
                        name,
                    });
                }
            }
            state.current_model = models_obj
                .get("currentModelId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if !state.models.is_empty() {
                state.uses_legacy_models = true;
            }
        }
        state
    }

    fn merge_config_options(&mut self, resp: &Value) {
        let Some(arr) = resp.get("configOptions").and_then(Value::as_array) else {
            return;
        };
        for item in arr {
            let id = item.get("id").and_then(Value::as_str);
            let category = item.get("category").and_then(Value::as_str);
            let current = item
                .get("currentValue")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let entries = collect_select_options(item.get("options"));
            if category == Some("model") || id == Some("model") {
                if let Some(id) = id {
                    self.model_config_id = Some(id.to_owned());
                }
                if current.is_some() {
                    self.current_model = current;
                }
                if !entries.is_empty() {
                    self.models = entries
                        .into_iter()
                        .map(|(id, name)| ExternalModelOption { id, name })
                        .collect();
                    self.uses_legacy_models = false;
                }
            } else if category == Some("thought_level") || id == Some("thought_level") {
                if let Some(id) = id {
                    self.thought_config_id = Some(id.to_owned());
                }
                if current.is_some() {
                    self.current_thought = current;
                }
                self.thought_options = entries.into_iter().map(|(id, _)| id).collect();
            }
        }
    }
}

struct LiveAcpSession {
    _child: Option<tokio::process::Child>,
    _guard: Option<ProcessGroupGuard>,
    transport: AcpTransport,
    req_rx: mpsc::UnboundedReceiver<IncomingRequest>,
    notif_rx: mpsc::UnboundedReceiver<IncomingNotification>,
    reader_task: tokio::task::JoinHandle<()>,
    writer_task: tokio::task::JoinHandle<()>,
    session_id: String,
    agent_id: String,
    cwd: PathBuf,
    config: ExternalAgentConfig,
    config_state: SessionConfigState,
}

impl LiveAcpSession {
    fn is_alive(&self) -> bool {
        !self.reader_task.is_finished() && !self.writer_task.is_finished()
    }

    async fn run_turn(
        &mut self,
        prompt: &str,
        access: &Arc<Mutex<AccessMode>>,
        events: &async_channel::Sender<ToolEvent>,
        timeout_duration: Duration,
    ) -> Result<crate::generation::Completion, String> {
        execute_prompt_turn(
            &self.agent_id,
            &self.session_id,
            prompt,
            &self.transport,
            &mut self.req_rx,
            &mut self.notif_rx,
            access,
            events,
            timeout_duration,
        )
        .await
    }
}

impl Drop for LiveAcpSession {
    fn drop(&mut self) {
        self.reader_task.abort();
        self.writer_task.abort();
    }
}

fn drop_off_ui_thread(sessions: Vec<LiveAcpSession>) {
    if sessions.is_empty() {
        return;
    }
    std::thread::spawn(move || drop(sessions));
}

pub fn evict_session(glint_session_id: uuid::Uuid) {
    let mut removed = Vec::new();
    if let Ok(mut pool) = session_pool().lock() {
        let mut i = 0;
        while i < pool.len() {
            if pool[i].0 == glint_session_id {
                removed.push(pool.remove(i).1);
            } else {
                i += 1;
            }
        }
    }
    drop_off_ui_thread(removed);
}

pub fn evict_agent(agent_id: &str) {
    let mut removed = Vec::new();
    if let Ok(mut pool) = session_pool().lock() {
        let mut i = 0;
        while i < pool.len() {
            if pool[i].1.agent_id == agent_id {
                removed.push(pool.remove(i).1);
            } else {
                i += 1;
            }
        }
    }
    drop_off_ui_thread(removed);
}

fn take_pooled_session(
    glint_session_id: uuid::Uuid,
    agent_id: &str,
    cwd: &Path,
    config: &ExternalAgentConfig,
) -> Option<LiveAcpSession> {
    let mut stale = Vec::new();
    let found = if let Ok(mut pool) = session_pool().lock() {
        let pos = pool.iter().rposition(|(id, _)| *id == glint_session_id);
        if let Some(idx) = pos {
            let (_, live) = pool.remove(idx);
            if live.is_alive()
                && live.agent_id == agent_id
                && live.cwd == cwd
                && live.config.launch_config_matches(config)
            {
                Some(live)
            } else {
                stale.push(live);
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    drop_off_ui_thread(stale);
    found
}

fn store_pooled_session(glint_session_id: uuid::Uuid, live: LiveAcpSession) {
    let mut evicted = Vec::new();
    if let Ok(mut pool) = session_pool().lock() {
        let mut i = 0;
        while i < pool.len() {
            if pool[i].0 == glint_session_id {
                evicted.push(pool.remove(i).1);
            } else {
                i += 1;
            }
        }
        while pool.len() >= MAX_WARM_SESSIONS {
            evicted.push(pool.remove(0).1);
        }
        pool.push((glint_session_id, live));
    }
    drop_off_ui_thread(evicted);
}

fn format_handoff_entry(msg: &crate::model::Message) -> Option<String> {
    let label = match msg.role {
        crate::model::Role::User => "用户",
        crate::model::Role::Agent => "助手",
        crate::model::Role::Notice => return None,
    };
    let trimmed = msg.text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated = truncate_utf8_bytes(trimmed, 4000);
    let suffix = if truncated.len() < trimmed.len() {
        "…"
    } else {
        ""
    };
    Some(format!("{label}: {truncated}{suffix}"))
}

pub(crate) fn build_handoff_prompt(
    history: &[crate::model::Message],
    latest_prompt: &str,
) -> String {
    let entries: Vec<String> = history.iter().filter_map(format_handoff_entry).collect();
    if entries.is_empty() {
        return latest_prompt.to_owned();
    }

    let total_bytes: usize = entries.iter().map(|e| e.len() + 2).sum();
    let context = if total_bytes <= HANDOFF_BUDGET_BYTES {
        entries.join("\n\n")
    } else if entries.len() == 1 {
        let clipped = truncate_utf8_bytes(&entries[0], HANDOFF_BUDGET_BYTES);
        format!("{clipped}…")
    } else {
        let marker = "...（早期对话已省略）...";
        let first = truncate_utf8_bytes(&entries[0], HANDOFF_BUDGET_BYTES / 3);
        let reserved = first.len() + marker.len() + 4;
        let mut remaining = HANDOFF_BUDGET_BYTES.saturating_sub(reserved);
        let mut tail = Vec::new();
        for entry in entries[1..].iter().rev() {
            let cost = entry.len() + 2;
            if cost <= remaining {
                tail.push(entry.clone());
                remaining -= cost;
            } else if tail.is_empty() && remaining > 32 {
                tail.push(format!("{}…", truncate_utf8_bytes(entry, remaining)));
                break;
            } else {
                break;
            }
        }
        tail.reverse();
        if tail.is_empty() {
            first
        } else {
            format!("{first}\n\n{marker}\n\n{}", tail.join("\n\n"))
        }
    };

    format!(
        "以下是本会话此前的历史对话摘要（供延续上下文参考）：\n\n{context}\n\n[最新用户请求]\n{latest_prompt}"
    )
}

async fn set_config_option(
    live: &mut LiveAcpSession,
    config_id: &str,
    value: &str,
) -> Result<Value, String> {
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        live.transport.request(
            "session/set_config_option",
            json!({
                "sessionId": live.session_id,
                "configId": config_id,
                "value": value,
            }),
        ),
    )
    .await
    .map_err(|_| "外部代理 session/set_config_option 超时".to_owned())?
}

async fn set_legacy_model(live: &mut LiveAcpSession, model_id: &str) -> Result<Value, String> {
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        live.transport.request(
            "session/set_model",
            json!({
                "sessionId": live.session_id,
                "modelId": model_id,
            }),
        ),
    )
    .await
    .map_err(|_| "外部代理 session/set_model 超时".to_owned())?
}

async fn apply_session_preferences(
    live: &mut LiveAcpSession,
    desired_model: Option<&str>,
    thinking: crate::provider::Thinking,
) -> Result<(), String> {
    if let Some(target) = desired_model.map(str::trim).filter(|s| !s.is_empty())
        && live.config_state.current_model.as_deref() != Some(target)
    {
        if !live.config_state.uses_legacy_models {
            let config_id = live
                .config_state
                .model_config_id
                .clone()
                .unwrap_or_else(|| "model".into());
            match set_config_option(live, &config_id, target).await {
                Ok(resp) => {
                    live.config_state.merge_config_options(&resp);
                    live.config_state.current_model = Some(target.to_owned());
                }
                Err(primary_err) => {
                    if set_legacy_model(live, target).await.is_ok() {
                        live.config_state.current_model = Some(target.to_owned());
                    } else {
                        return Err(format!("外部代理切换模型 `{target}` 失败：{primary_err}"));
                    }
                }
            }
        } else {
            match set_legacy_model(live, target).await {
                Ok(_) => {
                    live.config_state.current_model = Some(target.to_owned());
                }
                Err(primary_err) => {
                    let config_id = live
                        .config_state
                        .model_config_id
                        .clone()
                        .unwrap_or_else(|| "model".into());
                    match set_config_option(live, &config_id, target).await {
                        Ok(resp) => {
                            live.config_state.merge_config_options(&resp);
                            live.config_state.current_model = Some(target.to_owned());
                        }
                        Err(_) => {
                            return Err(format!("外部代理切换模型 `{target}` 失败：{primary_err}"));
                        }
                    }
                }
            }
        }
    }

    let candidates: &[&str] = match thinking {
        crate::provider::Thinking::Default => &[],
        crate::provider::Thinking::Off => &["off", "none", "minimal"],
        crate::provider::Thinking::Low => &["low"],
        crate::provider::Thinking::Medium => &["medium"],
        crate::provider::Thinking::High => &["high"],
        crate::provider::Thinking::Max => &["xhigh", "max", "high"],
    };
    if let Some(chosen) = candidates.iter().find_map(|candidate| {
        live.config_state
            .thought_options
            .iter()
            .find(|opt| opt.eq_ignore_ascii_case(candidate))
            .cloned()
    }) && live.config_state.current_thought.as_deref() != Some(chosen.as_str())
    {
        let config_id = live
            .config_state
            .thought_config_id
            .clone()
            .unwrap_or_else(|| "thought_level".into());
        if let Ok(resp) = set_config_option(live, &config_id, &chosen).await {
            live.config_state.merge_config_options(&resp);
            live.config_state.current_thought = Some(chosen);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments, dead_code)]
pub async fn run_session_turn(
    glint_session_id: uuid::Uuid,
    agent_id: &str,
    config: ExternalAgentConfig,
    prompt: &str,
    history: Vec<crate::model::Message>,
    prev_external_session_id: Option<String>,
    model: Option<String>,
    thinking: crate::provider::Thinking,
    cwd: PathBuf,
    access: Arc<Mutex<AccessMode>>,
    events: async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
) -> Result<crate::generation::Completion, String> {
    run_session_turn_with_handoff(
        glint_session_id,
        agent_id,
        config,
        prompt,
        None,
        history,
        prev_external_session_id,
        model,
        thinking,
        cwd,
        access,
        events,
        timeout_duration,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn run_session_turn_with_handoff(
    glint_session_id: uuid::Uuid,
    agent_id: &str,
    config: ExternalAgentConfig,
    prompt: &str,
    handoff_prompt: Option<String>,
    history: Vec<crate::model::Message>,
    prev_external_session_id: Option<String>,
    model: Option<String>,
    thinking: crate::provider::Thinking,
    cwd: PathBuf,
    access: Arc<Mutex<AccessMode>>,
    events: async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
) -> Result<crate::generation::Completion, String> {
    let cwd = normalize_cwd(&cwd);
    if let Some(mut live) = take_pooled_session(glint_session_id, agent_id, &cwd, &config) {
        if let Err(err) = apply_session_preferences(&mut live, model.as_deref(), thinking).await {
            drop_off_ui_thread(vec![live]);
            return Err(err);
        }
        let outcome = live
            .run_turn(prompt, &access, &events, timeout_duration)
            .await;
        if let Ok(mut completion) = outcome {
            completion.external_session_id = Some(live.session_id.clone());
            if !live.config_state.models.is_empty() {
                completion.discovered_models = Some((
                    live.config_state.models.clone(),
                    live.config_state.current_model.clone(),
                ));
            }
            store_pooled_session(glint_session_id, live);
            return Ok(completion);
        }
        drop_off_ui_thread(vec![live]);
        return outcome;
    }

    let (child, guard, stdout, stdin, stderr_tail) = spawn_child(&config, Some(&cwd))?;
    let (mut live, resumed) = start_session_over_streams(
        Some(child),
        guard,
        agent_id,
        config,
        &cwd,
        prev_external_session_id.as_deref(),
        stdout,
        stdin,
        stderr_tail,
    )
    .await?;

    if let Err(err) = apply_session_preferences(&mut live, model.as_deref(), thinking).await {
        drop_off_ui_thread(vec![live]);
        return Err(err);
    }

    let effective_prompt = if resumed {
        prompt.to_owned()
    } else if let Some(structured) = handoff_prompt {
        structured
    } else {
        build_handoff_prompt(&history, prompt)
    };
    let outcome = live
        .run_turn(&effective_prompt, &access, &events, timeout_duration)
        .await;
    if let Ok(mut completion) = outcome {
        completion.external_session_id = Some(live.session_id.clone());
        if !live.config_state.models.is_empty() {
            completion.discovered_models = Some((
                live.config_state.models.clone(),
                live.config_state.current_model.clone(),
            ));
        }
        store_pooled_session(glint_session_id, live);
        return Ok(completion);
    }
    drop_off_ui_thread(vec![live]);
    outcome
}

pub async fn run_task(
    agent_id: &str,
    config: &ExternalAgentConfig,
    task: &str,
    cwd: &Path,
    access: Arc<Mutex<AccessMode>>,
    events: async_channel::Sender<ToolEvent>,
    timeout: Duration,
) -> Result<crate::generation::Completion, String> {
    let cwd = normalize_cwd(cwd);
    let (mut child, _guard, stdout, stdin, stderr_tail) = spawn_child(config, Some(&cwd))?;
    let result = run_task_over_streams(
        agent_id,
        task,
        &cwd,
        config.auth_method.as_deref(),
        access,
        events,
        timeout,
        stdout,
        stdin,
        stderr_tail,
    )
    .await;
    let _ = child.kill().await;
    result
}

struct TrackedToolCall {
    call: ToolCall,
    started_at: Instant,
    last_output: Option<String>,
    completed: bool,
}

fn capability_enabled(init: &Value, path: &[&str]) -> bool {
    let mut cur = init.get("agentCapabilities");
    for seg in path {
        cur = cur.and_then(|v| v.get(*seg));
    }
    matches!(cur, Some(v) if !v.is_null() && v != &Value::Bool(false))
}

async fn request_with_auth_retry(
    transport: &AcpTransport,
    init: &Value,
    configured_auth: Option<&str>,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let call = || async {
        tokio::time::timeout(HANDSHAKE_TIMEOUT, transport.request(method, params.clone()))
            .await
            .map_err(|_| format!("外部代理 {method} 超时"))?
    };
    match call().await {
        Ok(resp) => Ok(resp),
        Err(err) if configured_auth.is_none() && looks_like_auth_error(&err) => {
            let info = parse_initialize_info(init);
            let fallback = info
                .auth_methods
                .iter()
                .find(|m| m.as_str() == "oauth-personal")
                .or_else(|| info.auth_methods.first())
                .cloned();
            if let Some(method_id) = fallback {
                send_authenticate(transport, &method_id).await?;
                call().await
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

async fn establish_session(
    transport: &AcpTransport,
    notif_rx: &mut mpsc::UnboundedReceiver<IncomingNotification>,
    init: &Value,
    cwd: &Path,
    configured_auth: Option<&str>,
    prev_session_id: Option<&str>,
) -> Result<(String, bool, SessionConfigState), String> {
    let cwd_str = strip_windows_verbatim_prefix(&cwd.to_string_lossy());

    if let Some(prev_id) = prev_session_id.map(str::trim).filter(|s| !s.is_empty()) {
        if capability_enabled(init, &["sessionCapabilities", "resume"]) {
            if let Ok(resp) = request_with_auth_retry(
                transport,
                init,
                configured_auth,
                "session/resume",
                json!({ "sessionId": prev_id, "cwd": cwd_str, "mcpServers": [] }),
            )
            .await
            {
                let sid = resp
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(prev_id)
                    .to_owned();
                let config_state = SessionConfigState::from_session_response(&resp);
                return Ok((sid, true, config_state));
            }
        } else if init
            .get("agentCapabilities")
            .and_then(|c| c.get("loadSession"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            let load_fut = request_with_auth_retry(
                transport,
                init,
                configured_auth,
                "session/load",
                json!({ "sessionId": prev_id, "cwd": cwd_str, "mcpServers": [] }),
            );
            tokio::pin!(load_fut);
            let loaded = loop {
                tokio::select! {
                    _ = notif_rx.recv() => {}
                    res = &mut load_fut => break res,
                }
            };
            while notif_rx.try_recv().is_ok() {}
            if let Ok(resp) = loaded {
                let sid = resp
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(prev_id)
                    .to_owned();
                let config_state = SessionConfigState::from_session_response(&resp);
                return Ok((sid, true, config_state));
            }
        }
    }

    let session_resp = request_with_auth_retry(
        transport,
        init,
        configured_auth,
        "session/new",
        json!({
            "cwd": cwd_str,
            "mcpServers": [],
        }),
    )
    .await?;
    let session_id = session_resp
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("外部代理未返回有效的 sessionId")?
        .to_owned();
    let config_state = SessionConfigState::from_session_response(&session_resp);
    Ok((session_id, false, config_state))
}

#[allow(clippy::too_many_arguments)]
async fn start_session_over_streams<R, W>(
    child: Option<tokio::process::Child>,
    guard: Option<ProcessGroupGuard>,
    agent_id: &str,
    config: ExternalAgentConfig,
    cwd: &Path,
    prev_session_id: Option<&str>,
    reader: R,
    writer: W,
    stderr_tail: Arc<Mutex<String>>,
) -> Result<(LiveAcpSession, bool), String>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (transport, req_rx, mut notif_rx, reader_task, writer_task) =
        AcpTransport::spawn(reader, writer, stderr_tail);
    let init = match send_initialize(&transport).await {
        Ok(init) => init,
        Err(err) => {
            reader_task.abort();
            writer_task.abort();
            return Err(err);
        }
    };
    let configured_auth = config
        .auth_method
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(method_id) = configured_auth
        && let Err(err) = send_authenticate(&transport, method_id).await
    {
        reader_task.abort();
        writer_task.abort();
        return Err(err);
    }

    let (session_id, resumed, config_state) = match establish_session(
        &transport,
        &mut notif_rx,
        &init,
        cwd,
        configured_auth,
        prev_session_id,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            reader_task.abort();
            writer_task.abort();
            return Err(err);
        }
    };

    Ok((
        LiveAcpSession {
            _child: child,
            _guard: guard,
            transport,
            req_rx,
            notif_rx,
            reader_task,
            writer_task,
            session_id,
            agent_id: agent_id.to_owned(),
            cwd: cwd.to_path_buf(),
            config,
            config_state,
        },
        resumed,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_task_over_streams<R, W>(
    agent_id: &str,
    task: &str,
    cwd: &Path,
    auth_method: Option<&str>,
    access: Arc<Mutex<AccessMode>>,
    events: async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
    reader: R,
    writer: W,
    stderr_tail: Arc<Mutex<String>>,
) -> Result<crate::generation::Completion, String>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (transport, mut req_rx, mut notif_rx, reader_task, writer_task) =
        AcpTransport::spawn(reader, writer, stderr_tail);

    let result = async {
        let init = send_initialize(&transport).await?;
        let configured_auth = auth_method.map(str::trim).filter(|s| !s.is_empty());
        if let Some(method_id) = configured_auth {
            send_authenticate(&transport, method_id).await?;
        }
        let (session_id, _, _) =
            establish_session(&transport, &mut notif_rx, &init, cwd, configured_auth, None).await?;
        execute_prompt_turn(
            agent_id,
            &session_id,
            task,
            &transport,
            &mut req_rx,
            &mut notif_rx,
            &access,
            &events,
            timeout_duration,
        )
        .await
    }
    .await;

    reader_task.abort();
    writer_task.abort();
    result
}

#[allow(clippy::too_many_arguments)]
async fn execute_prompt_turn(
    agent_id: &str,
    session_id: &str,
    prompt: &str,
    transport: &AcpTransport,
    req_rx: &mut mpsc::UnboundedReceiver<IncomingRequest>,
    notif_rx: &mut mpsc::UnboundedReceiver<IncomingNotification>,
    access: &Arc<Mutex<AccessMode>>,
    events: &async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
) -> Result<crate::generation::Completion, String> {
    let started = Instant::now();
    while notif_rx.try_recv().is_ok() {}

    let prompt_fut = transport.request(
        "session/prompt",
        json!({
            "sessionId": session_id,
            "prompt": [{ "type": "text", "text": prompt }],
        }),
    );
    tokio::pin!(prompt_fut);

    let timeout = tokio::time::sleep(timeout_duration);
    tokio::pin!(timeout);

    let (wait_tx, mut wait_rx) = mpsc::unbounded_channel::<bool>();
    let mut active_waits: usize = 0;
    let mut waiting_since: Option<tokio::time::Instant> = None;

    let mut blocks: Vec<ContentBlock> = Vec::new();
    let mut tracked_tools: HashMap<String, TrackedToolCall> = HashMap::new();
    let mut tool_order: Vec<String> = Vec::new();
    let mut tool_records: Vec<ToolRecord> = Vec::new();

    let prompt_result = loop {
        tokio::select! {
            biased;
            Some(delta) = wait_rx.recv() => {
                if delta {
                    if active_waits == 0 {
                        waiting_since = Some(tokio::time::Instant::now());
                    }
                    active_waits += 1;
                } else if active_waits > 0 {
                    active_waits -= 1;
                    if active_waits == 0
                        && let Some(since) = waiting_since.take()
                    {
                        let deadline = timeout.deadline() + since.elapsed();
                        timeout.as_mut().reset(deadline);
                    }
                }
            }
            Some(req) = req_rx.recv() => {
                let transport = transport.clone();
                let access = access.clone();
                let events = events.clone();
                let wait_tx = wait_tx.clone();
                let agent_id = agent_id.to_owned();
                tokio::spawn(async move {
                    handle_incoming_request(req, &agent_id, &transport, &access, &events, &wait_tx).await;
                });
            }
            Some(notif) = notif_rx.recv() => {
                if notif.method == "session/update" {
                    handle_session_update(
                        agent_id,
                        &notif.params,
                        &mut blocks,
                        &mut tracked_tools,
                        &mut tool_order,
                        &mut tool_records,
                        events,
                    );
                }
            }
            _ = &mut timeout, if waiting_since.is_none() => {
                let _ = transport.notify("session/cancel", json!({ "sessionId": session_id }));
                let _ = tokio::time::timeout(CANCEL_GRACE, &mut prompt_fut).await;
                return Err("外部代理执行超时，已取消".into());
            }
            res = &mut prompt_fut => {
                break res?;
            }
        }
    };

    // Drain any already-buffered notifications emitted just before prompt completion.
    while let Ok(notif) = notif_rx.try_recv() {
        if notif.method == "session/update" {
            handle_session_update(
                agent_id,
                &notif.params,
                &mut blocks,
                &mut tracked_tools,
                &mut tool_order,
                &mut tool_records,
                events,
            );
        }
    }

    if prompt_result.get("stopReason").and_then(Value::as_str) == Some("cancelled") {
        return Err("外部代理任务已取消".into());
    }

    // Ensure any tool calls that remained open at prompt end are finalized.
    let has_unfinished = tracked_tools.values().any(|t| !t.completed);
    if has_unfinished {
        close_unfinished_tools(&mut blocks, &mut tool_records, "外部代理已结束本轮响应");
        let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
    }

    let text = collect_reply_text(&blocks, &tool_records);
    let reasoning = blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Thinking(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");

    Ok(crate::generation::Completion {
        steering_boundary: None,
        blocks,
        text,
        stats: GenerationStats {
            elapsed_ms: started.elapsed().as_millis() as u64,
            ..Default::default()
        },
        tool_calls: Vec::new(),
        argument_errors: HashMap::new(),
        tool_records,
        raw_content: prompt_result,
        reasoning,
        external_session_id: Some(session_id.to_owned()),
        discovered_models: None,
    })
}

async fn handle_incoming_request(
    req: IncomingRequest,
    agent_id: &str,
    transport: &AcpTransport,
    access: &Arc<Mutex<AccessMode>>,
    events: &async_channel::Sender<ToolEvent>,
    wait_tx: &mpsc::UnboundedSender<bool>,
) {
    if req.method != "session/request_permission" {
        transport.respond_error(req.id, -32601, "Method not supported by Glint ACP client");
        return;
    }

    let options = req
        .params
        .get("options")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tool_call = req.params.get("toolCall").unwrap_or(&Value::Null);
    if tool_call
        .get("toolCallId")
        .and_then(Value::as_str)
        .is_some_and(|id| id.starts_with("interaction_"))
        && !options.is_empty()
    {
        handle_interaction_question(req.id, tool_call, &options, transport, events, wait_tx).await;
        return;
    }

    let allow_option_id = pick_option_id(&options, &["allow_once", "allow_always"], "allow")
        .or_else(|| {
            options
                .first()
                .and_then(|o| o.get("optionId"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    let reject_option_id = pick_option_id(&options, &["reject_once", "reject_always"], "reject");

    let mode = access.lock().map(|g| *g).unwrap_or(AccessMode::Ask);

    let approved = if mode == AccessMode::Ask {
        let tool_call = req.params.get("toolCall").unwrap_or(&Value::Null);
        let title = tool_call
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("请求执行操作");
        let kind = tool_call
            .get("kind")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("permission");
        let call = ToolCall {
            id: format!("acp-perm-{}", req.id),
            name: format!("external:{agent_id}:{kind}"),
            arguments: json!({
                "agent": agent_id,
                "title": title,
                "kind": kind,
                "input": tool_call.get("rawInput").cloned().unwrap_or(Value::Null),
                "locations": tool_call.get("locations").cloned().unwrap_or(Value::Null),
            }),
        };
        let (respond, response) = oneshot::channel();
        let _ = wait_tx.send(true);
        let sent = events
            .send(ToolEvent::Approval {
                agent_id: None,
                call,
                respond,
            })
            .await;
        let decision = if sent.is_ok() {
            response.await.unwrap_or(false)
        } else {
            false
        };
        let _ = wait_tx.send(false);
        let _ = events.try_send(ToolEvent::ApprovalResolved);
        decision
    } else {
        true
    };

    let outcome = if approved {
        match allow_option_id {
            Some(option_id) => {
                json!({ "outcome": { "outcome": "selected", "optionId": option_id } })
            }
            None => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    } else {
        match reject_option_id {
            Some(option_id) => {
                json!({ "outcome": { "outcome": "selected", "optionId": option_id } })
            }
            None => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    };
    transport.respond_result(req.id, outcome);
}

async fn handle_interaction_question(
    req_id: Value,
    tool_call: &Value,
    options: &[Value],
    transport: &AcpTransport,
    events: &async_channel::Sender<ToolEvent>,
    wait_tx: &mpsc::UnboundedSender<bool>,
) {
    let raw_question = tool_call
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("请选择一个选项");
    let question = truncate_utf8_bytes(raw_question, 8000);

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut ui_labels: Vec<String> = Vec::new();
    let mut seen_labels = HashSet::new();
    for opt in options {
        let Some(opt_id) = opt
            .get("optionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let label = opt
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(opt_id);
        let label = truncate_utf8_bytes(label, 1000);
        pairs.push((opt_id.to_owned(), label.clone()));
        if ui_labels.len() < 6 && seen_labels.insert(label.clone()) {
            ui_labels.push(label);
        }
    }
    if pairs.is_empty() {
        transport.respond_result(req_id, json!({ "outcome": { "outcome": "cancelled" } }));
        return;
    }

    let qid = uuid::Uuid::new_v4();
    let (respond, response) = oneshot::channel();
    let _ = wait_tx.send(true);
    let sent = events
        .send(ToolEvent::Question(crate::ask_question::Request {
            id: qid,
            agent_id: None,
            question,
            options: ui_labels,
            respond,
        }))
        .await;
    let answer = if sent.is_ok() {
        response.await.ok().flatten()
    } else {
        None
    };
    let _ = wait_tx.send(false);
    let _ = events.try_send(ToolEvent::QuestionResolved(qid));

    let matched = answer.as_deref().and_then(|ans| {
        let trimmed = ans.trim();
        pairs
            .iter()
            .find(|(id, label)| label == trimmed || id == trimmed)
            .or_else(|| {
                let lower = trimmed.to_ascii_lowercase();
                pairs.iter().find(|(id, label)| {
                    label.to_ascii_lowercase() == lower || id.to_ascii_lowercase() == lower
                })
            })
            .map(|(id, _)| id.clone())
    });

    let outcome = match matched {
        Some(option_id) => json!({ "outcome": { "outcome": "selected", "optionId": option_id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    };
    transport.respond_result(req_id, outcome);
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn pick_option_id(options: &[Value], preferred_kinds: &[&str], prefix: &str) -> Option<String> {
    for kind in preferred_kinds {
        if let Some(id) = options.iter().find_map(|o| {
            (o.get("kind").and_then(Value::as_str) == Some(*kind))
                .then(|| o.get("optionId").and_then(Value::as_str))
                .flatten()
        }) {
            return Some(id.to_owned());
        }
    }
    options.iter().find_map(|o| {
        o.get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| k.starts_with(prefix))
            .then(|| o.get("optionId").and_then(Value::as_str))
            .flatten()
            .map(str::to_owned)
    })
}

fn handle_session_update(
    agent_id: &str,
    params: &Value,
    blocks: &mut Vec<ContentBlock>,
    tracked_tools: &mut HashMap<String, TrackedToolCall>,
    tool_order: &mut Vec<String>,
    tool_records: &mut Vec<ToolRecord>,
    events: &async_channel::Sender<ToolEvent>,
) {
    let update = params.get("update").unwrap_or(params);
    let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "agent_message_chunk" | "agent_message" => {
            if let Some(text) = extract_content_text(update.get("content"))
                && !text.is_empty()
            {
                if let Some(ContentBlock::Text(existing)) = blocks.last_mut() {
                    existing.push_str(&text);
                } else {
                    blocks.push(ContentBlock::Text(text));
                }
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            }
        }
        "agent_thought_chunk" | "agent_thought" => {
            if let Some(text) = extract_content_text(update.get("content"))
                && !text.is_empty()
            {
                if let Some(ContentBlock::Thinking(existing)) = blocks.last_mut() {
                    existing.push_str(&text);
                } else {
                    blocks.push(ContentBlock::Thinking(text));
                }
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            }
        }
        "tool_call" | "tool_call_update" => {
            let Some(call_id) = update
                .get("toolCallId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            else {
                return;
            };
            let title = update
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let tool_kind = update
                .get("kind")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let status = update.get("status").and_then(Value::as_str);

            let first_seen = !tracked_tools.contains_key(&call_id);
            if first_seen {
                let suffix = tool_kind.or(title).unwrap_or("tool");
                let args = build_tool_arguments(update, title, tool_kind);
                let call = ToolCall {
                    id: call_id.clone(),
                    name: format!("external:{agent_id}:{suffix}"),
                    arguments: args,
                };
                tracked_tools.insert(
                    call_id.clone(),
                    TrackedToolCall {
                        call: call.clone(),
                        started_at: Instant::now(),
                        last_output: None,
                        completed: false,
                    },
                );
                tool_order.push(call_id.clone());
                blocks.push(ContentBlock::ToolCall(call.clone()));
                let _ = events.try_send(ToolEvent::Started(call));
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            } else if let Some(entry) = tracked_tools.get_mut(&call_id) {
                if let Some(raw_input) = update.get("rawInput").filter(|v| !v.is_null()) {
                    entry.call.arguments = raw_input.clone();
                }
            }

            let preview = extract_tool_output_text(update);
            if let Some(entry) = tracked_tools.get_mut(&call_id) {
                if let Some(text) = &preview
                    && !text.is_empty()
                    && entry.last_output.as_deref() != Some(text.as_str())
                {
                    entry.last_output = Some(text.clone());
                    let _ = events.try_send(ToolEvent::Output {
                        call_id: call_id.clone(),
                        output: text.clone(),
                    });
                }

                if matches!(status, Some("completed" | "failed")) && !entry.completed {
                    let success = status == Some("completed");
                    entry.completed = true;
                    let result = entry
                        .last_output
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| {
                            if success {
                                "已完成".into()
                            } else {
                                "执行失败".into()
                            }
                        });
                    let record = ToolRecord {
                        nested_tools: Default::default(),
                        change: None,
                        subagent: None,
                        call: entry.call.clone(),
                        result,
                        success,
                        elapsed_ms: entry.started_at.elapsed().as_millis() as u64,
                        live_output: None,
                    };
                    if let Some(existing) = tool_records
                        .iter_mut()
                        .find(|r| r.call.id == record.call.id)
                    {
                        *existing = record.clone();
                    } else {
                        tool_records.push(record.clone());
                    }
                    upsert_tool_result_block(blocks, record.clone());
                    let _ = events.try_send(ToolEvent::Completed(record));
                    let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
                }
            }
        }
        "plan" | "plan_update" => {
            if let Some(todos) = parse_plan_entries(update.get("entries")) {
                let _ = events.try_send(ToolEvent::TodoUpdated(todos));
            }
        }
        _ => {}
    }
}

fn build_tool_arguments(update: &Value, title: Option<&str>, kind: Option<&str>) -> Value {
    if let Some(raw_input) = update.get("rawInput").filter(|v| !v.is_null()) {
        return raw_input.clone();
    }
    let mut map = serde_json::Map::new();
    if let Some(title) = title {
        map.insert("title".into(), json!(title));
    }
    if let Some(kind) = kind {
        map.insert("kind".into(), json!(kind));
    }
    if let Some(locations) = update.get("locations").filter(|v| !v.is_null()) {
        map.insert("locations".into(), locations.clone());
    }
    Value::Object(map)
}

fn upsert_tool_result_block(blocks: &mut Vec<ContentBlock>, record: ToolRecord) {
    if let Some(existing) = blocks
        .iter_mut()
        .find(|b| matches!(b, ContentBlock::ToolResult(r) if r.call.id == record.call.id))
    {
        *existing = ContentBlock::ToolResult(record);
    } else {
        blocks.push(ContentBlock::ToolResult(record));
    }
}

fn extract_content_text(value: Option<&Value>) -> Option<String> {
    let value = value?;
    if let Some(s) = value.as_str() {
        return Some(s.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let joined: Vec<String> = arr
            .iter()
            .filter_map(|item| extract_content_text(Some(item)))
            .filter(|s| !s.is_empty())
            .collect();
        return (!joined.is_empty()).then(|| joined.join("\n"));
    }
    let obj = value.as_object()?;
    match obj.get("type").and_then(Value::as_str) {
        Some("text") => obj.get("text").and_then(Value::as_str).map(str::to_owned),
        Some("resource") => obj
            .get("resource")
            .and_then(|r| r.get("text"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        Some("resource_link") => obj.get("uri").and_then(Value::as_str).map(str::to_owned),
        _ => obj.get("text").and_then(Value::as_str).map(str::to_owned),
    }
}

fn extract_tool_output_text(update: &Value) -> Option<String> {
    if let Some(raw_output) = update.get("rawOutput").filter(|v| !v.is_null()) {
        if let Some(text) = raw_output.as_str() {
            return Some(text.to_owned());
        }
        return Some(raw_output.to_string());
    }
    let content = update.get("content")?.as_array()?;
    let mut parts = Vec::new();
    for entry in content {
        match entry.get("type").and_then(Value::as_str) {
            Some("content") => {
                if let Some(text) = extract_content_text(entry.get("content"))
                    && !text.is_empty()
                {
                    parts.push(text);
                }
            }
            Some("diff") => {
                if let Some(path) = entry.get("path").and_then(Value::as_str) {
                    parts.push(format!("diff: {path}"));
                }
            }
            Some("terminal") => {
                if let Some(id) = entry.get("terminalId").and_then(Value::as_str) {
                    parts.push(format!("terminal: {id}"));
                }
            }
            _ => {
                if let Some(text) = extract_content_text(Some(entry))
                    && !text.is_empty()
                {
                    parts.push(text);
                }
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

fn parse_plan_entries(entries: Option<&Value>) -> Option<Vec<crate::todo::Item>> {
    let entries = entries?.as_array()?;
    let mut items = Vec::new();
    let mut has_in_progress = false;
    for entry in entries.iter().take(30) {
        let Some(content) = entry
            .get("content")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let status = match entry.get("status").and_then(Value::as_str) {
            Some("completed") => crate::todo::Status::Completed,
            Some("in_progress" | "inProgress") if !has_in_progress => {
                has_in_progress = true;
                crate::todo::Status::InProgress
            }
            Some("in_progress" | "inProgress") => crate::todo::Status::Pending,
            _ => crate::todo::Status::Pending,
        };
        items.push(crate::todo::Item {
            content: content.chars().take(500).collect(),
            status,
        });
    }
    Some(items)
}

fn collect_reply_text(blocks: &[ContentBlock], tool_records: &[ToolRecord]) -> String {
    let text = blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if !text.trim().is_empty() {
        return text;
    }
    let done: HashSet<&str> = tool_records
        .iter()
        .filter(|r| r.success)
        .map(|r| r.call.name.as_str())
        .collect();
    if done.is_empty() {
        String::new()
    } else {
        format!("外部代理已完成 {} 个工具调用。", tool_records.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn duplex_pair() -> (
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    ) {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (c_read, c_write) = tokio::io::split(client_io);
        let (s_read, s_write) = tokio::io::split(server_io);
        (c_read, c_write, s_read, s_write)
    }

    async fn read_msg(
        reader: &mut BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    ) -> Value {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.unwrap();
        assert!(n > 0, "unexpected EOF waiting for client message");
        serde_json::from_str(line.trim()).unwrap()
    }

    async fn send_msg(writer: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>, msg: Value) {
        let line = format!("{}\n", serde_json::to_string(&msg).unwrap());
        writer.write_all(line.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();
    }

    #[tokio::test]
    async fn passive_probe_sends_only_initialize_and_parses_capabilities() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            assert_eq!(init["method"], "initialize");
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "id": init["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentInfo": { "name": "MockACP", "version": "1.2.3" },
                        "authMethods": [
                            { "id": "oauth-personal", "name": "Log in with Google" },
                            { "id": "gemini-api-key", "name": "Gemini API key" }
                        ],
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": { "image": true, "audio": false }
                        }
                    }
                }),
            )
            .await;
            let mut extra = String::new();
            assert_eq!(reader.read_line(&mut extra).await.unwrap(), 0);
        });

        let info = probe_over_streams(c_read, c_write, Default::default())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(info.protocol_version, 1);
        assert_eq!(info.agent_name.as_deref(), Some("MockACP"));
        assert_eq!(info.agent_version.as_deref(), Some("1.2.3"));
        assert_eq!(
            info.capabilities,
            vec![
                "loadSession".to_owned(),
                "promptCapabilities.image".to_owned()
            ]
        );
        assert_eq!(
            info.auth_methods,
            vec!["oauth-personal".to_owned(), "gemini-api-key".to_owned()]
        );
    }

    #[tokio::test]
    async fn streaming_thoughts_text_tools_plan_and_unknown_rpc_are_mapped() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::Ask));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let new_sess = read_msg(&mut reader).await;
            assert_eq!(new_sess["method"], "session/new");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-1"}}),
            )
            .await;
            let prompt = read_msg(&mut reader).await;
            assert_eq!(prompt["method"], "session/prompt");

            // Send an unsupported client RPC method and verify graceful -32601 response.
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": "srv-9", "method": "terminal/create", "params": {}}),
            )
            .await;
            let err_resp = read_msg(&mut reader).await;
            assert_eq!(err_resp["id"], "srv-9");
            assert_eq!(err_resp["error"]["code"], -32601);

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "agent_thought_chunk",
                            "content": { "type": "text", "text": "先分析" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "plan",
                            "entries": [
                                { "content": "读取代码", "status": "completed" },
                                { "content": "运行测试", "status": "in_progress" }
                            ]
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "tool_call",
                            "toolCallId": "tc-1",
                            "title": "cargo test",
                            "kind": "execute",
                            "status": "in_progress",
                            "rawInput": { "cmd": "cargo test" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "tc-1",
                            "status": "completed",
                            "rawOutput": "all 5 passed"
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "已完成。" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let completion = run_task_over_streams(
            "claude",
            "检查测试",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();

        assert_eq!(completion.text, "已完成。");
        assert_eq!(completion.reasoning, "先分析");
        assert_eq!(completion.tool_records.len(), 1);
        assert!(completion.tool_records[0].success);
        assert_eq!(completion.tool_records[0].result, "all 5 passed");
        assert_eq!(
            completion.tool_records[0].call.name,
            "external:claude:execute"
        );

        let mut saw_todos = false;
        while let Ok(ev) = events_rx.try_recv() {
            if let ToolEvent::TodoUpdated(items) = ev {
                saw_todos = true;
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].status, crate::todo::Status::Completed);
                assert_eq!(items[1].status, crate::todo::Status::InProgress);
            }
        }
        assert!(saw_todos);
    }

    #[tokio::test]
    async fn permission_requests_follow_access_mode_and_pause_timeout() {
        for (mode, user_decision, expected_option) in [
            (AccessMode::Ask, Some(true), "allow-1"),
            (AccessMode::Ask, Some(false), "reject-1"),
            (AccessMode::AutoApprove, None, "allow-1"),
        ] {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(mode));
            let dir = tempfile::tempdir().unwrap();

            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let new_sess = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-1"}}),
                )
                .await;
                let prompt = read_msg(&mut reader).await;

                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": 77,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": "s-1",
                            "toolCall": { "toolCallId": "t1", "title": "写入 main.rs", "kind": "edit" },
                            "options": [
                                { "optionId": "allow-1", "name": "Allow once", "kind": "allow_once" },
                                { "optionId": "reject-1", "name": "Reject", "kind": "reject_once" }
                            ]
                        }
                    }),
                )
                .await;
                let perm_resp = read_msg(&mut reader).await;
                assert_eq!(perm_resp["id"], 77);
                assert_eq!(perm_resp["result"]["outcome"]["outcome"], "selected");
                assert_eq!(perm_resp["result"]["outcome"]["optionId"], expected_option);

                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "done" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });

            let responder = tokio::spawn(async move {
                let mut saw_approval = false;
                while let Ok(ev) = events_rx.recv().await {
                    if let ToolEvent::Approval { respond, .. } = ev {
                        saw_approval = true;
                        // Sleep longer than the 80ms prompt timeout to prove timeout pauses during approval.
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        let _ = respond.send(user_decision.unwrap());
                    }
                }
                saw_approval
            });

            let completion = run_task_over_streams(
                "codex",
                "edit",
                dir.path(),
                None,
                access,
                events_tx,
                Duration::from_millis(80),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            server.await.unwrap();
            let saw_approval = responder.await.unwrap();
            assert_eq!(saw_approval, mode == AccessMode::Ask);
            assert_eq!(completion.text, "done");
        }
    }

    #[tokio::test]
    async fn timeout_sends_session_cancel_notification() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let new_sess = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-cancel"}}),
            )
            .await;
            let _prompt = read_msg(&mut reader).await;
            let cancel = read_msg(&mut reader).await;
            assert_eq!(cancel["method"], "session/cancel");
            assert_eq!(cancel["params"]["sessionId"], "s-cancel");
        });

        let err = run_task_over_streams(
            "opencode",
            "slow task",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_millis(50),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert!(err.contains("超时"));
    }

    #[tokio::test]
    async fn authenticate_runs_eagerly_when_configured_and_retries_on_auth_error() {
        for configured in [Some("oauth-personal"), None] {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, _events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
            let dir = tempfile::tempdir().unwrap();

            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 2,
                            "authMethods": [{ "id": "oauth-personal", "name": "Google" }]
                        }
                    }),
                )
                .await;

                if configured.is_some() {
                    let auth = read_msg(&mut reader).await;
                    assert_eq!(auth["method"], "authenticate");
                    assert_eq!(auth["params"]["methodId"], "oauth-personal");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": auth["id"], "result": {}}),
                    )
                    .await;
                    let ns = read_msg(&mut reader).await;
                    assert_eq!(ns["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-auth"}}),
                    )
                    .await;
                } else {
                    let ns1 = read_msg(&mut reader).await;
                    assert_eq!(ns1["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({
                            "jsonrpc": "2.0",
                            "id": ns1["id"],
                            "error": { "code": -32000, "message": "Authentication required" }
                        }),
                    )
                    .await;
                    let auth = read_msg(&mut reader).await;
                    assert_eq!(auth["method"], "authenticate");
                    assert_eq!(auth["params"]["methodId"], "oauth-personal");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": auth["id"], "result": {}}),
                    )
                    .await;
                    let ns2 = read_msg(&mut reader).await;
                    assert_eq!(ns2["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": ns2["id"], "result": {"sessionId": "s-auth"}}),
                    )
                    .await;
                }

                let pr = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "authed-ok" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });

            let completion = run_task_over_streams(
                "antigravity",
                "hi",
                dir.path(),
                configured,
                access,
                events_tx,
                Duration::from_secs(10),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            server.await.unwrap();
            assert_eq!(completion.text, "authed-ok");
        }
    }

    #[tokio::test]
    async fn antigravity_interaction_permission_routes_to_question_in_full_access() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::FullAccess));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 2}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-q"}}),
            )
            .await;
            let pr = read_msg(&mut reader).await;

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "id": 91,
                    "method": "session/request_permission",
                    "params": {
                        "sessionId": "s-q",
                        "toolCall": { "toolCallId": "interaction_123", "title": "选择重构策略？" },
                        "options": [
                            { "optionId": "opt_a", "name": "方案 A", "kind": "allow_once" },
                            { "optionId": "opt_b", "name": "方案 B", "kind": "allow_once" }
                        ]
                    }
                }),
            )
            .await;
            let resp = read_msg(&mut reader).await;
            assert_eq!(resp["id"], 91);
            assert_eq!(resp["result"]["outcome"]["outcome"], "selected");
            assert_eq!(resp["result"]["outcome"]["optionId"], "opt_b");

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "chosen-b" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let responder = tokio::spawn(async move {
            let mut saw_question = false;
            while let Ok(ev) = events_rx.recv().await {
                match ev {
                    ToolEvent::Approval { .. } => panic!("interaction_ must not emit Approval"),
                    ToolEvent::Question(req) => {
                        saw_question = true;
                        assert_eq!(req.question, "选择重构策略？");
                        assert_eq!(req.options, vec!["方案 A".to_owned(), "方案 B".to_owned()]);
                        req.respond.send(Some("方案 B".into())).unwrap();
                    }
                    _ => {}
                }
            }
            saw_question
        });

        let completion = run_task_over_streams(
            "antigravity",
            "ask",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert!(responder.await.unwrap());
        assert_eq!(completion.text, "chosen-b");
    }

    #[tokio::test]
    async fn multi_turn_session_reuses_stream_without_reinitializing() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            assert_eq!(init["method"], "initialize");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            assert_eq!(ns["method"], "session/new");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "warm-1"}}),
            )
            .await;

            for expected in ["第一轮问题", "第二轮追问"] {
                let pr = read_msg(&mut reader).await;
                assert_eq!(pr["method"], "session/prompt");
                assert_eq!(pr["params"]["sessionId"], "warm-1");
                assert_eq!(pr["params"]["prompt"][0]["text"], expected);
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": format!("回复:{expected}") }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            }
        });

        let (mut live, resumed) = start_session_over_streams(
            None,
            None,
            "antigravity",
            ExternalAgentConfig::default(),
            dir.path(),
            None,
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        assert!(!resumed);

        let c1 = live
            .run_turn("第一轮问题", &access, &events_tx, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(c1.text, "回复:第一轮问题");
        assert_eq!(c1.external_session_id.as_deref(), Some("warm-1"));

        let c2 = live
            .run_turn("第二轮追问", &access, &events_tx, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(c2.text, "回复:第二轮追问");
        assert_eq!(c2.external_session_id.as_deref(), Some("warm-1"));
        drop(live);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn resume_and_load_replay_filtering_work_with_clean_fallback() {
        // Case 1: sessionCapabilities.resume succeeds without calling session/new.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {
                                "sessionCapabilities": { "resume": {} }
                            }
                        }
                    }),
                )
                .await;
                let res = read_msg(&mut reader).await;
                assert_eq!(res["method"], "session/resume");
                assert_eq!(res["params"]["sessionId"], "old-sid");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": res["id"], "result": {}}),
                )
                .await;
            });
            let (live, resumed) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("old-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(resumed);
            assert_eq!(live.session_id, "old-sid");
            drop(live);
            server.await.unwrap();
        }

        // Case 2: session/load drains replayed history updates silently, then live turn runs cleanly.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": { "loadSession": true }
                        }
                    }),
                )
                .await;
                let load = read_msg(&mut reader).await;
                assert_eq!(load["method"], "session/load");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "历史回放内容" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}),
                )
                .await;
                let pr = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "新回复" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });
            let (mut live, resumed) = start_session_over_streams(
                None,
                None,
                "codex",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("load-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(resumed);
            let comp = live
                .run_turn("继续", &access, &events_tx, Duration::from_secs(10))
                .await
                .unwrap();
            assert_eq!(comp.text, "新回复");
            while let Ok(ev) = events_rx.try_recv() {
                if let ToolEvent::Transcript(blocks) = ev {
                    let s: String = blocks
                        .iter()
                        .filter_map(|b| match b {
                            ContentBlock::Text(t) => Some(t.as_str()),
                            _ => None,
                        })
                        .collect();
                    assert!(!s.contains("历史回放内容"));
                }
            }
            drop(live);
            server.await.unwrap();
        }

        // Case 3: session/resume failure falls back to session/new with resumed == false.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {
                                "sessionCapabilities": { "resume": true }
                            }
                        }
                    }),
                )
                .await;
                let res = read_msg(&mut reader).await;
                assert_eq!(res["method"], "session/resume");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": res["id"], "error": {"code": -32001, "message": "not found"}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                assert_eq!(ns["method"], "session/new");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "fresh-sid"}}),
                )
                .await;
            });
            let (live, resumed) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("missing-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(!resumed);
            assert_eq!(live.session_id, "fresh-sid");
            drop(live);
            server.await.unwrap();
        }
    }

    #[test]
    fn handoff_prompt_handles_empty_and_budget_truncation() {
        assert_eq!(build_handoff_prompt(&[], "你好"), "你好");

        let mut msgs = Vec::new();
        let make = |role, text: String| crate::model::Message {
            checkpoint: false,
            compacted_at: None,
            display: None,
            quick_replies: vec![],
            thinking_ms: Default::default(),
            blocks: vec![],
            tools: vec![],
            stats: None,
            memory_recall: None,
            images: vec![],
            role,
            text,
            time: chrono::Local::now(),
        };
        msgs.push(make(
            crate::model::Role::User,
            "最初目标：重构登录模块".into(),
        ));
        msgs.push(make(crate::model::Role::Notice, "系统通知应忽略".into()));
        msgs.push(make(crate::model::Role::Agent, "收到，已分析文件".into()));
        let small = build_handoff_prompt(&msgs, "请继续");
        assert!(small.contains("用户: 最初目标：重构登录模块"));
        assert!(small.contains("助手: 收到，已分析文件"));
        assert!(!small.contains("系统通知应忽略"));
        assert!(small.ends_with("[最新用户请求]\n请继续"));

        for i in 0..12 {
            msgs.push(make(
                crate::model::Role::Agent,
                format!("第{i}轮中文输出：{}", "测试内容。".repeat(300)),
            ));
        }
        let big = build_handoff_prompt(&msgs, "最终追问");
        assert!(big.contains("用户: 最初目标：重构登录模块"));
        assert!(big.contains("早期对话已省略"));
        assert!(big.contains("第11轮中文输出"));
        assert!(big.len() <= HANDOFF_BUDGET_BYTES + 200);
    }

    #[tokio::test]
    async fn discover_models_parses_config_options_and_legacy_models() {
        // Case 1: Modern ACP configOptions + session/close.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.14" },
                            "agentCapabilities": { "sessionCapabilities": { "close": {} } }
                        }
                    }),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                assert_eq!(ns["method"], "session/new");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "disc-1",
                            "configOptions": [
                                {
                                    "id": "model",
                                    "category": "model",
                                    "type": "select",
                                    "currentValue": "gemini-4-neon",
                                    "options": [
                                        { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                                        { "value": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5" }
                                    ]
                                },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "type": "select",
                                    "currentValue": "high",
                                    "options": [
                                        { "value": "low", "name": "Low" },
                                        { "value": "high", "name": "High" }
                                    ]
                                }
                            ]
                        }
                    }),
                )
                .await;
                let close = read_msg(&mut reader).await;
                assert_eq!(close["method"], "session/close");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": close["id"], "result": {}}),
                )
                .await;
            });

            let (info, models, default_model) =
                discover_models_over_streams(dir.path(), None, c_read, c_write, Default::default())
                    .await
                    .unwrap();
            server.await.unwrap();
            assert_eq!(info.agent_name.as_deref(), Some("Antigravity ACP Server"));
            assert_eq!(default_model.as_deref(), Some("gemini-4-neon"));
            assert_eq!(models.len(), 2);
            assert_eq!(models[1].id, "claude-sonnet-5-5");
            assert_eq!(models[1].display_name(), "Claude Sonnet 5.5");
        }

        // Case 2: Legacy ACP models.availableModels fallback.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "disc-legacy",
                            "models": {
                                "currentModelId": "o3",
                                "availableModels": [
                                    { "modelId": "o3", "name": "OpenAI o3" },
                                    { "modelId": "gpt-5", "name": "GPT-5" }
                                ]
                            }
                        }
                    }),
                )
                .await;
            });

            let (_, models, default_model) =
                discover_models_over_streams(dir.path(), None, c_read, c_write, Default::default())
                    .await
                    .unwrap();
            server.await.unwrap();
            assert_eq!(default_model.as_deref(), Some("o3"));
            assert_eq!(models.len(), 2);
            assert_eq!(models[0].id, "o3");
            assert_eq!(models[1].id, "gpt-5");
        }
    }

    #[tokio::test]
    async fn apply_preferences_switches_model_before_thinking_and_supports_legacy_fallback() {
        // Case 1: Model switch narrows thought_options (removes xhigh), then Max maps cleanly to high.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "pref-1",
                            "configOptions": [
                                {
                                    "id": "model",
                                    "category": "model",
                                    "currentValue": "gemini-4-neon",
                                    "options": [
                                        { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                                        { "value": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5" }
                                    ]
                                },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "currentValue": "medium",
                                    "options": [
                                        { "value": "low" },
                                        { "value": "medium" },
                                        { "value": "high" },
                                        { "value": "xhigh" }
                                    ]
                                }
                            ]
                        }
                    }),
                )
                .await;

                let set_model = read_msg(&mut reader).await;
                assert_eq!(set_model["method"], "session/set_config_option");
                assert_eq!(set_model["params"]["configId"], "model");
                assert_eq!(set_model["params"]["value"], "claude-sonnet-5-5");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": set_model["id"],
                        "result": {
                            "configOptions": [
                                { "id": "model", "category": "model", "currentValue": "claude-sonnet-5-5", "options": [] },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "currentValue": "medium",
                                    "options": [{ "value": "low" }, { "value": "medium" }, { "value": "high" }]
                                }
                            ]
                        }
                    }),
                )
                .await;

                let set_thought = read_msg(&mut reader).await;
                assert_eq!(set_thought["method"], "session/set_config_option");
                assert_eq!(set_thought["params"]["configId"], "thought_level");
                assert_eq!(set_thought["params"]["value"], "high");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": set_thought["id"],
                        "result": {
                            "configOptions": [
                                { "id": "thought_level", "category": "thought_level", "currentValue": "high", "options": [] }
                            ]
                        }
                    }),
                )
                .await;
            });

            let (mut live, _) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                None,
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            apply_session_preferences(
                &mut live,
                Some("claude-sonnet-5-5"),
                crate::provider::Thinking::Max,
            )
            .await
            .unwrap();
            assert_eq!(
                live.config_state.current_model.as_deref(),
                Some("claude-sonnet-5-5")
            );
            assert_eq!(live.config_state.current_thought.as_deref(), Some("high"));
            drop(live);
            server.await.unwrap();
        }

        // Case 2: Fallback to session/set_model when session/set_config_option returns -32601.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "pref-2"}}),
                )
                .await;
                let first = read_msg(&mut reader).await;
                assert_eq!(first["method"], "session/set_config_option");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": first["id"], "error": {"code": -32601, "message": "Method not found"}}),
                )
                .await;
                let fallback = read_msg(&mut reader).await;
                assert_eq!(fallback["method"], "session/set_model");
                assert_eq!(fallback["params"]["modelId"], "gpt-5");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": fallback["id"], "result": {}}),
                )
                .await;
            });

            let (mut live, _) = start_session_over_streams(
                None,
                None,
                "codex",
                ExternalAgentConfig::default(),
                dir.path(),
                None,
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            apply_session_preferences(&mut live, Some("gpt-5"), crate::provider::Thinking::Default)
                .await
                .unwrap();
            assert_eq!(live.config_state.current_model.as_deref(), Some("gpt-5"));
            drop(live);
            server.await.unwrap();
        }
    }

    #[test]
    fn windows_verbatim_prefix_is_stripped_from_cwd() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\D:\Workspace\agentspace"),
            r"D:\Workspace\agentspace"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\unc\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"D:\Workspace\agentspace"),
            r"D:\Workspace\agentspace"
        );
    }

    #[tokio::test]
    async fn establish_session_strips_windows_verbatim_prefix_in_rpc_cwd() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            assert_eq!(ns["method"], "session/new");
            assert_eq!(ns["params"]["cwd"], r"D:\Workspace\agentspace");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-cwd"}}),
            )
            .await;
            let pr = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let verbatim = Path::new(r"\\?\D:\Workspace\agentspace");
        let completion = run_task_over_streams(
            "antigravity",
            "hi",
            verbatim,
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(completion.external_session_id.as_deref(), Some("s-cwd"));
    }

    #[tokio::test]
    #[ignore = "requires local agy CLI installed"]
    async fn local_agy_acp_passive_probe() {
        let cfg = ExternalAgentConfig {
            command: "agy".into(),
            args: vec!["acp".into()],
            ..Default::default()
        };
        let info = probe(&cfg, None).await.unwrap();
        assert!(info.protocol_version >= 1);
        assert!(info.agent_name.is_some());
    }
}
