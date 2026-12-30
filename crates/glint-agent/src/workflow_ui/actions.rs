use super::*;

impl WorkflowView {
    pub(super) fn alloc_draft_key(&mut self) -> String {
        let key = format!("stage_node_{}", self.next_draft_seq);
        self.next_draft_seq += 1;
        key
    }

    pub(super) fn observe_draft(&mut self, draft: &StageDraft, cx: &mut Context<Self>) {
        self._blueprint_subscriptions
            .push(cx.observe(&draft.name, |this, _, cx| {
                this.sync_editor_blueprint(false, cx);
            }));
        self._blueprint_subscriptions
            .push(cx.observe(&draft.id, |this, _, cx| {
                this.sync_editor_blueprint(false, cx);
            }));
        for (_, ctrl) in &draft.fields {
            match ctrl {
                FieldControl::Text(entry) => {
                    self._blueprint_subscriptions
                        .push(cx.observe(entry, |this, _, cx| {
                            this.sync_editor_blueprint(false, cx);
                        }));
                }
                FieldControl::Prompt(editor) => {
                    self._blueprint_subscriptions
                        .push(cx.observe(editor, |this, _, cx| {
                            this.sync_editor_blueprint(false, cx);
                        }));
                }
                FieldControl::StringVal(_) | FieldControl::BoolVal(_) => {}
            }
        }
    }

    pub(super) fn sync_editor_blueprint(&mut self, fit: bool, cx: &mut Context<Self>) {
        let workflow_name = self.name.read(cx).value().to_owned();
        let snapshots = blueprint_bridge::snapshot_drafts(&self.stage_drafts, cx);
        let data =
            blueprint_bridge::build_editor_blueprint(&workflow_name, self.start_position, &snapshots);
        let selected = self.selected_node_id.clone();
        self.blueprint.update(cx, |graph, cx| {
            graph.set_data(data, cx);
            graph.set_selected_node(selected, cx);
            if fit {
                graph.fit_to_view(cx);
            }
        });
    }

    pub(super) fn sync_run_blueprint(&mut self, fit: bool, cx: &mut Context<Self>) {
        let Some(run) = self
            .selected_run
            .and_then(|id| self.runs.iter().find(|r| r.id == id))
            .cloned()
        else {
            return;
        };
        let spec = self
            .workflows
            .iter()
            .find(|w| w.id == run.workflow_id);
        let data = blueprint_bridge::build_run_blueprint(&run, spec);
        let selected = self
            .selected_run_stage
            .map(|idx| format!("run_stage:{idx}"));
        self.run_blueprint.update(cx, |graph, cx| {
            graph.set_data(data, cx);
            graph.set_selected_node(selected, cx);
            if fit {
                graph.fit_to_view(cx);
            }
        });
    }

    pub(super) fn handle_blueprint_event(
        &mut self,
        event: BlueprintEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            BlueprintEvent::SelectNode(node_id) => {
                self.selected_node_id = node_id;
                cx.notify();
            }
            BlueprintEvent::NodeMoved { node_id, position } => {
                if node_id == blueprint_bridge::START_NODE_ID {
                    self.start_position = Some(position);
                } else if let Some(draft) = self.stage_drafts.iter_mut().find(|d| d.key == node_id)
                {
                    draft.position = Some(position);
                }
            }
            BlueprintEvent::AddNodeRequested {
                template_kind,
                position,
            } => {
                self.add_workflow_stage_at(&template_kind, Some(position), cx);
            }
            BlueprintEvent::NodeRemoved(node_id) => {
                if let Some(idx) = self.stage_drafts.iter().position(|d| d.key == node_id) {
                    self.remove_workflow_stage(idx, cx);
                }
            }
            BlueprintEvent::EdgeCreated(edge) => {
                if edge.from_pin == blueprint_bridge::PIN_EXEC_OUT
                    && edge.to_pin == blueprint_bridge::PIN_EXEC_IN
                {
                    let keys: Vec<String> = self.stage_drafts.iter().map(|d| d.key.clone()).collect();
                    let edges = self.blueprint.read(cx).data().edges.clone();
                    let new_order = blueprint_bridge::reorder_indices_from_exec_edges(&keys, &edges);
                    let mut slots: Vec<Option<StageDraft>> =
                        self.stage_drafts.drain(..).map(Some).collect();
                    self.stage_drafts = new_order
                        .into_iter()
                        .filter_map(|idx| slots[idx].take())
                        .collect();
                    self.sync_editor_blueprint(false, cx);
                    self.set_workflow_notice("已根据执行连线更新阶段顺序。", false, cx);
                    cx.notify();
                } else if (edge.from_pin == blueprint_bridge::PIN_EXEC_TRUE
                    || edge.from_pin == blueprint_bridge::PIN_EXEC_FALSE)
                    && edge.to_pin == blueprint_bridge::PIN_EXEC_IN
                {
                    let target_stage_id = self
                        .stage_drafts
                        .iter()
                        .find(|d| d.key == edge.to_node)
                        .map(|d| d.id.read(cx).value().trim().to_owned())
                        .filter(|id| !id.is_empty());
                    let field_key = if edge.from_pin == blueprint_bridge::PIN_EXEC_TRUE {
                        "true_target"
                    } else {
                        "false_target"
                    };
                    if let (Some(target_id), Some(src)) = (
                        target_stage_id,
                        self.stage_drafts.iter().find(|d| d.key == edge.from_node),
                    ) {
                        for (k, ctrl) in &src.fields {
                            if k == field_key
                                && let FieldControl::Text(entry) = ctrl
                            {
                                entry.update(cx, |e, cx| e.set_value(target_id.clone(), cx));
                            }
                        }
                        let branch_label = if field_key == "true_target" { "满足" } else { "否则" };
                        self.sync_editor_blueprint(false, cx);
                        self.set_workflow_notice(
                            format!("已将「{branch_label}」分支连接至 `{target_id}`。"),
                            false,
                            cx,
                        );
                        cx.notify();
                    }
                } else if edge.to_pin == blueprint_bridge::PIN_DATA_IN {
                    let token = if edge.from_node == blueprint_bridge::START_NODE_ID
                        && edge.from_pin == blueprint_bridge::PIN_INPUT
                    {
                        Some("{{input}}".to_owned())
                    } else if edge.from_pin == blueprint_bridge::PIN_APPROVAL_COMMENT {
                        Some("{{approval_comment}}".to_owned())
                    } else {
                        self.stage_drafts
                            .iter()
                            .find(|d| d.key == edge.from_node)
                            .and_then(|src| {
                                let id = src.id.read(cx).value().trim().to_owned();
                                (!id.is_empty()).then(|| format!("{{{{stages.{id}}}}}"))
                            })
                    };
                    if let (Some(token), Some(target_idx)) = (
                        token,
                        self.stage_drafts.iter().position(|d| d.key == edge.to_node),
                    ) {
                        let already_present = self.stage_drafts[target_idx]
                            .primary_body_text(cx)
                            .contains(&token);
                        if !already_present {
                            self.insert_stage_token(target_idx, &token, cx);
                        }
                        self.sync_editor_blueprint(false, cx);
                    }
                }
            }
            BlueprintEvent::EdgeRemoved(_) => {
                // Keep manual wire feedback lightweight; users edit data bindings via Details or Alt+Click.
            }
            BlueprintEvent::AutoLayoutRequested => {
                let nodes = self.blueprint.read(cx).data().nodes.clone();
                for node in nodes {
                    if node.id == blueprint_bridge::START_NODE_ID {
                        self.start_position = Some(node.position);
                    } else if let Some(draft) =
                        self.stage_drafts.iter_mut().find(|d| d.key == node.id)
                    {
                        draft.position = Some(node.position);
                    }
                }
                self.set_workflow_notice("已按执行拓扑自动排版。", false, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn clear_workflow_notice(&mut self) {
        self.notice = None;
        self.notice_is_error = false;
        self.notice_dismiss = None;
    }

    pub(super) fn set_workflow_notice(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some(message.into());
        self.notice_is_error = is_error;
        self.notice_dismiss = if is_error {
            None
        } else {
            Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if !this.notice_is_error {
                        this.notice = None;
                        this.notice_dismiss = None;
                        cx.notify();
                    }
                });
            }))
        };
    }

    pub fn reload_workflows(&mut self, cx: &mut Context<Self>) {
        let repo = Repository::new(self.anchor.clone());
        match (repo.list_workflows(), repo.list_runs(50)) {
            (Ok(workflows), Ok(runs)) => {
                self.workflows = workflows;
                self.runs = runs;
                if self
                    .selected_workflow
                    .is_some_and(|id| !self.workflows.iter().any(|w| w.id == id))
                {
                    let next = self.workflows.first().map(|w| w.id);
                    self.select_workflow(next, cx);
                }
                if self.view == ViewMode::Run {
                    self.sync_run_blueprint(false, cx);
                }
            }
            (Err(err), _) | (_, Err(err)) => {
                self.set_workflow_notice(format!("加载工作流失败：{err}"), true, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn load_stages_into_editor(
        &mut self,
        stages: &[WorkflowStage],
        start_position: Option<(f32, f32)>,
        fit: bool,
        cx: &mut Context<Self>,
    ) {
        self.start_position = start_position;
        let mut drafts = Vec::with_capacity(stages.len());
        for stage in stages {
            let key = self.alloc_draft_key();
            let draft = StageDraft::from_stage(stage, key, cx);
            self.observe_draft(&draft, cx);
            drafts.push(draft);
        }
        self.stage_drafts = drafts;
        if self
            .selected_node_id
            .as_deref()
            .is_some_and(|id| {
                id != blueprint_bridge::START_NODE_ID
                    && !self.stage_drafts.iter().any(|d| d.key == id)
            })
        {
            self.selected_node_id = self
                .stage_drafts
                .first()
                .map(|d| d.key.clone())
                .or_else(|| Some(blueprint_bridge::START_NODE_ID.to_owned()));
        }
        let json_str = serde_json::to_string_pretty(stages).unwrap_or_else(|_| "[]".into());
        self.stages_json
            .update(cx, |e, cx| e.set_value(json_str, cx));
        self.sync_editor_blueprint(fit, cx);
    }

    pub(super) fn collect_editor_stages(&self, cx: &App) -> Result<Vec<WorkflowStage>, String> {
        match self.editor_mode {
            EditorMode::Visual => self
                .stage_drafts
                .iter()
                .map(|draft| draft.to_stage(cx))
                .collect(),
            EditorMode::Json => {
                let raw = self.stages_json.read(cx).value();
                serde_json::from_str(raw).map_err(|err| format!("阶段 JSON 解析失败：{err}"))
            }
        }
    }

    pub(super) fn switch_workflow_editor_mode(&mut self, target: EditorMode, cx: &mut Context<Self>) {
        if self.editor_mode == target {
            return;
        }
        match target {
            EditorMode::Json => match self.collect_editor_stages(cx) {
                Ok(stages) => {
                    let pretty =
                        serde_json::to_string_pretty(&stages).unwrap_or_else(|_| "[]".into());
                    self.stages_json.update(cx, |e, cx| e.set_value(pretty, cx));
                    self.editor_mode = EditorMode::Json;
                    self.clear_workflow_notice();
                }
                Err(err) => self.set_workflow_notice(err, true, cx),
            },
            EditorMode::Visual => match self.collect_editor_stages(cx) {
                Ok(stages) => {
                    let start_pos = self.start_position;
                    self.editor_mode = EditorMode::Visual;
                    self.load_stages_into_editor(&stages, start_pos, true, cx);
                    self.clear_workflow_notice();
                }
                Err(err) => {
                    self.set_workflow_notice(
                        format!("无法切回蓝图画布，请先修正 JSON 语法：{err}"),
                        true,
                        cx,
                    );
                }
            },
        }
        cx.notify();
    }

    pub(super) fn add_workflow_stage(&mut self, kind_id: &str, cx: &mut Context<Self>) {
        let pos = self
            .stage_drafts
            .last()
            .and_then(|d| d.position)
            .map(|(x, y)| (x + 300.0, y))
            .or_else(|| Some(blueprint_bridge::default_stage_position(self.stage_drafts.len())));
        self.add_workflow_stage_at(kind_id, pos, cx);
    }

    pub(super) fn add_workflow_stage_at(
        &mut self,
        kind_id: &str,
        position: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let next_idx = self.stage_drafts.len() + 1;
        let key = self.alloc_draft_key();
        let draft = StageDraft::new_blank(kind_id, next_idx, key.clone(), position, cx);
        self.observe_draft(&draft, cx);
        self.stage_drafts.push(draft);
        self.selected_node_id = Some(key);
        self.editor_mode = EditorMode::Visual;
        self.sync_editor_blueprint(false, cx);
        cx.notify();
    }

    pub(super) fn remove_workflow_stage(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.stage_drafts.len() {
            let removed = self.stage_drafts.remove(index);
            if self.selected_node_id.as_deref() == Some(removed.key.as_str()) {
                self.selected_node_id = self
                    .stage_drafts
                    .get(index.saturating_sub(1))
                    .map(|d| d.key.clone())
                    .or_else(|| Some(blueprint_bridge::START_NODE_ID.to_owned()));
            }
            self.sync_editor_blueprint(false, cx);
            cx.notify();
        }
    }

    pub(super) fn move_workflow_stage(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let target = index as isize + delta;
        if target >= 0 && (target as usize) < self.stage_drafts.len() {
            self.stage_drafts.swap(index, target as usize);
            self.sync_editor_blueprint(false, cx);
            cx.notify();
        }
    }

    pub(super) fn set_stage_draft_kind(
        &mut self,
        index: usize,
        kind_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self.stage_drafts.get_mut(index) {
            draft.switch_kind(kind_id, cx);
        }
        if let Some(draft) = self.stage_drafts.get(index) {
            let obs_controls: Vec<Entity<TextEntry>> = draft
                .fields
                .iter()
                .filter_map(|(_, c)| match c {
                    FieldControl::Text(e) => Some(e.clone()),
                    _ => None,
                })
                .collect();
            let obs_prompts: Vec<Entity<PromptEditor>> = draft
                .fields
                .iter()
                .filter_map(|(_, c)| match c {
                    FieldControl::Prompt(e) => Some(e.clone()),
                    _ => None,
                })
                .collect();
            for e in obs_controls {
                self._blueprint_subscriptions
                    .push(cx.observe(&e, |this, _, cx| {
                        this.sync_editor_blueprint(false, cx);
                    }));
            }
            for e in obs_prompts {
                self._blueprint_subscriptions
                    .push(cx.observe(&e, |this, _, cx| {
                        this.sync_editor_blueprint(false, cx);
                    }));
            }
        }
        self.sync_editor_blueprint(false, cx);
        cx.notify();
    }

    pub(super) fn insert_stage_token(&mut self, index: usize, token: &str, cx: &mut Context<Self>) {
        if let Some(draft) = self.stage_drafts.get(index) {
            draft.append_token_to_primary(token, cx);
            self.sync_editor_blueprint(false, cx);
            cx.notify();
        }
    }

    pub(super) fn select_workflow(&mut self, id: Option<Uuid>, cx: &mut Context<Self>) {
        self.selected_workflow = id;
        self.view = ViewMode::Workflow;
        self.sidebar_tab = SidebarTab::Workflows;
        self.clear_workflow_notice();
        let spec = id.and_then(|target| self.workflows.iter().find(|w| w.id == target).cloned());
        let (name, desc, start_pos, stages) = match spec {
            Some(spec) => (spec.name, spec.description, spec.start_position, spec.stages),
            None => (String::new(), String::new(), None, Vec::new()),
        };
        self.name.update(cx, |e, cx| e.set_value(name, cx));
        self.description.update(cx, |e, cx| e.set_value(desc, cx));
        self.selected_node_id = None;
        self.load_stages_into_editor(&stages, start_pos, true, cx);
        cx.notify();
    }

    pub(super) fn select_workflow_run(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.selected_run = Some(id);
        self.selected_run_stage = None;
        self.view = ViewMode::Run;
        self.sidebar_tab = SidebarTab::Runs;
        self.clear_workflow_notice();
        self.approval_comment
            .update(cx, |e, cx| e.set_value("", cx));
        self.sync_run_blueprint(true, cx);
        cx.notify();
    }

    pub(super) fn apply_workflow_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let spec = match preset {
            "review" => WorkflowSpec::preset_code_review(),
            "review_loop" => WorkflowSpec::preset_review_fix_loop(),
            _ => WorkflowSpec::preset_triage_fix_verify(),
        };
        self.selected_workflow = None;
        self.view = ViewMode::Workflow;
        self.editor_mode = EditorMode::Visual;
        self.name.update(cx, |e, cx| e.set_value(spec.name, cx));
        self.description
            .update(cx, |e, cx| e.set_value(spec.description, cx));
        self.selected_node_id = None;
        self.load_stages_into_editor(&spec.stages, spec.start_position, true, cx);
        self.set_workflow_notice(
            "已填入蓝图模板，可拖拽节点或连线后点击右上角「保存」。",
            false,
            cx,
        );
        cx.notify();
    }

    pub(super) fn save_workflow_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Uuid> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            let focus = self.name.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            self.set_workflow_notice("工作流名称不能为空", true, cx);
            cx.notify();
            return None;
        }
        let description = self.description.read(cx).value().trim().to_owned();
        let stages = match self.collect_editor_stages(cx) {
            Ok(stages) => stages,
            Err(err) => {
                self.set_workflow_notice(err, true, cx);
                cx.notify();
                return None;
            }
        };
        let now = chrono::Local::now();
        let existing = self
            .selected_workflow
            .and_then(|id| self.workflows.iter().find(|w| w.id == id).cloned());
        let spec = WorkflowSpec {
            id: existing.as_ref().map(|w| w.id).unwrap_or_else(Uuid::new_v4),
            name,
            description,
            project: existing
                .as_ref()
                .and_then(|w| w.project.clone())
                .or_else(|| self.active_project.clone()),
            start_position: self.start_position,
            stages,
            created_at: existing.as_ref().map(|w| w.created_at).unwrap_or(now),
            updated_at: now,
        };
        let repo = Repository::new(self.anchor.clone());
        match repo.save_workflow(&spec) {
            Ok(()) => {
                let saved_id = spec.id;
                self.selected_workflow = Some(saved_id);
                let json_str =
                    serde_json::to_string_pretty(&spec.stages).unwrap_or_else(|_| "[]".into());
                self.stages_json
                    .update(cx, |e, cx| e.set_value(json_str, cx));
                self.reload_workflows(cx);
                self.sync_editor_blueprint(false, cx);
                self.set_workflow_notice("工作流蓝图已保存。", false, cx);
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

    pub(super) fn delete_selected_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_workflow else {
            return;
        };
        let repo = Repository::new(self.anchor.clone());
        match repo.delete_workflow(id) {
            Ok(()) => {
                self.selected_workflow = None;
                self.reload_workflows(cx);
                let next = self.workflows.first().map(|w| w.id);
                self.select_workflow(next, cx);
                self.set_workflow_notice("工作流已删除。", false, cx);
            }
            Err(err) => self.set_workflow_notice(err, true, cx),
        }
        cx.notify();
    }

    pub(super) fn start_selected_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wf_id = match self.selected_workflow {
            Some(id) => id,
            None => match self.save_workflow_form(window, cx) {
                Some(id) => id,
                None => return,
            },
        };
        let Some(spec) = self.workflows.iter().find(|w| w.id == wf_id).cloned() else {
            return;
        };
        let Some(project) = self
            .active_project
            .clone()
            .or_else(|| spec.project.clone())
        else {
            self.set_workflow_notice("请先在会话页选择一个本地项目目录。", true, cx);
            cx.notify();
            return;
        };
        let input = self.run_input.read(cx).value().trim().to_owned();
        let run = WorkflowRun::new(&spec, project, input);
        let run_id = run.id;
        let repo = Repository::new(self.anchor.clone());
        if let Err(err) = repo.save_run(&run) {
            self.set_workflow_notice(err, true, cx);
            cx.notify();
            return;
        }
        self.runs.insert(0, run.clone());
        self.selected_run = Some(run_id);
        self.selected_run_stage = None;
        self.sidebar_tab = SidebarTab::Runs;
        self.view = ViewMode::Run;
        self.clear_workflow_notice();
        self.sync_run_blueprint(true, cx);
        self.spawn_workflow_execution(run_id, Ok((spec, run)), cx);
    }

    pub(super) fn resume_workflow_run(
        &mut self,
        run_id: Uuid,
        approved: bool,
        comment: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.clear_workflow_notice();
        self.spawn_workflow_execution(run_id, Err((approved, comment)), cx);
    }

    pub(super) fn stop_workflow_run(&mut self, run_id: Uuid, cx: &mut Context<Self>) {
        self.running_tasks.remove(&run_id);
        let repo = Repository::new(self.anchor.clone());
        if let Ok(Some(mut run)) = repo.get_run(run_id)
            && run.status == RunStatus::Running
        {
            run.status = RunStatus::Interrupted;
            run.updated_at = chrono::Local::now();
            let slot_idx = run
                .stage_results
                .iter()
                .rposition(|s| s.status == StageStatus::Running)
                .unwrap_or(run.current_stage);
            if let Some(stage) = run.stage_results.get_mut(slot_idx) {
                stage.status = StageStatus::Interrupted;
                stage.error = Some("用户手动暂停了该工作流，可从断点继续执行。".into());
            }
            let _ = repo.save_run(&run);
            self.upsert_workflow_run_in_ui(run, cx);
        }
        cx.notify();
    }

    pub(super) fn delete_workflow_run_ui(&mut self, run_id: Uuid, cx: &mut Context<Self>) {
        self.running_tasks.remove(&run_id);
        let repo = Repository::new(self.anchor.clone());
        let _ = repo.delete_run(run_id);
        self.runs.retain(|r| r.id != run_id);
        if self.selected_run == Some(run_id) {
            self.selected_run = self.runs.first().map(|r| r.id);
            if self.selected_run.is_none() {
                self.view = ViewMode::Workflow;
            } else {
                self.sync_run_blueprint(true, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn upsert_workflow_run_in_ui(
        &mut self,
        updated: WorkflowRun,
        cx: &mut Context<Self>,
    ) {
        let is_selected = self.selected_run == Some(updated.id);
        if let Some(slot) = self.runs.iter_mut().find(|r| r.id == updated.id) {
            *slot = updated;
        } else {
            self.runs.insert(0, updated);
        }
        if is_selected {
            self.sync_run_blueprint(false, cx);
        }
    }

    pub(super) fn spawn_workflow_execution(
        &mut self,
        run_id: Uuid,
        mode: Result<(WorkflowSpec, WorkflowRun), (bool, Option<String>)>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(WorkflowViewEvent::RequestExecution { run_id, mode });
    }

    pub fn launch_execution(
        &mut self,
        run_id: Uuid,
        mode: Result<(WorkflowSpec, WorkflowRun), (bool, Option<String>)>,
        mut provider: provider::Config,
        thinking: provider::Thinking,
        access: std::sync::Arc<std::sync::Mutex<tools::AccessMode>>,
        cx: &mut Context<Self>,
    ) {
        let anchor = self.anchor.clone();
        provider.credential_store = Some(anchor.clone());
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
            let mut updates_open = true;
            let final_result = loop {
                if !updates_open {
                    break result_fut.await;
                }
                futures_util::select! {
                    update = futures_util::FutureExt::fuse(update_rx.recv()) => {
                        match update {
                            Ok(run) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.upsert_workflow_run_in_ui(run, cx);
                                    cx.notify();
                                });
                            }
                            Err(_) => updates_open = false,
                        }
                    }
                    result = futures_util::FutureExt::fuse(result_fut.as_mut()) => {
                        break result;
                    }
                }
            };
            while let Ok(run) = update_rx.try_recv() {
                let _ = weak.update(cx, |this, cx| {
                    this.upsert_workflow_run_in_ui(run, cx);
                });
            }
            let _ = weak.update(cx, |this, cx| {
                this.running_tasks.remove(&run_id);
                match final_result {
                    Ok(run) => this.upsert_workflow_run_in_ui(run, cx),
                    Err(err) => this.set_workflow_notice(err, true, cx),
                }
                cx.notify();
            });
        });
        self.running_tasks.insert(run_id, task);
        cx.notify();
    }
}
