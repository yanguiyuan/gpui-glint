#![cfg(test)]

use super::*;

mod auth_profile_tests {
    use super::*;

    #[gpui::test]
    fn inherited_oauth_summary_renders_variables_and_tracks_environment_scope(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&directory.path().join("summary.sqlite3")).unwrap(),
                cx,
            );
            let mut groups = RequestGroups::create_collection("API", &[]).unwrap();
            groups.defaults.insert(
                String::new(),
                model::DirectoryDefaults {
                    auth_profiles: vec![model::AuthProfile {
                        id: "user".into(),
                        name: "用户授权".into(),
                        token: String::new(),
                        oauth: Some(oauth::Config {
                            client_id: "{{app_id}}".into(),
                            scope: "{{scope}}".into(),
                            ..Default::default()
                        }),
                    }],
                    ..Default::default()
                },
            );
            host.workspace.collections.push(groups);
            host.workspace.environments[0]
                .variables
                .save(None, "app_id", "global-app", false)
                .unwrap();
            host.workspace.environments[0]
                .variables
                .save(None, "scope", "global-scope", false)
                .unwrap();
            let mut dev = EnvironmentVariables::default();
            dev.save(None, "app_id", "dev-global-app", false).unwrap();
            dev.save(None, "scope", "dev-scope", false).unwrap();
            host.workspace
                .environments
                .push(crate::workspace_service::EnvironmentEntry {
                    name: "Dev".into(),
                    variables: dev,
                });
            let mut local = EnvironmentVariables::default();
            local.save(None, "app_id", "collection-app", false).unwrap();
            host.workspace.collections[0]
                .environments
                .insert("Dev".into(), local);
            host.add_request(cx);
            let draft = Draft {
                auth_profile: Some("user".into()),
                ..host.snapshot(cx)
            };
            host.load(&draft, cx);
            host.request_config
                .update(cx, |cfg, cx| cfg.set_config(1, cx));
            host
        });
        let client = window.debug_bounds("oauth-client-id").unwrap();
        let secret = window.debug_bounds("oauth-client-secret").unwrap();
        let scope = window.debug_bounds("oauth-scope").unwrap();
        assert_eq!(client.top(), secret.top());
        assert_eq!(client.size.height, secret.size.height);
        assert_eq!(client.size.height, scope.size.height);
        assert!(scope.top() > client.bottom());
        assert!(scope.bottom() <= window.debug_bounds("oauth-action-bar").unwrap().top());
        assert!(window.debug_bounds("reference-preview").is_some());
        let raw = host.update(window, |host, cx| {
            let resolved = host
                .oauth_resolve(&host.oauth.read(cx).snapshot(cx), cx)
                .unwrap();
            assert_eq!(resolved.client_id, "global-app");
            let raw = host
                .oauth
                .read(cx)
                .inherited_fields[0]
                .read(cx)
                .value()
                .to_owned();
            host.oauth.read(cx).inherited_fields[0]
                .clone()
                .update(cx, |entry, cx| entry.insert_text("changed", cx));
            assert_eq!(
                host.oauth.read(cx).inherited_fields[0].read(cx).value(),
                raw
            );
            host.environment
                .update(cx, |_, cx| cx.emit(SelectEvent::Changed("1".into())));
            raw
        });
        host.update(window, |host, cx| {
            let resolved = host
                .oauth_resolve(&host.oauth.read(cx).snapshot(cx), cx)
                .unwrap();
            assert_eq!(resolved.client_id, "collection-app");
            assert_eq!(resolved.scope, "dev-scope");
            assert_eq!(
                host.oauth.read(cx).inherited_fields[0].read(cx).value(),
                raw
            );
            assert_eq!(host.oauth.read(cx).snapshot(cx).client_id, "{{app_id}}");
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("{{missing_secret}}", cx)
            });
        });
        // Display resolution is per expression, independent of an invalid secret.
        assert!(window.debug_bounds("reference-preview").is_some());
    }

    #[gpui::test]
    fn auth_profile_switches_modes_and_persists_secret_in_sqlite(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            let mut groups = RequestGroups::create_collection("API", &[]).unwrap();
            groups.defaults.insert(
                String::new(),
                model::DirectoryDefaults {
                    auth_profiles: vec![
                        model::AuthProfile {
                            id: "application".into(),
                            name: "应用授权".into(),
                            token: "{{app_token}}".into(),
                            oauth: None,
                        },
                        model::AuthProfile {
                            id: "user".into(),
                            name: "用户授权".into(),
                            token: String::new(),
                            oauth: Some(oauth::Config {
                                client_id: "app".into(),
                                client_secret: "stored-secret".into(),
                                ..Default::default()
                            }),
                        },
                    ],
                    ..Default::default()
                },
            );
            host.workspace.collections.push(groups);
            host.add_request(cx);
            host.request_config
                .update(cx, |cfg, cx| cfg.set_config(1, cx));
            host.change_auth_mode(1, false, cx);
            host
        });
        assert!(window.debug_bounds("bearer-token-input").is_some());
        let switch = window.debug_bounds("auth-inherit-switch").unwrap();
        window.simulate_click(switch.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let mut draft = host.snapshot(cx);
            assert_eq!(draft.auth_profile.as_deref(), Some("application"));
            host.resolve_request_auth(&mut draft).unwrap();
            assert_eq!(draft.token, "{{app_token}}");
            host.change_auth_mode(2, true, cx);
            assert_eq!(host.snapshot(cx).auth_profile.as_deref(), Some("user"));
            assert_eq!(
                host.oauth.read(cx).secret.read(cx).value(),
                "stored-secret"
            );
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("edited-secret", cx)
            });
        });
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.persist(cx);
        });
        let mut store = storage::Store::open(&path).unwrap();
        let workspace = store.load().unwrap();
        assert_eq!(
            workspace.collections[0].defaults[""].auth_profiles[1]
                .oauth
                .as_ref()
                .unwrap()
                .client_secret,
            "edited-secret"
        );
        host.update(window, |host, cx| {
            let draft = host.snapshot(cx);
            host.load(&draft, cx);
            assert_eq!(
                host.oauth.read(cx).secret.read(cx).value(),
                "edited-secret"
            );
            host.change_auth_mode(0, false, cx);
            assert!(host.snapshot(cx).auth_profile.is_none());
            assert!(!host.snapshot(cx).auth);
        });
        assert!(window.debug_bounds("bearer-token-input").is_none());
        assert!(window.debug_bounds("auth-inherit-switch").is_some());
    }
}

mod core_tests {
    use super::*;

    #[gpui::test]
    fn oauth_environment_templates_apply_to_all_ui_paths_and_isolate_changed_clients(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&directory.path().join("templates.sqlite3")).unwrap(),
                cx,
            );
            host.workspace
                .collections
                .push(RequestGroups::create_collection("OAuth", &[]).unwrap());
            host.add_request(cx);
            host.authentication.update(cx, |field, cx| {
                field.set_selected(Some("oauth2".into()), cx)
            });
            host.endpoint.update(cx, |field, cx| {
                field.set_text("https://example.test/api", cx)
            });
            host.oauth.update(cx, |view, cx| {
                view.load(
                    oauth::Config {
                        client_id: "{{wps_app_id}}".into(),
                        manual_callback: true,
                        ..plugins::test_oauth_config()
                    },
                    cx,
                );
            });
            host
        });
        host.update(window, |host, cx| {
            let environment = host.selected_environment(cx);
            let id = host.workspace.environments[environment]
                .variables
                .save(None, "wps_app_id", "app-one", false)
                .unwrap();
            host.workspace.environments[environment]
                .variables
                .save(None, "wps_app_secret", "secret-one", true)
                .unwrap();
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("{{wps_app_secret}}", cx)
            });
            assert_eq!(host.oauth_secret(cx).unwrap(), "secret-one");
            let config = host
                .oauth_resolve(&host.oauth.read(cx).snapshot(cx), cx)
                .unwrap();
            assert_eq!(config.client_id, "app-one");
            let key = host.oauth_key(&config, cx);
            host.oauth.update(cx, |view, _| {
                view.ready = Some((
                    key.clone(),
                    oauth::Access {
                        token: "runtime-access".into(),
                        expires_at: u64::MAX,
                    },
                ));
            });
            assert!(!host.oauth_before_send(cx));
            let draft = host.snapshot(cx);
            let request = PreparedRequest::new(
                &draft,
                &host.workspace.environments[environment].variables.values(),
            )
            .unwrap();
            assert!(host.oauth_attach(request, &draft, cx).is_ok());
            assert_eq!(draft.oauth.as_ref().unwrap().client_id, "{{wps_app_id}}");
            // Manual callbacks compare the resolved snapshot, rather than the literal template.
            let session = Arc::new(oauth::Session::start(config).unwrap());
            host.oauth.update(cx, |view, _| {
                view.pending = Some(session.clone());
                view.pending_key = Some(key.clone());
            });
            host.oauth_exchange_manual(cx); // No callback entered yet: retains this session.
            assert!(host.oauth.read(cx).pending.is_some());
            host.workspace.environments[environment]
                .variables
                .save(Some(id), "wps_app_id", "app-two", false)
                .unwrap();
            let changed = host
                .oauth_resolve(&host.oauth.read(cx).snapshot(cx), cx)
                .unwrap();
            assert_ne!(host.oauth_key(&changed, cx), key);
            let request = PreparedRequest::new(
                &draft,
                &host.workspace.environments[environment].variables.values(),
            )
            .unwrap();
            assert!(host.oauth_attach(request, &draft, cx).is_err());
            host.oauth_exchange_manual(cx);
            assert!(host.oauth.read(cx).pending.is_none());
            assert!(session.cancelled.load(Ordering::Acquire));
            // Fail before opening a browser, starting a callback listener or vault task.
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("{{missing_secret}}", cx)
            });
            host.oauth_authorize(cx);
            assert!(
                host.oauth
                    .read(cx)
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("Client Secret")
            );
            assert!(
                host.oauth.read(cx).pending.is_none() && host.oauth.read(cx).task.is_none()
            );
            host.workspace.environments[environment]
                .variables
                .remove(id);
            assert!(host.oauth_before_send(cx));
            assert!(
                host.oauth
                    .read(cx)
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("wps_app_id")
            );
            host.oauth_manage(false, cx);
            assert!(host.oauth.read(cx).task.is_none());
            host.persist(cx);
            let saved: String = host
                .workspace
                .storage
                .connection
                .query_row("SELECT data FROM workspace", [], |row| row.get(0))
                .unwrap();
            assert!(saved.contains("{{wps_app_id}}"));
            assert!(!saved.contains("runtime-access"));
            assert!(saved.contains("{{missing_secret}}"));
        });
    }

    #[gpui::test]
    fn oauth_native_configuration_persists_secret_and_preserves_legacy_auth(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oauth.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.workspace
                .collections
                .push(RequestGroups::create_collection("OAuth", &[]).unwrap());
            host.add_request(cx);
            host.request_config
                .update(cx, |cfg, cx| cfg.set_config(1, cx));
            host.authentication.update(cx, |field, cx| {
                field.set_selected(Some("oauth2".into()), cx)
            });
            host.oauth
                .update(cx, |view, cx| view.load(plugins::test_oauth_config(), cx));
            host
        });
        assert!(window.debug_bounds("oauth-preset-trigger").is_some());
        host.update(window, |host, cx| {
            host.oauth.read(cx).fields[2]
                .clone()
                .update(cx, |entry, cx| entry.set_value("test-app-id", cx));
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("transient-private-secret", cx)
            });
            host.persist(cx);
            let snapshot = host.snapshot(cx);
            assert!(!snapshot.auth);
            assert!(snapshot.oauth.is_some());
            let saved: String = host
                .workspace
                .storage
                .connection
                .query_row("SELECT data FROM workspace", [], |row| row.get(0))
                .unwrap();
            assert!(saved.contains("test-app-id"));
            assert!(saved.contains("transient-private-secret"));
            host.open_directory_settings(0, String::new(), cx);
            assert!(host.directory_settings.is_some());
            host.directory_settings = None;
            let session = Arc::new(
                oauth::Session::start(oauth::Config {
                    manual_callback: true,
                    ..snapshot.oauth.clone().unwrap()
                })
                .unwrap(),
            );
            let cancelled = session.cancelled.clone();
            host.oauth.update(cx, |view, _| view.pending = Some(session));
            host.add_request(cx);
            assert!(cancelled.load(Ordering::Acquire));
            let legacy = Draft {
                auth: true,
                token: "old-bearer".into(),
                ..Draft::default()
            };
            host.load(&legacy, cx);
            assert_eq!(host.snapshot(cx), legacy);
            assert!(host.oauth.read(cx).secret.read(cx).value().is_empty());
            host.choose(0, cx);
            assert_eq!(host.snapshot(cx).oauth, snapshot.oauth);
        });
        let mut store = storage::Store::open(&path).unwrap();
        let data = store.load().unwrap();
        assert!(data.requests[0].draft.oauth.is_some());
    }

    #[gpui::test]
    fn oauth_compact_layout_keeps_actions_fixed_and_advanced_collapsed(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&directory.path().join("layout.sqlite3")).unwrap(),
                cx,
            );
            host.workspace
                .collections
                .push(RequestGroups::create_collection("OAuth", &[]).unwrap());
            host.add_request(cx);
            host.request_config
                .update(cx, |cfg, cx| cfg.set_config(1, cx));
            host.authentication.update(cx, |field, cx| {
                field.set_selected(Some("oauth2".into()), cx)
            });
            host.oauth
                .update(cx, |view, cx| view.load(plugins::test_oauth_config(), cx));
            host
        });
        assert!(window.debug_bounds("oauth-advanced-panel").is_none());
        let client = window.debug_bounds("oauth-client-id").unwrap();
        let secret = window.debug_bounds("oauth-client-secret").unwrap();
        assert_eq!(client.top(), secret.top());
        assert!(client.right() < secret.left());
        let form = window.debug_bounds("oauth-form-scroll").unwrap();
        let actions = window.debug_bounds("oauth-action-bar").unwrap();
        assert!(form.bottom() <= actions.top());
        let toggle = window.debug_bounds("oauth-advanced-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("oauth-advanced-panel").is_some());
        assert_eq!(window.debug_bounds("oauth-action-bar").unwrap(), actions);
        host.update(window, |_, cx| {
            gpui_glint::theme::set_active_theme(cx, ThemePreset::DarkObsidian);
        });
        let dark_actions = window.debug_bounds("oauth-action-bar").unwrap();
        assert_eq!(dark_actions.size.height, actions.size.height);
        assert!(dark_actions.top() <= actions.top() + px(2.));
        host.update(window, |host, cx| {
            host.oauth.update(cx, |view, cx| {
                view.config.manual_callback = true;
                view.pending = Some(Arc::new(
                    oauth::Session::start(oauth::Config {
                        client_id: "test-app".into(),
                        manual_callback: true,
                        ..plugins::test_oauth_config()
                    })
                    .unwrap(),
                ));
                cx.notify();
            });
        });
        let callback = window.debug_bounds("oauth-manual-callback").unwrap();
        let actions = window.debug_bounds("oauth-action-bar").unwrap();
        assert!(callback.bottom() <= actions.top());
        assert!(window.debug_bounds("oauth-form-scroll").unwrap().bottom() <= callback.top());
    }

    #[test]
    fn oauth_request_preview_curl_and_plugin_patch_hide_the_actual_token() {
        let draft = Draft {
            url: "https://api.example.test/resource".into(),
            oauth: Some(plugins::test_oauth_config()),
            ..Draft::default()
        };
        let mut request = PreparedRequest::new(&draft, &EnvironmentVariables::default().values())
            .unwrap()
            .with_oauth_token("private-access-token")
            .unwrap();
        assert!(!request.preview.contains("private-access-token"));
        assert!(!request.to_curl().unwrap().contains("private-access-token"));
        assert_eq!(
            request
                .headers
                .iter()
                .find(|(name, _)| name == "authorization")
                .unwrap()
                .1,
            "Bearer private-access-token"
        );
        request
            .apply_plugin_headers(
                &serde_json::json!({"setHeaders":{"Authorization":"Bearer replacement-secret"}}),
                &std::collections::BTreeSet::from(["request.header.authorization".into()]),
            )
            .unwrap();
        assert!(!request.preview.contains("replacement-secret"));
        assert!(!request.to_curl().unwrap().contains("replacement-secret"));
        let mut inherited = Draft::default();
        model::DefaultSection::Auth.apply(&draft, &mut inherited);
        assert_eq!(inherited.oauth, draft.oauth);
        let old: Draft = serde_json::from_value(serde_json::json!({"method":"GET","url":"","body":"","params":[],"headers":[],"cookies":[],"token":"old","auth":true})).unwrap();
        assert!(old.oauth.is_none());
        assert!(old.auth);
    }
}

mod preset_tests {
    use super::*;

    #[gpui::test]
    fn oauth_plugin_menu_applies_configuration_and_removes_only_selected_provider(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&directory.path().join("workspace.sqlite3")).unwrap(),
                cx,
            );
            host.workspace
                .collections
                .push(RequestGroups::create_collection("OAuth", &[]).unwrap());
            host.add_request(cx);
            host.request_config
                .update(cx, |cfg, cx| cfg.set_config(1, cx));
            host.authentication.update(cx, |field, cx| {
                field.set_selected(Some("oauth2".into()), cx)
            });
            host.oauth.read(cx).secret.clone().update(cx, |entry, cx| {
                entry.set_value("transient-secret", cx)
            });
            host
        });
        let trigger = window.debug_bounds("oauth-preset-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let row = window
            .debug_bounds("oauth-preset-com.wps.oauth::user-authorization")
            .unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let config = host.snapshot(cx).oauth.unwrap();
            assert_eq!(
                config.authorization_url,
                "https://openapi.wps.cn/oauth2/auth"
            );
            assert!(!config.pkce);
            assert!(config.client_id.is_empty());
            assert!(host.oauth.read(cx).secret.read(cx).value().is_empty());
            assert!(!host.oauth.read(cx).show_presets);
            host.plugin_host.update(cx, |ph, cx| {
                ph.catalog_mut().retain(|p| p.manifest.id != "com.wps.oauth");
                cx.notify();
            });
            assert_eq!(host.snapshot(cx).oauth.as_ref(), Some(&config));
            cx.notify();
        });
        let trigger = window.debug_bounds("oauth-preset-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(
            window
                .debug_bounds("oauth-preset-com.wps.oauth::user-authorization")
                .is_none()
        );
        let feishu = window
            .debug_bounds("oauth-preset-com.feishu.oauth::user-authorization")
            .unwrap();
        window.simulate_click(feishu.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let config = host.snapshot(cx).oauth.unwrap();
            assert_eq!(
                config.authorization_url,
                "https://accounts.feishu.cn/open-apis/authen/v1/authorize"
            );
            assert_eq!(
                config.token_url,
                "https://accounts.feishu.cn/oauth/v3/token"
            );
            assert_eq!(config.scope, "offline_access");
            assert!(config.rolling_refresh_expiry);
            assert!(!config.pkce && !config.basic_auth);
            assert!(config.client_id.is_empty());
            let saved = serde_json::to_string(&config).unwrap();
            assert_eq!(
                serde_json::from_str::<oauth::Config>(&saved).unwrap(),
                config
            );
        });
    }
}
