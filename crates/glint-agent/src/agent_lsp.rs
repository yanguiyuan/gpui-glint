//! Agent-facing LSP integration:
//! 1. Passive post-edit diagnostics appended to `write_file` / `replace_in_file` results.
//! 2. Explicit read-only `lsp` tool (`definition`, `references`, `hover`, `symbols`,
//!    `implementation`, `diagnostics`) backed by `glint_ide::lsp::GoDefinitions`
//!    with lazy server startup, idle eviction, and local symbol fallback.

use crate::tools::ToolContext;
use glint_ide::language_tools::{DEFAULTS, Tools};
use glint_ide::lsp::{
    DiagnosticItem, DiagnosticSeverity, DocumentSymbolItem, GoDefinitions, ProcessState, Server,
    extract_local_symbols,
};
use gpui::SharedString;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const IDLE_EVICT_AFTER: Duration = Duration::from_secs(10 * 60);
const FAILED_COOLDOWN: Duration = Duration::from_secs(60);
const POST_EDIT_DIAG_TIMEOUT: Duration = Duration::from_millis(750);
const QUERY_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_POST_EDIT_DIAGS: usize = 15;
const MAX_TOOL_DIAGS: usize = 50;
const MAX_TOOL_REFS: usize = 50;
const MAX_TOOL_SYMBOLS: usize = 200;

struct PoolEntry {
    client: Arc<GoDefinitions>,
    last_used: Instant,
}

#[derive(Default)]
struct LspPool {
    servers: HashMap<(PathBuf, String), PoolEntry>,
    failed: HashMap<(PathBuf, String), (Instant, String)>,
}

static POOL: LazyLock<Mutex<LspPool>> = LazyLock::new(|| Mutex::new(LspPool::default()));

fn load_language_tools(anchor: &Path) -> Tools {
    let config_path = anchor.with_file_name("language-tools.json");
    let text = std::fs::read_to_string(&config_path).ok();
    match text.as_deref() {
        Some(raw) => Tools::parse(raw).unwrap_or_default(),
        None => Tools::parse(DEFAULTS).unwrap_or_default(),
    }
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn get_or_start_server(
    root: &Path,
    server: Server,
    first_file: &Path,
) -> Result<Arc<GoDefinitions>, String> {
    let canon_root = canonical_or_self(root);
    let key = (canon_root.clone(), server.label().to_owned());
    let now = Instant::now();
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());

    // Evict idle servers to preserve low memory footprint.
    pool.servers
        .retain(|_, entry| now.duration_since(entry.last_used) < IDLE_EVICT_AFTER);

    if let Some(entry) = pool.servers.get_mut(&key) {
        if !matches!(
            entry.client.process_state(),
            ProcessState::Failed(_) | ProcessState::Finished
        ) {
            entry.last_used = now;
            return Ok(entry.client.clone());
        }
        pool.servers.remove(&key);
    }

    if let Some((failed_at, reason)) = pool.failed.get(&key) {
        if now.duration_since(*failed_at) < FAILED_COOLDOWN {
            return Err(reason.clone());
        }
        pool.failed.remove(&key);
    }

    match GoDefinitions::start(server, canon_root, first_file.to_path_buf()) {
        Ok(client) => {
            let client = Arc::new(client);
            pool.servers.insert(
                key,
                PoolEntry {
                    client: client.clone(),
                    last_used: now,
                },
            );
            Ok(client)
        }
        Err(error) => {
            pool.failed.insert(key, (now, error.clone()));
            Err(error)
        }
    }
}

/// Convert 1-based `(line, column)` (UTF-8 character column, defaults to 1)
/// into a UTF-8 byte offset within `source`.
pub(crate) fn line_col_to_byte_offset(source: &str, line: usize, column: usize) -> usize {
    let target_line = line.saturating_sub(1);
    let target_col = column.saturating_sub(1);
    let mut current_line = 0usize;
    let mut line_start = 0usize;
    if target_line > 0 {
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                current_line += 1;
                if current_line == target_line {
                    line_start = idx + 1;
                    break;
                }
            }
        }
        if current_line < target_line {
            return source.len();
        }
    }
    let rest = &source[line_start..];
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line_str = rest[..line_end].trim_end_matches('\r');
    let byte_col = line_str
        .char_indices()
        .nth(target_col)
        .map(|(i, _)| i)
        .unwrap_or(line_str.len());
    (line_start + byte_col).min(source.len())
}

fn severity_label(severity: DiagnosticSeverity) -> &'static str {
    match severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
        DiagnosticSeverity::Information => "info",
        DiagnosticSeverity::Hint => "hint",
    }
}

fn display_path(root: Option<&Path>, path: &Path) -> String {
    if let Some(root) = root {
        let canon_root = canonical_or_self(root);
        let canon_path = canonical_or_self(path);
        if let Ok(rel) = canon_path.strip_prefix(&canon_root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    path.to_string_lossy().replace('\\', "/")
}

fn format_diagnostics_block(server_label: &str, items: &[DiagnosticItem]) -> Option<String> {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut relevant: Vec<&DiagnosticItem> = Vec::new();
    for item in items {
        match item.severity {
            DiagnosticSeverity::Error => {
                errors += 1;
                relevant.push(item);
            }
            DiagnosticSeverity::Warning => {
                warnings += 1;
                relevant.push(item);
            }
            _ => {}
        }
    }
    if relevant.is_empty() {
        return None;
    }
    relevant.sort_by_key(|item| (item.severity, item.line, item.column));
    let mut out = format!(
        "\n\n[LSP 诊断 ({server_label}): {errors} error(s), {warnings} warning(s)]"
    );
    for item in relevant.iter().take(MAX_POST_EDIT_DIAGS) {
        let msg = item.message.replace(['\r', '\n'], " ");
        out.push_str(&format!(
            "\n- L{}:{} [{}] {}",
            item.line + 1,
            item.column + 1,
            severity_label(item.severity),
            msg
        ));
    }
    if relevant.len() > MAX_POST_EDIT_DIAGS {
        out.push_str(&format!(
            "\n- … 另有 {} 条诊断，可用 lsp(action=\"diagnostics\") 查看",
            relevant.len() - MAX_POST_EDIT_DIAGS
        ));
    }
    Some(out)
}

/// Passive post-edit diagnostics hook: after `write_file` or `replace_in_file`,
/// syncs the edited file to any configured local LSP server and returns a
/// compact error/warning block if diagnostics arrive within `POST_EDIT_DIAG_TIMEOUT`.
/// Never blocks or fails the file edit if no LSP is installed or it times out.
pub async fn post_edit_diagnostics(
    anchor: &Path,
    root: Option<&Path>,
    file_path: &Path,
    content: &str,
) -> Option<String> {
    let root = root?;
    if crate::ssh_project::is_remote(root) || crate::ssh_project::is_remote(file_path) {
        return None;
    }
    let tools = load_language_tools(anchor);
    let server = tools.server(file_path)?;
    let server_label = server.label().to_owned();
    let client = get_or_start_server(root, server, file_path).ok()?;

    let prev_rev = client.diagnostics_revision();
    let path_str = file_path.to_string_lossy().into_owned();
    let source: SharedString = content.to_owned().into();
    let deadline = Instant::now() + POST_EDIT_DIAG_TIMEOUT;

    // Trigger didOpen/didChange via a lightweight document_symbols request.
    if let Ok(job) = client.document_symbols(path_str, source) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            let _ = tokio::time::timeout(remaining, job.result()).await;
        }
    }

    // Briefly poll for updated publishDiagnostics before reading the snapshot.
    while client.diagnostics_revision() == prev_rev && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let canon_target = canonical_or_self(file_path);
    let snapshot = client.diagnostics_snapshot();
    let items: Vec<DiagnosticItem> = snapshot
        .into_iter()
        .filter(|(p, _)| canonical_or_self(p) == canon_target)
        .flat_map(|(_, list)| list)
        .collect();
    format_diagnostics_block(&server_label, &items)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LspArgs {
    action: String,
    path: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
}

fn symbol_to_json(item: &DocumentSymbolItem) -> Value {
    json!({
        "name": item.name,
        "kind": item.kind,
        "line": item.line,
        "detail": item.detail,
    })
}

/// Execute the explicit read-only `lsp` agent tool.
pub async fn execute_tool(context: &ToolContext, args: &Value) -> Result<String, String> {
    let args: LspArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("LSP 参数无效：{e}"))?;
    let root = context
        .root
        .as_deref()
        .ok_or("当前未打开本地项目，无法使用 LSP 工具")?;
    if crate::ssh_project::is_remote(root) {
        return Err("LSP 工具当前仅支持本地项目".into());
    }

    let action = args.action.as_str();
    if action == "diagnostics" && args.path.is_none() {
        let canon_root = canonical_or_self(root);
        let pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        let mut all_items = Vec::new();
        for ((entry_root, _), entry) in &pool.servers {
            if *entry_root != canon_root {
                continue;
            }
            for (file, diags) in entry.client.diagnostics_snapshot() {
                let rel = display_path(Some(root), &file);
                for d in diags {
                    all_items.push((rel.clone(), d));
                }
            }
        }
        drop(pool);
        return Ok(diagnostics_json(all_items));
    }

    let rel_path = args
        .path
        .as_deref()
        .ok_or("缺少 path 参数（项目内相对路径）")?;
    let resolved = crate::tools::resolve_file(context, rel_path, false)?;
    let canon_file = canonical_or_self(&resolved);
    let source = std::fs::read_to_string(&canon_file).map_err(|e| format!("无法读取文件：{e}"))?;
    let path_str = canon_file.to_string_lossy().into_owned();
    let tools = load_language_tools(&context.memory.anchor);

    if action == "symbols" {
        if let Some(server) = tools.server(&canon_file)
            && let Ok(client) = get_or_start_server(root, server, &canon_file)
            && let Ok(job) = client.document_symbols(path_str.clone(), source.clone().into())
            && let Ok(Ok(symbols)) = tokio::time::timeout(QUERY_TIMEOUT, job.result()).await
            && !symbols.is_empty()
        {
            let total = symbols.len();
            let list: Vec<Value> = symbols
                .iter()
                .take(MAX_TOOL_SYMBOLS)
                .map(symbol_to_json)
                .collect();
            return Ok(json!({
                "action": "symbols",
                "source": "lsp",
                "path": display_path(Some(root), &canon_file),
                "total": total,
                "symbols": list,
            })
            .to_string());
        }
        let local = extract_local_symbols(&canon_file, &source);
        let total = local.len();
        let list: Vec<Value> = local
            .iter()
            .take(MAX_TOOL_SYMBOLS)
            .map(symbol_to_json)
            .collect();
        return Ok(json!({
            "action": "symbols",
            "source": "local_heuristic",
            "path": display_path(Some(root), &canon_file),
            "total": total,
            "symbols": list,
        })
        .to_string());
    }

    let server = tools
        .server(&canon_file)
        .ok_or_else(|| format!("未配置该文件类型的 LSP 服务：{rel_path}"))?;
    let client = get_or_start_server(root, server, &canon_file)
        .map_err(|e| format!("启动 LSP 服务失败：{e}"))?;

    if action == "diagnostics" {
        let prev_rev = client.diagnostics_revision();
        if let Ok(job) = client.document_symbols(path_str, source.into()) {
            let _ = tokio::time::timeout(Duration::from_secs(3), job.result()).await;
        }
        let deadline = Instant::now() + Duration::from_millis(600);
        while client.diagnostics_revision() == prev_rev && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let rel = display_path(Some(root), &canon_file);
        let items: Vec<(String, DiagnosticItem)> = client
            .diagnostics_snapshot()
            .into_iter()
            .filter(|(p, _)| canonical_or_self(p) == canon_file)
            .flat_map(|(_, list)| {
                let rel_path = rel.clone();
                list.into_iter().map(move |d| (rel_path.clone(), d))
            })
            .collect();
        return Ok(diagnostics_json(items));
    }

    let line = args
        .line
        .ok_or("该操作需要 1-based 的 line 参数")? as usize;
    let column = args.column.unwrap_or(1) as usize;
    let offset = line_col_to_byte_offset(&source, line, column);

    match action {
        "definition" => {
            let job = client.lookup(path_str, source.into(), offset)?;
            let (target_path, target_line) = tokio::time::timeout(QUERY_TIMEOUT, job.result())
                .await
                .map_err(|_| "LSP definition 请求超时")??;
            Ok(json!({
                "action": "definition",
                "path": display_path(Some(root), Path::new(&target_path)),
                "line": target_line,
            })
            .to_string())
        }
        "implementation" => {
            let job = client.implementation(path_str, source.into(), offset)?;
            let (target_path, target_line) = tokio::time::timeout(QUERY_TIMEOUT, job.result())
                .await
                .map_err(|_| "LSP implementation 请求超时")??;
            Ok(json!({
                "action": "implementation",
                "path": display_path(Some(root), Path::new(&target_path)),
                "line": target_line,
            })
            .to_string())
        }
        "references" => {
            let job = client.references(path_str, source.into(), offset, root.to_path_buf())?;
            let output = tokio::time::timeout(QUERY_TIMEOUT, job.result())
                .await
                .map_err(|_| "LSP references 请求超时")??;
            let total = output.matches.len();
            let matches: Vec<Value> = output
                .matches
                .iter()
                .take(MAX_TOOL_REFS)
                .map(|m| {
                    json!({
                        "path": display_path(Some(root), Path::new(&m.path)),
                        "line": m.line,
                        "excerpt": m.excerpt,
                    })
                })
                .collect();
            Ok(json!({
                "action": "references",
                "total": total,
                "truncated": output.truncated || total > MAX_TOOL_REFS,
                "matches": matches,
            })
            .to_string())
        }
        "hover" => {
            let job = client.hover(path_str, source.into(), offset)?;
            let info = tokio::time::timeout(QUERY_TIMEOUT, job.result())
                .await
                .map_err(|_| "LSP hover 请求超时")??;
            match info {
                Some(hover) => Ok(json!({
                    "action": "hover",
                    "signature": hover.signature_code,
                    "package": hover.package,
                    "contents": hover.contents,
                })
                .to_string()),
                None => Ok(json!({"action": "hover", "contents": null}).to_string()),
            }
        }
        _ => Err(format!(
            "不支持的 LSP action `{action}`；支持 definition、references、hover、symbols、implementation、diagnostics"
        )),
    }
}

fn diagnostics_json(mut items: Vec<(String, DiagnosticItem)>) -> String {
    items.sort_by_key(|(p, d)| (d.severity, p.clone(), d.line, d.column));
    let errors = items
        .iter()
        .filter(|(_, d)| d.severity == DiagnosticSeverity::Error)
        .count();
    let warnings = items
        .iter()
        .filter(|(_, d)| d.severity == DiagnosticSeverity::Warning)
        .count();
    let total = items.len();
    let list: Vec<Value> = items
        .into_iter()
        .take(MAX_TOOL_DIAGS)
        .map(|(path, d)| {
            json!({
                "path": path,
                "line": d.line + 1,
                "column": d.column + 1,
                "severity": severity_label(d.severity),
                "message": d.message,
                "source": d.source,
            })
        })
        .collect();
    json!({
        "action": "diagnostics",
        "errors": errors,
        "warnings": warnings,
        "total": total,
        "truncated": total > MAX_TOOL_DIAGS,
        "items": list,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_to_byte_offset_handles_multibyte_and_crlf() {
        let src = "fn main() {\r\n    let 名字 = 42;\r\n}\r\n";
        assert_eq!(line_col_to_byte_offset(src, 1, 1), 0);
        assert_eq!(line_col_to_byte_offset(src, 2, 1), 13);
        let offset = line_col_to_byte_offset(src, 2, 9);
        assert_eq!(&src[offset..offset + "名字".len()], "名字");
    }

    #[test]
    fn format_diagnostics_block_sorts_errors_first_and_skips_info_only() {
        let info_only = vec![DiagnosticItem {
            line: 0,
            column: 0,
            end_line: 0,
            end_column: 1,
            severity: DiagnosticSeverity::Information,
            message: "hint".into(),
            source: None,
        }];
        assert!(format_diagnostics_block("rust-analyzer", &info_only).is_none());

        let mixed = vec![
            DiagnosticItem {
                line: 9,
                column: 2,
                end_line: 9,
                end_column: 5,
                severity: DiagnosticSeverity::Warning,
                message: "unused var".into(),
                source: None,
            },
            DiagnosticItem {
                line: 4,
                column: 10,
                end_line: 4,
                end_column: 16,
                severity: DiagnosticSeverity::Error,
                message: "no field `danger`".into(),
                source: None,
            },
        ];
        let block = format_diagnostics_block("rust-analyzer", &mixed).unwrap();
        assert!(block.contains("1 error(s), 1 warning(s)"));
        let err_pos = block.find("L5:11 [error] no field `danger`").unwrap();
        let warn_pos = block.find("L10:3 [warning] unused var").unwrap();
        assert!(err_pos < warn_pos);
    }

    #[tokio::test]
    async fn lsp_symbols_tool_falls_back_to_local_symbols_without_server() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("sample.md"),
            "# Top Heading\nbody\n## Sub Section\ntext\n",
        )
        .unwrap();
        let anchor = dir.path().join("sessions.json");
        let (events, _) = async_channel::unbounded();
        let context = ToolContext {
            agentspace: None,
            steering: None,
            todos: Default::default(),
            subagents: Default::default(),
            delegation: Default::default(),
            registry: Default::default(),
            skills: Arc::new(crate::skills::Catalog::empty(anchor.clone())),
            memory: crate::memory::Repository::new(anchor.clone()),
            access: Arc::new(Mutex::new(crate::tools::AccessMode::AutoApprove)),
            root: Some(root),
            schedules: Arc::new(Mutex::new(
                crate::schedules::ScheduleStore::open(anchor.with_file_name("schedules.json"))
                    .unwrap(),
            )),
            provider_id: uuid::Uuid::new_v4(),
            model: "test".into(),
            events,
            recall: None,
            session_id: None,
            changes: Default::default(),
            trajectory: Default::default(),
            trajectory_depth: 0,
        };
        let raw = execute_tool(
            &context,
            &json!({"action": "symbols", "path": "sample.md"}),
        )
        .await
        .unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["source"], "local_heuristic");
        assert_eq!(value["total"], 2);
        assert_eq!(value["symbols"][0]["name"], "Top Heading");
        assert_eq!(value["symbols"][1]["name"], "Sub Section");
    }
}
