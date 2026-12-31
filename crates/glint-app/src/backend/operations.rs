use super::*;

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
    pub(super) fn commands(&self) -> Vec<Vec<String>> {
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
                format!(
                    "cd {} && {prog} {}",
                    gpui_glint::paths::display_path(dir),
                    self.args().join(" ")
                )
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
