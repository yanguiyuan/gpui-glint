use super::*;
use gpui::AppContext;
use serde_json::json;
use std::sync::Arc;

#[test]
fn state_store_migrates_legacy_api_db_once() {
    let dir = tempfile::tempdir().unwrap();
    let legacy_path = dir.path().join("workspace.sqlite3");
    let new_path = dir.path().join("plugins.sqlite3");

    {
        let conn = rusqlite::Connection::open(&legacy_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE disabled_plugins (family TEXT PRIMARY KEY NOT NULL);
             CREATE TABLE agent_plugin_approvals (fingerprint TEXT PRIMARY KEY NOT NULL);
             CREATE TABLE plugin_settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
             CREATE TABLE plugin_sessions (plugin_id TEXT NOT NULL, cache_key TEXT NOT NULL, value_json TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (plugin_id, cache_key));
             INSERT INTO disabled_plugins(family) VALUES('org.demo.disabled');
             INSERT INTO agent_plugin_approvals(fingerprint) VALUES('fp-abc');
             INSERT INTO plugin_settings(key, value) VALUES('k1', 'v1');
             INSERT INTO plugin_sessions(plugin_id, cache_key, value_json, updated_at) VALUES('org.demo', 'tok', '\"secret\"', 42);",
        )
        .unwrap();
    }

    let store =
        PluginStateStore::open_with_legacy_migration(&new_path, Some(&legacy_path)).unwrap();
    assert!(store.disabled_plugins().unwrap().contains("org.demo.disabled"));
    assert!(store.approved_agent_plugins().unwrap().contains("fp-abc"));
    assert_eq!(store.plugin_settings().unwrap().get("k1").map(String::as_str), Some("v1"));
    assert_eq!(
        store.plugin_sessions().unwrap()["org.demo"]["tok"],
        json!("secret")
    );

    // Re-enabling in the new DB must not be undone by re-opening (migration is one-shot).
    store.set_plugin_enabled("org.demo.disabled", true).unwrap();
    drop(store);
    let reopened =
        PluginStateStore::open_with_legacy_migration(&new_path, Some(&legacy_path)).unwrap();
    assert!(reopened.disabled_plugins().unwrap().is_empty());
}

#[test]
fn managed_app_manifest_is_declarative() {
    let mut plugin = Plugin::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/managed-deno"),
    )
    .unwrap();
    validate_universal_manifest(&plugin.manifest).unwrap();
    plugin.manifest.contributions[0].data = Some(json!({"tool":"deno"}));
    validate_universal_manifest(&plugin.manifest).unwrap();
    for data in [
        json!({"tool": "deno", "winget": "--id.bad"}),
        json!({"tool": "deno", "winget": "DenoLand.Deno --force"}),
        json!({"tool": "deno", "command": "echo bad"}),
        json!({"tool": "--help"}),
        json!({"tool": "npm:anything"}),
        json!({"tool": "node@20"}),
        json!({"tool": "../bin"}),
    ] {
        plugin.manifest.contributions[0].data = Some(data);
        assert!(validate_universal_manifest(&plugin.manifest).is_err());
    }
}

#[gpui::test]
fn agent_tool_approval_is_pinned_and_revocable(cx: &mut gpui::TestAppContext) {
    let plugin = Plugin::from_source(
        r#"{
            "id": "org.test.agent", "name": "Example", "version": "1.0.0",
            "api_version": 1, "entry": "main.js", "hooks": ["agent.echo"],
            "contributions": [{
                "kind": "agent.tool", "id": "echo", "title": "Echo", "hook": "agent.echo",
                "data": {"description": "Echo the argument", "inputSchema": {"type": "object"}}
            }]
        }"#,
        "glint.on('agent.echo', args => ({ echo: args.text }));",
    )
    .unwrap();
    let fingerprint = Approval::for_plugin(&plugin).fingerprint;
    let host = cx.new(|_| {
        let store = PluginStateStore::memory().unwrap();
        PluginHost::with_store(store, vec![], Arc::new(validate_universal_manifest)).unwrap()
    });
    host.update(cx, |host, cx| {
        *host.catalog_mut() = vec![plugin.clone()];
        assert!(host.agent_plugin_tool_catalog().is_empty());
        host.set_agent_tool_approval(fingerprint.clone(), true, cx)
            .unwrap();

        let tools = host.agent_plugin_tool_catalog();
        let name = tools[0]["name"].as_str().unwrap();
        assert!(
            host.prepare_agent_plugin_tool(name, json!({"text": "hello"}))
                .is_ok()
        );
        assert!(
            host.prepare_agent_plugin_tool(name, json!(["hello"]))
                .is_err()
        );
        let job = worker::Job {
            plugin: plugin.clone(),
            action_id: "echo".into(),
            request: json!({"text": "hello"}),
            variables: Default::default(),
        };
        assert_eq!(
            worker::run_agent_tool_job(&job).unwrap().unwrap(),
            json!({"echo": "hello"})
        );

        host.catalog_mut()[0].source.push_str("\n// changed");
        assert!(host.agent_plugin_tool_catalog().is_empty());
        assert!(host.prepare_agent_plugin_tool(name, json!({})).is_err());
        host.catalog_mut()[0] = plugin;
        host.set_agent_tool_approval(fingerprint, false, cx).unwrap();
        assert!(host.agent_plugin_tool_catalog().is_empty());
    });
}

#[gpui::test]
fn plugin_sync_fingerprint_tracks_mutations_and_restores(cx: &mut gpui::TestAppContext) {
    let plugin = Plugin::from_source(
        r#"{
            "id": "org.test.disabled", "name": "Disabled", "version": "1.0.0",
            "api_version": 1, "entry": "main.js", "hooks": [],
            "contributions": [{
                "kind": "plugin.setting", "id": "key", "title": "Key",
                "data": {"default": "d"}
            }]
        }"#,
        "",
    )
    .unwrap();
    let host = cx.new(|_| {
        let store = PluginStateStore::memory().unwrap();
        PluginHost::with_store(store, vec![], Arc::new(validate_universal_manifest)).unwrap()
    });
    host.update(cx, |host, cx| {
        *host.catalog_mut() = vec![plugin.clone()];
        let initial = host.plugin_sync_fingerprint();
        assert_eq!(initial, host.plugin_sync_fingerprint());

        host.set_plugin_enabled(&plugin.identity(), false, cx)
            .unwrap();
        assert_ne!(initial, host.plugin_sync_fingerprint());
        host.set_plugin_enabled(&plugin.identity(), true, cx)
            .unwrap();
        assert_eq!(initial, host.plugin_sync_fingerprint());

        host.set_agent_tool_approval("fp-123".into(), true, cx)
            .unwrap();
        assert_ne!(initial, host.plugin_sync_fingerprint());
        host.set_agent_tool_approval("fp-123".into(), false, cx)
            .unwrap();
        assert_eq!(initial, host.plugin_sync_fingerprint());

        host.set_plugin_setting("org.test::key", "value", cx)
            .unwrap();
        assert_ne!(initial, host.plugin_sync_fingerprint());
        host.set_plugin_setting("org.test::key", "", cx).unwrap();
        assert_eq!(initial, host.plugin_sync_fingerprint());
    });
}

#[gpui::test]
fn source_form_is_modal_keeps_drafts_and_validates_before_network(
    cx: &mut gpui::TestAppContext,
) {
    let (view, window) = cx.add_window_view(|_, cx| {
        let host = cx.new(|_| {
            let store = PluginStateStore::memory().unwrap();
            PluginHost::with_store(store, vec![], Arc::new(validate_universal_manifest)).unwrap()
        });
        let mut workspace = PluginWorkspace::new(
            host,
            gpui_glint::theme::ThemePreset::default(),
            PluginWorkspaceExtensions::default(),
            cx,
        );
        workspace.set_manager_tab(1, cx);
        workspace
    });
    assert!(window.debug_bounds("registry-source-dialog").is_none());
    let open = window.debug_bounds("open-registry-dialog").unwrap();
    window.simulate_click(open.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("registry-source-dialog").is_some());
    view.update(window, |view, cx| {
        view.registry
            .url
            .update(cx, |entry, cx| entry.set_value("draft-url", cx));
    });
    let submit = window.debug_bounds("submit-registry-dialog").unwrap();
    window.simulate_click(submit.center(), gpui::Modifiers::default());
    view.update(window, |view, _| {
        assert!(view.registry.task.is_none());
        assert!(
            view.registry
                .message
                .as_ref()
                .unwrap()
                .starts_with("插件源操作失败")
        );
        assert!(view.registry.show_dialog);
    });
    let cancel = window.debug_bounds("cancel-registry-dialog").unwrap();
    window.simulate_click(cancel.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("registry-source-dialog").is_none());
    window.simulate_click(open.center(), gpui::Modifiers::default());
    view.update(window, |view, cx| {
        assert_eq!(view.registry.url.read(cx).value(), "draft-url")
    });
    window.simulate_keystrokes("tab");
    window.simulate_keystrokes("x");
    view.update(window, |view, cx| {
        assert!(view.registry.url.read(cx).value().contains('x'))
    });
    window.simulate_keystrokes("escape");
    assert!(window.debug_bounds("registry-source-dialog").is_none());
}
