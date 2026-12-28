use super::*;
use crate::go_definition::ProcessState;
use gpui_glint::components::{BackgroundTask, BackgroundTaskState, BackgroundTasksMenu};

#[derive(Default)]
pub struct State {
    pub show: bool,
    pub host: bool,
    pub inbox: std::cell::RefCell<gpui_glint::components::BackgroundTaskInbox>,
    pub refresh: Option<Task<()>>,
}

const SERVER_PREFIX: &str = "language-server:";

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    #[ignore = "requires Go and gopls on PATH"]
    fn go_background_task_reopens_the_project_and_keeps_the_process(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("go-project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("go.mod"), "module example.com/fixture\ngo 1.21\n").unwrap();
        let file = root.join("main.go");
        std::fs::write(&file, "package fixture\n").unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (agent, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        let id = format!("{SERVER_PREFIX}go:{}", root.to_string_lossy());
        agent.update_in(window, |agent, window, cx| {
            agent.navigate(crate::Page::Projects, window, cx);
            agent.choose_project(root.clone(), cx);
            agent.project_files.update(cx, |files, cx| {
                files.open_at(file.to_string_lossy().into_owned(), None, cx);
            });
            agent.navigate(crate::Page::Chat, window, cx);
        });
        let task = |window: &mut gpui::VisualTestContext| {
            agent.read_with(window, |agent, cx| {
                agent
                    .background_tasks(cx)
                    .into_iter()
                    .find(|task| task.id == id)
                    .unwrap()
            })
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let detail = loop {
            window.run_until_parked();
            let current = task(window);
            assert_eq!(
                current.state,
                BackgroundTaskState::Running,
                "{}",
                current.detail
            );
            if current.detail.starts_with("PID ") {
                break current.detail;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "gopls did not initialize"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };

        let trigger = window.debug_bounds("background-tasks-trigger").unwrap();
        window.simulate_click(trigger.center(), Default::default());
        let selector = Box::leak(format!("background-task-{id}").into_boxed_str());
        let row = window.debug_bounds(selector).unwrap();
        window.simulate_click(row.center(), Default::default());
        agent.read_with(window, |agent, cx| {
            assert_eq!(agent.page(), crate::Page::Projects);
            assert_eq!(agent.project_files.read(cx).root(), Some(root.as_path()));
        });
        assert_eq!(task(window).detail, detail);
        assert!(window.debug_bounds("background-tasks-trigger").is_some());
    }

    #[gpui::test]
    fn background_tasks_switch_running_sessions_and_preserve_drafts(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (agent, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        let id = agent.update(window, |agent, cx| {
            let mut session = model::Session::new();
            session.project = Some(dir.path().join("other"));
            session.title = "另一个项目的任务".into();
            let id = session.id;
            agent.history.sessions.push(session);
            agent.run_mut(id).pending = Some((
                Uuid::new_v4(),
                cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(3600))
                        .await;
                }),
            ));
            agent
                .composer
                .update(cx, |composer, cx| composer.set_value("当前草稿", cx));
            cx.notify();
            id
        });
        let trigger = window.debug_bounds("background-tasks-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let selector: &'static str =
            Box::leak(format!("background-task-session:{id}").into_boxed_str());
        let row = window.debug_bounds(selector).unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        agent.read_with(window, |agent, _| {
            assert_eq!(agent.history.active, id);
            assert!(agent.history.sessions.iter().any(|s| s.draft == "当前草稿"));
            assert!(agent.session_busy(id));
            assert!(!agent.background_tasks.show);
        });
        agent.update(window, |agent, cx| {
            agent.run_mut(id).retry_status = Some("正在自动重试 (1/3)…".into());
            todo::write(
                &serde_json::json!({"todos":[
                    {"content":"检查","status":"completed"},
                    {"content":"验证","status":"in_progress"}
                ]}),
                &agent.run(id).todo_live,
            )
            .unwrap();
            let rows = agent.background_tasks(cx);
            let row = rows
                .iter()
                .find(|t| t.id == format!("session:{id}"))
                .unwrap();
            assert!(row.detail.starts_with("正在自动重试"));
            assert!(row.detail.contains("other"));
            assert!(row.detail.contains("已完成 1/2 步"));
            agent.run_mut(id).pending.take();
            agent.notify_finished_background_tasks(cx);
            assert!(agent.git_ui.toasts.read(cx).toasts().any(|toast| {
                toast.kind == gpui_glint::components::ToastKind::Success
                    && toast.message.contains("另一个项目的任务")
            }));
            agent
                .history
                .active_mut()
                .push(Role::Agent, "任务结果".into());
            cx.notify();
        });
        agent.read_with(window, |agent, cx| {
            assert_eq!(
                agent
                    .background_tasks(cx)
                    .iter()
                    .find(|t| t.id == format!("session:{id}"))
                    .unwrap()
                    .state,
                BackgroundTaskState::Completed
            );
        });
        let trigger = window.debug_bounds("background-tasks-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let row = window.debug_bounds(selector).unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        agent.read_with(window, |agent, cx| {
            assert_eq!(
                agent.history.active().messages.last().unwrap().text,
                "任务结果"
            );
            assert!(
                agent
                    .background_tasks(cx)
                    .iter()
                    .all(|t| t.id != format!("session:{id}"))
            );
        });
    }
}

impl AgentWorkspace {
    pub(super) fn start_background_tasks_refresh(&mut self, cx: &mut Context<Self>) {
        self.background_tasks.refresh = Some(cx.spawn(async move |this, cx| {
            let mut previous = Vec::new();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let result = this.update(cx, |this, cx| {
                    let current: Vec<_> = this
                        .notify_finished_background_tasks(cx)
                        .into_iter()
                        .map(|task| (task.id, task.state, task.detail))
                        .collect();
                    if current != previous {
                        previous = current;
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
    pub(super) fn notify_finished_background_tasks(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<BackgroundTask> {
        let tasks = self.background_tasks(cx);
        let finished = self
            .background_tasks
            .inbox
            .borrow_mut()
            .drain_finished_notifications();
        if finished.is_empty() {
            return tasks;
        }
        let has_lsp_event = finished.iter().any(|task| task.id.starts_with(SERVER_PREFIX));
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
        tasks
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
        self.background_tasks.show = false;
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
                self.select_terminal_tab(root.into(), terminal.entity_id());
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
            self.restore_completed_terminal(root);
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
    pub(super) fn background_tasks_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let toggle = owner.clone();
        BackgroundTasksMenu::new(self.background_tasks(cx))
            .theme(self.theme(cx))
            .open(self.background_tasks.show)
            .on_select(move |id, window, cx| {
                let _ = owner.update(cx, |this, cx| this.focus_background_task(id, window, cx));
            })
            .on_open_change(move |open, _, cx| {
                let _ = toggle.update(cx, |this, cx| {
                    this.background_tasks.show = open;
                    cx.notify();
                });
            })
            .render()
    }
}
