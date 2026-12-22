//! One-click installation helpers for common Language Server Protocol (LSP) binaries.

use std::{
    ffi::OsStr,
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspInstallSpec {
    pub binary: &'static str,
    pub display_command: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
}

/// Resolve a one-click install command for known language server binaries.
pub fn install_spec_for_binary(binary: &str) -> Option<LspInstallSpec> {
    let normalized = binary
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(binary)
        .trim()
        .to_ascii_lowercase();
    let stem = normalized.strip_suffix(".exe").unwrap_or(&normalized);

    match stem {
        "rust-analyzer" => Some(LspInstallSpec {
            binary: "rust-analyzer",
            display_command: "rustup component add rust-analyzer",
            program: "rustup",
            args: &["component", "add", "rust-analyzer"],
        }),
        "gopls" => Some(LspInstallSpec {
            binary: "gopls",
            display_command: "go install golang.org/x/tools/gopls@latest",
            program: "go",
            args: &["install", "golang.org/x/tools/gopls@latest"],
        }),
        "typescript-language-server" => Some(LspInstallSpec {
            binary: "typescript-language-server",
            display_command: "npm install -g typescript-language-server typescript",
            program: npm_program(),
            args: &["install", "-g", "typescript-language-server", "typescript"],
        }),
        "pyright-langserver" | "pyright" => Some(LspInstallSpec {
            binary: "pyright-langserver",
            display_command: "npm install -g pyright",
            program: npm_program(),
            args: &["install", "-g", "pyright"],
        }),
        "basedpyright-langserver" | "basedpyright" => Some(LspInstallSpec {
            binary: "basedpyright-langserver",
            display_command: "pip install basedpyright",
            program: "pip",
            args: &["install", "basedpyright"],
        }),
        "pylsp" => Some(LspInstallSpec {
            binary: "pylsp",
            display_command: "pip install python-lsp-server",
            program: "pip",
            args: &["install", "python-lsp-server"],
        }),
        "vscode-json-language-server"
        | "vscode-html-language-server"
        | "vscode-css-language-server" => Some(LspInstallSpec {
            binary: "vscode-langservers-extracted",
            display_command: "npm install -g vscode-langservers-extracted",
            program: npm_program(),
            args: &["install", "-g", "vscode-langservers-extracted"],
        }),
        "yaml-language-server" => Some(LspInstallSpec {
            binary: "yaml-language-server",
            display_command: "npm install -g yaml-language-server",
            program: npm_program(),
            args: &["install", "-g", "yaml-language-server"],
        }),
        "taplo" => Some(LspInstallSpec {
            binary: "taplo",
            display_command: "cargo install taplo-cli --locked",
            program: "cargo",
            args: &["install", "taplo-cli", "--locked"],
        }),
        _ => None,
    }
}

fn npm_program() -> &'static str {
    #[cfg(windows)]
    {
        "npm.cmd"
    }
    #[cfg(not(windows))]
    {
        "npm"
    }
}

/// Heuristic check for whether a language server error indicates a missing binary/component.
pub fn is_missing_server_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    error.contains("未找到")
        || error.contains("请安装")
        || lower.contains("not found")
        || lower.contains("rustup component add")
        || lower.contains("no such file")
}

/// Run the install command synchronously without allocating a console window.
/// Pass `effective_path` to override `PATH` with the user's shell PATH.
pub fn install_language_server(
    spec: &LspInstallSpec,
    effective_path: Option<&OsStr>,
) -> Result<String, String> {
    let mut cmd = Command::new(spec.program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    if let Some(path) = effective_path {
        cmd.env("PATH", path);
    }
    let output = cmd
        .args(spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                format!("未找到安装工具 `{}`，请先安装对应工具链", spec.program)
            } else {
                format!("无法执行 `{}`：{err}", spec.display_command)
            }
        })?;

    if output.status.success() {
        return Ok(format!("已执行 `{}`", spec.display_command));
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = tail_message(if !stderr.trim().is_empty() {
        &stderr
    } else {
        &stdout
    });
    if detail.is_empty() {
        Err(format!(
            "安装命令 `{}` 执行失败（退出码 {:?}）",
            spec.display_command,
            output.status.code()
        ))
    } else {
        Err(format!("安装失败：{detail}"))
    }
}

fn tail_message(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = if lines.len() > 3 {
        &lines[lines.len() - 3..]
    } else {
        &lines[..]
    };
    let joined = tail.join(" · ");
    if joined.chars().count() > 240 {
        let truncated: String = joined.chars().take(240).collect();
        format!("{truncated}…")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_language_servers_including_exe_suffix_and_paths() {
        let ra = install_spec_for_binary("rust-analyzer").unwrap();
        assert_eq!(ra.display_command, "rustup component add rust-analyzer");

        let gopls = install_spec_for_binary(r"C:\Go\bin\gopls.exe").unwrap();
        assert_eq!(
            gopls.display_command,
            "go install golang.org/x/tools/gopls@latest"
        );

        let ts = install_spec_for_binary("typescript-language-server").unwrap();
        assert!(ts.display_command.contains("typescript-language-server"));

        assert!(install_spec_for_binary("custom-unknown-lsp").is_none());
    }

    #[test]
    fn detects_missing_server_error_messages() {
        assert!(is_missing_server_error(
            "未找到可用的 rust-analyzer，请运行 rustup component add rust-analyzer"
        ));
        assert!(is_missing_server_error("请安装 gopls 并将它加入 PATH"));
        assert!(!is_missing_server_error("gopls 初始化超时"));
    }
}
