//! Project-scoped language-server sessions (gopls, rust-analyzer) for the file preview.
use crate::lsp::{
    CodeActionEntry, CompletionEntry, DiagnosticItem, DiagnosticsStore, DocumentSymbolItem,
    HoverInfo, SignatureInfo, WorkspaceEdit, parse_code_actions, parse_completion,
    parse_document_highlights, parse_document_symbols, parse_hover, parse_publish_diagnostics,
    parse_signature_help, parse_workspace_edit,
};
use gpui::SharedString;
use notify::{EventKind, RecursiveMode, Watcher};
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};

const TIMEOUT: Duration = Duration::from_secs(60);
type Definition = Result<(String, usize), String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Server {
    pub extension: String,
    pub language: String,
    pub command: Vec<String>,
}

impl Server {
    pub fn binary(&self) -> &str {
        &self.command[0]
    }

    pub fn label(&self) -> &str {
        match self.language.as_str() {
            "go" => "Go",
            "rust" => "Rust",
            other => other,
        }
    }

    fn is_source(&self, name: &str) -> bool {
        Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(std::ffi::OsStr::new(&self.extension)))
            || match self.language.as_str() {
                "go" => matches!(
                    name,
                    "go.mod" | "go.sum" | "go.work" | "go.work.sum" | "modules.txt"
                ),
                "rust" => matches!(
                    name,
                    "Cargo.toml" | "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml"
                ),
                _ => false,
            }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum LookupKind {
    Definition,
    Implementation,
    References,
    DocumentSymbols,
    Hover,
    SignatureHelp,
    Completion,
    DocumentHighlight,
    Rename(String),
    CodeAction,
    CallHierarchy,
}

struct Lookup {
    uri: Url,
    source: SharedString,
    line: usize,
    character: usize,
    action: LookupKind,
    reply: oneshot::Sender<Result<Value, String>>,
}

pub(super) struct GoDefinitions {
    pub server: Server,
    lookups: mpsc::Sender<Lookup>,
    worker: JoinHandle<()>,
    status: watch::Receiver<ProcessState>,
    diagnostics: Arc<Mutex<DiagnosticsStore>>,
    diagnostics_revision: watch::Receiver<u64>,
}

#[derive(Clone)]
pub(super) enum ProcessState {
    Starting,
    Running(u32),
    Failed(String),
    Finished,
}

impl GoDefinitions {
    pub fn start(server: Server, root: PathBuf, first_file: PathBuf) -> Result<Self, String> {
        let (lookups, receiver) = mpsc::channel(16);
        let (status_sender, status) = watch::channel(ProcessState::Starting);
        let diagnostics = Arc::new(Mutex::new(DiagnosticsStore::default()));
        let (diag_rev_tx, diagnostics_revision) = watch::channel(0u64);
        let worker = crate::provider::runtime()?.spawn(run(
            server.clone(),
            root,
            first_file,
            receiver,
            status_sender,
            diagnostics.clone(),
            diag_rev_tx,
        ));
        Ok(Self {
            server,
            lookups,
            worker,
            status,
            diagnostics,
            diagnostics_revision,
        })
    }

    pub fn process_state(&self) -> ProcessState {
        self.status.borrow().clone()
    }

    pub fn diagnostics_revision(&self) -> u64 {
        *self.diagnostics_revision.borrow()
    }

    pub fn diagnostics_snapshot(&self) -> Vec<(PathBuf, Vec<DiagnosticItem>)> {
        self.diagnostics.lock().unwrap().all_entries()
    }

    pub fn lookup(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<(String, usize)>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::Definition,
            parse_definition,
        )
    }

    pub fn references(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
        root: PathBuf,
    ) -> Result<crate::provider::Job<crate::project_search::TextSearchOutput>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::References,
            move |message| async move {
                tokio::task::spawn_blocking(move || parse_references(message, &root))
                    .await
                    .map_err(|_| "读取引用已中断".to_owned())?
            },
        )
    }

    pub fn document_symbols(
        &self,
        path: String,
        source: SharedString,
    ) -> Result<crate::provider::Job<Vec<DocumentSymbolItem>>, String> {
        self.query(
            path,
            source,
            0,
            LookupKind::DocumentSymbols,
            |message| async move { Ok(parse_document_symbols(message)) },
        )
    }

    pub fn implementation(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<(String, usize)>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::Implementation,
            parse_definition,
        )
    }

    pub fn hover(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<Option<HoverInfo>>, String> {
        self.query(path, source, offset, LookupKind::Hover, |message| async move {
            Ok(parse_hover(message))
        })
    }

    pub fn signature_help(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<Option<SignatureInfo>>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::SignatureHelp,
            |message| async move { Ok(parse_signature_help(message)) },
        )
    }

    pub fn completion(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<Vec<CompletionEntry>>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::Completion,
            |message| async move { Ok(parse_completion(message)) },
        )
    }

    pub fn document_highlight(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<Vec<std::ops::Range<usize>>>, String> {
        let source_copy = source.clone();
        self.query(
            path,
            source,
            offset,
            LookupKind::DocumentHighlight,
            move |message| async move { Ok(parse_document_highlights(message, &source_copy)) },
        )
    }

    pub fn rename(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
        new_name: String,
    ) -> Result<crate::provider::Job<WorkspaceEdit>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::Rename(new_name),
            |message| async move {
                if let Some(error) = message.pointer("/error/message").and_then(Value::as_str) {
                    return Err(error.to_owned());
                }
                Ok(parse_workspace_edit(&message["result"]))
            },
        )
    }

    pub fn code_actions(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::provider::Job<Vec<CodeActionEntry>>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::CodeAction,
            |message| async move { Ok(parse_code_actions(message)) },
        )
    }

    pub fn incoming_calls(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
        root: PathBuf,
    ) -> Result<crate::provider::Job<crate::project_search::TextSearchOutput>, String> {
        self.query(
            path,
            source,
            offset,
            LookupKind::CallHierarchy,
            move |message| async move {
                tokio::task::spawn_blocking(move || parse_incoming_calls(message, &root))
                    .await
                    .map_err(|_| "读取调用层级已中断".to_owned())?
            },
        )
    }

    fn query<
        Output: Send + 'static,
        Response: std::future::Future<Output = Result<Output, String>> + Send + 'static,
    >(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
        action: LookupKind,
        parse: impl FnOnce(Value) -> Response + Send + 'static,
    ) -> Result<crate::provider::Job<Output>, String> {
        let lookups = self.lookups.clone();
        let label = self.server.label().to_owned();
        crate::provider::Job::start(async move {
            let path = Path::new(&path);
            if tokio::fs::read(path).await.as_deref().ok() != Some(source.as_bytes()) {
                return Err("文件内容已变化，请重新打开文件后再试".into());
            }
            let uri = file_uri(path).ok_or("无法读取文件路径")?;
            let before = source.get(..offset).ok_or("无法读取符号位置")?;
            let line = before.bytes().filter(|byte| *byte == b'\n').count();
            let character = before
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .encode_utf16()
                .count();
            let (reply, result) = oneshot::channel();
            let message = tokio::time::timeout(TIMEOUT, async {
                lookups
                    .send(Lookup {
                        uri,
                        source,
                        line,
                        character,
                        action,
                        reply,
                    })
                    .await
                    .map_err(|_| "定义查询已中断")?;
                result.await.map_err(|_| "定义查询已中断")?
            })
            .await
            .map_err(|_| format!("查询 {label} 符号超时"))??;
            parse(message).await
        })
    }
}

impl Drop for GoDefinitions {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

async fn run(
    server_kind: Server,
    root: PathBuf,
    first_file: PathBuf,
    mut lookups: mpsc::Receiver<Lookup>,
    status: watch::Sender<ProcessState>,
    diagnostics: Arc<Mutex<DiagnosticsStore>>,
    diag_rev: watch::Sender<u64>,
) {
    let initial = async {
        let mut server =
            Session::start(&root, &server_kind, diagnostics.clone(), diag_rev.clone()).await?;
        let file = root.join(first_file);
        if tokio::fs::metadata(&file)
            .await
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= 2 * 1024 * 1024)
            && let Ok(path) = tokio::fs::canonicalize(file).await
            && let Some(uri) = file_uri(&path)
            && let Ok(source) = tokio::fs::read_to_string(path).await
        {
            tokio::time::timeout(TIMEOUT, server.open_document(&uri, &source.into()))
                .await
                .map_err(|_| "打开文件超时")?
                .map_err(|error| format!("{} 连接中断：{error}", server_kind.binary()))?;
        }
        Ok(server)
    }
    .await;
    report_start(&initial, &status);
    let mut session = Some(initial);
    loop {
        let lookup = if let Some(Ok(server)) = session.as_mut() {
            tokio::select! {
                lookup = lookups.recv() => lookup,
                message = server.messages.recv() => {
                    if let Err(error) = server.handle_message(message).await {
                        status.send_replace(ProcessState::Failed(format!("{} 连接中断：{error}", server_kind.binary())));
                        session = None;
                    }
                    continue;
                }
            }
        } else {
            lookups.recv().await
        };
        let Some(lookup) = lookup else { return };
        if lookup.reply.is_closed() {
            continue;
        }
        // Start a new session when a filesystem event reports lost changes.
        let active = match session.take() {
            Some(Ok(server)) if !server.changes_lost() => Ok(server),
            Some(Err(error)) => Err(error),
            _ => {
                status.send_replace(ProcessState::Starting);
                let result =
                    Session::start(&root, &server_kind, diagnostics.clone(), diag_rev.clone())
                        .await;
                report_start(&result, &status);
                result
            }
        };
        let result = match active {
            Ok(mut server) => {
                match tokio::time::timeout(TIMEOUT, server.definition_ready(&lookup)).await {
                    Ok(Ok(response)) => {
                        if server.watcher.is_some() {
                            session = Some(Ok(server));
                        } else {
                            status.send_replace(ProcessState::Finished);
                        }
                        Ok(response)
                    }
                    Ok(Err(error)) => {
                        let error = format!("{} 连接中断：{error}", server_kind.binary());
                        status.send_replace(ProcessState::Failed(error.clone()));
                        Err(error)
                    }
                    Err(_) => {
                        let error = format!("查找 {} 定义超时", server_kind.label());
                        status.send_replace(ProcessState::Failed(error.clone()));
                        Err(error)
                    }
                }
            }
            Err(error) => Err(error),
        };
        let _ = lookup.reply.send(result);
    }
}

fn report_start(result: &Result<Session, String>, status: &watch::Sender<ProcessState>) {
    status.send_replace(match result {
        Ok(server) => server
            .child
            .id()
            .map_or(ProcessState::Finished, ProcessState::Running),
        Err(error) => ProcessState::Failed(error.clone()),
    });
}

// A missing map means the watcher lost events and the session must be rebuilt.
type Changes = Arc<Mutex<Option<HashMap<PathBuf, u8>>>>;

struct Session {
    kind: Server,
    child: Child,
    reader: JoinHandle<()>,
    input: ChildStdin,
    messages: mpsc::Receiver<io::Result<Value>>,
    next_id: u64,
    document: Option<(Url, SharedString)>,
    watcher: Option<notify::RecommendedWatcher>,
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
    async fn start(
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

    fn changes_lost(&self) -> bool {
        self.changes.lock().unwrap().is_none()
    }

    /// rust-analyzer answers with nothing (or "content modified") while it is still
    /// loading the workspace, so retry until it is ready.
    async fn definition_ready(&mut self, lookup: &Lookup) -> io::Result<Value> {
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

    async fn definition(&mut self, lookup: &Lookup) -> io::Result<Value> {
        let changes = self.changes.lock().unwrap().as_mut().map(std::mem::take);
        let changes = changes.ok_or_else(|| io::Error::other("项目文件变化过多，请重试"))?;
        if !changes.is_empty() {
            let changes: Vec<_> = changes
                .into_iter()
                .filter_map(|(path, kind)| {
                    let uri = file_uri(&path)?;
                    let kind = if !path.exists() {
                        3
                    } else if kind == 3 {
                        1
                    } else {
                        kind
                    };
                    Some(json!({ "uri": uri.as_str(), "type": kind }))
                })
                .collect();
            self.notify(
                "workspace/didChangeWatchedFiles",
                json!({ "changes": changes }),
            )
            .await?;
        }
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

    async fn open_document(&mut self, uri: &Url, source: &SharedString) -> io::Result<()> {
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

    async fn handle_message(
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

fn file_uri(path: &Path) -> Option<Url> {
    // Keep the canonical path for file I/O. gopls URIs use ordinary Windows drive/UNC paths.
    let path = gpui_glint::paths::display_path(path);
    Url::from_file_path(path).ok()
}

fn parse_references(
    message: Value,
    root: &Path,
) -> Result<crate::project_search::TextSearchOutput, String> {
    use crate::project_search::{TextMatch, TextSearchOutput};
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

fn parse_incoming_calls(
    message: Value,
    root: &Path,
) -> Result<crate::project_search::TextSearchOutput, String> {
    use crate::project_search::{TextMatch, TextSearchOutput};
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

async fn parse_definition(message: Value) -> Definition {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_columns_use_utf16_and_results_stay_in_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("src");
        std::fs::create_dir(&root).unwrap();
        let file = root.join("sample.ts");
        let outside = dir.path().join("ignored.ts");
        for path in [&file, &outside] {
            std::fs::write(path, "hello🙂hello").unwrap();
        }
        let location = |path: &Path| {
            json!({
                "uri": file_uri(path).unwrap().as_str(),
                "range": {"start":{"line":0,"character":7},"end":{"line":0,"character":12}}
            })
        };
        let result = parse_references(
            json!({"result":[location(&file),location(&outside)]}),
            &root,
        )
        .unwrap();
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].match_range, Some(9..14));
    }

    #[tokio::test]
    #[ignore = "requires Go and gopls on PATH"]
    async fn go_definitions_reuses_the_session_and_observes_file_edits() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let router = root.join("router.go");
        let handler = root.join("handler.go");
        let call = "package fixture\nfunc route(h *Handler) { _ = \"中文🙂\"; _ = h.handle }\n";
        let declaration = "package fixture\ntype Handler struct{}\nfunc (*Handler) handle() {}\n";
        std::fs::write(root.join("go.mod"), "module example.com/fixture\ngo 1.21\n").unwrap();
        std::fs::write(&router, call).unwrap();
        std::fs::write(&handler, declaration).unwrap();

        let server = crate::language_tools::Tools::default()
            .server(&router)
            .unwrap();
        let client = GoDefinitions::start(server, root, router.clone()).unwrap();
        let lookup = || {
            client
                .lookup(
                    router.to_string_lossy().into_owned(),
                    call.into(),
                    call.find("handle").unwrap(),
                )
                .unwrap()
        };
        let expected_path = handler.to_string_lossy().into_owned();
        assert_eq!(lookup().result().await.unwrap(), (expected_path.clone(), 3));

        std::fs::write(
            &handler,
            declaration.replace("type Handler", "\n\ntype Handler"),
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if lookup().result().await.unwrap() == (expected_path.clone(), 5) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("gopls should receive the definition file change");
    }
}
