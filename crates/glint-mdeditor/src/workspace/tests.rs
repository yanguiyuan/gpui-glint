    use super::*;
    use gpui::{px, size};

    #[gpui::test]
    fn ctrl_f_opens_document_search_steps_matches_and_escape_closes(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workspace_keys);
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "测试文档", "第一段 关键词\n\n第二段 关键词\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_none());
        let focus = workspace.read_with(window, |ws, _| ws.focus.clone());
        window.update(|window, cx| window.focus(&focus, cx));
        window.simulate_keystrokes("ctrl-f");
        window.run_until_parked();
        assert!(
            window.debug_bounds("markdown-doc-search-bar").is_some(),
            "ctrl-f must open the document search bar"
        );
        workspace.update(window, |ws, cx| {
            ws.doc_search
                .update(cx, |entry, cx| entry.set_value("关键词", cx));
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.doc_search_match, Some((0, 2)));
        });
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.doc_search_match, Some((1, 2)));
        });
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert!(
            window.debug_bounds("markdown-doc-search-bar").is_none(),
            "escape must close the document search bar"
        );
    }

    #[gpui::test]
    fn toc_starts_collapsed_and_expands_on_click(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "目录测试", "# 标题\n\n正文\n").unwrap();
        let (_workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        let expand = window
            .debug_bounds("document-expand-toc")
            .expect("TOC expand toggle must be visible by default");
        assert!(
            window.debug_bounds("document-collapse-toc").is_none(),
            "TOC sidebar must start collapsed"
        );
        window.simulate_click(expand.center(), Default::default());
        window.run_until_parked();
        assert!(
            window.debug_bounds("document-collapse-toc").is_some(),
            "clicking expand toggle must open the TOC sidebar"
        );
        assert!(window.debug_bounds("document-expand-toc").is_none());
    }

    #[gpui::test]
    fn new_document_starts_with_empty_body_and_hides_toc_without_headings(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        workspace.update(window, |ws, cx| ws.create_document(cx));
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .expect("created document must be active");
            assert_eq!(doc.editor.read(cx).markdown(), "");
        });
        assert!(
            window.debug_bounds("document-expand-toc").is_none(),
            "TOC toggle must be hidden when document has no headings"
        );
    }

    #[gpui::test]
    fn host_toc_style_switches_open_and_newly_opened_documents(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "一", "# 第一篇\n\n正文\n").unwrap();
        let second = storage::create(dir.path(), "二", "# 第二篇\n\n正文\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        assert!(window.debug_bounds("document-expand-toc").is_some());
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());

        workspace.update(window, |ws, cx| {
            ws.set_host_toc_style(DocumentTocStyle::Floating, cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("document-expand-toc").is_none());
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());

        workspace.update(window, |ws, cx| {
            let next = if ws.documents.iter().any(|d| d.path == second) {
                first
            } else {
                second
            };
            ws.open_path(next, cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());
    }

    #[gpui::test]
    fn sidebar_context_menu_requires_confirmation_before_deleting_document(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = storage::create(dir.path(), "旧文档", "正文\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        let more_btn = window
            .debug_bounds("library-document-more:旧文档")
            .expect("sidebar more button must render");
        window.simulate_click(more_btn.center(), Default::default());
        window.run_until_parked();
        let delete_item = window
            .debug_bounds("sidebar-menu-delete")
            .expect("context menu must offer delete");
        window.simulate_click(delete_item.center(), Default::default());
        window.run_until_parked();
        assert!(path.exists(), "first click must arm delete confirmation");
        let confirm_item = window
            .debug_bounds("sidebar-menu-delete")
            .expect("menu must remain open for confirmation");
        window.simulate_click(confirm_item.center(), Default::default());
        window.run_until_parked();
        assert!(!path.exists(), "second click must delete workspace file");
        workspace.read_with(window, |ws, _| {
            assert!(!ws.recent.contains(&path));
            assert!(!ws.documents.iter().any(|d| d.path == path));
        });
    }

    #[gpui::test]
    fn pin_external_title_guard_reload_and_toggle_source_work(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workspace_keys);
        let dir = tempfile::tempdir().unwrap();
        let external_dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "Alpha", "a").unwrap();
        let second = storage::create(dir.path(), "Beta", "b").unwrap();
        let ext_same_name = external_dir.path().join("Alpha.md");
        fs::write(&ext_same_name, "# External\n").unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        // Pin Beta and verify it moves above Alpha in rendered bounds.
        let more_beta = window.debug_bounds("library-document-more:Beta").unwrap();
        window.simulate_click(more_beta.center(), Default::default());
        window.run_until_parked();
        let pin_item = window.debug_bounds("sidebar-menu-pin").unwrap();
        window.simulate_click(pin_item.center(), Default::default());
        window.run_until_parked();
        let alpha_bounds = window.debug_bounds("library-document:Alpha").unwrap();
        let beta_bounds = window.debug_bounds("library-document:Beta").unwrap();
        assert!(
            beta_bounds.top() < alpha_bounds.top(),
            "pinned item must appear first"
        );

        // Open external Alpha.md, verify title rename guard.
        workspace.update(window, |ws, cx| {
            ws.open_external(ext_same_name.clone(), cx);
            let ext_id = ws.active.unwrap();
            ws.rename_title(ext_id, "RenamedShouldBeIgnored", cx);
        });
        window.run_until_parked();
        assert!(
            ext_same_name.exists(),
            "external file must not be renamed by title edits"
        );

        // External disk edit conflict + reload_document recovery loop.
        fs::write(&first, "disk-updated\n").unwrap();
        workspace.update(window, |ws, cx| {
            ws.open_path(first.clone(), cx);
            let doc_id = ws.active.unwrap();
            ws.changed(doc_id, "local-edit\n".into(), cx);
            assert!(!ws.save(doc_id));
        });
        window.run_until_parked();
        let reload_btn = window
            .debug_bounds("markdown-reload-disk")
            .expect("disk conflict must expose topbar reload button");
        window.simulate_click(reload_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws.documents.iter().find(|d| d.path == first).unwrap();
            assert!(!doc.disk_conflict);
            assert_eq!(doc.editor.read(cx).markdown(), "disk-updated");
            assert_eq!(doc.source.read(cx).content(), "disk-updated\n");
        });

        // Toggle source mode via shortcut.
        let focus = workspace.read_with(window, |ws, _| ws.focus.clone());
        window.update(|window, cx| window.focus(&focus, cx));
        window.simulate_keystrokes("ctrl-\\");
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(doc.mode, EditorMode::Source);
        });

        // Reopen workspace from persisted session.json and verify pinned + active full-path restore.
        workspace.update(window, |ws, cx| ws.open_external(ext_same_name.clone(), cx));
        window.run_until_parked();
        let (reopened, window2) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window2.run_until_parked();
        reopened.read_with(window2, |ws, _| {
            assert_eq!(ws.pinned, vec![second.clone()]);
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, ext_same_name);
        });
    }

    #[gpui::test]
    fn topbar_search_preview_and_send_to_agent_work(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "方案文档", "# 方案\n\n正文细节\n").unwrap();
        let sent = std::rc::Rc::new(std::cell::RefCell::new(None::<(String, String)>));
        let sent_capture = sent.clone();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut ws = MarkdownWorkspace::new(dir.path().to_path_buf(), cx);
            ws.set_send_to_agent(Rc::new(move |title, content, _, _| {
                *sent_capture.borrow_mut() = Some((title, content));
            }));
            ws
        });
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        let search_btn = window
            .debug_bounds("markdown-topbar-search")
            .expect("topbar search button must be visible");
        window.simulate_click(search_btn.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_some());
        window.simulate_click(search_btn.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_none());

        let preview_btn = window
            .debug_bounds("markdown-topbar-preview")
            .expect("topbar preview button must be visible");
        window.simulate_click(preview_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert!(doc.editor.read(cx).is_preview());
        });

        let send_btn = window
            .debug_bounds("markdown-send-to-agent")
            .expect("send-to-agent button must be visible when handler is set");
        window.simulate_click(send_btn.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            sent.borrow().as_ref(),
            Some(&("方案文档".to_owned(), "# 方案\n\n正文细节\n".to_owned()))
        );
    }

    #[test]
    fn relative_time_formats_human_readable_buckets() {
        use std::time::Duration;
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(40_000_000);
        assert_eq!(
            format_relative_time(now - Duration::from_secs(20), now),
            "刚刚"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(5 * 60), now),
            "5 分钟前"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(3 * 3600), now),
            "3 小时前"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(4 * 86_400), now),
            "4 天前"
        );
    }

    #[gpui::test]
    fn source_mode_fills_full_height_even_for_short_document(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "短文档", "#").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        workspace.update(window, |ws, cx| ws.set_editor_mode(EditorMode::Source, cx));
        window.run_until_parked();
        let editor = window
            .debug_bounds("markdown-source-editor")
            .expect("source editor container must render");
        assert!(
            editor.size.height > px(500.),
            "source editor must fill pane height even for a 1-line file, got {:?}",
            editor.size.height
        );
    }

    #[gpui::test]
    fn split_mode_drop_and_sidebar_resize_persist(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let external_dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "SplitDoc", "# 初始\n").unwrap();
        let dropped_md = external_dir.path().join("Dropped.md");
        let dropped_txt = external_dir.path().join("Ignore.txt");
        fs::write(&dropped_md, "# 拖入文件\n").unwrap();
        fs::write(&dropped_txt, "ignored").unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        // Split mode renders both source editor and live preview and updates preview on source changes.
        workspace.update(window, |ws, cx| {
            ws.set_editor_mode(EditorMode::Split, cx);
            let doc_id = ws.active.unwrap();
            ws.changed(doc_id, "# 实时标题\n\n新段落".into(), cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-source-editor").is_some());
        assert!(window.debug_bounds("markdown-split-preview").is_some());
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            let preview = doc.split_preview.as_ref().unwrap();
            assert_eq!(preview.read(cx).markdown(), "# 实时标题\n\n新段落");
        });

        // Drag-and-drop opens markdown externally and rejects non-markdown files cleanly.
        assert!(window.debug_bounds("markdown-sidebar-resize").is_some());
        workspace.update(window, |ws, cx| {
            ws.open_dropped_paths(std::slice::from_ref(&dropped_txt), cx);
            assert!(ws.notice.contains("拖入"));
            ws.open_dropped_paths(&[dropped_txt.clone(), dropped_md.clone()], cx);
            ws.sidebar_width = SIDEBAR_MIN_WIDTH;
            cx.notify();
        });
        window.run_until_parked();
        let sidebar_bounds = window.debug_bounds("markdown-sidebar-root").unwrap();
        let filter_bounds = window.debug_bounds("markdown-sidebar-filter").unwrap();
        assert!(
            filter_bounds.right() <= sidebar_bounds.right(),
            "filter segmented control ({filter_bounds:?}) must stay inside sidebar ({sidebar_bounds:?}) at min width"
        );
        workspace.update(window, |ws, cx| {
            ws.sidebar_width = 120.;
            ws.persist_session(cx);
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, dropped_md);
        });

        let (reopened, window2) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window2.run_until_parked();
        reopened.read_with(window2, |ws, _| {
            assert_eq!(ws.sidebar_width, SIDEBAR_MIN_WIDTH);
        });
    }

    #[gpui::test]
    fn topbar_document_tabs_switch_create_and_close_files(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "文档一", "# 第一篇").unwrap();
        let second = storage::create(dir.path(), "文档二", "# 第二篇").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(1280.), px(800.)));
        workspace.update(window, |ws, cx| {
            ws.open_path(first.clone(), cx);
            ws.open_path(second.clone(), cx);
        });
        window.run_until_parked();

        assert!(window.debug_bounds("markdown-topbar-tabs").is_some());
        let tab0 = window.debug_bounds("markdown-topbar-tab:0").unwrap();
        let _tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();

        // Click first tab to switch active document
        window.simulate_click(tab0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, first);
        });

        // Close first tab via its close button
        let close0 = window.debug_bounds("markdown-topbar-tab-close:0").unwrap();
        window.simulate_click(close0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, second);
            assert_eq!(ws.active, Some(ws.documents[0].id));
        });

        // Create a new tab via the topbar '+' button
        let new_tab = window.debug_bounds("markdown-topbar-new-tab").unwrap();
        window.simulate_click(new_tab.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 2);
            assert_eq!(ws.active, Some(ws.documents[1].id));
        });
    }

    #[gpui::test]
    fn legacy_session_does_not_open_all_files_and_tab_context_menu_closes_sides_and_others(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let a = storage::create(dir.path(), "A", "# A").unwrap();
        let b = storage::create(dir.path(), "B", "# B").unwrap();
        let c = storage::create(dir.path(), "C", "# C").unwrap();
        let d = storage::create(dir.path(), "D", "# D").unwrap();

        // Simulate a legacy session.json that had accumulated all files under `tabs`
        let legacy = serde_json::json!({
            "recent": [
                a.to_string_lossy(),
                b.to_string_lossy(),
                c.to_string_lossy(),
                d.to_string_lossy(),
            ],
            "tabs": [
                a.to_string_lossy(),
                b.to_string_lossy(),
                c.to_string_lossy(),
                d.to_string_lossy(),
            ],
            "active": b.to_string_lossy(),
        });
        fs::write(dir.path().join("session.json"), legacy.to_string()).unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(1280.), px(800.)));
        window.run_until_parked();

        // Legacy `tabs` are not bulk-opened; only the single active document opens initially.
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, b);
        });

        // Manually open A, C, D (giving order B, A, C, D)
        workspace.update(window, |ws, cx| {
            ws.open_path(a.clone(), cx);
            ws.open_path(c.clone(), cx);
            ws.open_path(d.clone(), cx);
        });
        window.run_until_parked();

        // Right-click tab 1 (A) -> Close Left (closes B)
        let tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();
        window.simulate_mouse_down(
            tab1.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_left = window.debug_bounds("tab-menu-close-left").unwrap();
        window.simulate_click(close_left.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let paths: Vec<_> = ws.documents.iter().map(|doc| doc.path.clone()).collect();
            assert_eq!(paths, vec![a.clone(), c.clone(), d.clone()]);
        });

        // Right-click tab 1 (C) -> Close Right (closes D)
        let tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();
        window.simulate_mouse_down(
            tab1.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_right = window.debug_bounds("tab-menu-close-right").unwrap();
        window.simulate_click(close_right.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let paths: Vec<_> = ws.documents.iter().map(|doc| doc.path.clone()).collect();
            assert_eq!(paths, vec![a.clone(), c.clone()]);
        });

        // Right-click tab 0 (A) -> Close Others (keeps only A and activates it)
        let tab0 = window.debug_bounds("markdown-topbar-tab:0").unwrap();
        window.simulate_mouse_down(
            tab0.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_others = window.debug_bounds("tab-menu-close-others").unwrap();
        window.simulate_click(close_others.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, a);
            assert_eq!(ws.active, Some(ws.documents[0].id));
        });
    }

    #[gpui::test]
    fn topbar_tabs_overflow_arrows_wheel_and_dropdown_work(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut docs = Vec::new();
        for i in 1..=8 {
            docs.push(storage::create(dir.path(), &format!("长标题文档编号 {i}"), "# 内容").unwrap());
        }
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(960.), px(720.)));
        workspace.update(window, |ws, cx| {
            for path in &docs {
                ws.open_path(path.clone(), cx);
            }
            // Reset scroll to left edge to test right arrow & wheel scrolling deterministically
            ws.tabs_scroll_anim = None;
            ws.pending_reveal_tab.set(None);
            ws.tabs_scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        });
        window.run_until_parked();
        window.run_until_parked();

        workspace.read_with(window, |ws, _| {
            assert!(
                ws.tabs_scroll.max_offset().x > px(10.),
                "8 long tabs in 960px window should overflow horizontally"
            );
        });
        assert!(window.debug_bounds("markdown-topbar-tabs-prev").is_none());
        assert!(window.debug_bounds("markdown-topbar-tabs-next").is_some());
        assert!(window.debug_bounds("markdown-topbar-tabs-overflow").is_some());

        // Vertical wheel over tab strip translates to horizontal scroll
        let strip = window.debug_bounds("markdown-topbar-tabs").unwrap();
        window.simulate_event(gpui::ScrollWheelEvent {
            position: strip.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
            ..Default::default()
        });
        window.run_until_parked();
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert!(ws.tabs_scroll.offset().x < px(0.));
        });
        assert!(window.debug_bounds("markdown-topbar-tabs-prev").is_some());

        // Overflow dropdown lists all tabs and switches to tab 0 on click
        let overflow = window.debug_bounds("markdown-topbar-tabs-overflow").unwrap();
        window.simulate_mouse_down(
            overflow.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-tabs-overflow-menu").is_some());
        let item0 = window.debug_bounds("tabs-overflow-item:0").unwrap();
        window.simulate_click(item0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, docs[0]);
            assert!(ws.tabs_overflow_menu.is_none());
        });
    }

    #[gpui::test]
    fn split_mode_sync_scroll_follows_and_toggles(cx: &mut gpui::TestAppContext) {
        let root = std::env::temp_dir().join(format!(
            "glint-mdeditor-split-sync-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let mut long_md = String::from("# 同步滚动测试\n\n");
        for i in 1..=60 {
            long_md.push_str(&format!(
                "## 第 {i} 节\n\n这是第 {i} 节的正文内容，用于制造足够的纵向滚动高度以验证分屏同步滚动。\n\n"
            ));
        }
        let doc_path = root.join("sync.md");
        fs::write(&doc_path, &long_md).unwrap();

        let (workspace, window) = cx.add_window_view(|_, cx| MarkdownWorkspace::new(root.clone(), cx));
        window.simulate_resize(gpui::size(px(1200.), px(640.)));
        workspace.update(window, |ws, cx| {
            ws.open_path(doc_path.clone(), cx);
            ws.set_editor_mode(EditorMode::Split, cx);
        });
        window.run_until_parked();
        window.run_until_parked();

        let (source, preview) = workspace.read_with(window, |ws, _| {
            assert!(ws.split_sync_scroll, "split sync scroll should be enabled by default");
            let doc = ws.documents.iter().find(|d| Some(d.id) == ws.active).unwrap();
            (doc.source.clone(), doc.split_preview.clone().unwrap())
        });

        // Source -> Preview sync
        source.update(window, |s, cx| s.set_scroll_ratio_y(0.5, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_ratio = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_ratio - 0.5).abs() < 0.08,
            "preview should follow source scroll to ~0.5, got {preview_ratio}"
        );

        // Preview -> Source sync
        preview.update(window, |p, cx| p.set_scroll_ratio_y(0.85, cx));
        window.run_until_parked();
        window.run_until_parked();
        let source_ratio = source.read_with(window, |s, _| s.scroll_ratio_y());
        assert!(
            (source_ratio - 0.85).abs() < 0.08,
            "source should follow preview scroll to ~0.85, got {source_ratio}"
        );

        // Disable sync scroll: scrolling source should no longer move preview
        workspace.update(window, |ws, cx| ws.set_split_sync_scroll(false, cx));
        window.run_until_parked();
        source.update(window, |s, cx| s.set_scroll_ratio_y(0.1, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_after_disable = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_after_disable - 0.85).abs() < 0.08,
            "preview should stay near 0.85 when sync scroll is disabled, got {preview_after_disable}"
        );

        // Re-enable sync scroll: preview immediately aligns with source
        workspace.update(window, |ws, cx| ws.set_split_sync_scroll(true, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_after_reenable = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_after_reenable - 0.1).abs() < 0.08,
            "preview should align to source (~0.1) on re-enable, got {preview_after_reenable}"
        );

        let _ = fs::remove_dir_all(&root);
    }
