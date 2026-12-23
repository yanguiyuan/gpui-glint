//! Durable multi-stage Workflow management page: visual stage-card pipeline editor
//! with bidirectional JSON source view, checkpoint run inspector, restart recovery,
//! and human approval gate controls.
use super::*;
use crate::workflow::{
    ExecutionEnv, Repository, RunStatus, StageKind, StageStatus, WorkflowRun, WorkflowSpec,
    WorkflowStage,
};
use gpui_glint::components::{PromptEditor, StatusTone};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Workflow,
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarTab {
    Workflows,
    Runs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorMode {
    Visual,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StageType {
    Agent,
    Approval,
    Command,
    Script,
}

impl StageType {
    fn all() -> [Self; 4] {
        [Self::Agent, Self::Approval, Self::Command, Self::Script]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Approval => "人工审批",
            Self::Command => "命令",
            Self::Script => "脚本",
        }
    }

    fn body_label(self) -> &'static str {
        match self {
            Self::Agent => "阶段指令 (Prompt)",
            Self::Approval => "审批提示内容",
            Self::Command => "Shell 命令",
            Self::Script => "JavaScript 编排脚本 (code_mode)",
        }
    }

    fn body_placeholder(self) -> &'static str {
        match self {
            Self::Agent => "描述本阶段目标，可点上方标签插入 {{input}} / {{prev}} …",
            Self::Approval => "向审批人展示需要确认的内容，例如 {{prev}}",
            Self::Command => "例如 cargo test -p glint-workbench",
            Self::Script => "const result = await tools.read_file({path: 'Cargo.toml'}); return result;",
        }
    }
}

pub struct StageDraft {
    stage_type: StageType,
    id: Entity<TextEntry>,
    name: Entity<TextEntry>,
    body: Entity<PromptEditor>,
    external_agent: Entity<TextEntry>,
    model: Entity<TextEntry>,
    cwd: Entity<TextEntry>,
    timeout: Entity<TextEntry>,
}

impl StageDraft {
    fn from_stage(
        stage: &WorkflowStage,
        theme: ThemePreset,
        cx: &mut Context<AgentWorkspace>,
    ) -> Self {
        let (stage_type, body_text, ext_agent, model, cwd, timeout) = match &stage.kind {
            StageKind::Agent {
                prompt,
                external_agent,
                model,
                timeout_seconds,
            } => (
                StageType::Agent,
                prompt.clone(),
                external_agent.clone().unwrap_or_default(),
                model.clone().unwrap_or_default(),
                String::new(),
                timeout_seconds.unwrap_or(240).to_string(),
            ),
            StageKind::Approval { prompt } => (
                StageType::Approval,
                prompt.clone(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
            StageKind::Command {
                command,
                cwd,
                timeout_seconds,
            } => (
                StageType::Command,
                command.clone(),
                String::new(),
                String::new(),
                cwd.clone().unwrap_or_default(),
                timeout_seconds.unwrap_or(120).to_string(),
            ),
            StageKind::Script {
                code,
                timeout_seconds,
            } => (
                StageType::Script,
                code.clone(),
                String::new(),
                String::new(),
                String::new(),
                timeout_seconds.unwrap_or(120).to_string(),
            ),
        };
        let id = cx.new(|cx| TextEntry::new(cx, "stage_id", stage.id.clone()).theme(theme));
        let name = cx.new(|cx| TextEntry::new(cx, "阶段名称", stage.name.clone()).theme(theme));
        let body = cx.new(|cx| {
            let mut editor = PromptEditor::new(cx, stage_type.body_placeholder())
                .min_rows(3)
                .theme(theme);
            editor.set_value(body_text, cx);
            editor
        });
        let external_agent = cx.new(|cx| {
            TextEntry::new(cx, "留空用内置模型，如 claude-code / codex", ext_agent).theme(theme)
        });
        let model = cx.new(|cx| TextEntry::new(cx, "可选：覆盖模型名", model).theme(theme));
        let cwd = cx.new(|cx| TextEntry::new(cx, "留空为项目根目录", cwd).theme(theme));
        let timeout = cx.new(|cx| TextEntry::new(cx, "秒", timeout).theme(theme));
        Self {
            stage_type,
            id,
            name,
            body,
            external_agent,
            model,
            cwd,
            timeout,
        }
    }

    fn new_blank(
        stage_type: StageType,
        index: usize,
        theme: ThemePreset,
        cx: &mut Context<AgentWorkspace>,
    ) -> Self {
        let stage = match stage_type {
            StageType::Agent => WorkflowStage {
                id: format!("agent_{index}"),
                name: format!("Agent 阶段 {index}"),
                kind: StageKind::Agent {
                    prompt: "{{prev}}".into(),
                    external_agent: None,
                    model: None,
                    timeout_seconds: Some(240),
                },
            },
            StageType::Approval => WorkflowStage {
                id: format!("approve_{index}"),
                name: "人工审批".into(),
                kind: StageKind::Approval {
                    prompt: "请确认上一步输出无误后继续：\n\n{{prev}}".into(),
                },
            },
            StageType::Command => WorkflowStage {
                id: format!("cmd_{index}"),
                name: format!("命令阶段 {index}"),
                kind: StageKind::Command {
                    command: "git status -s".into(),
                    cwd: None,
                    timeout_seconds: Some(120),
                },
            },
            StageType::Script => WorkflowStage {
                id: format!("script_{index}"),
                name: format!("脚本阶段 {index}"),
                kind: StageKind::Script {
                    code: "return prevOutput;".into(),
                    timeout_seconds: Some(120),
                },
            },
        };
        Self::from_stage(&stage, theme, cx)
    }

    fn set_theme(&self, theme: ThemePreset, cx: &mut Context<AgentWorkspace>) {
        self.id.update(cx, |e, cx| e.set_theme(theme, cx));
        self.name.update(cx, |e, cx| e.set_theme(theme, cx));
        self.body.update(cx, |e, cx| e.set_theme(theme, cx));
        self.external_agent
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.model.update(cx, |e, cx| e.set_theme(theme, cx));
        self.cwd.update(cx, |e, cx| e.set_theme(theme, cx));
        self.timeout.update(cx, |e, cx| e.set_theme(theme, cx));
    }

    fn to_stage(&self, cx: &App) -> Result<WorkflowStage, String> {
        let id = self.id.read(cx).value().trim().to_owned();
        let name = self.name.read(cx).value().trim().to_owned();
        let body = self.body.read(cx).value().to_owned();
        let timeout_raw = self.timeout.read(cx).value().trim().to_owned();
        let timeout_seconds = if timeout_raw.is_empty() {
            None
        } else {
            let parsed = timeout_raw
                .parse::<u64>()
                .map_err(|_| format!("阶段 `{id}` 的超时秒数必须为正整数"))?;
            Some(parsed.clamp(1, 3600))
        };
        let kind = match self.stage_type {
            StageType::Agent => {
                let ext = self.external_agent.read(cx).value().trim().to_owned();
                let model = self.model.read(cx).value().trim().to_owned();
                StageKind::Agent {
                    prompt: body,
                    external_agent: (!ext.is_empty()).then_some(ext),
                    model: (!model.is_empty()).then_some(model),
                    timeout_seconds,
                }
            }
            StageType::Approval => StageKind::Approval { prompt: body },
            StageType::Command => {
                let cwd = self.cwd.read(cx).value().trim().to_owned();
                StageKind::Command {
                    command: body,
                    cwd: (!cwd.is_empty()).then_some(cwd),
                    timeout_seconds,
                }
            }
            StageType::Script => StageKind::Script {
                code: body,
                timeout_seconds,
            },
        };
        Ok(WorkflowStage { id, name, kind })
    }
}

pub struct State {
    pub workflows: Vec<WorkflowSpec>,
    pub runs: Vec<WorkflowRun>,
    pub selected_workflow: Option<Uuid>,
    pub selected_run: Option<Uuid>,
    pub sidebar_tab: SidebarTab,
    pub view: ViewMode,
    pub editor_mode: EditorMode,
    pub name: Entity<TextEntry>,
    pub description: Entity<TextEntry>,
    pub stage_drafts: Vec<StageDraft>,
    pub stages_json: Entity<PromptEditor>,
    pub run_input: Entity<PromptEditor>,
    pub approval_comment: Entity<TextEntry>,
    pub notice: Option<String>,
    pub notice_is_error: bool,
    notice_dismiss: Option<Task<()>>,
    pub running_tasks: HashMap<Uuid, Task<()>>,
    scroll: ScrollHandle,
    list_scroll: ScrollHandle,
}

impl State {
    pub fn new(
        path: &std::path::Path,
        theme: ThemePreset,
        cx: &mut Context<AgentWorkspace>,
    ) -> Self {
        let repo = Repository::new(path.to_path_buf());
        let recovered = repo.recover_interrupted_runs().unwrap_or(0);
        let workflows = repo.list_workflows().unwrap_or_default();
        let runs = repo.list_runs(50).unwrap_or_default();
        let initial = workflows.first().cloned();
        let selected_workflow = initial.as_ref().map(|w| w.id);
        let init_name = initial.as_ref().map(|w| w.name.clone()).unwrap_or_default();
        let init_desc = initial
            .as_ref()
            .map(|w| w.description.clone())
            .unwrap_or_default();
        let init_stages_vec = initial
            .as_ref()
            .map(|w| w.stages.clone())
            .unwrap_or_default();
        let init_stages_json =
            serde_json::to_string_pretty(&init_stages_vec).unwrap_or_else(|_| "[]".into());
        let stage_drafts = init_stages_vec
            .iter()
            .map(|s| StageDraft::from_stage(s, theme, cx))
            .collect();
        let name = cx.new(|cx| TextEntry::new(cx, "工作流名称", init_name).theme(theme));
        let description =
            cx.new(|cx| TextEntry::new(cx, "简短描述流水线用途", init_desc).theme(theme));
        let stages_json = cx.new(|cx| {
            let mut editor = PromptEditor::new(cx, "JSON 阶段数组…")
                .min_rows(12)
                .theme(theme);
            editor.set_value(init_stages_json, cx);
            editor
        });
        let run_input = cx.new(|cx| {
            PromptEditor::new(cx, "输入本次运行任务说明（将注入 {{input}}）…")
                .min_rows(2)
                .theme(theme)
        });
        let approval_comment = cx.new(|cx| {
            TextEntry::new(cx, "可选：填写审批意见（注入 {{approval_comment}}）", "").theme(theme)
        });
        let notice = (recovered > 0).then(|| {
            format!("检测到 {recovered} 个上次未完成的工作流运行，已标记为「已中断」，可从断点继续。")
        });
        Self {
            workflows,
            runs,
            selected_workflow,
            selected_run: None,
            sidebar_tab: SidebarTab::Workflows,
            view: ViewMode::Workflow,
            editor_mode: EditorMode::Visual,
            name,
            description,
            stage_drafts,
            stages_json,
            run_input,
            approval_comment,
            notice,
            notice_is_error: false,
            notice_dismiss: None,
            running_tasks: HashMap::new(),
            scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
        }
    }

    pub fn set_theme(&self, theme: ThemePreset, cx: &mut Context<AgentWorkspace>) {
        self.name.update(cx, |e, cx| e.set_theme(theme, cx));
        self.description.update(cx, |e, cx| e.set_theme(theme, cx));
        for draft in &self.stage_drafts {
            draft.set_theme(theme, cx);
        }
        self.stages_json.update(cx, |e, cx| e.set_theme(theme, cx));
        self.run_input.update(cx, |e, cx| e.set_theme(theme, cx));
        self.approval_comment
            .update(cx, |e, cx| e.set_theme(theme, cx));
    }

    pub fn status_bar(&self) -> gpui_glint::components::WorkspaceStatusBar {
        let waiting = self
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::WaitingApproval)
            .count();
        let running = self
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::Running)
            .count();
        let mut right = format!("{} 个工作流 · {} 条运行", self.workflows.len(), self.runs.len());
        if running > 0 {
            right.push_str(&format!(" · 运行中 {running}"));
        }
        if waiting > 0 {
            right.push_str(&format!(" · 待审批 {waiting}"));
        }
        gpui_glint::components::WorkspaceStatusBar::text("工作流", right)
    }
}

impl AgentWorkspace {
    pub fn open_workflows(&mut self, cx: &mut Context<Self>) {
        self.set_page(crate::Page::Workflows, cx);
        self.reload_workflows(cx);
        cx.notify();
    }

    fn clear_workflow_notice(&mut self) {
        self.workflow_ui.notice = None;
        self.workflow_ui.notice_is_error = false;
        self.workflow_ui.notice_dismiss = None;
    }

    fn set_workflow_notice(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.workflow_ui.notice = Some(message.into());
        self.workflow_ui.notice_is_error = is_error;
        self.workflow_ui.notice_dismiss = if is_error {
            None
        } else {
            Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if !this.workflow_ui.notice_is_error {
                        this.workflow_ui.notice = None;
                        this.workflow_ui.notice_dismiss = None;
                        cx.notify();
                    }
                });
            }))
        };
    }

    pub fn reload_workflows(&mut self, cx: &mut Context<Self>) {
        let repo = Repository::new(self.path.clone());
        match (repo.list_workflows(), repo.list_runs(50)) {
            (Ok(workflows), Ok(runs)) => {
                self.workflow_ui.workflows = workflows;
                self.workflow_ui.runs = runs;
                if self
                    .workflow_ui
                    .selected_workflow
                    .is_some_and(|id| !self.workflow_ui.workflows.iter().any(|w| w.id == id))
                {
                    let next = self.workflow_ui.workflows.first().map(|w| w.id);
                    self.select_workflow(next, cx);
                }
            }
            (Err(err), _) | (_, Err(err)) => {
                self.set_workflow_notice(format!("加载工作流失败：{err}"), true, cx);
            }
        }
        cx.notify();
    }

    fn load_stages_into_editor(&mut self, stages: &[WorkflowStage], cx: &mut Context<Self>) {
        let theme = self.theme;
        self.workflow_ui.stage_drafts = stages
            .iter()
            .map(|s| StageDraft::from_stage(s, theme, cx))
            .collect();
        let json_str = serde_json::to_string_pretty(stages).unwrap_or_else(|_| "[]".into());
        self.workflow_ui
            .stages_json
            .update(cx, |e, cx| e.set_value(json_str, cx));
    }

    fn collect_editor_stages(&self, cx: &App) -> Result<Vec<WorkflowStage>, String> {
        match self.workflow_ui.editor_mode {
            EditorMode::Visual => self
                .workflow_ui
                .stage_drafts
                .iter()
                .map(|draft| draft.to_stage(cx))
                .collect(),
            EditorMode::Json => {
                let raw = self.workflow_ui.stages_json.read(cx).value();
                serde_json::from_str(raw).map_err(|err| format!("阶段 JSON 解析失败：{err}"))
            }
        }
    }

    fn switch_workflow_editor_mode(&mut self, target: EditorMode, cx: &mut Context<Self>) {
        if self.workflow_ui.editor_mode == target {
            return;
        }
        match target {
            EditorMode::Json => match self.collect_editor_stages(cx) {
                Ok(stages) => {
                    let pretty =
                        serde_json::to_string_pretty(&stages).unwrap_or_else(|_| "[]".into());
                    self.workflow_ui
                        .stages_json
                        .update(cx, |e, cx| e.set_value(pretty, cx));
                    self.workflow_ui.editor_mode = EditorMode::Json;
                    self.clear_workflow_notice();
                }
                Err(err) => self.set_workflow_notice(err, true, cx),
            },
            EditorMode::Visual => match self.collect_editor_stages(cx) {
                Ok(stages) => {
                    let theme = self.theme;
                    self.workflow_ui.stage_drafts = stages
                        .iter()
                        .map(|s| StageDraft::from_stage(s, theme, cx))
                        .collect();
                    self.workflow_ui.editor_mode = EditorMode::Visual;
                    self.clear_workflow_notice();
                }
                Err(err) => {
                    self.set_workflow_notice(
                        format!("无法切回可视化模式，请先修正 JSON 语法：{err}"),
                        true,
                        cx,
                    );
                }
            },
        }
        cx.notify();
    }

    fn add_workflow_stage(&mut self, stage_type: StageType, cx: &mut Context<Self>) {
        let next_idx = self.workflow_ui.stage_drafts.len() + 1;
        let draft = StageDraft::new_blank(stage_type, next_idx, self.theme, cx);
        self.workflow_ui.stage_drafts.push(draft);
        self.workflow_ui.editor_mode = EditorMode::Visual;
        cx.notify();
    }

    fn remove_workflow_stage(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.workflow_ui.stage_drafts.len() {
            self.workflow_ui.stage_drafts.remove(index);
            cx.notify();
        }
    }

    fn move_workflow_stage(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let target = index as isize + delta;
        if target >= 0 && (target as usize) < self.workflow_ui.stage_drafts.len() {
            self.workflow_ui.stage_drafts.swap(index, target as usize);
            cx.notify();
        }
    }

    fn set_stage_draft_type(
        &mut self,
        index: usize,
        stage_type: StageType,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self.workflow_ui.stage_drafts.get_mut(index) {
            draft.stage_type = stage_type;
            cx.notify();
        }
    }

    fn insert_stage_token(&mut self, index: usize, token: &str, cx: &mut Context<Self>) {
        if let Some(draft) = self.workflow_ui.stage_drafts.get(index) {
            draft.body.update(cx, |editor, cx| {
                let mut value = editor.value().to_owned();
                if !value.is_empty() && !value.ends_with([' ', '\n']) {
                    value.push(' ');
                }
                value.push_str(token);
                editor.set_value(value, cx);
            });
            cx.notify();
        }
    }

    fn select_workflow(&mut self, id: Option<Uuid>, cx: &mut Context<Self>) {
        self.workflow_ui.selected_workflow = id;
        self.workflow_ui.view = ViewMode::Workflow;
        self.workflow_ui.sidebar_tab = SidebarTab::Workflows;
        self.clear_workflow_notice();
        let spec = id.and_then(|target| {
            self.workflow_ui
                .workflows
                .iter()
                .find(|w| w.id == target)
                .cloned()
        });
        let (name, desc, stages) = match spec {
            Some(spec) => (spec.name, spec.description, spec.stages),
            None => (String::new(), String::new(), Vec::new()),
        };
        self.workflow_ui
            .name
            .update(cx, |e, cx| e.set_value(name, cx));
        self.workflow_ui
            .description
            .update(cx, |e, cx| e.set_value(desc, cx));
        self.load_stages_into_editor(&stages, cx);
        cx.notify();
    }

    fn select_workflow_run(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.workflow_ui.selected_run = Some(id);
        self.workflow_ui.view = ViewMode::Run;
        self.workflow_ui.sidebar_tab = SidebarTab::Runs;
        self.clear_workflow_notice();
        self.workflow_ui
            .approval_comment
            .update(cx, |e, cx| e.set_value("", cx));
        cx.notify();
    }

    fn apply_workflow_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let spec = match preset {
            "review" => WorkflowSpec::preset_code_review(),
            _ => WorkflowSpec::preset_triage_fix_verify(),
        };
        self.workflow_ui.selected_workflow = None;
        self.workflow_ui.view = ViewMode::Workflow;
        self.workflow_ui.editor_mode = EditorMode::Visual;
        self.workflow_ui
            .name
            .update(cx, |e, cx| e.set_value(spec.name, cx));
        self.workflow_ui
            .description
            .update(cx, |e, cx| e.set_value(spec.description, cx));
        self.load_stages_into_editor(&spec.stages, cx);
        self.set_workflow_notice(
            "已填入工作流模板，可直接调整各阶段卡片后点击右上角「保存工作流」。",
            false,
            cx,
        );
        cx.notify();
    }

    fn save_workflow_form(&mut self, cx: &mut Context<Self>) -> Option<Uuid> {
        let name = self.workflow_ui.name.read(cx).value().trim().to_owned();
        let description = self
            .workflow_ui
            .description
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let stages = match self.collect_editor_stages(cx) {
            Ok(stages) => stages,
            Err(err) => {
                self.set_workflow_notice(err, true, cx);
                cx.notify();
                return None;
            }
        };
        let now = chrono::Local::now();
        let existing = self.workflow_ui.selected_workflow.and_then(|id| {
            self.workflow_ui
                .workflows
                .iter()
                .find(|w| w.id == id)
                .cloned()
        });
        let spec = WorkflowSpec {
            id: existing
                .as_ref()
                .map(|w| w.id)
                .unwrap_or_else(Uuid::new_v4),
            name,
            description,
            project: existing
                .as_ref()
                .and_then(|w| w.project.clone())
                .or_else(|| self.history.active().project.clone()),
            stages,
            created_at: existing.as_ref().map(|w| w.created_at).unwrap_or(now),
            updated_at: now,
        };
        let repo = Repository::new(self.path.clone());
        match repo.save_workflow(&spec) {
            Ok(()) => {
                let saved_id = spec.id;
                self.workflow_ui.selected_workflow = Some(saved_id);
                self.load_stages_into_editor(&spec.stages, cx);
                self.reload_workflows(cx);
                self.set_workflow_notice("工作流已保存。", false, cx);
                cx.notify();
                Some(saved_id)
            }
            Err(err) => {
                self.set_workflow_notice(err, true, cx);
                cx.notify();
                None
            }
        }
    }

    fn delete_selected_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.workflow_ui.selected_workflow else {
            return;
        };
        let repo = Repository::new(self.path.clone());
        match repo.delete_workflow(id) {
            Ok(()) => {
                self.workflow_ui.selected_workflow = None;
                self.reload_workflows(cx);
                let next = self.workflow_ui.workflows.first().map(|w| w.id);
                self.select_workflow(next, cx);
                self.set_workflow_notice("工作流已删除。", false, cx);
            }
            Err(err) => self.set_workflow_notice(err, true, cx),
        }
        cx.notify();
    }

    fn start_selected_workflow(&mut self, cx: &mut Context<Self>) {
        let wf_id = match self.workflow_ui.selected_workflow {
            Some(id) => id,
            None => match self.save_workflow_form(cx) {
                Some(id) => id,
                None => return,
            },
        };
        let Some(spec) = self
            .workflow_ui
            .workflows
            .iter()
            .find(|w| w.id == wf_id)
            .cloned()
        else {
            return;
        };
        let Some(project) = self
            .history
            .active()
            .project
            .clone()
            .or_else(|| spec.project.clone())
        else {
            self.set_workflow_notice("请先在会话页选择一个本地项目目录。", true, cx);
            cx.notify();
            return;
        };
        let input = self.workflow_ui.run_input.read(cx).value().trim().to_owned();
        let run = WorkflowRun::new(&spec, project, input);
        let run_id = run.id;
        let repo = Repository::new(self.path.clone());
        if let Err(err) = repo.save_run(&run) {
            self.set_workflow_notice(err, true, cx);
            cx.notify();
            return;
        }
        self.workflow_ui.runs.insert(0, run.clone());
        self.workflow_ui.selected_run = Some(run_id);
        self.workflow_ui.sidebar_tab = SidebarTab::Runs;
        self.workflow_ui.view = ViewMode::Run;
        self.clear_workflow_notice();
        self.spawn_workflow_execution(run_id, Ok((spec, run)), cx);
    }

    fn resume_workflow_run(
        &mut self,
        run_id: Uuid,
        approved: bool,
        comment: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.clear_workflow_notice();
        self.spawn_workflow_execution(run_id, Err((approved, comment)), cx);
    }

    fn stop_workflow_run(&mut self, run_id: Uuid, cx: &mut Context<Self>) {
        self.workflow_ui.running_tasks.remove(&run_id);
        let repo = Repository::new(self.path.clone());
        if let Ok(Some(mut run)) = repo.get_run(run_id)
            && run.status == RunStatus::Running
        {
            run.status = RunStatus::Interrupted;
            run.updated_at = chrono::Local::now();
            if let Some(stage) = run.stage_results.get_mut(run.current_stage) {
                stage.status = StageStatus::Interrupted;
                stage.error = Some("用户手动暂停了该工作流，可从断点继续执行。".into());
            }
            let _ = repo.save_run(&run);
            self.upsert_workflow_run_in_ui(run);
        }
        cx.notify();
    }

    fn delete_workflow_run_ui(&mut self, run_id: Uuid, cx: &mut Context<Self>) {
        self.workflow_ui.running_tasks.remove(&run_id);
        let repo = Repository::new(self.path.clone());
        let _ = repo.delete_run(run_id);
        self.workflow_ui.runs.retain(|r| r.id != run_id);
        if self.workflow_ui.selected_run == Some(run_id) {
            self.workflow_ui.selected_run = self.workflow_ui.runs.first().map(|r| r.id);
            if self.workflow_ui.selected_run.is_none() {
                self.workflow_ui.view = ViewMode::Workflow;
            }
        }
        cx.notify();
    }

    fn upsert_workflow_run_in_ui(&mut self, updated: WorkflowRun) {
        if let Some(slot) = self
            .workflow_ui
            .runs
            .iter_mut()
            .find(|r| r.id == updated.id)
        {
            *slot = updated;
        } else {
            self.workflow_ui.runs.insert(0, updated);
        }
    }

    fn spawn_workflow_execution(
        &mut self,
        run_id: Uuid,
        mode: Result<(WorkflowSpec, WorkflowRun), (bool, Option<String>)>,
        cx: &mut Context<Self>,
    ) {
        let anchor = self.path.clone();
        let mut provider = self.provider.clone();
        provider.credential_store = Some(anchor.clone());
        let thinking = self.thinking;
        let access = self.access.clone();
        let (update_tx, update_rx) = async_channel::unbounded::<WorkflowRun>();
        let on_update: std::sync::Arc<dyn Fn(WorkflowRun) + Send + Sync> =
            std::sync::Arc::new(move |run| {
                let _ = update_tx.try_send(run);
            });
        let env = ExecutionEnv {
            anchor,
            provider,
            thinking,
            access,
            tool_context: None,
            on_update: Some(on_update),
        };
        let job = provider::Job::start(async move {
            match mode {
                Ok((spec, run)) => crate::workflow::run_from_checkpoint(&spec, run, env).await,
                Err((approved, comment)) => {
                    crate::workflow::resume_run(run_id, approved, comment, env).await
                }
            }
        });
        let job = match job {
            Ok(job) => job,
            Err(err) => {
                self.set_workflow_notice(err, true, cx);
                cx.notify();
                return;
            }
        };
        let task = cx.spawn(async move |weak, cx| {
            let mut result_fut = std::pin::pin!(job.result());
            loop {
                futures_util::select! {
                    update = futures_util::FutureExt::fuse(update_rx.recv()) => {
                        if let Ok(run) = update {
                            let _ = weak.update(cx, |this, cx| {
                                this.upsert_workflow_run_in_ui(run);
                                cx.notify();
                            });
                        }
                    }
                    result = futures_util::FutureExt::fuse(result_fut.as_mut()) => {
                        while let Ok(run) = update_rx.try_recv() {
                            let _ = weak.update(cx, |this, _| {
                                this.upsert_workflow_run_in_ui(run);
                            });
                        }
                        let _ = weak.update(cx, |this, cx| {
                            this.workflow_ui.running_tasks.remove(&run_id);
                            match result {
                                Ok(run) => this.upsert_workflow_run_in_ui(run),
                                Err(err) => this.set_workflow_notice(err, true, cx),
                            }
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        });
        self.workflow_ui.running_tasks.insert(run_id, task);
        cx.notify();
    }

    pub fn workflows_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let p = theme.palette();
        let dark = theme.is_dark();
        let state = &self.workflow_ui;

        let status_tone = |status: RunStatus| match status {
            RunStatus::Running => StatusTone::Accent,
            RunStatus::WaitingApproval | RunStatus::Interrupted => StatusTone::Warning,
            RunStatus::Completed => StatusTone::Success,
            RunStatus::Failed => StatusTone::Danger,
            RunStatus::Pending | RunStatus::Cancelled => StatusTone::Neutral,
        };
        let stage_tone = |status: StageStatus| match status {
            StageStatus::Running => StatusTone::Accent,
            StageStatus::WaitingApproval | StageStatus::Interrupted => StatusTone::Warning,
            StageStatus::Completed => StatusTone::Success,
            StageStatus::Failed | StageStatus::Rejected => StatusTone::Danger,
            StageStatus::Pending => StatusTone::Neutral,
        };
        let stage_type_color = |kind: StageType| match kind {
            StageType::Agent => p.accent,
            StageType::Approval => theme.tokens().warning,
            StageType::Command => p.text,
            StageType::Script => theme.tokens().success,
        };
        let status_pill = |label: &'static str, tone: StatusTone| {
            let color = match tone {
                StatusTone::Accent => p.accent,
                StatusTone::Success => theme.tokens().success,
                StatusTone::Warning => theme.tokens().warning,
                StatusTone::Danger => theme.tokens().danger,
                StatusTone::Neutral => p.text_muted,
            };
            div()
                .flex_shrink_0()
                .px(px(7.))
                .py(px(2.))
                .rounded(px(999.))
                .bg(rgb(p.surface_subtle))
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(color))
                .child(label)
        };

        let waiting_approvals = state
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::WaitingApproval)
            .count();

        // Left sidebar with clean segmented tab toggle: Workflows | Runs
        let sidebar_tab_btn = |id: &'static str, label: String, active: bool, target: SidebarTab| {
            div()
                .id(id)
                .flex_1()
                .h(px(28.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.))
                .when(active, |el| {
                    el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .shadow_xs()
                })
                .when(!active, |el| {
                    el.text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workflow_ui.sidebar_tab = target;
                    if target == SidebarTab::Runs {
                        if this.workflow_ui.selected_run.is_none() {
                            this.workflow_ui.selected_run =
                                this.workflow_ui.runs.first().map(|r| r.id);
                        }
                        if this.workflow_ui.selected_run.is_some() {
                            this.workflow_ui.view = ViewMode::Run;
                        }
                    } else {
                        this.workflow_ui.view = ViewMode::Workflow;
                    }
                    cx.notify();
                }))
        };

        let runs_tab_label = if waiting_approvals > 0 {
            format!("运行记录 · 待批 {waiting_approvals}")
        } else {
            format!("运行记录 ({})", state.runs.len())
        };

        let mut left = div()
            .id("workflow-left-list")
            .w(px(268.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
            .overflow_y_scroll()
            .track_scroll(&state.list_scroll)
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .p(px(3.))
                    .rounded(px(9.))
                    .bg(rgb(p.surface_subtle))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(sidebar_tab_btn(
                        "wf-tab-defs",
                        format!("工作流 ({})", state.workflows.len()),
                        state.sidebar_tab == SidebarTab::Workflows,
                        SidebarTab::Workflows,
                    ))
                    .child(sidebar_tab_btn(
                        "wf-tab-runs",
                        runs_tab_label,
                        state.sidebar_tab == SidebarTab::Runs,
                        SidebarTab::Runs,
                    )),
            );

        match state.sidebar_tab {
            SidebarTab::Workflows => {
                left = left.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child("已保存流水线"),
                        )
                        .child(
                            Button::new("＋ 新建")
                                .size(ButtonSize::Mini)
                                .kind(ButtonKind::Tinted)
                                .theme(theme)
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.select_workflow(None, cx)),
                                ),
                        ),
                );
                let mut wf_list = div().flex().flex_col().gap_1();
                for (idx, wf) in state.workflows.iter().enumerate() {
                    let wf_id = wf.id;
                    let active =
                        state.view == ViewMode::Workflow && state.selected_workflow == Some(wf_id);
                    wf_list = wf_list.child(
                        div()
                            .id(("wf-item", idx))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .when(active, |s| {
                                s.bg(rgb(p.accent_tint))
                                    .border_1()
                                    .border_color(rgb(p.border))
                            })
                            .when(!active, |s| s.hover(|h| h.bg(rgb(p.surface_subtle))))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(wf.name.clone()),
                            )
                            .when(!wf.description.trim().is_empty(), |card| {
                                card.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(wf.description.clone()),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!(
                                        "{} 个阶段 · {}",
                                        wf.stages.len(),
                                        wf.updated_at.format("%m-%d %H:%M")
                                    )),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_workflow(Some(wf_id), cx);
                            })),
                    );
                }
                if state.workflows.is_empty() {
                    wf_list = wf_list.child(
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("还没有保存的工作流"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("从预设模板起步，或直接在右侧添加阶段卡片。"),
                            )
                            .child(
                                Button::new("套用：排查→审批→修复→验证")
                                    .size(ButtonSize::Mini)
                                    .kind(ButtonKind::Tinted)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_workflow_preset("triage", cx)
                                    })),
                            ),
                    );
                }
                left = left.child(wf_list);
            }
            SidebarTab::Runs => {
                left = left.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child("检查点历史"),
                        )
                        .child(
                            div()
                                .id("wf-refresh")
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.text_color(rgb(p.text)))
                                .child("刷新")
                                .on_click(cx.listener(|this, _, _, cx| this.reload_workflows(cx))),
                        ),
                );
                let mut run_list = div().flex().flex_col().gap_1();
                for (idx, run) in state.runs.iter().enumerate() {
                    let run_id = run.id;
                    let active = state.view == ViewMode::Run && state.selected_run == Some(run_id);
                    let done_count = run
                        .stage_results
                        .iter()
                        .filter(|s| s.status == StageStatus::Completed)
                        .count();
                    run_list = run_list.child(
                        div()
                            .id(("wf-run-item", idx))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .when(active, |s| {
                                s.bg(rgb(p.accent_tint))
                                    .border_1()
                                    .border_color(rgb(p.border))
                            })
                            .when(!active, |s| s.hover(|h| h.bg(rgb(p.surface_subtle))))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(run.workflow_name.clone()),
                                    )
                                    .child(status_pill(
                                        run.status.label(),
                                        status_tone(run.status),
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!(
                                        "进度 {done_count}/{} · {}",
                                        run.stage_results.len(),
                                        run.updated_at.format("%m-%d %H:%M")
                                    )),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_workflow_run(run_id, cx);
                            })),
                    );
                }
                if state.runs.is_empty() {
                    run_list = run_list.child(
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("暂无运行记录。启动一个工作流后，每个阶段的检查点都会实时持久化在这里。"),
                    );
                }
                left = left.child(run_list);
            }
        }

        // Right detail panel
        let mut right = div()
            .id("workflow-detail")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .p_6()
            .flex()
            .flex_col()
            .gap_4();

        let notice_toast = state.notice.as_ref().map(|notice| {
            use gpui::ColorExt as _;
            let is_error = state.notice_is_error;
            let accent = if is_error {
                theme.tokens().danger
            } else {
                p.accent
            };
            div()
                .absolute()
                .bottom_4()
                .right_6()
                .max_w(px(460.))
                .px_3p5()
                .py_2p5()
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(accent).opacity(0.45))
                .bg(rgb(p.panel))
                .shadow_lg()
                .occlude()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(7.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(accent)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(notice.clone()),
                        ),
                )
                .child(
                    div()
                        .id("wf-notice-close")
                        .flex_shrink_0()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .child("×")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_workflow_notice();
                            cx.notify();
                        })),
                )
        });

        match state.view {
            ViewMode::Workflow => {
                let has_selected = state.selected_workflow.is_some();
                let project_label = self
                    .history
                    .active()
                    .project
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "未选择项目（请先在会话页打开项目）".into());

                let mode_pill = |id: &'static str, label: &'static str, target: EditorMode| {
                    let active = state.editor_mode == target;
                    div()
                        .id(id)
                        .px(px(10.))
                        .h(px(26.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .when(active, |el| {
                            el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                        })
                        .when(!active, |el| {
                            el.text_color(rgb(p.text_muted))
                                .hover(|s| s.text_color(rgb(p.text)))
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_workflow_editor_mode(target, cx)
                        }))
                };

                // Sticky top header with Save / Templates / Visual-JSON switcher
                right = right.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(if has_selected {
                                            "编辑工作流"
                                        } else {
                                            "新建持久化工作流"
                                        }),
                                )
                                .child(
                                    div()
                                        .p(px(2.))
                                        .rounded(px(8.))
                                        .bg(rgb(p.surface_subtle))
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(mode_pill(
                                            "wf-mode-visual",
                                            "可视化编排",
                                            EditorMode::Visual,
                                        ))
                                        .child(mode_pill(
                                            "wf-mode-json",
                                            "JSON 源码",
                                            EditorMode::Json,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("模板：排查→审批→修复→验证")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_workflow_preset("triage", cx)
                                        })),
                                )
                                .child(
                                    Button::new("模板：变更审查")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_workflow_preset("review", cx)
                                        })),
                                )
                                .when(has_selected, |row| {
                                    row.child(
                                        Button::new("删除")
                                            .size(ButtonSize::Small)
                                            .kind(ButtonKind::Plain)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.delete_selected_workflow(cx)
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("保存工作流")
                                        .size(ButtonSize::Small)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_workflow_form(cx);
                                        })),
                                ),
                        ),
                );

                // Metadata card (Name + Description)
                right = right.child(
                    div()
                        .p_4()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(260.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("工作流名称"),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.workspace))
                                        .child(state.name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("用途描述"),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.workspace))
                                        .child(state.description.clone()),
                                ),
                        ),
                );

                // Horizontal pipeline topology strip
                if !state.stage_drafts.is_empty() && state.editor_mode == EditorMode::Visual {
                    let mut strip = div()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface_subtle))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2();
                    for (idx, draft) in state.stage_drafts.iter().enumerate() {
                        if idx > 0 {
                            strip = strip.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("→"),
                            );
                        }
                        let title = {
                            let val = draft.name.read(cx).value().trim().to_owned();
                            if val.is_empty() {
                                format!("阶段 {}", idx + 1)
                            } else {
                                val
                            }
                        };
                        let badge_color = stage_type_color(draft.stage_type);
                        strip = strip.child(
                            div()
                                .px_2()
                                .py(px(4.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(badge_color))
                                        .child(format!("{}", idx + 1)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(badge_color))
                                        .child(draft.stage_type.label()),
                                ),
                        );
                    }
                    right = right.child(strip);
                }

                // Stage editor body: Visual Cards OR JSON Source
                match state.editor_mode {
                    EditorMode::Visual => {
                        let stage_ids: Vec<String> = state
                            .stage_drafts
                            .iter()
                            .map(|d| d.id.read(cx).value().trim().to_owned())
                            .collect();
                        let total_stages = state.stage_drafts.len();
                        let mut cards = div().flex().flex_col().gap_3();

                        for (idx, draft) in state.stage_drafts.iter().enumerate() {
                            let st = draft.stage_type;
                            let type_color = stage_type_color(st);
                            let mut type_bar = div()
                                .p(px(2.))
                                .rounded(px(7.))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .items_center()
                                .gap(px(2.));
                            for candidate in StageType::all() {
                                let selected = candidate == st;
                                type_bar = type_bar.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "wf-stage-{idx}-type-{}",
                                            candidate.label()
                                        )))
                                        .px(px(8.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .when(selected, |el| {
                                            el.bg(if dark {
                                                rgb(p.panel)
                                            } else {
                                                rgb(p.surface)
                                            })
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(stage_type_color(candidate)))
                                        })
                                        .when(!selected, |el| {
                                            el.text_color(rgb(p.text_muted))
                                                .hover(|s| s.text_color(rgb(p.text)))
                                        })
                                        .child(candidate.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_stage_draft_type(idx, candidate, cx);
                                        })),
                                );
                            }

                            let mut token_chips = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.text_muted))
                                        .child("点击插入变量："),
                                );
                            let mut tokens = vec![
                                "{{input}}".to_owned(),
                                "{{prev}}".to_owned(),
                                "{{approval_comment}}".to_owned(),
                            ];
                            for prev_id in stage_ids.iter().take(idx) {
                                if !prev_id.is_empty() {
                                    tokens.push(format!("{{{{stages.{prev_id}}}}}"));
                                }
                            }
                            for (t_idx, token) in tokens.into_iter().enumerate() {
                                let token_click = token.clone();
                                token_chips = token_chips.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "wf-stage-{idx}-tok-{t_idx}"
                                        )))
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface_subtle))
                                        .cursor_pointer()
                                        .font_family("monospace")
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.accent))
                                        .hover(|s| s.bg(rgb(p.accent_tint)))
                                        .child(token)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.insert_stage_token(idx, &token_click, cx);
                                        })),
                                );
                            }

                            let mut card = div()
                                .p_4()
                                .rounded(px(12.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .px(px(7.))
                                                        .py(px(2.))
                                                        .rounded(px(6.))
                                                        .bg(rgb(p.surface_subtle))
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(type_color))
                                                        .child(format!("阶段 {:02}", idx + 1)),
                                                )
                                                .child(type_bar),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .when(idx > 0, |row| {
                                                    row.child(
                                                        Button::new("↑")
                                                            .size(ButtonSize::Mini)
                                                            .kind(ButtonKind::Plain)
                                                            .theme(theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.move_workflow_stage(
                                                                        idx, -1, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                })
                                                .when(idx + 1 < total_stages, |row| {
                                                    row.child(
                                                        Button::new("↓")
                                                            .size(ButtonSize::Mini)
                                                            .kind(ButtonKind::Plain)
                                                            .theme(theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.move_workflow_stage(
                                                                        idx, 1, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                })
                                                .child(
                                                    Button::new("移除")
                                                        .size(ButtonSize::Mini)
                                                        .kind(ButtonKind::Plain)
                                                        .theme(theme)
                                                        .render()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.remove_workflow_stage(idx, cx);
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(180.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("阶段名称"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .child(draft.name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(140.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("阶段 ID"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.id.clone()),
                                                ),
                                        )
                                        .when(st != StageType::Approval, |row| {
                                            row.child(
                                                div()
                                                    .w(px(90.))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.text_muted))
                                                            .child("超时(秒)"),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded(px(7.))
                                                            .border_1()
                                                            .border_color(rgb(p.border))
                                                            .bg(rgb(p.workspace))
                                                            .child(draft.timeout.clone()),
                                                    ),
                                            )
                                        }),
                                );

                            if st == StageType::Agent {
                                card = card.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(180.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("外部代理 ID（可选，留空用内置模型）"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.external_agent.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(200.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("指定模型（可选）"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.model.clone()),
                                                ),
                                        ),
                                );
                            } else if st == StageType::Command {
                                card = card.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .child("工作目录（可选，留空为项目根目录）"),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .py_1()
                                                .rounded(px(7.))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .bg(rgb(p.workspace))
                                                .font_family("monospace")
                                                .child(draft.cwd.clone()),
                                        ),
                                );
                            }

                            card = card.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text_muted))
                                                    .child(st.body_label()),
                                            )
                                            .child(token_chips),
                                    )
                                    .child(
                                        div()
                                            .p_2()
                                            .rounded(px(8.))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .bg(rgb(p.workspace))
                                            .when(
                                                matches!(
                                                    st,
                                                    StageType::Command | StageType::Script
                                                ),
                                                |el| el.font_family("monospace"),
                                            )
                                            .child(draft.body.clone()),
                                    ),
                            );
                            cards = cards.child(card);
                        }

                        // Add-stage bar
                        cards = cards.child(
                            div()
                                .p_3()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .child("添加阶段："),
                                )
                                .children(StageType::all().into_iter().map(|st| {
                                    Button::new(format!("＋ {}", st.label()))
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.add_workflow_stage(st, cx);
                                        }))
                                })),
                        );
                        right = right.child(cards);
                    }
                    EditorMode::Json => {
                        right = right.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("阶段 JSON 源码（切换回「可视化编排」自动同步）"),
                                )
                                .child(
                                    div()
                                        .p_2()
                                        .rounded(px(10.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                        .overflow_hidden()
                                        .font_family("monospace")
                                        .child(state.stages_json.clone()),
                                ),
                        );
                    }
                }

                // Launch card (also allows save-and-run if unsaved!)
                right = right.child(
                    div()
                        .mt_1()
                        .p_4()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("启动运行"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("目标项目：{project_label}")),
                                ),
                        )
                        .child(
                            div()
                                .p_2()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.workspace))
                                .child(state.run_input.clone()),
                        )
                        .child(
                            div().flex().items_center().gap_2().child(
                                Button::new(if has_selected {
                                    "立即运行工作流"
                                } else {
                                    "保存并运行工作流"
                                })
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_selected_workflow(cx)
                                })),
                            ),
                        ),
                );
            }
            ViewMode::Run => {
                if let Some(run) = state
                    .selected_run
                    .and_then(|id| state.runs.iter().find(|r| r.id == id))
                    .cloned()
                {
                    let run_id = run.id;
                    let is_running = run.status == RunStatus::Running;
                    let waiting_approval = run.status == RunStatus::WaitingApproval;
                    let can_resume = run.status.can_resume();
                    right = right
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(16.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(run.workflow_name.clone()),
                                        )
                                        .child(status_pill(
                                            run.status.label(),
                                            status_tone(run.status),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(is_running, |row| {
                                            row.child(
                                                Button::new("暂停并保存断点")
                                                    .size(ButtonSize::Small)
                                                    .kind(ButtonKind::Glass)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.stop_workflow_run(run_id, cx)
                                                    })),
                                            )
                                        })
                                        .when(can_resume, |row| {
                                            row.child(
                                                Button::new("从断点继续执行")
                                                    .size(ButtonSize::Small)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.resume_workflow_run(
                                                            run_id, true, None, cx,
                                                        )
                                                    })),
                                            )
                                        })
                                        .when(!is_running, |row| {
                                            row.child(
                                                Button::new("删除记录")
                                                    .size(ButtonSize::Small)
                                                    .kind(ButtonKind::Plain)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.delete_workflow_run_ui(run_id, cx)
                                                    })),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "项目：{} · 运行 ID：{}",
                                    run.project.display(),
                                    run.id
                                )),
                        );

                    if !run.input.trim().is_empty() {
                        right = right.child(
                            div()
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_muted))
                                        .child("输入参数 ({{input}})"),
                                )
                                .child(div().text_size(px(12.5)).child(run.input.clone())),
                        );
                    }

                    if waiting_approval
                        && let Some(gate) = run.stage_results.get(run.current_stage)
                    {
                        right = right.child(
                            div()
                                .debug_selector(|| "workflow-approval-card".into())
                                .p_4()
                                .rounded(px(12.))
                                .border_1()
                                .border_color(rgb(p.accent))
                                .bg(rgb(p.accent_tint))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("人工审批暂停点：{}", gate.stage_name)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .whitespace_normal()
                                        .child(gate.output.clone()),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                        .child(state.approval_comment.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            Button::new("批准并继续")
                                                .theme(theme)
                                                .render()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let comment = this
                                                        .workflow_ui
                                                        .approval_comment
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_owned();
                                                    this.resume_workflow_run(
                                                        run_id,
                                                        true,
                                                        (!comment.is_empty()).then_some(comment),
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new("拒绝并终止")
                                                .kind(ButtonKind::Glass)
                                                .theme(theme)
                                                .render()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let comment = this
                                                        .workflow_ui
                                                        .approval_comment
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_owned();
                                                    this.resume_workflow_run(
                                                        run_id,
                                                        false,
                                                        (!comment.is_empty()).then_some(comment),
                                                        cx,
                                                    );
                                                })),
                                        ),
                                ),
                        );
                    }

                    let mut stages_col = div().flex().flex_col().gap_3();
                    for (idx, stage) in run.stage_results.iter().enumerate() {
                        let elapsed = if stage.elapsed_ms > 0 {
                            format!(" · {:.1}s", stage.elapsed_ms as f64 / 1000.)
                        } else {
                            String::new()
                        };
                        let mut card = div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!(
                                                        "{}. {} ({})",
                                                        idx + 1,
                                                        stage.stage_name,
                                                        stage.stage_id
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(p.text_muted))
                                                    .child(format!(
                                                        "{}{elapsed}",
                                                        stage.kind_label
                                                    )),
                                            ),
                                    )
                                    .child(status_pill(
                                        stage.status.label(),
                                        stage_tone(stage.status),
                                    )),
                            );
                        if let Some(comment) = &stage.approval_comment {
                            card = card.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.accent))
                                    .child(format!("审批意见：{comment}")),
                            );
                        }
                        if let Some(err) = &stage.error {
                            card = card.child(
                                div()
                                    .p_2()
                                    .rounded(px(6.))
                                    .bg(rgb(p.surface_subtle))
                                    .text_size(px(12.))
                                    .text_color(rgb(theme.tokens().danger))
                                    .child(err.clone()),
                            );
                        }
                        if !stage.output.trim().is_empty() {
                            let preview: String = stage.output.chars().take(4000).collect();
                            card = card.child(
                                div()
                                    .p_2()
                                    .rounded(px(6.))
                                    .bg(rgb(p.surface_subtle))
                                    .font_family("monospace")
                                    .text_size(px(11.5))
                                    .whitespace_normal()
                                    .child(preview),
                            );
                        }
                        stages_col = stages_col.child(card);
                    }
                    right = right.child(stages_col);
                } else {
                    right = right.child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(p.text_muted))
                            .child("请从左侧选择一个工作流运行记录查看检查点详情。"),
                    );
                }
            }
        }

        let right_pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(right)
            .when_some(notice_toast, |pane, toast| pane.child(toast));

        div().size_full().flex().child(left).child(right_pane)
    }
}
