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


mod session;
#[cfg(test)]
mod tests;

use session::{Session, file_uri, parse_definition, parse_incoming_calls, parse_references};

const TIMEOUT: Duration = Duration::from_secs(60);
type Definition = Result<(String, usize), String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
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

pub struct GoDefinitions {
    pub server: Server,
    lookups: mpsc::Sender<Lookup>,
    worker: JoinHandle<()>,
    status: watch::Receiver<ProcessState>,
    diagnostics: Arc<Mutex<DiagnosticsStore>>,
    diagnostics_revision: watch::Receiver<u64>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ProcessState {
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
        let worker = crate::async_job::runtime()?.spawn(run(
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
    ) -> Result<crate::async_job::Job<(String, usize)>, String> {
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
    ) -> Result<crate::async_job::Job<crate::search_types::TextSearchOutput>, String> {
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
    ) -> Result<crate::async_job::Job<Vec<DocumentSymbolItem>>, String> {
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
    ) -> Result<crate::async_job::Job<(String, usize)>, String> {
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
    ) -> Result<crate::async_job::Job<Option<HoverInfo>>, String> {
        self.query(path, source, offset, LookupKind::Hover, |message| async move {
            Ok(parse_hover(message))
        })
    }

    pub fn signature_help(
        &self,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> Result<crate::async_job::Job<Option<SignatureInfo>>, String> {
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
    ) -> Result<crate::async_job::Job<Vec<CompletionEntry>>, String> {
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
    ) -> Result<crate::async_job::Job<Vec<std::ops::Range<usize>>>, String> {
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
    ) -> Result<crate::async_job::Job<WorkspaceEdit>, String> {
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
    ) -> Result<crate::async_job::Job<Vec<CodeActionEntry>>, String> {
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
    ) -> Result<crate::async_job::Job<crate::search_types::TextSearchOutput>, String> {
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
    ) -> Result<crate::async_job::Job<Output>, String> {
        let lookups = self.lookups.clone();
        let label = self.server.label().to_owned();
        crate::async_job::Job::start(async move {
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
    let mut flush_tick = tokio::time::interval(Duration::from_millis(500));
    flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
                _ = flush_tick.tick() => {
                    if server.changes_lost() {
                        session = None;
                    } else if let Err(error) = server.flush_watched_changes().await {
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

