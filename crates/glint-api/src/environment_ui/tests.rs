#[cfg(test)]
mod scope_tests {
    use crate::*;
    #[gpui::test]
    fn scoped_variables_edit_override_extract_and_persist_without_cross_collection_leaks(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scopes.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            for name in ["A", "B"] {
                host.workspace.collections.push(
                    RequestGroups::create_collection(name, &host.workspace.collections).unwrap(),
                );
            }
            host.current_collection = 0;
            host.add_request(cx);
            host.workspace
                .environments
                .push(crate::workspace_service::EnvironmentEntry {
                    name: "Dev".into(),
                    variables: Default::default(),
                });
            host.variables.rows.push(vec![]);
            host.add_proxy_input(cx);
            host.workspace.environments[1]
                .variables
                .save(None, "host", "https://global.test", false)
                .unwrap();
            host.workspace.environments[1]
                .variables
                .save(None, "token", "global-secret", true)
                .unwrap();
            host.scoped_environment_mut(1, Some("A"))
                .unwrap()
                .save(None, "host", "https://a.test", false)
                .unwrap();
            host.scoped_environment_mut(1, Some("A"))
                .unwrap()
                .save(None, "only_a", "A", false)
                .unwrap();
            host.reset_variable_rows(cx);
            host.page = crate::Page::Environments;
            host.variables.editing_environment = 1;
            host
        });
        host.update(window, |host, cx| {
            host.set_variable_scope(Some("B".into()), cx).unwrap();
            assert_eq!(host.current_collection, 0);
            assert_eq!(host.variables.editing_collection.as_deref(), Some("B"));
            host.set_variable_scope(Some("A".into()), cx).unwrap();
            assert_eq!(host.variables.editing_collection.as_deref(), Some("A"));
            assert_eq!(host.editor_environment(1).variables.len(), 2);
            host.variables.rows[1][0]
                .value
                .update(cx, |entry, cx| entry.set_value("https://unsaved.test", cx));
            assert_eq!(
                host.environment_values(1, Some("A")).0["host"],
                "https://a.test"
            );
            assert!(host.set_variable_scope(None, cx).is_err());
            host.save_environment_variables(cx);
            assert_eq!(
                host.environment_values(1, Some("A")).0["host"],
                "https://unsaved.test"
            );
            assert_eq!(
                host.environment_values(1, Some("B")).0["host"],
                "https://global.test"
            );
            assert!(
                !host
                    .environment_values(1, Some("B"))
                    .0
                    .contains_key("only_a")
            );
            host.set_variable_scope(None, cx).unwrap();
            // A response from A must still write A/Dev after the UI moves to B/no environment.
            host.current_collection = 1;
            host.add_request(cx);
            let draft = Draft {
                extractors: vec![Pair::new("token", "$.token", "")],
                ..Draft::default()
            };
            let response = HttpResponse {
                status: 200,
                headers: vec![],
                text: String::new(),
                bytes: 0,
                json: Some(serde_json::json!({"token":"local-secret"})),
            };
            host.apply_extractors(&draft, 1, "A", &response, cx)
                .unwrap();
            assert_eq!(
                host.environment_values(1, Some("A")).0["token"],
                "local-secret"
            );
            assert_eq!(
                host.environment_values(1, Some("B")).0["token"],
                "global-secret"
            );
            assert_eq!(
                host.workspace.environments[1].variables.values().0["token"],
                "global-secret"
            );
            let token = host.workspace.collections[0].environments["Dev"]
                .variables
                .iter()
                .find(|v| v.name == "token")
                .unwrap();
            assert!(token.secret);
            assert!(host.workspace.collections[1].environments.is_empty());
            let bad = Draft {
                extractors: vec![
                    Pair::new("token", "$.token", ""),
                    Pair::new("missing", "$.missing", ""),
                ],
                ..Draft::default()
            };
            assert!(host.apply_extractors(&bad, 1, "A", &response, cx).is_err());
            assert_eq!(
                host.environment_values(1, Some("A")).0["token"],
                "local-secret"
            );
            host.apply_extractors(&draft, 0, "A", &response, cx)
                .unwrap();
            assert!(
                host.workspace.environments[0]
                    .variables
                    .variables
                    .is_empty()
            );
            assert!(
                !host
                    .environment_values(0, Some("B"))
                    .0
                    .contains_key("token")
            );
            RequestGroups::rename_collection(
                0,
                "Renamed",
                &mut host.workspace.collections,
                &mut host.workspace.entries,
            )
            .unwrap();
            assert_eq!(host.environment_values(1, Some("Renamed")).0["only_a"], "A");
            let origin_id = host.workspace.collections[0].id.clone();
            host.workspace
                .collections
                .push(RequestGroups::create_collection("A", &host.workspace.collections).unwrap());
            host.apply_extractors_for_id(&draft, 1, &origin_id, &response, cx)
                .unwrap();
            assert!(host.workspace.collections[2].environments.is_empty());
            assert_eq!(
                host.environment_values(1, Some("Renamed")).0["token"],
                "local-secret"
            );

            host.persist(cx);
        });
        let mut store = storage::Store::open(&path).unwrap();
        let saved = store.load().unwrap();
        saved.validate().unwrap();
        assert_eq!(
            saved.collections[0].environments["Dev"].values().0["token"],
            "local-secret"
        );
        assert!(saved.collections[1].environments.is_empty());
        // Legacy collection JSON loads with an empty collection scope.
        let mut legacy = serde_json::to_value(&saved.collections[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("environments");
        legacy.as_object_mut().unwrap().remove("id");
        let legacy: RequestGroups = serde_json::from_value(legacy).unwrap();
        assert!(legacy.environments.is_empty());
    }

    #[gpui::test]
    fn parent_child_environments_inherit_complete_redact_and_persist(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("parent-child.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&path).unwrap(), cx)
        });
        host.update(window, |host, cx| {
            let call = |host: &mut Workbench, op: &str, args: serde_json::Value, cx: &mut Context<Workbench>| {
                host.mcp_call(&format!("glint_{op}"), args, cx).unwrap()
            };
            call(host, "environment_create", serde_json::json!({"name": "Base"}), cx);
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Base", "name": "base_url", "value": "https://base.example.com"}),
                cx,
            );
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Base", "name": "api_secret", "value": "top-secret", "secret": true}),
                cx,
            );
            call(
                host,
                "environment_create",
                serde_json::json!({"name": "Dev", "parent": "Base"}),
                cx,
            );
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Dev", "name": "service", "value": "im"}),
                cx,
            );
            call(host, "environment_select", serde_json::json!({"environment": "Dev"}), cx);

            let dev_idx = host.workspace.environment_index_by_name("Dev").unwrap();
            let select_options = host.environment_select_options();
            assert_eq!(select_options.len(), 2);
            assert_eq!(select_options[0].label.as_ref(), "不使用环境");
            assert_eq!(select_options[1].label.as_ref(), "Base");
            assert_eq!(select_options[1].children.len(), 1);
            assert_eq!(select_options[1].children[0].label.as_ref(), "Dev");
            assert_eq!(
                select_options[1].children[0].value.as_ref(),
                dev_idx.to_string()
            );
            let values = host.environment_values(dev_idx, None);
            assert_eq!(values.0["base_url"], "https://base.example.com");
            assert_eq!(values.0["api_secret"], "top-secret");
            assert_eq!(values.0["service"], "im");

            let completions = host.environment_completions_for(cx, None);
            assert!(
                completions
                    .iter()
                    .any(|item| item.expression == "base_url"
                        && item.description.contains("继承自 Base"))
            );

            let redacted = call(
                host,
                "environment_get",
                serde_json::json!({"environment": "Dev"}),
                cx,
            );
            assert_eq!(redacted["parent"], "Base");
            let inherited = redacted["inherited_variables"].as_array().unwrap();
            let secret_item = inherited
                .iter()
                .find(|item| item["name"] == "api_secret")
                .unwrap();
            assert_eq!(secret_item["source"], "Base");
            assert_eq!(secret_item["value"], "[REDACTED]");

            // Clearing and re-attaching parent via MCP
            call(
                host,
                "environment_parent_set",
                serde_json::json!({"environment": "Dev", "parent": null}),
                cx,
            );
            assert!(!host.environment_values(dev_idx, None).0.contains_key("base_url"));
            call(
                host,
                "environment_parent_set",
                serde_json::json!({"environment": "Dev", "parent": "Base"}),
                cx,
            );
            assert_eq!(
                host.environment_values(dev_idx, None).0["base_url"],
                "https://base.example.com"
            );
            host.persist(cx);
        });

        let mut store = storage::Store::open(&path).unwrap();
        let saved = store.load().unwrap();
        saved.validate().unwrap();
        let dev_idx = saved.environments.iter().position(|e| e == "Dev").unwrap();
        assert_eq!(saved.variables[dev_idx].parent.as_deref(), Some("Base"));
    }
}
