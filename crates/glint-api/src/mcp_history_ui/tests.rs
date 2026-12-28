use super::*;
use crate::*;
use serde_json::{Value, json};
fn dispatch(
    host: &mut Workbench,
    tool: &str,
    arguments: Value,
    client: &str,
    cx: &mut Context<Workbench>,
) -> Result<Value, String> {
    let (reply, receiver) = std::sync::mpsc::channel();
    host.execute_mcp_call(
        mcp::Call {
            name: tool.into(),
            arguments,
            deadline: Instant::now() + std::time::Duration::from_secs(30),
            reply,
            metadata: mcp::CallMetadata {
                client: client.into(),
                rpc_id: "42".into(),
                started_at_ms: chrono::Utc::now().timestamp_millis(),
                started: Instant::now(),
            },
            rejection: None,
        },
        cx,
    );
    receiver.recv().unwrap()
}
#[gpui::test]
fn mcp_calls_record_success_failure_and_redact_before_persisting(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    host.update(cx, |host, cx| {
        dispatch(
            host,
            "glint_environment_create",
            json!({"name":"Dev"}),
            "Agent",
            cx,
        )
        .unwrap();
        dispatch(
            host,
            "glint_environment_variable_set",
            json!({"environment":"Dev","name":"api_key","value":"long-secret-value","secret":true}),
            "Agent",
            cx,
        )
        .unwrap();
        let revealed = dispatch(
            host,
            "glint_environment_get",
            json!({"environment":"Dev","include_secrets":true}),
            "Agent",
            cx,
        )
        .unwrap();
        assert_eq!(revealed["variables"][0]["value"], "long-secret-value");
        assert!(
            dispatch(
                host,
                "glint_request_get",
                json!({"request_id":"missing"}),
                "Agent",
                cx
            )
            .is_err()
        );
        let page = host
            .workspace
            .storage
            .mcp_call_page("", None, None, 100)
            .unwrap();
        assert_eq!(page.total, 4);
        assert!(!page.rows[0].success);
        assert_eq!(page.rows[0].client, "Agent");
        for row in page.rows {
            let record = host.workspace.storage.mcp_call_record(row.id).unwrap();
            assert!(!record.arguments.to_string().contains("long-secret-value"));
            assert!(!record.result.to_string().contains("long-secret-value"));
        }
    });
    assert_eq!(
        storage::Store::open(&path)
            .unwrap()
            .mcp_call_page("", None, None, 100)
            .unwrap()
            .total,
        4
    );
}
#[gpui::test]
fn rail_opens_grouped_history_details_and_returns_to_requests(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        for (stamp, tool, success) in [
            ("2026-10-16T12:00:00Z", "glint_request_get", true),
            ("2026-10-17T12:00:00Z", "glint_request_send", false),
        ] {
            let time = chrono::DateTime::parse_from_rfc3339(stamp)
                .unwrap()
                .timestamp_millis();
            host.workspace
                .storage
                .append_mcp_call(&mcp_history::Record {
                    summary: mcp_history::Summary {
                        id: 0,
                        started_at_ms: time,
                        client: "Agent".into(),
                        rpc_id: "1".into(),
                        tool: tool.into(),
                        duration_ms: 3,
                        success,
                        source_id: mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID.into(),
                        external_id: String::new(),
                        workspace: String::new(),
                        session_id: String::new(),
                        turn_id: String::new(),
                        arg_preview: String::new(),
                    },
                    arguments: json!({"query":"hello"}),
                    result: json!({"error":"test failure"}),
                    error: None,
                    meta: None,
                })
                .unwrap();
        }
        host
    });
    let bounds = window.debug_bounds("open-mcp-history").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("mcp-history-workspace").is_some());
    assert!(window.debug_bounds("mcp-history-day-2026-10-17").is_some());
    assert!(window.debug_bounds("mcp-history-day-2026-10-16").is_some());
    host.update(window, |host, cx| {
        assert_eq!(host.page, crate::Page::Mcp);
        let view = host.mcp_history.read(cx);
        assert_eq!(view.rows.len(), 2);
        assert!(view.detail.read(cx).content().contains("hello"));
    });
    let bounds = window.debug_bounds("mcp-history-result-tab").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert!(
            host.mcp_history
                .read(cx)
                .detail
                .read(cx)
                .content()
                .contains("test failure")
        )
    });
    host.update(window, |host, cx| {
        let search = host.mcp_history.read(cx).search.clone();
        search.update(cx, |input, cx| input.set_value("request_get", cx))
    });
    window.run_until_parked();
    host.update(window, |host, cx| {
        let view = host.mcp_history.read(cx);
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].tool, "glint_request_get");
    });
    let bounds = window.debug_bounds("mcp-history-copy-config").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    let config: Value =
        serde_json::from_str(&window.read_from_clipboard().unwrap().text().unwrap()).unwrap();
    assert_eq!(config["mcpServers"]["glint-api"]["args"][0], "--mcp");
    host.update(window, |host, cx| {
        host.open_plugin_manager(cx);
        assert!(host.page != crate::Page::Mcp);
        host.open_mcp_history(cx);
        assert_eq!(host.page, crate::Page::Mcp);
        host.mcp_call("glint_ui_set", json!({"section":"requests"}), cx)
            .unwrap();
        assert!(host.page != crate::Page::Mcp);
    });
}

#[gpui::test]
fn external_jsonl_source_syncs_and_filters_in_history_ui(cx: &mut gpui::TestAppContext) {
    use std::io::Write;
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("workspace.sqlite3");
    let log_path = directory.path().join("calls.jsonl");
    {
        let mut f = std::fs::File::create(&log_path).unwrap();
        writeln!(
            f,
            r#"{{"id":"ext-1","ts":"2026-12-14T10:00:00Z","tool":"dev_bash","client":"devspace","duration_ms":22,"success":true,"args":{{"command":"cargo check"}},"result":{{"ok":true}}}}"#
        )
        .unwrap();
    }
    let (host, window) = cx.add_window_view(|_, cx| {
        Workbench::with_store(storage::Store::open(&db_path).unwrap(), cx)
    });
    host.update(window, |host, cx| {
        host.workspace
            .storage
            .append_mcp_call(&mcp_history::tests::record(
                1_765_700_000_000,
                "glint_request_get",
                true,
            ))
            .unwrap();
        let source = host
            .workspace
            .storage
            .upsert_tool_call_source(
                None,
                "Local JSONL",
                SourceDriver::JsonlFile,
                &SourceConfig {
                    path: log_path.to_string_lossy().into_owned(),
                    poll_interval_secs: 5,
                },
                true,
            )
            .unwrap();
        host.workspace
            .storage
            .sync_tool_call_source(&source.id)
            .unwrap();
        host.reload_tool_sources(cx);
        host.open_mcp_history(cx);
        assert_eq!(host.mcp_history.read(cx).total, 2);

        // Filter only the external source.
        host.mcp_history.update(cx, |view, _| {
            view.selected_source = Some(source.id.clone());
        });
        host.reload_mcp_history(cx);
        let view = host.mcp_history.read(cx);
        assert_eq!(view.total, 1);
        assert_eq!(view.rows[0].tool, "dev_bash");
    });
}

#[gpui::test]
fn vault_mcp_tools_are_only_exposed_in_hosted_workbench_and_redact_audit(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let vault_path = directory.path().join("vault.sqlite3");
    let host = cx.new(|cx| {
        let mut store = storage::Store::open(&path).unwrap();
        let data = store.load().unwrap();
        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(vault_path, ThemePreset::Moonstone, cx)
        });
        vault.update(cx, |vault, cx| vault.lock(cx));
        Workbench::with_workspace_vault(store, data, Some(vault), cx)
    });
    host.update(cx, |host, cx| {
        assert!(dispatch(host, "glint_vault_list", json!({}), "Agent", cx).is_err());
        assert!(
            dispatch(
                host,
                "glint_vault_get",
                json!({"entry_id":"1","include_secrets":true}),
                "Agent",
                cx
            )
            .is_err()
        );

        host.host_shell = Some(std::rc::Rc::new(|_| gpui::div().into_any_element()));
        let list = dispatch(host, "glint_vault_list", json!({}), "Agent", cx).unwrap();
        assert_eq!(list["status"], "locked");
        let get = dispatch(
            host,
            "glint_vault_get",
            json!({"entry_id":"1","include_secrets":true}),
            "Agent",
            cx,
        )
        .unwrap();
        assert_eq!(get["status"], "locked");
    });

    let mut payload = json!({
        "entry": {
            "id": "1",
            "title": "Work",
            "password": "plain-password-123",
            "notes": "secret-notes-456"
        }
    });
    crate::workspace_service::redact(&mut payload);
    assert_eq!(payload["entry"]["password"], "[REDACTED]");
    assert_eq!(payload["entry"]["notes"], "[REDACTED]");
}
