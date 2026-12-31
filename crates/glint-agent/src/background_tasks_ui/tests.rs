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
    let (agent, window) =
        cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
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
    // Switching projects also starts a Git repository probe on the Tokio runtime.
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (agent, window) =
        cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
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
    agent.read_with(window, |agent, cx| {
        assert_eq!(agent.history.active, id);
        assert!(agent.history.sessions.iter().any(|s| s.draft == "当前草稿"));
        assert!(agent.session_busy(id));
        assert!(!agent.background_tasks.view.read(cx).open);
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

#[gpui::test]
fn polling_refreshes_open_menu_and_hosted_notifications(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (agent, window) =
        cx.add_window_view(|_, cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
    let trigger = window.debug_bounds("background-tasks-trigger").unwrap();
    window.simulate_click(trigger.center(), Default::default());
    let id = agent.update(window, |agent, cx| {
        let id = agent.history.active;
        agent.run_mut(id).pending = Some((
            Uuid::new_v4(),
            cx.spawn(async move |_, _| std::future::pending::<()>().await),
        ));
        // No notify: a change arriving from a worker must be picked up by the timer.
        id
    });
    let selector: &'static str =
        Box::leak(format!("background-task-session:{id}").into_boxed_str());
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    window.run_until_parked();
    assert!(window.debug_bounds(selector).is_some());
    agent.update(window, |agent, cx| {
        assert!(agent.background_tasks.view.read(cx).open);
        agent.set_host_background_tasks(true);
        cx.notify();
    });
    window.run_until_parked();
    assert!(window.debug_bounds("background-tasks-trigger").is_none());
    agent.update(window, |agent, _| {
        agent.run_mut(id).pending.take();
        agent.history.active_mut().push(Role::Agent, "完成".into());
    });
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    window.run_until_parked();
    agent.read_with(window, |agent, cx| {
        let rows = &agent.background_tasks.view.read(cx).tasks;
        assert!(
            rows.iter().any(|row| row.id == format!("session:{id}")
                && row.state == BackgroundTaskState::Completed)
        );
        assert!(
            agent
                .git_ui
                .toasts
                .read(cx)
                .toasts()
                .any(|toast| toast.kind == gpui_glint::components::ToastKind::Success)
        );
    });
}
