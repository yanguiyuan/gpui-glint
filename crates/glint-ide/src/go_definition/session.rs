//! LSP server child-process session, JSON-RPC transport, and live file watching.

use super::*;

pub(super) struct Session {
    kind: Server,
    pub(super) child: Child,
    reader: JoinHandle<()>,
    input: ChildStdin,
    pub(super) messages: mpsc::Receiver<io::Result<Value>>,
    next_id: u64,
    document: Option<(Url, SharedString)>,
    pub(super) watcher: Option<notify::RecommendedWatcher>,
    changes: Changes,
    diagnostics: Arc<Mutex<DiagnosticsStore>>,
    diag_rev: watch::Sender<u64>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Session {
    pub(super) async fn start(
        root: &Path,
        kind: &Server,
        diagnostics: Arc<Mutex<DiagnosticsStore>>,
        diag_rev: watch::Sender<u64>,
    ) -> Result<Self, String> {
        let root = tokio::fs::canonicalize(root)
            .await
            .map_err(|_| "无法打开项目目录")?;
        let root_uri = file_uri(&root).ok_or("无法读取项目路径")?;
        let binary = match kind.binary() {
            "rust-analyzer" => resolve_rust_analyzer().await?,
            "bun" => resolve_or_install_bun().await?,
            other => other.into(),
        };
        let mut command = crate::child_process::async_command(binary);
        command.args(&kind.command[1..]);
        let mut child = command
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    format!("请安装 {} 并将它加入 PATH", kind.binary())
                } else {
                    format!("无法启动 {}：{error}", kind.binary())
                }
            })?;
        let input = child.stdin.take().expect("piped language server stdin");
        let output = child.stdout.take().expect("piped language server stdout");
        let (sender, messages) = mpsc::channel(16);
        let reader = tokio::spawn(read_messages(output, sender));
        let changes = Changes::default();
        *changes.lock().unwrap() = Some(HashMap::new());
        let watcher = watch(&root, changes.clone(), kind.clone()).ok();
        let mut session = Self {
            kind: kind.clone(),
            child,
            reader,
            input,
            messages,
            next_id: 0,
            document: None,
            watcher,
            changes,
            diagnostics,
            diag_rev,
        };
        let result = tokio::time::timeout(
            TIMEOUT,
            session.request(
                "initialize",
                json!({
                    "processId": std::process::id(),
                    "rootUri": root_uri.as_str(),
                    "capabilities": {
                        "textDocument": {
                            "publishDiagnostics": { "relatedInformation": true },
                            "hover": { "contentFormat": ["markdown", "plaintext"] },
                            "signatureHelp": { "signatureInformation": { "documentationFormat": ["markdown", "plaintext"] } },
                            "completion": { "completionItem": { "snippetSupport": false } },
                            "documentHighlight": {},
                            "implementation": {},
                            "rename": { "prepareSupport": false },
                            "codeAction": { "codeActionLiteralSupport": { "codeActionKind": { "valueSet": ["quickfix", "refactor", "source"] } } },
                            "callHierarchy": {}
                        }
                    },
                    "initializationOptions": if kind.binary() == "gopls" { json!({ "diagnosticsTrigger": "Edit" }) } else { json!({}) },
                }),
            ),
        )
        .await
        .map_err(|_| format!("{} 初始化超时", kind.binary()))?
        .map_err(|error| format!("无法初始化 {}：{error}", kind.binary()))?;
        if let Some(message) = result.pointer("/error/message").and_then(Value::as_str) {
            return Err(format!("无法初始化 {}：{message}", kind.binary()));
        }
        session
            .notify("initialized", json!({}))
            .await
            .map_err(|error| error.to_string())?;
        Ok(session)
    }

    pub(super) fn changes_lost(&self) -> bool {
        self.changes.lock().unwrap().is_none()
    }

    /// rust-analyzer answers with nothing (or "content modified") while it is still
    /// loading the workspace, so retry until it is ready.
    pub(super) async fn definition_ready(&mut self, lookup: &Lookup) -> io::Result<Value> {
        let mut attempts = 0;
        loop {
            let response = self.definition(lookup).await?;
            let loading = lookup.action == LookupKind::Definition
                && self.kind.language == "rust"
                && (response["result"].is_null()
                    || response["result"].as_array().is_some_and(Vec::is_empty)
                    || response.pointer("/error/code").and_then(Value::as_i64) == Some(-32801));
            attempts += 1;
            if !loading || attempts >= 60 {
                return Ok(response);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    pub(super) async fn flush_watched_changes(&mut self) -> io::Result<()> {
        let changes = self.changes.lock().unwrap().as_mut().map(std::mem::take);
        let changes = changes.ok_or_else(|| io::Error::other("项目文件变化过多，请重试"))?;
        if changes.is_empty() {
            return Ok(());
        }
        let mut open_doc_changed = false;
        let open_uri = self.document.as_ref().map(|(uri, _)| uri.clone());
        let mut saved_uris = Vec::new();
        let notifications: Vec<_> = changes
            .into_iter()
            .filter_map(|(path, kind)| {
                let exists = path.exists();
                let canonical = if exists {
                    std::fs::canonicalize(&path).unwrap_or(path)
                } else {
                    path
                };
                let uri = file_uri(&canonical)?;
                let kind = if !exists {
                    3
                } else if kind == 3 {
                    1
                } else {
                    kind
                };
                if open_uri.as_ref() == Some(&uri) {
                    open_doc_changed = true;
                }
                if exists && kind != 3 {
                    saved_uris.push((uri.clone(), canonical));
                }
                Some(json!({ "uri": uri.as_str(), "type": kind }))
            })
            .collect();
        if !notifications.is_empty() {
            self.notify(
                "workspace/didChangeWatchedFiles",
                json!({ "changes": notifications }),
            )
            .await?;
        }
        // If the currently `didOpen`-ed document changed on disk (e.g. external edit or save),
        // close the stale in-memory overlay so the server reloads fresh disk content and
        // notify `didSave` so servers like rust-analyzer re-run flycheck diagnostics.
        if open_doc_changed
            && let Some((uri, _)) = self.document.take()
        {
            self.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri.as_str() } }),
            )
            .await?;
            if let Some((_, path)) = saved_uris.iter().find(|(u, _)| u == &uri)
                && let Ok(text) = tokio::fs::read_to_string(path).await
            {
                let source: SharedString = text.into();
                self.open_document(&uri, &source).await?;
                self.notify(
                    "textDocument/didSave",
                    json!({ "textDocument": { "uri": uri.as_str() } }),
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn definition(&mut self, lookup: &Lookup) -> io::Result<Value> {
        self.flush_watched_changes().await?;
        self.open_document(&lookup.uri, &lookup.source).await?;
        let mut params = json!({
            "textDocument": { "uri": lookup.uri.as_str() },
            "position": { "line": lookup.line, "character": lookup.character }
        });
        let method = match &lookup.action {
            LookupKind::Definition => "textDocument/definition",
            LookupKind::Implementation => "textDocument/implementation",
            LookupKind::References => {
                params["context"] = json!({"includeDeclaration": false});
                "textDocument/references"
            }
            LookupKind::DocumentSymbols => {
                params = json!({ "textDocument": { "uri": lookup.uri.as_str() } });
                "textDocument/documentSymbol"
            }
            LookupKind::Hover => "textDocument/hover",
            LookupKind::SignatureHelp => "textDocument/signatureHelp",
            LookupKind::Completion => "textDocument/completion",
            LookupKind::DocumentHighlight => "textDocument/documentHighlight",
            LookupKind::Rename(new_name) => {
                params["newName"] = json!(new_name);
                "textDocument/rename"
            }
            LookupKind::CodeAction => {
                params = json!({
                    "textDocument": { "uri": lookup.uri.as_str() },
                    "range": {
                        "start": { "line": lookup.line, "character": lookup.character },
                        "end": { "line": lookup.line, "character": lookup.character }
                    },
                    "context": { "diagnostics": [] }
                });
                "textDocument/codeAction"
            }
            LookupKind::CallHierarchy => {
                let prepared = self
                    .request("textDocument/prepareCallHierarchy", params)
                    .await?;
                let Some(first_item) = prepared["result"].as_array().and_then(|arr| arr.first())
                else {
                    return Ok(json!({ "result": [] }));
                };
                return self
                    .request("callHierarchy/incomingCalls", json!({ "item": first_item }))
                    .await;
            }
        };
        self.request(method, params).await
    }

    pub(super) async fn open_document(&mut self, uri: &Url, source: &SharedString) -> io::Result<()> {
        if self
            .document
            .as_ref()
            .is_none_or(|(open_uri, open_source)| open_uri != uri || open_source != source)
        {
            if let Some((uri, _)) = self.document.take() {
                self.notify(
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": uri.as_str() } }),
                )
                .await?;
            }
            self.notify("textDocument/didOpen", json!({
                "textDocument": { "uri": uri.as_str(), "languageId": self.kind.language, "version": 1, "text": source.as_ref() }
            })).await?;
            self.document = Some((uri.clone(), source.clone()));
        }
        Ok(())
    }

    async fn send(&mut self, message: Value) -> io::Result<()> {
        let body = serde_json::to_vec(&message)?;
        self.input
            .write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
            .await?;
        self.input.write_all(&body).await
    }

    async fn notify(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }

    async fn request(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let message = self.messages.recv().await;
            if let Some(message) = self.handle_message(message).await?
                && message["id"].as_u64() == Some(id)
            {
                return Ok(message);
            }
        }
    }

    pub(super) async fn handle_message(
        &mut self,
        message: Option<io::Result<Value>>,
    ) -> io::Result<Option<Value>> {
        let message = message.ok_or(io::ErrorKind::UnexpectedEof)??;
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            if let Some(id) = message.get("id") {
                self.send(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "Unsupported client request" }
                }))
                .await?;
            } else if method == "textDocument/publishDiagnostics"
                && let Some(params) = message.get("params")
                && let Some((path, items)) = parse_publish_diagnostics(params)
            {
                self.diagnostics
                    .lock()
                    .unwrap()
                    .set_file_diagnostics(path, items);
                self.diag_rev.send_modify(|rev| *rev = rev.wrapping_add(1));
            }
            return Ok(None);
        }
        Ok(Some(message))
    }
}

async fn read_messages(output: ChildStdout, sender: mpsc::Sender<io::Result<Value>>) {
    let mut output = BufReader::new(output);
    loop {
        let result = read_message(&mut output).await;
        let failed = result.is_err();
        if sender.send(result).await.is_err() || failed {
            return;
        }
    }
}

async fn read_message(output: &mut BufReader<ChildStdout>) -> io::Result<Value> {
    let mut header = String::new();
    let mut length = None;
    loop {
        header.clear();
        if output.read_line(&mut header).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length
        .filter(|length| *length <= 16 * 1024 * 1024)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut body = vec![0; length];
    output.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

fn watch(
    root: &Path,
    changes: Changes,
    server: Server,
) -> notify::Result<notify::RecommendedWatcher> {
    let root = root.to_owned();
    let watched_root = root.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let mut pending = changes.lock().unwrap();
        let Ok(event) = event else {
            *pending = None;
            return;
        };
        if event.need_rescan() {
            *pending = None;
            return;
        }
        let kind = match event.kind {
            EventKind::Create(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)) => 1,
            EventKind::Modify(_) => 2,
            EventKind::Remove(_) => 3,
            _ => return,
        };
        let Some(files) = pending.as_mut() else {
            return;
        };
        for path in event.paths {
            if path
                .strip_prefix(&watched_root)
                .unwrap_or(&path)
                .components()
                .any(|part| {
                    part.as_os_str() == ".git"
                        || (server.language == "rust" && part.as_os_str() == "target")
                })
            {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if server.is_source(name) || (kind != 2 && path.extension().is_none()) {
                files
                    .entry(path)
                    .and_modify(|previous| {
                        if *previous != 1 || kind != 2 {
                            *previous = kind;
                        }
                    })
                    .or_insert(kind);
            }
        }
        if files.len() > 4096 {
            *pending = None;
        }
    })?;
    watcher.watch(&root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

/// The rustup `rust-analyzer` shim fails when the project's pinned toolchain lacks the
/// component, so fall back to any installed toolchain that ships the binary.
async fn resolve_rust_analyzer() -> Result<PathBuf, String> {
    let works = |path: PathBuf| async move {
        let status = crate::child_process::async_command(&path)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        status.is_ok_and(|status| status.success()).then_some(path)
    };
    if let Some(path) = works(PathBuf::from("rust-analyzer")).await {
        return Ok(path);
    }
    let home = std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")));
    if let Some(home) = home
        && let Ok(mut toolchains) = tokio::fs::read_dir(home.join("toolchains")).await
    {
        let mut candidates = vec![];
        while let Ok(Some(entry)) = toolchains.next_entry().await {
            candidates.push(entry.path().join("bin").join("rust-analyzer"));
        }
        candidates.sort();
        for candidate in candidates {
            if candidate.is_file()
                && let Some(path) = works(candidate).await
            {
                return Ok(path);
            }
        }
    }
    Err("未找到可用的 rust-analyzer，请运行 rustup component add rust-analyzer".into())
}

fn bun_binary_name() -> &'static str {
    if cfg!(windows) { "bun.exe" } else { "bun" }
}

fn bun_candidate_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let exe = bun_binary_name();
    if let Some(bun_install) = std::env::var_os("BUN_INSTALL") {
        candidates.push(PathBuf::from(bun_install).join("bin").join(exe));
    }
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE") {
        candidates.push(PathBuf::from(home).join(".bun").join("bin").join(exe));
    }
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".bun").join("bin").join(exe));
    }
    candidates
}

async fn find_working_bun() -> Option<PathBuf> {
    let works = |path: PathBuf| async move {
        let status = crate::child_process::async_command(&path)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        status.is_ok_and(|status| status.success()).then_some(path)
    };
    if let Some(path) = works(PathBuf::from("bun")).await {
        return Some(path);
    }
    for candidate in bun_candidate_paths() {
        if candidate.is_file()
            && let Some(path) = works(candidate).await
        {
            return Some(path);
        }
    }
    None
}

/// Resolve an installed `bun` runtime or install it automatically via the official installer.
async fn resolve_or_install_bun() -> Result<PathBuf, String> {
    if let Some(path) = find_working_bun().await {
        return Ok(path);
    }
    static INSTALL_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    let _guard = INSTALL_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    if let Some(path) = find_working_bun().await {
        return Ok(path);
    }

    let install_timeout = Duration::from_secs(120);
    #[cfg(windows)]
    let mut cmd = {
        let mut c = crate::child_process::async_command("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "irm bun.sh/install.ps1 | iex",
        ]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = crate::child_process::async_command("sh");
        c.args(["-c", "curl -fsSL https://bun.sh/install | bash"]);
        c
    };

    let output = tokio::time::timeout(
        install_timeout,
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "自动安装 bun 超时，请检查网络或手动安装 bun".to_owned())?
    .map_err(|error| format!("无法启动 bun 安装脚本：{error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("自动安装 bun 失败（{}），请手动安装 bun", output.status)
        } else {
            format!("自动安装 bun 失败：{detail}")
        });
    }

    find_working_bun()
        .await
        .ok_or_else(|| "bun 安装脚本已完成，但仍未找到可用的 bun 可执行文件".to_owned())
}

pub(super) fn file_uri(path: &Path) -> Option<Url> {
    // Keep the canonical path for file I/O. gopls URIs use ordinary Windows drive/UNC paths.
    let path = gpui_glint::paths::display_path(path);
    Url::from_file_path(path).ok()
}

pub(super) fn parse_references(
    message: Value,
    root: &Path,
) -> Result<crate::search_types::TextSearchOutput, String> {
    use crate::search_types::{TextMatch, TextSearchOutput};
    let mut output = TextSearchOutput::default();
    if message.get("result") == Some(&Value::Null) {
        return Ok(output);
    }
    let locations = message["result"]
        .as_array()
        .ok_or("语言服务未返回引用列表")?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let mut files = std::collections::BTreeMap::<
        PathBuf,
        std::collections::BTreeMap<usize, (usize, usize)>,
    >::new();
    let mut count = 0;
    for location in locations {
        let Some(path) = location["uri"]
            .as_str()
            .and_then(|uri| Url::parse(uri).ok())
            .and_then(|uri| uri.to_file_path().ok())
        else {
            continue;
        };
        let range = &location["range"];
        let Some(line) = range["start"]["line"].as_u64() else {
            continue;
        };
        let start = range["start"]["character"].as_u64().unwrap_or(0) as usize;
        let end = range["end"]["character"].as_u64().unwrap_or(0) as usize;
        if count >= 500 {
            output.truncated = true;
            break;
        }
        if files
            .entry(path)
            .or_default()
            .insert(line as usize, (start, end))
            .is_none()
        {
            count += 1;
        }
    }
    for (path, lines) in files {
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let Ok(Some(text)) = crate::atomic_file::current(&path) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            let Some(&(start, end)) = lines.get(&index) else {
                continue;
            };
            let byte_offset = |units: usize| {
                let mut consumed = 0;
                for (offset, ch) in line.char_indices() {
                    if consumed >= units {
                        return offset;
                    }
                    consumed += ch.len_utf16();
                }
                line.len()
            };
            let range = byte_offset(start)..byte_offset(end);
            output.matches.push(TextMatch {
                path: relative.to_string_lossy().into_owned(),
                line: index + 1,
                excerpt: line.to_owned(),
                match_range: (!range.is_empty()).then_some(range),
            });
        }
    }
    Ok(output)
}

pub(super) fn parse_incoming_calls(
    message: Value,
    root: &Path,
) -> Result<crate::search_types::TextSearchOutput, String> {
    use crate::search_types::{TextMatch, TextSearchOutput};
    let mut output = TextSearchOutput::default();
    let Some(calls) = message["result"].as_array() else {
        return Ok(output);
    };
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    for call in calls.iter().take(200) {
        let Some(from) = call.get("from") else {
            continue;
        };
        let Some(uri_str) = from.get("uri").and_then(Value::as_str) else {
            continue;
        };
        let Ok(path) = Url::parse(uri_str)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .ok_or(())
        else {
            continue;
        };
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let line = call
            .pointer("/fromRanges/0/start/line")
            .or_else(|| from.pointer("/selectionRange/start/line"))
            .or_else(|| from.pointer("/range/start/line"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let caller_name = from
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("caller");
        let excerpt = crate::atomic_file::current(&path)
            .ok()
            .flatten()
            .and_then(|text| text.lines().nth(line).map(ToOwned::to_owned))
            .unwrap_or_else(|| format!("caller: {caller_name}"));
        output.matches.push(TextMatch {
            path: relative.to_string_lossy().into_owned(),
            line: line + 1,
            excerpt,
            match_range: None,
        });
    }
    Ok(output)
}

pub(super) async fn parse_definition(message: Value) -> Definition {
    let error = message.pointer("/error/message").and_then(Value::as_str);
    if let Some(error) = error {
        return Err(
            if error.contains("no identifier") || error.contains("no object") {
                "未找到符号定义".into()
            } else {
                error.into()
            },
        );
    }
    let result = &message["result"];
    let location = result.get(0).unwrap_or(result);
    let uri = location["uri"]
        .as_str()
        .or(location["targetUri"].as_str())
        .ok_or("未找到符号定义")?;
    let line = location
        .pointer("/range/start/line")
        .or(location.pointer("/targetSelectionRange/start/line"))
        .and_then(Value::as_u64)
        .ok_or("无法解析语言服务器返回的定义位置")?;
    let path = Url::parse(uri)
        .ok()
        .and_then(|uri| uri.to_file_path().ok())
        .ok_or("语言服务器返回了无法预览的路径")?;
    let path = tokio::fs::canonicalize(path)
        .await
        .map_err(|_| "无法打开定义所在文件")?;
    Ok((path.to_string_lossy().into_owned(), line as usize + 1))
}

