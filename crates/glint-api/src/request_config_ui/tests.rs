use super::*;

fn click(window: &mut gpui::VisualTestContext, selector: String) {
    let selector = Box::leak(selector.into_boxed_str());
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
}

#[gpui::test]
fn row_delete_requires_confirmation_and_tracks_row_identity(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("test.sqlite3")).unwrap(),
            cx,
        );
        host.workspace
            .collections
            .push(RequestGroups::create_collection("API", &[]).unwrap());
        host.add_request(cx);
        host
    });
    for kind in 0..5 {
        let (first, second) = host.update(window, |host, cx| {
            let ids = host.request_config.update(cx, |cfg, cx| {
                let one = if kind == 3 {
                    cfg.extractor_input(&Pair::new("same", "$.one", ""), cx)
                } else {
                    cfg.pair(&Pair::new("same", "one", ""), None, cx)
                };
                let two = if kind == 3 {
                    cfg.extractor_input(&Pair::new("same", "$.two", ""), cx)
                } else {
                    cfg.pair(&Pair::new("same", "two", ""), None, cx)
                };
                let ids = (one.key.entity_id(), two.key.entity_id());
                *cfg.pair_rows_mut(kind) = vec![one, two];
                cfg.config = match kind {
                    1 | 2 => 2,
                    3 => 6,
                    4 => 3,
                    _ => 0,
                };
                cfg.body_format = BodyFormat::UrlEncoded;
                ids
            });
            host.sync_pair_tables(cx);
            cx.notify();
            ids
        });
        let scroll = window.debug_bounds("request-config-scroll").unwrap();
        window.simulate_event(gpui::ScrollWheelEvent {
            position: scroll.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(
                px(0.),
                px(if kind == 2 { -1000. } else { 1000. }),
            )),
            ..Default::default()
        });
        click(window, format!("pair-delete-{kind}-0"));
        host.update(window, |host, cx| {
            assert_eq!(
                host.request_config.update(cx, |cfg, _| cfg.pair_rows_mut(kind).len()),
                2
            )
        });
        click(window, format!("pair-delete-{kind}-0-cancel"));
        host.update(window, |host, cx| {
            assert!(host.request_config.read(cx).pair_delete.is_none());
            assert_eq!(
                host.request_config.update(cx, |cfg, _| cfg.pair_rows_mut(kind).len()),
                2
            );
        });
        click(window, format!("pair-delete-{kind}-0"));
        window.simulate_keystrokes("escape");
        host.update(window, |host, cx| {
            assert!(host.request_config.read(cx).pair_delete.is_none());
            assert_eq!(
                host.request_config.update(cx, |cfg, _| cfg.pair_rows_mut(kind).len()),
                2
            );
        });
        click(window, format!("pair-delete-{kind}-0"));
        window.simulate_click(gpui::point(px(100.), px(600.)), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert!(host.request_config.read(cx).pair_delete.is_none());
            assert_eq!(
                host.request_config.update(cx, |cfg, _| cfg.pair_rows_mut(kind).len()),
                2
            );
        });
        click(window, format!("pair-delete-{kind}-0"));
        // Even duplicate names and a reorder must not redirect a pending deletion.
        host.update(window, |host, cx| {
            assert_eq!(host.request_config.read(cx).pair_delete, Some((kind, first)));
            host.request_config
                .update(cx, |cfg, _| cfg.pair_rows_mut(kind).reverse());
            host.sync_pair_tables(cx);
            cx.notify();
        });
        click(window, format!("pair-delete-{kind}-1-confirm"));
        host.update(window, |host, cx| {
            assert!(host.request_config.read(cx).pair_delete.is_none());
            let (len, remaining_id) = host.request_config.update(cx, |cfg, _| {
                let rows = cfg.pair_rows_mut(kind);
                (rows.len(), rows[0].key.entity_id())
            });
            assert_eq!(len, 1);
            assert_eq!(remaining_id, second);
            host.persist(cx);
            assert!(host.workspace.storage_error.is_none());
        });
    }
}
