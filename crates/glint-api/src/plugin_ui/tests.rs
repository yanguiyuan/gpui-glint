use super::*;
#[gpui::test]
fn environment_settings_start_collapsed_and_persist_with_the_request(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.request_config.update(cx, |cfg, cx| cfg.set_config(5, cx));
        host.plugin_host.update(cx, |ph, cx| {
            ph.catalog_mut().truncate(1);
            cx.notify();
        });
        host
    });
    let (panel, field) = host.read_with(window, |host, cx| {
        let settings = &host.before_actions.read(cx).environment_settings;
        let settings = settings.values().next().unwrap();
        assert!(!settings.panel.read(cx).is_expanded());
        (
            settings.panel.clone(),
            settings
                .fields
                .iter()
                .find(|(name, _)| name == "wps_app_id")
                .unwrap()
                .1
                .clone(),
        )
    });
    panel.update(window, |panel, cx| panel.set_expanded(true, cx));
    field.update(window, |field, cx| field.set_value("wps_app_id1", cx));
    window.run_until_parked();
    host.read_with(window, |host, _| {
        let action = &host.workspace.entries[host.active].request.draft.plugins[0];
        assert_eq!(action.environment_bindings["wps_app_id"], "wps_app_id1");
        assert!(!action.enabled);
    });
    let bounds = window.debug_bounds("plugin-toggle-com.wps.kso1").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert_eq!(
            host.snapshot(cx).plugins[0].environment_bindings["wps_app_id"],
            "wps_app_id1"
        );
        host.save(cx);
        host.add_request(cx);
        assert!(host.snapshot(cx).plugins.is_empty());
        host.choose(0, cx);
        host.persist(cx);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.read_with(window, |host, cx| {
        assert_eq!(
            host.snapshot(cx).plugins[0].environment_bindings["wps_app_id"],
            "wps_app_id1"
        );
    });
}

#[gpui::test]
fn enabled_plugins_persist_per_request_and_restore_from_versions(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.request_config.update(cx, |cfg, cx| cfg.set_config(5, cx));
        host.plugin_host.update(cx, |ph, cx| {
            ph.catalog_mut().truncate(1);
            cx.notify();
        });
        host
    });
    let bounds = window.debug_bounds("plugin-toggle-com.wps.kso1").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert_eq!(
            host.snapshot(cx)
                .plugins
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            vec!["com.wps.kso1"]
        );
        host.save(cx);
        host.add_request(cx);
        assert!(host.snapshot(cx).plugins.is_empty());
        host.choose(0, cx);
        assert_eq!(
            host.snapshot(cx)
                .plugins
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            vec!["com.wps.kso1"]
        );
        let baseline = Draft::default();
        host.load(&baseline, cx);
        assert!(host.snapshot(cx).plugins.is_empty());
        let saved = host.workspace.entries[0].request.versions[0].draft.clone();
        host.load(&saved, cx);
        host.persist(cx);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(window, |host, cx| {
        assert_eq!(
            host.snapshot(cx)
                .plugins
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            vec!["com.wps.kso1"]
        )
    });
    let mut legacy = serde_json::to_value(Draft::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("plugins");
    assert!(
        serde_json::from_value::<Draft>(legacy)
            .unwrap()
            .plugins
            .is_empty()
    );
}

#[cfg(test)]
mod action_tests {
    use super::*;
    #[gpui::test]
    fn registered_actions_have_independent_switches_and_retain_disabled_bindings(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.request_config.update(cx, |cfg, cx| cfg.set_config(5, cx));
            let mut plugin = plugins::catalog().0.remove(0);
            plugin.manifest.capabilities.clear();
            plugin
                .manifest
                .contributions
                .push(gpui_glint::plugins::Contribution {
                    id: "second".into(),
                    kind: plugins::HOOK.into(),
                    title: "第二个动作".into(),
                    hook: plugins::HOOK.into(),
                    data: None,
                });
            host.plugin_host.update(cx, |ph, cx| {
                *ph.catalog_mut() = vec![plugin];
                cx.notify();
            });
            host
        });
        for selector in [
            "plugin-toggle-com.wps.kso1",
            "action-toggle-com.wps.kso1-second",
            "plugin-toggle-com.wps.kso1",
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
        }
        let source = window
            .debug_bounds("action-grip-com.wps.kso1-second")
            .unwrap()
            .center();
        let target = window
            .debug_bounds("before-action-com.wps.kso1-sign-request")
            .unwrap();
        let destination = gpui::point(target.center().x, target.top() + px(3.));
        window.simulate_event(gpui::MouseDownEvent {
            position: source,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        for _ in 0..2 {
            window.simulate_event(gpui::MouseMoveEvent {
                position: destination,
                pressed_button: Some(gpui::MouseButton::Left),
                ..Default::default()
            });
        }
        window.simulate_event(gpui::MouseUpEvent {
            position: destination,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        assert!(
            window
                .debug_bounds("before-action-com.wps.kso1-second")
                .unwrap()
                .top()
                < window
                    .debug_bounds("before-action-com.wps.kso1-sign-request")
                    .unwrap()
                    .top()
        );
        host.update(window, |host, cx| {
            let actions = host.snapshot(cx).plugins;
            assert_eq!(actions.len(), 2);
            assert!(actions[0].enabled);
            assert!(!actions[1].enabled);
            assert_eq!(actions[0].action_id, "second");
            host.persist(cx);
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            let actions = host.snapshot(cx).plugins;
            assert_eq!(actions.len(), 2);
            assert!(actions[0].enabled);
            assert!(!actions[1].enabled);
        });
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    #[gpui::test]
    fn remote_actions_choose_latest_and_preserve_source_binding(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.request_config.update(cx, |cfg, cx| cfg.set_config(5, cx));
            let mut first = plugins::catalog().0.remove(0);
            first.origin = Some(gpui_glint::plugins::Origin {
                source_id: "a".repeat(64),
                package_sha256: "b".repeat(64),
            });
            let mut next = first.clone();
            next.manifest.version = "1.1.0".into();
            next.origin.as_mut().unwrap().package_sha256 = "c".repeat(64);
            let mut other = first.clone();
            other.origin.as_mut().unwrap().source_id = "d".repeat(64);
            host.plugin_host.update(cx, |ph, cx| {
                *ph.catalog_mut() = vec![first, next, other];
                cx.notify();
            });
            host
        });
        for (source, version) in [("a", "1.1.0"), ("d", "1.0.0")] {
            let selector = format!(
                "plugin-toggle-{}::com.wps.kso1::{version}",
                source.repeat(64)
            );
            let identity = format!("{}::com.wps.kso1::{version}", source.repeat(64));
            host.update(window, |host, cx| {
                host.plugin_host.update(cx, |ph, cx| {
                    ph.catalog_mut().sort_by_key(|p| p.identity() != identity);
                    cx.notify();
                });
                cx.notify();
            });
            // The native test selector API requires a process-lifetime string.
            let selector: &'static str = Box::leak(selector.into_boxed_str());
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
        }
        host.update(window, |host, cx| {
            let approvals = host.snapshot(cx).plugins;
            assert_eq!(approvals.len(), 2);
            assert!(approvals.iter().any(|a| a.id.starts_with(&"d".repeat(64))));
            assert!(approvals.iter().any(|a| a.id.ends_with("::1.1.0")));
        });
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    #[gpui::test]
    fn plugin_management_is_global_and_does_not_require_a_request(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&path).unwrap(), cx)
        });
        assert!(host.read_with(window, |host, _| host.workspace.is_empty()));
        let button = window.debug_bounds("open-plugin-manager").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        host.update(window, |host, _| {
            assert!(host.page == crate::Page::Plugins && host.page != crate::Page::Environments)
        });
        assert!(window.debug_bounds("plugin-manager-scroll").is_some());
        assert!(window.debug_bounds("sidebar-resize-handle").is_none());
        let toggle = window.debug_bounds("plugin-enabled-com.wps.kso1").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert!(host.plugin_workspace.read(cx).selected_detail().is_none())
        });
        let details = "plugin-details-body-com.wps.kso1";
        let row = window.debug_bounds("plugin-row-com.wps.kso1").unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds(details).is_some());
        assert!(window.debug_bounds("plugin-row-com.wps.oauth").is_none());
        let back = window.debug_bounds("plugin-detail-back").unwrap();
        window.simulate_click(back.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds(details).is_none());
        let sections = window.debug_bounds("plugin-manager-sections").unwrap();
        window.simulate_click(
            gpui::point(sections.right() - px(16.), sections.center().y),
            gpui::Modifiers::default(),
        );
        host.update(window, |host, cx| {
            assert_eq!(host.plugin_workspace.read(cx).manager_tab(), 1);
            assert!(host.snapshot(cx).plugins.is_empty());
        });
        window.simulate_click(
            gpui::point(sections.left() + px(16.), sections.center().y),
            gpui::Modifiers::default(),
        );
        host.update(window, |host, cx| {
            assert_eq!(host.plugin_workspace.read(cx).manager_tab(), 0)
        });
        let back = window.debug_bounds("close-plugin-manager").unwrap();
        window.simulate_click(back.center(), gpui::Modifiers::default());
        host.update(window, |host, _| assert!(host.page != crate::Page::Plugins));
    }
}

#[cfg(test)]
mod enable_tests {
    use super::*;
    #[gpui::test]
    fn builtin_plugin_switch_persists_and_skips_bound_actions_until_enabled(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enabled.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name.update(cx, |e, cx| e.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            let plugin = host
                .plugin_host
                .read(cx)
                .catalog()
                .iter()
                .find(|p| p.manifest.id == "com.wps.kso1")
                .unwrap()
                .clone();
            host.workspace.entries[0].request.draft.plugins = vec![model::BeforeAction {
                environment_bindings: Default::default(),
                approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
                action_id: "sign-request".into(),
                enabled: true,
            }];
            host.workspace.storage_dirty = true;
            host.persist(cx);
            host.open_plugin_manager(cx);
            host
        });
        let bounds = window.debug_bounds("plugin-enabled-com.wps.kso1").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let actions = host.enabled_before_actions(&host.snapshot(cx).plugins, cx);
            assert!(actions.is_empty());
            assert_eq!(host.workspace.entries[0].request.draft.plugins.len(), 1);
            let catalog = host.plugin_host.read(cx).catalog().to_vec();
            assert!(
                plugins::validate_variables(
                    &actions,
                    &catalog,
                    &environment::EnvironmentValues::new(Default::default())
                )
                .is_ok()
            );
            let prepared = PreparedRequest::new(
                &Draft {
                    url: "https://example.test".into(),
                    ..Default::default()
                },
                &environment::EnvironmentValues::new(Default::default()),
            )
            .unwrap();
            assert!(
                plugins::apply(
                    prepared,
                    &actions,
                    &catalog,
                    &environment::EnvironmentValues::new(Default::default())
                )
                .is_ok()
            );
            host.open_plugin_manager(cx);
            assert!(host.plugin_host.read(cx).disabled().contains("com.wps.kso1"));
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            assert!(host.plugin_host.read(cx).disabled().contains("com.wps.kso1"));
            assert_eq!(host.workspace.entries[0].request.draft.plugins.len(), 1);
            host.set_plugin_enabled("com.wps.kso1", true, cx).unwrap();
            assert_eq!(
                host.enabled_before_actions(&host.snapshot(cx).plugins, cx)
                    .len(),
                1
            );
            assert!(
                !host
                    .plugin_host
                    .read(cx)
                    .disabled()
                    .contains("com.wps.kso1")
            );
        });
    }
    #[gpui::test]
    fn disabled_presets_and_decoder_are_unavailable_and_save_failure_is_atomic(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("plugins.sqlite3")).unwrap(),
                cx,
            )
        });
        let plugin_db = dir.path().join("plugins.sqlite3");
        host.update(window,|host,cx| {
            let preset_count=plugins::oauth_presets(&host.enabled_plugin_catalog(cx)).len();
            host.set_plugin_enabled("com.wps.oauth",false,cx).unwrap();
            assert_eq!(plugins::oauth_presets(&host.enabled_plugin_catalog(cx)).len(),preset_count-1);
            assert!(plugins::oauth_presets(&host.enabled_plugin_catalog(cx)).iter().all(|p|!p.title.contains("WPS")));
            host.group_edit=Some(GroupEdit::CreateCollection);
            host.group_name.update(cx,|e,cx|e.set_value("WS",cx));
            host.save_group(cx);host.add_request(cx);
            let decoder=host.plugin_host.read(cx).catalog().iter().find(|p|p.manifest.id=="com.wps.event-decrypt").unwrap().clone();
            host.workspace.entries[0].request.draft.event_decoder=Some(model::BeforeAction { environment_bindings: Default::default(),approval:gpui_glint::plugins::Approval::for_plugin(&decoder),action_id:"decrypt-event".into(),enabled:true});
            host.ws.update(cx, |ws, _| ws.detail_tab=1);
            host.set_plugin_enabled("com.wps.event-decrypt",false,cx).unwrap();
            assert!(host.ws.read(cx).decrypted.as_ref().unwrap().as_ref().unwrap_err().contains("已禁用"));
            assert!(host.workspace.entries[0].request.draft.event_decoder.is_some());
            assert!(websocket_ui::decoder_bindings(&host.enabled_plugin_catalog(cx)).is_empty());
            assert_eq!(host.plugin_host.read(cx).catalog().len(),plugins::catalog().0.len());
            let conn = rusqlite::Connection::open(&plugin_db).unwrap();
            conn.execute_batch("CREATE TRIGGER reject_enable BEFORE DELETE ON disabled_plugins BEGIN SELECT RAISE(FAIL,'test failure'); END;").unwrap();
            drop(conn);
            assert!(host.set_plugin_enabled("com.wps.event-decrypt",true,cx).is_err());
            assert!(host.plugin_host.read(cx).disabled().contains("com.wps.event-decrypt"));
        });
    }
    #[gpui::test]
    fn disabling_provider_covers_versions_but_preserves_other_sources(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("families.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(window, |host, cx| {
            let mut first = host.plugin_host.read(cx).catalog()[0].clone();
            first.origin = Some(gpui_glint::plugins::Origin {
                source_id: "a".repeat(64),
                package_sha256: "b".repeat(64),
            });
            let mut next = first.clone();
            next.manifest.version = "2.0.0".into();
            let mut other = first.clone();
            other.origin.as_mut().unwrap().source_id = "c".repeat(64);
            host.plugin_host.update(cx, |ph, cx| {
                ph.catalog_mut()
                    .extend([first.clone(), next.clone(), other.clone()]);
                cx.notify();
            });
            host.set_plugin_enabled(&first.identity(), false, cx)
                .unwrap();
            assert!(!host.plugin_enabled(&first, cx));
            assert!(!host.plugin_enabled(&next, cx));
            assert!(host.plugin_enabled(&other, cx));
            host.plugin_host.update(cx, |ph, cx| {
                ph.catalog_mut()
                    .retain(|p| p.identity() != first.identity());
                cx.notify();
            });
            let old_binding = model::BeforeAction {
                environment_bindings: Default::default(),
                approval: gpui_glint::plugins::Approval::for_plugin(&first),
                action_id: "sign-request".into(),
                enabled: true,
            };
            assert!(host.enabled_before_actions(&[old_binding], cx).is_empty());
            let first_after = host.plugin_host.read(cx).catalog()[0].clone();
            assert!(host.plugin_enabled(&first_after, cx));
            let store = glint_plugin_host::PluginStateStore::open(
                &dir.path().join("plugins.sqlite3"),
            )
            .unwrap();
            assert!(
                store
                    .disabled_plugins()
                    .unwrap()
                    .contains(&first.family_identity())
            );
        });
    }

    #[gpui::test]
    fn plugin_detail_saves_the_header_url_template(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-template.sqlite3");
        let key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugin_workspace.update(cx, |ws, cx| {
                ws.set_selected_detail(Some("com.glint.response-headers".into()), cx);
            });
            host
        });
        window.update(|window, _| window.refresh());
        // Both declarative actions expose a header list and a template in their details card.
        assert!(window.debug_bounds("header-action-open-url").is_some());
        assert!(window.debug_bounds("header-headers-open-url").is_some());
        assert!(window.debug_bounds("header-template-open-url").is_some());
        assert!(window.debug_bounds("header-action-copy-value").is_some());
        assert!(window.debug_bounds("header-headers-copy-value").is_some());
        assert!(window.debug_bounds("header-template-copy-value").is_some());
        host.update(window, |host, cx| {
            let entry = host
                .plugins
                .setting_entries
                .borrow()
                .get(&key)
                .expect("cached template editor")
                .entry
                .clone();
            entry.update(cx, |entry, cx| {
                entry.set_value("https://example.test/r?next={{header.value}}&t=1", cx)
            });
        });
        host.update(window, |host, cx| {
            let ph = host.plugin_host.read(cx);
            assert_eq!(
                ph.settings().get(&key).map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
            // A relative header value becomes openable only because of this template.
            assert!(
                plugins::header_menu(
                    ph.catalog(),
                    ph.settings(),
                    "Location",
                    "/callback",
                    Some(302),
                )
                .iter()
                .any(|entry| entry.action_id == "open-url")
            );
            let store =
                glint_plugin_host::PluginStateStore::open(&dir.path().join("plugins.sqlite3"))
                    .unwrap();
            assert_eq!(
                store.plugin_settings().unwrap().get(&key).map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            assert_eq!(
                host.plugin_host.read(cx).settings().get(&key).map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
        });
    }

    #[gpui::test]
    fn header_template_detail_shows_state_and_resets_through_the_ui(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-template-ui.sqlite3");
        let key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugin_workspace.update(cx, |ws, cx| {
                ws.set_selected_detail(Some("com.glint.response-headers".into()), cx);
            });
            host
        });
        // Each field is its own editable block, and the default state offers no reset.
        assert!(window.debug_bounds("header-template-open-url").is_some());
        assert!(
            window
                .debug_bounds("header-template-status-open-url")
                .is_some()
        );
        assert!(window.debug_bounds("header-reset-open-url").is_none());

        // A placeholder chip inserts into the same cached editor the card renders.
        let chip = window
            .debug_bounds("header-template-placeholder-open-url-2")
            .unwrap();
        window.simulate_click(chip.center(), gpui::Modifiers::default());
        let inserted = format!(
            "{}{}",
            plugins::HEADER_VALUE_PLACEHOLDER,
            plugins::HEADER_STATUS_PLACEHOLDER
        );
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&key].entry.clone();
            assert_eq!(entry.read(cx).value(), inserted);
            assert_eq!(
                host.plugin_host.read(cx).settings().get(&key).map(String::as_str),
                Some(inserted.as_str())
            );
        });
        window.update(|window, _| window.refresh());
        assert!(window.debug_bounds("header-reset-open-url").is_some());

        // Resetting clears the overrides and restores the plugin's own settings.
        let reset = window.debug_bounds("header-reset-open-url").unwrap();
        window.simulate_click(reset.center(), gpui::Modifiers::default());
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&key].entry.clone();
            assert_eq!(entry.read(cx).value(), plugins::DEFAULT_HEADER_TEMPLATE);
            assert!(host.plugin_host.read(cx).settings().get(&key).is_none());
            let store =
                glint_plugin_host::PluginStateStore::open(&dir.path().join("plugins.sqlite3"))
                    .unwrap();
            assert!(store.plugin_settings().unwrap().get(&key).is_none());
        });
        assert!(window.debug_bounds("header-reset-open-url").is_none());
    }

    #[gpui::test]
    fn header_names_field_narrows_the_menu_per_header(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-names.sqlite3");
        let headers_key =
            plugins::header_names_setting_key("com.glint.response-headers", "open-url");
        let template_key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugin_workspace.update(cx, |ws, cx| {
                ws.set_selected_detail(Some("com.glint.response-headers".into()), cx);
            });
            host
        });
        window.update(|window, _| window.refresh());
        // The default list is the plugin's own wildcard.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            assert_eq!(entry.read(cx).value(), "*");
        });

        // Narrowing the list to one header hides the row everywhere else, without a restart.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            entry.update(cx, |entry, cx| entry.set_value("Location", cx));
        });
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let ph = host.plugin_host.read(cx);
            assert_eq!(
                ph.settings().get(&headers_key).map(String::as_str),
                Some("location"),
                "typed names are normalised before they are stored"
            );
            let actions = |name: &str| {
                plugins::header_menu(
                    ph.catalog(),
                    ph.settings(),
                    name,
                    "https://example.test/cb",
                    Some(302),
                )
                .into_iter()
                .map(|entry| entry.action_id)
                .collect::<Vec<_>>()
            };
            // Matching stays case-insensitive, and the other action keeps its own wildcard.
            assert_eq!(actions("location"), ["copy-value", "open-url"]);
            assert_eq!(actions("Content-Type"), ["copy-value"]);
        });
        assert!(
            window
                .debug_bounds("header-headers-status-open-url")
                .is_some()
        );
        assert!(window.debug_bounds("header-reset-open-url").is_some());

        // An unusable list is reported in place and hides the row instead of matching anything.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            entry.update(cx, |entry, cx| entry.set_value("bad/header", cx));
        });
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let ph = host.plugin_host.read(cx);
            assert_eq!(
                ph.settings().get(&headers_key).map(String::as_str),
                Some("bad/header")
            );
            assert!(
                plugins::header_menu(
                    ph.catalog(),
                    ph.settings(),
                    "location",
                    "https://example.test/cb",
                    Some(302),
                )
                .iter()
                .all(|entry| entry.action_id != "open-url")
            );
            let store =
                glint_plugin_host::PluginStateStore::open(&dir.path().join("plugins.sqlite3"))
                    .unwrap();
            assert!(store.plugin_settings().unwrap().contains_key(&headers_key));
        });

        // Resetting the card clears both fields, so the wildcard applies again.
        let reset = window.debug_bounds("header-reset-open-url").unwrap();
        window.simulate_click(reset.center(), gpui::Modifiers::default());
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            assert_eq!(entry.read(cx).value(), "*");
            let ph = host.plugin_host.read(cx);
            assert!(ph.settings().get(&headers_key).is_none());
            assert!(ph.settings().get(&template_key).is_none());
            assert!(
                plugins::header_menu(
                    ph.catalog(),
                    ph.settings(),
                    "X-Anything",
                    "https://example.test/cb",
                    Some(200),
                )
                .iter()
                .any(|entry| entry.action_id == "open-url")
            );
            let store =
                glint_plugin_host::PluginStateStore::open(&dir.path().join("plugins.sqlite3"))
                    .unwrap();
            assert!(store.plugin_settings().unwrap().get(&headers_key).is_none());
        });
    }
}
