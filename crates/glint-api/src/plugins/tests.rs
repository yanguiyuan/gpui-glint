#[cfg(test)]
mod tests {
    use super::super::*;
    #[test]
    fn bundled_wps2_matches_independent_vectors_for_body_and_path() {
        for (body, uri, content_type, md5, signature) in [
            (
                "",
                "/v7/test?key=a%20b&key=a%2Fb&empty=",
                "",
                "d0c59de440cbad6c366be76ad77b52cd",
                "46bea7e0e61a81b7bb781fee7e22d7efa83b2bc6",
            ),
            (
                " \r\n\t",
                "/v7/test?next=/openapi/v7/a",
                "application/json",
                "889cfb550fb79278f593cccd4be00156",
                "cb98003c1b03fcb1f7ff1d951b1ce77c07e29237",
            ),
            (
                "{\"text\":\"中文\"}\n",
                "/v7/test",
                "application/json; charset=utf-8",
                "d00fc8f8c9e44360b7f7dbdfd330a9fc",
                "c66f62d1f1e285704d2336bd0748acd1ea999cc3",
            ),
        ] {
            let mut plugin = catalog()
                .0
                .into_iter()
                .find(|p| p.manifest.id == "com.wps.wps2")
                .unwrap();
            assert!(is_bundled(&plugin));
            // Freeze only the clock; digests were computed independently with Python hashlib.
            plugin.source = format!(
                "const Date = class {{ toUTCString() {{ return 'Mon, 02 Jan 2006 15:04:05 GMT'; }} }};\n{}",
                plugin.source
            );
            let output = run_job(Job {
                plugin: plugin.clone(),
                action_id: "sign-request".into(),
                request: json!({"method":"POST","uri":uri,"body":body,"headers":{"content-type":content_type}}),
                variables: BTreeMap::from([
                    ("wps_app_id".into(), "AK123456".into()),
                    ("wps_app_key".into(), "sk098765".into()),
                ]),
            })
            .unwrap();
            let headers = &output["setHeaders"];
            assert_eq!(headers["Content-MD5"], md5);
            assert_eq!(
                headers["Authorization"],
                format!("WPS-2:AK123456:{signature}")
            );
            assert_eq!(headers["Date"], "Mon, 02 Jan 2006 15:04:05 GMT");
            assert_eq!(
                headers["Content-Type"],
                if content_type.is_empty() {
                    "application/json"
                } else {
                    content_type
                }
            );
            assert_eq!(headers.as_object().unwrap().len(), 4);
            assert!(
                run_job(Job {
                    plugin,
                    action_id: "sign-request".into(),
                    request: json!({}),
                    variables: BTreeMap::new(),
                })
                .is_err()
            );
        }
    }
    #[test]
    fn custom_environment_names_override_fallback_and_keep_worker_permissions_scoped() {
        let plugin = catalog().0.remove(0);
        let binding = crate::model::BeforeAction {
            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
            action_id: "sign-request".into(),
            environment_bindings: BTreeMap::from([
                ("wps_app_id".into(), "wps_app_id1".into()),
                ("wps_app_key".into(), "wps_app_key1".into()),
                ("ungranted_secret".into(), "other_secret".into()),
            ]),
            ..Default::default()
        };
        let mut variables = crate::environment::EnvironmentValues::new(BTreeMap::from([
            ("wps_app_id".into(), "DEFAULT".into()),
            ("wps_app_key".into(), "default-key".into()),
            ("wps_app_id1".into(), "CUSTOM".into()),
            ("wps_app_key1".into(), "custom-key".into()),
            ("other_secret".into(), "must-not-leak".into()),
        ]));
        validate_variables(&[binding.clone()], &[plugin.clone()], &variables).unwrap();
        let inputs = environment_inputs(&binding, &plugin, &variables);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs["wps_app_id"], "CUSTOM");
        assert_eq!(inputs["wps_app_key"], "custom-key");
        let output = run_job(Job {
            plugin: plugin.clone(),
            action_id: "sign-request".into(),
            request: json!({"method":"GET","uri":"/v7/test","body":"","headers":{}}),
            variables: inputs,
        })
        .unwrap();
        assert!(
            output["setHeaders"]["X-Kso-Authorization"]
                .as_str()
                .unwrap()
                .starts_with("KSO-1 CUSTOM:")
        );
        variables.0.remove("wps_app_id1");
        variables.0.remove("wps_app_key1");
        assert_eq!(
            environment_inputs(&binding, &plugin, &variables)["wps_app_id"],
            "DEFAULT"
        );
        validate_variables(&[binding.clone()], &[plugin.clone()], &variables).unwrap();
        variables.0.insert("wps_app_key1".into(), "  ".into());
        let error = validate_variables(&[binding], &[plugin], &variables).unwrap_err();
        assert!(error.contains("未填写：wps_app_key1"));
        assert!(!error.contains("default-key"));
    }
    #[test]
    fn missing_and_empty_action_variables_are_named_without_exposing_values() {
        let plugin = catalog()
            .0
            .into_iter()
            .find(|plugin| plugin.manifest.id == "com.wps.kso1")
            .unwrap();
        let mut action = crate::model::BeforeAction {
            environment_bindings: Default::default(),
            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
            action_id: "sign-request".into(),
            enabled: true,
        };
        let catalog = vec![plugin];
        let mut variables = crate::environment::EnvironmentValues::new(BTreeMap::new());
        let error = validate_variables(&[action.clone()], &catalog, &variables).unwrap_err();
        assert!(error.contains("WPS KSO-1 签名"));
        assert!(error.contains("wps_app_id") && error.contains("wps_app_key"));
        variables
            .0
            .insert("wps_app_id".into(), "private-app-id".into());
        variables.0.insert("wps_app_key".into(), "  ".into());
        let error = validate_variables(&[action.clone()], &catalog, &variables).unwrap_err();
        assert!(error.contains("未填写：wps_app_key"));
        assert!(!error.contains("private-app-id"));
        assert!(!error.contains("wps_app_id"));
        action.enabled = false;
        assert!(validate_variables(&[action.clone()], &catalog, &variables).is_ok());
        action.enabled = true;
        variables
            .0
            .insert("wps_app_key".into(), "private-key".into());
        assert!(validate_variables(&[action], &catalog, &variables).is_ok());
    }

    #[test]
    fn registered_action_dispatches_its_own_hook() {
        let mut plugin = catalog().0.remove(0);
        plugin.manifest.hooks.insert("request.second".into());
        plugin
            .manifest
            .contributions
            .push(gpui_glint::plugins::Contribution {
                id: "second".into(),
                kind: HOOK.into(),
                title: "Second".into(),
                hook: "request.second".into(),
                data: None,
            });
        plugin.source="glint.on('request.before-send',()=>({setHeaders:{first:'yes'}})); glint.on('request.second',()=>({setHeaders:{second:'yes'}}));".into();
        let mut job = Job {
            plugin,
            action_id: "second".into(),
            request: json!({}),
            variables: BTreeMap::new(),
        };
        assert_eq!(
            run_job(Job {
                plugin: job.plugin.clone(),
                action_id: job.action_id.clone(),
                request: json!({}),
                variables: BTreeMap::new()
            })
            .unwrap(),
            json!({"setHeaders":{"second":"yes"}})
        );
        job.action_id = "missing".into();
        assert!(run_job(job).is_err());
    }
    #[test]
    fn bundled_kso_matches_official_vectors_and_empty_body_rule() {
        for (method, uri, body, expected) in [
            (
                "GET",
                "/v7/test?key=value",
                "",
                "ce8df66877175e5198c8ea1362ffddf82e4941c6f25a4ca205a1ad09d0faaf03",
            ),
            (
                "POST",
                "/v7/test/body",
                "{\"key\": \"value\"}",
                "c46e6c988130818ecba2484d51ac685948fbbef6814602c7874d6bfc41dc17b3",
            ),
        ] {
            let mut plugin = catalog().0.remove(0);
            plugin.source = format!(
                "const Date = class {{ toUTCString() {{ return 'Mon, 02 Jan 2006 15:04:05 GMT'; }} }};\n{}",
                plugin.source
            );
            let job = Job {
                plugin,
                action_id: String::new(),
                request: json!({"method":method,"uri":uri,"body":body,"headers":{"content-type":"application/json"}}),
                variables: BTreeMap::from([
                    ("wps_app_id".into(), "AK123456".into()),
                    ("wps_app_key".into(), "sk098765".into()),
                ]),
            };
            let output = run_job(job).unwrap();
            assert_eq!(
                output["setHeaders"]["X-Kso-Authorization"],
                format!("KSO-1 AK123456:{expected}")
            );
        }
    }
    #[test]
    fn kso_private_openapi_strips_gateway_prefix_and_preserves_wire_request() {
        // Independent HMAC-SHA256 vectors, with UTF-8 body bytes and a fixed date.
        for (url, expected) in [
            (
                "https://example.test/v7/messages/create",
                "ddac2226ab4bd05a4eca84a39a20474dcceb7f83e93dc0d1dfc1607a16a629ca",
            ),
            (
                "https://example.test/openapi/v7/messages/create",
                "ddac2226ab4bd05a4eca84a39a20474dcceb7f83e93dc0d1dfc1607a16a629ca",
            ),
            (
                "https://example.test/path3/path4/openapi/v7/messages/create",
                "ddac2226ab4bd05a4eca84a39a20474dcceb7f83e93dc0d1dfc1607a16a629ca",
            ),
            (
                "http://example.test/custom/deployment/openapi/v7/messages/create",
                "ddac2226ab4bd05a4eca84a39a20474dcceb7f83e93dc0d1dfc1607a16a629ca",
            ),
            (
                "https://example.test/path3/path4/openapi/v7/messages/create?key=a%20b&key=a%2Fb&empty=",
                "95baba3fa1d81fa7c47222b2ebb0fd421bbcaeff13f27452fc6f4155f78bc148",
            ),
            (
                "https://example.test/path3/path4/openapix/v7/messages/create",
                "e75b98da28497ebf825e16989338c5c386ed154de025959ca198837b6843f1cf",
            ),
            (
                "https://example.test/path3/path4/openapi/custom/messages/create",
                "851de1bdc88270668c4518ad5bcbd9985df4205a954d808ef00a84c62387c9cd",
            ),
            (
                "https://example.test/v7/messages/create?next=/openapi/v7/test",
                "ce5873ca1ca1ba1cfac75b9518a8d161dfbbdc6608d29e083e3b1c5ba3baef8a",
            ),
        ] {
            let body = r#"{"type":"text","content":{"text":"测试消息"}}"#;
            let draft = crate::model::Draft {
                method: "POST".into(),
                url: url.into(),
                body: body.into(),
                ..Default::default()
            };
            let mut request = crate::http::PreparedRequest::new(
                &draft,
                &crate::environment::EnvironmentValues::new(BTreeMap::new()),
            )
            .unwrap();
            let original_payload = request.plugin_payload().unwrap();
            let mut plugin = catalog().0.remove(0);
            plugin.source = format!(
                "const Date = class {{ toUTCString() {{ return 'Mon, 02 Jan 2006 15:04:05 GMT'; }} }};\n{}",
                plugin.source
            );
            let output = run_job(Job {
                plugin: plugin.clone(),
                action_id: String::new(),
                request: original_payload.clone(),
                variables: BTreeMap::from([
                    ("wps_app_id".into(), "AK123456".into()),
                    ("wps_app_key".into(), "sk098765".into()),
                ]),
            })
            .unwrap();
            assert_eq!(
                output["setHeaders"]["X-Kso-Authorization"],
                format!("KSO-1 AK123456:{expected}"),
                "{url}"
            );
            request
                .apply_plugin_headers(&output, &plugin.manifest.capabilities)
                .unwrap();
            assert_eq!(request.url.as_str(), url);
            let signed_payload = request.plugin_payload().unwrap();
            assert_eq!(signed_payload["uri"], original_payload["uri"]);
            assert_eq!(signed_payload["body"], body);
        }
    }
    #[test]
    fn event_websocket_signs_fixed_path_without_changing_connection_url() {
        for (method, url, expected) in [
            (
                "WS",
                "wss://example.test/path3/path4/openws/v7/event/ws",
                "508022d88aeef0c7bcdabf43eb51fcdd4aecda53fb608779a3acd4848e8ca81c",
            ),
            (
                "WS",
                "ws://example.test/openws/v7/event/ws?key=a%20b",
                "508022d88aeef0c7bcdabf43eb51fcdd4aecda53fb608779a3acd4848e8ca81c",
            ),
            (
                "WS",
                "wss://example.test/v7/event/ws",
                "508022d88aeef0c7bcdabf43eb51fcdd4aecda53fb608779a3acd4848e8ca81c",
            ),
            (
                "GET",
                "https://example.test/path3/path4/openws/v7/event/ws?key=a%20b",
                "87404bd00fdd2f320d0eb8bf4a1acf9b6198a93edb6366523f3e37e1138040d4",
            ),
            (
                "WS",
                "wss://example.test/path3/path4/other/ws?key=a%20b",
                "d8af566ea1e498439748c3f8b930d3d32bb818aa06297946484624a5e33a4a98",
            ),
        ] {
            let draft = crate::model::Draft {
                method: method.into(),
                url: url.into(),
                ..Default::default()
            };
            let mut request = crate::http::PreparedRequest::new(
                &draft,
                &crate::environment::EnvironmentValues::new(BTreeMap::new()),
            )
            .unwrap();
            let mut plugin = catalog().0.remove(0);
            plugin.source = format!(
                "const Date = class {{ toUTCString() {{ return 'Mon, 02 Jan 2006 15:04:05 GMT'; }} }};\n{}",
                plugin.source
            );
            let output = run_job(Job {
                plugin: plugin.clone(),
                action_id: String::new(),
                request: request.plugin_payload().unwrap(),
                variables: BTreeMap::from([
                    ("wps_app_id".into(), "AK123456".into()),
                    ("wps_app_key".into(), "sk098765".into()),
                ]),
            })
            .unwrap();
            assert_eq!(
                output["setHeaders"]["X-Kso-Authorization"],
                format!("KSO-1 AK123456:{expected}"),
                "{url}"
            );
            request
                .apply_plugin_headers(&output, &plugin.manifest.capabilities)
                .unwrap();
            assert_eq!(request.url.as_str(), url);
        }
    }
    #[test]
    fn undeclared_variable_cannot_be_read() {
        let mut plugin = catalog().0.remove(0);
        plugin.source="glint.on('request.before-send', () => glint.host.call('environment.get', 'other_secret'));".into();
        assert!(
            run_job(Job {
                plugin,
                action_id: String::new(),
                request: json!({}),
                variables: BTreeMap::from([("other_secret".into(), "hidden".into())])
            })
            .is_err()
        );
    }
    #[test]
    fn invalid_header_patch_is_atomic_and_signature_uses_encoded_uri() {
        let draft = crate::model::Draft {
            url: "https://example.com/v7/test?key=a%20b#ignored".into(),
            body: "{\"key\": \"value\"}".into(),
            method: "POST".into(),
            ..Default::default()
        };
        let mut request = crate::http::PreparedRequest::new(
            &draft,
            &crate::environment::EnvironmentValues::new(BTreeMap::new()),
        )
        .unwrap();
        assert_eq!(
            request.plugin_payload().unwrap()["uri"],
            "/v7/test?key=a%20b"
        );
        assert_eq!(request.plugin_payload().unwrap()["body"], draft.body);
        let preview = request.preview.clone();
        let grants = BTreeSet::from(["request.header.x-ok".into()]);
        assert!(
            request
                .apply_plugin_headers(
                    &json!({"setHeaders":{"X-OK":"good","X-Forbidden":"bad"}}),
                    &grants
                )
                .is_err()
        );
        assert_eq!(request.preview, preview);
        assert!(
            request.plugin_payload().unwrap()["headers"]
                .get("x-ok")
                .is_none()
        );
    }
}

#[cfg(test)]
mod process_tests {
    use super::super::*;
    use std::path::PathBuf;
    use std::time::Duration;
    #[cfg(windows)]
    fn exit_status(code: u32) -> std::process::ExitStatus {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(code)
    }
    #[cfg(unix)]
    fn exit_status(code: u32) -> std::process::ExitStatus {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw((code as i32) << 8)
    }
    #[test]
    fn worker_protocol_preserves_safe_diagnostics_and_reports_missing_results() {
        assert_eq!(
            parse_worker_response(exit_status(0), r#"{"ok":{"value":1}}"#).unwrap(),
            json!({"value":1})
        );
        let detail = "执行插件钩子 request.before-send 失败：Plugin hook failed";
        let text = json!({"error":detail}).to_string();
        assert_eq!(
            parse_worker_response(exit_status(0), &text).unwrap_err(),
            detail
        );
        let error = parse_worker_response(exit_status(1), &text).unwrap_err();
        assert!(error.contains("0x00000001"));
        assert!(error.contains(detail));
        assert!(
            parse_worker_response(exit_status(0), "")
                .unwrap_err()
                .contains("未返回结果")
        );
        assert!(
            parse_worker_response(exit_status(0), "invalid")
                .unwrap_err()
                .contains("JSON")
        );
        assert!(
            parse_worker_response(exit_status(0), "{}")
                .unwrap_err()
                .contains("字段")
        );
        assert!(
            parse_worker_response(exit_status(2), "")
                .unwrap_err()
                .contains("0x00000002")
        );
    }
    #[test]
    #[cfg(windows)]
    fn worker_stack_overflow_has_an_actionable_diagnostic() {
        let error = parse_worker_response(exit_status(0xC00000FD), "").unwrap_err();
        assert!(error.contains("栈溢出"));
        assert!(error.contains("0xC00000FD"));
    }
    #[test]
    #[ignore = "requires cargo build -p glint-api and GLINT_API_TEST_EXECUTABLE"]
    fn native_plugin_worker_and_watchdog() {
        let executable = PathBuf::from(
            std::env::var_os("GLINT_API_TEST_EXECUTABLE").expect("built Glint API path"),
        );
        let plugin = catalog().0.remove(0);
        let mut job = Job {
            plugin,
            action_id: String::new(),
            request: json!({"method":"GET","uri":"/v7/test","body":"","headers":{"content-type":"application/json"}}),
            variables: BTreeMap::from([
                ("wps_app_id".into(), "AK123456".into()),
                ("wps_app_key".into(), "secret-fixture".into()),
            ]),
        };
        let output = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap();
        assert!(
            output["setHeaders"]["X-Kso-Authorization"]
                .as_str()
                .unwrap()
                .starts_with("KSO-1 AK123456:")
        );
        job.plugin.source =
            "glint.on('request.before-send', () => { throw new Error('secret-fixture'); });".into();
        let error = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap_err();
        assert!(!error.contains("secret-fixture"));
        assert!(
            error.contains("执行插件钩子 request.before-send"),
            "{error}"
        );
        job.plugin.source = "const invalid = ;".into();
        let error = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap_err();
        assert!(error.contains("初始化插件运行时或加载脚本"), "{error}");
        job.plugin.source =
            "glint.on('request.before-send', () => ({text:'x'.repeat(100000)}));".into();
        let error = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap_err();
        assert!(error.contains("插件输出过大"), "{error}");
        // Catastrophic native regex work is beyond VM loop guards.
        job.plugin.source = "/(a+)+b/.test('a'.repeat(32));".into();
        let started = std::time::Instant::now();
        let error = isolated_at(&job, &executable, Duration::from_millis(300)).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(error.contains("超时"));
    }
}

#[cfg(test)]
mod oauth_preset_tests {
    use super::super::*;
    fn plugin() -> Plugin {
        Plugin::from_source(
            include_str!("../../plugins/wps-oauth/glint-plugin.json"),
            "throw new Error('never-execute-preset')",
        )
        .unwrap()
    }
    #[test]
    fn oauth_preset_is_inert_validated_and_cannot_run_as_a_request_action() {
        let plugin = plugin();
        validate(&plugin).unwrap();
        let presets = oauth_presets(std::slice::from_ref(&plugin));
        assert_eq!(presets.len(), 1);
        let config = presets[0].preset.config().unwrap();
        assert_eq!(
            config.authorization_url,
            "https://openapi.wps.cn/oauth2/auth"
        );
        assert!(!config.pkce);
        assert_eq!(config.scope, "kso.user_base.read");
        assert!(config.client_id.is_empty());
        assert_ne!(config.id, presets[0].preset.config().unwrap().id);
        let error = run_job(Job {
            plugin: plugin.clone(),
            action_id: "user-authorization".into(),
            request: json!({}),
            variables: BTreeMap::new(),
        })
        .unwrap_err();
        assert_eq!(error, "前置动作不可用");
        let binding = crate::model::BeforeAction {
            environment_bindings: Default::default(),
            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
            action_id: "user-authorization".into(),
            enabled: true,
        };
        assert!(
            validate_variables(
                &[binding],
                &[plugin],
                &crate::environment::EnvironmentValues::new(BTreeMap::new())
            )
            .is_err()
        );
    }
    #[test]
    fn oauth_preset_rejects_secrets_untrusted_urls_hooks_and_permissions() {
        for (field, value) in [
            ("client_secret", json!("secret")),
            ("client_id", json!("app")),
            ("access_token", json!("secret")),
            ("token_url", json!("http://evil.test/token")),
        ] {
            let mut plugin = plugin();
            plugin.manifest.contributions[0].data.as_mut().unwrap()[field] = value;
            assert!(validate(&plugin).is_err());
            assert!(oauth_presets(&[plugin]).is_empty());
        }
        let mut bad = plugin();
        bad.manifest.hooks.insert(HOOK.into());
        bad.manifest.contributions[0].hook = HOOK.into();
        assert!(validate(&bad).is_err());
        let mut bad = plugin();
        bad.manifest
            .capabilities
            .insert("environment.read.wps_app_key".into());
        assert!(validate(&bad).is_err());
    }
    #[test]
    fn oauth_presets_follow_latest_version_and_removal_does_not_change_copied_config() {
        let old = plugin();
        let mut new = old.clone();
        new.manifest.version = "2.0.0".into();
        new.manifest.contributions[0].title = "Updated preset".into();
        new.manifest.contributions[0].data.as_mut().unwrap()["scope"] = json!("new.scope");
        let copied = oauth_presets(std::slice::from_ref(&old))[0]
            .preset
            .config()
            .unwrap();
        let presets = oauth_presets(&[old, new]);
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].title, "Updated preset");
        assert_eq!(presets[0].preset.scope, "new.scope");
        assert_eq!(copied.scope, "kso.user_base.read");
        assert!(oauth_presets(&[]).is_empty());
        assert_eq!(copied.scope, "kso.user_base.read");
    }
}

#[cfg(test)]
mod event_decode_tests {
    use super::super::*;
    pub(super) fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../plugins/wps-event-decrypt/tests/fixture.json"
        ))
        .unwrap()
    }
    fn job(event: Value) -> Job {
        let fixture = fixture();
        Job {
            plugin: catalog()
                .0
                .into_iter()
                .find(|p| p.manifest.id == "com.wps.event-decrypt")
                .unwrap(),
            action_id: "decrypt-event".into(),
            request: event,
            variables: BTreeMap::from([
                (
                    "wps_app_id".into(),
                    fixture["app_id"].as_str().unwrap().into(),
                ),
                (
                    "wps_app_key".into(),
                    fixture["app_key"].as_str().unwrap().into(),
                ),
            ]),
        }
    }
    #[test]
    fn wps_event_decrypts_independent_openssl_fixture_after_verification() {
        let fixture = fixture();
        let output = run_job(job(fixture["event"].clone())).unwrap();
        assert_eq!(output["data"]["data"], fixture["data"]);
        assert_eq!(output["data"]["signature_verified"], true);
        assert!(
            output["title"]
                .as_str()
                .unwrap()
                .contains("kso.app_chat.message.create")
        );
        assert!(event_output(output).unwrap().contains("事件解密测试"));
    }
    #[test]
    fn decoder_title_is_optional_bounded_and_separate_from_body() {
        let result =
            event_presentation(json!({"data": {"id": 7}, "title": "  hello\nworld \t"})).unwrap();
        assert_eq!(result.title.as_deref(), Some("hello world"));
        assert_eq!(result.data, r#"{"id":7}"#);
        for title in [Value::Null, json!(7), json!("  ")] {
            assert!(
                event_presentation(json!({"data": {}, "title": title}))
                    .unwrap()
                    .title
                    .is_none()
            );
        }
        assert!(
            event_presentation(json!({"data": {}}))
                .unwrap()
                .title
                .is_none()
        );
        assert_eq!(
            event_presentation(json!({"data": {}, "title": "文".repeat(300)}))
                .unwrap()
                .title
                .unwrap()
                .chars()
                .count(),
            160
        );
        assert!(event_presentation(json!({"error":"bad", "title":"ignored", "data":{}})).is_err());
    }
    #[test]
    fn wps_event_rejects_tampered_envelope_and_bad_key_without_plaintext() {
        let fixture = fixture();
        for field in ["signature", "nonce", "topic", "encrypted_data"] {
            let mut event = fixture["event"].clone();
            event[field] = "tampered".into();
            let output = run_job(job(event)).unwrap();
            assert!(output.get("data").is_none());
            assert!(event_output(output).is_err());
        }
        let mut wrong = job(fixture["event"].clone());
        wrong
            .variables
            .insert("wps_app_key".into(), "wrong-secret".into());
        let error = event_output(run_job(wrong).unwrap()).unwrap_err();
        assert!(error.contains("签名"));
        assert!(!error.contains("wrong-secret"));
    }
    #[test]
    fn signed_malformed_ciphertext_and_nonce_are_rejected_without_panics() {
        for event in fixture()["bad_cases"].as_array().unwrap() {
            let output = run_job(job(event.clone())).unwrap();
            assert!(output.get("data").is_none());
            assert!(event_output(output).unwrap_err().contains("解密失败"));
        }
    }
    #[test]
    fn decoder_requires_approval_and_named_variables_without_affecting_request_hooks() {
        let plugin = job(fixture()["event"].clone()).plugin;
        let mut binding = crate::model::BeforeAction {
            environment_bindings: Default::default(),
            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
            action_id: "decrypt-event".into(),
            enabled: true,
        };
        let variables = crate::environment::EnvironmentValues::new(BTreeMap::new());
        let error = decode_event(&binding, &[plugin.clone()], &variables, "{}").unwrap_err();
        assert!(error.contains("wps_app_"));
        binding.approval.fingerprint = "changed".into();
        assert!(
            decode_event(&binding, &[plugin.clone()], &variables, "{}")
                .unwrap_err()
                .contains("权限")
        );
        assert!(action_hook(&plugin, "decrypt-event").is_err());
    }

    fn header_action_plugin(contributions: Value, capabilities: &[&str], source: &str) -> Plugin {
        let manifest = json!({
            "id": "com.example.header-actions",
            "name": "响应头动作",
            "version": "1.0.0",
            "api_version": 1,
            "entry": "main.js",
            "capabilities": capabilities,
            "hooks": ["response.header.action"],
            "contributions": contributions
        });
        Plugin::from_source(&manifest.to_string(), source).expect("valid header action plugin")
    }

    const HEADER_HOOK: &str = "glint.on('response.header.action', (input) => \
        ({ action: 'copy', text: input.header.name + ': ' + input.header.value }));";

    #[test]
    fn response_header_menu_matches_declared_name_and_value_predicates() {
        let plugin = header_action_plugin(
            json!([
                {
                    "id": "open-callback",
                    "kind": "response.header.action",
                    "title": "在浏览器打开回跳地址",
                    "hook": "response.header.action",
                    "data": { "header": "location", "value": { "prefix": "https://" } }
                },
                {
                    "id": "copy-www-authenticate",
                    "kind": "response.header.action",
                    "title": "复制认证失败原因",
                    "hook": "response.header.action",
                    "data": { "header": "www-authenticate", "value": { "contains": "invalid_token" } }
                }
            ]),
            &["response.read"],
            HEADER_HOOK,
        );
        let no_settings = HeaderActionSettings::new();
        let entries = header_menu(
            &[plugin.clone()],
            &no_settings,
            "Location",
            "https://example.test/cb?code=1",
            Some(302),
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action_id, "open-callback");
        assert_eq!(entries[0].title, "在浏览器打开回跳地址");
        // Header names are compared case-insensitively; values must still satisfy the predicates.
        assert!(
            header_menu(
                &[plugin.clone()],
                &no_settings,
                "LOCATION",
                "/relative/cb",
                None
            )
            .is_empty()
        );
        assert_eq!(
            header_menu(
                &[plugin.clone()],
                &no_settings,
                "www-authenticate",
                "Bearer error=\"invalid_token\"",
                None,
            )
            .len(),
            1
        );
        assert!(
            header_menu(
                &[plugin],
                &no_settings,
                "x-trace",
                "https://example.test",
                None
            )
            .is_empty()
        );
    }

    #[test]
    fn header_actions_can_target_a_list_of_specific_response_headers() {
        // One contribution may cover several exact headers, so the menu stays focused on them.
        let plugin = header_action_plugin(
            json!([
                {
                    "id": "copy-redirect",
                    "kind": "response.header.action",
                    "title": "复制回跳地址",
                    "hook": "response.header.action",
                    "data": { "header": ["location", "content-location"] }
                },
                {
                    "id": "copy-trace",
                    "kind": "response.header.action",
                    "title": "复制追踪号",
                    "hook": "response.header.action",
                    "data": { "header": ["x-request-id"] }
                }
            ]),
            &["response.read"],
            HEADER_HOOK,
        );
        let settings = HeaderActionSettings::new();
        let ids = |name: &str| -> Vec<String> {
            header_menu(
                std::slice::from_ref(&plugin),
                &settings,
                name,
                "https://example.test",
                None,
            )
            .into_iter()
            .map(|entry| entry.action_id)
            .collect()
        };
        assert_eq!(ids("Location"), ["copy-redirect".to_owned()]);
        assert_eq!(ids("Content-Location"), ["copy-redirect".to_owned()]);
        assert_eq!(ids("x-request-id"), ["copy-trace".to_owned()]);
        assert!(ids("x-trace").is_empty());
        // A single name and a wildcard keep working exactly as before.
        for header in [
            json!("location"),
            json!(["location"]),
            json!("*"),
            json!(["*"]),
        ] {
            let single = header_action_plugin(
                json!([{
                    "id": "copy-any",
                    "kind": "response.header.action",
                    "title": "复制",
                    "hook": "response.header.action",
                    "data": { "header": header }
                }]),
                &["response.read"],
                HEADER_HOOK,
            );
            assert_eq!(
                header_menu(&[single], &settings, "location", "v", None).len(),
                1,
                "{header}"
            );
        }
        // Anything ambiguous is rejected up front instead of silently matching nothing.
        let mut too_many = vec![];
        for index in 0..MAX_HEADER_NAMES + 1 {
            too_many.push(format!("x-h{index}"));
        }
        for header in [
            json!([]),
            json!(["Location"]),
            json!(["location", "location"]),
            json!(["location", "not a header"]),
            json!([""]),
            json!(7),
            json!(too_many),
        ] {
            let invalid = header_action_plugin(
                json!([{
                    "id": "copy-any",
                    "kind": "response.header.action",
                    "title": "复制",
                    "hook": "response.header.action",
                    "data": { "header": header }
                }]),
                &["response.read"],
                HEADER_HOOK,
            );
            assert!(
                validate_manifest(&invalid.manifest).is_err(),
                "expected {header} to be rejected"
            );
        }
    }

    #[test]
    fn header_action_requires_the_response_capability_and_a_declared_hook() {
        let contribution = json!([{
            "id": "copy-location",
            "kind": "response.header.action",
            "title": "复制 Location",
            "hook": "response.header.action",
            "data": { "header": "location" }
        }]);
        let missing = header_action_plugin(contribution.clone(), &[], HEADER_HOOK);
        assert!(validate_manifest(&missing.manifest).is_err());
        let granted = header_action_plugin(contribution, &["response.read"], HEADER_HOOK);
        assert!(validate_manifest(&granted.manifest).is_ok());
        // A menu entry is inert data, so the click hook can never be empty.
        let unhooked = header_action_plugin(
            json!([{
                "id": "no-hook",
                "kind": "response.header.action",
                "title": "没有钩子",
                "data": { "header": "location" }
            }]),
            &["response.read"],
            HEADER_HOOK,
        );
        assert!(validate_manifest(&unhooked.manifest).is_err());
        for data in [
            json!({ "header": "Location" }),
            json!({ "header": "location", "value": {} }),
            json!({ "header": "location", "value": { "prefix": "" } }),
            json!({ "header": "location", "pattern": "^https" }),
        ] {
            let invalid = header_action_plugin(
                json!([{
                    "id": "copy-location",
                    "kind": "response.header.action",
                    "title": "复制 Location",
                    "hook": "response.header.action",
                    "data": data
                }]),
                &["response.read"],
                HEADER_HOOK,
            );
            assert!(validate_manifest(&invalid.manifest).is_err());
        }
    }

    #[test]
    fn header_action_output_accepts_only_copy_and_http_urls() {
        assert_eq!(
            header_action_output(json!({"action": "copy", "text": "value"})).unwrap(),
            HeaderAction::Copy("value".into())
        );
        assert_eq!(
            header_action_output(json!({"action": "open-url", "url": " https://a.test/x "}))
                .unwrap(),
            HeaderAction::OpenUrl("https://a.test/x".into())
        );
        assert_eq!(
            header_action_output(json!({"action": "open-url", "url": "http://a.test/x"})).unwrap(),
            HeaderAction::OpenUrl("http://a.test/x".into())
        );
        for output in [
            json!({"action": "open-url", "url": "file:///etc/passwd"}),
            json!({"action": "open-url", "url": "javascript:alert(1)"}),
            json!({"action": "open-url", "url": "https://"}),
            json!({"action": "open-url", "url": "not a url"}),
            json!({"action": "open-url"}),
            json!({"action": "copy"}),
            json!({"action": "copy", "text": ""}),
            json!({"action": "copy", "text": "x".repeat(MAX_HEADER_COPY + 1)}),
            json!({"action": "run", "text": "rm -rf /"}),
            json!({"text": "value"}),
        ] {
            assert!(header_action_output(output.clone()).is_err(), "{output}");
        }
        assert_eq!(
            header_action_output(json!({"error": "缺少参数"})),
            Err("缺少参数".into())
        );
    }

    #[test]
    fn response_header_hook_receives_the_header_and_returns_a_validated_action() {
        let plugin = header_action_plugin(
            json!([{
                "id": "open-callback",
                "kind": "response.header.action",
                "title": "在浏览器打开回跳地址",
                "hook": "response.header.action",
                "data": { "header": "location" }
            }]),
            &["response.read"],
            "glint.on('response.header.action', (input) => input.response.status === 302 \
                ? { action: 'open-url', url: input.header.value } \
                : { error: '状态码 ' + input.response.status });",
        );
        let output = run_job(Job {
            plugin: plugin.clone(),
            action_id: "open-callback".into(),
            request: json!({
                "header": {"name": "location", "value": "https://example.test/cb"},
                "response": {"status": 302}
            }),
            variables: BTreeMap::new(),
        })
        .unwrap();
        assert_eq!(
            header_action_output(output).unwrap(),
            HeaderAction::OpenUrl("https://example.test/cb".into())
        );
        let output = run_job(Job {
            plugin,
            action_id: "open-callback".into(),
            request: json!({
                "header": {"name": "location", "value": "https://example.test/cb"},
                "response": {"status": 200}
            }),
            variables: BTreeMap::new(),
        })
        .unwrap();
        assert_eq!(header_action_output(output), Err("状态码 200".into()));
    }

    fn bundled_header_plugin() -> Plugin {
        Plugin::from_source(
            include_str!("../../plugins/response-headers/glint-plugin.json"),
            include_str!("../../plugins/response-headers/main.js"),
        )
        .expect("valid bundled response header actions")
    }

    fn no_variables() -> crate::environment::EnvironmentValues {
        crate::environment::EnvironmentValues::new(BTreeMap::new())
    }

    #[test]
    fn bundled_header_actions_copy_and_open_urls_without_any_hook() {
        let plugin = bundled_header_plugin();
        validate(&plugin).unwrap();
        assert!(is_bundled(&plugin));
        assert!(plugin.manifest.hooks.is_empty());
        let identity = plugin.identity();
        assert_eq!(
            header_action_configs(&plugin)
                .iter()
                .map(|action| (
                    action.action_id.as_str(),
                    action.default_template.as_str(),
                    action.default_headers.as_str(),
                ))
                .collect::<Vec<_>>(),
            [
                ("copy-value", DEFAULT_HEADER_TEMPLATE, "*"),
                ("open-url", DEFAULT_HEADER_TEMPLATE, "*"),
            ]
        );
        let run = |action_id: &str, name: &str, value: &str, status: Option<u16>, settings| {
            run_header_action(
                std::slice::from_ref(&plugin),
                settings,
                &HeaderEntry {
                    identity: identity.clone(),
                    action_id: action_id.to_owned(),
                    title: String::new(),
                },
                name,
                value,
                status,
                &no_variables(),
            )
        };
        let settings = HeaderActionSettings::new();
        // Copy is template-expanded data only; it never starts the isolated worker.
        assert_eq!(
            run(
                "copy-value",
                "Location",
                "/callback?code=1",
                Some(302),
                &settings
            )
            .unwrap(),
            HeaderAction::Copy("/callback?code=1".into())
        );
        assert_eq!(
            run(
                "open-url",
                "Location",
                "https://example.test/cb",
                Some(302),
                &settings
            )
            .unwrap(),
            HeaderAction::OpenUrl("https://example.test/cb".into())
        );
        // A relative header value is not an address, so the row is neither offered nor executed.
        assert!(run("open-url", "Location", "/callback", Some(302), &settings).is_err());
        assert!(
            header_menu(
                &[plugin.clone()],
                &settings,
                "Location",
                "/callback",
                Some(302)
            )
            .iter()
            .all(|entry| entry.action_id == "copy-value")
        );
        // An installation template can turn any header into an address, and may use the status.
        let key = header_setting_key(&identity, "open-url");
        let mut configured = HeaderActionSettings::new();
        configured.insert(
            key.clone(),
            "https://example.test/redirect?next={{header.value}}&t=1".into(),
        );
        assert_eq!(
            run("open-url", "Location", "/cb", Some(302), &configured).unwrap(),
            HeaderAction::OpenUrl("https://example.test/redirect?next=/cb&t=1".into())
        );
        assert_eq!(
            header_menu(
                std::slice::from_ref(&plugin),
                &configured,
                "Location",
                "/cb",
                Some(302),
            )
            .iter()
            .map(|entry| entry.action_id.as_str())
            .collect::<Vec<_>>(),
            ["copy-value", "open-url"]
        );
        let mut with_status = HeaderActionSettings::new();
        with_status.insert(
            key,
            "https://example.test/s?code={{response.status}}&h={{header.name}}".into(),
        );
        assert_eq!(
            run("open-url", "X-Trace", "trace-1", Some(404), &with_status).unwrap(),
            HeaderAction::OpenUrl("https://example.test/s?code=404&h=X-Trace".into())
        );
        // The status is part of the menu decision too, so the two views cannot drift apart.
        assert!(
            header_menu(
                std::slice::from_ref(&plugin),
                &with_status,
                "X-Trace",
                "trace-1",
                Some(404),
            )
            .iter()
            .any(|entry| entry.action_id == "open-url")
        );
    }

    #[test]
    fn header_names_setting_narrows_the_menu_for_the_current_install() {
        let plugin = bundled_header_plugin();
        let identity = plugin.identity();
        let config = header_action_configs(&plugin)
            .into_iter()
            .find(|config| config.action_id == "open-url")
            .unwrap();
        // The wildcard is the plugin default; the detail page edits it per installation.
        assert_eq!(config.default_headers, "*");
        assert_eq!(
            config.headers_key,
            header_names_setting_key(&identity, "open-url")
        );
        assert_eq!(config.template_label(), "打开 URL 模板");

        fn ids(plugin: &Plugin, settings: &HeaderActionSettings, name: &str) -> Vec<String> {
            header_menu(
                std::slice::from_ref(plugin),
                settings,
                name,
                "https://example.test/cb",
                Some(302),
            )
            .into_iter()
            .map(|entry| entry.action_id)
            .collect()
        }
        let mut settings = HeaderActionSettings::new();
        settings.insert(
            config.headers_key.clone(),
            "location, content-location".into(),
        );
        assert_eq!(
            ids(&plugin, &settings, "Location"),
            ["copy-value".to_owned(), "open-url".to_owned()]
        );
        assert_eq!(
            ids(&plugin, &settings, "Content-Location"),
            ["copy-value".to_owned(), "open-url".to_owned()]
        );
        // The copy action keeps its own wildcard, so only the narrowed row disappears.
        assert_eq!(
            ids(&plugin, &settings, "content-type"),
            ["copy-value".to_owned()]
        );

        // A click re-checks the same effective list, so a menu left open cannot act elsewhere.
        let entry = HeaderEntry {
            identity: identity.clone(),
            action_id: "open-url".into(),
            title: String::new(),
        };
        let run = |name: &str, settings: &HeaderActionSettings| {
            run_header_action(
                std::slice::from_ref(&plugin),
                settings,
                &entry,
                name,
                "https://example.test/cb",
                Some(302),
                &no_variables(),
            )
        };
        assert!(run("location", &settings).is_ok());
        assert!(run("x-other", &settings).unwrap_err().contains("不匹配"));

        // An unusable list hides the row and names the reason instead of matching nothing.
        let mut broken = HeaderActionSettings::new();
        broken.insert(config.headers_key.clone(), "location/".into());
        assert!(
            ids(&plugin, &broken, "location")
                .iter()
                .all(|id| id != "open-url")
        );
        assert!(run("location", &broken).unwrap_err().contains("匹配响应头"));

        // The copy template is an installation setting too, with no address requirement.
        let mut copy = HeaderActionSettings::new();
        copy.insert(
            header_setting_key(&identity, "copy-value"),
            "{{header.name}}: {{header.value}}".into(),
        );
        let copy_entry = HeaderEntry {
            identity: identity.clone(),
            action_id: "copy-value".into(),
            title: String::new(),
        };
        assert_eq!(
            run_header_action(
                std::slice::from_ref(&plugin),
                &copy,
                &copy_entry,
                "Location",
                "/cb",
                Some(302),
                &no_variables(),
            )
            .unwrap(),
            HeaderAction::Copy("Location: /cb".into())
        );

        // The same rule applies to copy: an unusable template hides the row instead of failing later.
        let mut broken_copy = HeaderActionSettings::new();
        broken_copy.insert(
            header_setting_key(&identity, "copy-value"),
            "{{env.token}}".into(),
        );
        assert!(
            ids(&plugin, &broken_copy, "location")
                .iter()
                .all(|id| id != "copy-value")
        );

        // Typed lists are normalised, so the stored value always round-trips through the field.
        for (text, expected) in [
            ("*", "*"),
            (" Location ", "location"),
            ("location, Location", "location"),
            ("location · content-location", "location, content-location"),
            ("location，content-location", "location, content-location"),
        ] {
            assert_eq!(
                HeaderNames::parse_setting(text).unwrap().setting_text(),
                expected,
                "{text}"
            );
        }
        for text in ["", "   ", "location/", "x@y", "内容"] {
            assert!(validate_header_names_setting(text).is_err(), "{text}");
        }
        let too_many = (0..MAX_HEADER_NAMES + 1)
            .map(|index| format!("x-h{index}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(validate_header_names_setting(&too_many).is_err());
        assert!(validate_header_names_setting("location").is_ok());
        assert!(validate_header_copy_template("").is_ok());
        assert!(validate_header_copy_template("{{header.name}}: {{header.value}}").is_ok());
        assert!(validate_header_copy_template("{{env.token}}").is_err());
    }

    #[test]
    fn declarative_header_actions_reject_unusable_templates() {
        let declarative = |data: Value| {
            header_action_plugin(
                json!([{
                    "id": "action",
                    "kind": "response.header.action",
                    "title": "动作",
                    "data": data
                }]),
                &["response.read"],
                "",
            )
        };
        for data in [
            json!({ "header": "location", "action": "copy", "text": "{{env.token}}" }),
            json!({ "header": "location", "action": "copy", "text": "{{header.value" }),
            json!({ "header": "location", "action": "open-url", "url": "ftp://example.test/x" }),
            json!({ "header": "location", "action": "open-url", "text": "{{header.value}}" }),
            json!({ "header": "location", "action": "copy", "url": "https://example.test" }),
            json!({ "header": "location", "action": "run" }),
            json!({ "header": "location", "text": "{{header.value}}" }),
        ] {
            assert!(
                validate_manifest(&declarative(data.clone()).manifest).is_err(),
                "{data}"
            );
        }
        // An action and a hook are mutually exclusive; the empty script proves no worker runs.
        let both = header_action_plugin(
            json!([{
                "id": "action",
                "kind": "response.header.action",
                "title": "动作",
                "hook": "response.header.action",
                "data": { "header": "location", "action": "copy" }
            }]),
            &["response.read"],
            HEADER_HOOK,
        );
        assert!(validate_manifest(&both.manifest).is_err());
        // Empty text and empty header values are refused instead of copying nothing.
        let empty = declarative(json!({
            "header": "location", "action": "copy", "text": "{{header.value}}"
        }));
        assert!(
            run_header_action(
                &[empty],
                &HeaderActionSettings::new(),
                &HeaderEntry {
                    identity: "com.example.header-actions".into(),
                    action_id: "action".into(),
                    title: String::new(),
                },
                "location",
                "",
                None,
                &no_variables(),
            )
            .unwrap_err()
            .contains("为空")
        );
        assert!(expand_header_template("{{header.value}}", "a", "b", None).is_ok());
        assert!(expand_header_template("{{unknown}}", "a", "b", None).is_err());
        assert!(expand_header_template("{{header.value", "a", "b", None).is_err());
        assert!(validate_header_url_template("").is_ok());
        assert!(validate_header_url_template(DEFAULT_HEADER_TEMPLATE).is_ok());
        assert!(
            validate_header_url_template("https://example.test?q={{header.value}}&t=1").is_ok()
        );
        assert!(validate_header_url_template("example.test?q={{header.value}}").is_err());
        assert!(validate_header_url_template("https://example.test/{{x}}").is_err());
    }

    #[test]
    fn session_cache_and_http_request_capabilities_validate_and_roundtrip() {
        let manifest = r#"{
            "id": "com.example.session-auth",
            "name": "Session Auth",
            "version": "1.0.0",
            "api_version": 1,
            "entry": "main.js",
            "capabilities": ["request.read", "crypto", "session.cache", "http.request", "environment.read.woa_account", "request.header.cookie", "request.header.x-csrftoken"],
            "hooks": ["request.before-send"],
            "contributions": [
                {
                    "id": "auth-hook",
                    "kind": "request.before-send",
                    "title": "Auth Hook",
                    "hook": "request.before-send"
                },
                {
                    "id": "skip-tls-verification",
                    "kind": "plugin.setting",
                    "title": "Skip TLS",
                    "data": {
                        "default": "true",
                        "description": "Skip TLS check",
                        "placeholder": "true or false"
                    }
                }
            ]
        }"#;
        let source = r#"
            glint.on("request.before-send", (req) => {
                const prev = glint.host.call("session.get", "acct_1");
                if (req.authExpired || !prev) {
                    glint.host.call("session.set", "acct_1", { cookie: "sid=fresh", count: (prev ? prev.count : 0) + 1 });
                }
                const curr = glint.host.call("session.get", "acct_1");
                return {
                    setHeaders: { Cookie: curr.cookie },
                    refreshOn: { statuses: [401], bodyContains: ["not_login"] }
                };
            });
        "#;
        let plugin = Plugin::from_source(manifest, source).unwrap();
        validate(&plugin).unwrap();

        let (out1, updates1) = run_job_with_session(Job {
            plugin: plugin.clone(),
            action_id: String::new(),
            request: json!({"method": "GET", "uri": "/api", "body": "", "headers": {}}),
            variables: BTreeMap::new(),
        })
        .unwrap();
        assert_eq!(out1["setHeaders"]["Cookie"], "sid=fresh");
        assert_eq!(updates1.get("acct_1").unwrap().as_ref().unwrap()["count"], 1);

        let mut initial_cache = BTreeMap::new();
        initial_cache.insert("acct_1".to_owned(), json!({"cookie": "sid=old", "count": 1}));
        let (out2, updates2) = run_job_with_session(Job {
            plugin: plugin.clone(),
            action_id: String::new(),
            request: json!({"method": "GET", "uri": "/api", "body": "", "headers": {}, "authExpired": true}),
            variables: BTreeMap::from([(
                SESSION_IPC_KEY.to_owned(),
                serde_json::to_string(&initial_cache).unwrap(),
            )]),
        })
        .unwrap();
        assert_eq!(out2["setHeaders"]["Cookie"], "sid=fresh");
        assert_eq!(updates2.get("acct_1").unwrap().as_ref().unwrap()["count"], 2);

        let mut req = crate::http::PreparedRequest::new(
            &crate::model::Draft {
                method: "GET".into(),
                url: "https://example.test/api".into(),
                ..Default::default()
            },
            &crate::environment::EnvironmentValues::new(BTreeMap::new()),
        )
        .unwrap();
        let policy = req
            .apply_plugin_headers_with_refresh(&out2, &plugin.manifest.capabilities)
            .unwrap()
            .unwrap();
        assert!(policy.matches(401, ""));
        assert!(policy.matches(200, "{\"msg\":\"not_login\"}"));
        assert!(!policy.matches(200, "{\"ok\":true}"));
    }

    #[test]
    fn syntax_and_language_server_plugin_validates_and_resolves_plugin_dir() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(source.path().join("syntaxes")).unwrap();
        std::fs::create_dir_all(source.path().join("server")).unwrap();
        std::fs::write(source.path().join("main.js"), "// stub\n").unwrap();
        std::fs::write(
            source.path().join("syntaxes/xidl.tmLanguage.json"),
            r#"{"scopeName":"source.xidl","patterns":[{"name":"keyword.control.xidl","match":"\\bschema\\b"}]}"#,
        )
        .unwrap();
        std::fs::write(source.path().join("server/lsp.js"), "// lsp\n").unwrap();
        std::fs::write(
            source.path().join("glint-plugin.json"),
            r#"{
                "id": "com.test.xidl",
                "name": "XIDL",
                "version": "0.1.0",
                "api_version": 1,
                "entry": "main.js",
                "capabilities": [],
                "hooks": [],
                "contributions": [
                    {
                        "id": "xidl-syntax",
                        "kind": "syntax.language",
                        "title": "XIDL Syntax",
                        "data": {
                            "language": "xidl",
                            "extensions": ["xidl"],
                            "grammar": "syntaxes/xidl.tmLanguage.json"
                        }
                    },
                    {
                        "id": "xidl-lsp",
                        "kind": "language.server",
                        "title": "XIDL LSP",
                        "data": {
                            "language": "xidl",
                            "extensions": ["xidl"],
                            "command": ["node", "${plugin_dir}/server/lsp.js"]
                        }
                    }
                ]
            }"#,
        )
        .unwrap();

        let installed = install_local_plugin_into(source.path(), target.path()).unwrap();
        let installed_dir = target.path().join("com.test.xidl");
        let syntax_spec = SyntaxLanguageSpec::parse(&installed.manifest.contributions[0])
            .unwrap()
            .into_plugin_syntax_spec(Some(&installed_dir))
            .unwrap();
        let mut registry = gpui_glint::syntax::LanguageRegistry::load_dir(target.path());
        registry.register_plugin_spec(&syntax_spec).unwrap();
        assert_eq!(
            registry.language_for_path("demo.xidl").as_deref(),
            Some("xidl")
        );

        let lsp = LanguageServerSpec::parse(&installed.manifest.contributions[1])
            .unwrap()
            .resolve(Some(&installed_dir))
            .unwrap();
        assert_eq!(lsp.language, "xidl");
        assert_eq!(lsp.extensions, vec!["xidl"]);
        assert_eq!(lsp.command[0], "node");
        assert!(lsp.command[1].ends_with("lsp.js"));

        // Path traversal must be rejected.
        let mut bad = installed.manifest.contributions[1].clone();
        bad.data = Some(json!({
            "language": "xidl",
            "extensions": ["xidl"],
            "command": ["node", "${plugin_dir}/../escape.js"]
        }));
        assert!(LanguageServerSpec::parse(&bad).is_err());
    }
}

#[cfg(test)]
mod event_process_tests {
    use super::super::*;
    use std::path::PathBuf;
    use std::time::Duration;
    #[test]
    #[ignore = "requires cargo build and GLINT_API_TEST_EXECUTABLE"]
    fn native_event_decoder_worker_verifies_and_decrypts_full_payload() {
        let executable = PathBuf::from(std::env::var_os("GLINT_API_TEST_EXECUTABLE").unwrap());
        let fixture: Value = serde_json::from_str(include_str!(
            "../../plugins/wps-event-decrypt/tests/fixture.json"
        ))
        .unwrap();
        let mut job = Job {
            plugin: catalog()
                .0
                .into_iter()
                .find(|p| p.manifest.id == "com.wps.event-decrypt")
                .unwrap(),
            action_id: "decrypt-event".into(),
            request: fixture["event"].clone(),
            variables: BTreeMap::from([
                (
                    "wps_app_id".into(),
                    fixture["app_id"].as_str().unwrap().into(),
                ),
                (
                    "wps_app_key".into(),
                    fixture["app_key"].as_str().unwrap().into(),
                ),
            ]),
        };
        let output = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap();
        assert_eq!(output["data"]["data"], fixture["data"]);
        job.plugin.source =
            "glint.on('websocket.message.decode',()=>({data:{text:'x'.repeat(100000)}}));".into();
        let output = isolated_at(&job, &executable, Duration::from_secs(3)).unwrap();
        assert_eq!(output["data"]["text"].as_str().unwrap().len(), 100000);
    }
}

