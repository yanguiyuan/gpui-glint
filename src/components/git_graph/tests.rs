    use super::*;
    #[gpui::test]
    fn structured_details_copy_full_hash_and_emit_file_navigation(cx: &mut gpui::TestAppContext) {
        const ID: &str = "0123456789abcdef0123456789abcdef01234567";
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "Author".into(),
                    message: "A clear summary".into(),
                    files: vec![GitCommitFile {
                        path: "src/main.rs".into(),
                        additions: Some(2),
                        deletions: Some(1),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let copy = window.debug_bounds("copy-commit-hash").unwrap();
        window.simulate_click(copy.center(), Default::default());
        window.run_until_parked();
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), ID);
        let message = window.debug_bounds("copy-commit-message").unwrap();
        // 复制信息的按钮跟随标题，不与 Hash 复制图标并排，避免看起来像重复按钮。
        assert!(message.origin.y > copy.origin.y);
        window.simulate_click(message.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "A clear summary"
        );
        let file = window.debug_bounds("git-file:src/main.rs").unwrap();
        window.simulate_click(file.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *events.borrow(),
            vec![GitGraphEvent::OpenFile {
                commit: ID.into(),
                path: "src/main.rs".into()
            }]
        );
        graph.update(window, |g, cx| {
            g.reset(cx);
            g.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    ..Default::default()
                },
                cx,
            );
        });
        graph.read_with(window, |g, _| assert!(g.commit_details.is_none()));
    }
    #[gpui::test]
    fn commit_details_text_is_selectable_and_copyable(cx: &mut gpui::TestAppContext) {
        const ID: &str = "5e9aa54e6e81db9cb0032a186e64922d308ac1c9";
        const SUBJECT: &str = "Merge branch 'feat-member-group-ext-attrs' into private_test";
        const BODY: &str = "Detailed commit body line";
        cx.update(super::super::bind_code_card_keys);
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "yanguiyuan".into(),
                    authored_at: "2026-12-22T17:45:41+08:00".into(),
                    message: format!("{SUBJECT}\n\n{BODY}"),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        window.run_until_parked();

        let subject_bounds = window.debug_bounds("git-commit-subject-text").unwrap();
        window.simulate_click(subject_bounds.center(), Default::default());
        window.simulate_keystrokes("ctrl-a ctrl-c");
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            SUBJECT
        );

        let body_bounds = window.debug_bounds("git-commit-body-text").unwrap();
        window.simulate_click(body_bounds.center(), Default::default());
        window.simulate_keystrokes("ctrl-a ctrl-c");
        window.run_until_parked();
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), BODY);
    }
    #[gpui::test]
    fn history_rows_touch_so_graph_edges_connect_across_commits(cx: &mut gpui::TestAppContext) {
        let commit = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: format!("Commit {id}"),
            references: "HEAD -> feature".into(),
            ..Default::default()
        };
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    commits: vec![
                        commit("merge", &["left", "right"]),
                        commit("left", &["base"]),
                        commit("right", &["base"]),
                        commit("base", &[]),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(700.)));
        window.run_until_parked();
        for pair in [
            "git-commit:merge",
            "git-commit:left",
            "git-commit:right",
            "git-commit:base",
        ]
        .windows(2)
        {
            let previous = window.debug_bounds(pair[0]).unwrap();
            let next = window.debug_bounds(pair[1]).unwrap();
            assert_eq!(
                previous.bottom(),
                next.top(),
                "Graph rows must have no vertical gap"
            );
            assert_eq!(
                previous.left(),
                next.left(),
                "Graph lanes must share a horizontal origin"
            );
            assert_eq!(previous.size.height, px(ROW_HEIGHT));
        }
    }
    #[gpui::test]
    fn undecorated_rows_are_compact_and_still_touch(cx: &mut gpui::TestAppContext) {
        let plain = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: format!("Commit {id}"),
            ..Default::default()
        };
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    commits: vec![
                        GitCommit {
                            references: "HEAD -> main, tag: v1".into(),
                            ..plain("tagged", &["plain"])
                        },
                        plain("plain", &[]),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(700.)));
        window.run_until_parked();
        let tagged = window.debug_bounds("git-commit:tagged").unwrap();
        let plain_row = window.debug_bounds("git-commit:plain").unwrap();
        assert_eq!(tagged.size.height, px(ROW_HEIGHT));
        assert_eq!(plain_row.size.height, px(ROW_HEIGHT_COMPACT));
        assert_eq!(tagged.bottom(), plain_row.top());
    }
    #[gpui::test]
    fn search_and_filters_hide_rows_without_changing_host_data(cx: &mut gpui::TestAppContext) {
        let commit = |id: &str, summary: &str, parents: &[&str], references: &str| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: summary.into(),
            references: references.into(),
            ..Default::default()
        };
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    branches: vec!["main".into()],
                    compare_branch: "main".into(),
                    commits: vec![
                        commit(
                            "ffffff",
                            "Merge release",
                            &["aaaaaa", "bbbbbb"],
                            "HEAD -> main",
                        ),
                        commit("aaaaaa", "Add search", &["cccccc"], ""),
                        commit("bbbbbb", "Add filters", &["cccccc"], "tag: v1"),
                        commit("cccccc", "Initial commit", &[], ""),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:aaaaaa").is_some());
        graph.update(window, |graph, cx| {
            graph.merge_only = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:ffffff").is_some());
        assert!(window.debug_bounds("git-commit:aaaaaa").is_none());
        graph.update(window, |graph, cx| {
            graph.merge_only = false;
            graph.labeled_only = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:bbbbbb").is_some());
        assert!(window.debug_bounds("git-commit:cccccc").is_none());
        graph.update(window, |graph, cx| {
            graph.labeled_only = false;
            graph.query = "search".into();
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:aaaaaa").is_some());
        assert!(window.debug_bounds("git-commit:ffffff").is_none());
        graph.read_with(window, |graph, _| {
            assert_eq!(graph.visible_commits().len(), 1);
            assert_eq!(graph.data.commits.len(), 4);
        });
    }
    #[gpui::test]
    fn truncated_history_offers_load_more(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    commits: vec![GitCommit {
                        id: "abcdef12".into(),
                        summary: "A commit".into(),
                        ..Default::default()
                    }],
                    has_more: true,
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let button = window.debug_bounds("git-load-more").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*events.borrow(), vec![GitGraphEvent::LoadMore]);
    }
    #[gpui::test]
    fn comparison_tab_requires_a_compare_branch(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| GitGraph::new(cx));
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        window.run_until_parked();
        let tab = window.debug_bounds("git-tab-comparison").unwrap();
        window.simulate_click(tab.center(), Default::default());
        window.run_until_parked();
        graph.read_with(window, |graph, _| assert!(graph.tab == GraphTab::History));
    }

    #[gpui::test]
    fn branch_files_and_unique_commits_have_separate_tabs(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    compare_branch: "master".into(),
                    comparison: Some(GitComparison {
                        current_count: 1,
                        current_only: vec![GitCommit {
                            id: "feature-commit".into(),
                            ..Default::default()
                        }],
                        file_changes: Some(Ok(GitBranchFiles {
                            base: "base".into(),
                            files: vec![GitCommitFile {
                                path: "main.rs".into(),
                                additions: Some(1),
                                deletions: Some(0),
                                ..Default::default()
                            }],
                            ..Default::default()
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        let click = |window: &mut gpui::VisualTestContext, selector| {
            window.run_until_parked();
            let position = window.debug_bounds(selector).unwrap().center();
            window.simulate_click(position, Default::default());
            window.run_until_parked();
        };
        click(window, "git-tab-comparison");
        assert!(window.debug_bounds("git-commit:feature-commit").is_some());
        click(window, "git-tab-files");
        assert!(window.debug_bounds("git-commit:feature-commit").is_none());
        click(window, "change-file:main.rs:false");
        assert_eq!(
            *events.borrow(),
            [
                GitGraphEvent::RefreshFiles,
                GitGraphEvent::OpenComparedFile {
                    base: "base".into(),
                    path: "main.rs".into(),
                }
            ]
        );
        let file_pos = window
            .debug_bounds("change-file:main.rs:false")
            .unwrap()
            .center();
        window.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: file_pos,
            click_count: 2,
            ..Default::default()
        });
        window.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: file_pos,
            click_count: 2,
            ..Default::default()
        });
        window.run_until_parked();
        assert_eq!(
            events.borrow().last(),
            Some(&GitGraphEvent::OpenFilePreview {
                path: "main.rs".into(),
            })
        );
    }
    #[test]
    fn merge_lanes_join_existing_parent_without_duplicate_lanes() {
        let commit = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let layout = lanes(&[
            commit("merge", &["left", "right"]),
            commit("left", &["base"]),
            commit("right", &["base"]),
            commit("base", &[]),
        ]);
        assert_eq!(layout[0].edges, vec![(0, 0, true), (0, 1, true)]);
        assert_eq!(layout[2].edges, vec![(0, 0, false), (1, 0, true)]);
        assert_eq!(layout[3].width, 1);
    }
    #[test]
    fn reference_chips_split_head_branches_remotes_and_tags() {
        assert_eq!(
            reference_chips("HEAD -> main, origin/main, origin/HEAD, tag: v1.2"),
            vec![
                ("HEAD".to_owned(), RefKind::Head),
                ("main".to_owned(), RefKind::Local),
                ("origin/main".to_owned(), RefKind::Remote),
                ("origin/HEAD".to_owned(), RefKind::Head),
                ("v1.2".to_owned(), RefKind::Tag),
            ]
        );
        assert_eq!(
            reference_chips("feature/x"),
            vec![("feature/x".to_owned(), RefKind::Remote)]
        );
        assert!(reference_chips("").is_empty());
        assert!(reference_chips(" , ").is_empty());
    }

    #[gpui::test]
    fn commit_selection_emits_event_and_project_reset_rejects_stale_details(
        cx: &mut gpui::TestAppContext,
    ) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    compare_branch: "master".into(),
                    commits: vec![GitCommit {
                        id: "abcdef12".into(),
                        summary: "A commit".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let row = window.debug_bounds("git-commit:abcdef12").unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *events.borrow(),
            vec![GitGraphEvent::SelectCommit("abcdef12".into())]
        );
        assert!(window.debug_bounds("git-commit-details").is_some());
        graph.update(window, |g, cx| {
            g.reset(cx);
            g.set_details("abcdef12", "stale".into(), cx);
        });
        graph.read_with(window, |g, _| {
            assert!(g.details.is_none());
            assert!(g.data.commits.is_empty());
        });
    }

    #[gpui::test]
    fn file_filter_banner_hides_branch_tabs_and_emits_clear_event(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    branches: vec!["main".into()],
                    file_filter: Some("src/image_cache.rs".into()),
                    commits: vec![GitCommit {
                        id: "12345678".into(),
                        summary: "update image cache".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-file-filter-banner").is_some());
        assert!(window.debug_bounds("git-tab-comparison").is_none());
        let clear = window.debug_bounds("git-clear-file-filter").unwrap();
        window.simulate_click(clear.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*events.borrow(), vec![GitGraphEvent::ClearFileFilter]);
    }

    #[gpui::test]
    fn branch_files_render_as_collapsible_tree_with_compacted_folders(
        cx: &mut gpui::TestAppContext,
    ) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feat/tree".into(),
                    branches: vec!["master".into(), "feat/tree".into()],
                    compare_branch: "master".into(),
                    comparison: Some(GitComparison {
                        file_changes: Some(Ok(GitBranchFiles {
                            base: "base-sha".into(),
                            files: vec![
                                GitCommitFile {
                                    path: "go.mod".into(),
                                    additions: Some(1),
                                    deletions: Some(1),
                                    ..Default::default()
                                },
                                GitCommitFile {
                                    path: "internal/imlogic/app/chat_rule.go".into(),
                                    additions: Some(32),
                                    deletions: Some(0),
                                    ..Default::default()
                                },
                                GitCommitFile {
                                    path: "internal/imlogic/app/model/chat_rule.go".into(),
                                    additions: Some(24),
                                    deletions: Some(0),
                                    ..Default::default()
                                },
                            ],
                            ..Default::default()
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(600.)));
        window.run_until_parked();

        let files_tab = window.debug_bounds("git-tab-files").unwrap().center();
        window.simulate_click(files_tab, Default::default());
        window.run_until_parked();

        // Single-child chain `internal -> imlogic -> app` is compacted into one folder row.
        let dir_bounds = window
            .debug_bounds("change-directory:internal/imlogic/app")
            .expect("compacted directory row should render");
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_some()
        );
        assert!(window.debug_bounds("change-file:go.mod:false").is_some());

        // Clicking the directory collapses its children while keeping root files visible.
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_none(),
            "children should hide when directory is collapsed"
        );
        assert!(window.debug_bounds("change-file:go.mod:false").is_some());

        // Clicking again expands the directory back.
        let dir_bounds = window
            .debug_bounds("change-directory:internal/imlogic/app")
            .unwrap();
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_some(),
            "children should reappear when directory is expanded"
        );
        let _ = graph;
    }

    #[gpui::test]
    fn commit_details_files_render_as_collapsible_tree(cx: &mut gpui::TestAppContext) {
        const ID: &str = "bfe3e7e2331bf8745c12bc6f968dc1ef63fcb267";
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "Yanguiyuan".into(),
                    message: "refactor(glint-agent): 重构模型选择器".into(),
                    files: vec![
                        GitCommitFile {
                            path: "crates/glint-agent/src/database.rs".into(),
                            additions: Some(5),
                            deletions: Some(3),
                            ..Default::default()
                        },
                        GitCommitFile {
                            path: "crates/glint-agent/src/external_agent.rs".into(),
                            additions: Some(8),
                            deletions: Some(0),
                            ..Default::default()
                        },
                        GitCommitFile {
                            path: "Cargo.toml".into(),
                            additions: Some(1),
                            deletions: Some(0),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(460.), px(700.)));
        window.run_until_parked();

        // Single-child directory chain `crates -> glint-agent -> src` is compacted.
        let dir_bounds = window
            .debug_bounds("git-file-dir:crates/glint-agent/src")
            .expect("compacted commit directory row should render");
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/external_agent.rs")
                .is_some()
        );
        assert!(window.debug_bounds("git-file:Cargo.toml").is_some());

        // Clicking the directory collapses its children while keeping root files visible.
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_none()
        );
        assert!(window.debug_bounds("git-file:Cargo.toml").is_some());

        // Clicking "展开全部" expands all directories back.
        let toggle_all = window
            .debug_bounds("git-commit-files-toggle-all")
            .expect("toggle-all button should render");
        window.simulate_click(toggle_all.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_some()
        );
        let _ = graph;
    }

    #[gpui::test]
    fn narrow_vertical_filter_tabs_stay_inside_sidebar_bounds(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    compare_branch: "master".into(),
                    comparison: Some(GitComparison {
                        current_count: 1,
                        target_count: 1,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(240.), px(600.)));
        window.run_until_parked();

        let container = window
            .debug_bounds("git-graph")
            .expect("git-graph container should render");
        let selectors = [
            "git-tab-history",
            "git-tab-comparison",
            "git-tab-branch-files",
            "git-tab-files",
        ];
        let mut prev_right: Option<gpui::Pixels> = None;
        for selector in selectors {
            let bounds = window
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} should render"));
            assert!(
                bounds.left() >= container.left() && bounds.right() <= container.right(),
                "{selector} bounds {bounds:?} overflow container {container:?}"
            );
            if let Some(prev) = prev_right {
                assert!(
                    prev <= bounds.left(),
                    "{selector} overlaps previous tab: prev_right={prev:?}, left={:?}",
                    bounds.left()
                );
            }
            prev_right = Some(bounds.right());
        }
        let _ = graph;
    }

    #[gpui::test]
    fn compare_select_includes_remote_branches_without_duplicates(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    remote_branches: vec![
                        "origin/master".into(),
                        "origin/adbc_master_v7.0.2609".into(),
                    ],
                    compare_branch: "origin/adbc_master_v7.0.2609".into(),
                    comparison: Some(GitComparison {
                        current_count: 1,
                        target_count: 2,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.run_until_parked();
        graph.read_with(cx, |g, cx| {
            assert_eq!(
                g.compare.read(cx).value().map(|s| s.as_ref()),
                Some("origin/adbc_master_v7.0.2609")
            );
            assert!(g.comparison_available());
        });
    }
