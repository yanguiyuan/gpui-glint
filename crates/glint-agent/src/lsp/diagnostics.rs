//! LSP diagnostics store and `textDocument/publishDiagnostics` parser.

use super::intelligence::lsp_pos_to_byte_offset;
use gpui_glint::components::{CodeDiagnostic, CodeDiagnosticSeverity};
use reqwest::Url;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiagnosticItem {
    /// 0-based line number from LSP.
    pub line: usize,
    /// 0-based UTF-16 column from LSP.
    pub column: usize,
    /// 0-based end line from LSP.
    pub end_line: usize,
    /// 0-based end UTF-16 column from LSP.
    pub end_column: usize,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: Option<String>,
}

/// Per-file diagnostics store keyed by normalized file path.
#[derive(Default, Debug, Clone)]
pub(crate) struct DiagnosticsStore {
    by_file: BTreeMap<PathBuf, Vec<DiagnosticItem>>,
}

impl DiagnosticsStore {
    pub fn set_file_diagnostics(&mut self, path: PathBuf, items: Vec<DiagnosticItem>) {
        if items.is_empty() {
            self.by_file.remove(&path);
        } else {
            self.by_file.insert(path, items);
        }
    }

    pub fn clear(&mut self) {
        self.by_file.clear();
    }

    pub fn for_file(&self, path: &PathBuf) -> &[DiagnosticItem] {
        self.by_file.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn all_entries(&self) -> Vec<(PathBuf, Vec<DiagnosticItem>)> {
        self.by_file
            .iter()
            .map(|(path, items)| (path.clone(), items.clone()))
            .collect()
    }

    pub fn counts(&self) -> (usize, usize) {
        let mut errors = 0usize;
        let mut warnings = 0usize;
        for items in self.by_file.values() {
            for item in items {
                match item.severity {
                    DiagnosticSeverity::Error => errors += 1,
                    DiagnosticSeverity::Warning => warnings += 1,
                    _ => {}
                }
            }
        }
        (errors, warnings)
    }
}

/// Parse LSP `textDocument/publishDiagnostics` notification params.
pub(crate) fn parse_publish_diagnostics(params: &Value) -> Option<(PathBuf, Vec<DiagnosticItem>)> {
    let uri_str = params.get("uri")?.as_str()?;
    let uri = Url::parse(uri_str).ok()?;
    let path = uri.to_file_path().ok()?;
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    let mut items = Vec::new();
    if let Some(list) = params.get("diagnostics").and_then(Value::as_array) {
        for diag in list {
            let Some(message) = diag.get("message").and_then(Value::as_str) else {
                continue;
            };
            let start = diag.pointer("/range/start");
            let end = diag.pointer("/range/end");
            let line = start
                .and_then(|s| s.get("line"))
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let column = start
                .and_then(|s| s.get("character"))
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let end_line = end
                .and_then(|e| e.get("line"))
                .and_then(Value::as_u64)
                .unwrap_or(line as u64) as usize;
            let end_column = end
                .and_then(|e| e.get("character"))
                .and_then(Value::as_u64)
                .unwrap_or(column as u64) as usize;
            let severity = match diag.get("severity").and_then(Value::as_u64).unwrap_or(1) {
                1 => DiagnosticSeverity::Error,
                2 => DiagnosticSeverity::Warning,
                3 => DiagnosticSeverity::Information,
                _ => DiagnosticSeverity::Hint,
            };
            let source = diag
                .get("source")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            items.push(DiagnosticItem {
                line,
                column,
                end_line,
                end_column,
                severity,
                message: message.to_owned(),
                source,
            });
        }
    }
    items.sort_by_key(|item| (item.severity, item.line, item.column));
    Some((path, items))
}

/// Convert LSP diagnostics into byte-range `CodeDiagnostic` markers for `CodeCard`.
pub(crate) fn to_code_diagnostics(source: &str, items: &[DiagnosticItem]) -> Vec<CodeDiagnostic> {
    items
        .iter()
        .filter_map(|item| {
            let start = lsp_pos_to_byte_offset(source, item.line, item.column);
            let mut end = lsp_pos_to_byte_offset(source, item.end_line, item.end_column);
            if end <= start {
                // Ensure zero-width diagnostics still show a visible underline on the next token/char.
                end = source[start..]
                    .chars()
                    .next()
                    .map(|c| start + c.len_utf8())
                    .unwrap_or(start);
            }
            if end <= start || start >= source.len() {
                return None;
            }
            let severity = match item.severity {
                DiagnosticSeverity::Error => CodeDiagnosticSeverity::Error,
                DiagnosticSeverity::Warning => CodeDiagnosticSeverity::Warning,
                DiagnosticSeverity::Information | DiagnosticSeverity::Hint => {
                    CodeDiagnosticSeverity::Info
                }
            };
            Some(CodeDiagnostic {
                range: start..end.min(source.len()),
                severity,
                message: item.message.clone().into(),
            })
        })
        .collect()
}
