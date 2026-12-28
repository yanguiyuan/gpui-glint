use super::*;

impl Inventory {
    pub fn search_registry(&self, query: &str, known: &[Tool], limit: usize) -> Vec<Tool> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() || !self.has_mise() {
            return Vec::new();
        }
        let known_ids: HashSet<&str> = known.iter().map(|t| t.id.as_str()).collect();
        let mut matches: Vec<&String> = self
            .registry
            .iter()
            .filter(|name| {
                !known_ids.contains(name.as_str()) && name.to_ascii_lowercase().contains(&q)
            })
            .collect();
        matches.sort_by(|a, b| {
            let a_exact = a.eq_ignore_ascii_case(&q);
            let b_exact = b.eq_ignore_ascii_case(&q);
            let a_prefix = a.to_ascii_lowercase().starts_with(&q);
            let b_prefix = b.to_ascii_lowercase().starts_with(&q);
            b_exact
                .cmp(&a_exact)
                .then_with(|| b_prefix.cmp(&a_prefix))
                .then_with(|| a.len().cmp(&b.len()))
                .then_with(|| a.cmp(b))
        });
        matches
            .into_iter()
            .take(limit)
            .map(|id| Tool {
                id: id.clone(),
                name: id.clone(),
                description: "来自 mise 注册表的可用工具".into(),
                category: Category::OtherInstalled,
                homepage: None,
                executable: Some(id.clone()),
                plugin: None,
                winget: None,
                brew: None,
                is_cask: false,
                is_extra: true,
            })
            .collect()
    }

    pub fn check_outdated_with_paths(
        paths: &ManagerPaths,
        proxy: &crate::proxy::Proxy,
    ) -> HashMap<(Manager, String), OutdatedInfo> {
        let mut out = HashMap::new();
        std::thread::scope(|s| {
            let mise_h = paths
                .mise
                .as_deref()
                .map(|p| s.spawn(move || read_online(p, &["outdated", "--json"], proxy).ok()));
            let brew_h = paths
                .brew
                .as_deref()
                .map(|p| s.spawn(move || read_online(p, &["outdated", "--json=v2"], proxy).ok()));
            let npm_h = paths.npm.as_deref().map(|p| {
                s.spawn(move || {
                    // `npm outdated` exits with status 1 when updates exist; read stdout regardless.
                    let output = command(p)
                        .envs(&proxy.vars)
                        .args(["outdated", "-g", "--json"])
                        .output()
                        .ok()?;
                    String::from_utf8(output.stdout).ok()
                })
            });
            #[cfg(windows)]
            let winget_h = paths.winget.as_deref().map(|p| {
                s.spawn(move || {
                    read_online(p, &["upgrade", "--disable-interactivity"], proxy).ok()
                })
            });
            let mas_h = paths
                .mas
                .as_deref()
                .map(|p| s.spawn(move || read_online(p, &["outdated"], proxy).ok()));
            let flatpak_h = paths.flatpak.as_deref().map(|p| {
                s.spawn(move || {
                    read_online(
                        p,
                        &["remote-ls", "--updates", "--app", "--columns=application,version"],
                        proxy,
                    )
                    .ok()
                })
            });

            if let Some(h) = mise_h
                && let Ok(Some(json)) = h.join()
            {
                out.extend(parse_mise_outdated(&json));
            }
            if let Some(h) = brew_h
                && let Ok(Some(json)) = h.join()
            {
                out.extend(parse_brew_outdated(&json));
            }
            if let Some(h) = npm_h
                && let Ok(Some(json)) = h.join()
            {
                out.extend(parse_npm_outdated(&json));
            }
            #[cfg(windows)]
            if let Some(h) = winget_h
                && let Ok(Some(text)) = h.join()
            {
                out.extend(parse_winget_outdated(&text));
            }
            if let Some(h) = mas_h
                && let Ok(Some(text)) = h.join()
            {
                out.extend(parse_mas_outdated(&text));
            }
            if let Some(h) = flatpak_h
                && let Ok(Some(text)) = h.join()
            {
                out.extend(parse_flatpak_outdated(&text));
            }
        });
        out
    }

    pub fn list_remote_versions_with_paths(
        paths: &ManagerPaths,
        tool_id: &str,
        proxy: &crate::proxy::Proxy,
    ) -> Result<Vec<String>, String> {
        let mise = paths.mise.as_deref().ok_or("未检测到 mise")?;
        let text = read_online(mise, &["ls-remote", tool_id], proxy)?;
        let mut clean = Vec::new();
        let mut other = Vec::new();
        for line in text.lines().rev() {
            let v = line.trim();
            if v.is_empty() {
                continue;
            }
            let is_clean_semver =
                v.bytes().all(|b| b.is_ascii_digit() || b == b'.') && v.contains('.');
            if is_clean_semver {
                if clean.len() < 30 {
                    clean.push(v.to_string());
                }
            } else if other.len() < 10 {
                other.push(v.to_string());
            }
            if clean.len() >= 30 {
                break;
            }
        }
        if clean.is_empty() {
            Ok(other)
        } else {
            Ok(clean)
        }
    }

    pub fn search_brew_with_paths(
        paths: &ManagerPaths,
        query: &str,
        proxy: &crate::proxy::Proxy,
    ) -> Result<Vec<Tool>, String> {
        let brew = paths.brew.as_deref().ok_or("未检测到 Homebrew")?;
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = Vec::new();
        std::thread::scope(|s| {
            let f = s.spawn(|| read_online(brew, &["search", "--formula", q], proxy).ok());
            let c = s.spawn(|| read_online(brew, &["search", "--cask", q], proxy).ok());
            if let Ok(Some(out)) = f.join() {
                for name in out
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("==>"))
                    .take(15)
                {
                    results.push(Tool {
                        id: format!("brew:{name}"),
                        name: name.to_string(),
                        description: "Homebrew Formula（在线搜索）".into(),
                        category: Category::OtherInstalled,
                        homepage: None,
                        executable: None,
                        plugin: None,
                        winget: None,
                        brew: Some(name.to_string()),
                        is_cask: false,
                        is_extra: true,
                    });
                }
            }
            if let Ok(Some(out)) = c.join() {
                for name in out
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("==>"))
                    .take(15)
                {
                    results.push(Tool {
                        id: format!("cask:{name}"),
                        name: name.to_string(),
                        description: "Homebrew Cask 桌面应用（在线搜索）".into(),
                        category: Category::DesktopApps,
                        homepage: None,
                        executable: None,
                        plugin: None,
                        winget: None,
                        brew: Some(name.to_string()),
                        is_cask: true,
                        is_extra: true,
                    });
                }
            }
        });
        Ok(results)
    }

    #[cfg(test)]
    pub fn execute(
        &self,
        op: &Operation,
        tx: async_channel::Sender<String>,
        proxy: &crate::proxy::Proxy,
    ) -> Result<(), String> {
        self.execute_cancellable(op, tx, proxy, Arc::new(AtomicBool::new(false)))
    }

    pub fn execute_cancellable(
        &self,
        op: &Operation,
        tx: async_channel::Sender<String>,
        proxy: &crate::proxy::Proxy,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let row = &op.0;
        // Safe in-process removal for Go binaries (strictly validated inside $GOBIN/$GOPATH/bin/~/go/bin).
        if row.manager == Manager::Go && matches!(op.1, Action::Remove) {
            let bin = row.bin_path.as_ref().ok_or("无法确定 Go 二进制文件路径")?;
            let home = gpui_glint::paths::home_dir().ok_or("无法定位用户主目录")?;
            let allowed_dirs = ecosystems::go_bin_dirs(&home);
            let canonical_bin = std::fs::canonicalize(bin).map_err(|e| e.to_string())?;
            let inside_allowed = allowed_dirs.iter().any(|dir| {
                std::fs::canonicalize(dir)
                    .ok()
                    .is_some_and(|cdir| canonical_bin.starts_with(cdir))
            });
            if !inside_allowed || !canonical_bin.is_file() {
                return Err("拒绝删除：目标文件不在 Go 二进制目录中".into());
            }
            std::fs::remove_file(&canonical_bin).map_err(|e| e.to_string())?;
            let _ = tx.send_blocking(format!("已删除 {}", canonical_bin.display()));
            return Ok(());
        }

        let skip_state_check = row.manager.is_ecosystem()
            || matches!(
                op.1,
                Action::InstallVersion(_)
                    | Action::UseGlobalVersion(_)
                    | Action::RemoveMiseVersion(_)
                    | Action::BrewCleanupFormula
            );
        if !skip_state_check {
            let valid_state = row.available
                && self
                    .rows(std::slice::from_ref(&row.tool))
                    .iter()
                    .any(|current| {
                        current == row
                            || (row.mise_slots.len() > 1
                                && current.available
                                && row.same_target(current))
                            || (current.available
                                && current.manager == row.manager
                                && current.package == row.package
                                && current.version == row.version)
                    })
                && (matches!(op.1, Action::Install) == row.version.is_none());
            if !valid_state {
                return Err("安装状态已变化，请刷新后重试".into());
            }
        }

        let path = self
            .manager_path(row.manager)
            .ok_or_else(|| format!("未找到软件包管理器 {}", row.manager.name()))?;

        // mise use/unuse edit one shared config file. Downloads and other managers
        // may proceed concurrently, but global edits must not overwrite one another.
        static MISE_CONFIG: Mutex<()> = Mutex::new(());
        let mut commands = op.commands();
        if row.manager == Manager::Mise
            && matches!(
                op.1,
                Action::Install | Action::Update | Action::InstallVersion(_)
            )
            && commands.len() >= 2
        {
            run_command(
                path,
                &commands.remove(0),
                None,
                &op.1,
                row.manager,
                &tx,
                proxy,
                &cancel,
            )?;
        }
        let _guard = (row.manager == Manager::Mise)
            .then(|| MISE_CONFIG.lock().unwrap_or_else(|e| e.into_inner()));
        if row.mise_slots.len() > 1 && matches!(op.1, Action::Update | Action::Remove) {
            let json = read(path, &["ls", "--global", "--json"])?;
            let fresh = Inventory {
                mise: Some(path.to_path_buf()),
                registry: self.registry.clone(),
                global: serde_json::from_str(&json).map_err(|e| e.to_string())?,
                ..Default::default()
            };
            let selected = fresh
                .rows(std::slice::from_ref(&row.tool))
                .into_iter()
                .find(|r| r.available && row.same_target(r))
                .ok_or("所选版本已变化，请刷新后重试")?;
            if selected.mise_slots != row.mise_slots {
                let refreshed = Operation(selected, op.1.clone());
                commands = refreshed.commands();
                if matches!(op.1, Action::Update) {
                    commands.remove(0);
                }
                for args in &commands {
                    let _ = tx.send_blocking(format!("保留其他版本 · mise {}", args.join(" ")));
                }
            }
        }
        for mut args in commands {
            if row.manager == Manager::WinGet
                && let Some(url) = proxy.winget_proxy()
            {
                args.extend(["--proxy".into(), url.into()]);
            }
            run_command(path, &args, None, &op.1, row.manager, &tx, proxy, &cancel)?;
        }
        Ok(())
    }

    pub fn execute_maintenance_with_paths(
        paths: &ManagerPaths,
        op: &MaintenanceOp,
        tx: async_channel::Sender<String>,
        proxy: &crate::proxy::Proxy,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let manager = op.manager();
        let path = paths
            .get(manager)
            .ok_or_else(|| format!("未找到软件包管理器 {}", manager.name()))?;
        let args = op.args();
        run_command(
            path,
            &args,
            op.working_dir(),
            &Action::Update,
            manager,
            &tx,
            proxy,
            &cancel,
        )
    }
}

fn run_command(
    path: &Path,
    args: &[String],
    cwd: Option<&Path>,
    action: &Action,
    manager: Manager,
    tx: &async_channel::Sender<String>,
    proxy: &crate::proxy::Proxy,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
    let mut child = {
        let mut cmd = command(path);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.envs(&proxy.vars)
            .args(args)
            .stdout(writer.try_clone().map_err(|e| e.to_string())?)
            .stderr(writer)
            .spawn()
            .map_err(|e| e.to_string())?
    }; // cmd and all parent write handles to the pipe are dropped right here!

    let outdated = Arc::new(AtomicBool::new(false));
    let outdated_flag = outdated.clone();
    let tx_clone = tx.clone();
    let reader_handle = std::thread::spawn(move || {
        for line in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            for part in line.split('\r').map(str::trim).filter(|l| !l.is_empty()) {
                if manager == Manager::Brew && outdated_apple_tools(part) {
                    outdated_flag.store(true, Ordering::Relaxed);
                }
                let _ = tx_clone.send_blocking(part.chars().take(500).collect());
            }
        }
    });

    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            // Do not join reader_handle: a child descendant may hold the pipe fd briefly.
            return Err("已取消".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                let _ = reader_handle.join();
                return Err(e.to_string());
            }
        }
    };
    let _ = reader_handle.join();
    if !status.success() {
        if outdated.load(Ordering::Relaxed) {
            return Err(format!(
                "{}失败 · 请检查并更新 Xcode 和命令行工具后重试",
                action.label()
            ));
        }
        return Err(format!("{}失败 · {status}", action.label()));
    }
    Ok(())
}

pub(super) fn outdated_apple_tools(line: &str) -> bool {
    line.contains("too outdated") && (line.contains("Xcode") || line.contains("Command Line Tools"))
}
