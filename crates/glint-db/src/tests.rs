    use super::*;
    use tempfile::TempDir;

    #[test]
    fn adaptive_column_layout_expands_content_heavy_columns() {
        let result = QueryResult {
            columns: vec!["resource_id".into(), "text".into()],
            rows: vec![vec![
                "4188".into(),
                "<p>九月份初的北辰区已经能感受到明显的秋意，这是一段较长的富文本内容</p>".into(),
            ]],
            total_rows: Some(1),
            affected_rows: None,
            elapsed_ms: 1,
            message: None,
        };
        let layout = DbWorkspace::compute_column_layout(&result);
        assert_eq!(layout.len(), 2);
        assert!(layout[0].0 < 160.);
        assert!(!layout[0].1);
        assert!(layout[1].0 >= 300.);
        assert!(layout[1].1);
    }

    #[gpui::test]
    async fn db_workspace_edits_a_cell_and_executes_query(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("sample.sqlite");
        let storage_path = dir.path().join("connections.json");

        let cfg = ConnectionConfig::sqlite("sample", db_path.to_string_lossy().as_ref());
        driver::execute_query(
            &cfg,
            None,
            "CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT)",
        )
        .unwrap();
        driver::execute_query(
            &cfg,
            None,
            "INSERT INTO items (id, label) VALUES (1, 'alpha')",
        )
        .unwrap();
        storage::save(
            &storage_path,
            &storage::SavedWorkspace {
                links: Vec::new(),
                connections: vec![cfg.clone()],
                active_connection: Some(cfg.id),
                sidebar_width: None,
            },
        )
        .unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(storage_path, None, cx));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            let ready = workspace.read_with(window, |ws, _| {
                ws.tables.iter().any(|t| t.name == "items")
                    && ws.browse_result.as_ref().is_some_and(|r| r.rows.len() == 1)
            });
            if ready {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out loading sqlite table"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // The grid shares the panel edges with its header, with no inset card.
        let grid = window.debug_bounds("data-table").unwrap();
        let header_row = window.debug_bounds("table-header").unwrap();
        let divider = window.debug_bounds("db-sidebar-resize").unwrap();
        assert_eq!(grid.left(), divider.right());
        assert_eq!(header_row.origin, grid.origin);

        let header = window.debug_bounds("table-header-cell-1").unwrap();
        let cell_position = gpui::point(header.center().x, header.bottom() + px(8.));
        window.simulate_mouse_down(cell_position, MouseButton::Right, Default::default());
        let edit = window.debug_bounds("db-ctx-edit-cell").unwrap();
        window.simulate_click(edit.center(), Default::default());
        workspace.update(window, |ws, cx| {
            let editor = ws.cell_editor.as_ref().expect("cell editor opened");
            assert_eq!(editor.input.read(cx).content(), "alpha");
            editor
                .input
                .update(cx, |input, cx| input.set_content("beta", cx));
        });
        let save = window.debug_bounds("db-save-cell").unwrap();
        window.simulate_click(save.center(), Default::default());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            let saved = workspace.read_with(window, |ws, _| {
                ws.cell_editor.is_none()
                    && ws
                        .browse_result
                        .as_ref()
                        .is_some_and(|r| r.rows[0][1] == "beta")
            });
            if saved {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out saving cell"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        workspace.update(window, |ws, cx| {
            assert_eq!(ws.structure_columns.len(), 2);
            ws.tab = WorkspaceTab::Query;
            ws.sql_editor
                .update(cx, |ed, cx| ed.set_content("SELECT label FROM items", cx));
            ws.run_sql_query(cx);
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            let done = workspace.read_with(window, |ws, _| {
                ws.query_result.as_ref().is_some_and(|r| {
                    r.rows
                        .first()
                        .and_then(|row| row.first())
                        .map(String::as_str)
                        == Some("beta")
                })
            });
            if done {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out running sql query"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        workspace.update(window, |ws, cx| {
            ws.query_search
                .update(cx, |e, cx| e.set_value("unmatched", cx));
        });
        window.run_until_parked();
        workspace.update(window, |ws, cx| {
            assert_eq!(
                ws.query_table
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .matching_row_count(),
                0
            );
            assert_eq!(ws.query_result.as_ref().unwrap().rows.len(), 1);
            ws.tab = WorkspaceTab::Browse;
            ws.row_search.update(cx, |e, cx| e.set_value("alpha", cx));
            cx.notify();
        });
        window.run_until_parked();
        let trigger = window.debug_bounds("db-field-select").unwrap().center();
        window.simulate_click(trigger, Default::default());
        // Click the first column below the search box and the all-fields option.
        window.simulate_click(
            gpui::point(trigger.x, trigger.y + px(108.)),
            Default::default(),
        );
        workspace.update(window, |ws, cx| {
            assert_eq!(ws.draft_filter(cx).column.as_deref(), Some("id"))
        });
        for (keys, expected) in [
            ("down enter", Some("label")),
            ("up up enter", None),
            ("down enter", Some("id")),
        ] {
            window.simulate_click(trigger, Default::default());
            window.simulate_keystrokes(keys);
            workspace.update(window, |ws, cx| {
                assert_eq!(ws.draft_filter(cx).column.as_deref(), expected)
            });
        }
        workspace.update(window, |ws, cx| {
            ws.row_search.update(cx, |e, cx| e.set_value("beta", cx))
        });
        window.update(|win, cx| {
            workspace
                .read(cx)
                .row_search
                .focus_handle(cx)
                .focus(win, cx)
        });
        for (key, expected) in [("enter", 0), ("escape", 1)] {
            window.simulate_keystrokes(key);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                window.run_until_parked();
                if workspace.read_with(window, |ws, _| !ws.loading) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            workspace.read_with(window, |ws, _| {
                assert_eq!(
                    ws.browse_result.as_ref().unwrap().total_rows,
                    Some(expected)
                )
            });
        }
    }

    #[gpui::test]
    async fn topbar_connection_select_switches_connections_and_sidebar_shows_tables(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = TempDir::new().unwrap();
        let db_a = dir.path().join("first.sqlite");
        let db_b = dir.path().join("second.sqlite");
        let storage_path = dir.path().join("connections.json");

        let cfg_a = ConnectionConfig::sqlite("first", db_a.to_string_lossy().as_ref());
        let cfg_b = ConnectionConfig::sqlite("second", db_b.to_string_lossy().as_ref());
        driver::execute_query(&cfg_a, None, "CREATE TABLE alpha_tbl (id INTEGER PRIMARY KEY)")
            .unwrap();
        driver::execute_query(&cfg_b, None, "CREATE TABLE beta_tbl (id INTEGER PRIMARY KEY)")
            .unwrap();
        storage::save(
            &storage_path,
            &storage::SavedWorkspace {
                links: Vec::new(),
                connections: vec![cfg_a.clone(), cfg_b.clone()],
                active_connection: Some(cfg_a.id),
                sidebar_width: None,
            },
        )
        .unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(storage_path, None, cx));

        let wait_for_table = |target: &str, window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                window.run_until_parked();
                if workspace.read_with(window, |ws, _| {
                    !ws.loading && ws.tables.iter().any(|t| t.name == target)
                }) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for table {target}"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };

        wait_for_table("alpha_tbl", window);
        assert!(window.debug_bounds("db-connection-select").is_some());
        assert!(window.debug_bounds("db-connection-menu").is_some());
        assert!(window.debug_bounds("db-refresh-tables").is_some());

        let menu_btn = window.debug_bounds("db-connection-menu").unwrap();
        window.simulate_click(menu_btn.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("db-edit-connection").is_some());
        assert!(window.debug_bounds("db-delete-connection").is_some());
        window.simulate_click(gpui::point(px(10.), px(10.)), Default::default());
        window.run_until_parked();

        workspace.update(window, |ws, cx| {
            ws.connection_select.update(cx, |_, cx| {
                cx.emit(SelectEvent::Changed(SharedString::from(
                    cfg_b.id.to_string(),
                )));
            });
        });

        wait_for_table("beta_tbl", window);
        workspace.read_with(window, |ws, cx| {
            assert_eq!(ws.active_connection, Some(cfg_b.id));
            assert_eq!(
                ws.connection_select
                    .read(cx)
                    .value()
                    .map(|v| v.as_ref()),
                Some(cfg_b.id.to_string().as_str())
            );
        });

        // Deleting requires confirmation: cancel preserves the connection, confirm deletes it.
        let menu_btn = window.debug_bounds("db-connection-menu").unwrap();
        window.simulate_click(menu_btn.center(), Default::default());
        window.run_until_parked();
        let delete_btn = window.debug_bounds("db-delete-connection").unwrap();
        window.simulate_click(delete_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.pending_delete, Some(cfg_b.id));
            assert_eq!(ws.connections.len(), 2);
        });
        let cancel_btn = window.debug_bounds("db-delete-cancel").unwrap();
        window.simulate_click(cancel_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.pending_delete, None);
            assert_eq!(ws.connections.len(), 2);
        });

        let menu_btn = window.debug_bounds("db-connection-menu").unwrap();
        window.simulate_click(menu_btn.center(), Default::default());
        window.run_until_parked();
        let delete_btn = window.debug_bounds("db-delete-connection").unwrap();
        window.simulate_click(delete_btn.center(), Default::default());
        window.run_until_parked();
        let confirm_btn = window.debug_bounds("db-delete-confirm").unwrap();
        window.simulate_click(confirm_btn.center(), Default::default());
        wait_for_table("alpha_tbl", window);
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.pending_delete, None);
            assert_eq!(ws.connections.len(), 1);
            assert_eq!(ws.active_connection, Some(cfg_a.id));
        });
    }

    #[test]
    fn format_result_csv_escapes_quotes_commas_and_newlines() {
        let result = QueryResult {
            columns: vec!["id".into(), "note".into()],
            rows: vec![
                vec!["1".into(), "plain".into()],
                vec!["2".into(), "a, \"quoted\"\nline".into()],
            ],
            total_rows: Some(2),
            affected_rows: None,
            elapsed_ms: 1,
            message: None,
        };
        assert_eq!(
            DbWorkspace::format_result_csv(&result),
            "id,note\n1,plain\n2,\"a, \"\"quoted\"\"\nline\""
        );
    }

    #[gpui::test]
    async fn multi_tab_switches_and_closes_tables_and_sql_tabs(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("tabs.sqlite");
        let storage_path = dir.path().join("connections.json");

        let cfg = ConnectionConfig::sqlite("tabs", db_path.to_string_lossy().as_ref());
        driver::execute_query(&cfg, None, "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)")
            .unwrap();
        driver::execute_query(&cfg, None, "CREATE TABLE orders (id INTEGER PRIMARY KEY, sku TEXT)")
            .unwrap();
        driver::execute_query(&cfg, None, "INSERT INTO users (id, name) VALUES (1, 'alice')")
            .unwrap();
        driver::execute_query(&cfg, None, "INSERT INTO orders (id, sku) VALUES (10, 'sku-a')")
            .unwrap();
        storage::save(
            &storage_path,
            &storage::SavedWorkspace {
                links: Vec::new(),
                connections: vec![cfg.clone()],
                active_connection: Some(cfg.id),
                sidebar_width: None,
            },
        )
        .unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(storage_path, None, cx));

        let wait_ready = |window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                window.run_until_parked();
                if workspace.read_with(window, |ws, _| !ws.loading) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        wait_ready(window);
        let first_tab = workspace.read_with(window, |ws, _| ws.active_tab_id.unwrap());
        let first_table = workspace.read_with(window, |ws, _| ws.selected_table.clone().unwrap());
        let other_table = if first_table == "orders" {
            "users"
        } else {
            "orders"
        };

        workspace.update(window, |ws, cx| ws.select_table(other_table.into(), cx));
        wait_ready(window);
        let second_tab = workspace.read_with(window, |ws, _| {
            assert_eq!(ws.open_tabs.len(), 2);
            ws.active_tab_id.unwrap()
        });

        workspace.update(window, |ws, cx| {
            ws.open_new_sql_tab(cx);
            ws.sql_editor
                .update(cx, |ed, cx| ed.set_content("SELECT 42 AS answer;", cx));
        });
        let sql_tab = workspace.read_with(window, |ws, _| {
            assert_eq!(ws.open_tabs.len(), 3);
            assert_eq!(ws.tab, WorkspaceTab::Query);
            ws.active_tab_id.unwrap()
        });

        workspace.update(window, |ws, cx| ws.switch_to_tab(first_tab, cx));
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.selected_table.as_deref(), Some(first_table.as_str()));
            assert_eq!(ws.tab, WorkspaceTab::Browse);
            assert!(ws.browse_result.is_some());
        });

        workspace.update(window, |ws, cx| ws.switch_to_tab(sql_tab, cx));
        workspace.read_with(window, |ws, cx| {
            assert_eq!(ws.tab, WorkspaceTab::Query);
            assert_eq!(ws.sql_editor.read(cx).content(), "SELECT 42 AS answer;");
        });

        workspace.update(window, |ws, cx| ws.close_tab(sql_tab, cx));
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.open_tabs.len(), 2);
            assert_ne!(ws.active_tab_id, Some(sql_tab));
            assert!(ws.active_tab_id == Some(second_tab) || ws.active_tab_id == Some(first_tab));
        });
    }

    #[gpui::test]
    async fn empty_tabs_state_fills_panel_below_tab_strip(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("empty.sqlite");
        let storage_path = dir.path().join("connections.json");

        let cfg = ConnectionConfig::sqlite("empty", db_path.to_string_lossy().as_ref());
        // Create the SQLite file with no tables.
        let _ = driver::list_tables(&cfg, None).unwrap();
        storage::save(
            &storage_path,
            &storage::SavedWorkspace {
                links: Vec::new(),
                connections: vec![cfg.clone()],
                active_connection: Some(cfg.id),
                sidebar_width: None,
            },
        )
        .unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(storage_path, None, cx));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if workspace.read_with(window, |ws, _| !ws.loading) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        workspace.read_with(window, |ws, _| {
            assert!(ws.open_tabs.is_empty());
            assert!(ws.active_tab_id.is_none());
        });

        let empty = window.debug_bounds("db-empty-state").unwrap();
        let divider = window.debug_bounds("db-sidebar-resize").unwrap();
        assert_eq!(empty.left(), divider.right());
        assert_eq!(empty.top(), divider.top() + px(44.));
        assert_eq!(empty.bottom(), divider.bottom());
        assert_eq!(empty.size.height, divider.size.height - px(44.));
    }

    #[gpui::test]
    async fn workspace_follows_global_active_theme(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = TempDir::new().unwrap();
        let storage_path = dir.path().join("connections.json");

        let (workspace, window) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(storage_path, None, cx));

        window.update(|_, cx| {
            gpui_glint::theme::set_active_theme(cx, gpui_glint::theme::ThemePreset::DarkMidnight);
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            assert_eq!(ws.theme(cx), gpui_glint::theme::ThemePreset::DarkMidnight);
        });

        window.update(|_, cx| {
            gpui_glint::theme::set_active_theme(cx, gpui_glint::theme::ThemePreset::Moonstone);
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            assert_eq!(ws.theme(cx), gpui_glint::theme::ThemePreset::Moonstone);
        });
    }
