//! Durable multi-stage Workflow management page backed by the UE-style `BlueprintGraph`
//! node editor, a side Details inspector, live execution blueprint visualization,
//! checkpoint run inspector, restart recovery, and human approval gate controls.
use super::*;
use crate::workflow::{
    ExecutionEnv, Repository, RunStatus, StageKind, StageStatus, WorkflowRun, WorkflowSpec,
    WorkflowStage,
};
use gpui_glint::components::{BlueprintEvent, BlueprintGraph, PromptEditor, StatusTone};
use std::collections::HashMap;

mod blueprint_bridge;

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
pub(super) enum StageType {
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
    pub(super) key: String,
    pub(super) position: Option<(f32, f32)>,
    pub(super) stage_type: StageType,
    pub(super) id: Entity<TextEntry>,
    pub(super) name: Entity<TextEntry>,
    pub(super) body: Entity<PromptEditor>,
    pub(super) external_agent: Entity<TextEntry>,
    pub(super) model: Entity<TextEntry>,
    pub(super) cwd: Entity<TextEntry>,
    pub(super) timeout: Entity<TextEntry>,
}

impl StageDraft {
    fn from_stage(
        stage: &WorkflowStage,
        key: String,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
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
                .min_rows(4)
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
            key,
            position: stage.position,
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
        key: String,
        position: Option<(f32, f32)>,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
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
                position,
            },
            StageType::Approval => WorkflowStage {
                id: format!("approve_{index}"),
                name: "人工审批".into(),
                kind: StageKind::Approval {
                    prompt: "请确认上一步输出无误后继续：\n\n{{prev}}".into(),
                },
                position,
            },
            StageType::Command => WorkflowStage {
                id: format!("cmd_{index}"),
                name: format!("命令阶段 {index}"),
                kind: StageKind::Command {
                    command: "git status -s".into(),
                    cwd: None,
                    timeout_seconds: Some(120),
                },
                position,
            },
            StageType::Script => WorkflowStage {
                id: format!("script_{index}"),
                name: format!("脚本阶段 {index}"),
                kind: StageKind::Script {
                    code: "return prevOutput;".into(),
                    timeout_seconds: Some(120),
                },
                position,
            },
        };
        Self::from_stage(&stage, key, theme, cx)
    }

    fn set_theme(&self, theme: ThemePreset, cx: &mut Context<WorkflowView>) {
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
        Ok(WorkflowStage {
            id,
            name,
            kind,
            position: self.position,
        })
    }
}

pub enum WorkflowViewEvent {
    RequestExecution {
        run_id: Uuid,
        mode: Result<(WorkflowSpec, WorkflowRun), (bool, Option<String>)>,
    },
}

pub struct WorkflowView {
    pub(super) anchor: PathBuf,
    pub(super) theme: ThemePreset,
    pub(super) active_project: Option<PathBuf>,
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
    pub blueprint: Entity<BlueprintGraph>,
    pub run_blueprint: Entity<BlueprintGraph>,
    pub(super) start_position: Option<(f32, f32)>,
    pub(super) selected_node_id: Option<String>,
    pub(super) selected_run_stage: Option<usize>,
    pub(super) next_draft_seq: usize,
    pub notice: Option<String>,
    pub notice_is_error: bool,
    notice_dismiss: Option<Task<()>>,
    pub running_tasks: HashMap<Uuid, Task<()>>,
    _blueprint_subscriptions: Vec<Subscription>,
    scroll: ScrollHandle,
    inspector_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
}

impl gpui::EventEmitter<WorkflowViewEvent> for WorkflowView {}

impl WorkflowView {
    pub fn new(
        path: &std::path::Path,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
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
        let init_start_pos = initial.as_ref().and_then(|w| w.start_position);
        let init_stages_vec = initial
            .as_ref()
            .map(|w| w.stages.clone())
            .unwrap_or_default();
        let init_stages_json =
            serde_json::to_string_pretty(&init_stages_vec).unwrap_or_else(|_| "[]".into());
        let mut next_draft_seq = 1usize;
        let stage_drafts: Vec<StageDraft> = init_stages_vec
            .iter()
            .map(|s| {
                let key = format!("stage_node_{next_draft_seq}");
                next_draft_seq += 1;
                StageDraft::from_stage(s, key, theme, cx)
            })
            .collect();
        let initial_selected_node = stage_drafts
            .first()
            .map(|d| d.key.clone())
            .or_else(|| Some(blueprint_bridge::START_NODE_ID.to_owned()));

        let name = cx.new(|cx| TextEntry::new(cx, "工作流名称", init_name.clone()).theme(theme));
        let description =
            cx.new(|cx| TextEntry::new(cx, "简短描述流水线用途", init_desc).theme(theme));
        let stages_json = cx.new(|cx| {
            let mut editor = PromptEditor::new(cx, "JSON 阶段数组…")
                .min_rows(16)
                .theme(theme);
            editor.set_value(init_stages_json, cx);
            editor
        });
        let run_input = cx.new(|cx| {
            PromptEditor::new(cx, "输入本次运行任务说明（将注入 {{input}}）…")
                .min_rows(3)
                .theme(theme)
        });
        let approval_comment = cx.new(|cx| {
            TextEntry::new(cx, "可选：填写审批意见（注入 {{approval_comment}}）", "").theme(theme)
        });

        let blueprint = cx.new(|cx| {
            let mut graph = BlueprintGraph::new(cx);
            graph.set_theme(theme, cx);
            graph.set_templates(blueprint_bridge::node_templates(), cx);
            graph
        });
        let run_blueprint = cx.new(|cx| {
            let mut graph = BlueprintGraph::new(cx);
            graph.set_theme(theme, cx);
            graph.set_read_only(true, cx);
            graph
        });

        let bp_sub = cx.subscribe(&blueprint, |this, _, event: &BlueprintEvent, cx| {
            this.handle_blueprint_event(event.clone(), cx);
        });
        let run_bp_sub = cx.subscribe(&run_blueprint, |this, _, event: &BlueprintEvent, cx| {
            if let BlueprintEvent::SelectNode(Some(id)) = event
                && let Some(idx) = id.strip_prefix("run_stage:").and_then(|s| s.parse().ok())
            {
                this.selected_run_stage = Some(idx);
                cx.notify();
            }
        });
        let mut _blueprint_subscriptions = vec![bp_sub, run_bp_sub];
        // Refresh blueprint titles/wires gently whenever metadata inputs mutate.
        _blueprint_subscriptions.push(cx.observe(&name, |this, _, cx| {
            this.sync_editor_blueprint(false, cx);
        }));
        for draft in &stage_drafts {
            _blueprint_subscriptions.push(cx.observe(&draft.name, |this, _, cx| {
                this.sync_editor_blueprint(false, cx);
            }));
            _blueprint_subscriptions.push(cx.observe(&draft.id, |this, _, cx| {
                this.sync_editor_blueprint(false, cx);
            }));
            _blueprint_subscriptions.push(cx.observe(&draft.body, |this, _, cx| {
                this.sync_editor_blueprint(false, cx);
            }));
        }

        let notice = (recovered > 0).then(|| {
            format!("检测到 {recovered} 个上次未完成的工作流运行，已标记为「已中断」，可从断点继续。")
        });
        let mut view = Self {
            anchor: path.to_path_buf(),
            theme,
            active_project: None,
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
            blueprint,
            run_blueprint,
            start_position: init_start_pos,
            selected_node_id: initial_selected_node,
            selected_run_stage: None,
            next_draft_seq,
            notice,
            notice_is_error: false,
            notice_dismiss: None,
            running_tasks: HashMap::new(),
            _blueprint_subscriptions,
            scroll: ScrollHandle::new(),
            inspector_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
        };
        view.sync_editor_blueprint(true, cx);
        view
    }

    pub fn set_active_project(&mut self, project: Option<PathBuf>) {
        self.active_project = project;
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<WorkflowView>) {
        self.theme = theme;
        self.name.update(cx, |e, cx| e.set_theme(theme, cx));
        self.description.update(cx, |e, cx| e.set_theme(theme, cx));
        for draft in &self.stage_drafts {
            draft.set_theme(theme, cx);
        }
        self.stages_json.update(cx, |e, cx| e.set_theme(theme, cx));
        self.run_input.update(cx, |e, cx| e.set_theme(theme, cx));
        self.approval_comment
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.blueprint.update(cx, |g, cx| g.set_theme(theme, cx));
        self.run_blueprint
            .update(cx, |g, cx| g.set_theme(theme, cx));
        cx.notify();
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
        gpui_glint::components::WorkspaceStatusBar::text("蓝图工作流", right)
    }
}

mod actions;
mod render;
#[cfg(test)]
mod tests;
