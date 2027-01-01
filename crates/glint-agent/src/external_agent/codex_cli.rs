//! Native OpenAI Codex CLI driver (`codex exec --json -` / `codex exec resume <id> --json -`).
use super::{
    ExternalAgentConfig, ExternalModelOption, ProbeInfo,
    driver::{ProcessGroupGuard, SessionTurnParams, TaskParams, configure_cli_command},
};
use crate::{
    generation::{Completion, ContentBlock, GenerationStats, close_unfinished_tools},
    tools::{AccessMode, ToolCall, ToolEvent, ToolRecord},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn probe(config: &ExternalAgentConfig, cwd: Option<&Path>) -> Result<ProbeInfo, String> {
    let mut command = configure_cli_command(config, cwd);
    command.arg("--version");
    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .map_err(|_| "Codex CLI 探测超时".to_owned())?
        .map_err(|e| format!("无法启动 Codex CLI `{}`：{e}", config.command))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(format!("Codex CLI 返回错误：{stderr}"));
    }
    let version_line = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok(ProbeInfo {
        protocol_version: 1,
        agent_name: Some("Codex CLI".into()),
        agent_version: (!version_line.is_empty()).then_some(version_line),
        capabilities: vec![
            "native_resume".into(),
            "jsonl_stream".into(),
            "sandbox_modes".into(),
        ],
        auth_methods: vec!["codex-login".into()],
    })
}

pub async fn discover_models(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<(ProbeInfo, Vec<ExternalModelOption>, Option<String>), String> {
    let info = probe(config, cwd).await.unwrap_or(ProbeInfo {
        protocol_version: 1,
        agent_name: Some("Codex CLI".into()),
        agent_version: None,
        capabilities: vec!["native_resume".into(), "jsonl_stream".into()],
        auth_methods: vec!["codex-login".into()],
    });
    if let Some((models, default_model)) = load_cached_models(config) {
        return Ok((info, models, default_model));
    }
    if !config.models.is_empty() {
        return Ok((info, config.models.clone(), config.default_model.clone()));
    }
    let presets = vec![
        ExternalModelOption {
            id: "gpt-5.4".into(),
            name: "GPT-5.4".into(),
        },
        ExternalModelOption {
            id: "gpt-5.3-codex".into(),
            name: "GPT-5.3 Codex".into(),
        },
        ExternalModelOption {
            id: "o3".into(),
            name: "o3".into(),
        },
    ];
    Ok((info, presets, Some("gpt-5.4".into())))
}

fn codex_home_dir(config: &ExternalAgentConfig) -> Option<PathBuf> {
    if let Some(dir) = config.env.get("CODEX_HOME").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    gpui_glint::paths::home_dir().map(|home| home.join(".codex"))
}

fn load_cached_models(
    config: &ExternalAgentConfig,
) -> Option<(Vec<ExternalModelOption>, Option<String>)> {
    let home = codex_home_dir(config)?;
    let cache_text = std::fs::read_to_string(home.join("models_cache.json")).ok()?;
    let models = parse_models_cache(&cache_text);
    if models.is_empty() {
        return None;
    }
    let configured_default = std::fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|text| parse_config_default_model(&text));
    let default_model = configured_default
        .filter(|id| models.iter().any(|m| m.id == *id))
        .or_else(|| models.first().map(|m| m.id.clone()));
    Some((models, default_model))
}

fn parse_models_cache(text: &str) -> Vec<ExternalModelOption> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(entries) = value
        .get("models")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
    else {
        return Vec::new();
    };
    let mut ranked: Vec<(i64, usize, ExternalModelOption)> = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        if let Some(vis) = obj.get("visibility").and_then(Value::as_str)
            && !vis.eq_ignore_ascii_case("list")
        {
            continue;
        }
        if obj.get("supported_in_api").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(id) = obj
            .get("slug")
            .or_else(|| obj.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let name = obj
            .get("display_name")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let priority = obj
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX);
        ranked.push((
            priority,
            index,
            ExternalModelOption {
                id: id.to_owned(),
                name: name.to_owned(),
            },
        ));
    }
    ranked.sort_by_key(|(priority, index, _)| (*priority, *index));
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .map(|(_, _, option)| option)
        .filter(|option| seen.insert(option.id.clone()))
        .collect()
}

fn parse_config_default_model(text: &str) -> Option<String> {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            break;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "model" {
            continue;
        }
        let value = value.trim();
        let unquoted = if let Some(rest) = value.strip_prefix('"') {
            rest.split('"').next()?
        } else if let Some(rest) = value.strip_prefix('\'') {
            rest.split('\'').next()?
        } else {
            value.split('#').next()?.trim()
        };
        let trimmed = unquoted.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub async fn run_session_turn(params: SessionTurnParams) -> Result<Completion, String> {
    let access = *params.access.lock().map_err(|_| "无法读取权限模式")?;
    let effective_prompt = if params.prev_external_session_id.is_some() {
        params.prompt.clone()
    } else {
        params.handoff.build_external_prompt(&params.prompt)
    };
    run_cli(
        &params.config,
        &effective_prompt,
        params.prev_external_session_id.as_deref(),
        params.model.as_deref(),
        &params.cwd,
        Some(access),
        &params.events,
        params.timeout_duration,
    )
    .await
}

pub async fn run_task(params: TaskParams) -> Result<Completion, String> {
    let access = *params.access.lock().map_err(|_| "无法读取权限模式")?;
    run_cli(
        &params.config,
        &params.task,
        None,
        params.model.as_deref().or(params.config.default_model.as_deref()),
        &params.cwd,
        Some(access),
        &params.events,
        params.timeout,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_cli(
    config: &ExternalAgentConfig,
    prompt: &str,
    resume_thread_id: Option<&str>,
    model: Option<&str>,
    cwd: &Path,
    access: Option<AccessMode>,
    events: &async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
) -> Result<Completion, String> {
    let started = Instant::now();
    let mut command = configure_cli_command(config, Some(cwd));
    command.arg("exec");
    if let Some(tid) = resume_thread_id.map(str::trim).filter(|s| !s.is_empty()) {
        command.arg("resume").arg(tid);
    } else {
        command.arg("--cd").arg(cwd);
    }
    command.arg("--json");

    match access {
        None => {
            command.args([
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--ephemeral",
                "--disable",
                "shell_tool",
                "--disable",
                "unified_exec",
                "-c",
                "mcp_servers={}",
            ]);
        }
        Some(AccessMode::Ask) => {
            command.arg("--sandbox").arg("workspace-write");
        }
        Some(AccessMode::AutoApprove) => {
            command.arg("--full-auto");
        }
        Some(AccessMode::FullAccess) => {
            command.arg("--dangerously-bypass-approvals-and-sandbox");
        }
    }

    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        command.arg("--model").arg(model);
    }
    if access.is_some() {
        command.args(&config.args);
    }
    command.arg("-");

    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动 Codex CLI `{}`：{e}", config.command))?;
    let _guard = child.id().map(|pid| ProcessGroupGuard { pid });
    let mut stdin = child.stdin.take().ok_or("Codex CLI 缺少 stdin 管道")?;
    let stdout = child.stdout.take().ok_or("Codex CLI 缺少 stdout 管道")?;
    let stderr = child.stderr.take();

    let prompt_bytes = prompt.as_bytes().to_vec();
    tokio::spawn(async move {
        let _ = stdin.write_all(&prompt_bytes).await;
        let _ = stdin.shutdown().await;
    });

    let stderr_handle = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(stderr) = stderr {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while let Ok(n) = reader.read_line(&mut line).await {
                if n == 0 {
                    break;
                }
                if buf.len() < 8192 {
                    buf.push_str(&line);
                }
                line.clear();
            }
        }
        buf
    });

    let mut parser = CodexStreamParser::default();
    let mut reader = BufReader::new(stdout).lines();

    let read_loop = async {
        while let Some(line) = reader
            .next_line()
            .await
            .map_err(|e| format!("读取 Codex CLI 输出失败：{e}"))?
        {
            parser.handle_line(&line, events);
        }
        let status = child
            .wait()
            .await
            .map_err(|e| format!("等待 Codex CLI 退出失败：{e}"))?;
        Ok::<_, String>(status)
    };

    let status = match tokio::time::timeout(timeout_duration, read_loop).await {
        Ok(res) => res?,
        Err(_) => {
            let _ = child.kill().await;
            return Err("Codex CLI 执行超时，已取消".into());
        }
    };

    let stderr_text = stderr_handle.await.unwrap_or_default();
    if let Some(err) = parser.error.take() {
        return Err(format!("Codex 执行失败：{err}"));
    }
    if !status.success() && parser.blocks.is_empty() {
        let detail = stderr_text.trim();
        return Err(if detail.is_empty() {
            format!("Codex CLI 异常退出（{status}）")
        } else {
            format!("Codex CLI 异常退出（{status}）：{detail}")
        });
    }

    Ok(parser.finish(started, events))
}

#[derive(Default)]
struct CodexStreamParser {
    thread_id: Option<String>,
    blocks: Vec<ContentBlock>,
    tool_records: Vec<ToolRecord>,
    active_items: HashMap<String, (ToolCall, Instant)>,
    error: Option<String>,
    stats: GenerationStats,
}

impl CodexStreamParser {
    fn handle_line(&mut self, raw: &str, events: &async_channel::Sender<ToolEvent>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            return;
        };
        match value.get("type").and_then(Value::as_str) {
            Some("thread.started") => {
                if let Some(tid) = value.get("thread_id").and_then(Value::as_str)
                    && !tid.is_empty()
                {
                    self.thread_id = Some(tid.to_owned());
                }
            }
            Some("item.started") => {
                if let Some(item) = value.get("item")
                    && let Some(call) = codex_item_to_tool_call(item)
                {
                    self.active_items
                        .insert(call.id.clone(), (call.clone(), Instant::now()));
                    self.blocks.push(ContentBlock::ToolCall(call.clone()));
                    let _ = events.try_send(ToolEvent::Started(call));
                    let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                }
            }
            Some("item.updated") => {
                if let Some(item) = value.get("item")
                    && let Some(id) = item.get("id").and_then(Value::as_str)
                    && let Some(out) = item.get("aggregated_output").and_then(Value::as_str)
                {
                    let _ = events.try_send(ToolEvent::Output {
                        call_id: id.to_owned(),
                        output: out.to_owned(),
                    });
                }
            }
            Some("item.completed") => {
                if let Some(item) = value.get("item") {
                    match item.get("type").and_then(Value::as_str) {
                        Some("reasoning") => {
                            if let Some(text) = item
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                            {
                                self.blocks.push(ContentBlock::Thinking(text.to_owned()));
                                let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                            }
                        }
                        Some("agent_message") => {
                            if let Some(text) = item
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                            {
                                self.blocks.push(ContentBlock::Text(text.to_owned()));
                                let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                            }
                        }
                        _ => {
                            if let Some(call_fallback) = codex_item_to_tool_call(item) {
                                let (call, elapsed_ms) = self
                                    .active_items
                                    .remove(&call_fallback.id)
                                    .map(|(c, t)| (c, t.elapsed().as_millis() as u64))
                                    .unwrap_or((call_fallback, 0));
                                let (result, success) = codex_item_result(item);
                                let record = ToolRecord {
                                    call,
                                    result,
                                    success,
                                    elapsed_ms,
                                    live_output: None,
                                    nested_tools: Default::default(),
                                    subagent: None,
                                    change: None,
                                };
                                self.blocks.push(ContentBlock::ToolResult(record.clone()));
                                self.tool_records.push(record.clone());
                                let _ = events.try_send(ToolEvent::Completed(record));
                                let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                            }
                        }
                    }
                }
            }
            Some("turn.completed") => {
                if let Some(usage) = value.get("usage") {
                    self.stats.input_tokens = usage.get("input_tokens").and_then(Value::as_u64);
                    self.stats.output_tokens = usage.get("output_tokens").and_then(Value::as_u64);
                }
            }
            Some("turn.failed") => {
                let msg = value
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Codex 轮次执行失败");
                self.error = Some(msg.to_owned());
            }
            Some("error") => {
                if let Some(msg) = value.get("message").and_then(Value::as_str) {
                    self.error = Some(msg.to_owned());
                }
            }
            _ => {}
        }
    }

    fn finish(mut self, started: Instant, events: &async_channel::Sender<ToolEvent>) -> Completion {
        if !self.active_items.is_empty() {
            close_unfinished_tools(
                &mut self.blocks,
                &mut self.tool_records,
                "Codex CLI 已结束本轮响应",
            );
            let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
        }
        let text = self
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(t) if !t.trim().is_empty() => Some(t.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let reasoning = self
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Thinking(t) => Some(t.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        self.stats.elapsed_ms = started.elapsed().as_millis() as u64;
        Completion {
            steering_boundary: None,
            blocks: self.blocks,
            text,
            stats: self.stats,
            tool_calls: Vec::new(),
            argument_errors: HashMap::new(),
            tool_records: self.tool_records,
            raw_content: Value::Null,
            reasoning,
            external_session_id: self.thread_id,
            discovered_models: None,
        }
    }
}

fn codex_item_to_tool_call(item: &Value) -> Option<ToolCall> {
    let id = item
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("item")
        .to_owned();
    match item.get("type").and_then(Value::as_str) {
        Some("command_execution") => {
            let cmd = item.get("command").and_then(Value::as_str).unwrap_or("");
            Some(ToolCall {
                id,
                name: "run_command".into(),
                arguments: json!({"command": cmd}),
            })
        }
        Some("file_change") => {
            let changes = item.get("changes").cloned().unwrap_or_else(|| json!([]));
            let first_path = changes
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(ToolCall {
                id,
                name: "replace_in_file".into(),
                arguments: json!({"path": first_path, "changes": changes}),
            })
        }
        Some("mcp_tool_call") => {
            let tool = item
                .get("tool")
                .and_then(Value::as_str)
                .unwrap_or("mcp_tool");
            let server = item.get("server").and_then(Value::as_str).unwrap_or("");
            let name = if server.is_empty() {
                tool.to_owned()
            } else {
                format!("{server}:{tool}")
            };
            let arguments = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Some(ToolCall {
                id,
                name,
                arguments,
            })
        }
        _ => None,
    }
}

fn codex_item_result(item: &Value) -> (String, bool) {
    match item.get("type").and_then(Value::as_str) {
        Some("command_execution") => {
            let exit = item.get("exit_code").and_then(Value::as_i64);
            let output = item
                .get("aggregated_output")
                .and_then(Value::as_str)
                .unwrap_or("");
            let ok = item.get("status").and_then(Value::as_str) != Some("failed")
                && exit.is_none_or(|c| c == 0);
            let text = match exit {
                Some(code) => format!("exit: {code}\n{output}"),
                None => output.to_owned(),
            };
            (text, ok)
        }
        Some("file_change") => {
            let status = item.get("status").and_then(Value::as_str).unwrap_or("completed");
            let paths: Vec<&str> = item
                .get("changes")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| c.get("path").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            (format!("{status}: {}", paths.join(", ")), status != "failed")
        }
        Some("mcp_tool_call") => {
            let status = item.get("status").and_then(Value::as_str).unwrap_or("completed");
            let text = item
                .get("result")
                .or_else(|| item.get("error"))
                .map(|v| v.to_string())
                .unwrap_or_else(|| status.to_owned());
            (text, status != "failed")
        }
        _ => (String::new(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_jsonl_stream_and_thread_id() {
        let (tx, _rx) = async_channel::unbounded();
        let mut parser = CodexStreamParser::default();
        let lines = [
            r#"{"type":"thread.started","thread_id":"codex-thread-9"}"#,
            r#"{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"Checking tests"}}"#,
            r#"{"type":"item.started","item":{"id":"cmd1","type":"command_execution","command":"cargo test","status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"cmd1","type":"command_execution","command":"cargo test","aggregated_output":"ok","exit_code":0,"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"测试全部通过。"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":500,"output_tokens":80}}"#,
        ];
        for line in lines {
            parser.handle_line(line, &tx);
        }
        let completion = parser.finish(Instant::now(), &tx);
        assert_eq!(
            completion.external_session_id.as_deref(),
            Some("codex-thread-9")
        );
        assert_eq!(completion.text, "测试全部通过。");
        assert_eq!(completion.reasoning, "Checking tests");
        assert_eq!(completion.tool_records.len(), 1);
        assert!(completion.tool_records[0].success);
        assert_eq!(completion.stats.input_tokens, Some(500));
        assert_eq!(completion.stats.output_tokens, Some(80));
    }

    #[test]
    fn parses_codex_models_cache_and_config_default() {
        let cache = r#"{
            "models": [
                {"slug": "gpt-6-luna", "display_name": "GPT-6-Luna", "visibility": "list", "priority": 9, "supported_in_api": true},
                {"slug": "hidden-model", "display_name": "Hidden", "visibility": "hide", "priority": 0, "supported_in_api": true},
                {"slug": "no-api", "display_name": "No API", "visibility": "list", "priority": 1, "supported_in_api": false},
                {"slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra", "visibility": "list", "priority": 1, "supported_in_api": true}
            ]
        }"#;
        let models = parse_models_cache(cache);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gpt-6.3-astra");
        assert_eq!(models[0].name, "GPT-6.3-Astra");
        assert_eq!(models[1].id, "gpt-6-luna");

        let cfg = r#"
# comment
model = "gpt-6-luna" # inline comment
[profiles.fast]
model = "other"
"#;
        assert_eq!(
            parse_config_default_model(cfg).as_deref(),
            Some("gpt-6-luna")
        );
    }
}
