use super::*;
use std::time::Duration;

#[gpui::test]
fn git_log_switches_to_new_and_existing_terminal_without_reentering_files(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    cx.update(|cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir(&root).unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    host.update_in(window, |host, window, cx| {
        gpui_glint::theme::set_active_theme(cx, ThemePreset::JetBrainsLight);
        host.navigate(crate::Page::Projects, window, cx);
        host.choose_project(root.clone(), cx);
        host.toggle_project_git_log(window, cx);
    });
    let mut first = None;
    for (selector, terminal_open) in [
        ("project-bottom-switch-terminal", true),
        ("project-terminal-switch-git-log", false),
        ("project-bottom-switch-terminal", true),
    ] {
        window.run_until_parked();
        let button = window.debug_bounds(selector).expect(selector);
        window.update(|window, cx| window.simulate_mouse_move(button.center(), cx));
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert_eq!(host.project_terminal_open(), terminal_open, "{selector}");
            assert_eq!(host.project_git_log_open(cx), !terminal_open);
            let id = host.primary_terminal(&root, cx).unwrap().entity_id();
            assert_eq!(*first.get_or_insert(id), id);
        });
    }
}

#[gpui::test]
fn project_page_terminal_stays_below_files_for_command_and_shortcut(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("browse");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    host.update_in(window, |host, window, cx| {
        host.history.active_mut().project = Some(dir.path().to_path_buf());
        host.navigate(crate::Page::Projects, window, cx);
        host.choose_project(root.clone(), cx);
        host.commands.pending = Some("project-terminal".into());
        host.execute_pending_command(window, cx);
        assert_eq!(host.page, crate::Page::Projects);
        assert!(host.terminal_ui.bottom);
        assert!(host.primary_terminal(&root, cx).is_some());
        host.terminal_ui.open = false;
        window.focus(&host.focus, cx);
    });
    window.simulate_keystrokes("ctrl-`");
    window.run_until_parked();
    host.read_with(window, |host, cx| {
        assert_eq!(host.page, crate::Page::Projects);
        assert!(host.terminal_ui.open && host.terminal_ui.bottom);
        assert!(host.primary_terminal(&root, cx).is_some());
    });
    let terminal = window.debug_bounds("project-terminal-sidebar").unwrap();
    assert!(terminal.origin.y > px(300.));
}

#[gpui::test]
fn terminal_tabs_keep_sessions_when_switching_hiding_and_closing(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.history.active_mut().project = Some(root.clone());
            host.open_project_terminal(window, cx);
            let first = host.primary_terminal(&root, cx).unwrap();
            host.new_terminal_tab(root.clone(), window, cx);
            let tabs = host.terminal_tabs(&root, cx);
            assert_eq!(tabs.len(), 2);
            let second = tabs[1].1.clone();
            assert_ne!(first.entity_id(), second.entity_id());
            let panel = host.terminal_ui.panels[&root].clone();
            assert_eq!(panel.read(cx).active_tab_id(), Some(second.entity_id().as_u64()));
            host.terminal_ui.open = false;
            host.open_project_terminal(window, cx);
            assert_eq!(panel.read(cx).active_tab_id(), Some(second.entity_id().as_u64()));
            assert_eq!(host.primary_terminal(&root, cx).unwrap(), first);
            host.select_terminal_tab_in(&root, first.entity_id(), None, cx);
            host.close_terminal_tab(&root, second.entity_id(), window, cx);
            assert_eq!(panel.read(cx).active_tab_id(), Some(first.entity_id().as_u64()));
            assert!(!first.read(cx).stop_requested());
            assert!(second.read(cx).stop_requested());
            host.new_terminal_tab(root.clone(), window, cx);
            let extra = host.terminal_tabs(&root, cx)[1].1.clone();
            host.close_terminal_tab(&root, first.entity_id(), window, cx);
            assert_eq!(panel.read(cx).active_tab_id(), Some(extra.entity_id().as_u64()));
            host.open_project_terminal(window, cx);
            assert_eq!(host.terminal_tabs(&root, cx).len(), 1);
            assert_eq!(panel.read(cx).active_tab_id(), Some(extra.entity_id().as_u64()));
        })
    });
    window.run_until_parked();
    assert!(window.debug_bounds("project-terminal-sidebar").is_some());
    assert!(window.debug_bounds("project-terminal-input").is_some());
    let header = window.debug_bounds("closable-tabs-header").unwrap();
    let input = window.debug_bounds("project-terminal-input").unwrap();
    let hide = window.debug_bounds("project-terminal-hide").unwrap();
    assert!(header.size.height <= px(48.));
    assert!((input.top() - header.bottom()).abs() <= px(1.));
    assert!(hide.top() >= header.top() && hide.bottom() <= header.bottom());
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            let remaining = host.terminal_tabs(&root, cx)[0].1.entity_id();
            host.close_terminal_tab(&root, remaining, window, cx);
            assert!(host.terminal_tabs(&root, cx).is_empty());
        })
    });
    window.run_until_parked();
    host.read_with(window, |host, _| {
        assert!(!host.terminal_ui.open);
    });
}

#[test]
fn terminal_output_executables_are_revealed_instead_of_previewed() {
    let root = Path::new("output");
    for name in ["Setup.EXE", "Installer.dmg", "Package.pkg", "App.app"] {
        let executable = OpenFile {
            path: root.join(name),
            line: None,
        };
        assert!(
            executable.preview_target(root).is_none(),
            "{name} should be revealed instead of previewed"
        );
    }

    let source = OpenFile {
        path: root.join("main.rs"),
        line: Some(12),
    };
    let preview = source.preview_target(root).unwrap();
    assert_eq!(preview.root.as_deref(), Some(root));
    assert_eq!(Path::new(&preview.path), source.path);
    assert_eq!(preview.line, Some(12));
}

#[gpui::test]
fn docking_terminal_keeps_the_same_session_and_only_renders_one_position(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.history.active_mut().project = Some(dir.path().into());
            host.open_project_terminal(window, cx);
        })
    });
    window.run_until_parked();
    let original = host.read_with(window, |host, cx| {
        host.primary_terminal(dir.path(), cx).unwrap().entity_id()
    });
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let side = window.debug_bounds("project-terminal-sidebar").unwrap();
    let button = window.debug_bounds("project-terminal-dock").unwrap();
    window.simulate_click(button.center(), Default::default());
    window.run_until_parked();
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let bottom = window.debug_bounds("project-terminal-sidebar").unwrap();
    assert!(bottom.size.width > side.size.width);
    assert!(bottom.size.height < side.size.height);
    host.read_with(window, |host, cx| {
        assert!(host.terminal_ui.bottom);
        assert_eq!(
            host.primary_terminal(dir.path(), cx).unwrap().entity_id(),
            original
        );
    });
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let button = window.debug_bounds("project-terminal-dock").unwrap();
    window.simulate_click(button.center(), Default::default());
    window.run_until_parked();
    host.read_with(window, |host, cx| {
        assert!(!host.terminal_ui.bottom);
        assert_eq!(
            host.primary_terminal(dir.path(), cx).unwrap().entity_id(),
            original
        );
    });
}

#[gpui::test]
fn agentspace_terminal_switch_keeps_each_repository_shell(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    let home = tempfile::tempdir().unwrap();
    let linked = tempfile::tempdir().unwrap();
    let linked_root = linked.path().canonicalize().unwrap();
    std::fs::write(
        home.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    std::fs::write(
        home.path().join(crate::agentspace::CONFIG_FILE),
        format!(
            "[[repositories]]\nname='backend'\npath='{}'\n",
            linked.path().to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(home.path().join("sessions.json"), cx)
    });
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.history.active_mut().project = Some(home.path().into());
            host.open_project_terminal(window, cx);
        })
    });
    window.run_until_parked();
    let original = host.read_with(window, |host, cx| {
        host.primary_terminal(home.path(), cx).unwrap().entity_id()
    });
    let select = host.update(window, |host, cx| {
        host.repository_select(crate::panel_repositories::Panel::Terminal, cx)
            .unwrap()
    });
    select.update(window, |_, cx| {
        cx.emit(gpui_glint::components::SelectEvent::Changed(
            linked_root.to_string_lossy().into_owned().into(),
        ))
    });
    window.run_until_parked();
    let backend = host.read_with(window, |host, cx| {
        assert_eq!(host.history.active().project.as_deref(), Some(home.path()));
        assert_eq!(host.terminal_ui.panels.len(), 2);
        assert_eq!(
            host.primary_terminal(home.path(), cx).unwrap().entity_id(),
            original
        );
        host.primary_terminal(&linked_root, cx).unwrap().entity_id()
    });
    for value in [
        home.path().to_string_lossy().into_owned(),
        linked_root.to_string_lossy().into_owned(),
    ] {
        select.update(window, |_, cx| {
            cx.emit(gpui_glint::components::SelectEvent::Changed(value.into()))
        });
        window.run_until_parked();
    }
    for root in [home.path(), linked_root.as_path()] {
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.focus_background_task(
                    &format!("terminal:{}", root.to_string_lossy()),
                    window,
                    cx,
                );
                assert_eq!(
                    host.panel_repository_root(crate::panel_repositories::Panel::Terminal)
                        .as_deref(),
                    Some(root)
                );
                assert_eq!(host.history.active().project.as_deref(), Some(home.path()));
            })
        });
    }
    host.read_with(window, |host, cx| {
        assert_eq!(
            host.primary_terminal(home.path(), cx).unwrap().entity_id(),
            original
        );
        assert_eq!(
            host.primary_terminal(&linked_root, cx).unwrap().entity_id(),
            backend
        );
    });
}

#[gpui::test]
fn completed_terminal_task_restores_original_output_view(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    host.update(window, |host, cx| {
        let terminal = cx.new(|cx| TerminalView::new(dir.path().to_path_buf(), cx));
        let original = terminal.entity_id();
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        host.terminal_ui
            .finished
            .insert(dir.path().into(), terminal);
        host.restore_completed_terminal_in(dir.path(), cx);
        assert_eq!(
            host.primary_terminal(dir.path(), cx).unwrap().entity_id(),
            original
        );
        assert!(!host.terminal_ui.finished.contains_key(dir.path()));
        host.restore_completed_terminal_in(dir.path(), cx);
        assert_eq!(
            host.primary_terminal(dir.path(), cx).unwrap().entity_id(),
            original
        );
    });
}

#[gpui::test]
fn terminal_command_reuses_project_shell_and_accepts_keyboard_paste(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(crate::initialize);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.open_project_terminal(window, cx);
            assert!(!host.terminal_ui.open);
            host.history.active_mut().project = Some(dir.path().into());
            host.commands.pending = Some("project-terminal".into());
            host.execute_pending_command(window, cx);
        })
    });
    window.run_until_parked();
    let view = host.read_with(window, |host, cx| {
        host.primary_terminal(dir.path(), cx).unwrap()
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !view.read_with(window, |view, _| view.is_session_ready()) {
        assert!(
            std::time::Instant::now() < deadline,
            "terminal startup timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
        window.run_until_parked();
    }
    view.read_with(window, |view, _| {
        assert!(view.cell_width().is_finite() && view.cell_width() > 0.);
        assert_ne!(view.font().family.as_ref(), "monospace");
        let expected =
            ((f32::from(view.bounds().size.width) / view.cell_width()) as usize).clamp(2, 500);
        assert_eq!(view.columns(), expected);
    });
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.terminal_ui.open = false;
            host.open_project_terminal(window, cx);
            assert_eq!(
                host.primary_terminal(dir.path(), cx).unwrap().entity_id(),
                view.entity_id()
            );
            assert_eq!(host.terminal_tabs(dir.path(), cx).len(), 1);
        })
    });
    let original_theme = host.read_with(window, |host, cx| host.theme(cx));
    for theme in [ThemePreset::DarkObsidian, original_theme] {
        host.update(window, |_, cx| {
            gpui_glint::theme::set_active_theme(cx, theme);
        });
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert_eq!(view.theme(cx), theme);
            assert!(view.is_session_ready());
        });
    }
}
