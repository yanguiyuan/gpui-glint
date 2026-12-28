use crate::catalog::{BUILTINS, Category, Tool, windows_packages};
use crate::ecosystems::{self, EcosystemPkg};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Manager {
    Mise,
    Brew,
    BrewCask,
    WinGet,
    Scoop,
    Flatpak,
    Mas,
    Npm,
    Pnpm,
    Bun,
    Cargo,
    UvTool,
    Pipx,
    Go,
}

impl Manager {
    pub const ECOSYSTEM_ALL: &'static [Manager] = &[
        Self::Scoop,
        Self::Flatpak,
        Self::Mas,
        Self::Npm,
        Self::Pnpm,
        Self::Bun,
        Self::Cargo,
        Self::UvTool,
        Self::Pipx,
        Self::Go,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Brew => "Homebrew",
            Self::BrewCask => "Homebrew Cask",
            Self::WinGet => "WinGet",
            Self::Scoop => "Scoop",
            Self::Flatpak => "Flatpak",
            Self::Mas => "App Store (mas)",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Bun => "Bun",
            Self::Cargo => "Cargo",
            Self::UvTool => "uv tool",
            Self::Pipx => "pipx",
            Self::Go => "Go",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Brew => "Brew",
            Self::BrewCask => "Cask",
            Self::WinGet => "WinGet",
            Self::Scoop => "Scoop",
            Self::Flatpak => "Flatpak",
            Self::Mas => "MAS",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Bun => "Bun",
            Self::Cargo => "Cargo",
            Self::UvTool => "uv",
            Self::Pipx => "pipx",
            Self::Go => "Go",
        }
    }

    pub fn is_ecosystem(self) -> bool {
        matches!(
            self,
            Self::Scoop
                | Self::Flatpak
                | Self::Mas
                | Self::Npm
                | Self::Pnpm
                | Self::Bun
                | Self::Cargo
                | Self::UvTool
                | Self::Pipx
                | Self::Go
        )
    }

    pub fn from_short_tag(tag: &str) -> Option<Self> {
        match tag {
            "scoop" => Some(Self::Scoop),
            "flatpak" => Some(Self::Flatpak),
            "mas" => Some(Self::Mas),
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "bun" => Some(Self::Bun),
            "cargo" => Some(Self::Cargo),
            "uv" => Some(Self::UvTool),
            "pipx" => Some(Self::Pipx),
            "go" => Some(Self::Go),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ManagerPaths {
    pub mise: Option<PathBuf>,
    pub brew: Option<PathBuf>,
    pub winget: Option<PathBuf>,
    pub scoop: Option<PathBuf>,
    pub flatpak: Option<PathBuf>,
    pub mas: Option<PathBuf>,
    pub npm: Option<PathBuf>,
    pub pnpm: Option<PathBuf>,
    pub bun: Option<PathBuf>,
    pub cargo: Option<PathBuf>,
    pub uv: Option<PathBuf>,
    pub pipx: Option<PathBuf>,
    pub go: Option<PathBuf>,
}

impl ManagerPaths {
    pub fn get(&self, manager: Manager) -> Option<&Path> {
        match manager {
            Manager::Mise => self.mise.as_deref(),
            Manager::Brew | Manager::BrewCask => self.brew.as_deref(),
            Manager::WinGet => self.winget.as_deref(),
            Manager::Scoop => self.scoop.as_deref(),
            Manager::Flatpak => self.flatpak.as_deref(),
            Manager::Mas => self.mas.as_deref(),
            Manager::Npm => self.npm.as_deref(),
            Manager::Pnpm => self.pnpm.as_deref(),
            Manager::Bun => self.bun.as_deref(),
            Manager::Cargo => self.cargo.as_deref(),
            Manager::UvTool => self.uv.as_deref(),
            Manager::Pipx => self.pipx.as_deref(),
            Manager::Go => self.go.as_deref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutdatedInfo {
    pub current: String,
    pub latest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinaryOrigin {
    Mise,
    Homebrew,
    WinGet,
    Cargo,
    Bun,
    NodeGlobal,
    PythonTool,
    GoBin,
    SystemOrOther,
}

impl BinaryOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Homebrew => "Homebrew",
            Self::WinGet => "WinGet",
            Self::Cargo => "Cargo",
            Self::Bun => "Bun",
            Self::NodeGlobal => "npm/pnpm",
            Self::PythonTool => "uv/pipx",
            Self::GoBin => "Go",
            Self::SystemOrOther => "系统/其他",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedBinary {
    pub path: PathBuf,
    pub origin: BinaryOrigin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathConflict {
    pub tool_id: String,
    pub tool_name: String,
    pub resolved: PathBuf,
    pub origin: BinaryOrigin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub tool: Tool,
    pub manager: Manager,
    pub package: String,
    pub version: Option<String>,
    pub active_ver: Option<String>,
    pub outdated: Option<String>,
    pub old_versions: Vec<String>,
    pub local_versions: Vec<String>,
    pub available: bool,
    // In global configuration order, with the selected slot replaced by None.
    pub mise_slots: Vec<Option<String>>,
    pub bin_path: Option<PathBuf>,
}

impl Row {
    pub fn same_target(&self, other: &Self) -> bool {
        self.manager == other.manager
            && self.package.eq_ignore_ascii_case(&other.package)
            && (self.manager != Manager::Mise || self.version == other.version)
    }

    pub fn active_version(&self) -> Option<&str> {
        self.active_ver.as_deref().or(self.version.as_deref())
    }
}

fn version_tokens(s: &str) -> Vec<Result<u64, &str>> {
    let mut tokens = Vec::new();
    for seg in s.split(['.', '_', '-', '+']) {
        if seg.is_empty() {
            continue;
        }
        if let Ok(n) = seg.parse::<u64>() {
            tokens.push(Ok(n));
            continue;
        }
        // Split mixed chunks like "rc1" into "rc" and 1.
        let bytes = seg.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let is_digit = bytes[i].is_ascii_digit();
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() == is_digit {
                i += 1;
            }
            let part = &seg[start..i];
            if is_digit {
                tokens.push(part.parse::<u64>().map_or(Err(part), Ok));
            } else {
                tokens.push(Err(part));
            }
        }
    }
    tokens
}

pub(crate) fn compare_version_str(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = version_tokens(a);
    let tb = version_tokens(b);
    for (x, y) in ta.iter().zip(tb.iter()) {
        let ord = match (x, y) {
            (Ok(na), Ok(nb)) => na.cmp(nb),
            (Err(sa), Err(sb)) => sa.cmp(sb),
            (Ok(_), Err(_)) => std::cmp::Ordering::Greater,
            (Err(_), Ok(_)) => std::cmp::Ordering::Less,
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    ta.len().cmp(&tb.len())
}

fn brew_opt_active_version(brew_path: Option<&Path>, formula: &str) -> Option<String> {
    let brew = brew_path?;
    let prefix = brew.parent()?.parent()?;
    let target = std::fs::read_link(prefix.join("opt").join(formula)).ok()?;
    target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
}

fn resolve_brew_versions(
    brew_path: Option<&Path>,
    formula: &str,
    raw: &str,
) -> (String, Vec<String>) {
    let mut parts: Vec<String> = raw.split_whitespace().map(String::from).collect();
    if parts.len() <= 1 {
        return (parts.pop().unwrap_or_default(), Vec::new());
    }
    let linked = brew_opt_active_version(brew_path, formula);
    let active_idx = linked
        .as_deref()
        .and_then(|link_ver| parts.iter().position(|p| p == link_ver))
        .unwrap_or_else(|| {
            parts
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| compare_version_str(a, b))
                .map(|(i, _)| i)
                .unwrap_or(0)
        });
    let active = parts.remove(active_idx);
    parts.sort_by(|a, b| compare_version_str(b, a));
    (active, parts)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Install,
    InstallVersion(String),
    Update,
    Remove,
    UseGlobalVersion(String),
    RemoveMiseVersion(String),
    BrewCleanupFormula,
}

impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Install => "安装",
            Self::InstallVersion(_) => "安装版本",
            Self::Update => "更新",
            Self::Remove => "卸载",
            Self::UseGlobalVersion(_) => "设为全局",
            Self::RemoveMiseVersion(_) => "移除版本",
            Self::BrewCleanupFormula => "清理旧版",
        }
    }

    pub fn is_destructive(&self) -> bool {
        matches!(self, Self::Remove | Self::RemoveMiseVersion(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Operation(pub Row, pub Action);

impl Operation {
    fn commands(&self) -> Vec<Vec<String>> {
        let pkg = &self.0.package;
        let install = vec!["install".to_string(), format!("{pkg}@latest")];
        if let Action::InstallVersion(ver) = &self.1 {
            let install_ver = vec!["install".into(), format!("{pkg}@{ver}")];
            if self.0.mise_slots.len() > 1 {
                let mut args = vec!["use".into(), "--global".into()];
                for slot in &self.0.mise_slots {
                    if let Some(v) = slot.as_deref().or(Some(ver.as_str())) {
                        let spec = format!("{pkg}@{v}");
                        if !args.contains(&spec) {
                            args.push(spec);
                        }
                    }
                }
                return vec![install_ver, args];
            }
            return vec![
                install_ver,
                vec!["use".into(), "--global".into(), format!("{pkg}@{ver}")],
            ];
        }
        if let Action::UseGlobalVersion(ver) = &self.1 {
            if self.0.mise_slots.len() > 1 {
                let mut args = vec!["use".into(), "--global".into()];
                for slot in &self.0.mise_slots {
                    if let Some(v) = slot.as_deref().or(Some(ver.as_str())) {
                        let spec = format!("{pkg}@{v}");
                        if !args.contains(&spec) {
                            args.push(spec);
                        }
                    }
                }
                return vec![args];
            }
            return vec![vec!["use".into(), "--global".into(), format!("{pkg}@{ver}")]];
        }
        if let Action::RemoveMiseVersion(ver) = &self.1 {
            return vec![vec!["uninstall".into(), format!("{pkg}@{ver}")]];
        }
        if matches!(self.1, Action::BrewCleanupFormula) {
            return vec![vec!["cleanup".into(), pkg.clone()]];
        }
        if self.0.mise_slots.len() > 1 {
            let mut args = vec!["use".into(), "--global".into()];
            for slot in &self.0.mise_slots {
                if let Some(v) = slot
                    .as_deref()
                    .or(matches!(self.1, Action::Update).then_some("latest"))
                {
                    let spec = format!("{pkg}@{v}");
                    if !args.contains(&spec) {
                        args.push(spec);
                    }
                }
            }
            if matches!(self.1, Action::Remove) {
                return vec![
                    args,
                    vec![
                        "uninstall".into(),
                        format!("{pkg}@{}", self.0.version.as_deref().unwrap()),
                    ],
                ];
            }
            return vec![install, args];
        }
        let args = match (self.0.manager, &self.1) {
            (Manager::Mise, Action::Remove) => {
                let version = self.0.version.as_deref().expect("installed version");
                return vec![
                    vec!["uninstall".into(), format!("{pkg}@{version}")],
                    vec![
                        "unuse".into(),
                        "--global".into(),
                        "--no-prune".into(),
                        pkg.clone(),
                    ],
                ];
            }
            (Manager::Mise, _) => {
                return vec![
                    install,
                    vec!["use".into(), "--global".into(), format!("{pkg}@latest")],
                ];
            }
            (Manager::BrewCask, action) => {
                let verb = match action {
                    Action::Install => "install",
                    Action::Update => "upgrade",
                    Action::Remove => "uninstall",
                    _ => "upgrade",
                };
                vec![verb.into(), "--cask".into(), pkg.clone()]
            }
            (Manager::Scoop, Action::Install) => vec!["install".into(), pkg.clone()],
            (Manager::Scoop, Action::Update) => vec!["update".into(), pkg.clone()],
            (Manager::Scoop, Action::Remove) => vec!["uninstall".into(), pkg.clone()],
            (Manager::Flatpak, Action::Install) => {
                vec!["install".into(), "-y".into(), "flathub".into(), pkg.clone()]
            }
            (Manager::Flatpak, Action::Update) => vec!["update".into(), "-y".into(), pkg.clone()],
            (Manager::Flatpak, Action::Remove) => {
                vec!["uninstall".into(), "-y".into(), pkg.clone()]
            }
            (Manager::Mas, Action::Install) => vec!["install".into(), pkg.clone()],
            (Manager::Mas, Action::Update) => vec!["upgrade".into(), pkg.clone()],
            (Manager::Mas, Action::Remove) => vec!["uninstall".into(), pkg.clone()],
            (Manager::Npm, Action::Install) => vec!["install".into(), "-g".into(), pkg.clone()],
            (Manager::Npm, Action::Update) => {
                vec!["install".into(), "-g".into(), format!("{pkg}@latest")]
            }
            (Manager::Npm, Action::Remove) => vec!["uninstall".into(), "-g".into(), pkg.clone()],
            (Manager::Pnpm, Action::Install) => vec!["add".into(), "-g".into(), pkg.clone()],
            (Manager::Pnpm, Action::Update) => {
                vec!["add".into(), "-g".into(), format!("{pkg}@latest")]
            }
            (Manager::Pnpm, Action::Remove) => vec!["remove".into(), "-g".into(), pkg.clone()],
            (Manager::Bun, Action::Install) => vec!["add".into(), "-g".into(), pkg.clone()],
            (Manager::Bun, Action::Update) => {
                vec!["add".into(), "-g".into(), format!("{pkg}@latest")]
            }
            (Manager::Bun, Action::Remove) => vec!["remove".into(), "-g".into(), pkg.clone()],
            (Manager::Cargo, Action::Install | Action::Update) => {
                vec!["install".into(), pkg.clone()]
            }
            (Manager::Cargo, Action::Remove) => vec!["uninstall".into(), pkg.clone()],
            (Manager::UvTool, Action::Install) => {
                vec!["tool".into(), "install".into(), pkg.clone()]
            }
            (Manager::UvTool, Action::Update) => {
                vec!["tool".into(), "upgrade".into(), pkg.clone()]
            }
            (Manager::UvTool, Action::Remove) => {
                vec!["tool".into(), "uninstall".into(), pkg.clone()]
            }
            (Manager::Pipx, Action::Install) => vec!["install".into(), pkg.clone()],
            (Manager::Pipx, Action::Update) => vec!["upgrade".into(), pkg.clone()],
            (Manager::Pipx, Action::Remove) => vec!["uninstall".into(), pkg.clone()],
            (Manager::Go, Action::Install | Action::Update) => {
                let spec = if pkg.contains('@') {
                    pkg.clone()
                } else {
                    format!("{pkg}@latest")
                };
                vec!["install".into(), spec]
            }
            (Manager::Go, Action::Remove) => {
                return Vec::new();
            }
            (manager, action) => {
                let verb = match action {
                    Action::Install => "install",
                    Action::Update => "upgrade",
                    Action::Remove => "uninstall",
                    _ => "upgrade",
                };
                if manager == Manager::Brew {
                    vec![verb.into(), "--formula".into(), pkg.clone()]
                } else {
                    [
                        verb,
                        "--id",
                        pkg,
                        "--exact",
                        "--source",
                        "winget",
                        "--disable-interactivity",
                    ]
                    .map(String::from)
                    .to_vec()
                }
            }
        };
        vec![args]
    }

    pub fn preview(&self) -> String {
        if self.0.manager == Manager::Go && matches!(self.1, Action::Remove) {
            return match &self.0.bin_path {
                Some(path) => format!("rm {}", path.display()),
                None => "无法确定 Go 二进制文件路径".into(),
            };
        }
        let program = match self.0.manager {
            Manager::Mise => "mise",
            Manager::Brew | Manager::BrewCask => "brew",
            Manager::WinGet => "winget",
            Manager::Scoop => "scoop",
            Manager::Flatpak => "flatpak",
            Manager::Mas => "mas",
            Manager::Npm => "npm",
            Manager::Pnpm => "pnpm",
            Manager::Bun => "bun",
            Manager::Cargo => "cargo",
            Manager::UvTool => "uv",
            Manager::Pipx => "pipx",
            Manager::Go => "go",
        };
        self.commands()
            .iter()
            .map(|args| format!("{program} {}", args.join(" ")))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub(crate) fn validate_tap_name(tap: &str) -> Result<String, String> {
    let t = tap.trim();
    if t.is_empty() || t.starts_with('-') || t.contains(char::is_whitespace) {
        return Err("Tap 名称格式无效，示例：oven-sh/tap".into());
    }
    let Some((owner, repo)) = t.split_once('/') else {
        return Err("Tap 必须为 owner/repo 格式，例如 oven-sh/tap".into());
    };
    let valid_part = |s: &str| {
        !s.is_empty()
            && !s.contains('/')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid_part(owner) || !valid_part(repo) {
        return Err("Tap 名称仅支持字母、数字、-、_ 和 .".into());
    }
    Ok(t.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MaintenanceOp {
    BrewCleanup,
    BrewTap(String),
    BrewUntap(String),
    ScoopBucketAdd(String),
    FlatpakAddFlathub,
    MisePrune,
    MiseCacheClear,
    WorkspaceMiseInstall(PathBuf),
}

impl MaintenanceOp {
    pub fn label(&self) -> &'static str {
        match self {
            Self::BrewCleanup => "清理 Homebrew 缓存与旧版",
            Self::BrewTap(_) => "添加 Homebrew Tap 源",
            Self::BrewUntap(_) => "移除 Homebrew Tap 源",
            Self::ScoopBucketAdd(_) => "添加 Scoop Bucket 源",
            Self::FlatpakAddFlathub => "添加 Flathub 软件源",
            Self::MisePrune => "清理未引用的 mise 版本",
            Self::MiseCacheClear => "清空 mise 下载缓存",
            Self::WorkspaceMiseInstall(_) => "同步项目工具链",
        }
    }

    pub fn manager(&self) -> Manager {
        match self {
            Self::BrewCleanup | Self::BrewTap(_) | Self::BrewUntap(_) => Manager::Brew,
            Self::ScoopBucketAdd(_) => Manager::Scoop,
            Self::FlatpakAddFlathub => Manager::Flatpak,
            Self::MisePrune | Self::MiseCacheClear | Self::WorkspaceMiseInstall(_) => Manager::Mise,
        }
    }

    pub fn args(&self) -> Vec<String> {
        match self {
            Self::BrewCleanup => vec!["cleanup".into()],
            Self::BrewTap(tap) => vec!["tap".into(), tap.clone()],
            Self::BrewUntap(tap) => vec!["untap".into(), tap.clone()],
            Self::ScoopBucketAdd(bucket) => vec!["bucket".into(), "add".into(), bucket.clone()],
            Self::FlatpakAddFlathub => vec![
                "remote-add".into(),
                "--if-not-exists".into(),
                "flathub".into(),
                "https://dl.flathub.org/repo/flathub.flatpakrepo".into(),
            ],
            Self::MisePrune => vec!["prune".into(), "-y".into()],
            Self::MiseCacheClear => vec!["cache".into(), "clear".into()],
            Self::WorkspaceMiseInstall(_) => vec!["install".into()],
        }
    }

    pub fn preview(&self) -> String {
        let prog = match self.manager() {
            Manager::Mise => "mise",
            Manager::Brew | Manager::BrewCask => "brew",
            Manager::WinGet => "winget",
            Manager::Scoop => "scoop",
            Manager::Flatpak => "flatpak",
            _ => "mise",
        };
        match self {
            Self::WorkspaceMiseInstall(dir) => {
                format!("cd {} && {prog} {}", dir.display(), self.args().join(" "))
            }
            _ => format!("{prog} {}", self.args().join(" ")),
        }
    }

    pub fn working_dir(&self) -> Option<&Path> {
        match self {
            Self::WorkspaceMiseInstall(dir) => Some(dir.as_path()),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Single-pass PATH index (replaces repeated stat syscalls across PATH)
// ---------------------------------------------------------------------------

struct PathIndex {
    in_path: HashMap<String, PathBuf>,
    with_fallbacks: HashMap<String, PathBuf>,
}

impl PathIndex {
    fn build(home: Option<&Path>) -> Self {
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

    fn resolve_path(&self, name: &str) -> Option<PathBuf> {
        let key = if cfg!(windows) {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        };
        self.in_path.get(&key).cloned()
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        let key = if cfg!(windows) {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        };
        self.with_fallbacks.get(&key).cloned()
    }
}

fn classify_binary(path: &Path) -> BinaryOrigin {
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

fn command(path: &Path) -> Command {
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

fn read(path: &Path, args: &[&str]) -> Result<String, String> {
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

fn read_online(
    path: &Path,
    args: &[&str],
    proxy: &super::proxy::Proxy,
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

fn cached_mise_registry(path: &Path) -> Result<HashSet<String>, String> {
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
fn parse_packages(json: &str) -> Result<HashMap<String, String>, String> {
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
fn export_packages(path: &Path) -> Result<HashMap<String, String>, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("packages.json");
    let proxy = super::proxy::Proxy::detect();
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

fn parse_first_line(output: String) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(60).collect())
}

fn first_match_version(text: &str) -> String {
    text.split_whitespace()
        .find(|tok| tok.chars().any(|c| c.is_ascii_digit()))
        .unwrap_or(text)
        .to_string()
}

fn parse_brew_versions(data: &str) -> Vec<(String, String)> {
    data.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

fn formula_matches_base(formula: &str, base: &str) -> bool {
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

#[derive(Default)]
pub(crate) struct Inventory {
    winget: Option<PathBuf>,
    packages: HashMap<String, String>,
    mise: Option<PathBuf>,
    brew: Option<PathBuf>,
    pub paths: ManagerPaths,
    pub mise_version: Option<String>,
    pub brew_version: Option<String>,
    pub winget_version: Option<String>,
    pub mise_shims_in_path: bool,
    pub registry: HashSet<String>,
    pub global: HashMap<String, Vec<Version>>,
    pub all_mise: HashMap<String, Vec<Version>>,
    pub formulas: Vec<(String, String)>,
    pub casks: Vec<(String, String)>,
    pub brew_leaves: HashSet<String>,
    pub brew_taps: Vec<String>,
    pub ecosystem_pkgs: Vec<EcosystemPkg>,
    pub outdated: HashMap<(Manager, String), OutdatedInfo>,
    pub warnings: Vec<String>,
    #[cfg(target_os = "macos")]
    pub apple_versions: [Option<String>; 2],
    pub external: HashMap<String, PathBuf>,
    pub resolved_bins: HashMap<String, ResolvedBinary>,
}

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
        proxy: &super::proxy::Proxy,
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

    pub fn list_remote_versions_with_paths(
        paths: &ManagerPaths,
        tool_id: &str,
        proxy: &super::proxy::Proxy,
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
        proxy: &super::proxy::Proxy,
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
    pub fn execute(
        &self,
        op: &Operation,
        tx: async_channel::Sender<String>,
        proxy: &super::proxy::Proxy,
    ) -> Result<(), String> {
        self.execute_cancellable(op, tx, proxy, Arc::new(AtomicBool::new(false)))
    }

    pub fn execute_cancellable(
        &self,
        op: &Operation,
        tx: async_channel::Sender<String>,
        proxy: &super::proxy::Proxy,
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
        proxy: &super::proxy::Proxy,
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

fn run_command(
    path: &Path,
    args: &[String],
    cwd: Option<&Path>,
    action: &Action,
    manager: Manager,
    tx: &async_channel::Sender<String>,
    proxy: &super::proxy::Proxy,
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

fn outdated_apple_tools(line: &str) -> bool {
    line.contains("too outdated") && (line.contains("Xcode") || line.contains("Command Line Tools"))
}

#[cfg(test)]
mod tests {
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
        use super::super::Applications;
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
                .push(super::super::Job::new_operation(1, Operation(row, Action::Update)));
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
        use super::super::{Applications, NavView};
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
        use super::super::Applications;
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
        use super::super::{Applications, NavView};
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
}

#[cfg(test)]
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
        let result = inventory.execute(&Operation(row, action), tx, &super::proxy::Proxy::detect());
        let output: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(result.is_ok(), "{result:?} {output:?}");
        assert!(!output.is_empty());
    }
    assert!(bun(&Inventory::scan()).version.is_none());
}
