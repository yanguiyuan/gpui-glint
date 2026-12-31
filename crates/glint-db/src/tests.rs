use crate::driver;
use crate::model::{ConnectionConfig, WorkspaceTab};
use crate::storage;
use crate::workbench::{DbWorkbench, OpenDbTabKind};
use gpui::{Focusable, MouseButton, SharedString, px};
use gpui_glint::components::SelectEvent;
use gpui_glint::theme::ThemePreset;
use tempfile::TempDir;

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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        window.run_until_parked();
        let ready = workspace.read_with(window, |ws, cx| {
            ws.tables.iter().any(|t| t.name == "items")
                && ws
                    .active_table_tab()
                    .and_then(|t| t.read(cx).browse_result().map(|r| r.rows.len()))
                    == Some(1)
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

    let editor = workspace.read_with(window, |ws, _| {
        ws.cell_editor.clone().expect("cell editor opened")
    });
    editor.update(window, |ed, cx| {
        assert_eq!(ed.input().read(cx).content(), "alpha");
        ed.input()
            .update(cx, |input, cx| input.set_content("beta", cx));
    });
    let save = window.debug_bounds("db-save-cell").unwrap();
    window.simulate_click(save.center(), Default::default());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        window.run_until_parked();
        let saved = workspace.read_with(window, |ws, cx| {
            ws.cell_editor.is_none()
                && ws
                    .active_table_tab()
                    .and_then(|t| t.read(cx).browse_result().map(|r| r.rows[0][1].clone()))
                    .as_deref()
                    == Some("beta")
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

    let table_tab = workspace.read_with(window, |ws, cx| {
        let tab = ws.active_table_tab().unwrap();
        assert_eq!(tab.read(cx).structure_columns().len(), 2);
        tab
    });
    workspace.update(window, |ws, cx| {
        ws.open_new_sql_tab(cx);
    });
    let sql_tab = workspace.read_with(window, |ws, _| ws.active_sql_tab().unwrap());
    sql_tab.update(window, |tab, cx| {
        tab.sql_editor()
            .update(cx, |ed, cx| ed.set_content("SELECT label FROM items", cx));
        tab.run_query(cx);
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        window.run_until_parked();
        let done = sql_tab.read_with(window, |tab, _| {
            tab.query_result().is_some_and(|r| {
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

    sql_tab.update(window, |tab, cx| {
        tab.query_search()
            .update(cx, |e, cx| e.set_value("unmatched", cx));
    });
    window.run_until_parked();
    sql_tab.read_with(window, |tab, cx| {
        assert_eq!(
            tab.query_table().unwrap().read(cx).matching_row_count(),
            0
        );
        assert_eq!(tab.query_result().unwrap().rows.len(), 1);
    });

    let table_tab_id = workspace.read_with(window, |ws, _| {
        ws.open_tabs
            .iter()
            .find_map(|open| match &open.kind {
                OpenDbTabKind::Table(_) => Some(open.id),
                OpenDbTabKind::Sql(_) => None,
            })
            .unwrap()
    });
    workspace.update(window, |ws, cx| ws.switch_to_tab(table_tab_id, cx));
    table_tab.update(window, |tab, cx| {
        tab.row_search()
            .update(cx, |e, cx| e.set_value("alpha", cx));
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
    table_tab.read_with(window, |tab, cx| {
        assert_eq!(tab.draft_filter(cx).column.as_deref(), Some("id"))
    });
    for (keys, expected) in [
        ("down enter", Some("label")),
        ("up up enter", None),
        ("down enter", Some("id")),
    ] {
        window.simulate_click(trigger, Default::default());
        window.simulate_keystrokes(keys);
        table_tab.read_with(window, |tab, cx| {
            assert_eq!(tab.draft_filter(cx).column.as_deref(), expected)
        });
    }
    table_tab.update(window, |tab, cx| {
        tab.row_search()
            .update(cx, |e, cx| e.set_value("beta", cx))
    });
    window.update(|win, cx| {
        table_tab.read(cx).row_search().focus_handle(cx).focus(win, cx)
    });
    for (key, expected) in [("enter", 0), ("escape", 1)] {
        window.simulate_keystrokes(key);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if table_tab.read_with(window, |tab, _| !tab.is_loading()) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        table_tab.read_with(window, |tab, _| {
            assert_eq!(tab.browse_result().unwrap().total_rows, Some(expected))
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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    let wait_for_table = |target: &str, window: &mut gpui::VisualTestContext| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if workspace.read_with(window, |ws, cx| {
                !ws.is_any_loading(cx) && ws.tables.iter().any(|t| t.name == target)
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

    let conn_select = workspace.read_with(window, |ws, cx| {
        ws.sidebar.read(cx).connection_select().clone()
    });
    conn_select.update(window, |_, cx| {
        cx.emit(SelectEvent::Changed(SharedString::from(
            cfg_b.id.to_string(),
        )));
    });

    wait_for_table("beta_tbl", window);
    workspace.read_with(window, |ws, cx| {
        assert_eq!(ws.active_connection, Some(cfg_b.id));
        assert_eq!(
            conn_select.read(cx).value().map(|v| v.as_ref()),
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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    let wait_ready = |window: &mut gpui::VisualTestContext| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if workspace.read_with(window, |ws, cx| !ws.is_any_loading(cx)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };

    wait_ready(window);
    let first_tab = workspace.read_with(window, |ws, _| ws.active_tab_id.unwrap());
    let first_table = workspace.read_with(window, |ws, cx| {
        ws.active_table_tab()
            .unwrap()
            .read(cx)
            .table_name()
            .to_owned()
    });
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

    workspace.update(window, |ws, cx| ws.open_new_sql_tab(cx));
    let (sql_tab_id, sql_tab) = workspace.read_with(window, |ws, cx| {
        assert_eq!(ws.open_tabs.len(), 3);
        assert_eq!(ws.active_workspace_tab(cx), WorkspaceTab::Query);
        (ws.active_tab_id.unwrap(), ws.active_sql_tab().unwrap())
    });
    sql_tab.update(window, |tab, cx| {
        tab.sql_editor()
            .update(cx, |ed, cx| ed.set_content("SELECT 42 AS answer;", cx));
    });

    workspace.update(window, |ws, cx| ws.switch_to_tab(first_tab, cx));
    workspace.read_with(window, |ws, cx| {
        let active = ws.active_table_tab().unwrap();
        assert_eq!(active.read(cx).table_name(), first_table.as_str());
        assert_eq!(ws.active_workspace_tab(cx), WorkspaceTab::Browse);
        assert!(active.read(cx).browse_result().is_some());
    });

    workspace.update(window, |ws, cx| ws.switch_to_tab(sql_tab_id, cx));
    workspace.read_with(window, |ws, cx| {
        assert_eq!(ws.active_workspace_tab(cx), WorkspaceTab::Query);
        assert_eq!(
            ws.active_sql_tab()
                .unwrap()
                .read(cx)
                .sql_editor()
                .read(cx)
                .content(),
            "SELECT 42 AS answer;"
        );
    });

    workspace.update(window, |ws, cx| ws.close_tab(sql_tab_id, cx));
    workspace.read_with(window, |ws, _| {
        assert_eq!(ws.open_tabs.len(), 2);
        assert_ne!(ws.active_tab_id, Some(sql_tab_id));
        assert!(ws.active_tab_id == Some(second_tab) || ws.active_tab_id == Some(first_tab));
    });
}

#[gpui::test]
async fn multiple_sql_tabs_maintain_independent_state_and_results(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("concurrent.sqlite");
    let storage_path = dir.path().join("connections.json");

    let cfg = ConnectionConfig::sqlite("concurrent", db_path.to_string_lossy().as_ref());
    driver::execute_query(&cfg, None, "CREATE TABLE t1 (v TEXT)").unwrap();
    driver::execute_query(&cfg, None, "INSERT INTO t1 VALUES ('hello')").unwrap();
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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    let wait_idle = |window: &mut gpui::VisualTestContext| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if workspace.read_with(window, |ws, cx| !ws.is_any_loading(cx)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    wait_idle(window);

    workspace.update(window, |ws, cx| ws.open_new_sql_tab(cx));
    let (id_a, tab_a) = workspace.read_with(window, |ws, _| {
        (ws.active_tab_id.unwrap(), ws.active_sql_tab().unwrap())
    });
    workspace.update(window, |ws, cx| ws.open_new_sql_tab(cx));
    let (id_b, tab_b) = workspace.read_with(window, |ws, _| {
        (ws.active_tab_id.unwrap(), ws.active_sql_tab().unwrap())
    });

    assert_ne!(id_a, id_b);
    tab_a.update(window, |t, cx| {
        t.sql_editor()
            .update(cx, |ed, cx| ed.set_content("SELECT 111 AS n;", cx));
        t.run_query(cx);
    });
    tab_b.update(window, |t, cx| {
        t.sql_editor()
            .update(cx, |ed, cx| ed.set_content("SELECT v FROM t1;", cx));
        t.run_query(cx);
    });
    wait_idle(window);

    tab_a.read_with(window, |t, cx| {
        assert_eq!(t.sql_editor().read(cx).content(), "SELECT 111 AS n;");
        assert_eq!(t.query_result().unwrap().rows, [["111"]]);
    });
    tab_b.read_with(window, |t, cx| {
        assert_eq!(t.sql_editor().read(cx).content(), "SELECT v FROM t1;");
        assert_eq!(t.query_result().unwrap().rows, [["hello"]]);
    });
}

#[gpui::test]
fn linked_records_round_trip(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("links.sqlite");
    let path = dir.path().join("connections.json");
    let cfg = ConnectionConfig::sqlite("test", file.to_str().unwrap());
    rusqlite::Connection::open(file)
        .unwrap()
        .execute_batch(
            "
            CREATE TABLE resources(resource_id INTEGER PRIMARY KEY);
            CREATE TABLE collection_resources(resource_id INTEGER, collection_id INTEGER, PRIMARY KEY(resource_id,collection_id));
            CREATE TABLE collections(collection_id INTEGER PRIMARY KEY, title TEXT);
            INSERT INTO resources VALUES (4193),(74193);
            INSERT INTO collection_resources VALUES (4193,7),(4193,8),(74193,17);
            INSERT INTO collections VALUES (7,'seven'),(8,'eight'),(17,'seventeen');
        ",
        )
        .unwrap();
    storage::save(
        &path,
        &storage::SavedWorkspace {
            active_connection: Some(cfg.id),
            connections: vec![cfg],
            ..Default::default()
        },
    )
    .unwrap();
    let (ws, win) =
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(path.clone(), None, cx));
    let wait = |win: &mut gpui::VisualTestContext| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            win.run_until_parked();
            if ws.read_with(win, |w, cx| !w.is_any_loading(cx)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        ws.read_with(win, |w, cx| {
            let err = w.active_error(cx);
            assert!(err.is_none(), "{err:?}");
        });
    };
    let select = |win: &mut gpui::VisualTestContext, table: &str| {
        ws.update(win, |w, cx| w.select_table(table.into(), cx));
        wait(win);
    };
    let action = |win: &mut gpui::VisualTestContext, column: usize, item: &'static str| {
        let header = win
            .debug_bounds(["table-header-cell-0", "table-header-cell-1"][column])
            .unwrap();
        win.simulate_mouse_down(
            gpui::point(header.center().x, header.bottom() + px(8.)),
            MouseButton::Right,
            Default::default(),
        );
        let button = win
            .debug_bounds(item)
            .unwrap_or_else(|| panic!("missing {item}"));
        win.simulate_click(button.center(), Default::default());
        wait(win);
    };
    wait(win);
    select(win, "resources");
    action(win, 0, "db-link-start-0");
    let cancel = win.debug_bounds("db-link-cancel").unwrap();
    let grid = win.debug_bounds("data-table").unwrap();
    assert!(cancel.bottom() <= grid.top() + px(1.));
    select(win, "collection_resources");
    action(win, 0, "db-link-end-0");
    action(win, 1, "db-link-start-0");
    select(win, "collections");
    action(win, 0, "db-link-end-0");
    assert_eq!(storage::load(&path).links.len(), 2);
    select(win, "resources");
    action(win, 0, "db-jump-0");
    ws.read_with(win, |w, cx| {
        let tab = w.active_table_tab().unwrap();
        let tab = tab.read(cx);
        assert_eq!(tab.browse_result().unwrap().total_rows, Some(2));
        assert!(
            tab.browse_edits()
                .unwrap()
                .cell(0, "collection_id")
                .is_none()
        );
    });
    action(win, 1, "db-jump-0");
    ws.read_with(win, |w, cx| {
        let tab = w.active_table_tab().unwrap();
        assert_eq!(
            tab.read(cx).browse_result().unwrap().rows,
            [["7", "seven"]]
        );
    });
    win.simulate_resize(gpui::size(px(720.), px(540.)));
    win.run_until_parked();
    let back = win.debug_bounds("db-link-back").unwrap();
    let grid = win.debug_bounds("data-table").unwrap();
    assert!(back.left() >= px(0.) && back.right() <= px(720.));
    assert!(back.bottom() <= grid.top() + px(1.));
    win.simulate_click(back.center(), Default::default());
    wait(win);
    ws.read_with(win, |w, cx| {
        let tab = w.active_table_tab().unwrap();
        assert_eq!(tab.read(cx).browse_result().unwrap().total_rows, Some(2));
    });
    action(win, 0, "db-jump-0");
    ws.read_with(win, |w, cx| {
        let tab = w.active_table_tab().unwrap();
        assert_eq!(tab.read(cx).browse_result().unwrap().rows, [["4193"]]);
    });
    action(win, 0, "db-unlink-0");
    assert_eq!(storage::load(&path).links.len(), 1);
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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        window.run_until_parked();
        if workspace.read_with(window, |ws, cx| !ws.is_any_loading(cx)) {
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
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(storage_path, None, cx));

    window.update(|_, cx| {
        gpui_glint::theme::set_active_theme(cx, ThemePreset::DarkMidnight);
    });
    window.run_until_parked();
    workspace.read_with(window, |ws, cx| {
        assert_eq!(ws.theme(cx), ThemePreset::DarkMidnight);
    });

    window.update(|_, cx| {
        gpui_glint::theme::set_active_theme(cx, ThemePreset::Moonstone);
    });
    window.run_until_parked();
    workspace.read_with(window, |ws, cx| {
        assert_eq!(ws.theme(cx), ThemePreset::Moonstone);
    });
}

#[gpui::test]
fn deleting_last_connection_cancels_pending_schema_load(cx: &mut gpui::TestAppContext) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("connections.json");
    let cfg = ConnectionConfig::sqlite("sample", ":memory:");
    let id = cfg.id;
    let (workspace, window) =
        cx.add_window_view(|_, cx| DbWorkbench::new_with_storage(path, None, cx));
    workspace.update(window, |ws, cx| {
        ws.connections.push(cfg);
        ws.connect_and_load(id, cx);
        assert!(ws.is_any_loading(cx));
        ws.delete_connection(id, cx);
        assert!(!ws.is_any_loading(cx));
    });
    window.run_until_parked();
    workspace.read_with(window, |ws, cx| {
        assert!(!ws.is_any_loading(cx));
        assert!(ws.active_connection.is_none());
        assert!(ws.tables.is_empty());
        assert!(ws.error.is_none());
    });
}
