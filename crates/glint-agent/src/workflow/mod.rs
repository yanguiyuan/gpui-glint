//! Durable multi-stage workflow engine with SQLite checkpoints, human approval gates,
//! restart recovery, and an extensible [`WorkflowNode`] + [`NodeRegistry`] architecture.

pub mod nodes;
pub mod registry;

#[allow(unused_imports)]
pub use registry::{
    BoxFuture, FieldWidget, NodeColorTone, NodeDescriptor, NodeFieldSpec, NodeIconKind,
    NodeRegistry, StageExecContext, StageOutcome, WorkflowNode, get_node, get_node_descriptor,
    list_node_descriptors, register_node,
};

use crate::{
    database, provider,
    tools::{AccessMode, ToolCall, ToolContext},
};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use uuid::Uuid;

/// A single stage in a [`WorkflowSpec`].
///
/// Uses an open `kind` string (`"type"` in JSON) + flattened `config` map so
/// newly registered [`WorkflowNode`] types serialize seamlessly without schema
/// migrations while staying 100% compatible with existing saved workflows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStage {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, flatten)]
    pub config: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<(f32, f32)>,
}

impl WorkflowStage {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: impl Into<String>,
        config: Value,
    ) -> Self {
        let map = match config {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        Self {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            config: map,
            position: None,
        }
    }

    pub fn kind_label(&self) -> String {
        get_node(&self.kind)
            .map(|node| node.runtime_label(&self.config))
            .unwrap_or_else(|| self.kind.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkflowSpec {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_position: Option<(f32, f32)>,
    pub stages: Vec<WorkflowStage>,
    pub created_at: DateTime<Local>,
    pub updated_at: DateTime<Local>,
}

impl WorkflowSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("工作流名称不能为空".into());
        }
        if self.stages.is_empty() || self.stages.len() > 32 {
            return Err("工作流必须包含 1 到 32 个阶段".into());
        }
        let mut seen = HashSet::new();
        for (idx, stage) in self.stages.iter().enumerate() {
            let sid = stage.id.as_str();
            if sid.is_empty() || sid.chars().any(|c| c.is_whitespace() || c == '.') {
                return Err(format!("第 {} 个阶段 ID 无效（不能包含空白或点号）", idx + 1));
            }
            if !seen.insert(sid.to_owned()) {
                return Err(format!("阶段 ID `{sid}` 重复"));
            }
            if stage.name.trim().is_empty() {
                return Err(format!("阶段 `{sid}` 缺少名称"));
            }
            let node = get_node(&stage.kind)
                .ok_or_else(|| format!("阶段 `{sid}` 引用了未注册的节点类型 `{}`", stage.kind))?;
            node.validate(sid, &stage.config)?;
        }
        Ok(())
    }

    pub fn preset_triage_fix_verify() -> Self {
        let now = Local::now();
        Self {
            id: Uuid::new_v4(),
            name: "排查 → 审批 → 修复 → 验证".into(),
            description: "先定位问题并提出方案，经人工确认后再执行修复与测试验证。".into(),
            project: None,
            start_position: None,
            stages: vec![
                WorkflowStage::new(
                    "triage",
                    "问题排查与方案设计",
                    "agent",
                    json!({
                        "prompt": "针对以下任务排查相关代码并给出明确修改方案（本阶段只读分析，不要修改文件）：\n\n{{input}}",
                        "timeout_seconds": 180,
                    }),
                ),
                WorkflowStage::new(
                    "approve_plan",
                    "人工审批修改方案",
                    "approval",
                    json!({
                        "prompt": "请审阅上一步的排查结论与修改方案，确认无误后点击批准继续实施：\n\n{{prev}}",
                    }),
                ),
                WorkflowStage::new(
                    "implement",
                    "执行代码修改",
                    "agent",
                    json!({
                        "prompt": "严格按照已批准方案实施代码改动。\n原始需求：{{input}}\n排查方案：{{stages.triage}}\n人工审批意见：{{approval_comment}}",
                        "timeout_seconds": 300,
                    }),
                ),
                WorkflowStage::new(
                    "verify",
                    "运行构建与检查",
                    "command",
                    json!({
                        "command": "git status -s",
                        "timeout_seconds": 120,
                    }),
                ),
            ],
            created_at: now,
            updated_at: now,
        }
    }

    pub fn preset_code_review() -> Self {
        let now = Local::now();
        Self {
            id: Uuid::new_v4(),
            name: "代码审查与自动修复流水线".into(),
            description: "运行项目代码审查规则（Pattern/AST/AI），再由 Agent 汇总并给出修复方案。".into(),
            project: None,
            start_position: None,
            stages: vec![
                WorkflowStage::new(
                    "code_review",
                    "执行代码审查",
                    "code_review",
                    json!({
                        "target": "working_tree",
                        "include_ai": true,
                        "fail_on_error": false,
                        "extra_focus": "{{input}}",
                        "timeout_seconds": 180,
                    }),
                ),
                WorkflowStage::new(
                    "fix_plan",
                    "Agent 汇总与修复建议",
                    "agent",
                    json!({
                        "prompt": "以下是代码审查节点产出的问题清单，请按优先级整理并给出具体修复方案：\n\n{{prev}}",
                        "timeout_seconds": 240,
                    }),
                ),
            ],
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Pending,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "待启动",
            Self::Running => "运行中",
            Self::WaitingApproval => "待人工审批",
            Self::Completed => "已完成",
            Self::Failed => "失败",
            Self::Cancelled => "已取消",
            Self::Interrupted => "已中断（可续跑）",
        }
    }

    pub fn can_resume(self) -> bool {
        matches!(self, Self::Interrupted | Self::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Rejected,
    Interrupted,
}

impl StageStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "待执行",
            Self::Running => "执行中",
            Self::WaitingApproval => "待审批",
            Self::Completed => "已完成",
            Self::Failed => "失败",
            Self::Rejected => "已拒绝",
            Self::Interrupted => "已中断",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageResult {
    pub stage_id: String,
    pub stage_name: String,
    pub kind_label: String,
    pub status: StageStatus,
    #[serde(default)]
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Local>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Local>>,
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub project: PathBuf,
    #[serde(default)]
    pub input: String,
    pub status: RunStatus,
    pub current_stage: usize,
    pub stage_results: Vec<StageResult>,
    pub created_at: DateTime<Local>,
    pub updated_at: DateTime<Local>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Local>>,
}

impl WorkflowRun {
    pub fn new(spec: &WorkflowSpec, project: PathBuf, input: String) -> Self {
        let now = Local::now();
        let stage_results = spec
            .stages
            .iter()
            .map(|stage| StageResult {
                stage_id: stage.id.clone(),
                stage_name: stage.name.clone(),
                kind_label: stage.kind_label(),
                status: StageStatus::Pending,
                output: String::new(),
                error: None,
                approval_comment: None,
                started_at: None,
                finished_at: None,
                elapsed_ms: 0,
            })
            .collect();
        Self {
            id: Uuid::new_v4(),
            workflow_id: spec.id,
            workflow_name: spec.name.clone(),
            project,
            input,
            status: RunStatus::Pending,
            current_stage: 0,
            stage_results,
            created_at: now,
            updated_at: now,
            finished_at: None,
        }
    }

    pub fn last_output(&self) -> &str {
        self.stage_results[..self.current_stage.min(self.stage_results.len())]
            .iter()
            .rev()
            .find(|r| r.status == StageStatus::Completed && !r.output.trim().is_empty())
            .map(|r| r.output.as_str())
            .unwrap_or(&self.input)
    }

    pub fn last_approval_comment(&self) -> &str {
        self.stage_results[..self.current_stage.min(self.stage_results.len())]
            .iter()
            .rev()
            .find_map(|r| r.approval_comment.as_deref())
            .unwrap_or("")
    }
}

/// Single-pass `{{...}}` template renderer so substituted values containing
/// literal `{{prev}}` or `{{stages.*}}` are never re-expanded.
pub fn render_template(template: &str, run: &WorkflowRun) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after_open[..end];
        let replacement = match key {
            "input" => Some(run.input.as_str()),
            "prev" => Some(run.last_output()),
            "approval_comment" => Some(run.last_approval_comment()),
            other => other.strip_prefix("stages.").and_then(|sid| {
                run.stage_results
                    .iter()
                    .find(|r| r.stage_id == sid)
                    .map(|r| r.output.as_str())
            }),
        };
        if let Some(val) = replacement {
            out.push_str(val);
        } else {
            out.push_str(&rest[start..start + 2 + end + 2]);
        }
        rest = &after_open[end + 2..];
    }
    out.push_str(rest);
    out
}

#[derive(Clone)]
pub struct Repository {
    anchor: PathBuf,
}

impl Repository {
    pub fn new(anchor: PathBuf) -> Self {
        Self { anchor }
    }

    pub fn list_workflows(&self) -> Result<Vec<WorkflowSpec>, String> {
        let raw = database::load_workflows(&self.anchor)?;
        Ok(raw
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    pub fn get_workflow(&self, id: Uuid) -> Result<Option<WorkflowSpec>, String> {
        Ok(self.list_workflows()?.into_iter().find(|w| w.id == id))
    }

    pub fn find_workflow(&self, query: &str) -> Result<Option<WorkflowSpec>, String> {
        let trimmed = query.trim();
        if let Ok(id) = Uuid::parse_str(trimmed) {
            return self.get_workflow(id);
        }
        Ok(self
            .list_workflows()?
            .into_iter()
            .find(|w| w.name.eq_ignore_ascii_case(trimmed)))
    }

    pub fn save_workflow(&self, spec: &WorkflowSpec) -> Result<(), String> {
        spec.validate()?;
        let payload = serde_json::to_value(spec).map_err(|e| e.to_string())?;
        let project = spec.project.as_ref().map(|p| p.display().to_string());
        database::save_workflow(
            &self.anchor,
            spec.id,
            &spec.name,
            project.as_deref(),
            &spec.updated_at.to_rfc3339(),
            &payload,
        )
    }

    pub fn delete_workflow(&self, id: Uuid) -> Result<(), String> {
        database::delete_workflow(&self.anchor, id)
    }

    pub fn list_runs(&self, limit: usize) -> Result<Vec<WorkflowRun>, String> {
        let raw = database::load_workflow_runs(&self.anchor, limit)?;
        Ok(raw
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    pub fn get_run(&self, id: Uuid) -> Result<Option<WorkflowRun>, String> {
        let Some(value) = database::load_workflow_run(&self.anchor, id)? else {
            return Ok(None);
        };
        serde_json::from_value(value)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    pub fn save_run(&self, run: &WorkflowRun) -> Result<(), String> {
        let payload = serde_json::to_value(run).map_err(|e| e.to_string())?;
        database::save_workflow_run(
            &self.anchor,
            run.id,
            run.workflow_id,
            run.status.as_str(),
            &run.updated_at.to_rfc3339(),
            &payload,
        )
    }

    pub fn delete_run(&self, id: Uuid) -> Result<(), String> {
        database::delete_workflow_run(&self.anchor, id)
    }

    /// Marks any stale `Running` runs left behind by an unclean process exit as
    /// `Interrupted` while preserving all previously committed stage checkpoints.
    pub fn recover_interrupted_runs(&self) -> Result<usize, String> {
        let mut recovered = 0usize;
        for mut run in self.list_runs(200)? {
            if run.status == RunStatus::Running {
                run.status = RunStatus::Interrupted;
                run.updated_at = Local::now();
                if let Some(stage) = run.stage_results.get_mut(run.current_stage)
                    && matches!(stage.status, StageStatus::Running | StageStatus::Pending)
                {
                    stage.status = StageStatus::Interrupted;
                    stage.error =
                        Some("应用重启或异常退出导致该阶段中断，可从断点继续执行。".into());
                }
                self.save_run(&run)?;
                recovered += 1;
            }
        }
        Ok(recovered)
    }
}

pub struct ExecutionEnv {
    pub anchor: PathBuf,
    pub provider: provider::Config,
    pub thinking: provider::Thinking,
    pub access: Arc<Mutex<AccessMode>>,
    pub tool_context: Option<ToolContext>,
    pub on_update: Option<Arc<dyn Fn(WorkflowRun) + Send + Sync>>,
}

impl ExecutionEnv {
    pub(crate) fn notify(&self, run: &WorkflowRun) {
        if let Some(cb) = &self.on_update {
            cb(run.clone());
        }
    }
}

pub async fn run_from_checkpoint(
    spec: &WorkflowSpec,
    mut run: WorkflowRun,
    env: ExecutionEnv,
) -> Result<WorkflowRun, String> {
    let repo = Repository::new(env.anchor.clone());
    run.status = RunStatus::Running;
    run.updated_at = Local::now();
    repo.save_run(&run)?;
    env.notify(&run);

    while run.current_stage < spec.stages.len() {
        let idx = run.current_stage;
        let stage = &spec.stages[idx];
        if run.stage_results.len() <= idx {
            run.stage_results.push(StageResult {
                stage_id: stage.id.clone(),
                stage_name: stage.name.clone(),
                kind_label: stage.kind_label(),
                status: StageStatus::Pending,
                output: String::new(),
                error: None,
                approval_comment: None,
                started_at: None,
                finished_at: None,
                elapsed_ms: 0,
            });
        }

        let started = Instant::now();
        {
            let slot = &mut run.stage_results[idx];
            slot.status = StageStatus::Running;
            slot.error = None;
            slot.started_at = Some(Local::now());
            slot.finished_at = None;
        }
        run.updated_at = Local::now();
        repo.save_run(&run)?;
        env.notify(&run);

        let stage_result = execute_stage(stage, &run, &env).await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        match stage_result {
            Ok(StageOutcome::WaitApproval(prompt)) => {
                let slot = &mut run.stage_results[idx];
                slot.status = StageStatus::WaitingApproval;
                slot.output = prompt;
                slot.error = None;
                run.status = RunStatus::WaitingApproval;
                run.updated_at = Local::now();
                repo.save_run(&run)?;
                env.notify(&run);
                return Ok(run);
            }
            Ok(StageOutcome::Completed(output)) => {
                let slot = &mut run.stage_results[idx];
                slot.status = StageStatus::Completed;
                slot.output = output;
                slot.error = None;
                slot.finished_at = Some(Local::now());
                slot.elapsed_ms = elapsed_ms;
                run.current_stage = idx + 1;
                run.updated_at = Local::now();
                repo.save_run(&run)?;
                env.notify(&run);
            }
            Err(error) => {
                let slot = &mut run.stage_results[idx];
                slot.status = StageStatus::Failed;
                slot.error = Some(error);
                slot.finished_at = Some(Local::now());
                slot.elapsed_ms = elapsed_ms;
                run.status = RunStatus::Failed;
                run.updated_at = Local::now();
                repo.save_run(&run)?;
                env.notify(&run);
                return Ok(run);
            }
        }
    }

    run.status = RunStatus::Completed;
    run.finished_at = Some(Local::now());
    run.updated_at = Local::now();
    repo.save_run(&run)?;
    env.notify(&run);
    Ok(run)
}

pub async fn resume_run(
    run_id: Uuid,
    approved: bool,
    comment: Option<String>,
    env: ExecutionEnv,
) -> Result<WorkflowRun, String> {
    let repo = Repository::new(env.anchor.clone());
    let mut run = repo
        .get_run(run_id)?
        .ok_or_else(|| format!("工作流运行记录 `{run_id}` 不存在"))?;
    let spec = repo
        .get_workflow(run.workflow_id)?
        .ok_or("关联的工作流定义已删除，无法恢复执行")?;

    match run.status {
        RunStatus::WaitingApproval => {
            let idx = run.current_stage;
            if let Some(slot) = run.stage_results.get_mut(idx) {
                slot.approval_comment = comment.filter(|c| !c.trim().is_empty());
                slot.finished_at = Some(Local::now());
                if approved {
                    slot.status = StageStatus::Completed;
                    slot.error = None;
                } else {
                    slot.status = StageStatus::Rejected;
                    slot.error = Some("人工审批已拒绝".into());
                }
            }
            if !approved {
                run.status = RunStatus::Cancelled;
                run.finished_at = Some(Local::now());
                run.updated_at = Local::now();
                repo.save_run(&run)?;
                env.notify(&run);
                return Ok(run);
            }
            run.current_stage = idx + 1;
            run.updated_at = Local::now();
            repo.save_run(&run)?;
            run_from_checkpoint(&spec, run, env).await
        }
        RunStatus::Interrupted | RunStatus::Failed | RunStatus::Pending => {
            run_from_checkpoint(&spec, run, env).await
        }
        other => Err(format!("当前运行状态为「{}」，无需恢复", other.label())),
    }
}

async fn execute_stage(
    stage: &WorkflowStage,
    run: &WorkflowRun,
    env: &ExecutionEnv,
) -> Result<StageOutcome, String> {
    let node = get_node(&stage.kind)
        .ok_or_else(|| format!("未注册的工作流节点类型：`{}`", stage.kind))?;
    let ctx = StageExecContext {
        stage,
        run,
        env,
        tool_context: build_stage_tool_context(run, env),
    };
    node.execute(ctx, &stage.config).await
}

fn build_stage_tool_context(run: &WorkflowRun, env: &ExecutionEnv) -> ToolContext {
    if let Some(base) = &env.tool_context {
        let mut ctx = base.clone();
        ctx.root = Some(run.project.clone());
        ctx.steering = None;
        ctx.recall = None;
        ctx.delegation = crate::subagent::Delegation::Child;
        return ctx;
    }
    let (events, _rx) = async_channel::unbounded();
    ToolContext {
        agentspace: None,
        steering: None,
        todos: Default::default(),
        subagents: Default::default(),
        delegation: crate::subagent::Delegation::Child,
        registry: crate::tool_registry::ToolRegistry::new(env.anchor.with_file_name("mcp.json")),
        skills: Arc::new(crate::skills::Catalog::empty(env.anchor.clone())),
        memory: crate::memory::Repository::new(env.anchor.clone()),
        access: env.access.clone(),
        root: Some(run.project.clone()),
        schedules: Arc::new(Mutex::new(crate::schedules::ScheduleStore::unavailable(
            env.anchor.with_file_name("schedules.json"),
        ))),
        provider_id: env.provider.id,
        model: env.provider.model.clone(),
        events,
        recall: None,
        session_id: None,
        changes: Default::default(),
        trajectory: Default::default(),
        trajectory_depth: 1,
    }
}

/// Dispatches `workflow_*` built-in Agent tools.
pub async fn handle_tool(call: &ToolCall, context: &ToolContext) -> Result<String, String> {
    let repo = Repository::new(context.memory.anchor.clone());
    let args = &call.arguments;
    match call.name.as_str() {
        "workflow_list" => {
            let workflows = repo.list_workflows()?;
            let runs = repo.list_runs(20)?;
            Ok(json!({
                "workflows": workflows.iter().map(|w| json!({
                    "id": w.id,
                    "name": w.name,
                    "description": w.description,
                    "stage_count": w.stages.len(),
                    "stages": w.stages.iter().map(|s| json!({"id": s.id, "name": s.name, "type": s.kind_label()})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "recent_runs": runs.iter().map(|r| json!({
                    "id": r.id,
                    "workflow_id": r.workflow_id,
                    "workflow_name": r.workflow_name,
                    "status": r.status.as_str(),
                    "current_stage": r.current_stage,
                    "total_stages": r.stage_results.len(),
                })).collect::<Vec<_>>(),
            })
            .to_string())
        }
        "workflow_create" => {
            let name = args["name"]
                .as_str()
                .ok_or("缺少参数 name")?
                .trim()
                .to_owned();
            let description = args["description"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_owned();
            let stages: Vec<WorkflowStage> = serde_json::from_value(args["stages"].clone())
                .map_err(|e| format!("stages 参数无效：{e}"))?;
            let now = Local::now();
            let existing = args["id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .and_then(|id| repo.get_workflow(id).ok().flatten());
            let spec = WorkflowSpec {
                id: existing.as_ref().map(|w| w.id).unwrap_or_else(Uuid::new_v4),
                name,
                description,
                project: context.root.clone(),
                start_position: existing.as_ref().and_then(|w| w.start_position),
                stages,
                created_at: existing.as_ref().map(|w| w.created_at).unwrap_or(now),
                updated_at: now,
            };
            repo.save_workflow(&spec)?;
            Ok(json!({
                "id": spec.id,
                "name": spec.name,
                "stage_count": spec.stages.len(),
            })
            .to_string())
        }
        "workflow_status" => {
            let run_id = args["run_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or("缺少有效的 run_id")?;
            let run = repo
                .get_run(run_id)?
                .ok_or_else(|| format!("工作流运行 `{run_id}` 不存在"))?;
            serde_json::to_string(&run).map_err(|e| e.to_string())
        }
        "workflow_run" => {
            let target = args["workflow"]
                .as_str()
                .or_else(|| args["workflow_id"].as_str())
                .ok_or("缺少参数 workflow（工作流 ID 或名称）")?;
            let spec = repo
                .find_workflow(target)?
                .ok_or_else(|| format!("找不到工作流 `{target}`"))?;
            let project = context
                .root
                .clone()
                .or_else(|| spec.project.clone())
                .ok_or("请先打开项目或为工作流指定项目目录")?;
            let input = args["input"].as_str().unwrap_or("").to_owned();
            let run = WorkflowRun::new(&spec, project, input);
            let env = resolve_tool_env(context)?;
            let final_run = run_from_checkpoint(&spec, run, env).await?;
            Ok(summarize_run_json(&final_run).to_string())
        }
        "workflow_resume" => {
            let run_id = args["run_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or("缺少有效的 run_id")?;
            let approved = args["approved"].as_bool().unwrap_or(true);
            let comment = args["comment"].as_str().map(str::to_owned);
            let env = resolve_tool_env(context)?;
            let final_run = resume_run(run_id, approved, comment, env).await?;
            Ok(summarize_run_json(&final_run).to_string())
        }
        other => Err(format!("未知工作流工具：{other}")),
    }
}

fn summarize_run_json(run: &WorkflowRun) -> Value {
    json!({
        "run_id": run.id,
        "workflow_id": run.workflow_id,
        "workflow_name": run.workflow_name,
        "status": run.status.as_str(),
        "current_stage": run.current_stage,
        "stages": run.stage_results.iter().map(|s| json!({
            "id": s.stage_id,
            "name": s.stage_name,
            "status": s.status,
            "output": s.output.chars().take(2000).collect::<String>(),
            "error": s.error,
        })).collect::<Vec<_>>(),
    })
}

fn resolve_tool_env(context: &ToolContext) -> Result<ExecutionEnv, String> {
    let anchor = context.memory.anchor.clone();
    let mut cfg = crate::provider_catalog::ProviderCatalog::load(
        &anchor.with_file_name("providers.json"),
        &[],
    )
    .ok()
    .map(|catalog| {
        catalog
            .providers
            .iter()
            .find(|p| p.id == context.provider_id && p.enabled)
            .cloned()
            .unwrap_or_else(|| catalog.current())
    })
    .unwrap_or_default();
    if !context.model.is_empty() {
        cfg.model = context.model.clone();
    }
    cfg.credential_store = Some(anchor.clone());
    Ok(ExecutionEnv {
        anchor,
        provider: cfg,
        thinking: provider::Thinking::Default,
        access: context.access.clone(),
        tool_context: Some(context.clone()),
        on_update: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn workflow_persists_approval_checkpoint_recovers_and_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let repo = Repository::new(anchor.clone());
        let now = Local::now();
        let spec = WorkflowSpec {
            id: Uuid::new_v4(),
            name: "测试审批流水线".into(),
            description: "验证断点持久化与审批恢复".into(),
            project: Some(dir.path().to_path_buf()),
            start_position: None,
            stages: vec![
                WorkflowStage::new(
                    "step1",
                    "输出问候",
                    "command",
                    json!({
                        "command": "echo hello-{{input}}",
                        "timeout_seconds": 15,
                    }),
                ),
                WorkflowStage::new(
                    "gate",
                    "人工确认",
                    "approval",
                    json!({
                        "prompt": "确认输出：{{stages.step1}}",
                    }),
                ),
                WorkflowStage::new(
                    "step2",
                    "后续步骤",
                    "command",
                    json!({
                        "command": "echo approved-{{approval_comment}}",
                        "timeout_seconds": 15,
                    }),
                ),
            ],
            created_at: now,
            updated_at: now,
        };
        repo.save_workflow(&spec).unwrap();
        assert_eq!(repo.list_workflows().unwrap().len(), 1);

        let run = WorkflowRun::new(&spec, dir.path().to_path_buf(), "world".into());
        let env = || ExecutionEnv {
            anchor: anchor.clone(),
            provider: provider::Config::default(),
            thinking: provider::Thinking::Default,
            access: Arc::new(Mutex::new(AccessMode::FullAccess)),
            tool_context: None,
            on_update: None,
        };

        // Phase 1: executes step1 and pauses durably at approval gate.
        let paused = run_from_checkpoint(&spec, run, env()).await.unwrap();
        assert_eq!(paused.status, RunStatus::WaitingApproval);
        assert_eq!(paused.current_stage, 1);
        assert!(paused.stage_results[0].output.contains("hello-world"));
        assert_eq!(paused.stage_results[1].status, StageStatus::WaitingApproval);

        // Simulate crash/restart while another run was mid-flight.
        let mut crashed = WorkflowRun::new(&spec, dir.path().to_path_buf(), "crash".into());
        crashed.status = RunStatus::Running;
        repo.save_run(&crashed).unwrap();
        assert_eq!(repo.recover_interrupted_runs().unwrap(), 1);
        assert_eq!(
            repo.get_run(crashed.id).unwrap().unwrap().status,
            RunStatus::Interrupted
        );

        // Phase 2: resume after approval with comment.
        let completed = resume_run(paused.id, true, Some("LGTM".into()), env())
            .await
            .unwrap();
        assert_eq!(completed.status, RunStatus::Completed);
        assert!(completed.stage_results[2].output.contains("approved-LGTM"));
    }

    #[test]
    fn legacy_stage_json_deserializes_and_roundtrips() {
        let legacy = json!({
            "id": "rev",
            "name": "审查",
            "type": "code_review",
            "target": "staged",
            "include_ai": true,
            "fail_on_error": true,
            "extra_focus": "check panics",
            "timeout_seconds": 120
        });
        let stage: WorkflowStage = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(stage.kind, "code_review");
        assert_eq!(stage.config.get("target").and_then(Value::as_str), Some("staged"));
        assert_eq!(stage.config.get("fail_on_error").and_then(Value::as_bool), Some(true));
        let roundtrip = serde_json::to_value(&stage).unwrap();
        assert_eq!(roundtrip["type"], "code_review");
        assert_eq!(roundtrip["target"], "staged");
    }
}
