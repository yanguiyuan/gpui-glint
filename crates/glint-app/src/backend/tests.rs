    use super::*;
    use crate::catalog::catalog;

    #[test]
    fn outdated_build_tools_are_distinct_from_other_failures() {
        assert!(outdated_apple_tools(
            "Error: Your Xcode (26.6) at /Applications/Xcode.app is too outdated."
        ));
        assert!(outdated_apple_tools(
            "Error: Your Command Line Tools are too outdated."
        ));
        assert!(!outdated_apple_tools("Error: Connection timed out"));
    }

    #[test]
    fn parses_mise_brew_npm_and_winget_outdated() {
        let mise_json = r#"{
            "node": {"current": "22.12.0", "latest": "22.14.0"},
            "go": {"current": "1.24.3", "latest": "1.24.3"}
        }"#;
        let mise = parse_mise_outdated(mise_json);
        assert_eq!(mise.len(), 1);
        assert_eq!(
            mise.get(&(Manager::Mise, "node".into())).unwrap().latest,
            "22.14.0"
        );

        let brew_json = r#"{
            "formulae": [
                {"name": "sqlite", "installed_versions": ["3.54.1", "3.55.0"], "current_version": "3.56.0"}
            ],
            "casks": [
                {"name": "iterm2", "installed_versions": ["3.5.0"], "current_version": "3.5.10"}
            ]
        }"#;
        let brew = parse_brew_outdated(brew_json);
        assert_eq!(
            brew.get(&(Manager::Brew, "sqlite".into())).unwrap().latest,
            "3.56.0"
        );
        assert_eq!(
            brew.get(&(Manager::BrewCask, "iterm2".into()))
                .unwrap()
                .latest,
            "3.5.10"
        );

        let npm_json = r#"{
            "typescript": {"current": "5.6.0", "latest": "5.7.2"}
        }"#;
        let npm = parse_npm_outdated(npm_json);
        assert_eq!(
            npm.get(&(Manager::Npm, "typescript".into()))
                .unwrap()
                .latest,
            "5.7.2"
        );

        let winget_text = "\
Name     Id                  Version  Available Source
------------------------------------------------------
Node.js  OpenJS.NodeJS.LTS   22.11.0  22.14.0   winget
2 upgrades available.
";
        let winget = parse_winget_outdated(winget_text);
        assert_eq!(
            winget
                .get(&(Manager::WinGet, "openjs.nodejs.lts".into()))
                .unwrap()
                .latest,
            "22.14.0"
        );
    }

    #[test]
    fn discovers_extra_tools_leaves_filtering_and_ecosystems() {
        let known = catalog(vec![]);
        let mut inv = Inventory::with_test_snapshot(
            &[("custom-cli", vec!["1.0.0"])],
            &["sqlite", "node@20", "ripgrep", "my-formula", "openssl@3"],
            &["visual-studio-code"],
        );
        inv.brew_leaves.insert("my-formula".into());
        inv.registry.insert("terraform".into());
        inv.registry.insert("terragrunt".into());
        inv.registry.insert("terramate".into());
        inv.formulas = vec![
            ("sqlite".into(), "3.54.1 3.55.0".into()),
            ("node@20".into(), "20.18.0".into()),
            ("my-formula".into(), "0.2.0".into()),
            ("openssl@3".into(), "3.4.0".into()),
        ];
        inv.ecosystem_pkgs.push(EcosystemPkg {
            manager: Manager::Cargo,
            name: "agent-browser".into(),
            display_name: "agent-browser".into(),
            version: "0.19.0".into(),
            description: None,
            homepage: None,
            bins: vec!["agent-browser".into()],
            bin_path: None,
        });
        inv.paths.cargo = Some("/unused/cargo".into());

        let extras = inv.extra_tools(&known);
        assert!(extras.iter().any(|t| t.id == "custom-cli"));
        assert!(extras.iter().any(|t| t.name == "my-formula"));
        // Transitive library not in brew_leaves is hidden.
        assert!(!extras.iter().any(|t| t.name == "openssl@3"));
        assert!(
            extras
                .iter()
                .any(|t| t.name == "visual-studio-code" && t.is_cask)
        );
        assert!(
            extras
                .iter()
                .any(|t| t.id == "cargo:agent-browser" && t.category == Category::EcosystemTools)
        );
        assert!(!extras.iter().any(|t| t.name == "node@20"));
        assert!(!extras.iter().any(|t| t.name == "sqlite"));

        let mut all = known.clone();
        all.extend(extras);
        let rows = inv.rows(&all);
        let cargo_row = rows
            .iter()
            .find(|r| r.tool.id == "cargo:agent-browser")
            .unwrap();
        assert_eq!(
            Operation(cargo_row.clone(), Action::Remove).preview(),
            "cargo uninstall agent-browser"
        );
        assert_eq!(
            Operation(cargo_row.clone(), Action::Update).preview(),
            "cargo install agent-browser"
        );

        let reg = inv.search_registry("terra", &known, 10);
        assert_eq!(reg.len(), 2);
        assert!(reg.iter().any(|t| t.id == "terragrunt"));

        let mut prefs = HashMap::new();
        prefs.insert("cmake".into(), Manager::Brew);
        inv.registry.insert("cmake".into());
        let rows = inv.rows_with_prefs(&known, &prefs);
        let cmake = rows.iter().find(|r| r.tool.id == "cmake").unwrap();
        assert_eq!(cmake.manager, Manager::Brew);

        let sqlite = rows.iter().find(|r| r.tool.id == "sqlite").unwrap();
        assert_eq!(sqlite.old_versions, vec!["3.54.1"]);
        assert_eq!(sqlite.active_version(), Some("3.55.0"));
    }

    #[cfg(unix)]
    #[test]
    fn cancellable_execution_stops_running_process() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let brew = dir.path().join("brew");
        std::fs::write(&brew, "#!/bin/sh\necho started\nsleep 30\n").unwrap();
        std::fs::set_permissions(&brew, std::fs::Permissions::from_mode(0o700)).unwrap();
        let inv = Inventory {
            brew: Some(brew),
            formulas: vec![("sqlite".into(), "3.55.0".into())],
            ..Default::default()
        };
        let row = inv
            .rows(&catalog(vec![]))
            .into_iter()
            .find(|r| r.tool.id == "sqlite")
            .unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = async_channel::unbounded();
        let handle = std::thread::spawn(move || {
            inv.execute_cancellable(
                &Operation(row, Action::Update),
                tx,
                &Default::default(),
                cancel_bg,
            )
        });
        assert_eq!(rx.recv_blocking().unwrap(), "started");
        cancel.store(true, Ordering::Relaxed);
        let err = handle.join().unwrap().unwrap_err();
        assert_eq!(err, "已取消");
    }

    #[test]
    fn catalog_preserves_builtins_and_both_package_sources() {
        let plugin = |id: &str| crate::ManagedApp {
            winget: None,
            title: "Plugin".into(),
            tool: id.into(),
            plugin_id: "example".into(),
        };
        let tools = catalog(vec![plugin("node"), plugin("deno"), plugin("deno")]);
        assert_eq!(tools.len(), BUILTINS.len() + 1);
        let mut inv = Inventory::default();
        inv.mise = Some("/unused/mise".into());
        inv.registry.extend(["node".into(), "deno".into()]);
        inv.global.insert(
            "node".into(),
            vec![Version {
                version: "22.1.0".into(),
                installed: true,
                requested_version: None,
            }],
        );
        inv.formulas.push(("node@20".into(), "20.0.0".into()));
        let rows = inv.rows(&tools);
        let node: Vec<_> = rows
            .iter()
            .filter(|row| row.tool.name == "Node.js")
            .collect();
        assert_eq!(node.len(), 2);
        assert_eq!(
            Operation(node[0].clone(), Action::Remove).preview(),
            "mise uninstall node@22.1.0\nmise unuse --global --no-prune node"
        );
        assert_eq!(
            Operation(node[1].clone(), Action::Update).preview(),
            "brew upgrade --formula node@20"
        );
        let deno = rows.last().unwrap();
        assert!(deno.available);
        assert_eq!(
            Operation(deno.clone(), Action::Install).preview(),
            "mise install deno@latest\nmise use --global deno@latest"
        );
        let (tx, _) = async_channel::unbounded();
        inv.global.clear();
        assert!(
            inv.execute(
                &Operation(node[0].clone(), Action::Remove),
                tx,
                &Default::default()
            )
            .unwrap_err()
            .contains("已变化")
        );
    }

    #[test]
    fn windows_inventory_targets_exact_packages() {
        let tools = catalog(vec![crate::ManagedApp {
            tool: "deno".into(),
            title: "Deno".into(),
            plugin_id: "example".into(),
            winget: Some("DenoLand.Deno".into()),
        }]);
        let mut inv = Inventory::default();
        inv.winget = Some("winget.exe".into());
        inv.packages = parse_packages(concat!(
            "\u{feff}",
            r#"{"Sources":[{"Packages":[
            {"PackageIdentifier":"OpenJS.NodeJS","Version":"23"},
            {"PackageIdentifier":"openjs.nodejs.lts","Version":"22"},
            {"PackageIdentifier":"Python.Python.3.12"}
        ]}]}"#
        ))
        .unwrap();
        let rows = inv.rows(&tools);
        assert!(
            rows.iter()
                .all(|r| r.available && r.manager == Manager::WinGet)
        );
        assert_eq!(rows.len(), BUILTINS.len() + 2);
        let find = |pkg: &str| rows.iter().find(|r| r.package == pkg).unwrap().clone();
        assert_eq!(find("OpenJS.NodeJS.LTS").version.as_deref(), Some("22"));
        assert_eq!(find("OpenJS.NodeJS").version.as_deref(), Some("23"));
        assert_eq!(
            find("Python.Python.3.12").version.as_deref(),
            Some("已安装")
        );
        for (pkg, action, verb) in [
            ("OpenJS.NodeJS", Action::Update, "upgrade"),
            ("Python.Python.3.12", Action::Remove, "uninstall"),
            ("DenoLand.Deno", Action::Install, "install"),
        ] {
            assert_eq!(
                Operation(find(pkg), action).preview(),
                format!("winget {verb} --id {pkg} --exact --source winget --disable-interactivity")
            );
        }
        assert!(parse_packages("{}").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn independent_packages_run_concurrently_with_separate_logs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let brew = dir.path().join("brew");
        // Neither process can succeed unless its peer also started.
        std::fs::write(
            &brew,
            r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
echo "$3"
touch "$3"
case "$3" in node) other=node@20 ;; node@20) other=node ;; *) exit 2 ;; esac
for i in $(seq 1 100); do
  if test -f "$other"; then exit 0; fi
  sleep 0.03
done
exit 3
"#,
        )
        .unwrap();
        std::fs::set_permissions(&brew, std::fs::Permissions::from_mode(0o700)).unwrap();
        let inv = Inventory {
            brew: Some(brew),
            formulas: vec![
                ("node".into(), "24".into()),
                ("node@20".into(), "20".into()),
            ],
            ..Default::default()
        };
        let rows: Vec<_> = inv
            .rows(&catalog(vec![]))
            .into_iter()
            .filter(|r| r.tool.id == "node")
            .collect();
        assert_eq!(rows.len(), 2);
        std::thread::scope(|scope| {
            for row in rows {
                let inv = &inv;
                scope.spawn(move || {
                    let (tx, rx) = async_channel::unbounded();
                    inv.execute(
                        &Operation(row.clone(), Action::Update),
                        tx,
                        &Default::default(),
                    )
                    .unwrap();
                    assert_eq!(rx.try_recv().unwrap(), row.package);
                    assert!(rx.try_recv().is_err());
                });
            }
        });
    }

    #[test]
    fn mise_operations_preserve_other_version_requests() {
        let mut inv = Inventory::default();
        inv.mise = Some("mise".into());
        inv.registry.insert("node".into());
        inv.global.insert(
            "node".into(),
            vec![
                Version {
                    version: "22.1.0".into(),
                    installed: true,
                    requested_version: Some("22".into()),
                },
                Version {
                    version: "20.1.0".into(),
                    installed: true,
                    requested_version: Some("20".into()),
                },
            ],
        );
        let rows: Vec<_> = inv
            .rows(&catalog(vec![]))
            .into_iter()
            .filter(|r| r.tool.id == "node")
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.available));
        assert!(!rows[0].same_target(&rows[1]));
        assert!(rows[0].same_target(&rows[0]));
        assert_eq!(
            Operation(rows[1].clone(), Action::Remove).preview(),
            "mise use --global node@22\nmise uninstall node@20.1.0"
        );
        assert_eq!(
            Operation(rows[0].clone(), Action::Update).preview(),
            "mise install node@latest\nmise use --global node@latest node@20"
        );
    }

    #[gpui::test]
    fn plugin_tools_filter_and_cancel_without_changes(cx: &mut gpui::TestAppContext) {
        use crate::Applications;
        use gpui::{IntoElement, px, size};
        let mut inventory = Inventory::default();
        inventory.mise = Some("/unused/mise".into());
        inventory.registry.extend(["deno".into(), "node".into()]);
        inventory.global.insert(
            "node".into(),
            vec![Version {
                version: "22.1.0".into(),
                installed: true,
                requested_version: None,
            }],
        );
        inventory.formulas.push(("node@20".into(), "20.1.0".into()));
        let (page, window) = cx.add_window_view(|_, cx| {
            Applications::with_inventory(
                std::rc::Rc::new(|slots| {
                    gpui_glint::components::AppLayout::from_slots(slots).into_any_element()
                }),
                gpui_glint::theme::ThemePreset::JetBrainsLight,
                vec![crate::ManagedApp {
                    winget: None,
                    title: "Deno".into(),
                    tool: "deno".into(),
                    plugin_id: "example".into(),
                }],
                inventory,
                cx,
            )
        });
        window.simulate_resize(size(px(460.), px(640.)));
        window.run_until_parked();
        let remove = window.debug_bounds("apps-mise-node-卸载").unwrap();
        assert!(remove.right() <= px(460.));
        let brew = window.debug_bounds("apps-Homebrew-node@20-更新").unwrap();
        assert!(brew.right() <= px(460.) && brew.top() > remove.top());
        window.simulate_click(remove.center(), Default::default());
        window.run_until_parked();
        let cancel = window.debug_bounds("apps-cancel").unwrap();
        window.simulate_click(cancel.center(), Default::default());
        page.update_in(window, |page, _, cx| {
            assert!(page.pending.is_none() && page.jobs.is_empty());
            page.search
                .update(cx, |field, cx| field.set_value("20.1.0", cx));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("apps-mise-node-卸载").is_some());
        page.update_in(window, |page, _, cx| {
            page.tools = page.tools.clone();
            let row = page
                .inventory
                .rows(&page.tools)
                .into_iter()
                .find(|r| r.tool.id == "node")
                .unwrap();
            page.jobs
                .push(crate::Job::new_operation(1, Operation(row, Action::Update)));
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("apps-mise-node-卸载").is_none());
        let update = window.debug_bounds("apps-Homebrew-node@20-更新").unwrap();
        window.simulate_click(update.center(), Default::default());
        page.update_in(window, |page, _, cx| {
            assert_eq!(page.pending.take().unwrap().0.manager, Manager::Brew);
            page.search
                .update(cx, |field, cx| field.set_value("deno", cx));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("apps-mise-node-卸载").is_none());
        let install = window.debug_bounds("apps-mise-deno-安装").unwrap();
        window.simulate_click(install.center(), Default::default());
        page.update_in(window, |page, _, cx| {
            assert_eq!(page.pending.as_ref().unwrap().1, Action::Install);
            page.sync_plugins(vec![], cx);
            assert!(page.pending.is_none());
        });
        window.run_until_parked();
        assert!(window.debug_bounds("apps-mise-deno-安装").is_none());
    }

    #[gpui::test]
    fn wide_layout_sidebar_inspector_and_doctor(cx: &mut gpui::TestAppContext) {
        use crate::{Applications, NavView};
        use gpui::{IntoElement, px, size};
        let mut inventory = Inventory::with_test_snapshot(
            &[("node", vec!["22.12.0"]), ("python", vec!["3.13.0"])],
            &["sqlite"],
            &["iterm2"],
        );
        inventory.outdated.insert(
            (Manager::Mise, "node".into()),
            OutdatedInfo {
                current: "22.12.0".into(),
                latest: "22.14.0".into(),
            },
        );
        inventory.formulas = vec![("sqlite".into(), "3.54.1 3.55.0".into())];
        let (page, window) = cx.add_window_view(|_, cx| {
            Applications::with_inventory(
                std::rc::Rc::new(|slots| {
                    gpui_glint::components::AppLayout::from_slots(slots).into_any_element()
                }),
                gpui_glint::theme::ThemePreset::JetBrainsLight,
                vec![],
                inventory,
                cx,
            )
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        window.run_until_parked();
        assert!(window.debug_bounds("apps-sidebar").is_some());
        assert!(window.debug_bounds("apps-batch-update").is_some());

        // Switch to Outdated view
        let outdated_nav = window.debug_bounds("apps-nav-outdated").unwrap();
        window.simulate_click(outdated_nav.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("apps-mise-node-更新").is_some());
        assert!(window.debug_bounds("apps-mise-python-卸载").is_none());

        // Click row body to open detail inspector
        let node_row = window.debug_bounds("apps-row-node").unwrap();
        window.simulate_click(node_row.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("apps-detail-panel").is_some());

        // Switch to Doctor view
        let doctor_nav = window.debug_bounds("apps-nav-doctor").unwrap();
        window.simulate_click(doctor_nav.center(), Default::default());
        window.run_until_parked();
        page.update_in(window, |p, _, _| assert_eq!(p.nav_view, NavView::Doctor));
        assert!(window.debug_bounds("apps-doctor-view").is_some());

        // Switch to Workspace view
        let ws_nav = window.debug_bounds("apps-nav-workspace").unwrap();
        window.simulate_click(ws_nav.center(), Default::default());
        window.run_until_parked();
        page.update_in(window, |p, _, _| assert_eq!(p.nav_view, NavView::Workspace));
    }

    #[gpui::test]
    fn virtual_list_renders_only_visible_window_for_large_catalog(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::Applications;
        use gpui::{IntoElement, px, size};
        let mut inventory = Inventory::with_test_versions(&[("node", vec!["22.14.0"])]);
        inventory.paths.cargo = Some("/unused/cargo".into());
        for i in 0..250 {
            let name = format!("tool-{i:03}");
            inventory.ecosystem_pkgs.push(EcosystemPkg {
                manager: Manager::Cargo,
                display_name: name.clone(),
                name,
                version: "1.0.0".into(),
                description: None,
                homepage: None,
                bins: Vec::new(),
                bin_path: None,
            });
        }
        let (page, window) = cx.add_window_view(|_, cx| {
            Applications::with_inventory(
                std::rc::Rc::new(|slots| {
                    gpui_glint::components::AppLayout::from_slots(slots).into_any_element()
                }),
                gpui_glint::theme::ThemePreset::JetBrainsLight,
                vec![],
                inventory,
                cx,
            )
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        window.run_until_parked();

        // Full catalog is present without pagination truncation.
        page.update_in(window, |p, _, _| assert!(p.visible_items.len() >= 250));
        // Top rows are rendered while far-off rows are virtualized away.
        assert!(window.debug_bounds("apps-row-python").is_some());
        assert!(window.debug_bounds("apps-row-cargo:tool-249").is_none());

        // Searching brings the distant item into view immediately.
        page.update_in(window, |p, _, cx| {
            p.search
                .update(cx, |field, cx| field.set_value("tool-249", cx));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("apps-row-cargo:tool-249").is_some());
    }

    #[test]
    fn validates_tap_names_and_parses_mas_flatpak_outdated() {
        assert_eq!(validate_tap_name("oven-sh/tap").unwrap(), "oven-sh/tap");
        assert!(validate_tap_name("--help").is_err());
        assert!(validate_tap_name("invalid").is_err());
        assert!(validate_tap_name("a/b/c").is_err());

        let mas = parse_mas_outdated("497799835 Xcode (16.1 -> 16.2)\n");
        assert_eq!(
            mas.get(&(Manager::Mas, "497799835".into()))
                .unwrap()
                .latest,
            "16.2"
        );
        let fp = parse_flatpak_outdated("org.mozilla.firefox\t135.0\n");
        assert_eq!(
            fp.get(&(Manager::Flatpak, "org.mozilla.firefox".into()))
                .unwrap()
                .latest,
            "135.0"
        );

        let inv = Inventory::with_test_snapshot(&[], &[], &["zed"]);
        let entry = crate::store::curated_entries()
            .into_iter()
            .find(|e| e.token == "zed")
            .unwrap();
        let row = inv.resolve_store_entry(&entry);
        if cfg!(target_os = "macos") {
            assert_eq!(row.manager, Manager::BrewCask);
            assert_eq!(row.version.as_deref(), Some("1.0.0"));
            assert!(row.available);
        }
    }

    #[gpui::test]
    fn store_and_sources_views_work_with_virtual_list(cx: &mut gpui::TestAppContext) {
        use crate::{Applications, NavView};
        use gpui::{IntoElement, px, size};
        let inventory = Inventory::with_test_snapshot(&[], &["sqlite"], &["zed"]);
        let (page, window) = cx.add_window_view(|_, cx| {
            Applications::with_inventory(
                std::rc::Rc::new(|slots| {
                    gpui_glint::components::AppLayout::from_slots(slots).into_any_element()
                }),
                gpui_glint::theme::ThemePreset::JetBrainsLight,
                vec![],
                inventory,
                cx,
            )
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        window.run_until_parked();

        // Switch to Store view
        let store_nav = window.debug_bounds("apps-nav-store").unwrap();
        window.simulate_click(store_nav.center(), Default::default());
        window.run_until_parked();
        page.update_in(window, |p, _, _| {
            assert_eq!(p.nav_view, NavView::Store);
            assert!(!p.visible_items.is_empty());
        });
        assert!(window.debug_bounds("apps-store-row-curated:zed").is_some());

        // Switch to Sources view
        let src_nav = window.debug_bounds("apps-nav-sources").unwrap();
        window.simulate_click(src_nav.center(), Default::default());
        window.run_until_parked();
        page.update_in(window, |p, _, _| assert_eq!(p.nav_view, NavView::Sources));
        assert!(window.debug_bounds("apps-sources-view").is_some());
    }

    #[test]
    fn brew_multi_version_picks_highest_or_opt_symlink() {
        // Unsorted `brew list --versions` output (matches real Homebrew output).
        let (active, old) = resolve_brew_versions(None, "node", "26.15.1_2 23.11.0");
        assert_eq!(active, "26.15.1_2");
        assert_eq!(old, vec!["23.11.0"]);

        let (active, old) = resolve_brew_versions(None, "sqlite", "3.54.1 3.55.0 3.9.0");
        assert_eq!(active, "3.55.0");
        assert_eq!(old, vec!["3.54.1", "3.9.0"]);

        assert_eq!(
            compare_version_str("26.15.1_2", "26.15.1"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_version_str("3.10.0", "3.9.0"),
            std::cmp::Ordering::Greater
        );

        #[cfg(unix)]
        {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            let opt = dir.path().join("opt");
            let cellar = dir.path().join("Cellar/node/23.11.0");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::create_dir_all(&opt).unwrap();
            std::fs::create_dir_all(&cellar).unwrap();
            std::os::unix::fs::symlink("../Cellar/node/23.11.0", opt.join("node")).unwrap();
            let brew = bin.join("brew");
            let (active, old) = resolve_brew_versions(Some(&brew), "node", "26.15.1_2 23.11.0");
            assert_eq!(active, "23.11.0");
            assert_eq!(old, vec!["26.15.1_2"]);
        }
    }

#[test]
#[ignore = "requires an isolated mise home and downloads Bun"]
fn isolated_mise_lifecycle() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert!(
        home.canonicalize()
            .unwrap()
            .starts_with(std::env::temp_dir().canonicalize().unwrap())
    );
    assert_eq!(
        std::env::var_os("MISE_DATA_DIR").unwrap(),
        home.join("data")
    );
    assert_eq!(
        std::env::var_os("MISE_GLOBAL_CONFIG_FILE").unwrap(),
        home.join("config/config.toml")
    );
    let tools = crate::catalog::catalog(vec![]);
    let bun = |inventory: &Inventory| {
        inventory
            .rows(&tools)
            .into_iter()
            .find(|r| r.tool.id == "bun" && r.manager == Manager::Mise)
            .unwrap()
    };
    for action in [Action::Install, Action::Update, Action::Remove] {
        let inventory = Inventory::scan();
        assert!(inventory.warnings.is_empty(), "{:?}", inventory.warnings);
        let row = bun(&inventory);
        assert_eq!(row.version.is_none(), action == Action::Install);
        let (tx, rx) = async_channel::unbounded();
        let result = inventory.execute(&Operation(row, action), tx, &crate::proxy::Proxy::detect());
        let output: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(result.is_ok(), "{result:?} {output:?}");
        assert!(!output.is_empty());
    }
    assert!(bun(&Inventory::scan()).version.is_none());
}
