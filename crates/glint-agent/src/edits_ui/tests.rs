use glint_ide::conflict_view::conflict_submission;
    use super::*;

    #[gpui::test]
    fn commit_footer_keeps_drafts_and_requires_message_and_staged_files(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let repo = tempfile::tempdir().unwrap();
        crate::workspace_diff::tests::git_ok(repo.path(), &["init"]);
        std::fs::write(repo.path().join("new.txt"), "staged\n").unwrap();
        crate::workspace_diff::tests::git_ok(repo.path(), &["add", "new.txt"]);
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let root = inventory.root.clone();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        let editor = window.debug_bounds("diff-commit-message").unwrap();
        let submit = window.debug_bounds("diff-commit-submit").unwrap();
        assert!(editor.contains(&submit.center()));
        assert!((editor.right() - submit.right() - px(9.)).abs() <= px(1.));
        assert!((editor.bottom() - submit.bottom() - px(9.)).abs() <= px(1.));
        let message = "feat: sidebar commit\n\nDescribe the staged changes.";
        window.simulate_click(editor.origin + point(px(12.), px(12.)), Default::default());
        window.simulate_keystrokes("enter");
        host.update(window, |host, cx| {
            assert!(!host.can_commit_workspace(cx));
            let entry = host.git_commit.read(cx).draft(&root).unwrap();
            assert_eq!(entry.read(cx).value(), "\n");
            entry.update(cx, |entry, cx| entry.set_value("  ", cx));
            assert!(!host.can_commit_workspace(cx));
            entry.update(cx, |entry, cx| entry.set_value(message, cx));
            assert!(host.can_commit_workspace(cx));
            let sources = host.edits_ui.workspace_sources.clone();
            host.edits_ui.workspace_sources = Rc::new(HashMap::new());
            assert!(!host.can_commit_workspace(cx));
            host.edits_ui.workspace_sources = sources;
            host.edits_ui.workspace_mode = false;
            assert!(!host.can_commit_workspace(cx));
            host.edits_ui.workspace_mode = true;
            host.edits_ui.expanded = true;
            assert_eq!(entry.read(cx).value(), message);
            assert!(host.can_commit_workspace(cx));
            cx.notify();
        });
        for viewport in [size(px(1440.), px(1000.)), size(px(900.), px(500.))] {
            window.simulate_resize(viewport);
            window.run_until_parked();
            let navigation = window.debug_bounds("expanded-diff-navigation").unwrap();
            let tree = window.debug_bounds("diff-navigation-tree").unwrap();
            let footer = window.debug_bounds("diff-commit-footer").unwrap();
            let detail = window.debug_bounds("expanded-diff-content").unwrap();
            assert!(footer.left() >= navigation.left());
            assert!(footer.right() <= navigation.right() + px(1.));
            assert!((footer.bottom() - navigation.bottom()).abs() <= px(1.));
            assert!(tree.bottom() <= footer.top() + px(1.));
            assert!(detail.left() >= footer.right());
            assert!((detail.bottom() - footer.bottom()).abs() <= px(1.));
        }
        // Empty inventories use the alternate navigation renderer too.
        host.update(window, |host, cx| {
            host.edits_ui.workspace_sources = Rc::new(HashMap::new());
            host.edits_ui.workspace_files = Rc::new(Vec::new());
            cx.notify();
        });
        window.run_until_parked();
        let navigation = window.debug_bounds("expanded-diff-navigation").unwrap();
        let footer = window.debug_bounds("diff-commit-footer").unwrap();
        assert!(footer.right() <= navigation.right() + px(1.));
        assert!((footer.bottom() - navigation.bottom()).abs() <= px(1.));
    }

    #[gpui::test]
    fn workspace_tree_folders_keep_diff_state_and_settings_switch_back_to_list(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("sessions.json");
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(path.clone(), cx);
            host.edits_ui.open = true;
            host.edits_ui.expanded = false;
            host.edits_ui.workspace_mode = true;
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.workspace_files = Rc::new(vec![
                change("root.rs", "new\n"),
                change("src/a.rs", "new\n"),
                change("src/nested/b.rs", "new\n"),
                change("tests/a.rs", "new\n"),
            ]);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        let file = window.debug_bounds("edit-file:src/a.rs").unwrap();
        window.simulate_click(file.center(), Default::default());
        window.run_until_parked();
        let view = host.read_with(window, |host, cx| {
            let views = host.edits_ui.file_views.borrow();
            let view = views
                .values()
                .find(|view| view.read(cx).file.label == "src/a.rs")
                .unwrap()
                .clone();
            assert!(view.read(cx).expanded && view.read(cx).card.is_some());
            assert_eq!(view.read(cx).tree_depth, Some(1));
            view
        });
        let directory = window.debug_bounds("workspace-directory:src").unwrap();
        window.simulate_click(directory.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert_eq!(
                host.edits_ui
                    .virtual_files
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .state
                    .item_count(),
                4
            );
            assert!(view.read(cx).expanded);
        });
        let directory = window.debug_bounds("workspace-directory:src").unwrap();
        window.simulate_click(directory.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert_eq!(
                host.edits_ui
                    .virtual_files
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .state
                    .item_count(),
                7
            );
            assert!(view.read(cx).expanded && view.read(cx).card.is_some());
        });
        host.update(window, |host, cx| {
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::Appearance;
            cx.notify();
        });
        window.run_until_parked();
        let list = window.debug_bounds("workspace-display-list").unwrap();
        window.simulate_click(list.center(), Default::default());
        host.update(window, |host, cx| {
            assert!(host.history.workspace_display == crate::workspace_tree::DisplayMode::List);
            host.history.save(&path).unwrap();
            assert!(
                model::History::load(&path).unwrap().workspace_display
                    == crate::workspace_tree::DisplayMode::List
            );
            host.page = crate::Page::Chat;
            cx.notify();
        });
        window.run_until_parked();
        host.read_with(window, |_, cx| {
            assert_eq!(view.read(cx).tree_depth, None);
            assert!(view.read(cx).expanded && view.read(cx).card.is_some());
        });
    }

    #[gpui::test]
    fn workspace_tree_virtualizes_thousands_of_nested_files(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.edits_ui.open = true;
            host.edits_ui.expanded = true;
            host.edits_ui.workspace_mode = true;
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.workspace_files = Rc::new(
                (0..5000)
                    .map(|index| change(&format!("vendor/{index:04}.rs"), "new\n"))
                    .collect(),
            );
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let list = host.read_with(window, |host, _| {
            assert_eq!(host.edits_ui.file_views.borrow().len(), 1);
            assert_eq!(
                host.edits_ui.tree_cache.borrow().as_ref().unwrap().2.len(),
                5001
            );
            host.edits_ui
                .navigation
                .borrow()
                .as_ref()
                .unwrap()
                .1
                .clone()
        });
        list.update(window, |list, cx| list.scroll_to_row(4001, cx));
        window.run_until_parked();
        let file = window
            .debug_bounds("change-file:vendor/4000.rs:false")
            .unwrap();
        window.simulate_click(file.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:vendor/4000.rs").is_some());
        host.read_with(window, |host, cx| {
            let views = host.edits_ui.file_views.borrow();
            assert_eq!(views.len(), 2, "only selected files create Diff views");
            assert!(views.values().all(|view| view.read(cx).card.is_some()));
        });
    }

    #[test]
    fn conflict_requests_attach_the_snapshot_as_a_highlighted_diff_reference() {
        let repo = crate::merge_conflicts::tests::conflicted();
        let file = crate::merge_conflicts::load(repo.path())
            .unwrap()
            .0
            .remove(0);
        let submission = conflict_submission(&file);
        let reference = &submission.references[0];
        assert_eq!(reference.icon(), gpui_glint::components::Icon::GitConflict);
        assert!(submission.text.ends_with(&reference.token));
        // History keeps the compact token; the raw snapshot is not inlined.
        let display = crate::model::MessageDisplay::from_submission(&submission).unwrap();
        assert_eq!(display.attachments.len(), 1);
        assert_eq!(
            display.attachments[0].excerpt.as_deref(),
            Some(file.original.as_str())
        );
        assert!(!display.text.contains("<<<<<<<"));
        let markdown = display.markdown(uuid::Uuid::new_v4(), 0);
        assert!(markdown.contains("glint-paste://"));
        assert!(!markdown.contains("<<<<<<<"));
        // The model still receives the full snapshot through the reference prompt.
        let prompt = submission.prompt_text();
        assert!(prompt.contains("冲突文件快照"));
        assert!(prompt.contains(&file.original));
    }

    #[gpui::test]
    fn thousands_of_workspace_files_only_render_visible_rows_and_load_disclosed_diff(
        cx: &mut gpui::TestAppContext,
    ) {
        let repo = crate::workspace_diff::tests::many_files(3089);
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let started = std::time::Instant::now();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.expanded = false;
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let initial = started.elapsed();
        let list = host.read_with(window, |host, cx| {
            let views = host.edits_ui.file_views.borrow();
            assert!(views.len() < 64, "created {} views", views.len());
            assert!(views.values().all(
                    |view| view.read(cx).loaded.is_none() && view.read(cx).load_task.is_none()
                ));
            host.edits_ui
                .grouped_list
                .borrow()
                .as_ref()
                .unwrap()
                .2
                .clone()
        });
        // Leave room below the target so the following row remains visible
        // after opening the Diff; off-screen rows are intentionally not rendered.
        host.update(window, |_, cx| {
            list.scroll_to(gpui::ListOffset {
                item_ix: 2499,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
        window.run_until_parked();
        let row = window.debug_bounds("edit-file:vendor/2500.rs").unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            let views = host.edits_ui.file_views.borrow();
            assert!(views.len() < 96);
            let open = views
                .values()
                .find(|view| view.read(cx).file.label == "vendor/2500.rs")
                .unwrap()
                .read(cx);
            assert!(
                open.expanded && open.card.is_some() && open.loaded.is_some(),
                "{:?}",
                open.load_error
            );
        });
        assert!(
            window
                .debug_bounds("edit-file:vendor/2501.rs")
                .unwrap()
                .top()
                > row.top() + px(70.)
        );
        // Adding statistics changes neither list identity nor scroll position.
        host.update(window, |host, cx| {
            let files = Rc::make_mut(&mut host.edits_ui.workspace_files);
            files[2500].added = 1;
            cx.notify();
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            let list_after = host
                .edits_ui
                .grouped_list
                .borrow()
                .as_ref()
                .unwrap()
                .2
                .logical_scroll_top();
            assert!(list_after.item_ix > 2400);
        });
        host.update(window, |_, cx| {
            list.scroll_to_end();
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:vendor/3088.rs").is_some());
        eprintln!(
            "3089 files: first visible frame={initial:?}; only visible file views created; one Diff loaded on disclosure"
        );
    }

    #[gpui::test]
    fn conflict_tree_keeps_drafts_and_full_width_rows_in_both_layouts(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = crate::merge_conflicts::tests::vendor_update(1, 4);
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let (mut conflicts, _) = crate::merge_conflicts::load(repo.path()).unwrap();
        for file in &mut conflicts {
            file.original = format!(
                "{}{}{}",
                "// context\n".repeat(300),
                file.original,
                "// after\n".repeat(100)
            );
            std::fs::write(&file.path, &file.original).unwrap();
        }
        let root = inventory.root.clone();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.expanded = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            let weak = cx.entity().downgrade();
            host.edits_ui.conflicts = conflicts
                .into_iter()
                .map(|file| {
                    cx.new(|cx| {
                        ConflictView::new(
                            file,
                            root.clone(),
                            Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                                weak.clone(),
                            )),
                            host.theme,
                            cx,
                        )
                    })
                })
                .collect();
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        let first_path = host.read_with(window, |host, cx| {
            host.edits_ui.conflicts[0].read(cx).file.path.clone()
        });
        let first_marker: &'static str =
            Box::leak(format!("selected-conflict-file:{}", first_path.display()).into_boxed_str());
        assert!(
            window.debug_bounds(first_marker).is_some(),
            "default file must be highlighted without a click"
        );
        let path = root.join("vendor/group_1/conflict-1.go");
        let selector = Box::leak(format!("change-file:{}:false", path.display()).into_boxed_str());
        let row = window.debug_bounds(selector).unwrap();
        let navigation = window.debug_bounds("expanded-diff-navigation").unwrap();
        assert_eq!(
            row.size.width, navigation.size.width,
            "hover and selection cover the complete navigation row"
        );
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        let selected_marker: &'static str =
            Box::leak(format!("selected-conflict-file:{}", path.display()).into_boxed_str());
        assert!(window.debug_bounds(selected_marker).is_some());
        assert!(window.debug_bounds(first_marker).is_none());
        let header = window.debug_bounds("current-conflict-file").unwrap();
        let viewport = window.debug_bounds("expanded-diff-content").unwrap();
        assert!(
            header.bottom() <= viewport.top(),
            "file identity stays outside the scrolled content"
        );
        let hunk = window.debug_bounds("merge-hunk:0").unwrap();
        let detail = window.debug_bounds("expanded-diff-content").unwrap();
        assert!(
            hunk.origin.y >= detail.origin.y && hunk.bottom() <= detail.bottom(),
            "selecting a conflict keeps the first hunk visible in viewport: {hunk:?}, viewport={detail:?}"
        );
        // Re-selecting must return to the conflict after scrolling elsewhere.
        host.update(window, |host, cx| {
            for scroll in host.edits_ui.detail_scrolls.borrow().values() {
                scroll.set_offset(point(px(0.), px(0.)));
            }
            cx.notify();
        });
        window.run_until_parked();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        let hunk = window.debug_bounds("merge-hunk:0").unwrap();
        assert!(hunk.origin.y >= detail.origin.y && hunk.bottom() <= detail.bottom());
        let draft = host.read_with(window, |host, cx| {
            host.edits_ui
                .conflicts
                .iter()
                .find(|view| view.read(cx).file.path == path)
                .unwrap()
                .read(cx)
                .editor
                .clone()
        });
        draft.update(window, |editor, cx| {
            editor.sync_content("draft survives folder collapse", cx)
        });
        for expanded in [true, false] {
            let (folder_selector, child_selector) = if expanded {
                ("change-directory:vendor", "change-directory:vendor/group_1")
            } else {
                (
                    "conflict-directory:vendor",
                    "conflict-directory:vendor/group_1",
                )
            };
            host.update(window, |host, cx| {
                host.edits_ui.expanded = expanded;
                if !expanded {
                    for view in &host.edits_ui.conflicts {
                        view.update(cx, |view, cx| {
                            view.expanded = false;
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
            window.run_until_parked();
            let folder = window.debug_bounds(folder_selector).unwrap();
            window.simulate_click(folder.center(), Default::default());
            window.run_until_parked();
            assert!(window.debug_bounds(child_selector).is_none());
            draft.read_with(window, |editor, _| {
                assert_eq!(editor.content(), "draft survives folder collapse")
            });
            let folder = window.debug_bounds(folder_selector).unwrap();
            window.simulate_click(folder.center(), Default::default());
            window.run_until_parked();
            assert!(window.debug_bounds(child_selector).is_some());
        }
    }

    #[gpui::test]
    fn expanded_diff_navigation_switches_one_file_and_restores_compact_layout(
        cx: &mut gpui::TestAppContext,
    ) {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.edits_ui.open = true;
            host.edits_ui.expanded = true;
            host.edits_ui.workspace_mode = true;
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.workspace_files = Rc::new(vec![
                change("src/first.rs", "first\n"),
                change("src/second.rs", "second\n"),
            ]);
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let navigation = window.debug_bounds("expanded-diff-navigation").unwrap();
        let detail = window.debug_bounds("expanded-diff-content").unwrap();
        assert!(window.debug_bounds("change-navigation").is_some());
        assert!(navigation.right() <= detail.left());
        assert!(detail.size.width > navigation.size.width);
        let resize = window.debug_bounds("diff-navigation-resize").unwrap();
        let target = point(resize.center().x + px(180.), resize.center().y + px(60.));
        window.simulate_mouse_down(resize.center(), gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_move(target, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_up(target, gpui::MouseButton::Left, Default::default());
        window.run_until_parked();
        let wider = window.debug_bounds("expanded-diff-navigation").unwrap();
        assert!(wider.size.width > navigation.size.width + px(100.));
        assert!(
            window
                .debug_bounds("expanded-diff-content")
                .unwrap()
                .size
                .width
                >= px(300.)
        );
        host.read_with(window, |host, _| {
            assert!(host.edits_ui.navigation_resize.is_none())
        });
        assert!(window.debug_bounds("edit-file:src/first.rs").is_some());
        assert!(window.debug_bounds("edit-file:src/second.rs").is_none());
        host.read_with(window, |host, _| {
            assert_eq!(
                host.edits_ui.file_views.borrow().len(),
                1,
                "only the selected file loads its Diff"
            )
        });
        let second = window
            .debug_bounds("change-file:src/second.rs:false")
            .unwrap();
        window.simulate_click(second.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:src/first.rs").is_none());
        assert!(window.debug_bounds("edit-file:src/second.rs").is_some());
        window.simulate_keystrokes("up");
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:src/first.rs").is_some());
        window.simulate_keystrokes("down");
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:src/second.rs").is_some());
        window.simulate_mouse_down(
            second.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        host.read_with(window, |host, _| {
            let (_, label, directory, _, _) = host.edits_ui.file_menu.as_ref().unwrap();
            assert_eq!(label, "src/second.rs");
            assert!(!directory);
        });
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        let directory = window.debug_bounds("change-directory:src").unwrap();
        window.simulate_click(directory.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("change-file:src/second.rs:false")
                .is_none()
        );
        assert!(
            window.debug_bounds("edit-file:src/second.rs").is_some(),
            "collapsing navigation must keep the selected Diff visible"
        );
        host.update(window, |host, cx| {
            host.edits_ui.expanded = false;
            host.history.workspace_display = crate::workspace_tree::DisplayMode::List;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("expanded-diff-layout").is_none());
        assert!(window.debug_bounds("edit-file:src/first.rs").is_some());
        assert!(window.debug_bounds("edit-file:src/second.rs").is_some());
        host.read_with(window, |host, cx| {
            for view in host.edits_ui.file_views.borrow().values() {
                assert!(
                    !view.read(cx).expanded && !view.read(cx).detail,
                    "detail mode must preserve compact disclosures"
                );
            }
        });
    }

    #[gpui::test]
    fn diff_panel_expands_and_restores_sidebar_with_existing_file_disclosures(
        cx: &mut gpui::TestAppContext,
    ) {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_files = Rc::new(vec![change("first.rs", "new\n")]);
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let file = window.debug_bounds("edit-file:first.rs").unwrap();
        window.simulate_click(file.center(), Default::default());
        window.run_until_parked();
        for expanded in [true, false] {
            let button = window.debug_bounds("edits-panel-expand").unwrap();
            window.simulate_click(button.center(), Default::default());
            window.run_until_parked();
            host.read_with(window, |host, cx| {
                assert_eq!(host.edits_ui.expanded, expanded);
                let views = host.edits_ui.file_views.borrow();
                let view = views.values().next().unwrap().read(cx);
                assert!(view.expanded && view.card.is_some());
                assert_eq!(view.side_by_side, expanded);
            });
            let width = window
                .debug_bounds("glass-diff-card-body")
                .unwrap()
                .size
                .width;
            assert_eq!(width > px(700.), expanded);
        }
    }

    #[gpui::test]
    fn workspace_file_rows_expose_whitespace_toggle_and_hide_pairs(cx: &mut gpui::TestAppContext) {
        let change: Change = serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::new_v4(), "path": "fmt.rs", "label": "fmt.rs",
            "before": "alpha = 1;\nbeta = 2;\n",
            "after": "alpha =  1;\ngamma = 3;\n",
            "added": 2, "removed": 2
        }))
        .unwrap();
        let (stack, window) = cx.add_window_view(|_, cx| {
            FileStack(vec![
                cx.new(|_| FileDiff::new(change, ThemePreset::default())),
            ])
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        // No pill before disclosure: the card and its pair scan do not exist yet.
        assert!(window.debug_bounds("whitespace-toggle:fmt.rs").is_none());
        let row = window.debug_bounds("edit-file:fmt.rs").unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        let pill = window.debug_bounds("whitespace-toggle:fmt.rs").unwrap();
        window.simulate_click(pill.center(), Default::default());
        window.run_until_parked();
        stack.read_with(window, |stack, cx| {
            let view = stack.0[0].read(cx);
            assert!(view.expanded);
            let card = view.card.as_ref().unwrap().read(cx);
            assert_eq!(card.whitespace_changed_pairs(), 1);
            assert!(card.hide_whitespace_enabled());
        });
        // The pill click must not collapse the disclosure.
        assert!(window.debug_bounds("glass-diff-card-body").is_some());
    }

    #[gpui::test]
    fn clean_disk_conflicts_are_automatically_staged_on_refresh(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let repo = crate::merge_conflicts::tests::conflicted();
        let file = crate::merge_conflicts::load(repo.path())
            .unwrap()
            .0
            .remove(0);
        std::fs::write(&file.path, "resolved externally\n").unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let root = file.root.clone();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.workspace_root = Some(root.clone());
            host
        });
        host.update(window, |host, cx| {
            host.start_workspace_conflicts(root, host.edits_ui.workspace_revision, cx);
        });
        window.run_until_parked();
        assert_eq!(
            crate::merge_conflicts::load(repo.path()).unwrap().0.len(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(file.path).unwrap(),
            "resolved externally\n"
        );
    }

    #[gpui::test]
    fn conflict_choices_auto_save_after_the_last_marker_is_removed(cx: &mut gpui::TestAppContext) {
        let repo = crate::merge_conflicts::tests::conflicted();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(data.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            host.composer
                .update(cx, |composer, cx| composer.set_value("保留输入框草稿", cx))
        });
        let file = crate::merge_conflicts::load(repo.path())
            .unwrap()
            .0
            .remove(0);
        let original = file.original.clone();
        let path = file.path.clone();
        let (view, window) = window.add_window_view(|_, cx| {
            ConflictView::new(
                file,
                repo.path().into(),
                Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                    host.downgrade(),
                )),
                ThemePreset::default(),
                cx,
            )
        });
        window.simulate_resize(size(px(700.), px(900.)));
        window.run_until_parked();
        let agent = window.debug_bounds("agent-resolve-conflict").unwrap();
        window.simulate_click(agent.center(), Default::default());
        window.run_until_parked();
        view.read_with(window, |view, _| {
            assert!(view.expanded);
            assert!(view.notice.as_deref().unwrap().contains("项目已切换"));
        });
        host.read_with(window, |host, cx| {
            assert_eq!(host.composer.read(cx).value(cx), "保留输入框草稿")
        });
        let button = window.debug_bounds("merge-choice:0:2").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert_eq!(view.editor.read(cx).content(), "ours\ntheirs\n")
        });
        view.update(window, |view, cx| {
            view.ask_agent(cx);
            assert!(view.notice.as_deref().unwrap().contains("未保存"));
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(600));
        window.run_until_parked();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ours\ntheirs\n");
        assert_eq!(
            crate::merge_conflicts::load(repo.path()).unwrap().0.len(),
            1
        );
    }

    #[gpui::test]
    fn expanded_diff_fits_its_slot_and_only_source_rows_scroll(cx: &mut gpui::TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.edits_ui.open = true;
            host.edits_ui.expanded = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_files = Rc::new(vec![change(
                "long.rs",
                &(0..300)
                    .map(|i| format!("let row_{i} = \"{}\";\n", "value".repeat(80)))
                    .collect::<String>(),
            )]);
            host
        });
        for viewport in [size(px(1440.), px(900.)), size(px(900.), px(500.))] {
            window.simulate_resize(viewport);
            window.run_until_parked();
            let detail = window.debug_bounds("expanded-diff-content").unwrap();
            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            assert!(
                window
                    .debug_bounds("diff-card-horizontal-scrollbar")
                    .is_none()
            );
            let footer = window.debug_bounds("workspace-status-bar").unwrap();
            assert!(body.size.height > px(40.));
            assert!(body.bottom() <= detail.bottom() + px(1.));
            assert!(
                body.bottom() <= footer.top() + px(1.),
                "diff body stays above the workspace status bar"
            );
            assert!(
                window
                    .debug_bounds("diff-detail-vertical-scrollbar")
                    .is_none(),
                "no duplicate outer vertical rail for file diffs"
            );
            host.read_with(window, |host, _| {
                assert!(
                    host.edits_ui
                        .detail_scrolls
                        .borrow()
                        .values()
                        .all(|scroll| scroll.max_offset().y <= px(1.))
                );
            });
            window.simulate_event(gpui::ScrollWheelEvent {
                position: body.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-1000.))),
                ..Default::default()
            });
            window.run_until_parked();
            assert_eq!(window.debug_bounds("workspace-status-bar").unwrap(), footer);
        }
    }

    #[gpui::test]
    fn external_git_add_syncs_groups_without_reloading_unchanged_diff(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(3);
        let root = repo.path().canonicalize().unwrap();
        let path = root.join("vendor/0000.rs");
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.expanded = true;
            host.edits_ui.selected = Some(path.clone());
            host.refresh_workspace_edits(cx);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        host.update(window, |host, cx| {
            let source = host.edits_ui.workspace_sources[&path].clone();
            host.stage_workspace_files(vec![source], true, cx);
        });
        window.run_until_parked();
        let (id, card, revision) = host.read_with(window, |host, cx| {
            let view = host
                .edits_ui
                .file_views
                .borrow()
                .values()
                .find(|view| {
                    view.read(cx).file.path == path
                        && view
                            .read(cx)
                            .source
                            .as_ref()
                            .is_some_and(|s| s.layer == Some(true))
                })
                .unwrap()
                .clone();
            (
                view.read(cx).file.id,
                view.read(cx).card.as_ref().unwrap().entity_id(),
                host.edits_ui.workspace_revision,
            )
        });
        host.update(window, |host, cx| host.probe_workspace_repository(cx));
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(
                host.edits_ui.workspace_revision, revision,
                "own index writes do not start full scans"
            )
        });
        // This is the same index mutation as `git add .` in the PTY terminal.
        crate::workspace_diff::tests::git_ok(&root, &["add", "."]);
        host.update(window, |host, cx| host.probe_workspace_repository(cx));
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(
                host.edits_ui.workspace_error.is_none(),
                "{:?}",
                host.edits_ui.workspace_error
            );
            assert!(
                host.edits_ui
                    .workspace_sources
                    .values()
                    .all(|source| source.staged && !source.unstaged)
            );
            let views = host.edits_ui.file_views.borrow();
            let view = views
                .values()
                .find(|view| {
                    view.read(cx).file.path == path
                        && view
                            .read(cx)
                            .source
                            .as_ref()
                            .is_some_and(|s| s.layer == Some(true))
                })
                .unwrap()
                .read(cx);
            assert_eq!(view.file.id, id);
            assert_eq!(view.card.as_ref().unwrap().entity_id(), card);
        });
    }

    #[gpui::test]
    fn terminal_vendor_bursts_coalesce_and_keep_thousands_of_files_metadata_only(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(1);
        let root = repo.path().canonicalize().unwrap();
        let path = root.join("vendor/0000.rs");
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.refresh_workspace_edits(cx);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        let original = host.read_with(window, |host, _| host.edits_ui.workspace_files[0].id);
        let revision = host.read_with(window, |host, _| host.edits_ui.workspace_revision);
        for group in 0..32 {
            let directory = root.join(format!("vendor/generated/group-{group}"));
            std::fs::create_dir_all(&directory).unwrap();
            for file in 0..128 {
                std::fs::write(
                    directory.join(format!("file-{file}.go")),
                    "package generated\n",
                )
                .unwrap();
            }
        }
        host.update(window, |host, cx| {
            for _ in 0..100 {
                host.workspace_terminal_activity(&root, cx);
            }
        });
        window.run_until_parked();
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(899));
        host.read_with(window, |host, _| {
            assert_eq!(host.edits_ui.workspace_revision, revision)
        });
        let started = std::time::Instant::now();
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(1));
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(
                host.edits_ui.workspace_revision,
                revision + 1,
                "one inventory for the entire output burst"
            );
            assert_eq!(host.edits_ui.workspace_files.len(), 4097);
            assert!(
                host.edits_ui
                    .workspace_files
                    .iter()
                    .all(|file| file.before.is_none() && file.after.is_empty())
            );
            assert_eq!(
                host.edits_ui
                    .workspace_files
                    .iter()
                    .find(|file| file.path == path)
                    .unwrap()
                    .id,
                original
            );
            assert!(
                host.edits_ui.workspace_stats_task.is_none(),
                "no eager whole-repository numstat for vendor updates"
            );
            assert!(
                host.edits_ui.file_views.borrow().len() < 96,
                "only visible rows construct file views"
            );
        });
        eprintln!(
            "4096 generated vendor files: coalesced metadata sync + visible tree frame={:?}",
            started.elapsed()
        );
    }

    #[gpui::test]
    fn workspace_diff_prefetch_yields_to_clicks_and_leaves_vendor_on_demand(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(1);
        for label in ["first.rs", "second.rs"] {
            std::fs::write(repo.path().join(label), "// untracked\n").unwrap();
        }
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let root = inventory.root.clone();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();

        let first = window.debug_bounds("edit-file:first.rs").unwrap();
        window.simulate_click(first.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(host.edits_ui.diff_prefetch.borrow().ready.is_empty());
            assert!(host.edits_ui.file_views.borrow().values().any(|view| {
                let view = view.read(cx);
                view.file.label == "first.rs" && view.loaded.is_some()
            }));
        });
        window.simulate_click(first.center(), Default::default());

        for _ in 0..2 {
            window.executor().advance_clock(DIFF_PREFETCH_DELAY);
            window.run_until_parked();
        }
        host.read_with(window, |host, _| {
            let prefetch = host.edits_ui.diff_prefetch.borrow();
            assert_eq!(prefetch.ready.len(), 1);
            assert_eq!(
                prefetch.ready.values().next().unwrap().change.label,
                "second.rs"
            );
            assert!(!prefetch.has_pending());
        });

        let second = window.debug_bounds("edit-file:second.rs").unwrap();
        window.simulate_click(second.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(host.edits_ui.diff_prefetch.borrow().ready.is_empty());
            assert!(host.edits_ui.file_views.borrow().values().any(|view| {
                let view = view.read(cx);
                view.file.label == "second.rs" && view.loaded.is_some()
            }));
        });

        let vendor = root.join("vendor/0000.rs");
        host.update(window, |host, cx| {
            Rc::make_mut(&mut host.edits_ui.workspace_files).retain(|file| file.path == vendor);
            Rc::make_mut(&mut host.edits_ui.workspace_sources).retain(|path, _| *path == vendor);
            host.edits_ui.grouped_rows.borrow_mut().take();
            host.edits_ui.expanded = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("edit-file:vendor/0000.rs").is_none());
        let selector =
            Box::leak(format!("change-file:{}:false", vendor.display()).into_boxed_str());
        let row = window.debug_bounds(selector).unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(host.edits_ui.file_views.borrow().values().any(|view| {
                let view = view.read(cx);
                view.file.path == vendor && view.loaded.is_some()
            }));
        });
    }

    #[gpui::test]
    fn directory_checkbox_stages_collapsed_descendants_in_both_diff_layouts(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(1);
        std::fs::create_dir(repo.path().join("vendor/nested")).unwrap();
        std::fs::create_dir(repo.path().join("vendor-other")).unwrap();
        for file in ["vendor/nested/new.rs", "vendor-other/unrelated.rs"] {
            std::fs::write(repo.path().join(file), "// untracked\n").unwrap();
        }
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let root = inventory.root.clone();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.history.workspace_display = crate::workspace_tree::DisplayMode::Tree;
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        for expanded in [false, true] {
            host.update(window, |host, cx| {
                host.edits_ui.expanded = expanded;
                cx.notify();
            });
            window.run_until_parked();
            let checkbox = window.debug_bounds("stage-directory:vendor:false").unwrap();
            if window
                .debug_bounds("stage-directory:vendor/nested:false")
                .is_some()
            {
                let directory = point(checkbox.left() - px(16.), checkbox.center().y);
                window.simulate_click(directory, Default::default());
                window.run_until_parked();
            }
            assert!(
                window
                    .debug_bounds("stage-directory:vendor/nested:false")
                    .is_none()
            );
            window.simulate_click(checkbox.center(), Default::default());
            window.run_until_parked();
            let sources = crate::workspace_diff::inventory(repo.path())
                .unwrap()
                .sources;
            assert!(sources[&root.join("vendor/0000.rs")].staged);
            assert!(sources[&root.join("vendor/nested/new.rs")].staged);
            assert!(!sources[&root.join("vendor-other/unrelated.rs")].staged);

            let checkbox = window.debug_bounds("stage-directory:vendor:true").unwrap();
            window.simulate_click(checkbox.center(), Default::default());
            window.run_until_parked();
            assert!(
                crate::workspace_diff::inventory(repo.path())
                    .unwrap()
                    .sources
                    .values()
                    .all(|source| !source.staged)
            );
            assert!(
                window
                    .debug_bounds("stage-directory:vendor/nested:false")
                    .is_none()
            );
        }
    }

    #[gpui::test]
    fn staging_queues_other_files_and_preserves_unrelated_diff(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(3);
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let root = inventory.root.clone();
        let first = inventory.sources[&root.join("vendor/0000.rs")].clone();
        let second = inventory.sources[&root.join("vendor/0001.rs")].clone();
        let untouched = root.join("vendor/0002.rs");
        let untouched_id = inventory
            .files
            .iter()
            .find(|file| file.path == untouched)
            .unwrap()
            .id;
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        window.run_until_parked();
        let row = window.debug_bounds("edit-file:vendor/0002.rs").unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        let (view, card) = host.read_with(window, |host, cx| {
            let view = host
                .edits_ui
                .file_views
                .borrow()
                .values()
                .find(|view| view.read(cx).file.path == untouched)
                .unwrap()
                .clone();
            let card = view.read(cx).card.as_ref().unwrap().entity_id();
            (view, card)
        });
        let toolbar = window.debug_bounds("diff-source-toolbar").unwrap();
        host.update(window, |host, cx| {
            host.stage_workspace_files(vec![first], true, cx);
            host.stage_workspace_files(vec![second], true, cx);
            assert!(host.edits_ui.workspace_task.is_none());
            assert!(host.edits_ui.staging.busy());
            let intents = host.edits_ui.staging.intents();
            assert_eq!(intents.len(), 2);
            assert!(!intents.contains_key(untouched.to_string_lossy().as_ref()));
        });
        window.run_until_parked();
        assert_eq!(window.debug_bounds("diff-source-toolbar").unwrap(), toolbar);
        host.read_with(window, |host, cx| {
            assert!(!host.edits_ui.staging.busy());
            assert!(
                host.edits_ui.workspace_error.is_none(),
                "{:?}",
                host.edits_ui.workspace_error
            );
            assert_eq!(
                host.edits_ui.workspace_revision, 0,
                "checkboxes do not start full inventory refreshes"
            );
            assert_eq!(
                host.edits_ui
                    .workspace_sources
                    .values()
                    .filter(|source| source.staged)
                    .count(),
                2
            );
            assert_eq!(
                host.edits_ui
                    .workspace_files
                    .iter()
                    .find(|file| file.path == untouched)
                    .unwrap()
                    .id,
                untouched_id
            );
            let view = view.read(cx);
            assert!(view.expanded);
            assert_eq!(
                view.card.as_ref().unwrap().entity_id(),
                card,
                "unrelated Diff remains mounted"
            );
        });
    }

    #[gpui::test]
    fn grouped_diff_keeps_partial_staging_previews_separate(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let repo = crate::workspace_diff::tests::many_files(1);
        crate::workspace_diff::tests::git_ok(repo.path(), &["add", "vendor/0000.rs"]);
        std::fs::write(
            repo.path().join("vendor/0000.rs"),
            "fn before() {}\n// changed 0\n// unstaged\n",
        )
        .unwrap();
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let root = inventory.root.clone();
        let path = root.join("vendor/0000.rs");
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host.edits_ui.workspace_root = Some(root.clone());
            host.edits_ui.open = true;
            host.edits_ui.workspace_mode = true;
            host.edits_ui.expanded = true;
            host.edits_ui.selected = Some(path.clone());
            host.edits_ui.workspace_files = Rc::new(inventory.files);
            host.edits_ui.workspace_sources = Rc::new(inventory.sources);
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        assert!(window.debug_bounds("stage-group:false").is_some());
        assert!(window.debug_bounds("stage-group:true").is_some());
        let selector = Box::leak(format!("change-file:{}:true", path.display()).into_boxed_str());
        let staged_row = window.debug_bounds(selector).unwrap();
        window.simulate_click(staged_row.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(host.edits_ui.selected_staged);
            let views = host.edits_ui.file_views.borrow();
            assert_eq!(views.len(), 2);
            for view in views.values() {
                let view = view.read(cx);
                let source = view.source.as_ref().unwrap();
                let loaded = view.loaded.as_ref().unwrap();
                assert_eq!((loaded.added, loaded.removed), (1, 0));
                assert_eq!(
                    loaded.after.contains("unstaged"),
                    source.layer == Some(false)
                );
            }
        });
        // A checkbox in the navigation must stage without selecting its row.
        let selector = Box::leak(format!("stage-file:{}:false", path.display()).into_boxed_str());
        let checkbox = window.debug_bounds(selector).unwrap();
        window.simulate_click(checkbox.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(host.edits_ui.selected_staged);
            assert!(
                host.edits_ui
                    .workspace_sources
                    .values()
                    .all(|s| s.staged && !s.unstaged)
            );
        });
    }

    #[gpui::test]
    fn conflict_card_renders_highlighted_side_previews(cx: &mut gpui::TestAppContext) {
        let repo = crate::merge_conflicts::tests::conflicted();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(data.path().join("sessions.json"), cx)
        });
        let mut file = crate::merge_conflicts::load(repo.path())
            .unwrap()
            .0
            .remove(0);
        file.original = format!("before\n\n{}\n// after\n", file.original);
        let (view, window) = window.add_window_view(|_, cx| {
            ConflictView::new(
                file,
                repo.path().into(),
                Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                    host.downgrade(),
                )),
                ThemePreset::default(),
                cx,
            )
        });
        window.simulate_resize(size(px(700.), px(900.)));
        window.run_until_parked();
        view.update(window, |view, cx| {
            view.expanded = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("merge-side:0:0").is_some());
        assert!(window.debug_bounds("merge-side:0:1").is_some());
        assert!(window.debug_bounds("merge-result-editor").is_some());
        assert!(window.debug_bounds("toggle-merge-editor").is_none());
        view.read_with(window, |view, cx| {
            assert_eq!(view.count, 1);
            let sides = view.sides.borrow();
            assert_eq!(
                sides.get(&(usize::MAX, 0)).unwrap().read(cx).content(),
                "before\n"
            );
            assert_eq!(
                sides.get(&(usize::MAX, 1)).unwrap().read(cx).content(),
                "\n// after"
            );
            assert_eq!(
                sides.get(&(0, 0)).unwrap().read(cx).content(),
                "<<<<<<< HEAD\nours"
            );
            assert_eq!(
                sides.get(&(0, 1)).unwrap().read(cx).content(),
                "=======\ntheirs\n>>>>>>> feature"
            );
        });
        let button = window.debug_bounds("merge-choice:0:0").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert_eq!(
                view.editor.read(cx).content(),
                "before\n\nours\n\n// after\n"
            );
            assert!(view.sides.borrow().is_empty());
        });
        assert!(window.debug_bounds("merge-resolved").is_some());
    }

    #[gpui::test]
    fn standalone_manual_edit_switches_to_full_editor(cx: &mut gpui::TestAppContext) {
        let repo = crate::merge_conflicts::tests::conflicted();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(data.path().join("sessions.json"), cx)
        });
        let mut file = crate::merge_conflicts::load(repo.path())
            .unwrap()
            .0
            .remove(0);
        file.original = format!("before\n\n{}\n// after\n", file.original);
        let (view, window) = window.add_window_view(|_, cx| {
            ConflictView::new(
                file,
                repo.path().into(),
                Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                    host.downgrade(),
                )),
                ThemePreset::default(),
                cx,
            )
            .standalone(true)
        });
        window.simulate_resize(size(px(900.), px(700.)));
        window.run_until_parked();
        view.update(window, |view, cx| {
            view.expanded = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("merge-side:0:0").is_some());
        assert!(window.debug_bounds("merge-result-editor").is_some());
        assert!(
            window
                .debug_bounds("standalone-toggle-merge-editor")
                .is_none()
        );
    }

    #[gpui::test]
    fn command_opens_project_workspace_diff_instead_of_session_changes(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.history.active_mut().project = Some(dir.path().into());
                host.git_ui.open = true;
                host.file_preview.open = true;
                host.edits_ui.selected = Some(dir.path().join("old.txt"));
                host.commands.pending = Some("workspace-diff".into());
                host.execute_pending_command(window, cx);
                assert!(host.edits_ui.open && host.edits_ui.workspace_mode);
                assert_eq!(host.edits_ui.workspace_root.as_deref(), Some(dir.path()));
                assert!(host.edits_ui.selected.is_none());
                assert!(!host.git_ui.open && !host.file_preview.open && !host.terminal_ui.open);
            })
        });
    }

    fn change(name: &str, content: &str) -> Change {
        serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4(), "path": name, "label": name,
            "before": "old\n", "after": content, "added": 1, "removed": 1
        }))
        .unwrap()
    }

    struct FileStack(Vec<Entity<FileDiff>>);
    impl Render for FileStack {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(self.0.iter().cloned())
        }
    }

    #[gpui::test]
    fn native_undo_buttons_restore_files_and_persist_reverted_history(
        cx: &mut gpui::TestAppContext,
    ) {
        // Rendering a project starts a Git refresh on the runtime worker.
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let anchor = root.join("sessions.json");
        std::fs::write(
            root.join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let a = root.join("a.rs");
        let b = root.join("b.rs");
        std::fs::write(&a, "after-a").unwrap();
        std::fs::write(&b, "after-b").unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(anchor.clone(), cx);
            h.history.active_mut().project = Some(root.clone());
            h.history
                .active_mut()
                .push(model::Role::Agent, "changed files".into());
            h.history.active_mut().messages.last_mut().unwrap().tools = [
                (a.clone(), "before-a", "after-a"),
                (b.clone(), "before-b", "after-b"),
            ]
            .into_iter()
            .map(|(path, before, after)| tools::ToolRecord {
                call: tools::ToolCall {
                    id: Uuid::new_v4().to_string(),
                    name: "write_file".into(),
                    arguments: serde_json::json!({"path":path}),
                },
                result: "ok".into(),
                change: Some(crate::undo::tests::change(path, Some(before), after)),
                subagent: None,
                success: true,
                elapsed_ms: 0,
                live_output: None,
                nested_tools: Default::default(),
            })
            .collect();
            h.open_edits(None, cx);
            h
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let selector = Box::leak(format!("undo-file:{}", a.display()).into_boxed_str());
        let button = window.debug_bounds(selector).unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "before-a");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "after-b");
        let button = window.debug_bounds("undo-session-changes").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "before-b");
        host.read_with(window, |h, _| {
            assert!(h.session_edits().is_empty());
            assert_eq!(h.history.active().reverted_changes.len(), 2);
            h.history.save(&anchor).unwrap();
        });
        let history = model::History::load(&anchor).unwrap();
        assert_eq!(history.active().reverted_changes.len(), 2);
        let result: serde_json::Value = serde_json::from_str(
            &crate::session_changes::read(
                &anchor,
                Some(&root),
                None,
                Some(history.active),
                &serde_json::json!({"path":""}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(result["active_changes"], 0);
        assert!(
            result["records"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["reverted"] == true)
        );
    }
    #[gpui::test]
    fn large_file_waits_for_manual_click_then_installs_background_prepared_diff(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = tempfile::tempdir().unwrap();
        crate::workspace_diff::tests::git_ok(repo.path(), &["init"]);
        std::fs::write(
            repo.path().join("large.yaml"),
            "key: original value\n".repeat(120_000),
        )
        .unwrap();
        let inventory = crate::workspace_diff::inventory(repo.path()).unwrap();
        let file = inventory.files[0].clone();
        let source = inventory.sources[&file.path].for_layer(false);
        let (view, window) = cx.add_window_view(|_, _| {
            let mut view = FileDiff::new(file, ThemePreset::default());
            view.source = Some(source);
            view.expanded = true;
            view.side_by_side = true;
            view
        });
        window.run_until_parked();
        view.read_with(window, |view, _| {
            assert!(view.fallback.is_some());
            assert!(view.loaded.is_none() && view.card.is_none() && view.load_task.is_none());
        });
        let button = window.debug_bounds("load-file-diff-manually").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert!(view.load_error.is_none(), "{:?}", view.load_error);
            assert!(view.loaded.as_ref().unwrap().after.len() > 2 * 1024 * 1024);
            assert!(view.card.as_ref().unwrap().read(cx).stats().0 >= 120_000);
        });
        // Explicit loading is not carried over to a later file revision.
        view.update(window, |view, cx| {
            let mut next = view.file.clone();
            next.id = Uuid::new_v4();
            view.set_file(&next, view.theme, cx);
        });
        window.run_until_parked();
        view.read_with(window, |view, _| {
            assert!(view.fallback.is_some());
            assert!(view.loaded.is_none() && view.card.is_none());
        });
    }

    #[gpui::test]
    fn files_expand_independently_and_closed_diffs_are_lazy(cx: &mut gpui::TestAppContext) {
        let (stack, window) = cx.add_window_view(|_, cx| {
            FileStack(vec![
                cx.new(|_| FileDiff::new(change("first.rs", "first\n"), ThemePreset::default())),
                cx.new(|_| FileDiff::new(change("second.rs", "second\n"), ThemePreset::default())),
            ])
        });
        window.run_until_parked();
        let files = stack.update(window, |stack, _| stack.0.clone());
        for file in &files {
            file.update(window, |file, _| assert!(file.card.is_none()));
        }
        let first = window.debug_bounds("edit-file:first.rs").unwrap();
        window.simulate_click(first.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let second = window.debug_bounds("edit-file:second.rs").unwrap();
        assert!(
            second.top() > first.bottom() + px(30.),
            "first file diff must sit directly below its header"
        );
        window.simulate_click(second.center(), gpui::Modifiers::default());
        window.run_until_parked();
        for file in &files {
            file.update(window, |file, _| {
                assert!(file.expanded && file.card.is_some())
            });
        }
        assert!(
            window.debug_bounds("glass-diff-card-header").is_none(),
            "file disclosure is the only header"
        );
        window.simulate_click(first.center(), gpui::Modifiers::default());
        window.run_until_parked();
        files[0].update(window, |file, cx| {
            assert!(!file.expanded);
            file.set_file(&change("first.rs", "new contents\n"), file.theme, cx);
            assert!(
                file.card.is_none(),
                "closed files must not rebuild hidden diff content"
            );
            file.reveal(1, cx);
        });
        window.run_until_parked();
        files[0].update(window, |file, cx| {
            assert!(file.expanded && file.card.is_some());
            file.expanded = false;
            file.reveal(1, cx);
            assert!(
                !file.expanded,
                "ordinary re-renders must not override a user's collapse"
            );
            file.reveal(2, cx);
            assert!(
                file.expanded,
                "a new summary click reopens the requested file"
            );
        });
        files[1].update(window, |file, _| assert!(file.expanded));
    }

    #[gpui::test]
    fn turn_review_uses_only_this_reply_and_closes_when_switching_sessions(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
            let session = host.history.active_mut();
            for (i, name) in ["earlier.rs", "latest.rs"].iter().enumerate() {
                session.push(Role::User, "更新".into());
                session.push(Role::Agent, "已更新".into());
                let mut tool = tools::rejected(
                    tools::ToolCall {
                        id: i.to_string(),
                        name: "write_file".into(),
                        arguments: serde_json::json!({"path":name}),
                    },
                    "ok".into(),
                );
                tool.success = true;
                tool.change = Some(change(name, "updated\n"));
                let message = session.messages.last_mut().unwrap();
                message.blocks = vec![
                    generation::ContentBlock::ToolResult(tool.clone()),
                    generation::ContentBlock::Text("已更新".into()),
                ];
                message.tools.push(tool);
            }
            host
        });
        window.simulate_resize(size(px(1440.), px(1100.)));
        window.run_until_parked();
        let id = host.read_with(window, |host, _| host.history.active);
        let selector = Box::leak(format!("review-turn-files-{id}:3:edits").into_boxed_str());
        let button = window.debug_bounds(selector).unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        host.update(window, |host, cx| {
            assert!(host.edits_ui.open && host.edits_ui.single_mode);
            let files = host.edits_ui.turn_files.as_ref().unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].label, "latest.rs");
            let next = model::Session::new();
            let id = next.id;
            host.history.sessions.push(next);
            host.switch(id, cx);
            assert!(host.edits_ui.turn_files.is_none());
            assert!(!host.edits_ui.open);
        });
    }

    #[gpui::test]
    async fn summary_card_is_collapsed_by_default_and_toggles_on_header_click(
        cx: &mut gpui::TestAppContext,
    ) {
        let mut first = change("first.rs", "a\n");
        first.id = Uuid::new_v4();
        let mut second = change("second.rs", "b\n");
        second.id = Uuid::new_v4();
        let first_selector: &'static str =
            Box::leak(format!("edit-summary:{}", first.id).into_boxed_str());
        let second_selector: &'static str =
            Box::leak(format!("edit-summary:{}", second.id).into_boxed_str());
        let (summary, window) = cx.add_window_view(|_, _| Summary {
            key: "test".into(),
            files: Rc::new(vec![first, second]),
            workspace: gpui::WeakEntity::new_invalid(),
            theme: ThemePreset::default(),
            expanded: false,
            expand_generation: 0,
        });
        window.run_until_parked();
        assert!(window.debug_bounds("edit-summary-header").is_some());
        assert!(
            window.debug_bounds(first_selector).is_none(),
            "summary file list should be collapsed by default"
        );
        assert!(window.debug_bounds(second_selector).is_none());

        let header = window.debug_bounds("edit-summary-header").unwrap();
        window.simulate_click(header.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(summary.read_with(window, |view, _| view.expanded));
        assert!(window.debug_bounds(first_selector).is_some());
        assert!(window.debug_bounds(second_selector).is_some());

        let header = window.debug_bounds("edit-summary-header").unwrap();
        window.simulate_click(header.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(!summary.read_with(window, |view, _| view.expanded));
        assert!(window.debug_bounds(first_selector).is_none());
        assert!(window.debug_bounds(second_selector).is_none());
    }
