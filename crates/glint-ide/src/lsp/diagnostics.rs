//! LSP diagnostics store and `textDocument/publishDiagnostics` parser.

use super::intelligence::lsp_pos_to_byte_offset;
use gpui_glint::components::{CodeDiagnostic, CodeDiagnosticSeverity};
use reqwest::Url;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticItem {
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
pub struct DiagnosticsStore {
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
pub fn parse_publish_diagnostics(params: &Value) -> Option<(PathBuf, Vec<DiagnosticItem>)> {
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

/// Return the byte range for a single diagnostic in `source`, matching `to_code_diagnostics`.
pub fn diagnostic_byte_range(source: &str, item: &DiagnosticItem) -> Option<std::ops::Range<usize>> {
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
    Some(start..end.min(source.len()))
}

/// Find all diagnostics covering `offset` in `source`, returning their union range and items.
pub fn diagnostics_at_offset(
    source: &str,
    items: &[DiagnosticItem],
    offset: usize,
) -> Option<(std::ops::Range<usize>, Vec<DiagnosticItem>)> {
    let mut matched = Vec::new();
    let mut union: Option<std::ops::Range<usize>> = None;
    for item in items {
        let Some(range) = diagnostic_byte_range(source, item) else {
            continue;
        };
        if range.start <= offset && offset <= range.end {
            union = Some(match union {
                Some(acc) => acc.start.min(range.start)..acc.end.max(range.end),
                None => range,
            });
            matched.push(item.clone());
        }
    }
    union.map(|range| (range, matched))
}

/// Convert LSP diagnostics into byte-range `CodeDiagnostic` markers for `CodeCard`.
pub fn to_code_diagnostics(source: &str, items: &[DiagnosticItem]) -> Vec<CodeDiagnostic> {
    items
        .iter()
        .filter_map(|item| {
            let range = diagnostic_byte_range(source, item)?;
            let severity = match item.severity {
                DiagnosticSeverity::Error => CodeDiagnosticSeverity::Error,
                DiagnosticSeverity::Warning => CodeDiagnosticSeverity::Warning,
                DiagnosticSeverity::Information | DiagnosticSeverity::Hint => {
                    CodeDiagnosticSeverity::Info
                }
            };
            Some(CodeDiagnostic {
                range,
                severity,
                message: item.message.clone().into(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_at_offset_matches_covering_items_and_union_range() {
        let source = "fn main() {\n    this.open_commit_tab();\n}\n";
        let items = vec![
            DiagnosticItem {
                line: 1,
                column: 9,
                end_line: 1,
                end_column: 24,
                severity: DiagnosticSeverity::Error,
                message: "no method named `open_commit_tab`".into(),
                source: Some("rust-analyzer".into()),
            },
            DiagnosticItem {
                line: 0,
                column: 0,
                end_line: 0,
                end_column: 2,
                severity: DiagnosticSeverity::Warning,
                message: "unrelated".into(),
                source: None,
            },
        ];
        let offset = source.find("open_commit_tab").unwrap() + 4;
        let (range, matched) = diagnostics_at_offset(source, &items, offset).unwrap();
        assert_eq!(&source[range], "open_commit_tab");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].message, "no method named `open_commit_tab`");
        assert!(diagnostics_at_offset(source, &items, source.len() - 1).is_none());
    }
}
