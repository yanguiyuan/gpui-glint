use super::*;
use tempfile::TempDir;

fn workspace(cx: &mut gpui::TestAppContext) -> (TempDir, Entity<ReqWorkspace>, Uuid, [String; 2]) {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("cache.db");
    let config = dir.path().join("config.json");
    let source = SourceConfig::local_default();
    let id = source.id;
    let ids = ["first", "second"].map(|title| {
        storage::local_create(&db, id, title, "", "task", PriorityLevel::Normal, None)
            .unwrap()
            .id
    });
    storage::save_config(
        &config,
        &storage::SavedWorkspace {
            sources: vec![source],
            active_source: Some(id),
            ..Default::default()
        },
    )
    .unwrap();
    let ws = cx.new(|cx| ReqWorkspace::new_with_paths(config, db, None, cx));
    cx.run_until_parked();
    ws.update(cx, |ws, _| assert_eq!(ws.items.len(), 2));
    (dir, ws, id, ids)
}

#[gpui::test]
fn source_and_view_switch_invalidate_pending_reads(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, source, [first, _]) = workspace(cx);
    ws.update(cx, |ws, cx| {
        ws.select_item(first, cx);
        ws.load_view(source, "done".into(), cx);
        assert!(ws.items.is_empty());
        assert!(ws.selected_item_id.is_none());
        assert!(!ws.detail_task.is_loading());
        assert!(ws.list_task.is_loading());

        let other = SourceConfig::local_default();
        let other_id = other.id;
        ws.sources.push(other);
        ws.load_source(other_id, cx);
        assert!(ws.active_view.is_empty());
        assert!(!ws.list_task.is_loading());
        assert!(ws.meta_task.is_loading());
        ws.load_source(source, cx);
        ws.load_source(other_id, cx);
    });
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        assert_ne!(ws.active_source, Some(source));
        assert!(ws.items.is_empty() && ws.detail.is_none());
        assert!(!ws.list_task.is_loading() && !ws.meta_task.is_loading());
        ws.load_source(source, cx);
        ws.sources.clear();
        ws.select_first_source(cx);
    });
    cx.run_until_parked();
    ws.update(cx, |ws, _| {
        assert_eq!(ws.active_source, None);
        assert!(ws.items.is_empty() && ws.active_view.is_empty());
        assert!(!ws.meta_task.is_loading());
    });
}

#[gpui::test]
fn selection_scopes_detail_enrichment_and_comment_drafts(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, _, [first, second]) = workspace(cx);
    ws.update(cx, |ws, cx| ws.select_item(first.clone(), cx));
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        assert_eq!(ws.detail.as_ref().unwrap().item.id, first);
        ws.comment_input
            .update(cx, |e, cx| e.set_value("draft", cx));
        let previous = ws.enrich_task.begin();
        ws.select_item(second, cx);
        assert!(ws.detail.is_none());
        assert!(ws.comment_input.read(cx).value().is_empty());
        assert!(!ws.enrich_task.finish(previous));
        ws.select_item(first.clone(), cx);
        assert_eq!(ws.comment_input.read(cx).value(), "draft");
        ws.clear_selection(cx);
    });
    cx.run_until_parked();
    ws.update(cx, |ws, _| {
        assert!(ws.detail.is_none() && ws.selected_item_id.is_none());
        assert!(!ws.detail_task.is_loading());
    });
}

#[gpui::test]
fn writes_survive_navigation_without_reopening_previous_selection(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, source, [first, second]) = workspace(cx);
    let comment = |body: &str| MutateRequest::Comment {
        item_id: first.clone(),
        body: body.into(),
    };
    ws.update(cx, |ws, cx| {
        ws.select_item(first.clone(), cx);
        ws.trigger_mutate(comment("a"), "ok", cx);
        ws.trigger_mutate(comment("b"), "ok", cx);
        ws.select_item(second.clone(), cx);
    });
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        assert_eq!(ws.selected_item_id.as_ref(), Some(&second));
        assert_eq!(ws.detail.as_ref().unwrap().item.id, second);
        ws.select_item(first.clone(), cx);
        ws.trigger_mutate(comment("c"), "ok", cx);
        ws.load_view(source, "done".into(), cx);
    });
    cx.run_until_parked();
    ws.update(cx, |ws, _| {
        assert_eq!(ws.active_view, "done");
        assert!(ws.selected_item_id.is_none());
        assert!(ws.items.is_empty());
        let detail = storage::local_detail(&ws.db_path, source, &first).unwrap();
        assert_eq!(detail.comments.len(), 3);
    });
}

#[gpui::test]
fn writes_are_applied_in_submission_order_even_on_workspace_drop(cx: &mut gpui::TestAppContext) {
    let (dir, ws, source, [first, _]) = workspace(cx);
    ws.update(cx, |ws, cx| {
        for status in ["in_progress", "todo", "done"] {
            ws.trigger_mutate(
                MutateRequest::Transition {
                    item_id: first.clone(),
                    transition_id: status.into(),
                    target_status_id: None,
                },
                "ok",
                cx,
            );
        }
        for title in ["third", "fourth"] {
            ws.trigger_mutate(
                MutateRequest::Create {
                    title: title.into(),
                    description: String::new(),
                    item_type: "task".into(),
                    priority_level: PriorityLevel::Normal,
                    parent_id: None,
                },
                "ok",
                cx,
            );
        }
    });
    drop(ws);
    cx.run_until_parked();
    let db = dir.path().join("cache.db");
    let detail = storage::local_detail(&db, source, &first).unwrap();
    assert_eq!(detail.item.status_id, "done");
    let items = storage::local_list(&db, source, "all").unwrap().items;
    assert!(items.iter().any(|i| i.title == "third" && i.key == "REQ-3"));
    assert!(
        items
            .iter()
            .any(|i| i.title == "fourth" && i.key == "REQ-4")
    );
}

#[gpui::test]
fn accepted_list_snapshots_are_cached_in_order(cx: &mut gpui::TestAppContext) {
    let (dir, ws, source, _) = workspace(cx);
    ws.update(cx, |ws, cx| {
        for total in [5, 4, 0] {
            ws.cache_list(
                source,
                model::ListResponse {
                    total: Some(total),
                    ..Default::default()
                },
                cx,
            );
        }
    });
    cx.run_until_parked();
    let cached = storage::load_cached_list(&dir.path().join("cache.db"), source, "active").unwrap();
    assert_eq!(cached.total, Some(0));
}
