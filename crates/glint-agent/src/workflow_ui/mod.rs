//! Durable multi-stage Workflow management page backed by the UE-style `BlueprintGraph`
//! node editor, a side Details inspector, live execution blueprint visualization,
//! checkpoint run inspector, restart recovery, and human approval gate controls.
use super::*;
use crate::workflow::{
    ExecutionEnv, FieldWidget, Repository, RunStatus, StageStatus, WorkflowRun, WorkflowSpec,
    WorkflowStage, get_node_descriptor, list_node_descriptors,
};
use gpui_glint::components::{BlueprintEvent, BlueprintGraph, PromptEditor, StatusTone};
use serde_json::{Map, Value};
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

pub(super) enum FieldControl {
    Text(Entity<TextEntry>),
    Prompt(Entity<PromptEditor>),
    StringVal(String),
    BoolVal(bool),
}

pub struct StageDraft {
    pub(super) key: String,
    pub(super) position: Option<(f32, f32)>,
    pub(super) kind_id: String,
    pub(super) id: Entity<TextEntry>,
    pub(super) name: Entity<TextEntry>,
    pub(super) fields: Vec<(String, FieldControl)>,
    pub(super) extra_config: Map<String, Value>,
}

impl StageDraft {
    fn build_fields(
        kind_id: &str,
        config: &Map<String, Value>,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
    ) -> (Vec<(String, FieldControl)>, Map<String, Value>) {
        let mut controls = Vec::new();
        let mut known_keys = std::collections::HashSet::new();

        if let Some(desc) = get_node_descriptor(kind_id) {
            for field in &desc.fields {
                known_keys.insert(field.key);
                let val = config.get(field.key).unwrap_or(&field.default_value);
                let ctrl = match &field.widget {
                    FieldWidget::Text { placeholder, .. } => {
                        let text = val.as_str().unwrap_or("").to_owned();
                        let ph = *placeholder;
                        FieldControl::Text(cx.new(|cx| TextEntry::new(cx, ph, text).theme(theme)))
                    }
                    FieldWidget::Number { placeholder, .. } => {
                        let text = val
                            .as_u64()
                            .map(|n| n.to_string())
                            .or_else(|| val.as_str().map(str::to_owned))
                            .unwrap_or_default();
                        let ph = *placeholder;
                        FieldControl::Text(cx.new(|cx| TextEntry::new(cx, ph, text).theme(theme)))
                    }
                    FieldWidget::Prompt { placeholder, .. } => {
                        let text = val.as_str().unwrap_or("").to_owned();
                        let ph = *placeholder;
                        FieldControl::Prompt(cx.new(|cx| {
                            let mut editor = PromptEditor::new(cx, ph).min_rows(4).theme(theme);
                            editor.set_value(text, cx);
                            editor
                        }))
                    }
                    FieldWidget::Segmented { .. } => {
                        let s = val
                            .as_str()
                            .or_else(|| field.default_value.as_str())
                            .unwrap_or("")
                            .to_owned();
                        FieldControl::StringVal(s)
                    }
                    FieldWidget::Toggle { .. } => {
                        let b = val
                            .as_bool()
                            .unwrap_or_else(|| field.default_value.as_bool().unwrap_or(false));
                        FieldControl::BoolVal(b)
                    }
                };
                controls.push((field.key.to_owned(), ctrl));
            }
        }

        let mut extra = Map::new();
        for (k, v) in config {
            if !known_keys.contains(k.as_str()) {
                extra.insert(k.clone(), v.clone());
            }
        }
        (controls, extra)
    }

    fn from_stage(
        stage: &WorkflowStage,
        key: String,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
    ) -> Self {
        let id = cx.new(|cx| TextEntry::new(cx, "stage_id", stage.id.clone()).theme(theme));
        let name = cx.new(|cx| TextEntry::new(cx, "阶段名称", stage.name.clone()).theme(theme));
        let (fields, extra_config) = Self::build_fields(&stage.kind, &stage.config, theme, cx);
        Self {
            key,
            position: stage.position,
            kind_id: stage.kind.clone(),
            id,
            name,
            fields,
            extra_config,
        }
    }

    fn new_blank(
        kind_id: &str,
        index: usize,
        key: String,
        position: Option<(f32, f32)>,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
    ) -> Self {
        let desc = get_node_descriptor(kind_id)
            .or_else(|| list_node_descriptors().into_iter().next());
        let stage = if let Some(desc) = desc {
            WorkflowStage {
                id: format!("{}_{index}", desc.default_id_prefix),
                name: if desc.kind_id == "approval" || desc.kind_id == "code_review" {
                    desc.default_stage_name.to_owned()
                } else {
                    format!("{} {index}", desc.default_stage_name)
                },
                kind: desc.kind_id.to_owned(),
                config: desc.default_config(),
                position,
            }
        } else {
            WorkflowStage {
                id: format!("stage_{index}"),
                name: format!("阶段 {index}"),
                kind: kind_id.to_owned(),
                config: Map::new(),
                position,
            }
        };
        Self::from_stage(&stage, key, theme, cx)
    }

    pub(super) fn switch_kind(
        &mut self,
        new_kind_id: &str,
        theme: ThemePreset,
        cx: &mut Context<WorkflowView>,
    ) {
        if self.kind_id == new_kind_id {
            return;
        }
        let prev_body = self.primary_body_text(cx);
        let mut config = get_node_descriptor(new_kind_id)
            .map(|d| d.default_config())
            .unwrap_or_default();
        if !prev_body.trim().is_empty()
            && let Some(body_key) = get_node_descriptor(new_kind_id).and_then(|d| d.primary_body_key())
        {
            config.insert(body_key.to_owned(), Value::String(prev_body));
        }
        self.kind_id = new_kind_id.to_owned();
        let (fields, extra_config) = Self::build_fields(new_kind_id, &config, theme, cx);
        self.fields = fields;
        self.extra_config = extra_config;
    }

    pub(super) fn primary_body_text(&self, cx: &App) -> String {
        let body_key = get_node_descriptor(&self.kind_id).and_then(|d| d.primary_body_key());
        for (k, ctrl) in &self.fields {
            if body_key.is_none_or(|bk| bk == k)
                && let FieldControl::Prompt(editor) = ctrl
            {
                return editor.read(cx).value().to_owned();
            }
        }
        String::new()
    }

    pub(super) fn append_token_to_primary(&self, token: &str, cx: &mut Context<WorkflowView>) {
        let body_key = get_node_descriptor(&self.kind_id).and_then(|d| d.primary_body_key());
        for (k, ctrl) in &self.fields {
            if body_key.is_none_or(|bk| bk == k)
                && let FieldControl::Prompt(editor) = ctrl
            {
                editor.update(cx, |ed, cx| {
                    let mut value = ed.value().to_owned();
                    if !value.is_empty() && !value.ends_with([' ', '\n']) {
                        value.push(' ');
                    }
                    value.push_str(token);
                    ed.set_value(value, cx);
                });
                return;
            }
        }
    }

    fn set_theme(&self, theme: ThemePreset, cx: &mut Context<WorkflowView>) {
        self.id.update(cx, |e, cx| e.set_theme(theme, cx));
        self.name.update(cx, |e, cx| e.set_theme(theme, cx));
        for (_, ctrl) in &self.fields {
            match ctrl {
                FieldControl::Text(entry) => entry.update(cx, |e, cx| e.set_theme(theme, cx)),
                FieldControl::Prompt(editor) => editor.update(cx, |e, cx| e.set_theme(theme, cx)),
                FieldControl::StringVal(_) | FieldControl::BoolVal(_) => {}
            }
        }
    }

    pub(super) fn collect_config_lossy(&self, cx: &App) -> Map<String, Value> {
        let mut map = self.extra_config.clone();
        let desc = get_node_descriptor(&self.kind_id);
        for (k, ctrl) in &self.fields {
            let widget = desc
                .as_ref()
                .and_then(|d| d.fields.iter().find(|f| f.key == k))
                .map(|f| &f.widget);
            match ctrl {
                FieldControl::Text(entry) => {
                    let raw = entry.read(cx).value().trim().to_owned();
                    if let Some(FieldWidget::Number { min, max, .. }) = widget {
                        if let Ok(parsed) = raw.parse::<u64>() {
                            map.insert(k.clone(), Value::from(parsed.clamp(*min, *max)));
                        }
                    } else if !raw.is_empty() {
                        map.insert(k.clone(), Value::String(raw));
                    }
                }
                FieldControl::Prompt(editor) => {
                    let val = editor.read(cx).value().to_owned();
                    map.insert(k.clone(), Value::String(val));
                }
                FieldControl::StringVal(s) => {
                    map.insert(k.clone(), Value::String(s.clone()));
                }
                FieldControl::BoolVal(b) => {
                    map.insert(k.clone(), Value::Bool(*b));
                }
            }
        }
        map
    }

    fn to_stage(&self, cx: &App) -> Result<WorkflowStage, String> {
        let id = self.id.read(cx).value().trim().to_owned();
        let name = self.name.read(cx).value().trim().to_owned();
        let mut config = self.extra_config.clone();
        let desc = get_node_descriptor(&self.kind_id);

        for (k, ctrl) in &self.fields {
            let spec = desc
                .as_ref()
                .and_then(|d| d.fields.iter().find(|f| f.key == k));
            match ctrl {
                FieldControl::Text(entry) => {
                    let raw = entry.read(cx).value().trim().to_owned();
                    if let Some(FieldWidget::Number { min, max, .. }) = spec.map(|f| &f.widget) {
                        if !raw.is_empty() {
                            let parsed = raw
                                .parse::<u64>()
                                .map_err(|_| format!("阶段 `{id}` 的「{}」必须为正整数", spec.map(|f| f.label).unwrap_or(k)))?;
                            config.insert(k.clone(), Value::from(parsed.clamp(*min, *max)));
                        }
                    } else if !raw.is_empty() {
                        config.insert(k.clone(), Value::String(raw));
                    }
                }
                FieldControl::Prompt(editor) => {
                    let val = editor.read(cx).value().to_owned();
                    if !val.is_empty() || spec.is_none_or(|f| !f.default_value.as_str().unwrap_or("").is_empty()) {
                        config.insert(k.clone(), Value::String(val));
                    }
                }
                FieldControl::StringVal(s) => {
                    config.insert(k.clone(), Value::String(s.clone()));
                }
                FieldControl::BoolVal(b) => {
                    config.insert(k.clone(), Value::Bool(*b));
                }
            }
        }

        Ok(WorkflowStage {
            id,
            name,
            kind: self.kind_id.clone(),
            config,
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
            for (_, ctrl) in &draft.fields {
                match ctrl {
                    FieldControl::Text(entry) => {
                        _blueprint_subscriptions.push(cx.observe(entry, |this, _, cx| {
                            this.sync_editor_blueprint(false, cx);
                        }));
                    }
                    FieldControl::Prompt(editor) => {
                        _blueprint_subscriptions.push(cx.observe(editor, |this, _, cx| {
                            this.sync_editor_blueprint(false, cx);
                        }));
                    }
                    FieldControl::StringVal(_) | FieldControl::BoolVal(_) => {}
                }
            }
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
