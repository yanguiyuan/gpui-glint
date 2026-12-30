use super::*;
use glint_plugin_host::WebSidebarPanel;

fn sidebar(
    cx: &mut gpui::TestAppContext,
) -> (tempfile::TempDir, Entity<ToolHistorySidebar>, [i64; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite");
    let mut store = Store::open(&path).unwrap();
    let ids = ["a", "b"].map(|source| {
        let mut call = mcp_history::tests::record(1000, "test_tool", true);
        call.summary.source_id = source.into();
        store.append_mcp_call(&call).unwrap()
    });
    let config = ResolvedWebSidebar {
        plugin_id: "test".into(),
        contribution_id: "history".into(),
        title: "工具历史".into(),
        panel: WebSidebarPanel::ToolHistory,
        app_ids: vec![],
        url_patterns: vec![],
        source_id: Some("a".into()),
        source_name: None,
        source_driver: None,
        group_by: WebSidebarGroupBy::Session,
        default_open: true,
        width: 360,
        poll_interval_secs: 60,
        limit: 10,
    };
    let panel = cx.new(|cx| {
        let mut panel = ToolHistorySidebar::new(config, cx);
        panel.db_path = Ok(path);
        panel
    });
    (dir, panel, ids)
}

#[gpui::test]
fn changing_source_during_load_replaces_list_and_detail(cx: &mut gpui::TestAppContext) {
    let (_dir, panel, [a, b]) = sidebar(cx);
    panel.update(cx, |p, cx| {
        p.set_active(true, cx);
        p.toggle_call(a, cx);
        let mut next = p.config.clone();
        next.source_id = Some("b".into());
        p.update_config(next, cx);
        assert!(p.refresh_task.is_loading());
        assert!(!p.record_task.is_loading());
    });
    cx.run_until_parked();
    panel.update(cx, |p, cx| {
        assert!(p.error.is_none(), "{:?}", p.error);
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].id, b);
        assert!(p.selected.is_none() && p.expanded_call_id.is_none());
        p.toggle_call(b, cx);
        p.refresh(false, cx);
        p.set_active(false, cx);
        assert!(!p.refresh_task.is_loading() && !p.record_task.is_loading());
        assert!(p.poll_task.is_none());
    });
}

#[gpui::test]
fn detail_errors_stay_local_and_missing_source_never_shows_all_calls(
    cx: &mut gpui::TestAppContext,
) {
    let (_dir, panel, [a, _]) = sidebar(cx);
    panel.update(cx, |p, cx| p.set_active(true, cx));
    cx.run_until_parked();
    panel.update(cx, |p, cx| {
        let path = std::mem::replace(&mut p.db_path, Err("offline".into()));
        p.toggle_call(a, cx);
        p.db_path = path;
    });
    cx.run_until_parked();
    panel.update(cx, |p, cx| {
        assert!(p.detail_error.is_some() && p.error.is_none());
        assert_eq!(p.rows.len(), 1);
        p.toggle_call(a, cx); // Collapse and retry.
        p.toggle_call(a, cx);
    });
    cx.run_until_parked();
    panel.update(cx, |p, cx| {
        assert!(p.detail_error.is_none());
        assert_eq!(p.selected.as_ref().unwrap().summary.id, a);
        let mut next = p.config.clone();
        next.source_id = None;
        next.source_name = Some("missing".into());
        p.update_config(next, cx);
        assert!(p.rows.is_empty() && p.selected.is_none());
    });
    cx.run_until_parked();
    panel.update(cx, |p, _| assert!(p.rows.is_empty() && p.error.is_some()));
}

#[gpui::test]
fn grouped_rows_follow_selection_and_page_replacement(cx: &mut gpui::TestAppContext) {
    let (_dir, panel, _) = sidebar(cx);
    panel.update(cx, |p, cx| {
        p.rows = ["first", "second", "first"]
            .into_iter()
            .enumerate()
            .map(|(index, session)| {
                let mut row = mcp_history::tests::record(index as i64, "tool", true).summary;
                row.id = index as i64;
                row.session_id = session.into();
                row
            })
            .collect();
        p.sync_group_select(cx);
        assert_eq!(p.visible_rows().map(|r| r.id).collect::<Vec<_>>(), [0, 2]);
        p.selected_group = Some("second".into());
        p.user_selected_group = true;
        assert_eq!(p.visible_rows().next().unwrap().id, 1);
        p.rows.truncate(1);
        p.sync_group_select(cx);
        assert_eq!(p.visible_rows().next().unwrap().id, 0);
        p.selected_group = Some(ALL_GROUPS_KEY.into());
        assert_eq!(p.visible_rows().len(), 1);
    });
}
