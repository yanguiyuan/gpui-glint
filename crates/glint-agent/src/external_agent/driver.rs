//! Unified external agent driver interface, dispatch, and structured in-session handoff.
use super::{ExternalAgentConfig, ExternalModelOption, ProbeInfo, Protocol};
use crate::{
    generation::Completion,
    model::{Message, Role},
    provider::Thinking,
    todo::{Item as TodoItem, Status as TodoStatus},
    tools::{AccessMode, ToolEvent},
};
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

const HANDOFF_BUDGET_BYTES: usize = 16_000;

/// Capability flags declared by each external agent driver so callers can branch
/// on capabilities instead of protocol names.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverCapabilities {
    pub persistent_process: bool,
    pub native_resume: bool,
    pub model_discovery: bool,
    pub interactive_approval: bool,
    pub structured_stream: bool,
}

impl Protocol {
    pub fn capabilities(self) -> DriverCapabilities {
        match self {
            Self::Acp => DriverCapabilities {
                persistent_process: true,
                native_resume: true,
                model_discovery: true,
                interactive_approval: true,
                structured_stream: true,
            },
            Self::ClaudeCli => DriverCapabilities {
                persistent_process: false,
                native_resume: true,
                model_discovery: true,
                interactive_approval: false,
                structured_stream: true,
            },
            Self::CodexCli => DriverCapabilities {
                persistent_process: false,
                native_resume: true,
                model_discovery: true,
                interactive_approval: false,
                structured_stream: true,
            },
        }
    }
}

/// Summary of a file edited earlier in the same session, carried across handoffs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffFileChange {
    pub path: String,
    pub edits: usize,
    pub added: usize,
    pub deleted: usize,
}

/// Structured handoff payload constructed with zero extra model calls whenever
/// a session switches agents/providers or starts a fresh external session.
#[derive(Clone, Default)]
pub struct HandoffContext {
    pub from_label: Option<String>,
    pub to_label: Option<String>,
    pub project: Option<PathBuf>,
    pub history: Vec<Message>,
    pub todos: Vec<TodoItem>,
    pub changed_files: Vec<HandoffFileChange>,
}

impl HandoffContext {
    pub fn from_session(
        history: Vec<Message>,
        todos: Vec<TodoItem>,
        project: Option<PathBuf>,
        from_label: Option<String>,
        to_label: Option<String>,
    ) -> Self {
        let changed_files = collect_changed_files(&history);
        Self {
            from_label,
            to_label,
            project,
            history,
            todos,
            changed_files,
        }
    }

    pub fn summary_counts(&self) -> (usize, usize, usize) {
        let turns = self
            .history
            .iter()
            .filter(|m| matches!(m.role, Role::User | Role::Agent) && !m.text.trim().is_empty())
            .count();
        let active_todos = self
            .todos
            .iter()
            .filter(|t| t.status != TodoStatus::Completed)
            .count();
        (turns, self.changed_files.len(), active_todos)
    }

    /// Builds a structured handoff prompt for an external agent that does not
    /// have native session history yet (or just received a handoff from another agent).
    pub fn build_external_prompt(&self, latest_prompt: &str) -> String {
        let entries: Vec<String> = self
            .history
            .iter()
            .filter_map(format_handoff_entry)
            .collect();
        let mut sections = Vec::new();

        if let (Some(from), Some(to)) = (&self.from_label, &self.to_label) {
            let mut header = format!("[会话接力上下文]\n来源代理：{from}\n当前接手：{to}");
            if let Some(project) = &self.project {
                header.push_str(&format!("\n项目目录：{}", project.display()));
            }
            sections.push(header);
        }

        if !self.todos.is_empty() {
            let mut lines = vec!["[当前任务清单]".to_owned()];
            for item in self.todos.iter().take(20) {
                let mark = match item.status {
                    TodoStatus::Completed => "[x]",
                    TodoStatus::InProgress => "[~]",
                    TodoStatus::Pending => "[ ]",
                };
                lines.push(format!("- {mark} {}", item.content.trim()));
            }
            sections.push(lines.join("\n"));
        }

        if !self.changed_files.is_empty() {
            let mut lines = vec!["[本会话已修改文件]".to_owned()];
            for change in self.changed_files.iter().take(25) {
                if change.added > 0 || change.deleted > 0 {
                    lines.push(format!(
                        "- {}（{} 次修改，+{} / -{}）",
                        change.path, change.edits, change.added, change.deleted
                    ));
                } else {
                    lines.push(format!("- {}（{} 次修改）", change.path, change.edits));
                }
            }
            sections.push(lines.join("\n"));
        }

        if !entries.is_empty() {
            let fixed_bytes: usize = sections.iter().map(|s| s.len() + 2).sum();
            let history_budget = HANDOFF_BUDGET_BYTES
                .saturating_sub(fixed_bytes)
                .max(4_000);
            let history_text = pack_entries(&entries, history_budget);
            sections.push(format!("[近期对话记录]\n{history_text}"));
        }

        if sections.is_empty() {
            return latest_prompt.to_owned();
        }

        format!(
            "以下是本会话此前的结构化上下文（用于无缝接力，请先核对文件现状再继续）：\n\n{}\n\n[最新用户请求]\n{latest_prompt}",
            sections.join("\n\n")
        )
    }

    /// Builds a concise system handoff note when handing off back into a built-in
    /// model (whose message array already contains the conversation history).
    pub fn build_builtin_system_note(&self) -> Option<String> {
        let from = self.from_label.as_deref()?;
        let to = self.to_label.as_deref().unwrap_or("当前内置模型");
        let mut parts = vec![format!(
            "会话内接力提示：本会话刚刚从「{from}」切换至「{to}」。以上历史消息记录了先前代理的对话与执行结果；在继续修改文件或执行命令前，请先核对当前工作区文件状态，避免重复已完成的操作。"
        )];
        if !self.changed_files.is_empty() {
            let files: Vec<String> = self
                .changed_files
                .iter()
                .take(15)
                .map(|f| f.path.clone())
                .collect();
            parts.push(format!("此前涉及修改的文件：{}", files.join("、")));
        }
        let pending_todos: Vec<&str> = self
            .todos
            .iter()
            .filter(|t| t.status != TodoStatus::Completed)
            .take(10)
            .map(|t| t.content.as_str())
            .collect();
        if !pending_todos.is_empty() {
            parts.push(format!("未完成任务清单：{}", pending_todos.join("；")));
        }
        Some(parts.join("\n"))
    }
}

fn collect_changed_files(history: &[Message]) -> Vec<HandoffFileChange> {
    let mut map: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for message in history {
        for record in &message.tools {
            if let Some(change) = &record.change {
                let path = change.path.display().to_string();
                let entry = map.entry(path).or_default();
                entry.0 += 1;
                entry.1 += change.added;
                entry.2 += change.removed;
            } else if record.success
                && matches!(
                    record.call.name.as_str(),
                    "write_file" | "replace_in_file" | "Edit" | "Write" | "MultiEdit"
                )
                && let Some(path) = record.call.arguments["path"]
                    .as_str()
                    .or_else(|| record.call.arguments["file_path"].as_str())
                    .or_else(|| record.call.arguments["file"].as_str())
                    .filter(|s| !s.trim().is_empty())
            {
                let entry = map.entry(path.to_owned()).or_default();
                entry.0 += 1;
            }
        }
    }
    map.into_iter()
        .map(|(path, (edits, added, deleted))| HandoffFileChange {
            path,
            edits,
            added,
            deleted,
        })
        .collect()
}

fn format_handoff_entry(message: &Message) -> Option<String> {
    let role_tag = match message.role {
        Role::User => "用户",
        Role::Agent => "助手",
        Role::Notice => return None,
    };
    let text = message.text.trim();
    let mut parts = Vec::new();
    if !text.is_empty() {
        parts.push(text.to_owned());
    }
    if message.role == Role::Agent && !message.tools.is_empty() {
        let tool_names: Vec<String> = message
            .tools
            .iter()
            .take(8)
            .map(|record| {
                let status = if record.success { "成功" } else { "失败" };
                format!("{}({status})", record.call.name)
            })
            .collect();
        let more = if message.tools.len() > 8 {
            format!(" 等共 {} 项", message.tools.len())
        } else {
            String::new()
        };
        parts.push(format!("[工具调用: {}{more}]", tool_names.join(", ")));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("[{role_tag}]\n{}", parts.join("\n")))
    }
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn pack_entries(entries: &[String], budget: usize) -> String {
    let total_bytes: usize = entries.iter().map(|e| e.len() + 2).sum();
    if total_bytes <= budget {
        return entries.join("\n\n");
    }
    if entries.len() == 1 {
        let clipped = truncate_utf8_bytes(&entries[0], budget);
        return format!("{clipped}…");
    }
    let marker = "...（早期对话已省略）...";
    let first = truncate_utf8_bytes(&entries[0], budget / 3);
    let reserved = first.len() + marker.len() + 4;
    let mut remaining = budget.saturating_sub(reserved);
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
        first.to_owned()
    } else {
        format!("{first}\n\n{marker}\n\n{}", tail.join("\n\n"))
    }
}

pub struct SessionTurnParams {
    pub glint_session_id: Uuid,
    pub agent_id: String,
    pub config: ExternalAgentConfig,
    pub prompt: String,
    pub handoff: HandoffContext,
    pub prev_external_session_id: Option<String>,
    pub model: Option<String>,
    pub thinking: Thinking,
    pub cwd: PathBuf,
    pub access: Arc<Mutex<AccessMode>>,
    pub events: async_channel::Sender<ToolEvent>,
    pub timeout_duration: Duration,
}

pub struct TaskParams {
    pub agent_id: String,
    pub config: ExternalAgentConfig,
    pub task: String,
    pub model: Option<String>,
    pub cwd: PathBuf,
    pub access: Arc<Mutex<AccessMode>>,
    pub events: async_channel::Sender<ToolEvent>,
    pub timeout: Duration,
}

pub type DriverFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Unified trait implemented by each external agent backend (ACP, Claude Code CLI, Codex CLI).
#[allow(dead_code)]
pub trait AgentDriver: Send + Sync {
    fn protocol(&self) -> Protocol;

    fn capabilities(&self) -> DriverCapabilities {
        self.protocol().capabilities()
    }

    fn probe<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, ProbeInfo>;

    fn discover_models<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, (ProbeInfo, Vec<ExternalModelOption>, Option<String>)>;

    fn run_session_turn<'a>(&'a self, params: SessionTurnParams) -> DriverFuture<'a, Completion>;

    fn run_task<'a>(&'a self, params: TaskParams) -> DriverFuture<'a, Completion>;

    fn evict_session(&self, _session_id: Uuid) {}
    fn evict_agent(&self, _agent_id: &str) {}
    fn evict_all(&self) {}
}

struct AcpDriver;

impl AgentDriver for AcpDriver {
    fn protocol(&self) -> Protocol {
        Protocol::Acp
    }

    fn probe<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, ProbeInfo> {
        Box::pin(super::acp::probe(config, cwd))
    }

    fn discover_models<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, (ProbeInfo, Vec<ExternalModelOption>, Option<String>)> {
        Box::pin(super::acp::discover_models(config, cwd))
    }

    fn run_session_turn<'a>(&'a self, params: SessionTurnParams) -> DriverFuture<'a, Completion> {
        Box::pin(async move {
            let handoff_prompt = params.handoff.build_external_prompt(&params.prompt);
            super::acp::run_session_turn_with_handoff(
                params.glint_session_id,
                &params.agent_id,
                params.config,
                &params.prompt,
                Some(handoff_prompt),
                params.handoff.history,
                params.prev_external_session_id,
                params.model,
                params.thinking,
                params.cwd,
                params.access,
                params.events,
                params.timeout_duration,
            )
            .await
        })
    }

    fn run_task<'a>(&'a self, params: TaskParams) -> DriverFuture<'a, Completion> {
        Box::pin(async move {
            super::acp::run_task(
                &params.agent_id,
                &params.config,
                &params.task,
                &params.cwd,
                params.access,
                params.events,
                params.timeout,
            )
            .await
        })
    }

    fn evict_session(&self, session_id: Uuid) {
        super::acp::evict_session(session_id);
    }

    fn evict_agent(&self, agent_id: &str) {
        super::acp::evict_agent(agent_id);
    }

    fn evict_all(&self) {
        // ACP pool evicts per session/agent; no global evict_all needed.
    }
}

struct ClaudeCliDriver;

impl AgentDriver for ClaudeCliDriver {
    fn protocol(&self) -> Protocol {
        Protocol::ClaudeCli
    }

    fn probe<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, ProbeInfo> {
        Box::pin(super::claude_cli::probe(config, cwd))
    }

    fn discover_models<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, (ProbeInfo, Vec<ExternalModelOption>, Option<String>)> {
        Box::pin(super::claude_cli::discover_models(config, cwd))
    }

    fn run_session_turn<'a>(&'a self, params: SessionTurnParams) -> DriverFuture<'a, Completion> {
        Box::pin(super::claude_cli::run_session_turn(params))
    }

    fn run_task<'a>(&'a self, params: TaskParams) -> DriverFuture<'a, Completion> {
        Box::pin(super::claude_cli::run_task(params))
    }
}

struct CodexCliDriver;

impl AgentDriver for CodexCliDriver {
    fn protocol(&self) -> Protocol {
        Protocol::CodexCli
    }

    fn probe<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, ProbeInfo> {
        Box::pin(super::codex_cli::probe(config, cwd))
    }

    fn discover_models<'a>(
        &'a self,
        config: &'a ExternalAgentConfig,
        cwd: Option<&'a Path>,
    ) -> DriverFuture<'a, (ProbeInfo, Vec<ExternalModelOption>, Option<String>)> {
        Box::pin(super::codex_cli::discover_models(config, cwd))
    }

    fn run_session_turn<'a>(&'a self, params: SessionTurnParams) -> DriverFuture<'a, Completion> {
        Box::pin(super::codex_cli::run_session_turn(params))
    }

    fn run_task<'a>(&'a self, params: TaskParams) -> DriverFuture<'a, Completion> {
        Box::pin(super::codex_cli::run_task(params))
    }
}

static ACP_DRIVER: AcpDriver = AcpDriver;
static CLAUDE_CLI_DRIVER: ClaudeCliDriver = ClaudeCliDriver;
static CODEX_CLI_DRIVER: CodexCliDriver = CodexCliDriver;

pub fn for_protocol(protocol: Protocol) -> &'static dyn AgentDriver {
    match protocol {
        Protocol::Acp => &ACP_DRIVER,
        Protocol::ClaudeCli => &CLAUDE_CLI_DRIVER,
        Protocol::CodexCli => &CODEX_CLI_DRIVER,
    }
}

pub async fn probe(config: &ExternalAgentConfig, cwd: Option<&Path>) -> Result<ProbeInfo, String> {
    for_protocol(config.protocol).probe(config, cwd).await
}

pub async fn discover_models(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<(ProbeInfo, Vec<ExternalModelOption>, Option<String>), String> {
    for_protocol(config.protocol)
        .discover_models(config, cwd)
        .await
}

pub async fn run_session_turn(params: SessionTurnParams) -> Result<Completion, String> {
    for_protocol(params.config.protocol)
        .run_session_turn(params)
        .await
}

pub(crate) async fn generate_text(
    agent: String,
    config: ExternalAgentConfig,
    model: Option<String>,
    prompt: String,
) -> Result<String, String> {
    let dir = tempfile::tempdir().map_err(|err| format!("创建文本生成临时目录失败：{err}"))?;
    let timeout = Duration::from_secs(config.timeout_seconds.clamp(1, 90));
    let (events, _) = async_channel::bounded(1);
    let cwd = dir.path();
    let model = model.as_deref();
    let completion = tokio::time::timeout(timeout, async {
        match config.protocol {
            Protocol::Acp => {
                super::acp::translate(&agent, config, model, &prompt, cwd, timeout).await
            }
            Protocol::CodexCli => {
                super::codex_cli::run_cli(
                    &config, &prompt, None, model, cwd, None, &events, timeout,
                )
                .await
            }
            Protocol::ClaudeCli => {
                super::claude_cli::run_cli(
                    &config, &prompt, None, model, cwd, None, &events, timeout,
                )
                .await
            }
        }
    })
    .await
    .map_err(|_| "外部模型生成超时")??;
    if !completion.tool_records.is_empty() || !completion.tool_calls.is_empty() {
        return Err("纯文本生成不允许调用工具".into());
    }
    Ok(completion.text)
}

pub async fn run_task(params: TaskParams) -> Result<Completion, String> {
    for_protocol(params.config.protocol).run_task(params).await
}

pub fn evict_session(session_id: Uuid) {
    ACP_DRIVER.evict_session(session_id);
    CLAUDE_CLI_DRIVER.evict_session(session_id);
    CODEX_CLI_DRIVER.evict_session(session_id);
}

pub fn evict_agent(agent_id: &str) {
    ACP_DRIVER.evict_agent(agent_id);
    CLAUDE_CLI_DRIVER.evict_agent(agent_id);
    CODEX_CLI_DRIVER.evict_agent(agent_id);
}

#[allow(dead_code)]
pub fn evict_all() {
    ACP_DRIVER.evict_all();
    CLAUDE_CLI_DRIVER.evict_all();
    CODEX_CLI_DRIVER.evict_all();
}

/// Ensures spawned external agent process trees are terminated if the future is dropped.
pub(super) struct ProcessGroupGuard {
    pub pid: u32,
}

impl ProcessGroupGuard {
    pub fn terminate(&self) {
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

pub(super) fn configure_cli_command(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> tokio::process::Command {
    let resolved = crate::executable::resolve(
        &config.command,
        cwd.unwrap_or_else(|| Path::new(".")),
    );
    let mut command = crate::child_process::async_command(&resolved);
    let mut path_dirs = Vec::new();
    if let Some(rg) = crate::executable::bundled_rg()
        && let Some(parent) = rg.parent()
    {
        path_dirs.push(parent.to_owned());
    }
    path_dirs.extend(crate::user_path::effective().iter().cloned());
    if !path_dirs.is_empty()
        && let Ok(joined) = std::env::join_paths(path_dirs)
    {
        command.env("PATH", joined);
    }
    command.envs(&config.env);
    if let Some(dir) = cwd.filter(|p| !crate::ssh_project::is_remote(p) && p.is_dir()) {
        command.current_dir(dir);
    }
    #[cfg(unix)]
    command.process_group(0);
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Message,
        tools::{ToolCall, ToolRecord},
    };
    use chrono::Local;
    use serde_json::json;

    #[test]
    fn structured_handoff_includes_todos_changed_files_and_recent_history() {
        let mut agent_msg = Message {
            checkpoint: false,
            steered: false,
            compacted_at: None,
            display: None,
            quick_replies: Vec::new(),
            thinking_ms: Default::default(),
            blocks: Vec::new(),
            tools: vec![ToolRecord {
                call: ToolCall {
                    id: "c1".into(),
                    name: "replace_in_file".into(),
                    arguments: json!({"path": "src/lib.rs"}),
                },
                result: "ok".into(),
                success: true,
                elapsed_ms: 10,
                live_output: None,
                nested_tools: Default::default(),
                subagent: None,
                change: None,
            }],
            stats: None,
            images: Vec::new(),
            memory_recall: None,
            role: Role::Agent,
            text: "已修改 src/lib.rs 的解析逻辑。".into(),
            time: Local::now(),
        };
        agent_msg.tools[0].success = true;
        let user_msg = Message {
            checkpoint: false,
            steered: false,
            compacted_at: None,
            display: None,
            quick_replies: Vec::new(),
            thinking_ms: Default::default(),
            blocks: Vec::new(),
            tools: Vec::new(),
            stats: None,
            images: Vec::new(),
            memory_recall: None,
            role: Role::User,
            text: "重构解析器并补单测".into(),
            time: Local::now(),
        };
        let handoff = HandoffContext::from_session(
            vec![user_msg, agent_msg],
            vec![
                TodoItem {
                    content: "更新解析器".into(),
                    status: TodoStatus::Completed,
                },
                TodoItem {
                    content: "补充单元测试".into(),
                    status: TodoStatus::InProgress,
                },
            ],
            Some(PathBuf::from("/tmp/demo")),
            Some("DeepSeek (deepseek-chat)".into()),
            Some("外部代理 claude-code".into()),
        );
        let prompt = handoff.build_external_prompt("继续完成单元测试");
        assert!(prompt.contains("来源代理：DeepSeek (deepseek-chat)"));
        assert!(prompt.contains("当前接手：外部代理 claude-code"));
        assert!(prompt.contains("[~] 补充单元测试"));
        assert!(prompt.contains("src/lib.rs（1 次修改）"));
        assert!(prompt.contains("重构解析器并补单测"));
        assert!(prompt.contains("继续完成单元测试"));

        let builtin_note = handoff.build_builtin_system_note().unwrap();
        assert!(builtin_note.contains("src/lib.rs"));
        assert!(builtin_note.contains("补充单元测试"));
    }
}
