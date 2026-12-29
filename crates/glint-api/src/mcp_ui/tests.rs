use super::*;
fn call(
    host: &mut Workbench,
    operation: &str,
    args: Value,
    cx: &mut Context<Workbench>,
) -> Value {
    host.mcp_call(&format!("glint_{operation}"), args, cx)
        .unwrap_or_else(|e| panic!("{operation}: {e}"))
}
#[gpui::test]
fn mcp_collection_environment_scopes_preview_and_lifecycle(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let host = cx.new(|cx| {
        Workbench::with_store(
            storage::Store::open(&dir.path().join("scopes.sqlite3")).unwrap(),
            cx,
        )
    });
    host.update(cx, |host,cx| {
        for name in ["A","B"] { call(host,"collection_create",json!({"name":name}),cx); }
        call(host,"environment_create",json!({"name":"Dev"}),cx);
        call(host,"environment_select",json!({"environment":"Dev"}),cx);
        call(host,"environment_variable_set",json!({"environment":"Dev","name":"host","value":"https://global.test"}),cx);
        call(host,"environment_variable_set",json!({"environment":"Dev","collection":"A","name":"host","value":"https://a.test"}),cx);
        call(host,"environment_variable_set",json!({"environment":"Dev","collection":"A","name":"opaque","value":"private-value","secret":true}),cx);
        let hidden = call(host,"environment_get",json!({"environment":"Dev","collection":"A"}),cx);
        assert_eq!(hidden["variables"][1]["value"],"[REDACTED]");
        assert!(call(host,"environment_get",json!({"environment":"Dev","collection":"B"}),cx)["variables"].as_array().unwrap().is_empty());
        for (collection,url) in [("A","https://a.test"),("B","https://global.test")] {
            let request = call(host,"request_create",json!({"collection":collection,"name":"GET","draft":{"url":"{{host}}/api"}}),cx);
            let preview = call(host,"request_preview",json!({"request_id":request["request_id"],"include_secrets":true}),cx);
            assert!(preview["preview"].as_str().unwrap().contains(url));
        }
        call(host,"environment_rename",json!({"environment":"Dev","name":"Development"}),cx);
        assert!(host.workspace.collections[0].environments.contains_key("Development"));
        assert!(!host.workspace.collections[0].environments.contains_key("Dev"));
        call(host,"collection_rename",json!({"collection":"A","name":"Renamed"}),cx);
        assert_eq!(host.environment_values(1,Some("Renamed")).0["host"],"https://a.test");
        call(host,"environment_variable_delete",json!({"environment":"Development","collection":"Renamed","name":"host"}),cx);
        assert_eq!(host.environment_values(1,Some("Renamed")).0["host"],"https://global.test");
        call(host,"environment_delete",json!({"environment":"Development"}),cx);
        assert!(host.workspace.collections.iter().all(|c| c.environments.is_empty()));
    });
}
#[gpui::test]
fn mcp_crud_uses_live_gui_and_stable_ids_across_save_and_reopen(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    let (request_id,version_id)=host.update(cx,|host,cx|{
        call(host,"collection_create",json!({"name":"API"}),cx);
        call(host,"directory_create",json!({"collection":"API","name":"A"}),cx);
        call(host,"directory_create",json!({"collection":"API","parent":"A","name":"B"}),cx);
        call(host,"directory_defaults_set",json!({"collection":"API","sections":["endpoint"],"draft":{"url":"http://localhost/echo","method":"POST"}}),cx);
        let created=call(host,"request_create",json!({"collection":"API","path":"A","name":"Echo","draft":{"headers":[{"key":"X-Test","value":"hello"}]}}),cx);
        let id=created["request_id"].as_str().unwrap().to_owned();
        assert_eq!(host.snapshot(cx).url,"http://localhost/echo");
        assert_eq!(host.snapshot(cx).headers[0].note,"");
        call(host,"environment_create",json!({"name":"Dev"}),cx);
        call(host,"environment_variable_set",json!({"environment":"Dev","name":"api_token","value":"secret-value","secret":true}),cx);
        call(host,"environment_variable_set",json!({"environment":"Dev","name":"api_token","value":"new-secret"}),cx);
        let hidden=call(host,"environment_get",json!({"environment":"Dev"}),cx);
        assert_eq!(hidden["variables"][0]["value"],"[REDACTED]");
        assert_eq!(hidden["editor"]["variables"][0]["value"],"[REDACTED]");
        let revealed=call(host,"environment_get",json!({"environment":"Dev","include_secrets":true}),cx);
        assert_eq!(revealed["variables"][0]["value"],"new-secret");
        assert_eq!(revealed["variables"][0]["secret"],true);
        call(host,"environment_select",json!({"environment":"Dev"}),cx);
        assert_eq!(host.selected_environment(cx),1);
        call(host,"request_update",json!({"request_id":id,"draft":{"body":"{\"hello\":true}"}}),cx);
        let version=call(host,"version_save",json!({"request_id":id,"tag":"baseline"}),cx);
        let version_id=version["id"].as_str().unwrap().to_owned();
        assert_eq!(version["duplicate"],true);
        call(host,"record_tag",json!({"request_id":id,"record_id":version_id,"tag":"baseline"}),cx);
        call(host,"request_update",json!({"request_id":id,"draft":{"body":"changed"}}),cx);
        call(host,"record_restore",json!({"request_id":id,"record_id":version_id}),cx);
        assert_eq!(
            host.request_config.read(cx).body.read(cx).content(),
            "{\"hello\":true}"
        );
        let other=call(host,"request_create",json!({"collection":"API","path":"A/B","name":"Other"}),cx)["request_id"].as_str().unwrap().to_owned();
        call(host,"tree_move",json!({"source":{"request_id":id},"target":{"collection":"API","path":"A/B"},"placement":"inside"}),cx);
        call(host,"directory_rename",json!({"collection":"API","path":"A","name":"Renamed"}),cx);
        call(host,"request_delete",json!({"request_id":other}),cx);
        assert_eq!(host.workspace.len(), 1);
        let read=call(host,"request_get",json!({"request_id":id}),cx);
        assert_eq!(read["path"],"Renamed/B");
        assert_eq!(read["id"],id);
        let export=call(host,"workspace_export",json!({"include_secrets":true}),cx);
        call(host,"workspace_import",json!({"workspace":export["workspace"],"replace":true}),cx);
        assert_eq!(host.snapshot(cx).body,"{\"hello\":true}");
        (id,version_id)
    });
    let reopened = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(cx, |host, cx| {
        assert_eq!(host.workspace.entries[0].request.id, request_id);
        let record = call(
            host,
            "record_get",
            json!({"request_id":request_id,"record_id":version_id}),
            cx,
        );
        assert_eq!(record["tag"], "baseline");
        assert_eq!(
            host.workspace.environments[1].variables.variables[0].value,
            "new-secret"
        );
    });
}
#[gpui::test]
fn mcp_rejects_invalid_mutations_and_does_not_interrupt_running_work(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    host.update(cx, |host, cx| {
        call(host, "collection_create", json!({"name":"API"}), cx);
        let id = call(
            host,
            "request_create",
            json!({"collection":"API","name":"One"}),
            cx,
        )["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let second = call(
            host,
            "request_create",
            json!({"collection":"API","name":"Two"}),
            cx,
        )["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let before = encode(host.mcp_workspace(cx));
        for (tool, args) in [
            (
                "request_update",
                json!({"request_id":id,"draft":{"method":"INVALID"}}),
            ),
            ("request_create", json!({"collection":"API","name":""})),
            ("collection_delete", json!({"collection":"API"})),
            ("request_delete", json!({"request_id":"missing"})),
            ("workspace_import", json!({"workspace":{},"replace":true})),
        ] {
            assert!(host.mcp_call(&format!("glint_{tool}"), args, cx).is_err());
            assert_eq!(encode(host.mcp_workspace(cx)), before);
        }
        host.sending = Some(cx.spawn(async |_, _| std::future::pending::<()>().await));
        assert!(
            host.mcp_call("glint_request_send", json!({"request_id":id}), cx)
                .is_err()
        );
        assert!(
            host.mcp_call("glint_request_select", json!({"request_id":id}), cx)
                .is_err()
        );
        assert!(host.sending.is_some());
        call(host, "request_get", json!({"request_id":id}), cx);
        assert_eq!(
            host.workspace.entries[host.active].request.id, second,
            "reading another request must not change the active execution"
        );
        call(host, "request_cancel", json!({"request_id":second}), cx);
        assert!(host.sending.is_none());
    });
}
#[gpui::test]
fn mcp_ws_commands_cursors_plugin_grants_and_response_slices(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    host.update(cx,|host,cx|{
        call(host,"collection_create",json!({"name":"API"}),cx);
        let id=call(host,"request_create",json!({"collection":"API","name":"WS","draft":{"method":"WS","url":"ws://localhost/"}}),cx)["request_id"].as_str().unwrap().to_owned();
        let plugin=host.plugin_host.read(cx).catalog().iter().find(|p|p.manifest.id=="com.wps.kso1").unwrap().clone();
        let identity=plugin.identity();let action=plugin.manifest.contributions.first().map(|c|c.id.clone()).unwrap_or_default();
        let result=call(host,"plugin_bind",json!({"request_id":id,"identity":identity,"action_id":action}),cx);
        assert_eq!(result["bindings"][0]["enabled"],true);
        assert_eq!(result["version_created"],true);
        assert_eq!(result["version"]["source"],"mcp");
        assert!(!host.version_modified(host.active,&host.snapshot(cx)));
        assert!(host.workspace.entries[0].request.draft.plugins[0].approval.matches(host.plugin_host.read(cx).catalog().iter().find(|p|p.identity()==identity).unwrap()));
        call(host,"plugin_bind",json!({"request_id":id,"identity":identity,"action_id":action,"remove":true}),cx);
        assert!(host.workspace.entries[0].request.draft.plugins.is_empty());
        assert_eq!(host.workspace.entries[0].request.versions.len(),2);
        assert_eq!(host.current_versions[0],1);
        assert!(!host.version_modified(host.active,&host.snapshot(cx)));
        let (sender,receiver)=async_channel::bounded(16);
        host.ws.update(cx, |ws, _| { ws.commands=Some(sender);ws.connected=true;ws.active=true; });
        call(host,"websocket_send",json!({"request_id":id,"text":"hello"}),cx);
        assert!(matches!(receiver.try_recv().unwrap(),websocket::Command::Text(text) if text=="hello"));
        host.ws.update(cx, |ws, _| ws.sequence=7);host.ws_append("received".into(),cx);
        let log=call(host,"websocket_read",json!({"request_id":id,"after":7}),cx);
        assert_eq!(log["messages"][0]["sequence"],8);
        assert!(call(host,"websocket_read",json!({"request_id":id,"after":8}),cx)["messages"].as_array().unwrap().is_empty());
        call(host,"websocket_clear",json!({"request_id":id}),cx);
        assert_eq!(host.ws.read(cx).sequence,8);
        host.ws.update(cx, |ws, _| { ws.active=false;ws.connected=false;ws.commands=None; });
        host.workspace.entries[0].response=Some(HttpResponse{status:200,headers:vec![("Set-Cookie".into(),"secret-session".into())],text:"你好world".into(),bytes:11,json:None});
        let response=call(host,"response_read",json!({"request_id":id,"offset":1,"limit":4}),cx);
        assert_eq!(response["text"],"好w");assert_eq!(response["offset"],3);
        assert_eq!(response["headers"][0][1],"[REDACTED]");
    });
}

#[gpui::test]
fn mcp_autosave_versions_persist_sources_and_reuse_existing_configs(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("autosave.sqlite3");
    let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    host.update(cx, |h, cx| {
        call(h, "collection_create", json!({"name":"API"}), cx);
        h.add_request(cx);
        let id = h.workspace.entries[0].request.id.clone();
        h.workspace.entries[0].request.versions[0].tag = "人工基线".into();
        let baseline_id = h.workspace.entries[0].request.versions[0].id.clone();
        let result = call(
            h,
            "request_update",
            json!({"request_id":id,"draft":{"url":"https://example.test/mcp"}}),
            cx,
        );
        assert_eq!(result["saved"], true);
        assert_eq!(result["version_created"], true);
        assert_eq!(result["version"]["source"], "mcp");
        assert_eq!(h.workspace.entries[0].request.versions.len(), 2);
        assert!(!h.version_modified(0, &h.snapshot(cx)));
        let version_id = result["version"]["id"].clone();
        call(
            h,
            "record_tag",
            json!({"request_id":id,"record_id":version_id,"tag":"联调通过"}),
            cx,
        );
        let unchanged = call(
            h,
            "request_update",
            json!({"request_id":id,"draft":{"url":"https://example.test/mcp"}}),
            cx,
        );
        assert_eq!(unchanged["version_created"], false);
        assert_eq!(unchanged["version"]["id"], version_id);
        assert_eq!(unchanged["version"]["tag"], "联调通过");
        let inactive = call(
            h,
            "request_update",
            json!({"request_id":id,"draft":{"token":"inactive"}}),
            cx,
        );
        assert_eq!(inactive["version_created"], false);
        assert!(!h.version_modified(0, &h.snapshot(cx)));
        let restored = call(
            h,
            "request_update",
            json!({"request_id":id,"draft":{"url":""}}),
            cx,
        );
        assert_eq!(restored["version_created"], false);
        assert_eq!(restored["version"]["id"], baseline_id);
        assert_eq!(restored["version"]["source"], "manual");
        assert_eq!(restored["version"]["tag"], "人工基线");
        assert_eq!(h.current_versions[0], 1);
        assert!(!h.version_modified(0, &h.snapshot(cx)));
        assert!(h.duplicate_version.is_none());
        call(
            h,
            "request_update",
            json!({"request_id":id,"name":"renamed"}),
            cx,
        );
        assert_eq!(h.workspace.entries[0].request.versions.len(), 2);
        let stored = storage::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(
            stored.requests[0].versions[0].source,
            model::VersionSource::Mcp
        );
        assert_eq!(stored.requests[0].versions[0].tag, "联调通过");
        assert_eq!(
            stored.requests[0].versions[1].source,
            model::VersionSource::Manual
        );
        let mut legacy = encode(&stored.requests[0].versions[1]);
        legacy.as_object_mut().unwrap().remove("source");
        assert_eq!(
            serde_json::from_value::<Record>(legacy).unwrap().source,
            model::VersionSource::Manual
        );
    });
    let reopened = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(cx, |h, cx| {
        assert_eq!(h.current_versions[0], 1);
        assert!(!h.version_modified(0, &h.snapshot(cx)));
    });
}

#[gpui::test]
fn mcp_saves_inactive_requests_and_explicit_saves_do_not_change_editors(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let host = cx.new(|cx| {
        Workbench::with_store(
            storage::Store::open(&directory.path().join("inactive.sqlite3")).unwrap(),
            cx,
        )
    });
    host.update(cx, |h, cx| {
        call(h, "collection_create", json!({"name":"API"}), cx);
        let first = call(h, "request_create", json!({"collection":"API","name":"first"}), cx);
        assert_eq!(first["version"]["source"], "mcp");
        call(h, "request_create", json!({"collection":"API","name":"second"}), cx);
        h.endpoint.update(cx, |e, cx| e.set_text("https://example.test/user-unsaved", cx));
        let active_draft = h.snapshot(cx);
        let updated = call(h, "request_update", json!({"request_id":first["request_id"],"draft":{"body":"inactive draft"}}), cx);
        assert_eq!(updated["version_created"], true);
        assert_eq!(h.active, 1);
        assert_eq!(h.snapshot(cx), active_draft);
        assert_eq!(h.workspace.entries[0].request.versions[0].draft.body, "inactive draft");
        h.curl.update(cx, |d, cx| d.open("API".into(), cx));
        h.activity_panel
            .update(cx, |p, _| p.set_version_tag_edit(Some((1, "v1".into()))));
        let saved = call(h, "version_save", json!({"request_id":first["request_id"]}), cx);
        assert_eq!(saved["duplicate"], true);
        assert_eq!(saved["confirmation_required"], false);
        assert_eq!(h.active, 1);
        assert!(h.curl.read(cx).is_open());
        assert!(h.activity_panel.read(cx).has_version_tag_edit());
        assert!(h.duplicate_version.is_none());
        h.curl.update(cx, |d, cx| d.close(cx));
        h.activity_panel
            .update(cx, |p, _| p.set_version_tag_edit(None));
        let saved = call(h, "version_save", json!({"request_id":h.workspace.entries[1].request.id,"tag":"explicit save"}), cx);
        assert_eq!(saved["source"], "mcp");
        assert_eq!(saved["version_created"], true);
        assert_eq!(saved["tag"], "explicit save");
        let imported = call(h, "curl_import", json!({"collection":"API","name":"imported","curl":"curl https://example.test/import"}), cx);
        assert_eq!(imported["version"]["source"], "mcp");
        assert_eq!(h.workspace.entries[2].request.versions.len(), 1);
    });
}

#[gpui::test]
fn mcp_generated_versions_show_a_separate_source_badge(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut h = Workbench::with_store(
            storage::Store::open(&directory.path().join("badge.sqlite3")).unwrap(),
            cx,
        );
        call(&mut h, "collection_create", json!({"name":"API"}), cx);
        h.add_request(cx);
        let id = h.workspace.entries[0].request.id.clone();
        call(
            &mut h,
            "request_update",
            json!({"request_id":id,"draft":{"body":"MCP body"}}),
            cx,
        );
        let record = h.workspace.entries[0].request.versions[0].id.clone();
        call(
            &mut h,
            "record_tag",
            json!({"request_id":id,"record_id":record,"tag":"自定义标签"}),
            cx,
        );
        h.show_activity = true;
        h.activity = 0;
        h
    });
    assert!(window.debug_bounds("version-source-0").is_some());
    assert!(window.debug_bounds("version-source-1").is_none());
    host.update(window, |h, cx| {
        assert_eq!(h.workspace.entries[0].request.versions[0].tag, "自定义标签");
        assert_eq!(
            h.workspace.entries[0].request.versions[0].source,
            model::VersionSource::Mcp
        );
        assert!(!h.version_modified(0, &h.snapshot(cx)));
        h.endpoint.update(cx, |e, cx| {
            e.set_text("https://example.test/manual-edit", cx)
        });
        assert!(h.version_modified(0, &h.snapshot(cx)));
    });
}

#[gpui::test]
fn mcp_triggers_id_alias_and_directory_reorder(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        Workbench::with_store(
            storage::Store::open(&directory.path().join("reorder.sqlite3")).unwrap(),
            cx,
        )
    });
    host.update(window, |h, cx| {
        call(h, "collection_create", json!({"name":"API"}), cx);
        call(
            h,
            "directory_create",
            json!({"collection":"API","name":"Group"}),
            cx,
        );
        let auth_req = call(
            h,
            "request_create",
            json!({"collection":"API","path":"Group","name":"Token"}),
            cx,
        );
        assert_eq!(auth_req["id"], auth_req["request_id"]);
        let auth_id = auth_req["id"].as_str().unwrap().to_owned();

        let r1 = call(
            h,
            "request_create",
            json!({
                "collection":"API",
                "path":"Group",
                "name":"First",
                "draft":{
                    "method":"POST",
                    "url":"https://example.test/first",
                    "triggers":[{
                        "enabled":true,
                        "condition":{"kind":"variable_expired","variable":"access_token"},
                        "action":{"kind":"run_request","request_id":auth_id}
                    }]
                }
            }),
            cx,
        );
        assert_eq!(r1["id"], r1["request_id"]);
        let r1_id = r1["id"].as_str().unwrap().to_owned();
        let got = call(h, "request_get", json!({"request_id":r1_id}), cx);
        assert_eq!(got["draft"]["triggers"].as_array().unwrap().len(), 1);
        assert_eq!(
            got["draft"]["triggers"][0]["condition"]["variable"],
            "access_token"
        );

        let r2 = call(
            h,
            "request_create",
            json!({"collection":"API","path":"Group","name":"Second"}),
            cx,
        );
        let r2_id = r2["id"].as_str().unwrap().to_owned();

        let reordered = call(
            h,
            "directory_reorder",
            json!({
                "collection":"API",
                "path":"Group",
                "order":[{"request_id":r2_id},{"request_id":r1_id}]
            }),
            cx,
        );
        assert_eq!(reordered["reordered"], true);
        assert_eq!(reordered["count"], 3);

        let i_r2 = h.workspace.index_of_id(&r2_id).unwrap();
        let i_r1 = h.workspace.index_of_id(&r1_id).unwrap();
        let i_auth = h.workspace.index_of_id(&auth_id).unwrap();
        assert!(h.workspace.entries[i_r2].request.tree_order < h.workspace.entries[i_r1].request.tree_order);
        assert!(h.workspace.entries[i_r1].request.tree_order < h.workspace.entries[i_auth].request.tree_order);
    });
}
