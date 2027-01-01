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


mod transport;
mod updates;
#[cfg(test)]
mod tests;

use transport::*;
use updates::*;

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
    let effective_cwd = gpui_glint::paths::normalize_path_buf(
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
            Some(access),
            events,
            timeout_duration,
        )
        .await
    }
}

pub(super) async fn translate(
    agent: &str,
    config: ExternalAgentConfig,
    model: Option<&str>,
    prompt: &str,
    cwd: &Path,
    timeout: Duration,
) -> Result<crate::generation::Completion, String> {
    let (child, guard, stdout, stdin, stderr) = spawn_child(&config, Some(cwd))?;
    let (mut live, _) = start_session_over_streams(
        Some(child),
        guard,
        agent,
        config,
        cwd,
        None,
        stdout,
        stdin,
        stderr,
    )
    .await?;
    apply_session_preferences(&mut live, model, crate::provider::Thinking::Default).await?;
    let (events, _) = async_channel::bounded(1);
    execute_prompt_turn(
        agent,
        &live.session_id,
        prompt,
        &live.transport,
        &mut live.req_rx,
        &mut live.notif_rx,
        None,
        &events,
        timeout,
    )
    .await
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
    let cwd = gpui_glint::paths::normalize_path_buf(&cwd);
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
    let cwd = gpui_glint::paths::normalize_path_buf(cwd);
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
    let cwd_str = gpui_glint::paths::display_path(cwd);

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
            Some(&access),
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
    access: Option<&Arc<Mutex<AccessMode>>>,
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
                let Some(access) = access else {
                    transport.respond_error(req.id, -32601, "Tools disabled for command translation");
                    return Err("纯文本生成不允许外部代理请求工具或权限".into());
                };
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
                if access.is_none() && matches!(notif.params.pointer("/update/sessionUpdate").and_then(Value::as_str), Some("tool_call" | "tool_call_update")) {
                    return Err("纯文本生成不允许调用工具".into());
                }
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
