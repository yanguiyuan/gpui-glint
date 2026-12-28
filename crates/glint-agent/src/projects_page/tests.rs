use super::*;
use crate::*;

#[gpui::test]
fn browsing_projects_keeps_chat_session_and_preview(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update(window, |host, cx| {
        host.choose_project(first.clone(), cx);
    });
    host.update_in(window, |host, window, cx| {
        let session = host.history.active;
        let count = host.history.sessions.len();
        let chat_preview = host.file_preview.view.entity_id();
        host.navigate(crate::Page::Projects, window, cx);
        assert_eq!(host.file_preview.view.entity_id(), chat_preview);
        host.choose_project(second.clone(), cx);
        assert_eq!(host.browser_project.as_ref(), Some(&second));
        assert!(host.history.projects.contains(&second));
        assert_eq!(host.history.active, session);
        assert_eq!(host.history.sessions.len(), count);
        assert_eq!(host.history.active().project.as_ref(), Some(&first));
        host.navigate(crate::Page::Chat, window, cx);
        assert_eq!(host.file_preview.view.entity_id(), chat_preview);
        assert!(!host.file_preview.open);
        host.navigate(crate::Page::Projects, window, cx);
        assert_eq!(host.browser_project.as_ref(), Some(&second));
    });
}
#[gpui::test]
fn agentspace_select_browses_repository_without_changing_session(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let space = dir.path().join("space");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&space).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        space.join("agentspace.toml"),
        r#"[[repositories]]
name = "App"
path = "../repo"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update_in(window, |host, window, cx| {
        host.choose_project(space.clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
    });
    window.run_until_parked();
    let selected = repo.canonicalize().unwrap();
    let session = host.read_with(window, |host, _| host.history.active);
    host.update(window, |host, cx| {
        let select = host
            .browser_repositories
            .select
            .clone()
            .expect("AgentSpace select");
        assert_eq!(host.browser_repositories.options.len(), 2);
        select.update(cx, |_, cx| {
            cx.emit(SelectEvent::Changed(
                selected.to_string_lossy().into_owned().into(),
            ))
        });
    });
    window.run_until_parked();
    host.read_with(window, |host, _| {
        assert_eq!(host.browser_repositories.selected.as_ref(), Some(&selected));
        assert_eq!(host.browser_project.as_ref(), Some(&space));
        assert_eq!(host.history.active, session);
        assert_eq!(host.history.active().project.as_ref(), Some(&space));
    });
}

#[gpui::test]
fn project_page_renders_branch_selector_and_switches_worktree_without_changing_session(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let repo = dir.path().join("repo");
    let worktree = dir.path().join("repo-wt");
    std::fs::create_dir_all(&repo).unwrap();
    let run_git = |cwd: &std::path::Path, args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);
    std::fs::write(repo.join("README.md"), "hi\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/wt",
            worktree.to_str().unwrap(),
        ],
    );

    let repo_canon = repo.canonicalize().unwrap();
    let worktree_canon = worktree.canonicalize().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update_in(window, |host, window, cx| {
        host.choose_project(repo_canon.clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
    });
    window.run_until_parked();
    host.update(window, |host, cx| {
        host.git_ui.project = Some(repo_canon.clone());
        host.git_ui.repository = Some(git_project::Repository {
            current: "main".into(),
            branches: vec!["main".into(), "feat/wt".into()],
            worktree: repo_canon.clone(),
            common_dir: repo_canon.join(".git"),
            worktrees: vec![
                git_project::Worktree {
                    path: repo_canon.clone(),
                    branch: Some("refs/heads/main".into()),
                    ..Default::default()
                },
                git_project::Worktree {
                    path: worktree_canon.clone(),
                    branch: Some("refs/heads/feat/wt".into()),
                    ..Default::default()
                },
            ],
        });
        host.git_ui.refreshed = Some(std::time::Instant::now());
        cx.notify();
    });
    window.run_until_parked();
    let chat_session = host.read_with(window, |host, _| host.history.active);
    let trigger = window.debug_bounds("project-topbar-git-branch").unwrap();
    window.simulate_click(trigger.center(), Default::default());
    window.run_until_parked();
    assert!(window.debug_bounds("worktree-row").is_some());
    assert!(window.debug_bounds("open-git-graph").is_some());

    host.update(window, |host, cx| {
        assert_eq!(host.current_git_project().as_ref(), Some(&repo_canon));
        assert!(host.git_branch_selector(cx).is_some());
        host.open_browser_worktree(worktree_canon.clone(), cx);
    });
    window.run_until_parked();
    host.read_with(window, |host, _| {
        assert_eq!(host.page, crate::Page::Projects);
        assert_eq!(host.browser_project.as_ref(), Some(&worktree_canon));
        assert_eq!(host.history.active, chat_session);
        assert_eq!(host.history.active().project.as_ref(), Some(&repo_canon));
    });
}

#[gpui::test]
fn switching_project_workspaces_preserves_open_tabs_and_renders_topbar_tabs(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let first = dir.path().join("alpha");
    let second = dir.path().join("beta");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let first_file = first.join("a.rs");
    let second_file = second.join("b.rs");
    std::fs::write(&first_file, "fn alpha() {}\n").unwrap();
    std::fs::write(&second_file, "fn beta() {}\n").unwrap();

    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1400.), px(800.)));

    let first_files_id = host.update_in(window, |host, window, cx| {
        host.choose_project(first.clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
        host.project_files.update(cx, |files, cx| {
            files.open_at(first_file.to_string_lossy().into_owned(), None, cx);
        });
        host.project_files.entity_id()
    });
    window.run_until_parked();

    let second_files_id = host.update(window, |host, cx| {
        host.choose_project(second.clone(), cx);
        host.project_files.update(cx, |files, cx| {
            files.open_at(second_file.to_string_lossy().into_owned(), None, cx);
        });
        host.project_files.entity_id()
    });
    window.run_until_parked();

    assert_ne!(
        first_files_id, second_files_id,
        "each opened project should own an isolated ProjectFiles instance"
    );
    assert!(
        window.debug_bounds("project-workspace-tabs").is_some(),
        "topbar project workspace tabs should appear when 2+ projects are open"
    );

    // Click first project tab in the topbar to switch back.
    let tab0 = window
        .debug_bounds("project-workspace-tab:0")
        .expect("first project tab should render");
    window.simulate_click(tab0.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, cx| {
        assert_eq!(host.browser_project.as_ref(), Some(&first));
        assert_eq!(
            host.project_files.entity_id(),
            first_files_id,
            "switching back should reuse the preserved ProjectFiles entity"
        );
        assert_eq!(
            host.project_files.read(cx).root(),
            Some(first.as_path())
        );
    });

    // Close the first project tab; should fall back to the second project.
    let close0 = window
        .debug_bounds("project-workspace-tab-close:0")
        .expect("close button should render");
    window.simulate_click(close0.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, _| {
        assert_eq!(host.project_workspaces.len(), 1);
        assert_eq!(host.browser_project.as_ref(), Some(&second));
        assert_eq!(host.project_files.entity_id(), second_files_id);
    });
}

#[gpui::test]
fn project_metrics_fit_in_status_bar_and_hide_in_narrow_windows(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update_in(window, |host, window, cx| {
        host.choose_project(dir.path().to_owned(), cx);
        host.navigate(crate::Page::Projects, window, cx);
        host.system_metrics.snapshot = Some(system_metrics::SystemMetricsSnapshot {
            cpu_percent: 100.,
            memory_percent: 100.,
            memory_used_bytes: 1024,
            memory_total_bytes: 1024,
        });
        cx.notify();
    });
    window.simulate_resize(size(px(1000.), px(800.)));
    window.run_until_parked();
    let bar = window.debug_bounds("workspace-status-bar").unwrap();
    let usage = window.debug_bounds("project-status-system-metrics").unwrap();
    assert!(usage.top() >= bar.top() && usage.bottom() <= bar.bottom());
    assert!(usage.left() >= bar.left() && usage.right() <= bar.right());
    window.simulate_resize(size(px(640.), px(800.)));
    window.run_until_parked();
    assert!(window.debug_bounds("project-status-system-metrics").is_none());
}

#[gpui::test]
fn project_agent_sidebar_adapts_to_jetbrains_islands(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("demo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update_in(window, |host, window, cx| {
        gpui_glint::theme::set_active_theme(cx, ThemePreset::JetBrainsLight);
        host.choose_project(project.clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
        host.toggle_project_agent_sidebar(Some(window), cx);
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    window.run_until_parked();

    let explorer = window.debug_bounds("project-explorer-sidebar").unwrap();
    let resize = window.debug_bounds("project-agent-sidebar-resize").unwrap();
    let agent = window.debug_bounds("project-agent-sidebar").unwrap();
    let status_bar = window.debug_bounds("workspace-status-bar").unwrap();
    assert_eq!(resize.size.width, px(6.));
    assert_eq!(agent.left(), resize.right());
    assert_eq!(agent.top(), explorer.top());
    assert_eq!(agent.bottom(), explorer.bottom());
    assert!(status_bar.top() >= agent.bottom());
    assert!(status_bar.right() >= agent.right());
}

#[gpui::test]
fn project_workspace_tabs_overflow_arrows_wheel_and_dropdown_work(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let projects: Vec<PathBuf> = (0..7)
        .map(|i| {
            let p = dir.path().join(format!("workspace-project-long-{i}"));
            std::fs::create_dir_all(&p).unwrap();
            p
        })
        .collect();

    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1080.), px(800.)));

    host.update_in(window, |host, window, cx| {
        host.choose_project(projects[0].clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
        for project in &projects[1..] {
            host.choose_project(project.clone(), cx);
        }
    });
    window.run_until_parked();
    window.refresh().unwrap();

    let tabs_bounds = window
        .debug_bounds("project-workspace-tabs")
        .expect("project workspace tabs should render");
    assert!(
        window
            .debug_bounds("project-workspace-tabs-overflow")
            .is_some(),
        "overflow dropdown should appear when project tabs overflow"
    );

    // Reset scroll to left edge so right arrow is visible, then verify vertical wheel scrolls horizontally.
    host.update(window, |host, cx| {
        host.project_tabs_ui.scroll_anim = None;
        host.project_tabs_ui
            .scroll
            .set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    });
    window.run_until_parked();
    window.refresh().unwrap();

    assert!(
        window.debug_bounds("project-workspace-tabs-next").is_some(),
        "right scroll arrow should render at left edge"
    );
    assert!(
        window.debug_bounds("project-workspace-tabs-prev").is_none(),
        "left scroll arrow should stay hidden at left edge"
    );

    window.simulate_event(gpui::ScrollWheelEvent {
        position: tabs_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-160.))),
        modifiers: gpui::Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    window.run_until_parked();
    window.refresh().unwrap();

    let offset_after_wheel =
        host.read_with(window, |host, _| f32::from(host.project_tabs_ui.scroll.offset().x));
    assert!(
        offset_after_wheel < -10.0,
        "vertical mouse wheel should scroll project tabs horizontally, got {offset_after_wheel}"
    );
    assert!(
        window.debug_bounds("project-workspace-tabs-prev").is_some(),
        "left scroll arrow should appear after scrolling right"
    );

    // Open overflow dropdown and switch to the first project.
    let overflow_btn = window
        .debug_bounds("project-workspace-tabs-overflow")
        .expect("overflow button should render");
    window.simulate_click(overflow_btn.center(), Default::default());
    window.run_until_parked();
    window.refresh().unwrap();

    assert!(
        window.debug_bounds("project-tabs-overflow-menu").is_some(),
        "overflow dropdown menu should open"
    );
    let item0 = window
        .debug_bounds("project-tabs-overflow-item:0")
        .expect("first overflow menu item should render");
    window.simulate_click(item0.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, cx| {
        assert_eq!(host.browser_project.as_ref(), Some(&projects[0]));
        assert_eq!(
            host.project_files.read(cx).root(),
            Some(projects[0].as_path())
        );
        assert!(host.project_tabs_ui.overflow_menu.is_none());
    });
}

#[gpui::test]
fn project_workspace_tab_context_menu_closes_left_right_and_others(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let projects: Vec<PathBuf> = (0..5)
        .map(|i| {
            let p = dir.path().join(format!("p{i}"));
            std::fs::create_dir_all(&p).unwrap();
            p
        })
        .collect();

    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1600.), px(800.)));

    host.update_in(window, |host, window, cx| {
        host.choose_project(projects[0].clone(), cx);
        host.navigate(crate::Page::Projects, window, cx);
        for project in &projects[1..] {
            host.choose_project(project.clone(), cx);
        }
    });
    window.run_until_parked();

    // Right-click tab 2 (p2) -> 关闭左侧 -> closes p0, p1; keeps [p2, p3, p4], active stays p4.
    let tab2 = window
        .debug_bounds("project-workspace-tab:2")
        .expect("tab 2 should render");
    window.simulate_mouse_down(
        tab2.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.run_until_parked();
    let close_left = window
        .debug_bounds("project-tab-menu-close-left")
        .expect("close-left menu item should render");
    window.simulate_click(close_left.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, _| {
        let roots: Vec<PathBuf> = host
            .project_workspaces
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        assert_eq!(roots, vec![projects[2].clone(), projects[3].clone(), projects[4].clone()]);
        assert_eq!(host.browser_project.as_ref(), Some(&projects[4]));
    });

    // Right-click tab 0 (p2) -> 关闭右侧 -> closes p3, p4; keeps [p2], active becomes p2.
    let tab0 = window
        .debug_bounds("project-workspace-tab:0")
        .expect("tab 0 should render");
    window.simulate_mouse_down(
        tab0.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.run_until_parked();
    let close_right = window
        .debug_bounds("project-tab-menu-close-right")
        .expect("close-right menu item should render");
    window.simulate_click(close_right.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, _| {
        let roots: Vec<PathBuf> = host
            .project_workspaces
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        assert_eq!(roots, vec![projects[2].clone()]);
        assert_eq!(host.browser_project.as_ref(), Some(&projects[2]));
    });

    // Re-open p3 and p4, right-click p3 (tab 1) -> 关闭其他 -> keeps [p3], active becomes p3.
    host.update(window, |host, cx| {
        host.choose_project(projects[3].clone(), cx);
        host.choose_project(projects[4].clone(), cx);
    });
    window.run_until_parked();

    let tab1 = window
        .debug_bounds("project-workspace-tab:1")
        .expect("tab 1 should render");
    window.simulate_mouse_down(
        tab1.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.run_until_parked();
    let close_others = window
        .debug_bounds("project-tab-menu-close-others")
        .expect("close-others menu item should render");
    window.simulate_click(close_others.center(), Default::default());
    window.run_until_parked();

    host.read_with(window, |host, _| {
        let roots: Vec<PathBuf> = host
            .project_workspaces
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        assert_eq!(roots, vec![projects[3].clone()]);
        assert_eq!(host.browser_project.as_ref(), Some(&projects[3]));
        assert_eq!(host.history.open_project_workspaces, vec![projects[3].clone()]);
    });
}
