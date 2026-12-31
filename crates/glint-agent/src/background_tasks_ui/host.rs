use super::*;
use crate::go_definition::ProcessState;

impl AgentWorkspace {
    pub(crate) fn bind_background_tasks(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.background_tasks.host || self.background_tasks.subscription.is_some() {
            return;
        }
        self.background_tasks.subscription = Some(cx.subscribe_in(
            &self.background_tasks.view,
            window,
            |this, _, event: &BackgroundTasksEvent, window, cx| match event {
                BackgroundTasksEvent::Opened => {
                    this.notify_finished_background_tasks(cx);
                }
                BackgroundTasksEvent::Selected(id) => {
                    this.focus_background_task(id, window, cx);
                }
            },
        ));
    }

    pub(crate) fn start_background_tasks_refresh(&mut self, cx: &mut Context<Self>) {
        self.notify_finished_background_tasks(cx);
        self.background_tasks.refresh = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let result = this.update(cx, |this, cx| {
                    // The workbench aggregates tasks by observing the workspace.
                    // The standalone menu receives its snapshot directly.
                    if this.notify_finished_background_tasks(cx) && this.background_tasks.host {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        }));
    }
    pub fn set_host_background_tasks(&mut self, hosted: bool) {
        self.background_tasks.host = hosted;
    }
    pub(crate) fn notify_finished_background_tasks(&mut self, cx: &mut Context<Self>) -> bool {
        let tasks = self.background_tasks(cx);
        let changed = self
            .background_tasks
            .view
            .update(cx, |view, cx| view.set_tasks(tasks, cx));
        let finished = self
            .background_tasks
            .inbox
            .borrow_mut()
            .drain_finished_notifications();
        if finished.is_empty() {
            return changed;
        }
        let has_lsp_event = finished
            .iter()
            .any(|task| task.id.starts_with(SERVER_PREFIX));
        if has_lsp_event {
            self.project_files
                .update(cx, |files, cx| files.sync_lsp_notifications(cx));
        }
        self.git_ui.toasts.update(cx, |toasts, cx| {
            for task in finished {
                if task.id.starts_with(SERVER_PREFIX)
                    && matches!(task.state, BackgroundTaskState::Failed)
                {
                    // Language server failures are surfaced in the Notification Center
                    // with one-click install & restart actions.
                    continue;
                }
                let (title, kind) = match task.state {
                    BackgroundTaskState::Completed | BackgroundTaskState::Finished => (
                        format!("后台任务已完成：{}", task.label),
                        gpui_glint::components::ToastKind::Success,
                    ),
                    BackgroundTaskState::Failed => (
                        format!("后台任务失败：{}", task.label),
                        gpui_glint::components::ToastKind::Error,
                    ),
                    BackgroundTaskState::Cancelled => (
                        format!("后台任务已停止：{}", task.label),
                        gpui_glint::components::ToastKind::Info,
                    ),
                    BackgroundTaskState::Running => continue,
                };
                let description = if task.detail.is_empty() {
                    task.group
                } else {
                    format!("{} · {}", task.group, task.detail)
                };
                let toast = gpui_glint::components::Toast::new(title)
                    .kind(kind)
                    .description(description);
                toasts.push(toast, cx);
            }
        });
        changed
    }
    pub fn background_tasks(&self, cx: &App) -> Vec<BackgroundTask> {
        let mut tasks: Vec<_> = self
            .history
            .sessions
            .iter()
            .filter(|s| self.session_busy(s.id))
            .map(|s| BackgroundTask {
                id: format!("session:{}", s.id),
                label: s.title.clone(),
                detail: s
                    .project
                    .as_deref()
                    .map(ssh_project::label)
                    .unwrap_or_default(),
                group: "Agent 会话".into(),
                icon: Icon::Workflow,
                state: gpui_glint::components::BackgroundTaskState::Running,
            })
            .collect();
        tasks.extend(
            self.running_project_action_tasks(cx)
                .into_iter()
                .map(|(root, label)| BackgroundTask {
                    id: format!("action:{}", root.to_string_lossy()),
                    label,
                    detail: gpui_glint::paths::display_path(&root),
                    group: "项目操作".into(),
                    icon: Icon::Play,
                    state: gpui_glint::components::BackgroundTaskState::Running,
                }),
        );
        tasks.extend(
            self.running_terminal_tasks(cx)
                .into_iter()
                .map(|(root, _status)| BackgroundTask {
                    id: format!("terminal:{}", root.to_string_lossy()),
                    label: ssh_project::label(&root),
                    detail: gpui_glint::paths::display_path(&root),
                    group: "项目终端".into(),
                    icon: Icon::Code,
                    state: gpui_glint::components::BackgroundTaskState::Running,
                }),
        );
        tasks.extend(
            command_runner::background_commands(&self.memory_runtime.repository.anchor)
                .into_iter()
                .map(|run| BackgroundTask {
                    id: run
                        .session
                        .map(|session| format!("command:{session}:{}", run.id))
                        .unwrap_or_else(|| format!("command:{}", run.id)),
                    label: run.label,
                    detail: run
                        .root
                        .as_deref()
                        .map(ssh_project::label)
                        .unwrap_or_default(),
                    group: "命令进程".into(),
                    icon: Icon::Code,
                    state: run.state,
                }),
        );
        let files = self.project_files.read(cx);
        for (server, process) in files.language_processes() {
            let Some(root) = files.root() else { continue };
            let (state, status) = match process {
                ProcessState::Starting => (BackgroundTaskState::Running, "启动中".into()),
                ProcessState::Running(pid) => (BackgroundTaskState::Running, format!("PID {pid}")),
                ProcessState::Failed(error) => (BackgroundTaskState::Failed, error),
                ProcessState::Finished => (BackgroundTaskState::Finished, "进程已退出".into()),
            };
            tasks.push(BackgroundTask {
                id: format!(
                    "{SERVER_PREFIX}{}:{}",
                    server.extension,
                    root.to_string_lossy()
                ),
                label: format!("{} 语言服务器 ({})", server.label(), server.binary()).into(),
                detail: format!("{status} · {}", gpui_glint::paths::display_path(root)),
                group: "语言服务器".into(),
                icon: Icon::Code,
                state,
            });
        }
        // Decorate only the live rows. The inbox also uses the saved detail
        // for completion notifications, where a waiting label would be stale.
        let mut rows = self
            .background_tasks
            .inbox
            .borrow_mut()
            .update(tasks, |task| self.background_task_outcome(&task.id, cx));
        for row in &mut rows {
            if row.state.is_running()
                && let Some(id) = row
                    .id
                    .strip_prefix("session:")
                    .and_then(|s| Uuid::parse_str(s).ok())
            {
                let run = self.run(id);
                let mut status = run.activity_label();
                if let Ok(plan) = run.todo_live.lock()
                    && !plan.is_empty()
                {
                    let done = plan
                        .iter()
                        .filter(|item| item.status == todo::Status::Completed)
                        .count();
                    status = format!("{status} · 已完成 {done}/{} 步", plan.len());
                }
                row.detail = if row.detail.is_empty() {
                    status
                } else {
                    format!("{status} · {}", row.detail)
                };
            }
        }
        rows
    }
    fn background_task_outcome(&self, id: &str, cx: &App) -> BackgroundTaskState {
        if let Some(id) = id
            .strip_prefix("session:")
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            return self
                .history
                .sessions
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.messages.last())
                .map(|message| {
                    if message.role == Role::Agent {
                        BackgroundTaskState::Completed
                    } else if message.role == Role::Notice && message.text.starts_with("请求失败")
                    {
                        BackgroundTaskState::Failed
                    } else if message.role == Role::Notice && message.text.contains("已停止") {
                        BackgroundTaskState::Cancelled
                    } else {
                        BackgroundTaskState::Finished
                    }
                })
                .unwrap_or(BackgroundTaskState::Finished);
        }
        if let Some(root) = id.strip_prefix("action:") {
            return self.project_action_task_outcome(std::path::Path::new(root), cx);
        }
        if let Some(root) = id.strip_prefix("terminal:") {
            return self.terminal_task_outcome(std::path::Path::new(root), cx);
        }
        if let Some(id) = id
            .strip_prefix("command:")
            .and_then(|s| s.rsplit(':').next())
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            return command_runner::background_command_outcome(
                &self.memory_runtime.repository.anchor,
                id,
            );
        }
        BackgroundTaskState::Finished
    }
    fn focus_background_project(&mut self, root: &std::path::Path, cx: &mut Context<Self>) {
        if self.history.active().project.as_deref() == Some(root) {
            return;
        }
        let id = self
            .history
            .sessions
            .iter()
            .find(|s| s.project.as_deref() == Some(root))
            .map(|s| s.id);
        let id = id.unwrap_or_else(|| {
            let mut session = model::Session::new();
            session.project = Some(root.into());
            if !self.history.projects.iter().any(|p| p == root) {
                self.history.projects.push(root.into());
            }
            let id = session.id;
            self.history.sessions.push(session);
            id
        });
        self.switch(id, cx);
    }
    pub fn focus_background_task(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.background_tasks(cx);
        let go_root = id
            .strip_prefix(SERVER_PREFIX)
            .and_then(|rest| rest.split_once(':').map(|(_, root)| root));
        if self.background_tasks.host && go_root.is_none() {
            self.navigate(crate::Page::Chat, window, cx);
        }
        let mut opened = false;
        self.background_tasks
            .view
            .update(cx, |view, cx| view.set_open(false, cx));
        if let Some(root) = go_root {
            self.focus_go_server_project(PathBuf::from(root), window, cx);
            opened = true;
        } else if let Some(id) = id.strip_prefix("session:") {
            if let Ok(id) = Uuid::parse_str(id) {
                if self.history.sessions.iter().any(|s| s.id == id) {
                    self.switch(id, cx);
                    opened = true;
                }
            }
        } else if let Some(root) = id.strip_prefix("action:") {
            self.focus_background_project(std::path::Path::new(root), cx);
            if let Some((_, terminal)) = self.project_action_terminal(std::path::Path::new(root)) {
                self.select_terminal_tab_in(
                    std::path::Path::new(root),
                    terminal.entity_id(),
                    Some(window),
                    cx,
                );
            }
            opened = true;
            self.page = crate::Page::Chat;
            self.project_actions.panel = true;
            self.terminal_ui.open = false;
            self.file_preview.open = false;
            self.edits_ui.open = false;
        } else if let Some(root) = id.strip_prefix("terminal:") {
            let root = std::path::Path::new(root);
            if self
                .adopt_panel_repository(
                    crate::panel_repositories::Panel::Terminal,
                    &root.to_string_lossy(),
                    cx,
                )
                .as_deref()
                != Some(root)
            {
                self.focus_background_project(root, cx);
            }
            if let Some(finished) = self.terminal_ui.finished.remove(root) {
                let panel = self.ensure_terminal_panel(root.to_path_buf(), cx);
                panel.update(cx, |p, cx| {
                    p.attach_tab("终端 1", finished, Some(window), cx);
                });
            }
            self.open_project_terminal(window, cx);
            opened = true;
        } else if let Some(id) = id.strip_prefix("command:") {
            if let Some((session, _)) = id.split_once(':') {
                if let Ok(session) = Uuid::parse_str(session) {
                    if self.history.sessions.iter().any(|s| s.id == session) {
                        self.switch(session, cx);
                        self.background_tasks
                            .inbox
                            .borrow_mut()
                            .acknowledge(&format!("command:{id}"));
                        cx.notify();
                        return true;
                    }
                }
            }
            if let Some(run) =
                command_runner::background_commands(&self.memory_runtime.repository.anchor)
                    .into_iter()
                    .find(|run| run.id.to_string() == id)
            {
                if let Some(id) = run
                    .session
                    .filter(|id| self.history.sessions.iter().any(|s| s.id == *id))
                {
                    self.switch(id, cx);
                    opened = true;
                } else if let Some(root) = run.root {
                    self.focus_background_project(&root, cx);
                    opened = true;
                }
            }
        }
        if opened {
            self.background_tasks.inbox.borrow_mut().acknowledge(id);
        }
        cx.notify();
        opened
    }
}
