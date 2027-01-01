//! Native Claude Code CLI driver (`claude -p --output-format stream-json --verbose`).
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
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn probe(config: &ExternalAgentConfig, cwd: Option<&Path>) -> Result<ProbeInfo, String> {
    let mut command = configure_cli_command(config, cwd);
    command.arg("--version");
    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .map_err(|_| "Claude Code CLI 探测超时".to_owned())?
        .map_err(|e| format!("无法启动 Claude Code CLI `{}`：{e}", config.command))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(format!("Claude Code CLI 返回错误：{stderr}"));
    }
    let version_line = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok(ProbeInfo {
        protocol_version: 1,
        agent_name: Some("Claude Code CLI".into()),
        agent_version: (!version_line.is_empty()).then_some(version_line),
        capabilities: vec![
            "native_resume".into(),
            "stream_json".into(),
            "permission_modes".into(),
        ],
        auth_methods: vec!["claude-login".into()],
    })
}

pub async fn discover_models(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<(ProbeInfo, Vec<ExternalModelOption>, Option<String>), String> {
    let info = probe(config, cwd).await.unwrap_or(ProbeInfo {
        protocol_version: 1,
        agent_name: Some("Claude Code CLI".into()),
        agent_version: None,
        capabilities: vec!["native_resume".into(), "stream_json".into()],
        auth_methods: vec!["claude-login".into()],
    });
    if !config.models.is_empty() {
        return Ok((info, config.models.clone(), config.default_model.clone()));
    }
    let presets = vec![
        ExternalModelOption {
            id: "sonnet".into(),
            name: "Claude Sonnet (默认)".into(),
        },
        ExternalModelOption {
            id: "opus".into(),
            name: "Claude Opus".into(),
        },
        ExternalModelOption {
            id: "haiku".into(),
            name: "Claude Haiku".into(),
        },
    ];
    Ok((info, presets, Some("sonnet".into())))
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
    resume_session_id: Option<&str>,
    model: Option<&str>,
    cwd: &Path,
    access: Option<AccessMode>,
    events: &async_channel::Sender<ToolEvent>,
    timeout_duration: Duration,
) -> Result<Completion, String> {
    let started = Instant::now();
    let mut command = configure_cli_command(config, Some(cwd));
    command
        .arg("-p")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--verbose");

    match access {
        None => {
            command.args([
                "--tools",
                "",
                "--strict-mcp-config",
                "--no-session-persistence",
            ]);
        }
        Some(AccessMode::Ask) => {
            command.arg("--permission-mode").arg("default");
        }
        Some(AccessMode::AutoApprove) => {
            command.arg("--permission-mode").arg("acceptEdits");
        }
        Some(AccessMode::FullAccess) => {
            command.arg("--permission-mode").arg("bypassPermissions");
        }
    }

    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        command.arg("--model").arg(model);
    }
    if let Some(sid) = resume_session_id.map(str::trim).filter(|s| !s.is_empty()) {
        command.arg("--resume").arg(sid);
    }
    if access.is_some() {
        command.args(&config.args);
    }

    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动 Claude Code CLI `{}`：{e}", config.command))?;
    let _guard = child.id().map(|pid| ProcessGroupGuard { pid });
    let mut stdin = child.stdin.take().ok_or("Claude Code CLI 缺少 stdin 管道")?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Claude Code CLI 缺少 stdout 管道")?;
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

    let mut parser = ClaudeStreamParser::default();
    let mut reader = BufReader::new(stdout).lines();

    let read_loop = async {
        while let Some(line) = reader
            .next_line()
            .await
            .map_err(|e| format!("读取 Claude Code 输出失败：{e}"))?
        {
            parser.handle_line(&line, events);
        }
        let status = child
            .wait()
            .await
            .map_err(|e| format!("等待 Claude Code 退出失败：{e}"))?;
        Ok::<_, String>(status)
    };

    let status = match tokio::time::timeout(timeout_duration, read_loop).await {
        Ok(res) => res?,
        Err(_) => {
            let _ = child.kill().await;
            return Err("Claude Code CLI 执行超时，已取消".into());
        }
    };

    let stderr_text = stderr_handle.await.unwrap_or_default();
    if let Some(err) = parser.error.take() {
        return Err(format!("Claude Code 执行失败：{err}"));
    }
    if !status.success() && parser.blocks.is_empty() && parser.final_result_text.is_none() {
        let detail = stderr_text.trim();
        return Err(if detail.is_empty() {
            format!("Claude Code CLI 异常退出（{status}）")
        } else {
            format!("Claude Code CLI 异常退出（{status}）：{detail}")
        });
    }

    Ok(parser.finish(started, events))
}

#[derive(Default)]
struct ClaudeStreamParser {
    session_id: Option<String>,
    blocks: Vec<ContentBlock>,
    tool_records: Vec<ToolRecord>,
    active_tools: HashMap<String, (ToolCall, Instant)>,
    final_result_text: Option<String>,
    error: Option<String>,
    stats: GenerationStats,
}

impl ClaudeStreamParser {
    fn handle_line(&mut self, raw: &str, events: &async_channel::Sender<ToolEvent>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            return;
        };
        if let Some(sid) = value.get("session_id").and_then(Value::as_str)
            && !sid.is_empty()
        {
            self.session_id = Some(sid.to_owned());
        }
        match value.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                if let Some(content) = value
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_array)
                {
                    let mut changed = false;
                    for item in content {
                        match item.get("type").and_then(Value::as_str) {
                            Some("thinking") => {
                                if let Some(text) = item
                                    .get("thinking")
                                    .and_then(Value::as_str)
                                    .filter(|t| !t.is_empty())
                                {
                                    self.blocks.push(ContentBlock::Thinking(text.to_owned()));
                                    changed = true;
                                }
                            }
                            Some("text") => {
                                if let Some(text) = item
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .filter(|t| !t.is_empty())
                                {
                                    self.blocks.push(ContentBlock::Text(text.to_owned()));
                                    changed = true;
                                }
                            }
                            Some("tool_use") => {
                                let id = item
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool")
                                    .to_owned();
                                let name = item
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool")
                                    .to_owned();
                                let arguments =
                                    item.get("input").cloned().unwrap_or_else(|| json!({}));
                                let call = ToolCall {
                                    id: id.clone(),
                                    name,
                                    arguments,
                                };
                                self.active_tools.insert(id, (call.clone(), Instant::now()));
                                self.blocks.push(ContentBlock::ToolCall(call.clone()));
                                let _ = events.try_send(ToolEvent::Started(call));
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                    if changed {
                        let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                    }
                }
            }
            Some("user") => {
                if let Some(content) = value
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_array)
                {
                    let mut changed = false;
                    for item in content {
                        if item.get("type").and_then(Value::as_str) == Some("tool_result") {
                            let id = item
                                .get("tool_use_id")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let is_error = item
                                .get("is_error")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let result_text = extract_tool_result_text(item.get("content"));
                            let (call, elapsed_ms) = self
                                .active_tools
                                .remove(id)
                                .map(|(c, started)| (c, started.elapsed().as_millis() as u64))
                                .unwrap_or_else(|| {
                                    (
                                        ToolCall {
                                            id: id.to_owned(),
                                            name: "tool".into(),
                                            arguments: json!({}),
                                        },
                                        0,
                                    )
                                });
                            let record = ToolRecord {
                                call,
                                result: result_text,
                                success: !is_error,
                                elapsed_ms,
                                live_output: None,
                                nested_tools: Default::default(),
                                subagent: None,
                                change: None,
                            };
                            self.blocks.push(ContentBlock::ToolResult(record.clone()));
                            self.tool_records.push(record.clone());
                            let _ = events.try_send(ToolEvent::Completed(record));
                            changed = true;
                        }
                    }
                    if changed {
                        let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
                    }
                }
            }
            Some("result") => {
                let is_error = value
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || value.get("subtype").and_then(Value::as_str) == Some("error");
                if let Some(text) = value.get("result").and_then(Value::as_str) {
                    if is_error {
                        self.error = Some(text.to_owned());
                    } else if !text.trim().is_empty() {
                        self.final_result_text = Some(text.to_owned());
                    }
                }
                if let Some(usage) = value.get("usage") {
                    self.stats.input_tokens = usage.get("input_tokens").and_then(Value::as_u64);
                    self.stats.output_tokens = usage.get("output_tokens").and_then(Value::as_u64);
                }
            }
            _ => {}
        }
    }

    fn finish(mut self, started: Instant, events: &async_channel::Sender<ToolEvent>) -> Completion {
        if !self.active_tools.is_empty() {
            close_unfinished_tools(
                &mut self.blocks,
                &mut self.tool_records,
                "Claude Code 已结束本轮响应",
            );
            let _ = events.try_send(ToolEvent::Transcript(self.blocks.clone()));
        }
        let mut text = self
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(t) if !t.trim().is_empty() => Some(t.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        if text.trim().is_empty()
            && let Some(final_text) = self.final_result_text.take()
        {
            self.blocks.push(ContentBlock::Text(final_text.clone()));
            text = final_text;
        }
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
            external_session_id: self.session_id,
            discovered_models: None,
        }
    }
}

fn extract_tool_result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| item.as_str().map(str::to_owned))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_stream_json_events_and_session_id() {
        let (tx, rx) = async_channel::unbounded();
        let mut parser = ClaudeStreamParser::default();
        let lines = [
            r#"{"type":"system","subtype":"init","session_id":"claude-sid-1"}"#,
            r#"{"type":"assistant","session_id":"claude-sid-1","message":{"content":[{"type":"thinking","thinking":"Inspecting file"},{"type":"tool_use","id":"tu_1","name":"Read","input":{"file_path":"src/main.rs"}}]}}"#,
            r#"{"type":"user","session_id":"claude-sid-1","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","content":"fn main() {}"}]}}"#,
            r#"{"type":"assistant","session_id":"claude-sid-1","message":{"content":[{"type":"text","text":"完成检查。"}]}}"#,
            r#"{"type":"result","subtype":"success","session_id":"claude-sid-1","result":"完成检查。","usage":{"input_tokens":120,"output_tokens":45}}"#,
        ];
        for line in lines {
            parser.handle_line(line, &tx);
        }
        let completion = parser.finish(Instant::now(), &tx);
        assert_eq!(
            completion.external_session_id.as_deref(),
            Some("claude-sid-1")
        );
        assert_eq!(completion.text, "完成检查。");
        assert_eq!(completion.reasoning, "Inspecting file");
        assert_eq!(completion.tool_records.len(), 1);
        assert!(completion.tool_records[0].success);
        assert_eq!(completion.stats.input_tokens, Some(120));
        assert_eq!(completion.stats.output_tokens, Some(45));
        assert!(rx.try_recv().is_ok());
    }
}
