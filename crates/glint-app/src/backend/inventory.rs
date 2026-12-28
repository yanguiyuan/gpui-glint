use super::*;

impl Inventory {
    pub fn scan() -> Self {
        let mut inv = Self::default();
        let home = gpui_glint::paths::home_dir();
        let path_idx = PathIndex::build(home.as_deref());

        inv.mise_shims_in_path =
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|p| {
                let s = p.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
                s.contains("mise/shims") || s.contains(".mise/shims")
            });

        let mise_bin = path_idx.find("mise");
        let brew_bin = path_idx.find("brew");
        let winget_bin = if cfg!(windows) {
            path_idx.find("winget")
        } else {
            None
        };
        let scoop_bin = if cfg!(windows) {
            path_idx.find("scoop")
        } else {
            None
        };
        let flatpak_bin = if cfg!(target_os = "linux") {
            path_idx.find("flatpak")
        } else {
            None
        };
        let mas_bin = if cfg!(target_os = "macos") {
            path_idx.find("mas")
        } else {
            None
        };
        let npm_bin = path_idx.find("npm");
        let pnpm_bin = path_idx.find("pnpm");
        let bun_bin = path_idx.find("bun");
        let cargo_bin = path_idx.find("cargo");
        let uv_bin = path_idx.find("uv");
        let pipx_bin = path_idx.find("pipx");
        let go_bin = path_idx.find("go");

        inv.paths = ManagerPaths {
            mise: mise_bin.clone(),
            brew: brew_bin.clone(),
            winget: winget_bin.clone(),
            scoop: scoop_bin,
            flatpak: flatpak_bin.clone(),
            mas: mas_bin.clone(),
            npm: npm_bin.clone(),
            pnpm: pnpm_bin,
            bun: bun_bin,
            cargo: cargo_bin,
            uv: uv_bin,
            pipx: pipx_bin,
            go: go_bin.clone(),
        };

        // Resolve builtin executable paths immediately via single-pass PathIndex.
        for &(id, _, exe, _, _, _, _, _) in BUILTINS {
            let exe = if cfg!(windows) && id == "python" {
                "python"
            } else {
                exe
            };
            if let Some(path) = path_idx.resolve_path(exe) {
                let origin = classify_binary(&path);
                inv.resolved_bins.insert(
                    id.into(),
                    ResolvedBinary {
                        path: path.clone(),
                        origin,
                    },
                );
                inv.external.insert(id.into(), path);
            } else if let Some(path) = path_idx.find(exe) {
                inv.external.insert(id.into(), path);
            }
        }

        // Parallelize independent manager scans via std::thread::scope!
        std::thread::scope(|s| {
            let mise_task = s.spawn(|| {
                let path = mise_bin.as_deref()?;
                let ver = read(path, &["--version"])
                    .ok()
                    .and_then(parse_first_line)
                    .map(|v| first_match_version(&v));
                let res = (|| {
                    let json = read(path, &["ls", "--global", "--json"])?;
                    let global: HashMap<String, Vec<Version>> =
                        serde_json::from_str(&json).map_err(|e| e.to_string())?;
                    let all_mise: HashMap<String, Vec<Version>> = read(path, &["ls", "--json"])
                        .ok()
                        .and_then(|j| serde_json::from_str(&j).ok())
                        .unwrap_or_default();
                    let registry = cached_mise_registry(path)?;
                    Ok::<_, String>((global, all_mise, registry))
                })();
                Some((path.to_path_buf(), ver, res))
            });

            let brew_task = s.spawn(|| {
                let path = brew_bin.as_deref()?;
                let ver = read(path, &["--version"])
                    .ok()
                    .and_then(parse_first_line)
                    .map(|v| first_match_version(&v));
                let res = std::thread::scope(|bs| {
                    let f = bs.spawn(|| read(path, &["list", "--formula", "--versions"]));
                    let c = bs.spawn(|| read(path, &["list", "--cask", "--versions"]));
                    let l = bs.spawn(|| read(path, &["leaves"]));
                    let t = bs.spawn(|| read(path, &["tap"]));
                    let formulas = f.join().ok().transpose()?;
                    let casks = c
                        .join()
                        .ok()
                        .and_then(Result::ok)
                        .map(|d| parse_brew_versions(&d))
                        .unwrap_or_default();
                    let leaves: HashSet<String> = l
                        .join()
                        .ok()
                        .and_then(Result::ok)
                        .map(|d| {
                            d.lines()
                                .map(str::trim)
                                .filter(|line| !line.is_empty())
                                .map(String::from)
                                .collect()
                        })
                        .unwrap_or_default();
                    let taps: Vec<String> = t
                        .join()
                        .ok()
                        .and_then(Result::ok)
                        .map(|d| {
                            d.lines()
                                .map(str::trim)
                                .filter(|line| !line.is_empty())
                                .map(String::from)
                                .collect()
                        })
                        .unwrap_or_default();
                    Ok::<_, String>((
                        formulas.map(|d| parse_brew_versions(&d)).unwrap_or_default(),
                        casks,
                        leaves,
                        taps,
                    ))
                });
                Some((path.to_path_buf(), ver, res))
            });

            let eco_task = s.spawn(|| {
                let mut list = home
                    .as_deref()
                    .map(|h| {
                        ecosystems::scan_all_ecosystems(h, npm_bin.as_deref(), go_bin.as_deref())
                    })
                    .unwrap_or_default();
                if let Some(fp) = flatpak_bin.as_deref()
                    && let Ok(out) = read(
                        fp,
                        &["list", "--app", "--columns=application,name,version,origin"],
                    )
                {
                    list.extend(ecosystems::parse_flatpak_list(&out));
                }
                if let Some(mas) = mas_bin.as_deref()
                    && let Ok(out) = read(mas, &["list"])
                {
                    list.extend(ecosystems::parse_mas_list(&out));
                }
                list
            });

            #[cfg(target_os = "macos")]
            let apple_task = s.spawn(|| {
                let xcode = read(
                    Path::new("/usr/bin/plutil"),
                    &[
                        "-extract",
                        "CFBundleShortVersionString",
                        "raw",
                        "/Applications/Xcode.app/Contents/Info.plist",
                    ],
                )
                .ok()
                .map(|v| v.trim().to_string());
                let clt = read(
                    Path::new("/usr/sbin/pkgutil"),
                    &["--pkg-info", "com.apple.pkg.CLTools_Executables"],
                )
                .ok()
                .and_then(|s| {
                    s.lines().find_map(|l| {
                        l.strip_prefix("version: ")
                            .map(|v| v.split('.').take(3).collect::<Vec<_>>().join("."))
                    })
                });
                [xcode, clt]
            });

            #[cfg(windows)]
            let winget_task = s.spawn(|| {
                let path = winget_bin.as_deref()?;
                let ver = read(path, &["--version"]).ok().and_then(parse_first_line);
                let res = export_packages(path);
                Some((path.to_path_buf(), ver, res))
            });

            if let Ok(Some((path, ver, res))) = mise_task.join() {
                inv.mise_version = ver;
                match res {
                    Ok((global, all_mise, registry)) => {
                        inv.global = global;
                        inv.all_mise = all_mise;
                        inv.registry = registry;
                        inv.mise = Some(path);
                    }
                    Err(e) => inv.warnings.push(format!("mise 检测失败 · {e}")),
                }
            }
            if let Ok(Some((path, ver, res))) = brew_task.join() {
                inv.brew_version = ver;
                match res {
                    Ok((formulas, casks, leaves, taps)) => {
                        inv.formulas = formulas;
                        inv.casks = casks;
                        inv.brew_leaves = leaves;
                        inv.brew_taps = taps;
                        inv.brew = Some(path);
                    }
                    Err(e) => inv.warnings.push(format!("Homebrew 检测失败 · {e}")),
                }
            }
            if let Ok(pkgs) = eco_task.join() {
                inv.ecosystem_pkgs = pkgs;
            }
            #[cfg(target_os = "macos")]
            if let Ok(apple) = apple_task.join() {
                inv.apple_versions = apple;
            }
            #[cfg(windows)]
            if let Ok(Some((path, ver, res))) = winget_task.join() {
                inv.winget_version = ver;
                match res {
                    Ok(packages) => {
                        inv.packages = packages;
                        inv.winget = Some(path);
                    }
                    Err(e) => inv.warnings.push(format!("WinGet 检测失败 · {e}")),
                }
            }
        });

        inv
    }

    pub fn has_winget(&self) -> bool {
        self.winget.is_some()
    }

    pub fn has_mise(&self) -> bool {
        self.mise.is_some()
    }

    pub fn has_brew(&self) -> bool {
        self.brew.is_some()
    }

    pub fn manager_path(&self, manager: Manager) -> Option<&Path> {
        self.paths.get(manager).or_else(|| match manager {
            Manager::Mise => self.mise.as_deref(),
            Manager::Brew | Manager::BrewCask => self.brew.as_deref(),
            Manager::WinGet => self.winget.as_deref(),
            _ => None,
        })
    }

    pub fn mise_path(&self) -> Option<&Path> {
        self.mise.as_deref()
    }

    pub fn brew_path(&self) -> Option<&Path> {
        self.brew.as_deref()
    }

    pub fn winget_path(&self) -> Option<&Path> {
        self.winget.as_deref()
    }

    pub fn with_outdated(&self, outdated: HashMap<(Manager, String), OutdatedInfo>) -> Self {
        Self {
            winget: self.winget.clone(),
            packages: self.packages.clone(),
            mise: self.mise.clone(),
            brew: self.brew.clone(),
            paths: self.paths.clone(),
            mise_version: self.mise_version.clone(),
            brew_version: self.brew_version.clone(),
            winget_version: self.winget_version.clone(),
            mise_shims_in_path: self.mise_shims_in_path,
            registry: self.registry.clone(),
            global: self
                .global
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.iter()
                            .map(|ver| Version {
                                version: ver.version.clone(),
                                installed: ver.installed,
                                requested_version: ver.requested_version.clone(),
                            })
                            .collect(),
                    )
                })
                .collect(),
            all_mise: self
                .all_mise
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.iter()
                            .map(|ver| Version {
                                version: ver.version.clone(),
                                installed: ver.installed,
                                requested_version: ver.requested_version.clone(),
                            })
                            .collect(),
                    )
                })
                .collect(),
            formulas: self.formulas.clone(),
            casks: self.casks.clone(),
            brew_leaves: self.brew_leaves.clone(),
            brew_taps: self.brew_taps.clone(),
            ecosystem_pkgs: self.ecosystem_pkgs.clone(),
            outdated,
            warnings: self.warnings.clone(),
            #[cfg(target_os = "macos")]
            apple_versions: self.apple_versions.clone(),
            external: self.external.clone(),
            resolved_bins: self.resolved_bins.clone(),
        }
    }

    pub fn formula_names(&self) -> Vec<String> {
        self.formulas.iter().map(|(k, _)| k.clone()).collect()
    }

    pub fn cask_names(&self) -> Vec<String> {
        self.casks.iter().map(|(k, _)| k.clone()).collect()
    }

    pub fn ecosystem_count(&self, manager: Manager) -> usize {
        self.ecosystem_pkgs
            .iter()
            .filter(|p| p.manager == manager)
            .count()
    }

    pub fn mise_global_specs(&self) -> Vec<(String, Vec<String>)> {
        self.global
            .iter()
            .filter_map(|(tool, versions)| {
                let specs: Vec<String> = versions
                    .iter()
                    .filter(|v| v.installed)
                    .map(|v| {
                        v.requested_version
                            .clone()
                            .unwrap_or_else(|| v.version.clone())
                    })
                    .collect();
                (!specs.is_empty()).then(|| (tool.clone(), specs))
            })
            .collect()
    }

    pub fn installed_versions_for_tool(&self, tool_id: &str) -> Vec<String> {
        let mut out = Vec::new();
        for map in [&self.global, &self.all_mise] {
            if let Some(versions) = map.get(tool_id) {
                for v in versions.iter().filter(|v| v.installed) {
                    if !out.contains(&v.version) {
                        out.push(v.version.clone());
                    }
                }
            }
        }
        if let Some((_, _, _, brew, _, _, _, _)) =
            BUILTINS.iter().find(|entry| entry.0 == tool_id)
            && !brew.is_empty()
        {
            for (formula, ver) in &self.formulas {
                if formula_matches_base(formula, brew) {
                    let mut parts: Vec<&str> = ver.split_whitespace().collect();
                    parts.sort_by(|a, b| compare_version_str(b, a));
                    for part in parts {
                        if !out.iter().any(|existing| existing == part) {
                            out.push(part.to_string());
                        }
                    }
                }
            }
        }
        if let Some(entry) = BUILTINS.iter().find(|entry| entry.0 == tool_id) {
            let temp = Tool {
                id: entry.0.into(),
                name: entry.1.into(),
                description: String::new(),
                category: entry.5,
                homepage: None,
                executable: Some(entry.2.into()),
                plugin: None,
                winget: Some(entry.4.into()),
                brew: (!entry.3.is_empty()).then_some(entry.3.into()),
                is_cask: false,
                is_extra: false,
            };
            for pkg in windows_packages(&temp) {
                if let Some(ver) = self.packages.get(&pkg.to_ascii_lowercase())
                    && !out.contains(ver)
                {
                    out.push(ver.clone());
                }
            }
        }
        out
    }

    pub fn available_managers_for(&self, tool: &Tool) -> Vec<(Manager, String)> {
        let mut list = Vec::new();
        if tool.is_cask {
            if self.has_brew() {
                let pkg = tool.brew.as_deref().unwrap_or(&tool.id);
                list.push((Manager::BrewCask, pkg.to_string()));
            }
            return list;
        }
        if tool.category == Category::EcosystemTools
            && let Some((tag, pkg)) = tool.id.split_once(':')
            && let Some(mgr) = Manager::from_short_tag(tag)
        {
            list.push((mgr, pkg.to_string()));
            return list;
        }
        if self.has_mise() && self.registry.contains(&tool.id) {
            list.push((Manager::Mise, tool.id.clone()));
        }
        if self.has_brew()
            && let Some(formula) = &tool.brew
        {
            list.push((Manager::Brew, formula.clone()));
        }
        if self.has_winget()
            && let Some(pkg) = &tool.winget
        {
            list.push((Manager::WinGet, pkg.clone()));
        }
        list
    }

    pub fn rows(&self, tools: &[Tool]) -> Vec<Row> {
        self.rows_with_prefs(tools, &HashMap::new())
    }

    pub fn rows_with_prefs(
        &self,
        tools: &[Tool],
        preferred: &HashMap<String, Manager>,
    ) -> Vec<Row> {
        let eco_map: HashMap<(Manager, &str), &EcosystemPkg> = self
            .ecosystem_pkgs
            .iter()
            .map(|p| ((p.manager, p.name.as_str()), p))
            .collect();
        let mut rows = Vec::new();
        for tool in tools {
            let id = tool.id.as_str();
            let start = rows.len();

            if tool.category == Category::EcosystemTools
                && let Some((tag, pkg_name)) = id.split_once(':')
                && let Some(mgr) = Manager::from_short_tag(tag)
            {
                let pkg = eco_map.get(&(mgr, pkg_name)).copied();
                let outdated = self
                    .outdated
                    .get(&(mgr, pkg_name.to_string()))
                    .map(|info| info.latest.clone());
                let available = if mgr == Manager::Go && pkg.is_some_and(|p| p.bin_path.is_some()) {
                    true
                } else {
                    self.manager_path(mgr).is_some()
                };
                rows.push(Row {
                    tool: tool.clone(),
                    manager: mgr,
                    package: pkg_name.to_string(),
                    version: pkg.map(|p| p.version.clone()),
                    active_ver: None,
                    outdated,
                    old_versions: Vec::new(),
                    local_versions: Vec::new(),
                    available,
                    mise_slots: Vec::new(),
                    bin_path: pkg.and_then(|p| p.bin_path.clone()),
                });
                continue;
            }

            if tool.is_cask {
                let pkg = tool.brew.as_deref().unwrap_or(id);
                for (cask, version) in &self.casks {
                    if cask == pkg {
                        let outdated = self
                            .outdated
                            .get(&(Manager::BrewCask, cask.clone()))
                            .map(|info| info.latest.clone());
                        rows.push(Row {
                            tool: tool.clone(),
                            manager: Manager::BrewCask,
                            package: cask.clone(),
                            version: Some(version.clone()),
                            active_ver: None,
                            outdated,
                            old_versions: Vec::new(),
                            local_versions: Vec::new(),
                            available: self.has_brew(),
                            mise_slots: Vec::new(),
                            bin_path: None,
                        });
                    }
                }
                if rows.len() == start {
                    rows.push(Row {
                        tool: tool.clone(),
                        manager: Manager::BrewCask,
                        package: pkg.into(),
                        version: None,
                        active_ver: None,
                        outdated: None,
                        old_versions: Vec::new(),
                        local_versions: Vec::new(),
                        available: self.has_brew(),
                        mise_slots: Vec::new(),
                        bin_path: None,
                    });
                }
                continue;
            }

            let versions = self.global.get(id).map(Vec::as_slice).unwrap_or_default();
            let managed = self.has_mise() && self.registry.contains(id);
            let global_installed_vers: HashSet<&str> = versions
                .iter()
                .filter(|v| v.installed)
                .map(|v| v.version.as_str())
                .collect();
            let local_versions: Vec<String> = self
                .all_mise
                .get(id)
                .map(|all| {
                    let mut list = Vec::new();
                    for v in all.iter().filter(|v| v.installed) {
                        if !global_installed_vers.contains(v.version.as_str())
                            && !list.contains(&v.version)
                        {
                            list.push(v.version.clone());
                        }
                    }
                    list
                })
                .unwrap_or_default();

            for (index, v) in versions.iter().enumerate().filter(|(_, v)| v.installed) {
                let slots = versions
                    .iter()
                    .enumerate()
                    .map(|(i, other)| {
                        (index != i).then(|| {
                            other
                                .requested_version
                                .clone()
                                .unwrap_or_else(|| other.version.clone())
                        })
                    })
                    .collect();
                let outdated = self
                    .outdated
                    .get(&(Manager::Mise, id.to_string()))
                    .and_then(|info| {
                        (info.latest != v.version
                            && versions.iter().filter(|x| x.installed).count() == 1
                            || info.current == v.version)
                            .then(|| info.latest.clone())
                    });
                rows.push(Row {
                    tool: tool.clone(),
                    manager: Manager::Mise,
                    package: id.into(),
                    version: Some(v.version.clone()),
                    active_ver: None,
                    outdated,
                    old_versions: Vec::new(),
                    local_versions: local_versions.clone(),
                    available: managed
                        && versions
                            .iter()
                            .filter(|other| other.version == v.version)
                            .count()
                            == 1,
                    mise_slots: slots,
                    bin_path: None,
                });
            }
            for package in windows_packages(tool) {
                if let Some(version) = self.packages.get(&package.to_ascii_lowercase()) {
                    let outdated = self
                        .outdated
                        .get(&(Manager::WinGet, package.to_ascii_lowercase()))
                        .map(|info| info.latest.clone());
                    rows.push(Row {
                        mise_slots: Vec::new(),
                        tool: tool.clone(),
                        manager: Manager::WinGet,
                        package,
                        version: Some(version.clone()),
                        active_ver: None,
                        outdated,
                        old_versions: Vec::new(),
                        local_versions: Vec::new(),
                        available: self.has_winget(),
                        bin_path: None,
                    });
                }
            }
            if let Some(base) = &tool.brew {
                for (formula, version) in &self.formulas {
                    if formula_matches_base(formula, base) {
                        let (active, old_versions) =
                            resolve_brew_versions(self.brew.as_deref(), formula, version);
                        let outdated = self
                            .outdated
                            .get(&(Manager::Brew, formula.clone()))
                            .map(|info| info.latest.clone());
                        rows.push(Row {
                            mise_slots: Vec::new(),
                            tool: tool.clone(),
                            manager: Manager::Brew,
                            package: formula.clone(),
                            version: Some(version.clone()),
                            active_ver: Some(active),
                            outdated,
                            old_versions,
                            local_versions: Vec::new(),
                            available: true,
                            bin_path: None,
                        });
                    }
                }
            }
            if rows.len() == start {
                let chosen = preferred.get(&tool.id).copied().and_then(|mgr| match mgr {
                    Manager::Mise if managed => Some((Manager::Mise, id.to_string(), true)),
                    Manager::Brew if self.brew.is_some() => tool
                        .brew
                        .as_ref()
                        .map(|f| (Manager::Brew, f.clone(), true)),
                    Manager::WinGet if self.has_winget() => tool
                        .winget
                        .as_ref()
                        .map(|p| (Manager::WinGet, p.clone(), true)),
                    _ => None,
                });
                let (manager, package, available) = if let Some(c) = chosen {
                    c
                } else if self.has_winget()
                    && let Some(pkg) = &tool.winget
                {
                    (Manager::WinGet, pkg.clone(), true)
                } else if !managed
                    && self.brew.is_some()
                    && let Some(formula) = &tool.brew
                {
                    (Manager::Brew, formula.clone(), true)
                } else {
                    (Manager::Mise, id.into(), managed)
                };
                rows.push(Row {
                    mise_slots: Vec::new(),
                    tool: tool.clone(),
                    manager,
                    package,
                    version: None,
                    active_ver: None,
                    outdated: None,
                    old_versions: Vec::new(),
                    local_versions,
                    available,
                    bin_path: None,
                });
            }
        }
        rows
    }

    pub fn extra_tools(&self, known: &[Tool]) -> Vec<Tool> {
        let known_ids: HashSet<&str> = known.iter().map(|t| t.id.as_str()).collect();
        let known_brews: HashSet<&str> = known
            .iter()
            .filter_map(|t| t.brew.as_deref())
            .collect();
        let known_casks: HashSet<&str> = known
            .iter()
            .filter(|t| t.is_cask)
            .map(|t| t.brew.as_deref().unwrap_or(&t.id))
            .collect();
        let mut extras: Vec<Tool> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for (id, versions) in &self.global {
            if versions.iter().any(|v| v.installed)
                && !known_ids.contains(id.as_str())
                && seen.insert(format!("mise:{id}"))
            {
                extras.push(Tool {
                    id: id.clone(),
                    name: id.clone(),
                    description: "本机已安装的 mise 全局工具".into(),
                    category: Category::OtherInstalled,
                    homepage: None,
                    executable: Some(id.clone()),
                    plugin: None,
                    winget: None,
                    brew: None,
                    is_cask: false,
                    is_extra: true,
                });
            }
        }
        for (formula, _) in &self.formulas {
            let matches_known = known_brews
                .iter()
                .any(|base| formula_matches_base(formula, base));
            if matches_known {
                continue;
            }
            // When `brew leaves` is available, hide transitive dependency libraries.
            if !self.brew_leaves.is_empty() {
                let is_leaf = self.brew_leaves.iter().any(|leaf| {
                    leaf == formula
                        || leaf.rsplit_once('/').is_some_and(|(_, short)| short == formula)
                });
                if !is_leaf {
                    continue;
                }
            }
            if seen.insert(format!("brew:{formula}")) {
                extras.push(Tool {
                    id: format!("brew:{formula}"),
                    name: formula.clone(),
                    description: "本机已安装的 Homebrew Formula".into(),
                    category: Category::OtherInstalled,
                    homepage: None,
                    executable: None,
                    plugin: None,
                    winget: None,
                    brew: Some(formula.clone()),
                    is_cask: false,
                    is_extra: true,
                });
            }
        }
        for (cask, _) in &self.casks {
            if !known_casks.contains(cask.as_str()) && seen.insert(format!("cask:{cask}")) {
                extras.push(Tool {
                    id: format!("cask:{cask}"),
                    name: cask.clone(),
                    description: "通过 Homebrew Cask 安装的桌面应用".into(),
                    category: Category::DesktopApps,
                    homepage: None,
                    executable: None,
                    plugin: None,
                    winget: None,
                    brew: Some(cask.clone()),
                    is_cask: true,
                    is_extra: true,
                });
            }
        }
        for pkg in &self.ecosystem_pkgs {
            let id = format!("{}:{}", pkg.manager.short_name().to_lowercase(), pkg.name);
            if seen.insert(id.clone()) {
                let desc = pkg.description.clone().unwrap_or_else(|| {
                    if pkg.bins.is_empty() {
                        format!("通过 {} 安装的全局工具", pkg.manager.name())
                    } else {
                        format!(
                            "通过 {} 安装 · 命令: {}",
                            pkg.manager.name(),
                            pkg.bins.join(", ")
                        )
                    }
                });
                extras.push(Tool {
                    id,
                    name: pkg.display_name.clone(),
                    description: desc,
                    category: Category::EcosystemTools,
                    homepage: pkg.homepage.clone(),
                    executable: pkg.bins.first().cloned(),
                    plugin: None,
                    winget: None,
                    brew: None,
                    is_cask: false,
                    is_extra: true,
                });
            }
        }
        extras.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        extras
    }

    pub fn resolve_store_entry(&self, entry: &crate::store::StoreEntry) -> Row {
        let pick: (Manager, String) = if cfg!(target_os = "macos") {
            if let Some(c) = &entry.cask {
                (Manager::BrewCask, c.clone())
            } else if let Some(f) = &entry.formula {
                (Manager::Brew, f.clone())
            } else if let Some(m) = &entry.mise {
                (Manager::Mise, m.clone())
            } else if let Some(mas) = &entry.mas_id {
                (Manager::Mas, mas.clone())
            } else {
                (Manager::BrewCask, entry.token.clone())
            }
        } else if cfg!(windows) {
            if let Some(w) = &entry.winget {
                (Manager::WinGet, w.clone())
            } else if let Some(sc) = &entry.scoop {
                (Manager::Scoop, sc.clone())
            } else if let Some(m) = &entry.mise {
                (Manager::Mise, m.clone())
            } else {
                (Manager::WinGet, entry.token.clone())
            }
        } else if let Some(fp) = &entry.flatpak {
            (Manager::Flatpak, fp.clone())
        } else if let Some(f) = &entry.formula {
            (Manager::Brew, f.clone())
        } else if let Some(m) = &entry.mise {
            (Manager::Mise, m.clone())
        } else if let Some(c) = &entry.cask {
            (Manager::BrewCask, c.clone())
        } else {
            (Manager::Flatpak, entry.token.clone())
        };

        let (manager, package) = pick;
        let (installed_ver, active_ver, old_versions) = match manager {
            Manager::BrewCask => {
                let ver = self
                    .casks
                    .iter()
                    .find(|(k, _)| k == &package)
                    .map(|(_, v)| v.clone());
                (ver, None, Vec::new())
            }
            Manager::Brew => {
                if let Some((_, raw)) = self.formulas.iter().find(|(k, _)| k == &package) {
                    let (active, old) = resolve_brew_versions(self.brew.as_deref(), &package, raw);
                    (Some(raw.clone()), Some(active), old)
                } else {
                    (None, None, Vec::new())
                }
            }
            Manager::WinGet => {
                let ver = self
                    .packages
                    .get(&package.to_ascii_lowercase())
                    .cloned();
                (ver, None, Vec::new())
            }
            Manager::Mise => {
                let ver = self
                    .global
                    .get(&package)
                    .and_then(|vs| vs.iter().find(|v| v.installed).map(|v| v.version.clone()));
                (ver, None, Vec::new())
            }
            _ => {
                let ver = self
                    .ecosystem_pkgs
                    .iter()
                    .find(|p| p.manager == manager && p.name.eq_ignore_ascii_case(&package))
                    .map(|p| p.version.clone());
                (ver, None, Vec::new())
            }
        };
        let outdated = self
            .outdated
            .get(&(manager, package.clone()))
            .map(|o| o.latest.clone());
        let available = self.manager_path(manager).is_some()
            && (manager != Manager::Mise || self.registry.contains(&package));
        let tool = Tool {
            id: entry.id.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            category: Category::DesktopApps,
            homepage: entry.homepage.clone(),
            executable: None,
            plugin: None,
            winget: entry.winget.clone(),
            brew: entry.cask.clone().or_else(|| entry.formula.clone()),
            is_cask: entry.cask.is_some(),
            is_extra: true,
        };
        Row {
            tool,
            manager,
            package,
            version: installed_ver,
            active_ver,
            outdated,
            old_versions,
            local_versions: Vec::new(),
            available,
            mise_slots: Vec::new(),
            bin_path: None,
        }
    }

    pub fn path_conflicts(&self, tools: &[Tool]) -> Vec<PathConflict> {
        let mut conflicts = Vec::new();
        for tool in tools {
            let mise_installed = self
                .global
                .get(&tool.id)
                .is_some_and(|v| v.iter().any(|x| x.installed));
            if !mise_installed {
                continue;
            }
            if let Some(bin) = self.resolved_bins.get(&tool.id)
                && bin.origin != BinaryOrigin::Mise
            {
                conflicts.push(PathConflict {
                    tool_id: tool.id.clone(),
                    tool_name: tool.name.clone(),
                    resolved: bin.path.clone(),
                    origin: bin.origin,
                });
            }
        }
        conflicts
    }

    #[cfg(test)]
    pub fn with_test_versions(entries: &[(&str, Vec<&str>)]) -> Self {
        let mut inv = Self::default();
        inv.mise = Some("/unused/mise".into());
        inv.paths.mise = Some("/unused/mise".into());
        for &(tool, ref vers) in entries {
            inv.registry.insert(tool.into());
            inv.global.insert(
                tool.into(),
                vers.iter()
                    .map(|v| Version {
                        version: (*v).into(),
                        installed: true,
                        requested_version: Some((*v).into()),
                    })
                    .collect(),
            );
        }
        inv
    }

    #[cfg(test)]
    pub fn with_test_snapshot(
        mise_entries: &[(&str, Vec<&str>)],
        formulas: &[&str],
        casks: &[&str],
    ) -> Self {
        let mut inv = Self::with_test_versions(mise_entries);
        inv.brew = Some("/unused/brew".into());
        inv.paths.brew = Some("/unused/brew".into());
        inv.formulas = formulas
            .iter()
            .map(|f| ((*f).into(), "1.0.0".into()))
            .collect();
        inv.casks = casks
            .iter()
            .map(|c| ((*c).into(), "1.0.0".into()))
            .collect();
        inv
    }
}
