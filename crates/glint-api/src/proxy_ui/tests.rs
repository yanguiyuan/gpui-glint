use super::super::*;

fn reveal(
    window: &mut gpui::VisualTestContext,
    selector: impl Into<String>,
) -> Bounds<gpui::Pixels> {
    let selector = Box::leak(selector.into().into_boxed_str());
    let mut bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    if let Some(viewport) = window.debug_bounds("proxy-settings-scroll") {
        let delta = if bounds.bottom() > viewport.bottom() {
            viewport.bottom() - bounds.bottom() - px(8.)
        } else if bounds.top() < viewport.top() {
            viewport.top() - bounds.top() + px(8.)
        } else {
            px(0.)
        };
        if delta != px(0.) {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: gpui::point(viewport.right() - px(4.), viewport.center().y),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), delta)),
                ..Default::default()
            });
            bounds = window.debug_bounds(selector).unwrap();
        }
    }
    bounds
}

fn click(window: &mut gpui::VisualTestContext, selector: impl Into<String>) {
    let bounds = reveal(window, selector);
    window.simulate_mouse_move(bounds.center(), None, gpui::Modifiers::default());
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
}

#[gpui::test]
fn proxy_settings_scroll_inside_panel_and_keep_tabs_fixed(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("scroll.sqlite3")).unwrap(),
            cx,
        );
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "滚动测试".into(),
            settings: environment::ProxySettings {
                built_in: true,
                mappings: (0..442)
                    .map(|i| environment::HostMapping {
                        domain: format!("host-{i}.test"),
                        ip: "127.0.0.1".into(),
                    })
                    .collect(),
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    window.simulate_resize(gpui::size(px(1000.), px(650.)));
    let tabs = window.debug_bounds("proxy-workspace-tabs").unwrap();
    let apps = window.debug_bounds("proxy-open-application").unwrap();
    let save = window.debug_bounds("proxy-save").unwrap();
    let delete = window.debug_bounds("proxy-delete").unwrap();
    let viewport = window.debug_bounds("proxy-settings-scroll").unwrap();
    assert!(viewport.bottom() <= px(650.));
    assert!(save.top() >= viewport.bottom() && save.bottom() <= px(650.));
    assert!(delete.top() >= viewport.bottom() && delete.bottom() <= px(650.));
    assert!(window.debug_bounds("proxy-ca-install").unwrap().bottom() > viewport.bottom());
    window.simulate_event(gpui::ScrollWheelEvent {
        position: gpui::point(viewport.right() - px(4.), viewport.center().y),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.))),
        ..Default::default()
    });
    host.read_with(window, |host, cx| {
        assert!(host.proxy.read(cx).settings_scroll.offset().y < px(-100.))
    });
    let ca_install = window.debug_bounds("proxy-ca-install").unwrap();
    assert!(
        ca_install.top() >= viewport.top() && ca_install.bottom() <= viewport.bottom(),
        "proxy-ca-install: {ca_install:?}, {viewport:?}"
    );
    assert_eq!(window.debug_bounds("proxy-save").unwrap(), save);
    assert_eq!(window.debug_bounds("proxy-delete").unwrap(), delete);
    assert_eq!(window.debug_bounds("proxy-workspace-tabs").unwrap(), tabs);
    assert_eq!(window.debug_bounds("proxy-open-application").unwrap(), apps);
}

#[gpui::test]
fn deleting_proxy_requires_confirmation_and_persists_only_on_confirm(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("delete.sqlite3")).unwrap(),
            cx,
        );
        for name in ["A", "B"] {
            host.workspace.proxies.push(environment::ProxyProfile {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.into(),
                settings: environment::ProxySettings {
                    built_in: true,
                    ..Default::default()
                },
            });
        }
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host.workspace.storage_dirty = true;
        host.persist(cx);
        host
    });
    click(window, "proxy-delete");
    host.update(window, |host, _| {
        assert_eq!(host.workspace.proxies.len(), 2);
        assert_eq!(host.workspace.storage.load().unwrap().proxies.len(), 2);
    });
    click(window, "proxy-delete-cancel");
    assert!(window.debug_bounds("proxy-delete-confirm").is_none());
    host.read_with(window, |host, _| {
        assert_eq!(host.workspace.proxies.len(), 2)
    });
    click(window, "proxy-delete");
    window.simulate_keystrokes("escape");
    assert!(window.debug_bounds("proxy-delete-confirm").is_none());
    click(window, "proxy-delete");
    click(window, "proxy-delete-confirm");
    host.update(window, |host, _| {
        assert_eq!(host.workspace.proxies.len(), 1);
        assert_eq!(host.workspace.proxies[0].name, "B");
        assert_eq!(host.workspace.storage.load().unwrap().proxies[0].name, "B");
    });
}

#[gpui::test]
fn mapping_search_filters_domain_and_ip_and_keeps_row_actions_correct(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("search.sqlite3")).unwrap(),
            cx,
        );
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "搜索".into(),
            settings: environment::ProxySettings {
                built_in: true,
                mappings: (0..442)
                    .map(|index| environment::HostMapping {
                        domain: format!("Host-{index}.test"),
                        ip: if index == 441 {
                            "10.20.30.40"
                        } else {
                            "127.0.0.1"
                        }
                        .into(),
                    })
                    .collect(),
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    let (search, table, id) = host.read_with(window, |host, cx| {
        let proxy = host.proxy.read(cx);
        let input = &proxy.profile_inputs[0];
        (
            input.search.clone(),
            input.table.clone(),
            input.mappings.last().unwrap().id,
        )
    });
    let edited = host.read_with(window, |host, cx| {
        host.proxy.read(cx).profile_inputs[0].mappings[0].name.clone()
    });
    edited.update(window, |entry, cx| {
        entry.set_value("edited-before-search.test", cx)
    });
    search.update(window, |entry, cx| {
        entry.set_value("edited-before-search", cx)
    });
    table.read_with(window, |table, _| assert_eq!(table.matching_row_count(), 1));
    edited.update(window, |entry, cx| entry.set_value("Host-0.test", cx));
    search.update(window, |entry, cx| entry.set_value("", cx));
    click(window, "proxy-mapping-search");
    window.simulate_input("HOST-441");
    table.read_with(window, |table, _| assert_eq!(table.matching_row_count(), 1));
    assert!(
        window
            .debug_bounds(Box::leak(
                format!("proxy-domain-cell-{id}").into_boxed_str()
            ))
            .is_some()
    );
    search.update(window, |entry, cx| entry.set_value("10.20.30.40", cx));
    table.read_with(window, |table, _| assert_eq!(table.matching_row_count(), 1));
    click(window, format!("proxy-mapping-delete-{id}"));
    host.read_with(window, |host, cx| {
        assert_eq!(host.proxy.read(cx).profile_inputs[0].mappings.len(), 442)
    });
    click(window, format!("proxy-mapping-delete-{id}-confirm"));
    table.read_with(window, |table, _| assert_eq!(table.matching_row_count(), 0));
    host.read_with(window, |host, cx| {
        assert_eq!(host.proxy.read(cx).profile_inputs[0].mappings.len(), 441);
        assert_eq!(host.workspace.proxies[0].settings.mappings.len(), 442);
    });
    assert!(window.debug_bounds("table-empty-state").is_some());
    search.update(window, |entry, cx| entry.set_value("host-0.test", cx));
    let name = host.read_with(window, |host, cx| {
        host.proxy.read(cx).profile_inputs[0].mappings[0].name.clone()
    });
    name.update(window, |entry, cx| entry.set_value("changed.test", cx));
    table.read_with(window, |table, _| assert_eq!(table.matching_row_count(), 0));
    click(window, "table-add-row");
    search.read_with(window, |entry, _| assert_eq!(entry.value(), ""));
    table.read_with(window, |table, _| {
        assert_eq!(table.matching_row_count(), 442)
    });
    let name = host.read_with(window, |host, cx| {
        host.proxy.read(cx).profile_inputs[0]
            .mappings
            .last()
            .unwrap()
            .name
            .clone()
    });
    window.update(|window, cx| assert!(name.read(cx).focus_handle(cx).is_focused(window)));
    window.simulate_input("new.test");
    name.read_with(window, |entry, _| assert_eq!(entry.value(), "new.test"));
}

#[gpui::test]
fn shared_proxy_binding_save_discard_restart_and_delete(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        for name in ["Dev", "Test"] {
            host.group_edit = Some(GroupEdit::CreateEnvironment);
            host.group_name.update(cx, |e, cx| e.set_value(name, cx));
            host.save_group(cx);
        }
        host.page = crate::Page::Proxies;
        host
    });
    let bounds = window.debug_bounds("proxy-create").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("environment-proxy-built-in").is_some());
    let bounds = window.debug_bounds("table-add-row").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    proxy.update(window, |view, cx| {
        view.profile_inputs[0].enabled = true;
        view.save_proxy_profile(cx);
        assert!(view.error.is_some());
    });
    host.read_with(window, |host, _| {
        assert!(host.workspace.proxies[0].settings.mappings.is_empty());
    });
    proxy.update(window, |view, cx| {
        let row = &view.profile_inputs[0].mappings[0];
        row.name.update(cx, |e, cx| e.set_value("api.test", cx));
        row.value.update(cx, |e, cx| e.set_value("127.0.0.1", cx));
        view.save_proxy_profile(cx);
        assert!(view.error.is_none());
    });
    host.update(window, |host, cx| {
        let id = host.workspace.proxies[0].id.clone();
        for index in [1, 2] {
            host.variables.update(cx, |v, cx| {
                v.editing_environment = index;
                v.proxy_inputs[index].binding = Some(id.clone());
                cx.notify();
            });
            assert!(host.environment_dirty(cx));
            host.save_environment_variables(cx);
            assert!(!host.environment_dirty(cx));
            assert!(host.effective_proxy(index).built_in);
        }
    });
    proxy.update(window, |view, cx| {
        view.profile_names[0].update(cx, |e, cx| e.set_value("共享代理", cx));
        view.save_proxy_profile(cx);
    });
    host.update(window, |host, cx| {
        let id = host.workspace.proxies[0].id.clone();
        assert_eq!(
            host.workspace.environments[1].variables.proxy_id,
            host.workspace.environments[2].variables.proxy_id
        );
        host.variables.update(cx, |v, _| {
            v.proxy_inputs[2].binding = None;
        });
        host.reset_environment_rows(2, cx);
        assert_eq!(
            host.variables.read(cx).proxy_inputs[2].binding.as_ref(),
            Some(&id)
        );
        host.persist(cx);
    });
    host.update(window, |host, cx| {
        host.page = crate::Page::Environments;
        host.variables
            .update(cx, |v, cx| v.select_editing_environment(2, false, cx));
        cx.notify();
    });
    let bounds = window.debug_bounds("environment-proxy-binding").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    window.simulate_keystrokes("home");
    window.simulate_keystrokes("enter");
    host.update(window, |host, cx| {
        assert!(host.variables.read(cx).proxy_inputs[2].binding.is_none());
        assert!(host.workspace.environments[2].variables.proxy_id.is_some());
        host.reset_environment_rows(2, cx);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    let reopened_proxy = reopened.read_with(window, |host, _| {
        assert_eq!(host.workspace.proxies[0].name, "共享代理");
        assert_eq!(host.effective_proxy(1), host.effective_proxy(2));
        assert_eq!(host.effective_proxy(1).mappings[0].domain, "api.test");
        host.proxy.clone()
    });
    reopened_proxy.update(window, |view, cx| view.delete_proxy_profile(cx));
    reopened.update(window, |host, _| {
        assert!(host.workspace.proxies.is_empty());
        assert!(
            host.workspace
                .environments
                .iter()
                .all(|e| e.variables.proxy_id.is_none())
        );
        assert!(!host.effective_proxy(1).enabled);
        let saved = host.workspace.storage.load().unwrap();
        assert!(saved.proxies.is_empty());
    });
}

#[gpui::test]
fn hosts_clipboard_import_merges_atomically_and_saves_explicitly(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("import.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Hosts".into(),
            settings: environment::ProxySettings {
                enabled: true,
                built_in: true,
                mappings: vec![
                    environment::HostMapping {
                        domain: "API.test.".into(),
                        ip: "10.0.0.1".into(),
                    },
                    environment::HostMapping {
                        domain: "keep.test".into(),
                        ip: "10.0.0.2".into(),
                    },
                ],
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.proxy.update(cx, |view, cx| {
            let empty = view.mapping_input("", "", cx);
            view.profile_inputs[0].mappings.push(empty);
        });
        host.page = crate::Page::Proxies;
        host
    });
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    host.update(window, |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            "# copied hosts\n127.0.0.1 api.test alias.test\n::1 ipv6.test # local\n10.0.0.3 API.test"
                .into(),
        ))
    });
    let click_hosts = |window: &mut gpui::VisualTestContext, item| {
        let bounds = window.debug_bounds("proxy-hosts-menu").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let bounds = window.debug_bounds(item).unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        window.run_until_parked();
    };
    click_hosts(window, "proxy-hosts-import");
    let draft = host.update(window, |host, cx| {
        let draft = host.proxy.read(cx).profile_draft(0, cx).unwrap();
        assert_eq!(draft.mappings.len(), 4);
        assert_eq!(draft.mappings[0].domain, "api.test");
        assert_eq!(draft.mappings[0].ip, "10.0.0.3");
        assert_eq!(draft.mappings[1].domain, "keep.test");
        assert_eq!(host.workspace.proxies[0].settings.mappings.len(), 2);
        assert!(host.notice.contains("新增 2 条，更新 1 条"));
        cx.write_to_clipboard(ClipboardItem::new_string(
            "127.0.0.1 new.test\nbad-ip broken.test".into(),
        ));
        draft
    });
    let row_ids = proxy.read_with(window, |view, _| {
        view.profile_inputs[0]
            .mappings
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
    });
    for id in row_ids {
        assert!(
            window
                .debug_bounds(Box::leak(
                    format!("proxy-domain-cell-{id}").into_boxed_str()
                ))
                .is_some()
        );
    }
    let output = dir.path().join("hosts");
    proxy.update(window, |view, cx| {
        view.profile_inputs[0]
            .search
            .update(cx, |search, cx| search.set_value("ipv6", cx));
    });
    click_hosts(window, "proxy-hosts-export");
    assert!(window.did_prompt_for_new_path());
    window.simulate_new_path_selection(|_| Some(output.clone()));
    window.run_until_parked();
    let text = std::fs::read_to_string(output).unwrap();
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    assert_eq!(
        text,
        format!(
            "10.0.0.3\tapi.test{newline}10.0.0.2\tkeep.test{newline}127.0.0.1\talias.test{newline}::1\tipv6.test{newline}"
        )
    );
    assert_eq!(
        environment::HostMapping::parse_hosts(&text).unwrap(),
        draft.mappings
    );
    click_hosts(window, "proxy-hosts-import");
    proxy.update(window, |view, cx| {
        assert!(view.error.as_ref().unwrap().contains("第 2 行"));
        assert_eq!(view.profile_draft(0, cx).unwrap(), draft);
        view.save_proxy_profile(cx);
        assert!(view.error.is_none());
    });
    host.update(window, |host, _| {
        assert_eq!(
            host.workspace.storage.load().unwrap().proxies[0].settings,
            draft
        );
    });
}

#[gpui::test]
fn compact_proxy_layout_aligns_columns_and_switches_modes(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("layout.sqlite3")).unwrap(),
            cx,
        );
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "布局".into(),
            settings: environment::ProxySettings {
                built_in: true,
                mappings: vec![environment::HostMapping {
                    domain: "api.test".into(),
                    ip: "127.0.0.1".into(),
                }],
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    let row_id = proxy.read_with(window, |view, _| view.profile_inputs[0].mappings[0].id);
    let domain = window
        .debug_bounds(Box::leak(
            format!("proxy-domain-cell-{row_id}").into_boxed_str(),
        ))
        .unwrap();
    let ip = window
        .debug_bounds(Box::leak(
            format!("proxy-ip-cell-{row_id}").into_boxed_str(),
        ))
        .unwrap();
    assert!(domain.left() < ip.left());
    assert_eq!(domain.top(), ip.top());
    assert!(domain.size.width > ip.size.width);
    let domain_header = window.debug_bounds("table-header-cell-0").unwrap();
    let ip_header = window.debug_bounds("table-header-cell-1").unwrap();
    assert_eq!(domain.left(), domain_header.left() + px(8.));
    assert_eq!(ip.left(), ip_header.left() + px(8.));
    assert_eq!(domain.size.width, domain_header.size.width - px(16.));
    assert_eq!(ip.size.width, ip_header.size.width - px(16.));
    let content = window.debug_bounds("proxy-settings-content").unwrap();
    assert!(content.size.width <= px(1000.));
    let table = window.debug_bounds("proxy-mapping-table").unwrap();
    assert!(window.debug_bounds("table-add-row").unwrap().size.width <= table.size.width);
    assert!(
        window.debug_bounds("table-add-row").unwrap().size.width > table.size.width - px(4.)
    );
    assert!(window.debug_bounds("proxy-save").unwrap().top() > table.bottom());
    proxy.update(window, |view, cx| {
        view.profile_inputs[0].mappings = (0..60)
            .map(|index| view.mapping_input(&format!("host-{index}.test"), "127.0.0.1", cx))
            .collect();
        view.sync_proxy_table(0, cx);
    });
    reveal(window, "proxy-mapping-table");
    let table = window.debug_bounds("proxy-mapping-table").unwrap();
    assert!(table.size.height <= px(420.));
    let viewport = window.debug_bounds("table-body-scroll").unwrap();
    let header = window.debug_bounds("table-header").unwrap();
    window.simulate_event(gpui::ScrollWheelEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.))),
        ..Default::default()
    });
    let add = window.debug_bounds("table-add-row").unwrap();
    assert!(add.top() >= viewport.bottom() && add.bottom() <= table.bottom());
    assert_eq!(window.debug_bounds("table-header").unwrap(), header);
    // The rail jumps directly to the end, independent of estimated offscreen row heights.
    let rail = window.debug_bounds("table-scrollbar").unwrap();
    window.simulate_click(
        gpui::point(rail.center().x, rail.bottom() - px(2.)),
        gpui::Modifiers::default(),
    );
    let last_id = proxy.read_with(window, |view, _| {
        view.profile_inputs[0].mappings.last().unwrap().id
    });
    let domain = window
        .debug_bounds(Box::leak(
            format!("proxy-domain-cell-{last_id}").into_boxed_str(),
        ))
        .unwrap();
    let ip = window
        .debug_bounds(Box::leak(
            format!("proxy-ip-cell-{last_id}").into_boxed_str(),
        ))
        .unwrap();
    assert_eq!(
        domain.left(),
        window.debug_bounds("table-header-cell-0").unwrap().left() + px(8.)
    );
    assert_eq!(
        ip.left(),
        window.debug_bounds("table-header-cell-1").unwrap().left() + px(8.)
    );
    let mode = reveal(window, "environment-proxy-built-in");
    window.simulate_click(
        gpui::point(mode.right() - px(16.), mode.center().y),
        gpui::Modifiers::default(),
    );
    proxy.read_with(window, |view, _| {
        assert!(!view.profile_inputs[0].built_in)
    });
    assert!(window.debug_bounds("proxy-mapping-table").is_none());
}

#[gpui::test]
fn add_mapping_is_fixed_and_focuses_new_last_row_in_a_large_table(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("add-row.sqlite3")).unwrap(),
            cx,
        );
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "大量映射".into(),
            settings: environment::ProxySettings {
                built_in: true,
                mappings: (0..442)
                    .map(|index| environment::HostMapping {
                        domain: format!("host-{index}.test"),
                        ip: "127.0.0.1".into(),
                    })
                    .collect(),
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    reveal(window, "proxy-mapping-table");
    let add = window.debug_bounds("table-add-row").unwrap();
    let viewport = window.debug_bounds("table-body-scroll").unwrap();
    assert!(add.top() >= viewport.bottom());
    window.simulate_event(gpui::ScrollWheelEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-4000.))),
        ..Default::default()
    });
    assert_eq!(window.debug_bounds("table-add-row").unwrap(), add);
    window.simulate_click(add.center(), gpui::Modifiers::default());
    let (id, entry) = proxy.read_with(window, |view, _| {
        assert_eq!(view.profile_inputs[0].mappings.len(), 443);
        let row = view.profile_inputs[0].mappings.last().unwrap();
        (row.id, row.name.clone())
    });
    let last = window
        .debug_bounds(Box::leak(
            format!("proxy-domain-cell-{id}").into_boxed_str(),
        ))
        .unwrap();
    assert!(last.top() >= viewport.top() && last.bottom() <= viewport.bottom());
    assert_eq!(window.debug_bounds("table-add-row").unwrap(), add);
    window.update(|window, cx| assert!(entry.read(cx).focus_handle(cx).is_focused(window)));
    window.simulate_input("added.test");
    entry.read_with(window, |entry, _| assert_eq!(entry.value(), "added.test"));
}

#[gpui::test]
fn standard_table_add_and_delete_follow_proxy_and_row_identity(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("table.sqlite3")).unwrap(),
            cx,
        );
        for name in ["A", "B"] {
            host.workspace.proxies.push(environment::ProxyProfile {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.into(),
                settings: environment::ProxySettings {
                    built_in: true,
                    mappings: vec![environment::HostMapping {
                        domain: "api.test".into(),
                        ip: "127.0.0.1".into(),
                    }],
                    ..Default::default()
                },
            });
        }
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    let (table, row_id) = proxy.read_with(window, |view, _| {
        (
            view.profile_inputs[0].table.clone(),
            view.profile_inputs[0].mappings[0].id,
        )
    });
    proxy.update(window, |view, cx| {
        view.editing = 1;
        cx.notify();
    });
    table.update(window, |_, cx| cx.emit(TableEvent::AddRow));
    proxy.update(window, |view, cx| {
        assert_eq!(view.profile_inputs[0].mappings.len(), 2);
        assert_eq!(view.profile_inputs[1].mappings.len(), 1);
        view.editing = 0;
        cx.notify();
    });
    let bounds = window
        .debug_bounds(Box::leak(
            format!("proxy-mapping-delete-{row_id}").into_boxed_str(),
        ))
        .unwrap();
    window.simulate_mouse_move(bounds.center(), None, gpui::Modifiers::default());
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    proxy.read_with(window, |view, _| {
        assert_eq!(view.profile_inputs[0].mappings.len(), 2);
        assert_eq!(view.profile_inputs[0].delete_mapping, Some(row_id));
    });
    let cancel = window
        .debug_bounds(Box::leak(
            format!("proxy-mapping-delete-{row_id}-cancel").into_boxed_str(),
        ))
        .unwrap();
    window.simulate_click(cancel.center(), gpui::Modifiers::default());
    proxy.read_with(window, |view, _| {
        assert_eq!(view.profile_inputs[0].mappings.len(), 2)
    });
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    let confirm = window
        .debug_bounds(Box::leak(
            format!("proxy-mapping-delete-{row_id}-confirm").into_boxed_str(),
        ))
        .unwrap();
    window.simulate_click(confirm.center(), gpui::Modifiers::default());
    proxy.read_with(window, |view, _| {
        assert_eq!(view.profile_inputs[0].mappings.len(), 1);
        assert_ne!(view.profile_inputs[0].mappings[0].id, row_id);
        assert_eq!(view.profile_inputs[1].mappings.len(), 1);
    });
}

fn oauth_proxy_workspace(
    directory: &std::path::Path,
    cx: &mut Context<Workbench>,
) -> Workbench {
    let profile = environment::ProxyProfile {
        id: model::new_id(),
        name: "环境代理".into(),
        settings: environment::ProxySettings {
            enabled: true,
            built_in: true,
            ..Default::default()
        },
    };
    let other = environment::ProxyProfile {
        id: model::new_id(),
        name: "另一个代理".into(),
        settings: profile.settings.clone(),
    };
    let mut data = storage::Workspace::default();
    data.environments.push("Dev".into());
    let mut variables = EnvironmentVariables::default();
    variables.proxy_id = Some(profile.id.clone());
    data.variables.push(variables);
    data.proxies = vec![profile, other];
    data.selected_environment = 1;
    Workbench::with_workspace(
        storage::Store::open(&directory.join("proxy-oauth.sqlite3")).unwrap(),
        data,
        cx,
    )
}

#[gpui::test]
fn oauth_proxy_uses_environment_binding_and_reuses_running_listener(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let host = cx.new(|cx| oauth_proxy_workspace(directory.path(), cx));
    host.update(cx, |host, cx| {
        host.proxy.update(cx, |view, _| view.editing = 1);
        let port = host.prepare_oauth_proxy(1, directory.path(), cx).unwrap();
        assert_eq!(
            host.prepare_oauth_proxy(1, directory.path(), cx).unwrap(),
            port
        );
        {
            let proxy = host.proxy.read(cx);
            assert_eq!(proxy.editing, 1);
            assert_eq!(proxy.services.len(), 1);
            assert!(proxy.services.contains_key(&host.workspace.proxies[0].id));
        }
        host.workspace.proxies[0].settings.skip_tls_verification = true;
        assert!(
            host.prepare_oauth_proxy(1, directory.path(), cx)
                .unwrap_err()
                .contains("重新启动")
        );
    });
}

#[gpui::test]
fn oauth_proxy_browser_failure_cancels_authorization_and_releases_callback(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let host = cx.new(|cx| oauth_proxy_workspace(directory.path(), cx));
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let called = calls.clone();
    host.update(cx, |host, cx| {
        host.workspace
            .collections
            .push(RequestGroups::create_collection("API", &[]).unwrap());
        host.add_request(cx);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        host.oauth.update(cx, |view, cx| {
            view.load(
                oauth::Config {
                    client_id: "test-app".into(),
                    redirect_uri: format!("http://{address}/oauth/callback"),
                    manual_callback: false,
                    ..plugins::test_oauth_config()
                },
                cx,
            );
        });
        host.authentication.update(cx, |field, cx| {
            field.set_selected(Some("oauth2".into()), cx)
        });
        host.oauth_browser_opener = Some(std::rc::Rc::new(move |environment, url, _| {
            assert_eq!(environment, 1);
            assert!(url.starts_with("https://"));
            called.set(called.get() + 1);
            Err("代理浏览器启动失败".into())
        }));
        host.oauth_authorize(cx);
        assert_eq!(calls.get(), 1);
        assert!(host.oauth.read(cx).error.as_ref().unwrap().contains("代理浏览器"));
        assert!(host.oauth.read(cx).pending.is_none());
        assert!(!host.oauth.read(cx).is_busy());
        assert!(std::net::TcpListener::bind(address).is_ok());
        host.workspace.proxies[0].settings.enabled = false;
        host.open_oauth_browser("https://auth.example.test/authorize", cx)
            .unwrap();
        assert_eq!(calls.get(), 1);
    });
}

#[gpui::test]
fn proxy_listener_starts_on_configured_port_captures_and_stops_on_workspace_switch(
    cx: &mut gpui::TestAppContext,
) {
    use std::io::{Read, Write};
    let directory = tempfile::tempdir().unwrap();
    let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_port = origin.local_addr().unwrap().port();
    let origin_task = std::thread::spawn(move || {
        let (mut socket, _) = origin.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = socket.read(&mut request).unwrap();
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\ncaptured",
            )
            .unwrap();
    });
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&directory.path().join("listener.sqlite3")).unwrap(),
            cx,
        );
        host.workspace.proxies.push(environment::ProxyProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "端口测试".into(),
            settings: environment::ProxySettings {
                built_in: true,
                mappings: vec![environment::HostMapping {
                    domain: "captured.test".into(),
                    ip: "127.0.0.1".into(),
                }],
                ..Default::default()
            },
        });
        host.reset_proxy_profiles(cx);
        host.page = crate::Page::Proxies;
        host
    });
    let proxy = host.read_with(window, |host, _| host.proxy.clone());
    let (endpoint, port) = proxy.update(window, |view, cx| {
        assert!(view.services.is_empty());
        view.profile_inputs[0]
            .listener_port
            .update(cx, |entry, cx| entry.set_value("invalid", cx));
        assert!(view.start_proxy_service(cx).unwrap_err().contains("端口"));
        view.profile_inputs[0]
            .listener_port
            .update(cx, |entry, cx| entry.set_value("", cx));
        view.start_proxy_service(cx).unwrap();
        assert!(view.certificate_status.contains("SHA-256"));
        let service = &view.services[&view.profiles[0].id];
        assert_ne!(service.address.port(), 0);
        assert_eq!(view.profile_draft(0, cx).unwrap().listener.port, 0);
        assert!(service.address.ip().is_loopback());
        (service.endpoint(), service.address.port())
    });
    host.read_with(window, |host, cx| {
        let tasks = host.background_tasks(cx);
        assert!(tasks.iter().any(|task| task.id
            == format!("proxy:{}", host.workspace.proxies[0].id)
            && task.detail == endpoint));
    });
    let result = reqwest::blocking::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(endpoint).unwrap())
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap()
        .get(format!("http://captured.test:{origin_port}/test"))
        .send()
        .unwrap()
        .text()
        .unwrap();
    assert_eq!(result, "captured");
    origin_task.join().unwrap();
    proxy.update(window, |view, cx| {
        view.tab = 1;
        cx.notify();
    });
    assert!(window.debug_bounds("proxy-capture-page").is_some());
    assert!(window.debug_bounds("table-empty-state").is_none());
    let captures = proxy.read_with(window, |view, _| {
        view.captures[&view.profiles[0].id].clone()
    });
    assert_eq!(captures.summaries().len(), 1);
    let other = host.update(window, |host, _| {
        host.workspace
            .storage
            .create_workspace("另一工作区")
            .unwrap()
    });
    host.update(window, |host, cx| {
        host.switch_workspace(&other, cx).unwrap()
    });
    host.read_with(window, |host, cx| {
        assert!(host.proxy.read(cx).services.is_empty())
    });
    // Drop requests asynchronously on the proxy runtime; eventually no listener remains.
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}
