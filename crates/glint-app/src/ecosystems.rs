//! Zero-subprocess (except optional `go version -m`) scanners for developer ecosystem CLIs.
use crate::backend::Manager;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EcosystemPkg {
    pub manager: Manager,
    pub name: String,
    pub display_name: String,
    pub version: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub bins: Vec<String>,
    pub bin_path: Option<PathBuf>,
}

pub(crate) fn scan_all_ecosystems(
    home: &Path,
    npm_path: Option<&Path>,
    go_path: Option<&Path>,
) -> Vec<EcosystemPkg> {
    let mut pkgs = Vec::new();
    pkgs.extend(scan_cargo(home));
    pkgs.extend(scan_bun(home));
    pkgs.extend(scan_npm(home, npm_path));
    pkgs.extend(scan_pnpm(home));
    pkgs.extend(scan_uv_tools(home));
    pkgs.extend(scan_pipx(home));
    pkgs.extend(scan_go_bins(home, go_path));
    pkgs.extend(scan_scoop(home));
    pkgs.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    pkgs
}

// ---------------------------------------------------------------------------
// Scoop (`~/scoop/apps/*/current/manifest.json`)
// ---------------------------------------------------------------------------

pub(crate) fn scoop_home(home: &Path) -> PathBuf {
    std::env::var_os("SCOOP")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("scoop"))
}

pub(crate) fn scan_scoop(home: &Path) -> Vec<EcosystemPkg> {
    let apps_dir = scoop_home(home).join("apps");
    let Ok(entries) = std::fs::read_dir(apps_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("scoop") {
            continue;
        }
        let manifest_path = entry.path().join("current/manifest.json");
        if let Ok(json) = std::fs::read_to_string(manifest_path)
            && let Some(pkg) = parse_scoop_manifest(&json, &name)
        {
            out.push(pkg);
        }
    }
    out
}

pub(crate) fn parse_scoop_manifest(json: &str, name: &str) -> Option<EcosystemPkg> {
    #[derive(Deserialize)]
    struct Manifest {
        version: Option<String>,
        description: Option<String>,
        homepage: Option<String>,
        bin: Option<serde_json::Value>,
    }
    let parsed = serde_json::from_str::<Manifest>(json).ok()?;
    let version = parsed
        .version
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "已安装".into());
    let bins = match parsed.bin {
        Some(serde_json::Value::String(s)) => vec![
            Path::new(&s)
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or(s),
        ],
        Some(serde_json::Value::Array(arr)) => arr
            .into_iter()
            .filter_map(|v| match v {
                serde_json::Value::String(s) => Path::new(&s)
                    .file_stem()
                    .map(|x| x.to_string_lossy().into_owned()),
                serde_json::Value::Array(sub) => sub
                    .get(1)
                    .or_else(|| sub.first())
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Some(EcosystemPkg {
        manager: Manager::Scoop,
        name: name.to_string(),
        display_name: name.to_string(),
        version,
        description: parsed.description,
        homepage: parsed.homepage,
        bins,
        bin_path: None,
    })
}

// ---------------------------------------------------------------------------
// Flatpak (`flatpak list --app --columns=application,name,version,origin`)
// ---------------------------------------------------------------------------

pub(crate) fn parse_flatpak_list(output: &str) -> Vec<EcosystemPkg> {
    let mut out = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let Some(app_id) = cols.first().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let display = cols
            .get(1)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(app_id);
        let version = cols
            .get(2)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("已安装");
        let origin = cols.get(3).map(|s| s.trim()).filter(|s| !s.is_empty());
        out.push(EcosystemPkg {
            manager: Manager::Flatpak,
            name: app_id.to_string(),
            display_name: display.to_string(),
            version: version.to_string(),
            description: origin.map(|o| format!("Flatpak 应用 · 源: {o}")),
            homepage: Some(format!("https://flathub.org/apps/{app_id}")),
            bins: Vec::new(),
            bin_path: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Mac App Store (`mas list`)
// ---------------------------------------------------------------------------

pub(crate) fn parse_mas_list(output: &str) -> Vec<EcosystemPkg> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((id, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        if !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let rest = rest.trim();
        // Usually "<App Name> (<version>)"
        let (display, version) = if let Some((name_part, ver_part)) = rest.rsplit_once(" (") {
            (
                name_part.trim(),
                ver_part.trim_end_matches(')').trim(),
            )
        } else {
            (rest, "已安装")
        };
        if display.is_empty() {
            continue;
        }
        out.push(EcosystemPkg {
            manager: Manager::Mas,
            name: id.to_string(),
            display_name: display.to_string(),
            version: version.to_string(),
            description: Some("Mac App Store 应用".into()),
            homepage: Some(format!("https://apps.apple.com/app/id{id}")),
            bins: Vec::new(),
            bin_path: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Cargo (`~/.cargo/.crates2.json`)
// ---------------------------------------------------------------------------

pub(crate) fn cargo_home(home: &Path) -> PathBuf {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".cargo"))
}

pub(crate) fn scan_cargo(home: &Path) -> Vec<EcosystemPkg> {
    let file = cargo_home(home).join(".crates2.json");
    let Ok(json) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    parse_cargo_crates2(&json)
}

pub(crate) fn parse_cargo_crates2(json: &str) -> Vec<EcosystemPkg> {
    #[derive(Deserialize)]
    struct Crates2 {
        #[serde(default)]
        installs: BTreeMap<String, InstallMeta>,
    }
    #[derive(Deserialize)]
    struct InstallMeta {
        #[serde(default)]
        bins: Vec<String>,
    }
    let Ok(parsed) = serde_json::from_str::<Crates2>(json) else {
        return Vec::new();
    };
    parsed
        .installs
        .into_iter()
        .filter_map(|(key, meta)| {
            // Format: "<name> <version> (<source>)"
            let mut parts = key.split_whitespace();
            let name = parts.next()?.to_string();
            let version = parts.next()?.to_string();
            if name.is_empty() || version.is_empty() {
                return None;
            }
            let bins: Vec<String> = meta
                .bins
                .into_iter()
                .map(|b| {
                    b.strip_suffix(std::env::consts::EXE_SUFFIX)
                        .unwrap_or(&b)
                        .to_string()
                })
                .collect();
            Some(EcosystemPkg {
                manager: Manager::Cargo,
                display_name: name.clone(),
                name,
                version,
                description: None,
                homepage: None,
                bins,
                bin_path: None,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Bun global (`~/.bun/install/global/package.json`)
// ---------------------------------------------------------------------------

pub(crate) fn bun_home(home: &Path) -> PathBuf {
    std::env::var_os("BUN_INSTALL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".bun"))
}

pub(crate) fn scan_bun(home: &Path) -> Vec<EcosystemPkg> {
    let dir = bun_home(home).join("install/global");
    let pkg_json = dir.join("package.json");
    let Ok(content) = std::fs::read_to_string(&pkg_json) else {
        return Vec::new();
    };
    parse_bun_global(&content, &dir.join("node_modules"))
}

pub(crate) fn parse_bun_global(pkg_json: &str, node_modules: &Path) -> Vec<EcosystemPkg> {
    parse_js_global_manifest(pkg_json, node_modules, Manager::Bun)
}

fn strip_semver_range(range: &str) -> String {
    range
        .trim()
        .trim_start_matches(['^', '~', '=', '>', '<', 'v'])
        .trim()
        .to_string()
}

#[derive(Deserialize)]
struct NpmPkgJson {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    homepage: Option<String>,
    bin: Option<serde_json::Value>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

fn extract_bins(bin: Option<&serde_json::Value>, fallback_name: &str) -> Vec<String> {
    match bin {
        Some(serde_json::Value::String(_)) => {
            let short = fallback_name
                .rsplit_once('/')
                .map(|(_, s)| s)
                .unwrap_or(fallback_name);
            vec![short.to_string()]
        }
        Some(serde_json::Value::Object(map)) => map.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

fn read_node_module_meta(node_modules: &Path, pkg_name: &str) -> Option<NpmPkgJson> {
    let path = node_modules.join(pkg_name).join("package.json");
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<NpmPkgJson>(&text).ok()
}

fn parse_js_global_manifest(
    pkg_json: &str,
    node_modules: &Path,
    manager: Manager,
) -> Vec<EcosystemPkg> {
    let Ok(manifest) = serde_json::from_str::<NpmPkgJson>(pkg_json) else {
        return Vec::new();
    };
    manifest
        .dependencies
        .into_iter()
        .map(|(name, spec)| {
            let meta = read_node_module_meta(node_modules, &name);
            let version = meta
                .as_ref()
                .and_then(|m| m.version.clone())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| strip_semver_range(&spec));
            let description = meta.as_ref().and_then(|m| m.description.clone());
            let homepage = meta.as_ref().and_then(|m| m.homepage.clone());
            let bins = meta
                .as_ref()
                .map(|m| extract_bins(m.bin.as_ref(), &name))
                .unwrap_or_default();
            EcosystemPkg {
                manager,
                display_name: name.clone(),
                name,
                version,
                description,
                homepage,
                bins,
                bin_path: None,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// npm global (filesystem scan without spawning node/npm)
// ---------------------------------------------------------------------------

fn find_npm_global_modules(home: &Path, npm_path: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for env_key in ["NPM_CONFIG_PREFIX", "npm_config_prefix"] {
        if let Some(prefix) = std::env::var_os(env_key).map(PathBuf::from) {
            if cfg!(windows) {
                candidates.push(prefix.join("node_modules"));
            } else {
                candidates.push(prefix.join("lib/node_modules"));
            }
        }
    }
    if let Ok(npmrc) = std::fs::read_to_string(home.join(".npmrc")) {
        for line in npmrc.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("prefix=") {
                let p = rest.trim().trim_matches('"').trim_matches('\'');
                let p = if let Some(rel) = p.strip_prefix("~/") {
                    home.join(rel)
                } else {
                    PathBuf::from(p)
                };
                if cfg!(windows) {
                    candidates.push(p.join("node_modules"));
                } else {
                    candidates.push(p.join("lib/node_modules"));
                }
            }
        }
    }
    if let Some(npm) = npm_path {
        if let Some(bin_dir) = npm.parent()
            && let Some(prefix) = bin_dir.parent()
        {
            candidates.push(prefix.join("lib/node_modules"));
            candidates.push(bin_dir.join("node_modules"));
        }
        if let Ok(real) = std::fs::canonicalize(npm) {
            // Usually .../lib/node_modules/npm/bin/npm-cli.js
            for ancestor in real.ancestors() {
                if ancestor.file_name().and_then(|n| n.to_str()) == Some("node_modules") {
                    candidates.push(ancestor.to_path_buf());
                    break;
                }
            }
        }
    }
    #[cfg(unix)]
    {
        candidates.push(PathBuf::from("/opt/homebrew/lib/node_modules"));
        candidates.push(PathBuf::from("/usr/local/lib/node_modules"));
    }
    let mut unique = Vec::new();
    for dir in candidates {
        if dir.is_dir() {
            let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
            if !unique.contains(&canon) {
                unique.push(canon);
            }
        }
    }
    unique
}

pub(crate) fn scan_npm(home: &Path, npm_path: Option<&Path>) -> Vec<EcosystemPkg> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in find_npm_global_modules(home, npm_path) {
        for pkg in scan_node_modules_dir(&dir, Manager::Npm) {
            if seen.insert(pkg.name.clone()) {
                out.push(pkg);
            }
        }
    }
    out
}

pub(crate) fn scan_node_modules_dir(node_modules: &Path, manager: Manager) -> Vec<EcosystemPkg> {
    let Ok(entries) = std::fs::read_dir(node_modules) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.starts_with('@') {
            if let Ok(scoped) = std::fs::read_dir(&path) {
                for sub in scoped.flatten() {
                    let sub_name = sub.file_name().to_string_lossy().to_string();
                    let full = format!("{name}/{sub_name}");
                    if let Some(pkg) = read_npm_dir_package(&sub.path(), &full, manager) {
                        out.push(pkg);
                    }
                }
            }
            continue;
        }
        if matches!(name.as_str(), "npm" | "corepack") {
            continue;
        }
        if let Some(pkg) = read_npm_dir_package(&path, &name, manager) {
            out.push(pkg);
        }
    }
    out
}

fn read_npm_dir_package(pkg_dir: &Path, fallback_name: &str, manager: Manager) -> Option<EcosystemPkg> {
    let content = std::fs::read_to_string(pkg_dir.join("package.json")).ok()?;
    let meta = serde_json::from_str::<NpmPkgJson>(&content).ok()?;
    let name = meta
        .name
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    let version = meta.version.unwrap_or_default();
    if version.is_empty() {
        return None;
    }
    let bins = extract_bins(meta.bin.as_ref(), &name);
    Some(EcosystemPkg {
        manager,
        display_name: name.clone(),
        name,
        version,
        description: meta.description,
        homepage: meta.homepage,
        bins,
        bin_path: None,
    })
}

// ---------------------------------------------------------------------------
// pnpm global
// ---------------------------------------------------------------------------

pub(crate) fn scan_pnpm(home: &Path) -> Vec<EcosystemPkg> {
    let mut roots = Vec::new();
    if let Some(pnpm_home) = std::env::var_os("PNPM_HOME").map(PathBuf::from) {
        roots.push(pnpm_home.join("global"));
    }
    #[cfg(target_os = "macos")]
    roots.push(home.join("Library/pnpm/global"));
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("pnpm/global"));
    }
    roots.push(home.join(".local/share/pnpm/global"));

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let pkg_json = dir.join("package.json");
            if let Ok(content) = std::fs::read_to_string(&pkg_json) {
                for pkg in parse_js_global_manifest(&content, &dir.join("node_modules"), Manager::Pnpm)
                {
                    if seen.insert(pkg.name.clone()) {
                        out.push(pkg);
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// uv tool (`~/.local/share/uv/tools/*/uv-receipt.toml`)
// ---------------------------------------------------------------------------

pub(crate) fn scan_uv_tools(home: &Path) -> Vec<EcosystemPkg> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::var_os("UV_TOOL_DIR").map(PathBuf::from) {
        roots.push(dir);
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(appdata).join("uv/tools"));
    }
    roots.push(home.join(".local/share/uv/tools"));

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let Ok(receipt) = std::fs::read_to_string(dir.join("uv-receipt.toml")) else {
                continue;
            };
            if let Some(mut pkg) = parse_uv_receipt(&receipt, &dir_name) {
                if let Some(ver) = detect_venv_dist_version(&dir, &pkg.name) {
                    pkg.version = ver;
                }
                if seen.insert(pkg.name.clone()) {
                    out.push(pkg);
                }
            }
        }
    }
    out
}

pub(crate) fn parse_uv_receipt(toml: &str, dir_name: &str) -> Option<EcosystemPkg> {
    let mut name = dir_name.to_string();
    let mut version = String::new();
    let mut bins = Vec::new();
    let mut in_entrypoints = false;
    for raw in toml.lines() {
        let line = raw.trim();
        if line.starts_with('[') && !line.contains("entrypoints =") {
            in_entrypoints = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("name =") {
            let v = rest.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                name = v.to_string();
            }
        } else if let Some(rest) = line.strip_prefix("requirements =") {
            // e.g. requirements = [{ name = "ruff", specifier = "==0.8.0" }]
            if let Some(n_idx) = rest.find("name =") {
                let tail = &rest[n_idx + 6..];
                let parsed = tail
                    .trim_start()
                    .trim_start_matches(['"', '\''])
                    .split(['"', '\'', ',', ' '])
                    .next()
                    .unwrap_or("");
                if !parsed.is_empty() {
                    name = parsed.to_string();
                }
            }
            if let Some(s_idx) = rest.find("specifier =") {
                let tail = &rest[s_idx + 11..];
                let spec = tail
                    .trim_start()
                    .trim_start_matches(['"', '\''])
                    .split(['"', '\'', ','])
                    .next()
                    .unwrap_or("");
                let cleaned = spec.trim_start_matches(['=', '>', '<', '~', '^']);
                if !cleaned.is_empty() {
                    version = cleaned.to_string();
                }
            }
        } else if line.starts_with("entrypoints =") {
            in_entrypoints = !line.contains(']');
            for seg in line.split('"') {
                if seg.contains('/') || seg.contains('\\') {
                    if let Some(file) = Path::new(seg).file_name().and_then(|f| f.to_str()) {
                        let bin = file
                            .strip_suffix(std::env::consts::EXE_SUFFIX)
                            .unwrap_or(file);
                        if !bin.is_empty() && !bins.contains(&bin.to_string()) {
                            bins.push(bin.to_string());
                        }
                    }
                }
            }
        } else if in_entrypoints {
            if let Some(idx) = line.find("install-path =") {
                let tail = &line[idx + 14..];
                for seg in tail.split('"') {
                    if seg.contains('/') || seg.contains('\\') {
                        if let Some(file) = Path::new(seg).file_name().and_then(|f| f.to_str()) {
                            let bin = file
                                .strip_suffix(std::env::consts::EXE_SUFFIX)
                                .unwrap_or(file);
                            if !bin.is_empty() && !bins.contains(&bin.to_string()) {
                                bins.push(bin.to_string());
                            }
                        }
                    }
                }
            }
            if line.contains(']') {
                in_entrypoints = false;
            }
        }
    }
    if name.is_empty() {
        return None;
    }
    Some(EcosystemPkg {
        manager: Manager::UvTool,
        display_name: name.clone(),
        name,
        version: if version.is_empty() {
            "已安装".into()
        } else {
            version
        },
        description: None,
        homepage: None,
        bins,
        bin_path: None,
    })
}

fn detect_venv_dist_version(venv_dir: &Path, pkg_name: &str) -> Option<String> {
    let norm = pkg_name.to_ascii_lowercase().replace('-', "_");
    let lib_dir = venv_dir.join("lib");
    let entries = std::fs::read_dir(lib_dir).ok()?;
    for py_dir in entries.flatten() {
        let sp = py_dir.path().join("site-packages");
        let Ok(sp_entries) = std::fs::read_dir(sp) else {
            continue;
        };
        for item in sp_entries.flatten() {
            let fname = item.file_name().to_string_lossy().to_string();
            if let Some(stem) = fname.strip_suffix(".dist-info")
                && let Some((pkg, ver)) = stem.rsplit_once('-')
            {
                if pkg.to_ascii_lowercase().replace('-', "_") == norm && !ver.is_empty() {
                    return Some(ver.to_string());
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// pipx (`~/.local/pipx/venvs/*/pipx_metadata.json`)
// ---------------------------------------------------------------------------

pub(crate) fn scan_pipx(home: &Path) -> Vec<EcosystemPkg> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::var_os("PIPX_HOME").map(PathBuf::from) {
        roots.push(dir.join("venvs"));
    }
    roots.push(home.join(".local/pipx/venvs"));
    roots.push(home.join("pipx/venvs"));

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let meta_path = entry.path().join("pipx_metadata.json");
            if let Ok(json) = std::fs::read_to_string(meta_path)
                && let Some(pkg) = parse_pipx_metadata(&json)
                && seen.insert(pkg.name.clone())
            {
                out.push(pkg);
            }
        }
    }
    out
}

pub(crate) fn parse_pipx_metadata(json: &str) -> Option<EcosystemPkg> {
    #[derive(Deserialize)]
    struct Meta {
        main_package: MainPkg,
    }
    #[derive(Deserialize)]
    struct MainPkg {
        package: String,
        package_version: Option<String>,
        #[serde(default)]
        apps: Vec<String>,
    }
    let parsed = serde_json::from_str::<Meta>(json).ok()?;
    let name = parsed.main_package.package;
    if name.is_empty() {
        return None;
    }
    Some(EcosystemPkg {
        manager: Manager::Pipx,
        display_name: name.clone(),
        name,
        version: parsed
            .main_package
            .package_version
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "已安装".into()),
        description: None,
        homepage: None,
        bins: parsed.main_package.apps,
        bin_path: None,
    })
}

// ---------------------------------------------------------------------------
// Go binaries (`$GOBIN`, `$GOPATH/bin`, `~/go/bin`)
// ---------------------------------------------------------------------------

pub(crate) fn go_bin_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(gobin) = std::env::var_os("GOBIN").map(PathBuf::from)
        && gobin.is_absolute()
    {
        dirs.push(gobin);
    }
    if let Some(gopath) = std::env::var_os("GOPATH").map(PathBuf::from)
        && gopath.is_absolute()
    {
        dirs.push(gopath.join("bin"));
    }
    dirs.push(home.join("go/bin"));
    let mut unique = Vec::new();
    for d in dirs {
        if d.is_dir() && !unique.contains(&d) {
            unique.push(d);
        }
    }
    unique
}

pub(crate) fn scan_go_bins(home: &Path, go_path: Option<&Path>) -> Vec<EcosystemPkg> {
    let mut out = Vec::new();
    for dir in go_bin_dirs(home) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten().take(40) {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            let display = file_name
                .strip_suffix(std::env::consts::EXE_SUFFIX)
                .unwrap_or(&file_name)
                .to_string();
            let (mod_path, version) = if let Some(go) = go_path {
                let mut cmd = Command::new(go);
                cmd.args(["version", "-m"])
                    .arg(&path)
                    .stdin(Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                cmd.output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| parse_go_version_m(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or((None, None))
            } else {
                (None, None)
            };
            out.push(EcosystemPkg {
                manager: Manager::Go,
                name: mod_path.unwrap_or_else(|| display.clone()),
                display_name: display,
                version: version.unwrap_or_else(|| "已安装".into()),
                description: None,
                homepage: None,
                bins: vec![file_name],
                bin_path: Some(path),
            });
        }
    }
    out
}

pub(crate) fn parse_go_version_m(output: &str) -> (Option<String>, Option<String>) {
    let mut path = None;
    let mut version = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("path\t") {
            let p = rest.trim();
            if !p.is_empty() {
                path = Some(p.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("mod\t") {
            let cols: Vec<&str> = rest.split_whitespace().collect();
            if cols.len() >= 2 && cols[1] != "(devel)" {
                version = Some(cols[1].to_string());
            }
        }
    }
    (path, version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_crates2_json() {
        let sample = r#"{"installs":{"agent-browser 0.19.0 (registry+https://github.com/rust-lang/crates.io-index)":{"version_req":null,"bins":["agent-browser"],"profile":"release"}}}"#;
        let pkgs = parse_cargo_crates2(sample);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].manager, Manager::Cargo);
        assert_eq!(pkgs[0].name, "agent-browser");
        assert_eq!(pkgs[0].version, "0.19.0");
        assert_eq!(pkgs[0].bins, vec!["agent-browser"]);
    }

    #[test]
    fn parses_bun_global_with_node_modules_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let nm = dir.path().join("node_modules");
        std::fs::create_dir_all(nm.join("@openai/codex")).unwrap();
        std::fs::write(
            nm.join("@openai/codex/package.json"),
            r#"{"name":"@openai/codex","version":"0.180.2","description":"OpenAI Codex CLI","bin":{"codex":"bin/codex.js"}}"#,
        )
        .unwrap();
        let manifest = r#"{"dependencies":{"@openai/codex":"^0.180.0","@yaakapp/cli":"^0.3.4"}}"#;
        let pkgs = parse_bun_global(manifest, &nm);
        assert_eq!(pkgs.len(), 2);
        let codex = pkgs.iter().find(|p| p.name == "@openai/codex").unwrap();
        assert_eq!(codex.version, "0.180.2");
        assert_eq!(codex.description.as_deref(), Some("OpenAI Codex CLI"));
        assert_eq!(codex.bins, vec!["codex"]);
        let yaak = pkgs.iter().find(|p| p.name == "@yaakapp/cli").unwrap();
        assert_eq!(yaak.version, "0.3.4");
    }

    #[test]
    fn scans_npm_node_modules_including_scoped_and_skips_npm() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("npm")).unwrap();
        std::fs::write(
            dir.path().join("npm/package.json"),
            r#"{"name":"npm","version":"11.0.0"}"#,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("typescript")).unwrap();
        std::fs::write(
            dir.path().join("typescript/package.json"),
            r#"{"name":"typescript","version":"5.7.2","bin":{"tsc":"bin/tsc"}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("@anthropic-ai/claude-code")).unwrap();
        std::fs::write(
            dir.path().join("@anthropic-ai/claude-code/package.json"),
            r#"{"name":"@anthropic-ai/claude-code","version":"1.2.3","bin":"cli.js"}"#,
        )
        .unwrap();
        let pkgs = scan_node_modules_dir(dir.path(), Manager::Npm);
        assert_eq!(pkgs.len(), 2);
        assert!(!pkgs.iter().any(|p| p.name == "npm"));
        assert!(pkgs.iter().any(|p| p.name == "typescript" && p.version == "5.7.2"));
        assert!(pkgs.iter().any(|p| p.name == "@anthropic-ai/claude-code" && p.version == "1.2.3"));
    }

    #[test]
    fn parses_uv_pipx_and_go_metadata() {
        let uv = r#"
[tool]
requirements = [{ name = "ruff", specifier = "==0.8.4" }]
entrypoints = [
    { name = "ruff", install-path = "/Users/me/.local/bin/ruff" },
]
"#;
        let pkg = parse_uv_receipt(uv, "ruff").unwrap();
        assert_eq!(pkg.manager, Manager::UvTool);
        assert_eq!(pkg.name, "ruff");
        assert_eq!(pkg.version, "0.8.4");
        assert_eq!(pkg.bins, vec!["ruff"]);

        let pipx = r#"{"main_package":{"package":"httpie","package_version":"3.2.4","apps":["http","https"]}}"#;
        let p = parse_pipx_metadata(pipx).unwrap();
        assert_eq!(p.manager, Manager::Pipx);
        assert_eq!(p.name, "httpie");
        assert_eq!(p.version, "3.2.4");
        assert_eq!(p.bins, vec!["http", "https"]);

        let go_out = "/Users/me/go/bin/air: go1.24.0\n\tpath\tgithub.com/air-verse/air\n\tmod\tgithub.com/air-verse/air\tv1.61.5\th1:abc=\n";
        let (path, ver) = parse_go_version_m(go_out);
        assert_eq!(path.as_deref(), Some("github.com/air-verse/air"));
        assert_eq!(ver.as_deref(), Some("v1.61.5"));
    }

    #[test]
    fn parses_scoop_flatpak_and_mas() {
        let scoop = r#"{"version":"1.2.0","description":"Fast tool","homepage":"https://example.com","bin":["tool.exe",["alt.exe","alias"]]}"#;
        let s = parse_scoop_manifest(scoop, "mytool").unwrap();
        assert_eq!(s.manager, Manager::Scoop);
        assert_eq!(s.version, "1.2.0");
        assert_eq!(s.bins, vec!["tool", "alias"]);

        let flatpak = "org.mozilla.firefox\tFirefox\t134.0\tflathub\nmd.obsidian.Obsidian\tObsidian\t1.7.7\tflathub\n";
        let fp = parse_flatpak_list(flatpak);
        assert_eq!(fp.len(), 2);
        assert_eq!(fp[0].manager, Manager::Flatpak);
        assert_eq!(fp[0].name, "org.mozilla.firefox");
        assert_eq!(fp[0].display_name, "Firefox");
        assert_eq!(fp[0].version, "134.0");

        let mas = "497799835 Xcode (16.2)\n937984704 Amphetamine (5.3.2)\n";
        let m = parse_mas_list(mas);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].manager, Manager::Mas);
        assert_eq!(m[0].name, "497799835");
        assert_eq!(m[0].display_name, "Xcode");
        assert_eq!(m[0].version, "16.2");
    }
}
