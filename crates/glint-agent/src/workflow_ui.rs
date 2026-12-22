//! Durable multi-stage Workflow management page: declarative pipeline editor,
//! run checkpoint inspector, restart recovery, and human approval gate controls.
use super::*;
use crate::workflow::{
    ExecutionEnv, Repository, RunStatus, StageStatus, WorkflowRun, WorkflowSpec, WorkflowStage,
};
use gpui_glint::components::{PromptEditor, StatusTone};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Workflow,
    Run,
}

pub struct State {
    pub workflows: Vec<WorkflowSpec>,
    pub runs: Vec<WorkflowRun>,
    pub selected_workflow: Option<Uuid>,
    pub selected_run: Option<Uuid>,
    pub view: ViewMode,
    pub name: Entity<TextEntry>,
    pub description: Entity<TextEntry>,
    pub stages_json: Entity<PromptEditor>,
    pub run_input: Entity<PromptEditor>,
    pub approval_comment: Entity<TextEntry>,
    pub notice: Option<String>,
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
        let init_stages = initial
            .as_ref()
            .and_then(|w| serde_json::to_string_pretty(&w.stages).ok())
            .unwrap_or_else(|| "[]".into());
        let name = cx.new(|cx| TextEntry::new(cx, "工作流名称", init_name).theme(theme));
        let description =
            cx.new(|cx| TextEntry::new(cx, "简短描述流水线用途", init_desc).theme(theme));
        let stages_json = cx.new(|cx| {
            let mut editor = PromptEditor::new(cx, "JSON 阶段数组…")
                .min_rows(10)
                .theme(theme);
            editor.set_value(init_stages, cx);
            editor
        });
        let run_input = cx.new(|cx| {
            PromptEditor::new(cx, "输入本次运行任务说明（将注入 {{input}}）…")
                .min_rows(2)
                .theme(theme)
        });
        let approval_comment =
            cx.new(|cx| TextEntry::new(cx, "可选：填写审批意见（注入 {{approval_comment}}）", "").theme(theme));
        let notice = (recovered > 0).then(|| {
            format!("检测到 {recovered} 个上次未完成的工作流运行，已标记为「已中断」，可从断点继续。")
        });
        Self {
            workflows,
            runs,
            selected_workflow,
            selected_run: None,
            view: ViewMode::Workflow,
            name,
            description,
            stages_json,
            run_input,
            approval_comment,
            notice,
            running_tasks: HashMap::new(),
            scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
        }
    }

    pub fn set_theme(&self, theme: ThemePreset, cx: &mut Context<AgentWorkspace>) {
        self.name.update(cx, |e, cx| e.set_theme(theme, cx));
        self.description.update(cx, |e, cx| e.set_theme(theme, cx));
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
                self.workflow_ui.notice = Some(format!("加载工作流失败：{err}"));
            }
        }
        cx.notify();
    }

    fn select_workflow(&mut self, id: Option<Uuid>, cx: &mut Context<Self>) {
        self.workflow_ui.selected_workflow = id;
        self.workflow_ui.view = ViewMode::Workflow;
        self.workflow_ui.notice = None;
        let spec = id.and_then(|target| {
            self.workflow_ui
                .workflows
                .iter()
                .find(|w| w.id == target)
                .cloned()
        });
        let (name, desc, stages) = match spec {
            Some(spec) => (
                spec.name,
                spec.description,
                serde_json::to_string_pretty(&spec.stages).unwrap_or_else(|_| "[]".into()),
            ),
            None => (String::new(), String::new(), "[]".into()),
        };
        self.workflow_ui
            .name
            .update(cx, |e, cx| e.set_value(name, cx));
        self.workflow_ui
            .description
            .update(cx, |e, cx| e.set_value(desc, cx));
        self.workflow_ui
            .stages_json
            .update(cx, |e, cx| e.set_value(stages, cx));
        cx.notify();
    }

    fn select_workflow_run(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.workflow_ui.selected_run = Some(id);
        self.workflow_ui.view = ViewMode::Run;
        self.workflow_ui.notice = None;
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
        self.workflow_ui
            .name
            .update(cx, |e, cx| e.set_value(spec.name, cx));
        self.workflow_ui
            .description
            .update(cx, |e, cx| e.set_value(spec.description, cx));
        let json_str = serde_json::to_string_pretty(&spec.stages).unwrap_or_else(|_| "[]".into());
        self.workflow_ui
            .stages_json
            .update(cx, |e, cx| e.set_value(json_str, cx));
        self.workflow_ui.notice = Some("已填入工作流模板，可直接点击「保存工作流」。".into());
        cx.notify();
    }

    fn save_workflow_form(&mut self, cx: &mut Context<Self>) {
        let name = self.workflow_ui.name.read(cx).value().trim().to_owned();
        let description = self
            .workflow_ui
            .description
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let stages_raw = self.workflow_ui.stages_json.read(cx).value().to_owned();
        let stages: Vec<WorkflowStage> = match serde_json::from_str(&stages_raw) {
            Ok(stages) => stages,
            Err(err) => {
                self.workflow_ui.notice = Some(format!("阶段 JSON 解析失败：{err}"));
                cx.notify();
                return;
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
                self.workflow_ui.selected_workflow = Some(spec.id);
                self.reload_workflows(cx);
                self.workflow_ui.notice = Some("工作流已持久化保存。".into());
            }
            Err(err) => {
                self.workflow_ui.notice = Some(err);
            }
        }
        cx.notify();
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
                self.workflow_ui.notice = Some("工作流已删除。".into());
            }
            Err(err) => self.workflow_ui.notice = Some(err),
        }
        cx.notify();
    }

    fn start_selected_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(wf_id) = self.workflow_ui.selected_workflow else {
            self.workflow_ui.notice = Some("请先保存工作流，再启动运行。".into());
            cx.notify();
            return;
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
            self.workflow_ui.notice = Some("请先在会话页选择一个本地项目目录。".into());
            cx.notify();
            return;
        };
        let input = self.workflow_ui.run_input.read(cx).value().trim().to_owned();
        let run = WorkflowRun::new(&spec, project, input);
        let run_id = run.id;
        let repo = Repository::new(self.path.clone());
        if let Err(err) = repo.save_run(&run) {
            self.workflow_ui.notice = Some(err);
            cx.notify();
            return;
        }
        self.workflow_ui.runs.insert(0, run.clone());
        self.workflow_ui.selected_run = Some(run_id);
        self.workflow_ui.view = ViewMode::Run;
        self.workflow_ui.notice = None;
        self.spawn_workflow_execution(run_id, Ok((spec, run)), cx);
    }

    fn resume_workflow_run(
        &mut self,
        run_id: Uuid,
        approved: bool,
        comment: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.workflow_ui.notice = None;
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
                self.workflow_ui.notice = Some(err);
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
                                Err(err) => this.workflow_ui.notice = Some(err),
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

        // Left sidebar: workflows + recent runs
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
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_muted))
                            .child(format!("工作流定义 · {}", state.workflows.len())),
                    )
                    .child(
                        Button::new("＋ 新建")
                            .size(ButtonSize::Mini)
                            .kind(ButtonKind::Tinted)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.select_workflow(None, cx))),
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
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(active, |s| {
                        s.bg(rgb(p.accent_tint))
                            .border_1()
                            .border_color(rgb(p.border))
                    })
                    .when(!active, |s| s.hover(|h| h.bg(rgb(p.surface_subtle))))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(wf.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(format!("{} 个阶段", wf.stages.len())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_workflow(Some(wf_id), cx);
                    })),
            );
        }
        if state.workflows.is_empty() {
            wf_list = wf_list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("暂无工作流，可点右侧预设模板快速创建。"),
            );
        }
        left = left.child(wf_list).child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .child(format!("运行检查点 · {}", state.runs.len())),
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
                    .rounded(px(8.))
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
                            .child(status_pill(run.status.label(), status_tone(run.status))),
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
        left = left.child(run_list);

        // Right detail panel
        let mut right = div()
            .id("workflow-detail")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .p_6()
            .flex()
            .flex_col()
            .gap_4();

        if let Some(notice) = &state.notice {
            right = right.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface_subtle))
                    .text_size(px(12.))
                    .child(notice.clone()),
            );
        }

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
                right = right
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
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
                                    .flex()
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
                                    ),
                            ),
                    )
                    .child(
                        div()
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
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("名称"),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_1()
                                            .rounded(px(8.))
                                            .border_1()
                                            .border_color(rgb(p.border))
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
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("描述"),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_1()
                                            .rounded(px(8.))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .child(state.description.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("阶段定义（JSON 数组：支持 agent / script / command / approval，模板变量 {{input}} {{prev}} {{stages.<id>}} {{approval_comment}}）"),
                            )
                            .child(
                                div()
                                    .p_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .font_family("monospace")
                                    .child(state.stages_json.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("保存工作流")
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_workflow_form(cx)
                                    })),
                            )
                            .when(has_selected, |row| {
                                row.child(
                                    Button::new("删除")
                                        .kind(ButtonKind::Plain)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.delete_selected_workflow(cx)
                                        })),
                                )
                            }),
                    )
                    .when(has_selected, |panel| {
                        panel.child(
                            div()
                                .mt_2()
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
                                        .items_center()
                                        .justify_between()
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
                                                .child(format!("项目：{project_label}")),
                                        ),
                                )
                                .child(
                                    div()
                                        .p_2()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .child(state.run_input.clone()),
                                )
                                .child(
                                    div().flex().child(
                                        Button::new("立即运行工作流")
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_selected_workflow(cx)
                                            })),
                                    ),
                                ),
                        )
                    });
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

        div().size_full().flex().child(left).child(right)
    }
}
