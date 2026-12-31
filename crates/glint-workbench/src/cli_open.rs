use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, PartialEq, Eq)]
pub enum CliAction {
    Help,
    Version,
    RegisterMd,
    UnregisterMd,
    Launch { markdown_files: Vec<PathBuf> },
}

pub fn parse_cli_args<I, S>(args: I, cwd: &Path) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut files = Vec::new();
    let mut literal_only = false;
    for raw in args.into_iter().skip(1) {
        let arg = raw.as_ref();
        if !literal_only {
            match arg {
                "-h" | "--help" => return CliAction::Help,
                "-V" | "--version" => return CliAction::Version,
                "--register-md" => return CliAction::RegisterMd,
                "--unregister-md" => return CliAction::UnregisterMd,
                "--" => {
                    literal_only = true;
                    continue;
                }
                _ if arg.starts_with('-') => continue,
                _ => {}
            }
        }
        if let Some(path) = normalize_cli_path(arg, cwd) {
            files.push(path);
        }
    }
    CliAction::Launch {
        markdown_files: files,
    }
}

pub fn print_help() {
    if !cfg!(feature = "markdown") {
        println!("用法：glint-workbench [--help | --version]");
        println!("此版本未启用 Markdown 编辑器。");
        return;
    }
    println!("用法：glint-workbench [选项] [Markdown 文件路径...]");
    println!("  不带参数时打开工作台；传入 .md / .markdown 路径时直接打开 Markdown 编辑器。");
    println!("  若工作台已在运行，会自动将文件转发到当前窗口并置前显示。");
    println!();
    println!("选项：");
    println!("  -h, --help           显示此帮助信息");
    println!("  -V, --version        显示版本号");
    println!("  --register-md        (Windows) 绑定 .md / .markdown 默认打开方式");
    println!("  --unregister-md      (Windows) 取消 .md / .markdown 文件关联");
}

pub fn normalize_cli_path(raw: &str, cwd: &Path) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = if gpui_glint::paths::strip_file_uri(trimmed).is_some() {
        decode_file_url_path(trimmed)?
    } else {
        gpui_glint::paths::normalize_path_str(trimmed).into_owned()
    };
    let path = PathBuf::from(&decoded);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(cwd.join(path))
    }
}

pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "mkdn"
            )
        })
}

fn decode_file_url_path(uri: &str) -> Option<String> {
    // Handle file:///C:/foo, file://localhost/Users/foo, file:///Users/foo,
    // verbatim prefixes, and bare URI path components like /C:/foo.
    let stripped = if let Some(rest) = uri.strip_prefix("file://localhost") {
        let rewritten = format!("file://{rest}");
        std::borrow::Cow::Owned(gpui_glint::paths::strip_file_uri(&rewritten)?.into_owned())
    } else if uri.starts_with("file://") {
        gpui_glint::paths::strip_file_uri(uri)?
    } else {
        let trimmed = uri.trim_start_matches('/');
        let normalized = gpui_glint::paths::normalize_windows_verbatim_path(trimmed);
        let bytes = normalized.as_bytes();
        if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
            || normalized.starts_with(r"\\")
        {
            normalized
        } else {
            std::borrow::Cow::Borrowed(uri)
        }
    };
    let bytes = percent_decode(&stripped);
    String::from_utf8(bytes).ok()
}

fn percent_decode(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support/Glint Workbench"))
        .unwrap_or_else(|| std::env::temp_dir().join("glint-workbench"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Glint Workbench"))
        .unwrap_or_else(|| std::env::temp_dir().join("glint-workbench"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_STATE_HOME")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(|d| PathBuf::from(d).join("glint-workbench"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/glint-workbench"))
        })
        .unwrap_or_else(|| std::env::temp_dir().join("glint-workbench"));
    base
}

pub fn ipc_endpoint_path() -> PathBuf {
    app_data_dir().join("workbench-open-ipc.json")
}

pub struct IpcGuard {
    path: PathBuf,
    token: String,
}

impl Drop for IpcGuard {
    fn drop(&mut self) {
        if let Ok(content) = std::fs::read_to_string(&self.path)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&content)
            && val["token"].as_str() == Some(self.token.as_str())
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub fn start_ipc_listener(
    endpoint_path: PathBuf,
) -> std::io::Result<(
    IpcGuard,
    async_channel::Sender<Vec<PathBuf>>,
    async_channel::Receiver<Vec<PathBuf>>,
)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let token = format!("{}-{nanos:x}-{:x}", std::process::id(), port);

    if let Some(parent) = endpoint_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let meta = serde_json::json!({
        "port": port,
        "token": token,
        "pid": std::process::id(),
    });
    std::fs::write(&endpoint_path, meta.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&endpoint_path, std::fs::Permissions::from_mode(0o600));
    }

    let (tx, rx) = async_channel::unbounded::<Vec<PathBuf>>();
    let thread_tx = tx.clone();
    let expected_token = token.clone();
    std::thread::Builder::new()
        .name("glint-workbench-ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.len() > 65_536 {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                    continue;
                };
                if req["token"].as_str() != Some(expected_token.as_str()) {
                    continue;
                }
                let paths: Vec<PathBuf> = req["paths"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str())
                            .map(PathBuf::from)
                            .collect()
                    })
                    .unwrap_or_default();
                if !cfg!(feature = "markdown") && !paths.is_empty() {
                    let _ = (&stream).write_all(b"unsupported\n");
                    continue;
                }
                if thread_tx.send_blocking(paths).is_err() {
                    break;
                }
                let mut writer = stream;
                let _ = writer.write_all(b"ok\n");
                let _ = writer.flush();
            }
        })?;

    Ok((
        IpcGuard {
            path: endpoint_path,
            token,
        },
        tx,
        rx,
    ))
}

#[allow(dead_code)]
pub fn try_forward_to_running(endpoint_path: &Path, paths: &[PathBuf]) -> bool {
    let Ok(content) = std::fs::read_to_string(endpoint_path) else {
        return false;
    };
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(&content) else {
        return false;
    };
    let Some(port) = meta["port"].as_u64().and_then(|p| u16::try_from(p).ok()) else {
        return false;
    };
    let Some(token) = meta["token"].as_str() else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(600)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let path_strings: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let payload = serde_json::json!({
        "token": token,
        "paths": path_strings,
    });
    let Ok(mut encoded) = serde_json::to_string(&payload) else {
        return false;
    };
    encoded.push('\n');
    if stream.write_all(encoded.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    reader.read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_and_resolves_relative_markdown_paths() {
        let cwd = Path::new("/workspace/docs");
        assert_eq!(
            parse_cli_args(["glint-workbench", "--help"], cwd),
            CliAction::Help
        );
        assert_eq!(
            parse_cli_args(["glint-workbench", "--version"], cwd),
            CliAction::Version
        );
        assert_eq!(
            parse_cli_args(["glint-workbench", "--register-md"], cwd),
            CliAction::RegisterMd
        );
        assert_eq!(
            parse_cli_args(["glint-workbench", "--unregister-md"], cwd),
            CliAction::UnregisterMd
        );
        assert_eq!(
            parse_cli_args(
                [
                    "glint-workbench",
                    "README.md",
                    "/tmp/notes.markdown",
                    "file:///tmp/my%20doc.md"
                ],
                cwd
            ),
            CliAction::Launch {
                markdown_files: vec![
                    PathBuf::from("/workspace/docs/README.md"),
                    PathBuf::from("/tmp/notes.markdown"),
                    PathBuf::from("/tmp/my doc.md"),
                ],
            }
        );
    }

    #[test]
    fn decodes_windows_file_urls_without_leading_slash() {
        assert_eq!(
            decode_file_url_path("/C:/Users/demo/notes%201.md").as_deref(),
            Some("C:/Users/demo/notes 1.md")
        );
    }

    #[test]
    fn ipc_forwards_markdown_paths_between_instances() {
        let dir = std::env::temp_dir().join(format!(
            "glint-wb-ipc-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let endpoint = dir.join("ipc.json");
        let (guard, _tx, rx) = start_ipc_listener(endpoint.clone()).expect("start ipc");
        let target = PathBuf::from("/tmp/example.md");
        let accepted = try_forward_to_running(&endpoint, std::slice::from_ref(&target));
        assert_eq!(accepted, cfg!(feature = "markdown"));
        if accepted {
            assert_eq!(rx.recv_blocking().unwrap(), vec![target]);
        }
        // A second launch without files should still focus the existing window.
        assert!(try_forward_to_running(&endpoint, &[]));
        assert!(rx.recv_blocking().unwrap().is_empty());
        drop(guard);
        assert!(!endpoint.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
