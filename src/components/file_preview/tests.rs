    use super::*;
    use gpui::Focusable;
    use std::{cell::RefCell, rc::Rc};
    #[gpui::test]
    fn large_directory_builds_only_visible_rows(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        view.update(window, |view, cx| {
            view.set_expanded(true, cx);
            view.set_directory(
                "/project".into(),
                None,
                (0..1000)
                    .map(|index| FilePreviewEntry {
                        name: format!("file-{index}.rs"),
                        path: format!("/project/file-{index}.rs"),
                        directory: false,
                        previewable: true,
                    })
                    .collect(),
                cx,
            );
        });
        assert!(
            window
                .debug_bounds("preview-entry:/project/file-0.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-entry:/project/file-999.rs")
                .is_none()
        );
    }

    #[gpui::test]
    fn project_query_survives_async_file_loading(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        view.update(window, |view, cx| {
            view.set_content_only(true, cx);
            view.set_loading("main.rs".into(), cx);
            view.set_document_search("测试".into(), Some(2), cx);
            view.set_file(
                "main.rs".into(),
                None,
                "rust".into(),
                "// header\n// 测试\n".into(),
                cx,
            );
        });
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert_eq!(view.search.read(cx).value(), "测试");
            assert!(view.search_open);
            let Page::File(Some(editor)) = &view.page else {
                panic!("file expected")
            };
            assert_eq!(editor.read(cx).search_query(), "测试");
            assert_eq!(view.search_match, Some((0, 1)));
        });
    }

    struct SearchHost(Entity<FilePreview>);
    impl Render for SearchHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let controls = self.0.update(cx, |view, cx| view.document_controls(cx));
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(controls)
                .child(div().flex_1().min_h_0().child(self.0.clone()))
        }
    }

    #[gpui::test]
    fn document_search_opens_focused_capsule_and_escape_closes_it(cx: &mut gpui::TestAppContext) {
        let (_host, window) = cx.add_window_view(|_, cx| {
            SearchHost(cx.new(|cx| {
                let mut view = FilePreview::new(cx);
                view.set_content_only(true, cx);
                view.set_expanded(true, cx);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                view
            }))
        });
        assert!(window.debug_bounds("file-preview-search-capsule").is_none());
        let trigger = window.debug_bounds("file-preview-search-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("file-preview-search-capsule").is_some());
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("file-preview-search-capsule").is_none());
    }

    #[gpui::test]
    fn search_capsule_animates_exit_cancels_on_reopen_and_collapses_replace(
        cx: &mut gpui::TestAppContext,
    ) {
        let preview = cx.new(|cx| {
            let mut view = FilePreview::new(cx).editable(true);
            view.set_content_only(true, cx);
            view.set_expanded(true, cx);
            view.set_file(
                "/project/main.rs".into(),
                None,
                "rust".into(),
                "fn main() {}\n".into(),
                cx,
            );
            view
        });
        let (_host, window) = cx.add_window_view(|_, _| SearchHost(preview.clone()));

        // Open search capsule and verify initial revision.
        let trigger = window.debug_bounds("file-preview-search-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("file-preview-search-capsule").is_some());
        let rev1 = preview.read_with(window, |v, _| v.search_anim_rev);

        // Close transitions to closing ghost immediately.
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("file-preview-search-capsule").is_none());
        assert!(
            window
                .debug_bounds("file-preview-search-capsule-closing")
                .is_some()
        );
        preview.read_with(window, |v, _| {
            assert!(!v.search_open);
            assert!(v.search_closing);
        });

        // Reopening mid-exit cancels close task and increments revision.
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("file-preview-search-capsule").is_some());
        assert!(
            window
                .debug_bounds("file-preview-search-capsule-closing")
                .is_none()
        );
        preview.read_with(window, |v, _| {
            assert!(v.search_open);
            assert!(!v.search_closing);
            assert!(v.search_close_task.is_none());
            assert_eq!(v.search_anim_rev, rev1.wrapping_add(1));
        });

        // Advancing clock past leave duration leaves reopened capsule intact.
        window.executor()
            .advance_clock(FilePreview::SEARCH_LEAVE_DURATION + std::time::Duration::from_millis(20));
        window.run_until_parked();
        assert!(window.debug_bounds("file-preview-search-capsule").is_some());

        // Toggle replace on then off and verify collapse animation finishes.
        let rep_rev0 = preview.read_with(window, |v, _| v.replace_anim_rev);
        preview.update(window, |v, cx| {
            v.set_replace_open(true, cx);
            cx.notify();
        });
        window.run_until_parked();
        preview.read_with(window, |v, _| {
            assert!(v.replace_open);
            assert!(!v.replace_closing);
            assert_eq!(v.replace_anim_rev, rep_rev0.wrapping_add(1));
        });
        preview.update(window, |v, cx| {
            v.set_replace_open(false, cx);
            cx.notify();
        });
        preview.read_with(window, |v, _| {
            assert!(!v.replace_open);
            assert!(v.replace_closing);
        });
        window.executor()
            .advance_clock(FilePreview::REPLACE_LEAVE_DURATION + std::time::Duration::from_millis(20));
        window.run_until_parked();
        preview.read_with(window, |v, _| {
            assert!(!v.replace_open);
            assert!(!v.replace_closing);
            assert!(v.replace_close_task.is_none());
        });

        // Closing capsule with replace open keeps replace row on the fading ghost until timer fires.
        preview.update(window, |v, cx| {
            v.set_replace_open(true, cx);
            cx.notify();
        });
        preview.update(window, |v, cx| {
            v.close_search(None, cx);
        });
        window.run_until_parked();
        preview.read_with(window, |v, _| {
            assert!(!v.search_open);
            assert!(v.search_closing);
            assert!(v.search_closing_had_replace);
        });
        assert!(
            window
                .debug_bounds("file-preview-search-capsule-closing")
                .is_some()
        );
        window.executor()
            .advance_clock(FilePreview::SEARCH_LEAVE_DURATION + std::time::Duration::from_millis(20));
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("file-preview-search-capsule-closing")
                .is_none()
        );
        preview.read_with(window, |v, _| {
            assert!(!v.search_closing);
            assert!(!v.search_closing_had_replace);
            assert!(v.search_close_task.is_none());
        });
    }

    #[gpui::test]
    fn hosted_document_omits_header_and_sidebar_keeps_it(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        assert!(window.debug_bounds("file-preview-header").is_some());
        view.update(window, |view, cx| {
            view.set_standalone(true, cx);
            view.set_content_only(true, cx);
        });
        assert!(window.debug_bounds("file-preview-header").is_none());
        view.update(window, |view, cx| view.set_content_only(false, cx));
        assert!(window.debug_bounds("file-preview-header").is_some());
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    #[gpui::test]
    fn html_preview_is_available_without_creating_native_view_until_selected(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file(
                    "/project/index.HTML".into(),
                    None,
                    "text".into(),
                    "<h1>Hello</h1>".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert_eq!(view.html.as_deref(), Some("<h1>Hello</h1>"));
                assert!(view.browser.is_none());
                assert!(!view.markdown_preview);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                assert!(!view.has_rendered_preview());
                assert!(view.html.is_none());
            });
        });
    }
    #[gpui::test]
    fn tree_reuses_children_retries_errors_and_ignores_cancelled_requests(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_directory(
                    "/project".into(),
                    None,
                    vec![FilePreviewEntry {
                        name: "src".into(),
                        path: "/project/src".into(),
                        directory: true,
                        previewable: true,
                    }],
                    cx,
                );
                view.toggle_folder("/project/src".into(), cx);
                let first = view.next_request;
                view.set_directory_children(
                    "/project/src".into(),
                    first + 1,
                    Ok((vec![], false)),
                    cx,
                );
                assert!(view.folders["/project/src"].entries.is_none());
                view.set_directory_children(
                    "/project/src".into(),
                    first,
                    Err("读取失败".into()),
                    cx,
                );
                assert!(view.folders["/project/src"].error.is_some());
                view.toggle_folder("/project/src".into(), cx);
                view.toggle_folder("/project/src".into(), cx);
                let second = view.next_request;
                assert!(second > first);
                view.cancel_directory_requests(cx);
                view.set_directory_children("/project/src".into(), second, Ok((vec![], false)), cx);
                assert!(view.folders["/project/src"].entries.is_none());
                view.toggle_folder("/project/src".into(), cx);
                let third = view.next_request;
                view.set_directory_children("/project/src".into(), third, Ok((vec![], false)), cx);
                assert!(view.folders["/project/src"].entries.is_some());
                view.toggle_folder("/project/src".into(), cx);
                view.toggle_folder("/project/src".into(), cx);
                assert_eq!(
                    view.next_request, third,
                    "cached children must not request another read"
                );
            });
        });
    }

    #[gpui::test]
    fn expand_button_requests_host_layout_changes(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let received = requests.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, view, event: &FilePreviewEvent, cx| {
                if let FilePreviewEvent::ExpandedChanged(expanded) = event {
                    received.borrow_mut().push(*expanded);
                    view.update(cx, |view, cx| view.set_expanded(*expanded, cx));
                }
            })
            .detach();
        });
        for _ in 0..2 {
            window.run_until_parked();
            let button = window.debug_bounds("file-preview-expand").unwrap();
            window.simulate_click(button.center(), Default::default());
        }
        window.run_until_parked();
        assert_eq!(*requests.borrow(), vec![true, false]);
    }
    #[gpui::test]
    fn expanded_source_search_steps_through_matches_and_resets_for_a_new_file(
        cx: &mut gpui::TestAppContext,
    ) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                "main.go".into(),
                None,
                "go".into(),
                "needle\nNeedle".into(),
                cx,
            );
            preview
        });
        assert!(window.debug_bounds("file-preview-search").is_none());
        let entry = view.update(window, |view, cx| {
            view.set_expanded(true, cx);
            view.search.clone()
        });
        assert!(window.debug_bounds("file-preview-search").is_some());
        window.update(|window, cx| window.focus(&entry.focus_handle(cx), cx));
        entry.update(window, |entry, cx| entry.set_value("needle", cx));
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((0, 2))
        );
        window.simulate_keystrokes("enter");
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((1, 2))
        );
        window.simulate_keystrokes("shift-enter");
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((0, 2))
        );
        view.update(window, |view, cx| {
            view.set_file("other.go".into(), None, "go".into(), "needle".into(), cx);
            assert!(view.search.read(cx).value().is_empty());
            assert!(view.search_match.is_none());
        });
    }

    #[gpui::test]
    fn loading_keeps_the_old_body_and_applies_queued_line_to_the_new_file(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file("first.txt".into(), None, "text".into(), "first".into(), cx);
                assert!(view.begin_loading("second.txt".into(), cx));
                let Page::File(Some(editor)) = &view.page else {
                    panic!("old body disappeared")
                };
                assert_eq!(editor.read(cx).content(), "first");
                view.reveal_line(2, cx);
                view.show_loading(cx);
                assert!(matches!(view.page, Page::Loading));
                view.set_file(
                    "second.txt".into(),
                    None,
                    "text".into(),
                    "new\nsecond".into(),
                    cx,
                );
                let Page::File(Some(editor)) = &view.page else {
                    panic!("source missing")
                };
                assert_eq!(editor.read(cx).selected_line(), Some(2));
            });
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn rendered_markdown_loads_without_a_source_editor(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        view.update(window, |view, cx| {
            view.set_file_mode(
                "readme.md".into(),
                None,
                "markdown".into(),
                "# Readme".into(),
                true,
                cx,
            );
            assert!(matches!(view.page, Page::File(None)));
        });
        window.run_until_parked();
        view.update(window, |view, cx| {
            let markdown = view
                .markdown
                .as_ref()
                .expect("background preview should finish");
            assert!(markdown.read(cx).is_preview());
            assert!(matches!(view.page, Page::File(None)));
            view.set_rendered_preview(false, cx);
            assert!(matches!(view.page, Page::File(Some(_))));
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn markdown_preview_is_read_only_and_resets_for_other_files(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file(
                    "/project/README.MD".into(),
                    None,
                    "text".into(),
                    "# Title\n\n**Hello**".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert!(view.markdown.is_none());
                assert!(!view.markdown_preview);
                view.set_rendered_preview(true, cx);
                assert!(view.markdown_task.is_some());
                view.reveal_line(2, cx);
                assert!(!view.markdown_preview);
                view.set_theme(ThemePreset::default(), cx);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                assert!(view.markdown.is_none());
                assert!(!view.markdown_preview);
                view.set_file(
                    "/project/notes".into(),
                    None,
                    "markdown".into(),
                    "# Notes".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert!(view.markdown.is_none());
                view.set_loading("/project".into(), cx);
                assert!(!view.has_rendered_preview());
            });
        });
    }
    #[gpui::test]
    fn file_preview_quotes_exact_source_lines_and_remains_read_only(cx: &mut gpui::TestAppContext) {
        cx.update(super::super::bind_code_card_keys);
        let content = "alpha\n中文 beta\nlast\n";
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut view = FilePreview::new(cx);
            view.set_file(
                "/project/source.rs".into(),
                Some("/project".into()),
                "rust".into(),
                content.into(),
                cx,
            );
            view
        });
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::QuoteRequested { path, selection } = event {
                    received
                        .borrow_mut()
                        .push((path.clone(), selection.clone()));
                }
            })
            .detach();
        });
        window.run_until_parked();
        let editor = view.read_with(window, |view, _| match &view.page {
            Page::File(Some(editor)) => editor.clone(),
            _ => panic!(),
        });
        window.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
        window.simulate_keystrokes("cmd-a");
        window.run_until_parked();
        assert!(window.debug_bounds("quote-preview-selection").is_none());
        window.simulate_mouse_down(
            gpui::point(px(80.), px(55.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let quote = window.debug_bounds("code-card-quote").unwrap();
        window.simulate_click(quote.center(), Default::default());
        window.run_until_parked();
        assert_eq!(events.borrow().len(), 1);
        window.simulate_keystrokes("cmd-shift-l");
        window.run_until_parked();
        assert_eq!(events.borrow().len(), 2);
        let (path, selection) = events.borrow()[0].clone();
        assert_eq!(path, "/project/source.rs");
        assert_eq!((selection.start_line, selection.end_line), (1, 3));
        assert_eq!(selection.text, content);
        window.simulate_input("cannot edit");
        editor.read_with(window, |editor, _| assert_eq!(editor.content(), content));
    }

    #[test]
    fn split_breadcrumbs_handles_various_paths() {
        let segs = split_breadcrumbs(
            "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs",
            true,
        );
        assert_eq!(segs.len(), 6);
        assert_eq!(segs[0].name, "ygy");
        assert_eq!(segs[0].path, "/Users/ygy");
        assert_eq!(segs[0].dir_path, "/Users/ygy");
        assert!(!segs[0].is_file);

        assert_eq!(segs[1].name, "Workspace");
        assert_eq!(segs[2].name, "gpui-glint");
        assert_eq!(segs[3].name, "src");
        assert_eq!(segs[4].name, "components");
        assert_eq!(
            segs[4].dir_path,
            "/Users/ygy/Workspace/gpui-glint/src/components"
        );
        assert!(!segs[4].is_file);

        assert_eq!(segs[5].name, "icon.rs");
        assert_eq!(
            segs[5].path,
            "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs"
        );
        assert_eq!(
            segs[5].dir_path,
            "/Users/ygy/Workspace/gpui-glint/src/components"
        );
        assert!(segs[5].is_file);

        // Directory leaf
        let dir_segs = split_breadcrumbs("/Users/ygy/Workspace/gpui-glint/src/components", false);
        assert_eq!(dir_segs.len(), 5);
        assert_eq!(dir_segs.last().unwrap().name, "components");
        assert!(!dir_segs.last().unwrap().is_file);

        // Linux home
        let linux_segs = split_breadcrumbs("/home/ubuntu/project/main.py", true);
        assert_eq!(linux_segs[0].name, "ubuntu");
        assert_eq!(linux_segs.last().unwrap().name, "main.py");
        assert!(linux_segs.last().unwrap().is_file);

        // Relative path
        let rel_segs = split_breadcrumbs("crates/glint-agent/src/lib.rs", true);
        assert_eq!(rel_segs.len(), 4);
        assert_eq!(rel_segs[0].name, "crates");
        assert_eq!(rel_segs.last().unwrap().name, "lib.rs");

        // SSH URI
        let ssh_segs = split_breadcrumbs("ssh://user@host/home/user/app/index.js", true);
        assert_eq!(ssh_segs[0].name, "user");
        assert_eq!(ssh_segs.last().unwrap().name, "index.js");
        assert_eq!(
            ssh_segs.last().unwrap().dir_path,
            "ssh://user@host/home/user/app"
        );

        #[cfg(windows)]
        {
            let win_verbatim = split_breadcrumbs(
                r"\\?\D:\Workspace\IM\kim\internal\logic\app_message.go",
                true,
            );
            assert_eq!(win_verbatim[0].name, "Workspace");
            assert_eq!(win_verbatim[1].name, "IM");
            assert_eq!(win_verbatim[1].dir_path, r"\\?\D:\Workspace\IM");
            assert_eq!(
                win_verbatim.last().unwrap().dir_path,
                r"\\?\D:\Workspace\IM\kim\internal\logic"
            );

            let dir = tempfile::tempdir().unwrap();
            let nested = dir.path().join("Workspace").join("IM");
            std::fs::create_dir_all(&nested).unwrap();
            let file = nested.join("app_message.go");
            std::fs::write(&file, "package logic\n").unwrap();
            let canonical = file.canonicalize().unwrap();
            let segs = split_breadcrumbs(&canonical.to_string_lossy(), true);
            let im_seg = segs.iter().find(|s| s.name == "IM").unwrap();
            let entries = FilePreview::read_local_directory_entries(&im_seg.dir_path)
                .expect("Windows verbatim breadcrumb dir_path must be readable");
            assert!(entries.iter().any(|e| e.name == "app_message.go"));
        }
    }

    #[gpui::test]
    fn breadcrumbs_sidebar_navigation_and_popover_entry_click(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let components_dir = dir.path().join("src").join("components");
        let code_card_dir = components_dir.join("code_card");
        std::fs::create_dir_all(&code_card_dir).unwrap();
        let icon_path = components_dir.join("icon.rs");
        let code_font_path = components_dir.join("code_font.rs");
        let source_syntax_path = code_card_dir.join("source_syntax.rs");
        std::fs::write(&icon_path, "pub struct Icon;").unwrap();
        std::fs::write(&code_font_path, "pub fn family() {}").unwrap();
        std::fs::write(&source_syntax_path, "pub fn highlight() {}").unwrap();

        let components_str = components_dir.to_string_lossy().into_owned();
        let code_card_str = code_card_dir.to_string_lossy().into_owned();
        let icon_str = icon_path.to_string_lossy().into_owned();
        let source_syntax_str = source_syntax_path.to_string_lossy().into_owned();
        let components_idx = split_breadcrumbs(&icon_str, true)
            .iter()
            .position(|seg| seg.name == "components")
            .expect("components segment");

        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                icon_str.clone(),
                Some(components_str.clone()),
                "rust".into(),
                "pub struct Icon;".into(),
                cx,
            );
            preview
        });
        window.simulate_resize(gpui::size(gpui::px(600.), gpui::px(400.)));

        let opened = Rc::new(RefCell::new(Vec::new()));
        let received = opened.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::OpenRequested(path) = event {
                    received.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        window.run_until_parked();

        // Check breadcrumb segments are rendered
        assert!(window.debug_bounds("breadcrumb-seg:components").is_some());
        assert!(window.debug_bounds("breadcrumb-seg:icon.rs").is_some());

        // Open breadcrumb popover for "components"
        view.update(window, |preview, cx| {
            preview.set_open_breadcrumb(Some(components_idx), cx);
        });
        window.run_until_parked();

        let code_card_selector: &'static str =
            Box::leak(format!("breadcrumb-entry:{code_card_str}").into_boxed_str());
        let source_syntax_selector: &'static str =
            Box::leak(format!("breadcrumb-entry:{source_syntax_str}").into_boxed_str());

        // Check header and entries inside popover dropdown are rendered
        assert!(window.debug_bounds("breadcrumb-dropdown-header").is_some());
        assert!(window.debug_bounds(code_card_selector).is_some());
        // source_syntax.rs should not be visible yet because code_card is collapsed
        assert!(window.debug_bounds(source_syntax_selector).is_none());

        // Click code_card directory to expand it
        let dir_bounds = window.debug_bounds(code_card_selector).unwrap();
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();

        // Now source_syntax.rs should be visible inside the tree! Popover must stay open!
        assert_eq!(
            view.read_with(window, |p, cx| p.open_breadcrumb(cx)),
            Some(components_idx)
        );
        assert!(window.debug_bounds(source_syntax_selector).is_some());

        // Click nested entry "source_syntax.rs"
        let child_bounds = window.debug_bounds(source_syntax_selector).unwrap();
        window.simulate_click(child_bounds.center(), Default::default());
        window.run_until_parked();

        // Verify OpenRequested was emitted for the nested child and popover closed
        assert_eq!(*opened.borrow(), vec![source_syntax_str]);
        assert_eq!(view.read_with(window, |p, cx| p.open_breadcrumb(cx)), None);
    }

    #[test]
    fn calculate_visible_breadcrumb_start_prioritizes_leaf_and_hides_root() {
        let segs = split_breadcrumbs(
            "/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src/edits_ui.rs",
            true,
        );
        assert_eq!(segs.len(), 7);
        assert_eq!(segs.last().unwrap().name, "edits_ui.rs");

        // When ample width (e.g. 1000px): all 7 items shown from index 0
        let start_wide = calculate_visible_breadcrumb_start(&segs, 1000.0);
        assert_eq!(start_wide, 0);

        // When narrow sidebar width (e.g. 240px, like in sidebar): root paths hidden, leaf edits_ui.rs visible
        let start_narrow = calculate_visible_breadcrumb_start(&segs, 240.0);
        assert!(start_narrow > 0);
        assert!(start_narrow < segs.len());
        // Leaf segment (index 6) is always included!
        assert!(segs[start_narrow..].iter().any(|s| s.name == "edits_ui.rs"));
        // Root segments (like "ygy", "Workspace") are hidden!
        assert!(!segs[start_narrow..].iter().any(|s| s.name == "ygy"));

        // When very tight (e.g. 80px): only leaf item shown
        let start_tiny = calculate_visible_breadcrumb_start(&segs, 80.0);
        assert_eq!(start_tiny, segs.len() - 1);
        assert_eq!(segs[start_tiny].name, "edits_ui.rs");
    }

    #[gpui::test]
    fn breadcrumbs_narrow_width_hides_root_paths_and_shows_leaf_with_ellipsis_popover(
        cx: &mut gpui::TestAppContext,
    ) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                "/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src/edits_ui.rs".into(),
                Some("/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src".into()),
                "rust".into(),
                "pub struct State;".into(),
                cx,
            );
            // Simulate narrow width of 240px
            preview
                .breadcrumb
                .update(cx, |b, cx| b.set_breadcrumb_width_for_test(Some(240.0), cx));
            preview
        });
        window.simulate_resize(gpui::size(px(340.), px(400.)));

        let opened = Rc::new(RefCell::new(Vec::new()));
        let received = opened.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::OpenRequested(path) = event {
                    received.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        window.run_until_parked();

        // Leaf file edits_ui.rs MUST be visible
        assert!(window.debug_bounds("breadcrumb-seg:edits_ui.rs").is_some());
        // Ellipsis button MUST be visible
        assert!(window.debug_bounds("breadcrumb-seg:ellipsis").is_some());
        // Root item "ygy" MUST be hidden from the main bar
        assert!(window.debug_bounds("breadcrumb-seg:ygy").is_none());

        // Open ellipsis popover
        view.update(window, |preview, cx| {
            preview.set_open_breadcrumb(Some(ELLIPSIS_BREADCRUMB_INDEX), cx);
        });
        window.run_until_parked();

        // Hidden root item "ygy" should now be in the ellipsis dropdown
        assert!(
            window
                .debug_bounds("breadcrumb-ellipsis-item:ygy")
                .is_some()
        );

        // Click "ygy" in the ellipsis dropdown
        let ygy_bounds = window.debug_bounds("breadcrumb-ellipsis-item:ygy").unwrap();
        window.simulate_click(ygy_bounds.center(), Default::default());
        window.run_until_parked();

        // Verify OpenRequested was emitted for /Users/ygy and popover closed
        assert_eq!(*opened.borrow(), vec!["/Users/ygy".to_owned()]);
        assert_eq!(view.read_with(window, |p, cx| p.open_breadcrumb(cx)), None);
    }

    #[test]
    fn sticky_tree_ancestors_pins_parent_folders_when_scrolled() {
        let entry = |name: &str, directory: bool| FilePreviewEntry {
            name: name.into(),
            path: format!("/repo/{name}"),
            directory,
            previewable: !directory,
        };
        let rows = vec![
            (entry("crates", true), 0),
            (entry("glint-api", true), 1),
            (entry("src", true), 2),
            (entry("a.rs", false), 3),
            (entry("b.rs", false), 3),
            (entry("c.rs", false), 3),
        ];
        assert!(FilePreview::sticky_tree_ancestors(&rows, 0.0).is_empty());
        let sticky = FilePreview::sticky_tree_ancestors(&rows, 26.0 * 3.5);
        let names = sticky
            .into_iter()
            .map(|(e, d)| (e.name, d))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                ("crates".to_owned(), 0),
                ("glint-api".to_owned(), 1),
                ("src".to_owned(), 2),
            ]
        );
    }

    #[gpui::test]
    fn tree_context_menu_copies_full_and_relative_paths(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("file-preview-tree-menu").is_some());

        let copy_rel = window.debug_bounds("tree-menu-copy-relative").unwrap();
        window.simulate_click(copy_rel.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "main.rs"
        );
        assert!(window.debug_bounds("file-preview-tree-menu").is_none());

        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let copy_path = window.debug_bounds("tree-menu-copy-path").unwrap();
        window.simulate_click(copy_path.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "/repo/src"
        );
    }

    #[gpui::test]
    fn tree_renders_git_status_badges_dots_and_ignored_entries(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "target".into(),
                    path: "/repo/target".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "new.rs".into(),
                    path: "/repo/new.rs".into(),
                    directory: false,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "clean.rs".into(),
                    path: "/repo/clean.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            let mut statuses = std::collections::HashMap::new();
            statuses.insert("/repo/src".to_owned(), TreeGitStatus::Modified);
            statuses.insert("/repo/target".to_owned(), TreeGitStatus::Ignored);
            statuses.insert("/repo/main.rs".to_owned(), TreeGitStatus::Modified);
            statuses.insert("/repo/new.rs".to_owned(), TreeGitStatus::Untracked);
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
            preview.set_git_statuses(statuses, cx);
        });
        window.run_until_parked();

        assert!(
            window
                .debug_bounds("preview-git-status:/repo/src")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/main.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/new.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/target")
                .is_none()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/clean.rs")
                .is_none()
        );
    }

    #[gpui::test]
    fn tree_and_file_context_menus_emit_file_history_when_enabled(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx).history_action(true));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        let requested = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = requested.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::HistoryRequested { path } = event {
                    sink.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        // Directory context menu should not offer file history.
        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-menu-file-history").is_none());
        window.simulate_keystrokes("escape");
        window.run_until_parked();

        // File entry in tree should offer file history and emit HistoryRequested.
        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let history_item = window.debug_bounds("tree-menu-file-history").unwrap();
        window.simulate_click(history_item.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*requested.borrow(), vec!["/repo/main.rs".to_owned()]);

        // File content context menu should also offer file history and emit HistoryRequested.
        view.update(window, |preview, cx| {
            preview.navigation = None;
            preview.set_standalone(true, cx);
            preview.set_content_only(true, cx);
            preview.set_file(
                "/repo/src/lib.rs".into(),
                Some("/repo/src".into()),
                "rust".into(),
                "fn main() {}\n".into(),
                cx,
            );
        });
        window.run_until_parked();
        window.simulate_mouse_down(
            gpui::point(px(120.), px(60.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let editor_history = window.debug_bounds("code-card-history").unwrap();
        window.simulate_click(editor_history.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *requested.borrow(),
            vec!["/repo/main.rs".to_owned(), "/repo/src/lib.rs".to_owned()]
        );
    }

    #[gpui::test]
    fn tree_context_menu_emits_reveal_in_project_for_files_only(cx: &mut gpui::TestAppContext) {
        let (view, window) =
            cx.add_window_view(|_, cx| FilePreview::new(cx).reveal_in_project_action(true));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        let revealed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = revealed.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::RevealInProject { path } = event {
                    sink.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-menu-reveal-in-project").is_none());
        window.simulate_keystrokes("escape");
        window.run_until_parked();

        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let reveal_item = window.debug_bounds("tree-menu-reveal-in-project").unwrap();
        window.simulate_click(reveal_item.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*revealed.borrow(), vec!["/repo/main.rs".to_owned()]);
    }

    #[gpui::test]
    fn file_preview_soft_wraps_long_source_lines_without_horizontal_scrollbar(
        cx: &mut gpui::TestAppContext,
    ) {
        struct NarrowPreview(Entity<FilePreview>);
        impl Render for NarrowPreview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).h(px(260.)).child(self.0.clone())
            }
        }
        let (host, window) = cx.add_window_view(|_, cx| {
            let view = cx.new(|cx| {
                let mut preview = FilePreview::new(cx);
                preview.set_content_only(true, cx);
                preview.set_file(
                    "/repo/main.rs".into(),
                    None,
                    "rust".into(),
                    format!("let value = \"{}\";\n", "alpha_beta_gamma ".repeat(20)),
                    cx,
                );
                preview
            });
            NarrowPreview(view)
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("code-card-horizontal-scrollbar")
                .is_none()
        );
        let editor = host.read_with(window, |host, cx| {
            let Page::File(Some(editor)) = &host.0.read(cx).page else {
                panic!("source editor expected");
            };
            editor.clone()
        });
        let num_bounds = window.debug_bounds("code-line-number:0").unwrap();
        editor.read_with(window, |editor, _| {
            assert!(editor.wrapped_line_height_for_test(0).unwrap() > px(25.));
            assert!(num_bounds.size.height < px(25.));
        });
    }

    #[gpui::test]
    fn file_preview_reloads_clean_file_and_preserves_dirty_edits(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx).editable(true);
            preview.set_content_only(true, cx);
            preview.set_file(
                "/repo/api.xidl".into(),
                None,
                "xidl".into(),
                "line 1\nline 2\n".into(),
                cx,
            );
            preview
        });
        window.run_until_parked();

        // Clean file reloads external disk changes without marking dirty.
        let reloaded = view.update(window, |preview, cx| {
            preview.reload_file_if_clean("line 1\nline 2\nline 3\n".into(), cx)
        });
        assert!(reloaded);
        view.read_with(window, |preview, cx| {
            assert!(!preview.is_dirty(cx));
            assert_eq!(preview.saved_content(), Some("line 1\nline 2\nline 3\n"));
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            assert_eq!(editor.read(cx).content(), "line 1\nline 2\nline 3\n");
        });

        // Dirty file with unsaved user edits is never overwritten by external reload.
        view.update(window, |preview, cx| {
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            editor.update(cx, |editor, cx| {
                editor.set_content("unsaved user edit\n", cx);
            });
        });
        let reloaded = view.update(window, |preview, cx| {
            preview.reload_file_if_clean("external agent edit\n".into(), cx)
        });
        assert!(!reloaded);
        view.read_with(window, |preview, cx| {
            assert!(preview.is_dirty(cx));
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            assert_eq!(editor.read(cx).content(), "unsaved user edit\n");
        });
    }

    #[gpui::test]
    fn apply_directory_refresh_updates_expanded_folders_when_child_file_is_selected(
        cx: &mut gpui::TestAppContext,
    ) {
        let root_entries = vec![FilePreviewEntry {
            name: "docs".into(),
            path: "/repo/docs".into(),
            directory: true,
            previewable: false,
        }];
        let initial_docs = vec![FilePreviewEntry {
            name: "components.md".into(),
            path: "/repo/docs/components.md".into(),
            directory: false,
            previewable: true,
        }];
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_directory("/repo".into(), None, root_entries.clone(), cx);
            preview.folders.insert(
                "/repo/docs".into(),
                FolderNode {
                    expanded: true,
                    loading: None,
                    entries: Some(initial_docs.clone()),
                    error: None,
                },
            );
            preview.set_selected_path("/repo/docs/components.md".into(), cx);
            preview
        });
        window.run_until_parked();

        // Newly created file in an expanded folder must appear even when a child file is selected.
        let updated_docs = vec![
            FilePreviewEntry {
                name: "code-review.md".into(),
                path: "/repo/docs/code-review.md".into(),
                directory: false,
                previewable: true,
            },
            FilePreviewEntry {
                name: "components.md".into(),
                path: "/repo/docs/components.md".into(),
                directory: false,
                previewable: true,
            },
        ];
        view.update(window, |preview, cx| {
            preview.apply_directory_refresh(
                "/repo",
                root_entries.clone(),
                false,
                vec![("/repo/docs".into(), Some((updated_docs.clone(), false)))],
                cx,
            );
        });
        view.read_with(window, |preview, _| {
            assert_eq!(preview.path, "/repo/docs/components.md");
            let entries = preview
                .folders
                .get("/repo/docs")
                .and_then(|node| node.entries.as_ref())
                .expect("expanded docs folder should retain entries");
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["code-review.md", "components.md"]);
        });

        // Refreshes for an unrelated root path must still be ignored.
        view.update(window, |preview, cx| {
            preview.apply_directory_refresh("/other-repo", Vec::new(), false, Vec::new(), cx);
        });
        view.read_with(window, |preview, _| {
            assert_eq!(
                preview.navigation.as_ref().map(|(root, _)| root.as_str()),
                Some("/repo")
            );
            let entries = preview
                .folders
                .get("/repo/docs")
                .and_then(|node| node.entries.as_ref())
                .expect("unrelated root refresh must not clear docs");
            assert_eq!(entries.len(), 2);
        });
    }

    #[gpui::test]
    fn is_loading_tracks_loading_and_cleared_editable_buffer(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx).editable(true));
        view.update(window, |preview, cx| {
            preview.set_loading("demo.rs".into(), cx);
        });
        view.read_with(window, |preview, _| {
            assert!(preview.is_loading());
        });

        view.update(window, |preview, cx| {
            preview.set_file(
                "demo.rs".into(),
                None,
                "rust".into(),
                "fn original() {}\n".into(),
                cx,
            );
        });
        view.read_with(window, |preview, cx| {
            assert!(!preview.is_loading());
            assert_eq!(preview.current_content(cx), "fn original() {}\n");
        });

        view.update(window, |preview, cx| {
            let Page::File(Some(editor)) = &preview.page else {
                panic!("file editor expected");
            };
            editor.update(cx, |editor, cx| {
                editor.set_content("", cx);
            });
        });
        view.read_with(window, |preview, cx| {
            assert!(!preview.is_loading());
            assert_eq!(preview.current_content(cx), "");
        });
    }
