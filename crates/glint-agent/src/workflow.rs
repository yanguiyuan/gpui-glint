//! Durable multi-stage workflow engine with SQLite checkpoints, human approval gates,
//! restart recovery, and mixed built-in / external AgentDriver / script / command stages.
use crate::{
    database, external_agent, provider,
    tools::{AccessMode, ToolCall, ToolContext},
};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StageKind {
    Agent {
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        external_agent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Script {
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Command {
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Approval {
        prompt: String,
    },
}

impl StageKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Agent {
                external_agent: Some(_),
                ..
            } => "外部代理",
            Self::Agent { .. } => "Agent",
            Self::Script { .. } => "脚本 (code_mode)",
            Self::Command { .. } => "命令",
            Self::Approval { .. } => "人工审批",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStage {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: StageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<(f32, f32)>,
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
            let sid = stage.id.trim();
            if sid.is_empty() || sid.chars().any(|c| c.is_whitespace() || c == '.') {
                return Err(format!("第 {} 个阶段 ID 无效（不能包含空白或点号）", idx + 1));
            }
            if !seen.insert(sid.to_owned()) {
                return Err(format!("阶段 ID `{sid}` 重复"));
            }
            if stage.name.trim().is_empty() {
                return Err(format!("阶段 `{sid}` 缺少名称"));
            }
            match &stage.kind {
                StageKind::Agent { prompt, .. } if prompt.trim().is_empty() => {
                    return Err(format!("Agent 阶段 `{sid}` 缺少 prompt"));
                }
                StageKind::Script { code, .. } if code.trim().is_empty() => {
                    return Err(format!("脚本阶段 `{sid}` 缺少 code"));
                }
                StageKind::Command { command, .. } if command.trim().is_empty() => {
                    return Err(format!("命令阶段 `{sid}` 缺少 command"));
                }
                StageKind::Approval { prompt } if prompt.trim().is_empty() => {
                    return Err(format!("审批阶段 `{sid}` 缺少说明 prompt"));
                }
                _ => {}
            }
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
                WorkflowStage {
                    id: "triage".into(),
                    name: "问题排查与方案设计".into(),
                    kind: StageKind::Agent {
                        prompt: "针对以下任务排查相关代码并给出明确修改方案（本阶段只读分析，不要修改文件）：\n\n{{input}}".into(),
                        external_agent: None,
                        model: None,
                        timeout_seconds: Some(180),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "approve_plan".into(),
                    name: "人工审批修改方案".into(),
                    kind: StageKind::Approval {
                        prompt: "请审阅上一步的排查结论与修改方案，确认无误后点击批准继续实施：\n\n{{prev}}".into(),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "implement".into(),
                    name: "执行代码修改".into(),
                    kind: StageKind::Agent {
                        prompt: "严格按照已批准方案实施代码改动。\n原始需求：{{input}}\n排查方案：{{stages.triage}}\n人工审批意见：{{approval_comment}}".into(),
                        external_agent: None,
                        model: None,
                        timeout_seconds: Some(300),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "verify".into(),
                    name: "运行构建与检查".into(),
                    kind: StageKind::Command {
                        command: "git status -s".into(),
                        cwd: None,
                        timeout_seconds: Some(120),
                    },
                    position: None,
                },
            ],
            created_at: now,
            updated_at: now,
        }
    }

    pub fn preset_code_review() -> Self {
        let now = Local::now();
        Self {
            id: Uuid::new_v4(),
            name: "变更检查与审查流水线".into(),
            description: "收集当前 Git Diff，由 Agent 进行风险审查并输出结论。".into(),
            project: None,
            start_position: None,
            stages: vec![
                WorkflowStage {
                    id: "diff".into(),
                    name: "采集工作区变更".into(),
                    kind: StageKind::Command {
                        command: "git status -s && git diff --stat".into(),
                        cwd: None,
                        timeout_seconds: Some(30),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "review".into(),
                    name: "Agent 代码审查".into(),
                    kind: StageKind::Agent {
                        prompt: "请结合以下变更摘要检查潜在 Bug、回归风险和缺失测试：\n{{prev}}\n补充关注点：{{input}}".into(),
                        external_agent: None,
                        model: None,
                        timeout_seconds: Some(240),
                    },
                    position: None,
                },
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
                kind_label: stage.kind.label().to_owned(),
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

pub fn render_template(template: &str, run: &WorkflowRun) -> String {
    let mut rendered = template
        .replace("{{input}}", &run.input)
        .replace("{{prev}}", run.last_output())
        .replace("{{approval_comment}}", run.last_approval_comment());
    for res in &run.stage_results {
        let token = format!("{{{{stages.{}}}}}", res.stage_id);
        if rendered.contains(&token) {
            rendered = rendered.replace(&token, &res.output);
        }
    }
    rendered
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
        let all = self.list_workflows()?;
        if let Ok(id) = Uuid::parse_str(trimmed)
            && let Some(found) = all.iter().find(|w| w.id == id)
        {
            return Ok(Some(found.clone()));
        }
        Ok(all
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
    fn notify(&self, run: &WorkflowRun) {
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
                kind_label: stage.kind.label().to_owned(),
                status: StageStatus::Pending,
                output: String::new(),
                error: None,
                approval_comment: None,
                started_at: None,
                finished_at: None,
                elapsed_ms: 0,
            });
        }

        if let StageKind::Approval { prompt } = &stage.kind {
            let rendered = render_template(prompt, &run);
            let slot = &mut run.stage_results[idx];
            slot.status = StageStatus::WaitingApproval;
            slot.output = rendered;
            slot.error = None;
            slot.started_at = Some(Local::now());
            run.status = RunStatus::WaitingApproval;
            run.updated_at = Local::now();
            repo.save_run(&run)?;
            env.notify(&run);
            return Ok(run);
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
            Ok(output) => {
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
) -> Result<String, String> {
    let stage_context = build_stage_tool_context(run, env);
    match &stage.kind {
        StageKind::Command {
            command,
            cwd,
            timeout_seconds,
        } => {
            let rendered_cmd = render_template(command, run);
            let mut args = json!({
                "command": rendered_cmd,
                "timeout_seconds": timeout_seconds.unwrap_or(120),
                "background": false,
            });
            if let Some(cwd) = cwd {
                args["cwd"] = json!(render_template(cwd, run));
            }
            let call_id = format!("wf:{}:{}", run.id, stage.id);
            let raw = crate::command_runner::run(&stage_context, &args, &call_id).await?;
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
                Ok(combined)
            } else {
                let err = parsed["error"].as_str().unwrap_or("命令执行失败");
                Err(format!("{err}\n{combined}").trim().to_owned())
            }
        }
        StageKind::Script {
            code,
            timeout_seconds,
        } => {
            let stages_map: serde_json::Map<String, Value> = run
                .stage_results
                .iter()
                .map(|r| (r.stage_id.clone(), Value::String(r.output.clone())))
                .collect();
            let preamble = format!(
                "const workflowInput = {};\nconst prevOutput = {};\nconst stages = {};\n",
                serde_json::to_string(&run.input).unwrap_or_else(|_| "\"\"".into()),
                serde_json::to_string(run.last_output()).unwrap_or_else(|_| "\"\"".into()),
                Value::Object(stages_map),
            );
            let full_code = format!("{preamble}\n{}", render_template(code, run));
            let call = ToolCall {
                id: format!("wf:{}:{}", run.id, stage.id),
                name: "code_mode".into(),
                arguments: json!({
                    "code": full_code,
                    "timeout_seconds": timeout_seconds.unwrap_or(120),
                }),
            };
            let outcome = crate::code_mode::execute(&stage_context, &call).await;
            if outcome.success {
                Ok(outcome.result)
            } else {
                Err(outcome.result)
            }
        }
        StageKind::Agent {
            prompt,
            external_agent: ext_id,
            model,
            timeout_seconds,
        } => {
            let rendered_prompt = render_template(prompt, run);
            if let Some(agent_id) = ext_id.as_deref().filter(|s| !s.trim().is_empty()) {
                let catalog =
                    external_agent::ExternalAgentCatalog::load(&external_agent::config_path(
                        &env.anchor,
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
                        model: model.clone(),
                        cwd: run.project.clone(),
                        access: env.access.clone(),
                        events,
                        timeout,
                    })
                    .await?;
                return Ok(completion.text);
            }

            let mut cfg = env.provider.clone();
            if let Some(m) = model.as_deref().filter(|s| !s.trim().is_empty()) {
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
                        run.workflow_name,
                        stage.name,
                        run.project.display()
                    )
                }),
                json!({"role": "user", "content": rendered_prompt}),
            ];
            let request = provider::Request::start_with_tools(
                cfg,
                key,
                messages,
                env.thinking,
                Some(stage_context),
                crate::model::ToolBudgetSettings::default(),
            )?;
            let timeout = Duration::from_secs(timeout_seconds.unwrap_or(300));
            let completion = tokio::time::timeout(timeout, request.response())
                .await
                .map_err(|_| format!("Agent 阶段 `{}` 执行超时", stage.name))??;
            Ok(completion.text)
        }
        StageKind::Approval { .. } => Ok(String::new()),
    }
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
                    "stages": w.stages.iter().map(|s| json!({"id": s.id, "name": s.name, "type": s.kind.label()})).collect::<Vec<_>>(),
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
                WorkflowStage {
                    id: "step1".into(),
                    name: "输出问候".into(),
                    kind: StageKind::Command {
                        command: "echo hello-{{input}}".into(),
                        cwd: None,
                        timeout_seconds: Some(15),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "gate".into(),
                    name: "人工确认".into(),
                    kind: StageKind::Approval {
                        prompt: "确认输出：{{stages.step1}}".into(),
                    },
                    position: None,
                },
                WorkflowStage {
                    id: "step2".into(),
                    name: "后续步骤".into(),
                    kind: StageKind::Command {
                        command: "echo approved-{{approval_comment}}".into(),
                        cwd: None,
                        timeout_seconds: Some(15),
                    },
                    position: None,
                },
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
        // WaitingApproval run stays intact across restart!
        assert_eq!(
            repo.get_run(paused.id).unwrap().unwrap().status,
            RunStatus::WaitingApproval
        );

        // Phase 2: approve gate and resume to completion.
        let done = resume_run(paused.id, true, Some("LGTM".into()), env())
            .await
            .unwrap();
        assert_eq!(done.status, RunStatus::Completed);
        assert_eq!(done.current_stage, 3);
        assert!(done.stage_results[2].output.contains("approved-LGTM"));
    }
}
