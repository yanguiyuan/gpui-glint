use super::*;

fn header_plugin() -> gpui_glint::plugins::Plugin {
    let manifest = serde_json::json!({
        "id": "com.example.header-actions",
        "name": "响应头动作",
        "version": "1.0.0",
        "api_version": 1,
        "entry": "main.js",
        "capabilities": ["response.read"],
        "hooks": ["response.header.action"],
        "contributions": [{
            "id": "open-callback",
            "kind": "response.header.action",
            "title": "在浏览器打开回跳地址",
            "hook": "response.header.action",
            "data": { "header": "location", "value": { "prefix": "https://" } }
        }]
    });
    gpui_glint::plugins::Plugin::from_source(
        &manifest.to_string(),
        "glint.on('response.header.action', (input) => ({ action: 'open-url', url: input.header.value }));",
    )
    .unwrap()
}

#[gpui::test]
fn response_header_right_click_offers_copy_rows_and_matching_plugin_actions(
    cx: &mut gpui::TestAppContext,
) {
    use crate::*;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = ApiView::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.show_activity = false;
        host
    });
    host.update(window, |host, cx| {
        host.plugin_host.update(cx, |ph, cx| {
            *ph.catalog_mut() = vec![header_plugin()];
            cx.notify();
        });
        host.response_data = Some(HttpResponse {
            status: 302,
            headers: vec![
                ("location".into(), "https://example.test/cb".into()),
                ("x-trace".into(), "trace-1".into()),
            ],
            text: String::new(),
            bytes: 0,
            json: None,
        });
        host.status = Some(302);
        host.update_response(cx);
        host.response_view
            .update(cx, |panel, cx| panel.set_tab(1, cx));
        cx.notify();
    });
    window.update(|window, _| window.refresh());

    let location = window.debug_bounds("response-header-0-0").unwrap();
    window.simulate_event(MouseDownEvent {
        position: location.center(),
        button: MouseButton::Right,
        ..Default::default()
    });
    host.update(window, |host, cx| {
        assert_eq!(
            host.response_view
                .read(cx)
                .response_header_menu
                .map(|(index, _)| index),
            Some(0)
        );
    });
    assert!(window.debug_bounds("response-header-context-menu").is_some());
    assert!(window.debug_bounds("response-header-copy-0").is_some());
    assert!(window.debug_bounds("response-header-copy-1").is_some());
    assert!(window.debug_bounds("response-header-action-0").is_some());
    assert!(window.debug_bounds("response-header-action-1").is_none());

    // Dismiss the first menu before clicking the row it covers.
    window.simulate_click(
        gpui::point(location.left() + gpui::px(2.), location.center().y),
        gpui::Modifiers::default(),
    );
    assert!(window.debug_bounds("response-header-context-menu").is_none());

    // A header the matcher rejects keeps only the built-in rows.
    let trace = window.debug_bounds("response-header-1-0").unwrap();
    window.simulate_event(MouseDownEvent {
        position: trace.center(),
        button: MouseButton::Right,
        ..Default::default()
    });
    host.update(window, |host, cx| {
        assert_eq!(
            host.response_view
                .read(cx)
                .response_header_menu
                .map(|(index, _)| index),
            Some(1)
        );
    });
    assert!(window.debug_bounds("response-header-copy-0").is_some());
    assert!(window.debug_bounds("response-header-action-0").is_none());

    // A new response closes the menu instead of acting on stale headers.
    host.update(window, |host, cx| {
        host.update_response(cx);
        assert!(host.response_view.read(cx).response_header_menu.is_none());
    });
}
