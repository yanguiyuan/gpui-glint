mod definitions;
mod execute;
#[cfg(test)]
mod tests;

pub use definitions::definitions;
pub use execute::execute;
#[cfg(test)]
use execute::command;
pub(crate) use execute::resolve_file;

use crate::schedules::{Repeat, Schedule, ScheduleStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(test)]
use std::time::Duration;
use std::{
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested_tools: Arc<Vec<ToolRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<crate::edits::Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<crate::subagent::Trace>,
    pub call: ToolCall,
    pub result: String,
    pub success: bool,
    pub elapsed_ms: u64,
    #[serde(skip)]
    pub live_output: Option<String>,
}

pub enum ToolEvent {
    BatchProgress {
        call_id: String,
        tools: Vec<ToolRecord>,
    },
    SteeringFailed(String),
    SteeringApplied(Vec<crate::generation::ContentBlock>),
    TodoUpdated(Vec<crate::todo::Item>),
    SubagentUpdated,
    ApprovalResolved,
    Question(crate::ask_question::Request),
    QuestionResolved(Uuid),
    ContextUsage {
        provider_id: Uuid,
        model: String,
        used_tokens: Option<u64>,
        capacity_tokens: Option<u64>,
    },
    RetryStatus(Option<String>),
    Transcript(Vec<crate::generation::ContentBlock>),
    TranscriptAppend {
        index: usize,
        suffix: String,
    },
    Started(ToolCall),
    Output {
        call_id: String,
        output: String,
    },
    Approval {
        agent_id: Option<Uuid>,
        call: ToolCall,
        respond: tokio::sync::oneshot::Sender<bool>,
    },
    Completed(ToolRecord),
}

/// Controls confirmation prompts independently from the file access boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    #[default]
    Ask,
    AutoApprove,
    FullAccess,
}

impl AccessMode {
    pub fn value(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoApprove => "auto",
            Self::FullAccess => "full",
        }
    }

    pub fn from_value(value: &str) -> Self {
        match value {
            "auto" => Self::AutoApprove,
            "full" => Self::FullAccess,
            _ => Self::Ask,
        }
    }
}

#[derive(Clone)]
pub struct ToolContext {
    pub agentspace: Option<crate::agentspace::Space>,
    pub steering: Option<async_channel::Receiver<crate::provider::Steering>>,
    pub todos: crate::todo::Store,
    pub subagents: crate::subagent::Registry,
    pub delegation: crate::subagent::Delegation,
    pub registry: crate::tool_registry::ToolRegistry,
    pub skills: Arc<crate::skills::Catalog>,
    pub memory: crate::memory::Repository,
    pub access: Arc<Mutex<AccessMode>>,
    pub root: Option<PathBuf>,
    pub schedules: Arc<Mutex<ScheduleStore>>,
    pub provider_id: Uuid,
    pub model: String,
    pub events: async_channel::Sender<ToolEvent>,
    /// One result, scoped to this request. Poll only at model/tool boundaries.
    pub recall: Option<async_channel::Receiver<crate::memory::Recall>>,
    /// Captured at request start; independent of the conversation visible in the UI.
    pub session_id: Option<Uuid>,
    pub changes: Arc<Mutex<Vec<crate::session_changes::LiveChange>>>,
    pub trajectory: Arc<Mutex<Vec<crate::session_trajectory::LiveToolRecord>>>,
    /// Nesting level for live trajectory entries (code_mode/subagent children > 0).
    pub trajectory_depth: u32,
}

impl ToolContext {
    pub fn take_steering(&self) -> Vec<crate::provider::Steering> {
        let mut messages = Vec::new();
        if let Some(receiver) = &self.steering {
            while let Ok(message) = receiver.try_recv() {
                messages.push(message);
            }
        }
        messages
    }
    pub fn has_pending_steering(&self) -> bool {
        self.steering
            .as_ref()
            .is_some_and(|receiver| !receiver.is_empty())
    }
    pub fn definitions(&self, anthropic: bool) -> Value {
        if self.memory.channel_group_member {
            return serde_json::json!([]);
        }
        let mut definitions = self.registry.definitions(anthropic);
        if !matches!(self.delegation, crate::subagent::Delegation::Root(_)) {
            definitions.as_array_mut().unwrap().retain(|tool| {
                let name = if anthropic {
                    &tool["name"]
                } else {
                    &tool["function"]["name"]
                };
                name != "subagent" && name != "external_agent_list"
            });
        }
        definitions
    }

    pub fn take_recalled_context(&self) -> Option<String> {
        self.recall.as_ref()?.try_recv().ok()?.context()
    }
}

fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str, String> {
    value[name]
        .as_str()
        .ok_or_else(|| format!("缺少参数 {name}"))
}

fn safe_path(root: &Path, requested: &str, writing: bool) -> Result<PathBuf, String> {
    let requested = Path::new(requested);
    if requested.components().any(|part| {
        matches!(part, Component::ParentDir)
            || (!requested.is_absolute()
                && matches!(part, Component::Prefix(_) | Component::RootDir))
    }) {
        return Err("路径必须位于项目目录内".into());
    }
    let root = root.canonicalize().map_err(|_| "项目目录不可用")?;
    let path = root.join(requested);
    let existing = if path.exists() {
        path.clone()
    } else if writing {
        path.parent().ok_or("文件路径无效")?.to_path_buf()
    } else {
        return Err("文件不存在".into());
    };
    let resolved = existing
        .canonicalize()
        .map_err(|_| "目录不存在，请先选择已有目录")?;
    if !resolved.starts_with(&root) {
        return Err("路径必须位于项目目录内（包括符号链接的实际目标）".into());
    }
    Ok(path)
}

pub(crate) fn needs_approval(call: &ToolCall) -> bool {
    // Enabling a channel authorizes notifications to that partner's enrolled owner.
    // channel_send enforces that scope and cannot accept arbitrary recipients.

    if call.name.starts_with("mcp_") && call.name != "mcp_config_read" {
        return true;
    }
    if matches!(
        call.name.as_str(),
        "memory_save"
            | "memory_delete"
            | "write_file"
            | "replace_in_file"
            | "run_command"
            | "command_stop"
            | "schedule_create"
            | "schedule_update"
            | "schedule_delete"
            | "workflow_create"
            | "workflow_run"
            | "workflow_resume"
            | "wps_chat_tags_create"
            | "wps_chat_tags_delete"
            | "wps_chat_tags_apply"
            | "wps_chat_tags_remove"
    ) {
        return true;
    }
    matches!(call.name.as_str(), "read_file" | "skill_read")
        && call.arguments["path"].as_str().is_some_and(|path| {
            path.split('/')
                .any(|part| part.starts_with(".env") || part.ends_with(".pem") || part == "id_rsa")
        })
}

/// Keep structurally valid call IDs even when model-generated argument JSON is
/// malformed, so the provider can return a matching error instead of aborting.
#[derive(Default)]
pub struct DecodedCalls {
    pub calls: Vec<ToolCall>,
    pub errors: std::collections::HashMap<String, String>,
}
pub fn argument_json_error(error: &serde_json::Error) -> String {
    format!(
        "未执行：工具参数不是有效的 JSON 对象（第 {} 行，第 {} 列，{}）。请重新生成完整 JSON；字符串中的换行、引号和反斜杠需正确转义。不要重做此前已成功的工具操作。",
        error.line(),
        error.column(),
        if error.is_eof() {
            "内容不完整"
        } else {
            "语法错误"
        }
    )
}
pub fn decode_calls(message: &Value, anthropic: bool) -> Result<DecodedCalls, String> {
    let entries: Vec<_> = if anthropic {
        message
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "tool_use")
            .collect()
    } else {
        message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .collect()
    };
    let mut decoded = DecodedCalls::default();
    for item in entries {
        let id = text(item, "id")?.to_owned();
        let name = if anthropic {
            text(item, "name")?
        } else {
            text(&item["function"], "name")?
        }
        .to_owned();
        if id.is_empty() || name.is_empty() {
            return Err("Provider 工具调用缺少 ID 或名称".into());
        }
        let input = if anthropic {
            &item["input"]
        } else {
            &item["function"]["arguments"]
        };
        let parsed = match input {
            Value::String(raw) if raw.trim().is_empty() => Ok(json!({})),
            Value::String(raw) => serde_json::from_str::<Value>(raw).map_err(|error| argument_json_error(&error)),
            Value::Null => Err(
                "未执行：工具参数缺失，必须提供完整 JSON 对象。请重新生成此调用，不要重做已成功的操作。".into()
            ),
            value => Ok(value.clone()),
        };
        let arguments = match parsed {
            Ok(value) if value.is_object() => value,
            Ok(_) => {
                decoded.errors.insert(
                    id.clone(),
                    "未执行：工具参数必须是 JSON 对象，不能是数组、字符串或 null。请重新生成此调用。".into(),
                );
                json!({})
            }
            Err(error) => {
                decoded.errors.insert(id.clone(), error);
                json!({})
            }
        };
        decoded.calls.push(ToolCall {
            id,
            name,
            arguments,
        });
    }
    Ok(decoded)
}

/// A rejected invocation is still a tool result, but never starts approval or execution.
pub fn rejected(call: ToolCall, result: String) -> ToolRecord {
    ToolRecord {
        call,
        result,
        success: false,
        elapsed_ms: 0,
        live_output: None,
        nested_tools: Default::default(),
        subagent: None,
        change: None,
    }
}
