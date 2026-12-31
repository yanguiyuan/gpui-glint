//! Built-in [`WorkflowNode`] implementations:
//! `agent`, `code_review`, `approval`, `command`, and `script`.

use super::registry::{
    BoxFuture, NodeColorTone, NodeDescriptor, NodeFieldSpec, NodeIconKind, NodeRegistry,
    StageExecContext, StageOutcome, WorkflowNode,
};
use super::render_template;
use crate::{external_agent, provider, tools::ToolCall};
use serde_json::{Map, Value, json};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

pub fn register_builtin_nodes(registry: &mut NodeRegistry) {
    registry.register(Arc::new(AgentNode));
    registry.register(Arc::new(CodeReviewNode));
    registry.register(Arc::new(ApprovalNode));
    registry.register(Arc::new(CommandNode));
    registry.register(Arc::new(ScriptNode));
    registry.register(Arc::new(ConditionNode));
}

fn cfg_str<'a>(config: &'a Map<String, Value>, key: &str) -> &'a str {
    config.get(key).and_then(Value::as_str).unwrap_or("")
}

fn cfg_opt_str(config: &Map<String, Value>, key: &str) -> Option<String> {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn cfg_u64(config: &Map<String, Value>, key: &str, default: u64) -> u64 {
    config
        .get(key)
        .and_then(Value::as_u64)
        .unwrap_or(default)
        .clamp(1, 3600)
}

fn cfg_bool(config: &Map<String, Value>, key: &str, default: bool) -> bool {
    config.get(key).and_then(Value::as_bool).unwrap_or(default)
}

// ---------------------------------------------------------------------------
// 1. AgentNode
// ---------------------------------------------------------------------------

pub struct AgentNode;

impl WorkflowNode for AgentNode {
    fn kind_id(&self) -> &'static str {
        "agent"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "agent",
            label: "Agent",
            template_name: "Agent 节点",
            category: "AI",
            description: "调用内置或外部 Agent 执行任务",
            icon: NodeIconKind::Sparkles,
            tone: NodeColorTone::Blue,
            default_id_prefix: "agent",
            default_stage_name: "Agent 阶段",
            extra_output_pins: Vec::new(),
            fields: vec![
                NodeFieldSpec::number("timeout_seconds", "超时(秒)", "秒", Some(240), 1, 3600),
                NodeFieldSpec::text(
                    "external_agent",
                    "外部代理 ID（可选）",
                    "留空用内置模型，如 claude-code / codex",
                    true,
                ),
                NodeFieldSpec::text("model", "指定模型（可选）", "可选：覆盖模型名", true),
                NodeFieldSpec::prompt(
                    "prompt",
                    "阶段指令 (Prompt)",
                    "描述本阶段目标，可点上方标签插入 {{input}} / {{prev}} …",
                    "{{prev}}",
                    false,
                    true,
                ),
            ],
        }
    }

    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        if cfg_str(config, "prompt").trim().is_empty() {
            return Err(format!("Agent 阶段 `{stage_id}` 缺少 prompt"));
        }
        Ok(())
    }

    fn runtime_label(&self, config: &Map<String, Value>) -> String {
        if cfg_opt_str(config, "external_agent").is_some() {
            "外部代理".to_owned()
        } else {
            "Agent".to_owned()
        }
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let prompt = cfg_str(config, "prompt");
            let ext_id = cfg_opt_str(config, "external_agent");
            let model = cfg_opt_str(config, "model");
            let timeout_seconds = config.get("timeout_seconds").and_then(Value::as_u64);
            let rendered_prompt = render_template(prompt, ctx.run);

            if let Some(agent_id) = ext_id.as_deref() {
                let catalog =
                    external_agent::ExternalAgentCatalog::load(&external_agent::config_path(
                        &ctx.env.anchor,
                    ))?;
                let config = catalog
                    .get_enabled(agent_id)
                    .cloned()
                    .ok_or_else(|| format!("外部代理 `{agent_id}` 未启用或不存在"))?;
                let timeout =
                    Duration::from_secs(timeout_seconds.unwrap_or(config.timeout_seconds));
                let (events, _rx) = async_channel::unbounded();
                let completion =
                    external_agent::driver::run_task(external_agent::driver::TaskParams {
                        agent_id: agent_id.to_owned(),
                        config,
                        task: rendered_prompt,
                        model,
                        cwd: ctx.run.project.clone(),
                        access: ctx.env.access.clone(),
                        events,
                        timeout,
                    })
                    .await?;
                return Ok(StageOutcome::Completed(completion.text));
            }

            let mut cfg = ctx.env.provider.clone();
            if let Some(m) = model.as_deref() {
                cfg.model = m.to_owned();
            }
            if !cfg.enabled {
                return Err("当前未连接可用的内置模型供应商，无法执行 Agent 阶段".into());
            }
            let key = if cfg.kind == provider::Kind::ChatGpt {
                String::new()
            } else {
                cfg.key()?
            };
            let messages = vec![
                json!({
                    "role": "system",
                    "content": format!(
                        "你正在执行持久化工作流「{}」的阶段「{}」。当前项目：{}。请直接完成本阶段目标并输出清晰、结构化的结果供后续阶段使用。",
                        ctx.run.workflow_name,
                        ctx.stage.name,
                        ctx.run.project.display()
                    )
                }),
                json!({"role": "user", "content": rendered_prompt}),
            ];
            let (events_tx, events_rx) = async_channel::unbounded();
            let mut tool_context = ctx.tool_context;
            tool_context.events = events_tx;
            let request = provider::Request::start_with_tools(
                cfg,
                key,
                messages,
                ctx.env.thinking,
                Some(tool_context),
                crate::model::ToolBudgetSettings::default(),
            )?;
            let timeout = Duration::from_secs(timeout_seconds.unwrap_or(300));
            let stage_idx = ctx.result_idx;
            let mut live_run = ctx.run.clone();
            let mut blocks: Vec<crate::generation::ContentBlock> = Vec::new();
            let mut status_line: Option<String> = None;
            let mut last_notify = std::time::Instant::now()
                .checked_sub(Duration::from_millis(200))
                .unwrap_or_else(std::time::Instant::now);

            let mut resp_fut = std::pin::pin!(tokio::time::timeout(timeout, request.response()));
            let mut events_open = true;
            let completion = loop {
                if !events_open {
                    break resp_fut
                        .await
                        .map_err(|_| format!("Agent 阶段 `{}` 执行超时", ctx.stage.name))??;
                }
                tokio::select! {
                    res = &mut resp_fut => {
                        break res
                            .map_err(|_| format!("Agent 阶段 `{}` 执行超时", ctx.stage.name))??;
                    }
                    ev = events_rx.recv() => {
                        match ev {
                            Ok(crate::tools::ToolEvent::Approval { respond, .. }) => {
                                let _ = respond.send(false);
                            }
                            Ok(crate::tools::ToolEvent::Question(_)) => {}
                            Ok(crate::tools::ToolEvent::Started(call)) => {
                                status_line = Some(format!("正在调用工具：{}…", call.name));
                            }
                            Ok(crate::tools::ToolEvent::RetryStatus(status)) => {
                                status_line = status;
                            }
                            Ok(crate::tools::ToolEvent::Transcript(next)) => {
                                blocks = next;
                            }
                            Ok(crate::tools::ToolEvent::TranscriptAppend { index, suffix }) => {
                                if let Some(block) = blocks.get_mut(index) {
                                    match block {
                                        crate::generation::ContentBlock::Text(t)
                                        | crate::generation::ContentBlock::Thinking(t) => {
                                            t.push_str(&suffix);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Ok(_) => continue,
                            Err(_) => {
                                events_open = false;
                                continue;
                            }
                        }
                        if last_notify.elapsed() >= Duration::from_millis(150) {
                            let mut preview = String::new();
                            if let Some(status) = &status_line {
                                preview.push_str(status);
                                preview.push_str("\n\n");
                            }
                            for b in &blocks {
                                if let crate::generation::ContentBlock::Text(t) = b
                                    && !t.is_empty()
                                {
                                    preview.push_str(t);
                                }
                            }
                            if let Some(slot) = live_run.stage_results.get_mut(stage_idx) {
                                slot.output = preview;
                                ctx.env.notify(&live_run);
                                last_notify = std::time::Instant::now();
                            }
                        }
                    }
                }
            };
            Ok(StageOutcome::Completed(completion.text))
        })
    }
}

// ---------------------------------------------------------------------------
// 2. CodeReviewNode
// ---------------------------------------------------------------------------

pub struct CodeReviewNode;

impl WorkflowNode for CodeReviewNode {
    fn kind_id(&self) -> &'static str {
        "code_review"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "code_review",
            label: "代码审查",
            template_name: "代码审查",
            category: "质量",
            description: "运行项目 Pattern / AST / AI 审查规则并输出问题清单",
            icon: NodeIconKind::Shield,
            tone: NodeColorTone::Purple,
            default_id_prefix: "review",
            default_stage_name: "代码审查",
            extra_output_pins: Vec::new(),
            fields: vec![
                NodeFieldSpec::number("timeout_seconds", "超时(秒)", "秒", Some(180), 1, 3600),
                NodeFieldSpec::segmented(
                    "target",
                    "审查范围",
                    vec![
                        ("working_tree", "工作区"),
                        ("staged", "已暂存"),
                        ("branch:main", "对比 main"),
                    ],
                    "working_tree",
                ),
                NodeFieldSpec::toggle(
                    "include_ai",
                    "AI 语义规则",
                    "✓ 启用 AI 规则",
                    "仅静态规则",
                    true,
                    false,
                ),
                NodeFieldSpec::toggle(
                    "fail_on_error",
                    "质量门禁",
                    "✓ Error 时阻断",
                    "Error 不阻断",
                    false,
                    true,
                ),
                NodeFieldSpec::text(
                    "model",
                    "指定审查模型（可选）",
                    "留空使用默认模型，如 gpt-4o-mini",
                    true,
                ),
                NodeFieldSpec::segmented(
                    "thinking",
                    "AI 思考强度",
                    vec![
                        ("off", "关"),
                        ("low", "低"),
                        ("medium", "中"),
                        ("default", "默认"),
                    ],
                    "low",
                ),
                NodeFieldSpec::prompt(
                    "extra_focus",
                    "补充关注点（可选）",
                    "可选：补充本次审查需要额外关注的上下文或需求，如 {{input}}",
                    "",
                    false,
                    true,
                ),
            ],
        }
    }

    fn summarize(&self, config: &Map<String, Value>) -> String {
        let target = cfg_str(config, "target");
        let scope = match target {
            "staged" => "已暂存",
            t if t.starts_with("branch:") => "对比 main",
            _ => "工作区",
        };
        let ai = if cfg_bool(config, "include_ai", true) {
            "含AI"
        } else {
            "仅静态"
        };
        let gate = if cfg_bool(config, "fail_on_error", false) {
            " · Error阻断"
        } else {
            ""
        };
        format!("{scope} · {ai}{gate}")
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let handler = workflow_review_handler()
                .ok_or_else(|| "代码审查执行器尚未由宿主工作台注册".to_owned())?;

            let target = cfg_str(config, "target").to_owned();
            let include_ai = cfg_bool(config, "include_ai", true);
            let fail_on_error = cfg_bool(config, "fail_on_error", false);
            let extra_focus = render_template(cfg_str(config, "extra_focus"), ctx.run);
            let timeout_seconds = cfg_u64(config, "timeout_seconds", 180);

            let (ai_model_label, ai_cache_identity, ai_unavailable_reason, ai_complete) =
                if !include_ai {
                    (None, None, None, None)
                } else if !ctx.env.provider.enabled {
                    (
                        None,
                        None,
                        Some("未连接内置模型供应商，已跳过 AI 语义规则".to_owned()),
                        None,
                    )
                } else {
                    let mut cfg = ctx.env.provider.clone();
                    if let Some(m) = cfg_opt_str(config, "model") {
                        cfg.model = m;
                    }
                    let thinking_mode = cfg_opt_str(config, "thinking")
                        .as_deref()
                        .map(provider::Thinking::from_value)
                        .unwrap_or(ctx.env.thinking);
                    let key_res = if cfg.kind == provider::Kind::ChatGpt {
                        Ok(String::new())
                    } else {
                        cfg.key()
                    };
                    match key_res {
                        Err(err) => (None, None, Some(err), None),
                        Ok(key) => {
                            let model_label = cfg.model.clone();
                            let model_cache_key = format!("{}::{}", cfg.id, cfg.model);
                            let thinking_cache_key = match thinking_mode {
                                provider::Thinking::Off => "off",
                                provider::Thinking::Low => "low",
                                provider::Thinking::Medium => "medium",
                                provider::Thinking::High => "high",
                                provider::Thinking::Max => "max",
                                provider::Thinking::Default => "default",
                            }
                            .to_owned();
                            let complete: WorkflowLlmFn =
                                Arc::new(move |sys_prompt: String, user_prompt: String| {
                                    let cfg = cfg.clone();
                                    let key = key.clone();
                                    Box::pin(async move {
                                        let messages = vec![
                                            json!({"role": "system", "content": sys_prompt}),
                                            json!({"role": "user", "content": user_prompt}),
                                        ];
                                        let req = provider::Request::start_with_tools(
                                            cfg,
                                            key,
                                            messages,
                                            thinking_mode,
                                            None,
                                            crate::model::ToolBudgetSettings::default(),
                                        )?;
                                        let comp = req.response().await?;
                                        Ok(comp.text)
                                    })
                                });
                            (
                                Some(model_label),
                                Some((model_cache_key, thinking_cache_key)),
                                None,
                                Some(complete),
                            )
                        }
                    }
                };

            let output = handler(WorkflowReviewInput {
                repo_root: ctx.run.project.clone(),
                target,
                include_ai,
                fail_on_error,
                extra_focus,
                timeout_seconds,
                stage_name: ctx.stage.name.clone(),
                ai_model_label,
                ai_cache_identity,
                ai_unavailable_reason,
                ai_complete,
            })
            .await?;

            Ok(StageOutcome::Completed(output))
        })
    }
}

/// Callback used by the host-injected code review runner to complete a single
/// `(system_prompt, user_prompt)` AI review request via `glint-agent`'s active
/// model provider.
pub type WorkflowLlmFn = Arc<
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

/// Input payload passed from [`CodeReviewNode`] to the host-registered code
/// review runner.
pub struct WorkflowReviewInput {
    pub repo_root: PathBuf,
    pub target: String,
    pub include_ai: bool,
    pub fail_on_error: bool,
    pub extra_focus: String,
    pub timeout_seconds: u64,
    pub stage_name: String,
    pub ai_model_label: Option<String>,
    pub ai_cache_identity: Option<(String, String)>,
    pub ai_unavailable_reason: Option<String>,
    pub ai_complete: Option<WorkflowLlmFn>,
}

/// Host-registered async runner for the `code_review` workflow node.
pub type WorkflowReviewHandler = Arc<
    dyn Fn(WorkflowReviewInput) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

static WORKFLOW_REVIEW_HANDLER: OnceLock<RwLock<Option<WorkflowReviewHandler>>> = OnceLock::new();

/// Registers the host implementation for the `code_review` workflow node.
///
/// Called by the composition root (e.g. `glint-workbench`) so `glint-agent`
/// stays decoupled from `glint-review` at compile time.
pub fn set_workflow_review_handler(handler: WorkflowReviewHandler) {
    let slot = WORKFLOW_REVIEW_HANDLER.get_or_init(|| RwLock::new(None));
    if let Ok(mut guard) = slot.write() {
        *guard = Some(handler);
    }
}

fn workflow_review_handler() -> Option<WorkflowReviewHandler> {
    WORKFLOW_REVIEW_HANDLER
        .get()
        .and_then(|slot| slot.read().ok())
        .and_then(|guard| guard.clone())
}

// ---------------------------------------------------------------------------
// 3. ApprovalNode
// ---------------------------------------------------------------------------

pub struct ApprovalNode;

impl WorkflowNode for ApprovalNode {
    fn kind_id(&self) -> &'static str {
        "approval"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "approval",
            label: "人工审批",
            template_name: "人工审批闸门",
            category: "流程",
            description: "在此暂停等待人工确认或填写审批意见",
            icon: NodeIconKind::Shield,
            tone: NodeColorTone::Amber,
            default_id_prefix: "approve",
            default_stage_name: "人工审批",
            extra_output_pins: vec![("approval_comment", "comment")],
            fields: vec![NodeFieldSpec::prompt(
                "prompt",
                "审批提示内容",
                "向审批人展示需要确认的内容，例如 {{prev}}",
                "请确认上一步输出无误后继续：\n\n{{prev}}",
                false,
                true,
            )],
        }
    }

    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        if cfg_str(config, "prompt").trim().is_empty() {
            return Err(format!("审批阶段 `{stage_id}` 缺少说明 prompt"));
        }
        Ok(())
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let rendered = render_template(cfg_str(config, "prompt"), ctx.run);
            Ok(StageOutcome::WaitApproval(rendered))
        })
    }
}

// ---------------------------------------------------------------------------
// 4. CommandNode
// ---------------------------------------------------------------------------

pub struct CommandNode;

impl WorkflowNode for CommandNode {
    fn kind_id(&self) -> &'static str {
        "command"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "command",
            label: "命令",
            template_name: "Shell 命令",
            category: "系统",
            description: "执行项目命令并返回输出",
            icon: NodeIconKind::Shell,
            tone: NodeColorTone::Teal,
            default_id_prefix: "cmd",
            default_stage_name: "命令阶段",
            extra_output_pins: Vec::new(),
            fields: vec![
                NodeFieldSpec::number("timeout_seconds", "超时(秒)", "秒", Some(120), 1, 3600),
                NodeFieldSpec::text("cwd", "工作目录（可选）", "留空为项目根目录", true),
                NodeFieldSpec::prompt(
                    "command",
                    "Shell 命令",
                    "例如 cargo test -p glint-workbench",
                    "git status -s",
                    true,
                    true,
                ),
            ],
        }
    }

    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        if cfg_str(config, "command").trim().is_empty() {
            return Err(format!("命令阶段 `{stage_id}` 缺少 command"));
        }
        Ok(())
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let rendered_cmd = render_template(cfg_str(config, "command"), ctx.run);
            let mut args = json!({
                "command": rendered_cmd,
                "timeout_seconds": cfg_u64(config, "timeout_seconds", 120),
                "background": false,
            });
            if let Some(cwd) = cfg_opt_str(config, "cwd") {
                args["cwd"] = json!(render_template(&cwd, ctx.run));
            }
            let call_id = format!("wf:{}:{}", ctx.run.id, ctx.stage.id);
            let raw = crate::command_runner::run(&ctx.tool_context, &args, &call_id).await?;
            let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let status = parsed["status"].as_str().unwrap_or("completed");
            let stdout = parsed["stdout"].as_str().unwrap_or("");
            let stderr = parsed["stderr"].as_str().unwrap_or("");
            let combined = if stderr.trim().is_empty() {
                stdout.to_owned()
            } else if stdout.trim().is_empty() {
                stderr.to_owned()
            } else {
                format!("{stdout}\n[stderr]\n{stderr}")
            };
            if matches!(status, "completed" | "no_match") {
                Ok(StageOutcome::Completed(combined))
            } else {
                let err = parsed["error"].as_str().unwrap_or("命令执行失败");
                Err(format!("{err}\n{combined}").trim().to_owned())
            }
        })
    }
}

// ---------------------------------------------------------------------------
// 5. ScriptNode
// ---------------------------------------------------------------------------

pub struct ScriptNode;

impl WorkflowNode for ScriptNode {
    fn kind_id(&self) -> &'static str {
        "script"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "script",
            label: "脚本",
            template_name: "JS 编排脚本",
            category: "逻辑",
            description: "运行 code_mode JavaScript 逻辑",
            icon: NodeIconKind::Code,
            tone: NodeColorTone::Green,
            default_id_prefix: "script",
            default_stage_name: "脚本阶段",
            extra_output_pins: Vec::new(),
            fields: vec![
                NodeFieldSpec::number("timeout_seconds", "超时(秒)", "秒", Some(120), 1, 3600),
                NodeFieldSpec::prompt(
                    "code",
                    "JavaScript 编排脚本 (code_mode)",
                    "const result = await tools.read_file({path: 'Cargo.toml'}); return result;",
                    "return prevOutput;",
                    true,
                    true,
                ),
            ],
        }
    }

    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        if cfg_str(config, "code").trim().is_empty() {
            return Err(format!("脚本阶段 `{stage_id}` 缺少 code"));
        }
        Ok(())
    }

    fn runtime_label(&self, _config: &Map<String, Value>) -> String {
        "脚本 (code_mode)".to_owned()
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let stages_map: Map<String, Value> = ctx
                .run
                .stage_results
                .iter()
                .map(|r| (r.stage_id.clone(), Value::String(r.output.clone())))
                .collect();
            let preamble = format!(
                "const workflowInput = {};\nconst prevOutput = {};\nconst stages = {};\n",
                serde_json::to_string(&ctx.run.input).unwrap_or_else(|_| "\"\"".into()),
                serde_json::to_string(ctx.run.last_output()).unwrap_or_else(|_| "\"\"".into()),
                Value::Object(stages_map),
            );
            let full_code = format!("{preamble}\n{}", render_template(cfg_str(config, "code"), ctx.run));
            let call = ToolCall {
                id: format!("wf:{}:{}", ctx.run.id, ctx.stage.id),
                name: "code_mode".into(),
                arguments: json!({
                    "code": full_code,
                    "timeout_seconds": cfg_u64(config, "timeout_seconds", 120),
                }),
            };
            let outcome = crate::code_mode::execute(&ctx.tool_context, &call).await;
            if outcome.success {
                Ok(StageOutcome::Completed(outcome.result))
            } else {
                Err(outcome.result)
            }
        })
    }
}

// ---------------------------------------------------------------------------
// 6. ConditionNode (branch & loop router with max_iterations guard)
// ---------------------------------------------------------------------------

pub const CONDITION_END_TARGET: &str = "__end__";

pub struct ConditionNode;

impl WorkflowNode for ConditionNode {
    fn kind_id(&self) -> &'static str {
        "condition"
    }

    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind_id: "condition",
            label: "条件分支",
            template_name: "条件分支 / 循环",
            category: "逻辑",
            description: "按文本规则决定继续、结束或回跳至前置节点（支持最大循环次数限制）",
            icon: NodeIconKind::Workflow,
            tone: NodeColorTone::Amber,
            default_id_prefix: "cond",
            default_stage_name: "条件判断",
            extra_output_pins: Vec::new(),
            fields: vec![
                NodeFieldSpec::segmented(
                    "operator",
                    "匹配规则",
                    vec![
                        ("contains", "包含"),
                        ("not_contains", "不包含"),
                        ("regex", "正则"),
                        ("non_empty", "非空"),
                    ],
                    "contains",
                ),
                NodeFieldSpec::text(
                    "pattern",
                    "匹配内容 / 正则",
                    "例如：NEED_FIX / 需要修改",
                    true,
                ),
                NodeFieldSpec::text(
                    "true_target",
                    "满足时跳转至阶段 ID",
                    "例如：review_1（留空=继续下一步，__end__=结束）",
                    true,
                ),
                NodeFieldSpec::text(
                    "false_target",
                    "否则跳转至阶段 ID",
                    "留空=继续下一步，__end__=直接结束",
                    true,
                ),
                NodeFieldSpec::number("max_iterations", "最大循环次数", "次", Some(3), 1, 50),
                NodeFieldSpec::prompt(
                    "source",
                    "判断内容",
                    "默认判断上一阶段输出 {{prev}}",
                    "{{prev}}",
                    false,
                    true,
                ),
            ],
        }
    }

    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        let op = cfg_str(config, "operator");
        let op = if op.is_empty() { "contains" } else { op };
        let pattern = cfg_str(config, "pattern");
        match op {
            "contains" | "not_contains" => {
                if pattern.trim().is_empty() {
                    return Err(format!("条件分支 `{stage_id}` 缺少匹配内容"));
                }
            }
            "regex" => {
                if pattern.trim().is_empty() {
                    return Err(format!("条件分支 `{stage_id}` 缺少正则表达式"));
                }
                regex::Regex::new(pattern)
                    .map_err(|e| format!("条件分支 `{stage_id}` 正则无效：{e}"))?;
            }
            "non_empty" => {}
            other => {
                return Err(format!("条件分支 `{stage_id}` 不支持匹配规则 `{other}`"));
            }
        }
        Ok(())
    }

    fn summarize(&self, config: &Map<String, Value>) -> String {
        let op = match cfg_str(config, "operator") {
            "not_contains" => "不含",
            "regex" => "正则",
            "non_empty" => "非空",
            _ => "包含",
        };
        let pattern = cfg_str(config, "pattern").trim();
        let target = cfg_opt_str(config, "true_target").unwrap_or_else(|| "下一步".into());
        let max_iter = cfg_u64(config, "max_iterations", 3);
        if op == "non_empty" {
            format!("非空 → {target} (≤{max_iter}轮)")
        } else if pattern.is_empty() {
            format!("{op} → {target} (≤{max_iter}轮)")
        } else {
            format!("{op} \"{pattern}\" → {target} (≤{max_iter}轮)")
        }
    }

    fn runtime_label(&self, _config: &Map<String, Value>) -> String {
        "条件分支".to_owned()
    }

    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>> {
        Box::pin(async move {
            let source_tpl = {
                let s = cfg_str(config, "source");
                if s.trim().is_empty() { "{{prev}}" } else { s }
            };
            let rendered = render_template(source_tpl, ctx.run);
            let op = {
                let s = cfg_str(config, "operator");
                if s.is_empty() { "contains" } else { s }
            };
            let pattern = cfg_str(config, "pattern");
            let matched = match op {
                "contains" => rendered.to_lowercase().contains(&pattern.to_lowercase()),
                "not_contains" => !rendered.to_lowercase().contains(&pattern.to_lowercase()),
                "regex" => regex::Regex::new(pattern)
                    .map_err(|e| format!("条件正则无效：{e}"))?
                    .is_match(&rendered),
                "non_empty" => !rendered.trim().is_empty(),
                other => return Err(format!("不支持的条件匹配规则：`{other}`")),
            };

            let max_iterations = cfg_u64(config, "max_iterations", 3).max(1) as usize;
            let prior_runs = ctx
                .run
                .stage_results
                .iter()
                .filter(|r| {
                    r.stage_id == ctx.stage.id && r.status == super::StageStatus::Completed
                })
                .count();

            let true_target = cfg_opt_str(config, "true_target");
            let false_target = cfg_opt_str(config, "false_target");

            let (chosen_target, note) = if matched {
                if prior_runs >= max_iterations {
                    (
                        false_target.clone(),
                        format!(
                            "条件命中（{op} \"{pattern}\"），但已达到最大循环次数 ({max_iterations})，转入否则分支"
                        ),
                    )
                } else {
                    let dest = true_target.as_deref().unwrap_or("下一步");
                    (
                        true_target.clone(),
                        format!(
                            "条件命中（{op} \"{pattern}\"）→ 跳转至 {dest}（第 {}/{max_iterations} 轮）",
                            prior_runs + 1
                        ),
                    )
                }
            } else {
                let dest = false_target.as_deref().unwrap_or("下一步");
                (
                    false_target.clone(),
                    format!("条件未命中（{op} \"{pattern}\"）→ 跳转至 {dest}"),
                )
            };

            match chosen_target.as_deref() {
                None => Ok(StageOutcome::Completed(note)),
                Some(CONDITION_END_TARGET) => Ok(StageOutcome::Branch {
                    output: note,
                    target_stage_id: None,
                }),
                Some(target) => Ok(StageOutcome::Branch {
                    output: note,
                    target_stage_id: Some(target.to_owned()),
                }),
            }
        })
    }
}
