//! `glint-agent`-specific shell launch configuration (SSH, Git Bash, PowerShell,
//! Unix login PATH, and Vault environment injection) feeding `gpui_glint::components::TerminalLaunchConfig`.

use super::*;
use gpui_glint::components::{TerminalLaunchConfig, TerminalShellConfig, task_completion_script};

#[cfg(windows)]
pub(super) fn git_bash_startup(bash: &Path) -> Result<(Vec<String>, PathBuf), String> {
    let base = bash
        .parent()
        .and_then(Path::parent)
        .ok_or("Git Bash 路径无效")?;
    let git = [
        base.join("cmd/git.exe"),
        base.join("bin/git.exe"),
        base.join("mingw64/bin/git.exe"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .ok_or("Git Bash 安装中找不到 Git 可执行文件")?;
    let git = crate::executable::resolve(&git.to_string_lossy(), base);
    let directory =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("无法定位本机应用数据目录")?)
            .join("Glint/terminal");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let directory = directory.canonicalize().map_err(|e| e.to_string())?;
    let path = directory.join("git-bash-init.bash");
    let before = crate::atomic_file::current(&path)?;
    let content = include_str!("../../assets/git-bash-init.bash");
    if before.as_deref() != Some(content) {
        if let Err(error) = crate::atomic_file::replace(&path, before.as_deref(), content) {
            if crate::atomic_file::current(&path)?.as_deref() != Some(content) {
                return Err(error);
            }
        }
    }
    let rc = path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    Ok((
        vec!["--rcfile".into(), rc, "-i".into()],
        git.parent().unwrap().into(),
    ))
}

pub(super) fn normalize_terminal_working_dir(root: &Path) -> PathBuf {
    let clean = gpui_glint::paths::display_path(root);
    let path = PathBuf::from(clean);
    #[cfg(windows)]
    if let Ok(canon) = path.canonicalize() {
        return PathBuf::from(gpui_glint::paths::display_path(&canon));
    }
    path
}

pub(super) fn resolve_launch_config(
    root: &Path,
    command: Option<&str>,
    completion_token: Option<&str>,
) -> Result<TerminalLaunchConfig, String> {
    let command_pair = command.zip(completion_token);
    if let Ok(remote) = ssh_project::Remote::from_path(root) {
        let mut args = vec!["-tt".into()];
        if let Some(port) = remote.port {
            args.extend(["-p".into(), port.to_string()]);
        }
        let launch = if let Some((command, token)) = command_pair {
            let script = task_completion_script(command, token, false);
            format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -lic {}",
                ssh_project::quote(&remote.directory),
                ssh_project::quote(&script)
            )
        } else {
            format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -l",
                ssh_project::quote(&remote.directory)
            )
        };
        args.extend([remote.target, launch]);
        let mut cfg = TerminalLaunchConfig {
            working_directory: None,
            command: command.map(str::to_owned),
            env: Vec::new(),
            shell: Some(TerminalShellConfig::new("ssh", args, "SSH")),
            completion_token: completion_token.map(str::to_owned),
            disable_local_path_links: true,
        };
        cfg.working_directory = Some(root.to_path_buf());
        return Ok(cfg);
    }

    let working_dir = normalize_terminal_working_dir(root);
    let mut cfg = TerminalLaunchConfig::new(working_dir);
    cfg.command = command.map(str::to_owned);
    cfg.completion_token = completion_token.map(str::to_owned);

    #[cfg(windows)]
    {
        let git = crate::executable::resolve("git", root);
        let mut candidates = Vec::new();
        if let Some(base) = git.parent().and_then(Path::parent) {
            candidates.extend([base.join("bin/bash.exe"), base.join("usr/bin/bash.exe")]);
            if let Some(parent) = base.parent() {
                candidates.push(parent.join("bin/bash.exe"));
            }
        }
        for name in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(name) {
                candidates.extend([
                    PathBuf::from(&base).join("Git/bin/bash.exe"),
                    PathBuf::from(base).join("Programs/Git/bin/bash.exe"),
                ]);
            }
        }
        if let Some(bash) = candidates.into_iter().find(|path| path.is_file()) {
            let bash = crate::executable::resolve(&bash.to_string_lossy(), root);
            let (mut args, git_bin) = git_bash_startup(&bash)?;
            if let Some((command, token)) = command_pair {
                args.extend(["-c".into(), task_completion_script(command, token, false)]);
            }
            cfg.shell = Some(TerminalShellConfig::new(
                bash.to_string_lossy().into_owned(),
                args,
                "Git Bash",
            ));
            cfg.env.push((
                "GLINT_NATIVE_GIT_BIN".into(),
                git_bin.to_string_lossy().into_owned(),
            ));
            cfg.env.push(("CHERE_INVOKING".into(), "1".into()));
            cfg.env.push(("MSYSTEM".into(), "MINGW64".into()));
        } else {
            let mut args = vec!["-NoLogo".into()];
            if let Some((command, token)) = command_pair {
                args.extend([
                    "-Command".into(),
                    task_completion_script(command, token, true),
                ]);
            }
            cfg.shell = Some(TerminalShellConfig::new(
                "powershell.exe",
                args,
                "PowerShell",
            ));
        }
    }

    #[cfg(not(windows))]
    {
        cfg.env.push((
            "PATH".into(),
            crate::user_path::env_value().to_string_lossy().into_owned(),
        ));
        if let Some((command, token)) = command_pair {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            cfg.shell = Some(TerminalShellConfig::new(
                shell,
                vec!["-lic".into(), task_completion_script(command, token, false)],
                "Shell",
            ));
        }
    }

    crate::vault_environment::with_variables(|name, value| {
        cfg.env.push((name.to_owned(), value.to_owned()));
    });
    Ok(cfg)
}
