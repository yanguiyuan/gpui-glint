use super::*;

// ---------------------------------------------------------------------------
// Single-pass PATH index (replaces repeated stat syscalls across PATH)
// ---------------------------------------------------------------------------

pub(super) struct PathIndex {
    in_path: HashMap<String, PathBuf>,
    with_fallbacks: HashMap<String, PathBuf>,
}

impl PathIndex {
    pub(super) fn build(home: Option<&Path>) -> Self {
        let mut in_path = HashMap::new();
        let mut with_fallbacks = HashMap::new();
        let path_dirs: Vec<PathBuf> =
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter(|p| p.is_absolute())
                .collect();
        Self::index_dirs(&path_dirs, &mut in_path);
        for (k, v) in &in_path {
            with_fallbacks.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let mut fallback_dirs = Vec::new();
        if let Some(home) = home {
            fallback_dirs.extend(
                [
                    ".local/share/mise/shims",
                    ".local/bin",
                    ".cargo/bin",
                    ".bun/bin",
                    "go/bin",
                    "scoop/shims",
                    "AppData/Local/Microsoft/WinGet/Links",
                ]
                .map(|s| home.join(s)),
            );
        }
        #[cfg(windows)]
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            fallback_dirs.push(PathBuf::from(local).join("Microsoft/WindowsApps"));
        }
        if cfg!(unix) {
            fallback_dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
        }
        Self::index_dirs(&fallback_dirs, &mut with_fallbacks);
        Self {
            in_path,
            with_fallbacks,
        }
    }

    fn index_dirs(dirs: &[PathBuf], map: &mut HashMap<String, PathBuf>) {
        let exe_suffix = std::env::consts::EXE_SUFFIX;
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let key = if !exe_suffix.is_empty() {
                    if let Some(stem) = name.strip_suffix(exe_suffix) {
                        stem.to_ascii_lowercase()
                    } else {
                        continue;
                    }
                } else {
                    name
                };
                if map.contains_key(&key) {
                    continue;
                }
                let path = entry.path();
                if path.is_file() || (key == "winget" && path.symlink_metadata().is_ok()) {
                    map.insert(key, path);
                }
            }
        }
    }

    pub(super) fn resolve_path(&self, name: &str) -> Option<PathBuf> {
        let key = if cfg!(windows) {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        };
        self.in_path.get(&key).cloned()
    }

    pub(super) fn find(&self, name: &str) -> Option<PathBuf> {
        let key = if cfg!(windows) {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        };
        self.with_fallbacks.get(&key).cloned()
    }
}

pub(super) fn classify_binary(path: &Path) -> BinaryOrigin {
    let text = path.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
    if text.contains("/mise/shims/") || text.contains("/mise/installs/") || text.contains("/.mise/")
    {
        BinaryOrigin::Mise
    } else if text.contains("/opt/homebrew/")
        || text.contains("/usr/local/cellar/")
        || text.contains("/home/linuxbrew/")
    {
        BinaryOrigin::Homebrew
    } else if text.contains("/microsoft/winget/") || text.contains("/winget/packages/") {
        BinaryOrigin::WinGet
    } else if text.contains("/.cargo/bin/") {
        BinaryOrigin::Cargo
    } else if text.contains("/.bun/bin/") {
        BinaryOrigin::Bun
    } else if text.contains("/go/bin/") {
        BinaryOrigin::GoBin
    } else if text.contains("/uv/tools/") || text.contains("/pipx/") {
        BinaryOrigin::PythonTool
    } else if text.contains("/pnpm/") || text.contains("/node_modules/") {
        BinaryOrigin::NodeGlobal
    } else {
        BinaryOrigin::SystemOrOther
    }
}

pub(super) fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    if let Some(home) = gpui_glint::paths::home_dir() {
        cmd.current_dir(home);
    }
    cmd.stdin(Stdio::null())
        .env("NO_COLOR", "1")
        .env("MISE_SELF_UPDATE_AVAILABLE", "false");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

pub(super) fn read(path: &Path, args: &[&str]) -> Result<String, String> {
    // Inventory must work offline, including with an empty Homebrew API cache.
    let output = command(path)
        .env("HOMEBREW_NO_INSTALL_FROM_API", "1")
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("MISE_OFFLINE", "true")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(300)
            .collect());
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

pub(super) fn read_online(
    path: &Path,
    args: &[&str],
    proxy: &crate::proxy::Proxy,
) -> Result<String, String> {
    let output = command(path)
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .envs(&proxy.vars)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(300)
            .collect());
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

pub(super) fn cached_mise_registry(path: &Path) -> Result<HashSet<String>, String> {
    static MISE_REGISTRY: Mutex<Option<(PathBuf, HashSet<String>)>> = Mutex::new(None);
    if let Ok(guard) = MISE_REGISTRY.lock()
        && let Some((cached_path, set)) = guard.as_ref()
        && cached_path == path
        && !set.is_empty()
    {
        return Ok(set.clone());
    }
    let json = read(path, &["registry", "--json"])?;
    let tools: Vec<Entry> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let set: HashSet<String> = tools.into_iter().map(|t| t.short).collect();
    if let Ok(mut guard) = MISE_REGISTRY.lock() {
        *guard = Some((path.to_path_buf(), set.clone()));
    }
    Ok(set)
}

#[derive(Deserialize)]
pub(crate) struct Version {
    pub version: String,
    pub installed: bool,
    pub requested_version: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    short: String,
}

#[cfg(any(windows, test))]
pub(super) fn parse_packages(json: &str) -> Result<HashMap<String, String>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Export {
        sources: Vec<Source>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Source {
        packages: Vec<Package>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Package {
        package_identifier: String,
        version: Option<String>,
    }
    let export: Export =
        serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    Ok(export
        .sources
        .into_iter()
        .flat_map(|s| s.packages)
        .map(|p| {
            (
                p.package_identifier.to_ascii_lowercase(),
                p.version
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "已安装".into()),
            )
        })
        .collect())
}

pub(crate) fn parse_mise_outdated(json: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    #[derive(Deserialize)]
    struct Item {
        current: Option<String>,
        latest: Option<String>,
    }
    let mut out = HashMap::new();
    let Ok(map) = serde_json::from_str::<HashMap<String, Item>>(json.trim()) else {
        return out;
    };
    for (name, item) in map {
        if let Some(latest) = item.latest.filter(|s| !s.is_empty()) {
            let current = item.current.unwrap_or_default();
            if current != latest {
                out.insert((Manager::Mise, name), OutdatedInfo { current, latest });
            }
        }
    }
    out
}

pub(crate) fn parse_brew_outdated(json: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    #[derive(Deserialize)]
    struct BrewOutdated {
        #[serde(default)]
        formulae: Vec<BrewFormula>,
        #[serde(default)]
        casks: Vec<BrewCask>,
    }
    #[derive(Deserialize)]
    struct BrewFormula {
        name: String,
        #[serde(default)]
        installed_versions: Vec<String>,
        current_version: String,
    }
    #[derive(Deserialize)]
    struct BrewCask {
        name: String,
        #[serde(default)]
        installed_versions: Vec<String>,
        current_version: String,
    }
    let mut out = HashMap::new();
    let Ok(parsed) = serde_json::from_str::<BrewOutdated>(json.trim()) else {
        return out;
    };
    for f in parsed.formulae {
        let current = f
            .installed_versions
            .iter()
            .max_by(|a, b| compare_version_str(a, b))
            .cloned()
            .unwrap_or_default();
        if current != f.current_version {
            out.insert(
                (Manager::Brew, f.name),
                OutdatedInfo {
                    current,
                    latest: f.current_version,
                },
            );
        }
    }
    for c in parsed.casks {
        let current = c
            .installed_versions
            .iter()
            .max_by(|a, b| compare_version_str(a, b))
            .cloned()
            .unwrap_or_default();
        if current != c.current_version {
            out.insert(
                (Manager::BrewCask, c.name),
                OutdatedInfo {
                    current,
                    latest: c.current_version,
                },
            );
        }
    }
    out
}

pub(crate) fn parse_npm_outdated(json: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    #[derive(Deserialize)]
    struct Item {
        current: Option<String>,
        latest: Option<String>,
    }
    let mut out = HashMap::new();
    let Ok(map) = serde_json::from_str::<HashMap<String, Item>>(json.trim()) else {
        return out;
    };
    for (name, item) in map {
        if let Some(latest) = item.latest.filter(|s| !s.is_empty()) {
            let current = item.current.unwrap_or_default();
            if current != latest {
                out.insert((Manager::Npm, name), OutdatedInfo { current, latest });
            }
        }
    }
    out
}

#[cfg(any(windows, test))]
pub(crate) fn parse_winget_outdated(output: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    let mut out = HashMap::new();
    let mut started = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if !started {
            if trimmed.starts_with("---") && trimmed.len() >= 10 {
                started = true;
            }
            continue;
        }
        if trimmed.is_empty()
            || trimmed.contains("upgrades available")
            || trimmed.contains("个升级可用")
        {
            break;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 4 {
            let source_or_avail = cols[cols.len() - 1];
            let (id, current, latest) =
                if cols.len() >= 5 && source_or_avail.eq_ignore_ascii_case("winget") {
                    (
                        cols[cols.len() - 4],
                        cols[cols.len() - 3],
                        cols[cols.len() - 2],
                    )
                } else {
                    (
                        cols[cols.len() - 3],
                        cols[cols.len() - 2],
                        cols[cols.len() - 1],
                    )
                };
            if id.contains('.') && !latest.is_empty() && current != latest {
                out.insert(
                    (Manager::WinGet, id.to_ascii_lowercase()),
                    OutdatedInfo {
                        current: current.into(),
                        latest: latest.into(),
                    },
                );
            }
        }
    }
    out
}

#[cfg(windows)]
pub(super) fn export_packages(path: &Path) -> Result<HashMap<String, String>, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("packages.json");
    let proxy = crate::proxy::Proxy::detect();
    let mut cmd = command(path);
    cmd.arg("export");
    if let Some(url) = proxy.winget_proxy() {
        cmd.args(["--proxy", url]);
    }
    let output = cmd
        .envs(proxy.vars)
        .args([
            "--source",
            "winget",
            "--include-versions",
            "--disable-interactivity",
            "--output",
        ])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "{}，请在终端运行 winget source update 检查软件源",
            output.status
        ));
    }
    parse_packages(&std::fs::read_to_string(file).map_err(|e| e.to_string())?)
}

pub(super) fn parse_first_line(output: String) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(60).collect())
}

pub(super) fn first_match_version(text: &str) -> String {
    text.split_whitespace()
        .find(|tok| tok.chars().any(|c| c.is_ascii_digit()))
        .unwrap_or(text)
        .to_string()
}

pub(super) fn parse_brew_versions(data: &str) -> Vec<(String, String)> {
    data.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

pub(super) fn formula_matches_base(formula: &str, base: &str) -> bool {
    formula == base
        || formula
            .strip_prefix(&format!("{base}@"))
            .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
}

pub(crate) fn parse_mas_outdated(output: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    let mut out = HashMap::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((id, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        if !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // e.g. "497799835 Xcode (16.1 -> 16.2)"
        if let Some((_, pair)) = rest.rsplit_once('(')
            && let Some((cur, latest)) = pair.trim_end_matches(')').split_once("->")
        {
            let cur = cur.trim();
            let latest = latest.trim();
            if !latest.is_empty() && cur != latest {
                out.insert(
                    (Manager::Mas, id.to_string()),
                    OutdatedInfo {
                        current: cur.into(),
                        latest: latest.into(),
                    },
                );
            }
        }
    }
    out
}

pub(crate) fn parse_flatpak_outdated(output: &str) -> HashMap<(Manager, String), OutdatedInfo> {
    let mut out = HashMap::new();
    for line in output.lines() {
        let mut cols = line.trim().split('\t');
        let Some(id) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(latest) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        out.insert(
            (Manager::Flatpak, id.to_string()),
            OutdatedInfo {
                current: String::new(),
                latest: latest.to_string(),
            },
        );
    }
    out
}
