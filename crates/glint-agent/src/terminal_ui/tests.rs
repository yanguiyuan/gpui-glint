use super::view::key_bytes;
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
            let id = host.terminal_ui.terminals[&root].entity_id();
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
        assert!(host.terminal_ui.terminals.contains_key(&root));
        host.terminal_ui.open = false;
        window.focus(&host.focus, cx);
    });
    window.simulate_keystrokes("ctrl-`");
    window.run_until_parked();
    host.read_with(window, |host, _| {
        assert_eq!(host.page, crate::Page::Projects);
        assert!(host.terminal_ui.open && host.terminal_ui.bottom);
        assert!(host.terminal_ui.terminals.contains_key(&root));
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
            let first = host.terminal_ui.terminals[&root].clone();
            host.new_terminal_tab(root.clone(), window, cx);
            let tabs = host.terminal_tabs(&root);
            assert_eq!(tabs.len(), 2);
            let second = tabs[1].1.clone();
            assert_ne!(first.entity_id(), second.entity_id());
            assert_eq!(host.terminal_ui.active[&root], second.entity_id());
            host.terminal_ui.open = false;
            host.open_project_terminal(window, cx);
            assert_eq!(host.terminal_ui.active[&root], second.entity_id());
            assert_eq!(host.terminal_ui.terminals[&root], first);
            host.select_terminal_tab(root.clone(), first.entity_id());
            host.close_terminal_tab(&root, second.entity_id(), window, cx);
            assert_eq!(host.terminal_ui.active[&root], first.entity_id());
            assert!(!first.read(cx).stop_requested);
            assert!(second.read(cx).stop_requested);
            host.new_terminal_tab(root.clone(), window, cx);
            let extra = host.terminal_tabs(&root)[1].1.clone();
            host.close_terminal_tab(&root, first.entity_id(), window, cx);
            assert_eq!(host.terminal_ui.active[&root], extra.entity_id());
            host.open_project_terminal(window, cx);
            assert_eq!(host.terminal_tabs(&root).len(), 1);
            assert_eq!(host.terminal_ui.active[&root], extra.entity_id());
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
            let remaining = host.terminal_tabs(&root)[0].1.entity_id();
            host.close_terminal_tab(&root, remaining, window, cx);
            assert!(host.terminal_tabs(&root).is_empty());
            assert!(!host.terminal_ui.open);
        })
    });
}

#[test]
fn terminal_path_resolves_native_quoted_relative_and_location_paths() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("产物 spaces (x64).exe");
    std::fs::write(&file, "installer").unwrap();
    for text in [
        format!("Installer: {}", file.display()),
        format!("Installer: \"{}\"", file.display()),
        "Result: './产物 spaces (x64).exe:12:3'".to_owned(),
        "Result: ./产物 spaces (x64).exe.".to_owned(),
        reqwest::Url::from_file_path(&file).unwrap().to_string(),
    ] {
        let offset = text
            .find("spaces")
            .unwrap_or_else(|| text.find("%20").unwrap());
        let resolved =
            resolve_output_path(&text, offset, dir.path()).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(
            resolved.0.canonicalize().unwrap(),
            file.canonicalize().unwrap()
        );
    }
    assert!(resolve_output_path("Installer: missing.exe", 15, dir.path()).is_none());
    let text = format!("Installer: {}", file.display());
    assert!(resolve_output_path(&text, 1, dir.path()).is_none());
    assert!(
        resolve_output_path(&text, text.len() - 2, Path::new("ssh://host/project")).is_none()
    );
    #[cfg(windows)]
    {
        let native = file.to_string_lossy().replace('\\', "/");
        // Temp paths normally include a drive prefix; Git Bash uses /c/...
        let bash = format!("/{}{}", native[..1].to_lowercase(), &native[2..]);
        let offset = bash.find("spaces").unwrap();
        assert_eq!(
            resolve_output_path(&bash, offset, dir.path())
                .unwrap()
                .0
                .canonicalize()
                .unwrap(),
            file.canonicalize().unwrap()
        );
    }
}

#[test]
fn terminal_path_keeps_location_numbers_for_the_reveal_line() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("defaults.go");
    std::fs::write(&file, "package editiondefaults\n").unwrap();
    let text = format!(
        "{}:11:12: pattern editions_defaults.binpb: no matching files found",
        file.display()
    );
    let offset = text.find("defaults.go").unwrap();
    let (path, range, line) = resolve_output_link(&text, offset, dir.path()).unwrap();
    assert_eq!(path, file);
    assert_eq!(line, Some(11));
    assert!(text[range].starts_with(&*file.to_string_lossy()));
    // A bare path still resolves, just without a line to reveal.
    let plain = format!("Installer: {}", file.display());
    let offset = plain.find("defaults.go").unwrap();
    assert_eq!(
        resolve_output_link(&plain, offset, dir.path()).unwrap().2,
        None
    );
}

#[test]
fn terminal_output_resolves_http_and_https_urls() {
    let url = "https://git.example.com/org/repo/-/merge_requests/new?merge_request%5Bsource_branch%5D=feat-example-branch";
    let line = format!("remote:   {url}");
    let offset = line.find("merge_requests").unwrap();
    let (link, range) =
        resolve_output_target(&line, offset, Path::new("ssh://host/project")).unwrap();
    assert_eq!(link, OutputLink::Url(url.to_owned()));
    assert_eq!(&line[range], url);

    // Trailing punctuation outside the URL is trimmed while balanced parens are kept.
    let wrapped = "See (https://example.com/a_(b)?x=1&y=2).";
    let offset = wrapped.find("example.com").unwrap();
    let (link, range) = resolve_output_target(wrapped, offset, Path::new(".")).unwrap();
    assert_eq!(
        link,
        OutputLink::Url("https://example.com/a_(b)?x=1&y=2".to_owned())
    );
    assert_eq!(&wrapped[range], "https://example.com/a_(b)?x=1&y=2");

    // Offsets outside the URL span do not match.
    assert!(resolve_output_target(&line, 1, Path::new(".")).is_none());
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

#[test]
fn terminal_path_reassembles_soft_wraps_and_unicode_cell_offsets() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("产物 artifact.exe");
    std::fs::write(&file, "installer").unwrap();
    let mut term = Term::new(
        Default::default(),
        &Size {
            columns: 24,
            rows: 20,
        },
        alacritty_terminal::event::VoidListener,
    );
    let text = format!("产物: \x1b[32m{}\x1b[0m", file.display());
    let mut parser: alacritty_terminal::vte::ansi::Processor =
        alacritty_terminal::vte::ansi::Processor::new();
    parser.advance(&mut term, text.as_bytes());
    let point = term
        .grid()
        .display_iter()
        .find(|cell| cell.c == 'x')
        .unwrap()
        .point;
    let (line, offset) = terminal_logical_line(&term, point);
    assert_eq!(line.as_bytes()[offset], b'x');
    let (_, range, line_number) = resolve_output_link(&line, offset, dir.path()).unwrap();
    assert_eq!(line_number, None);
    assert_eq!(&line[range.clone()], file.to_string_lossy());
    let snapshot = terminal_line_snapshot(&term, point);
    let linked: Vec<_> = snapshot
        .cells
        .iter()
        .filter(|(_, bytes)| bytes.start < range.end && bytes.end > range.start)
        .collect();
    assert!(
        linked.len() > file.to_string_lossy().chars().count(),
        "wide characters include their spacer cells"
    );
    assert!(
        linked
            .iter()
            .all(|(_, bytes)| bytes.start >= range.start && bytes.end <= range.end)
    );
    assert!(
        linked.first().unwrap().0.line < linked.last().unwrap().0.line,
        "underline spans wrapped rows"
    );
    assert_eq!(
        resolve_output_path(&line, offset, dir.path())
            .unwrap()
            .0
            .canonicalize()
            .unwrap(),
        file.canonicalize().unwrap()
    );
    parser.advance(&mut term, b"\r\nmissing.exe");
    let (line, offset) = terminal_logical_line(&term, term.grid().cursor.point);
    assert!(resolve_output_path(&line, offset, dir.path()).is_none());
}

#[test]
#[cfg(windows)]
fn action_terminal_uses_same_git_bash_initialization_and_preserves_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project spaces");
    std::fs::create_dir_all(&root).unwrap();
    if shell_options(&root).unwrap().1 != "Git Bash" {
        return;
    }
    std::fs::write(root.join("Makefile"), include_str!("../../../../Makefile")).unwrap();
    let (session, _) =
        Session::start_command(&root, ThemePreset::Moonstone, Some("make -- help")).unwrap();
    session.resize(180, 45, CELL_W);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let text: String = session
            .term
            .lock()
            .grid()
            .display_iter()
            .map(|cell| cell.c)
            .collect();
        if session.listener.exited.load(Ordering::Acquire)
            && text.contains("Windows overrides: VERSION=")
        {
            assert_eq!(
                *session.listener.exit_code.lock().unwrap(),
                Some(0),
                "{text}"
            );
            assert!(!text.contains("Shim:"), "{text}");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "action did not complete (exited={}, code={:?}): {text}",
            session.listener.exited.load(Ordering::Acquire),
            session.listener.exit_code.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    let (failed, _) =
        Session::start_command(&root, ThemePreset::Moonstone, Some("exit 7")).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !failed.listener.exited.load(Ordering::Acquire) {
        assert!(
            std::time::Instant::now() < deadline,
            "failed action did not exit"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(*failed.listener.exit_code.lock().unwrap(), Some(7));
    let (stopped, _) =
        Session::start_command(&root, ThemePreset::Moonstone, Some("sleep 30")).unwrap();
    stopped.sender.send(Msg::Shutdown).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !stopped.listener.exited.load(Ordering::Acquire) {
        assert!(
            std::time::Instant::now() < deadline,
            "stopped action did not release PTY"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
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
    let original = host.read_with(window, |host, _| {
        host.terminal_ui.terminals[dir.path()].entity_id()
    });
    // Let the panel's reveal animation finish before measuring it.
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let side = window.debug_bounds("project-terminal-sidebar").unwrap();
    let button = window.debug_bounds("project-terminal-dock").unwrap();
    window.simulate_click(button.center(), Default::default());
    window.run_until_parked();
    // Let the panel's reveal animation finish before measuring it.
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let bottom = window.debug_bounds("project-terminal-sidebar").unwrap();
    assert!(bottom.size.width > side.size.width);
    assert!(bottom.size.height < side.size.height);
    host.read_with(window, |host, _| {
        assert!(host.terminal_ui.bottom);
        assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
    });
    // Let the panel's reveal animation finish before clicking its controls.
    std::thread::sleep(std::time::Duration::from_millis(250));
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let button = window.debug_bounds("project-terminal-dock").unwrap();
    window.simulate_click(button.center(), Default::default());
    window.run_until_parked();
    host.read_with(window, |host, _| {
        assert!(!host.terminal_ui.bottom);
        assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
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
    std::fs::write(
        home.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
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
    let original = host.read_with(window, |host, _| {
        host.terminal_ui.terminals[home.path()].entity_id()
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
    let backend = host.read_with(window, |host, _| {
        assert_eq!(host.history.active().project.as_deref(), Some(home.path()));
        assert_eq!(host.terminal_ui.terminals.len(), 2);
        assert_eq!(
            host.terminal_ui.terminals[home.path()].entity_id(),
            original
        );
        host.terminal_ui.terminals[&linked_root].entity_id()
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
    host.read_with(window, |host, _| {
        assert_eq!(
            host.terminal_ui.terminals[home.path()].entity_id(),
            original
        );
        assert_eq!(
            host.terminal_ui.terminals[&linked_root].entity_id(),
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
        let terminal = cx.new(|cx| TerminalView::new(dir.path().into(), cx));
        let original = terminal.entity_id();
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        host.terminal_ui
            .finished
            .insert(dir.path().into(), terminal);
        host.restore_completed_terminal(dir.path());
        assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
        assert!(!host.terminal_ui.finished.contains_key(dir.path()));
        host.restore_completed_terminal(dir.path());
        assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
    });
}

#[test]
fn terminal_font_requires_a_finite_fixed_pitch() {
    assert!(fixed_pitch(&[7.826, 7.826, 7.826, 7.826, 7.826, 7.826]));
    assert!(!fixed_pitch(&[8., 3., 12., 10., 4., 4.]));
    assert!(!fixed_pitch(&[0.; 6]));
    assert!(!fixed_pitch(&[8., f32::NAN]));
    assert!(!fixed_pitch(&[]));
}

#[test]
fn terminal_palettes_follow_every_app_theme_and_keep_text_readable() {
    fn luminance(color: u32) -> f64 {
        let channel = |value: u32| {
            let c = value as f64 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color >> 16 & 255)
            + 0.7152 * channel(color >> 8 & 255)
            + 0.0722 * channel(color & 255)
    }
    let contrast = |a, b| {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for theme in ThemePreset::ALL {
        let colors = TerminalColors::for_theme(theme);
        assert_eq!(colors.background, theme.palette().workspace);
        assert_eq!(ansi_color(256, colors), theme.palette().text);
        assert_eq!(ansi_color(257, colors), colors.background);
        assert_eq!(ansi_color(258, colors), theme.palette().accent);
        assert!(
            contrast(colors.foreground, colors.background) >= 4.5,
            "{theme:?}"
        );
        assert!(
            contrast(colors.foreground, colors.selection) >= 4.5,
            "{theme:?}"
        );
        for index in [2, 3, 5, 10, 11, 13] {
            assert!(
                contrast(colors.ansi[index], colors.background) >= 4.5,
                "{theme:?} ANSI {index}"
            );
        }
        assert_eq!(
            color(
                Color::Spec(Rgb {
                    r: 12,
                    g: 34,
                    b: 56
                }),
                colors
            ),
            0x0c2238
        );
    }
    let light = TerminalColors::for_theme(ThemePreset::Moonstone);
    let dark = TerminalColors::for_theme(ThemePreset::DarkObsidian);
    for index in 16..=255 {
        assert_eq!(ansi_color(index, light), ansi_color(index, dark));
    }
}

#[cfg(windows)]
#[test]
fn git_bash_profiles_cannot_redirect_make_shell_through_scoop_shims() {
    let dir = tempfile::tempdir().unwrap();
    let git = crate::executable::resolve("git", dir.path());
    let Some(base) = git.parent().and_then(Path::parent) else {
        return;
    };
    let bash = base.join("bin/bash.exe");
    let make = crate::executable::resolve("make", dir.path());
    if !bash.is_file() || !make.is_file() {
        return;
    }
    let home = dir.path().join("home");
    let shims = home.join("scoop/shims");
    std::fs::create_dir_all(&shims).unwrap();
    std::fs::write(shims.join("sh.exe"), "broken shim must never execute").unwrap();
    std::fs::write(
        home.join(".bash_profile"),
        format!(
            "export PATH=\"$(/usr/bin/cygpath -u -- {}):$PATH\"\nexport SHELL=sh\n",
            ssh_project::quote(&shims.to_string_lossy().replace('\\', "/"))
        ),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Makefile"),
        format!(
            "{}\nprint-shell:\n\t@echo $(SHELL)\n",
            include_str!("../../../../Makefile")
        ),
    )
    .unwrap();
    let (args, git_bin) = git_bash_startup(&bash).unwrap();
    let output = crate::child_process::command(&bash)
        .current_dir(dir.path())
        .args(args)
        .args([
            "-c",
            &format!(
                "{} -- help print-shell",
                ssh_project::quote(&make.to_string_lossy().replace('\\', "/"))
            ),
        ])
        .env("HOME", home.to_string_lossy().replace('\\', "/"))
        .env("CHERE_INVOKING", "1")
        .env("MSYSTEM", "MINGW64")
        .env("GLINT_NATIVE_GIT_BIN", &git_bin)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("Windows overrides: VERSION="), "{stdout}");
    assert!(
        stdout.lines().any(
            |line| line.ends_with("/usr/bin/bash.exe") || line.ends_with("/usr/bin/sh.exe")
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("scoop/shims"), "{stdout}");
    assert!(!stderr.contains("Shim:"), "{stderr}");
}

#[cfg(windows)]
#[test]
fn git_bash_profiles_cannot_redirect_go_children_through_scoop_shims() {
    let dir = tempfile::tempdir().unwrap();
    let git = crate::executable::resolve("git", dir.path());
    let bash = git
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("bin/bash.exe");
    if !bash.is_file() {
        return;
    }
    let go = crate::executable::resolve("go", dir.path());
    if !go.is_file() {
        return;
    }
    let source = dir.path().join("probe.go");
    std::fs::write(
        &source,
        r#"package main
import ("fmt"; "os"; "os/exec")
func main() {
 p, err := exec.LookPath("git"); if err != nil { panic(err) }
 fmt.Println("GLINT_NATIVE_GIT=" + p)
 fmt.Println("GLINT_PROFILE=" + os.Getenv("GLINT_PROFILE_SOURCED"))
 out, err := exec.Command("git", "--version").CombinedOutput()
 fmt.Print(string(out)); if err != nil { panic(err) }
}
"#,
    )
    .unwrap();
    let probe = dir.path().join("probe.exe");
    let built = crate::child_process::command(go)
        .current_dir(dir.path())
        .env("GO111MODULE", "off")
        .env("GOTOOLCHAIN", "local")
        .arg("build")
        .arg("-o")
        .arg(&probe)
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let home = dir.path().join("home");
    let shims = home.join("scoop/shims");
    std::fs::create_dir_all(&shims).unwrap();
    std::fs::write(shims.join("git.exe"), "broken shim must never execute").unwrap();
    std::fs::write(
        home.join(".bash_profile"),
        format!(
        "export GLINT_PROFILE_SOURCED=1\nexport PATH=\"$(/usr/bin/cygpath -u -- {}):$PATH\"\n",
            ssh_project::quote(&shims.to_string_lossy().replace('\\', "/"))
        ),
    )
    .unwrap();
    let (args, git_bin) = git_bash_startup(&bash).unwrap();
    let output = crate::child_process::command(&bash)
        .current_dir(dir.path())
        .args(args)
        .args([
            "-c",
            &format!(
                "exec {}",
                ssh_project::quote(&probe.to_string_lossy().replace('\\', "/"))
            ),
        ])
        .env("HOME", home.to_string_lossy().replace('\\', "/"))
        .env("CHERE_INVOKING", "1")
        .env("MSYSTEM", "MINGW64")
        .env("GLINT_NATIVE_GIT_BIN", &git_bin)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("GLINT_PROFILE=1"), "{stdout}");
    assert!(stdout.contains("git version"), "{stdout}");
    let executable = stdout
        .lines()
        .find_map(|line| line.strip_prefix("GLINT_NATIVE_GIT="))
        .unwrap();
    assert_eq!(Path::new(executable).parent().unwrap(), git_bin);
    assert!(!executable.contains("shims"));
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
    let view = host.read_with(window, |host, _| {
        host.terminal_ui.terminals[dir.path()].clone()
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !view.read_with(window, |view, _| view.session.is_some()) {
        assert!(
            std::time::Instant::now() < deadline,
            "terminal startup timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
        window.run_until_parked();
    }
    view.read_with(window, |view, _| {
        assert!(view.cell_width.is_finite() && view.cell_width > 0.);
        assert_ne!(view.font.family.as_ref(), "monospace");
        let session = view.session.as_ref().unwrap();
        let expected =
            ((f32::from(view.bounds.size.width) / view.cell_width) as usize).clamp(2, 500);
        assert_eq!(session.term.lock().columns(), expected);
        assert_eq!(
            session.listener.size.lock().unwrap().cell_width,
            view.cell_width.round() as u16
        );
        let position = point(
            view.bounds.left() + px(view.cell_width * 4.5),
            view.bounds.top() + px(CELL_H * 2.5),
        );
        assert_eq!(
            view.grid_point(position).column.0,
            4,
            "selection must follow the measured glyph width"
        );
    });
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.terminal_ui.open = false;
            host.open_project_terminal(window, cx);
            assert_eq!(
                host.terminal_ui.terminals[dir.path()].entity_id(),
                view.entity_id()
            );
            assert_eq!(host.terminal_ui.terminals.len(), 1);
        })
    });
    let label = view.read_with(window, |view, _| {
        view.session.as_ref().unwrap().label.clone()
    });
    let term = view.read_with(window, |view, _| {
        view.session.as_ref().unwrap().term.clone()
    });
    let original_theme = host.read_with(window, |host, cx| host.theme(cx));
    for theme in [ThemePreset::DarkObsidian, original_theme] {
        host.update(window, |_, cx| {
            gpui_glint::theme::set_active_theme(cx, theme);
        });
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            let session = view.session.as_ref().unwrap();
            assert!(
                Arc::ptr_eq(&term, &session.term),
                "theme changes must preserve the running shell"
            );
            assert_eq!(
                *session.listener.colors.lock().unwrap(),
                TerminalColors::for_theme(theme)
            );
            assert_eq!(view.theme(cx), theme);
        });
    }
    if label == "Git Bash" {
        window.update(|window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                "printf '\\n\\120\\101\\123\\124\\105\\137\\117\\113\\075\\061\\n'".into(),
            ));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("ctrl-v enter");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            window.run_until_parked();
            let text = view.read_with(window, |view, _| {
                view.session
                    .as_ref()
                    .map(|s| {
                        s.term
                            .lock()
                            .grid()
                            .display_iter()
                            .map(|c| c.c)
                            .collect::<String>()
                    })
                    .unwrap_or_default()
            });
            if text.contains("PASTE_OK=1") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "terminal keyboard/paste did not reach shell: {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.replace_and_mark_text_in_range(None, "中", None, window, cx);
                assert_eq!(view.preedit, "中");
                view.unmark_text(window, cx);
                assert!(view.preedit.is_empty());
            })
        });
        window.simulate_input(
            "printf '\\n\\124\\131\\120\\105\\104\\137\\117\\113\\075\\061\\n'; : 中文",
        );
        window.simulate_keystrokes("enter");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            window.run_until_parked();
            let text: String = view.read_with(window, |view, _| {
                view.session
                    .as_ref()
                    .unwrap()
                    .term
                    .lock()
                    .grid()
                    .display_iter()
                    .map(|cell| cell.c)
                    .collect()
            });
            if text.contains("TYPED_OK=1") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "typed text did not reach shell: {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        view.update(window, |view, _| {
            let mut term = view.session.as_ref().unwrap().term.lock();
            let cells: Vec<_> = term
                .grid()
                .display_iter()
                .map(|cell| (cell.point, cell.c))
                .collect();
            let marker: Vec<_> = "TYPED_OK=1".chars().collect();
            let start = cells
                .windows(marker.len())
                .position(|cells| cells.iter().map(|(_, c)| *c).eq(marker.iter().copied()))
                .unwrap();
            let mut selection =
                Selection::new(SelectionType::Simple, cells[start].0, Side::Left);
            selection.update(cells[start + marker.len() - 1].0, Side::Right);
            term.selection = Some(selection);
        });
        window.simulate_keystrokes("ctrl-c");
        window.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("TYPED_OK=1")
            )
        });
        view.update(window, |view, _| {
            view.session.as_ref().unwrap().term.lock().selection = None
        });
        window.simulate_input("touch glint_ctrl_c_should_not_run");
        window.simulate_keystrokes("ctrl-c enter");
        window.simulate_input("printf '\\nINTERRUPT_%s=1\\n' OK");
        window.simulate_keystrokes("enter");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            window.run_until_parked();
            let text: String = view.read_with(window, |view, _| {
                view.session
                    .as_ref()
                    .unwrap()
                    .term
                    .lock()
                    .grid()
                    .display_iter()
                    .map(|cell| cell.c)
                    .collect()
            });
            if text.contains("INTERRUPT_OK=1") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Ctrl+C did not return to shell: {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!dir.path().join("glint_ctrl_c_should_not_run").exists());
    }
}

#[test]
fn terminal_keys_preserve_interrupts_and_application_cursor_mode() {
    assert_eq!(key_bytes("c", true, false, false, false).unwrap(), vec![3]);
    assert_eq!(
        key_bytes("up", false, false, false, true).unwrap(),
        b"\x1bOA"
    );
    assert_eq!(
        key_bytes("up", false, false, false, false).unwrap(),
        b"\x1b[A"
    );
    assert_eq!(
        key_bytes("tab", false, false, true, false).unwrap(),
        b"\x1b[Z"
    );
    assert_eq!(key_bytes("中", false, false, false, false), None);
}

#[test]
#[cfg(windows)]
fn git_bash_starts_in_project_and_keeps_shell_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project spaces");
    std::fs::create_dir_all(root.join("child")).unwrap();
    let (options, label) = shell_options(&root).unwrap();
    assert_eq!(options.working_directory.as_ref(), Some(&root));
    if label != "Git Bash" {
        return;
    }
    assert_eq!(
        options.env.get("CHERE_INVOKING").map(String::as_str),
        Some("1")
    );
    let (session, _) = Session::start(&root, ThemePreset::Moonstone).unwrap();
    session.resize(160, 45, CELL_W);
    session.input(
        b"printf '\\nROOT_CHECK='; pwd -W\rcd child\rprintf '\\nSTATE_CHECK='; pwd -W\r"
            .to_vec(),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let text: String = session
            .term
            .lock()
            .grid()
            .display_iter()
            .map(|cell| cell.c)
            .collect();
        let root_text = root.to_string_lossy().replace('\\', "/");
        if text.contains(&format!("STATE_CHECK={root_text}/child")) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "shell cwd/state not received: {text}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(session.term.lock().columns(), 160);
    session.input(b"exit\r".to_vec());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !session.listener.exited.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline, "shell did not exit");
        std::thread::sleep(Duration::from_millis(30));
    }
}
