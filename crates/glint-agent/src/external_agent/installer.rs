//! Package manager detection and CLI quick-install routines for external agents.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
pub(crate) const BUN_DOCS_URL: &str = "https://bun.sh";

#[cfg(windows)]
pub(crate) const BUN_INSTALL_DISPLAY_COMMAND: &str = r#"powershell -c "irm bun.sh/install.ps1 | iex""#;
#[cfg(not(windows))]
pub(crate) const BUN_INSTALL_DISPLAY_COMMAND: &str = "curl -fsSL https://bun.sh/install | bash";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackageManager {
    Bun,
    Npm,
}

impl PackageManager {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Bun => "bun",
            Self::Npm => "npm",
        }
    }

    pub(crate) fn install_command(self, package: &str) -> String {
        match self {
            Self::Bun => format!("bun add -g {package}"),
            Self::Npm => format!("npm install -g {package}"),
        }
    }

    pub(crate) fn update_command(self, package: &str) -> String {
        match self {
            Self::Bun => format!("bun install -g {package}@latest"),
            Self::Npm => format!("npm install -g {package}@latest"),
        }
    }

    pub(crate) fn install_args(self, package: &str) -> [String; 3] {
        match self {
            Self::Bun => ["add".into(), "-g".into(), package.into()],
            Self::Npm => ["install".into(), "-g".into(), package.into()],
        }
    }

    pub(crate) fn update_args(self, package: &str) -> [String; 3] {
        let spec = format!("{package}@latest");
        match self {
            Self::Bun => ["install".into(), "-g".into(), spec],
            Self::Npm => ["install".into(), "-g".into(), spec],
        }
    }
}

pub(crate) fn is_bun_bin_path(path: &Path) -> bool {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    normalized.contains("/.bun/bin/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InstallRecipe {
    pub(crate) label: &'static str,
    pub(crate) package: Option<&'static str>,
    pub(crate) prefer_npm_on_windows: bool,
    pub(crate) docs_url: &'static str,
    pub(crate) note: &'static str,
}

impl InstallRecipe {
    pub(crate) fn prefers_npm(self) -> bool {
        cfg!(windows) && self.prefer_npm_on_windows
    }

    pub(crate) fn prefers_npm_for(self, installed_path: Option<&Path>) -> bool {
        if installed_path.is_some_and(is_bun_bin_path) {
            false
        } else {
            self.prefers_npm()
        }
    }

    pub(crate) fn command_for(self, pm: Option<PackageManager>) -> Option<String> {
        let pkg = self.package?;
        Some(pm.unwrap_or(PackageManager::Npm).install_command(pkg))
    }

    pub(crate) fn update_command_for(self, pm: Option<PackageManager>) -> Option<String> {
        let pkg = self.package?;
        Some(pm.unwrap_or(PackageManager::Npm).update_command(pkg))
    }
}

pub(crate) fn install_recipe_for(command: &str) -> Option<InstallRecipe> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    let stem = file_name
        .strip_suffix(".exe")
        .or_else(|| file_name.strip_suffix(".cmd"))
        .or_else(|| file_name.strip_suffix(".bat"))
        .unwrap_or(&file_name);
    match stem {
        "claude" => Some(InstallRecipe {
            label: "Claude Code CLI",
            package: Some("@anthropic-ai/claude-code"),
            prefer_npm_on_windows: false,
            docs_url: "https://docs.anthropic.com/en/docs/claude-code/overview",
            note: "优先使用 bun（更快），未安装时自动回退 npm；安装后首次运行 claude 登录账号。",
        }),
        "codex" => Some(InstallRecipe {
            label: "Codex CLI",
            package: Some("@openai/codex"),
            prefer_npm_on_windows: true,
            docs_url: "https://github.com/openai/codex",
            note: if cfg!(windows) {
                "Windows 下优先使用 npm（避免 Bun 装入点导致 daemon 复制报错）；安装后运行 codex login 登录。"
            } else {
                "优先使用 bun（更快），未安装时自动回退 npm；安装后运行 codex login 登录。"
            },
        }),
        "opencode" => Some(InstallRecipe {
            label: "OpenCode ACP",
            package: Some("opencode-ai"),
            prefer_npm_on_windows: false,
            docs_url: "https://opencode.ai",
            note: "优先使用 bun（更快），未安装时自动回退 npm。",
        }),
        "agy" => Some(InstallRecipe {
            label: "Antigravity ACP",
            package: None,
            prefer_npm_on_windows: false,
            docs_url: "https://antigravity.google",
            note: "请从官网安装 Antigravity 客户端，并确保 agy 命令已加入 PATH。",
        }),
        "claude-agent-acp" => Some(InstallRecipe {
            label: "Claude Code ACP",
            package: Some("@zed-industries/claude-agent-acp"),
            prefer_npm_on_windows: false,
            docs_url: "https://github.com/zed-industries/claude-agent-acp",
            note: "优先使用 bun（更快），未安装时自动回退 npm。",
        }),
        "codex-acp" => Some(InstallRecipe {
            label: "Codex ACP",
            package: Some("@zed-industries/codex-acp"),
            prefer_npm_on_windows: false,
            docs_url: "https://github.com/zed-industries/codex-acp",
            note: "优先使用 bun（更快），未安装时自动回退 npm。",
        }),
        _ => None,
    }
}

fn find_executable_in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    let candidate = dir.join(name);
    #[cfg(windows)]
    {
        if candidate.extension().is_none() {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = candidate.with_extension(ext);
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        if candidate
            .metadata()
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
        {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
fn resolve_windows_executable(bin_path: &Path) -> PathBuf {
    if bin_path.extension().is_none() {
        for ext in ["exe", "cmd", "bat"] {
            let with_ext = bin_path.with_extension(ext);
            if with_ext.is_file() {
                return with_ext;
            }
        }
    }
    bin_path.to_path_buf()
}

pub(crate) fn detect_command_installed(command: &str) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.components().count() > 1 || path.is_absolute() {
        #[cfg(windows)]
        {
            let resolved = resolve_windows_executable(path);
            return resolved.is_file().then_some(resolved);
        }
        #[cfg(not(windows))]
        {
            return path.is_file().then(|| path.to_path_buf());
        }
    }
    for dir in crate::executable::search_directories() {
        if let Some(found) = find_executable_in_dir(&dir, trimmed) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn detect_package_manager(prefer_npm: bool) -> Option<(PackageManager, PathBuf)> {
    let order = if prefer_npm {
        [(PackageManager::Npm, "npm"), (PackageManager::Bun, "bun")]
    } else {
        [(PackageManager::Bun, "bun"), (PackageManager::Npm, "npm")]
    };
    for (pm, cmd) in order {
        if let Some(path) = detect_command_installed(cmd) {
            return Some((pm, path));
        }
    }
    None
}

pub(crate) fn tail_install_output(stdout: &str, stderr: &str, max_lines: usize) -> String {
    let mut lines: Vec<&str> = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.len() > max_lines {
        lines = lines.split_off(lines.len() - max_lines);
    }
    lines.join("\n")
}

pub(crate) async fn run_package_global_install(
    package: &'static str,
    prefer_npm: bool,
    installed_path: Option<PathBuf>,
) -> Result<(PackageManager, String), String> {
    let updating = installed_path.is_some();
    let prefer_npm = if installed_path.as_deref().is_some_and(is_bun_bin_path) {
        false
    } else {
        prefer_npm
    };
    let (pm, bin_path) = detect_package_manager(prefer_npm).ok_or_else(|| {
        "未检测到 bun 或 npm，请先点击下方「安装 Bun」，或安装 Node.js（https://nodejs.org）后重试。"
            .to_owned()
    })?;
    let args = if updating {
        pm.update_args(package)
    } else {
        pm.install_args(package)
    };
    let mut cmd = {
        #[cfg(windows)]
        {
            let resolved = resolve_windows_executable(&bin_path);
            let is_script = resolved
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
            if is_script {
                let mut c = crate::child_process::async_command("cmd.exe");
                c.args(["/D", "/C"]).arg(&resolved).args(&args);
                c
            } else {
                let mut c = crate::child_process::async_command(&resolved);
                c.args(&args);
                c
            }
        }
        #[cfg(not(windows))]
        {
            let mut c = crate::child_process::async_command(&bin_path);
            c.args(&args);
            c
        }
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let pm_label = pm.label();
    let action_label = if updating { "更新" } else { "安装" };
    let output = tokio::time::timeout(INSTALL_TIMEOUT, cmd.output())
        .await
        .map_err(|_| {
            format!(
                "通过 {pm_label} {action_label} `{package}` 超时（超过 {} 秒），请检查网络或代理设置。",
                INSTALL_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| format!("无法启动 {pm_label} {action_label} `{package}`：{e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        Ok((pm, tail_install_output(&stdout, &stderr, 6)))
    } else {
        let code = output
            .status
            .code()
            .map(|c| format!("退出码 {c}"))
            .unwrap_or_else(|| "异常终止".into());
        let tail = tail_install_output(&stdout, &stderr, 8);
        if tail.is_empty() {
            Err(format!("通过 {pm_label} {action_label} `{package}` 失败（{code}）。"))
        } else {
            Err(format!(
                "通过 {pm_label} {action_label} `{package}` 失败（{code}）：\n{tail}"
            ))
        }
    }
}

pub(crate) async fn run_bun_install() -> Result<String, String> {
    let mut cmd = {
        #[cfg(windows)]
        {
            let mut c = crate::child_process::async_command("powershell.exe");
            c.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "irm bun.sh/install.ps1 | iex",
            ]);
            c
        }
        #[cfg(not(windows))]
        {
            let mut c = crate::child_process::async_command("sh");
            c.args(["-c", "curl -fsSL https://bun.sh/install | bash"]);
            c
        }
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(INSTALL_TIMEOUT, cmd.output())
        .await
        .map_err(|_| {
            format!(
                "安装 Bun 超时（超过 {} 秒），请检查网络或代理设置。",
                INSTALL_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| format!("无法启动 Bun 安装脚本：{e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        Ok(tail_install_output(&stdout, &stderr, 6))
    } else {
        let code = output
            .status
            .code()
            .map(|c| format!("退出码 {c}"))
            .unwrap_or_else(|| "异常终止".into());
        let tail = tail_install_output(&stdout, &stderr, 8);
        if tail.is_empty() {
            Err(format!("安装 Bun 失败（{code}）。"))
        } else {
            Err(format!("安装 Bun 失败（{code}）：\n{tail}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_recipes_match_known_commands_and_windows_codex_prefers_npm() {
        let codex = install_recipe_for("C:\\Users\\demo\\codex.CMD").unwrap();
        assert_eq!(codex.package, Some("@openai/codex"));
        assert!(codex.prefer_npm_on_windows);
        assert_eq!(codex.prefers_npm(), cfg!(windows));
        assert_eq!(
            codex.command_for(Some(PackageManager::Npm)).as_deref(),
            Some("npm install -g @openai/codex")
        );
        assert_eq!(
            codex.command_for(Some(PackageManager::Bun)).as_deref(),
            Some("bun add -g @openai/codex")
        );

        let claude = install_recipe_for("claude.exe").unwrap();
        assert_eq!(claude.package, Some("@anthropic-ai/claude-code"));
        assert!(!claude.prefers_npm());

        let agy = install_recipe_for("agy").unwrap();
        assert!(agy.package.is_none());
        assert!(agy.command_for(Some(PackageManager::Bun)).is_none());

        assert!(install_recipe_for("   ").is_none());
        assert!(install_recipe_for("unknown-cli").is_none());
    }

    #[test]
    fn tail_install_output_trims_blanks_and_limits_lines() {
        let out = tail_install_output("a\n\nb\nc\n", "e1\n   \ne2\n", 3);
        assert_eq!(out, "a\nb\nc");
    }

    #[test]
    fn bun_bin_path_switches_codex_update_to_bun_install_latest() {
        let codex = install_recipe_for("codex").unwrap();
        let bun_codex = Path::new(r"C:\Users\demo\.bun\bin\codex.exe");
        let npm_codex = Path::new(r"C:\Users\demo\AppData\Roaming\npm\codex.cmd");

        assert!(is_bun_bin_path(bun_codex));
        assert!(is_bun_bin_path(Path::new("/Users/demo/.bun/bin/codex")));
        assert!(!is_bun_bin_path(npm_codex));

        assert!(!codex.prefers_npm_for(Some(bun_codex)));
        assert_eq!(codex.prefers_npm_for(Some(npm_codex)), cfg!(windows));
        assert_eq!(
            codex.update_command_for(Some(PackageManager::Bun)).as_deref(),
            Some("bun install -g @openai/codex@latest")
        );
        assert_eq!(
            PackageManager::Bun.update_args("@openai/codex"),
            [
                "install".to_owned(),
                "-g".to_owned(),
                "@openai/codex@latest".to_owned()
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_find_executable_prefers_cmd_over_extensionless_shim() {
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("npm");
        let cmd = dir.path().join("npm.cmd");
        std::fs::write(&shim, "#!/bin/sh\n").unwrap();
        std::fs::write(&cmd, "@echo off\r\n").unwrap();

        assert_eq!(find_executable_in_dir(dir.path(), "npm"), Some(cmd.clone()));
        assert_eq!(resolve_windows_executable(&shim), cmd);
    }
}
