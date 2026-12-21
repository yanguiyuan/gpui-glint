//! Document symbol parsing (LSP `textDocument/documentSymbol`) and local heuristic fallback.

use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DocumentSymbolItem {
    pub name: String,
    pub kind: &'static str,
    pub line: usize,
    pub detail: Option<String>,
}

fn lsp_symbol_kind_label(kind: u64) -> &'static str {
    match kind {
        2 | 3 | 4 => "mod",
        5 => "class",
        6 => "method",
        7 | 8 => "field",
        9 => "ctor",
        10 => "enum",
        11 => "interface",
        12 => "fn",
        13 => "var",
        14 => "const",
        22 => "member",
        23 => "struct",
        _ => "sym",
    }
}

fn collect_document_symbols(
    items: &[Value],
    prefix: Option<&str>,
    out: &mut Vec<DocumentSymbolItem>,
) {
    for item in items {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let kind = item
            .get("kind")
            .and_then(Value::as_u64)
            .map(lsp_symbol_kind_label)
            .unwrap_or("sym");
        let line = item
            .pointer("/selectionRange/start/line")
            .or_else(|| item.pointer("/range/start/line"))
            .or_else(|| item.pointer("/location/range/start/line"))
            .and_then(Value::as_u64)
            .map(|l| l as usize + 1)
            .unwrap_or(1);
        let detail = item
            .get("detail")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                item.get("containerName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            })
            .or_else(|| prefix.map(ToOwned::to_owned));
        out.push(DocumentSymbolItem {
            name: name.to_owned(),
            kind,
            line,
            detail,
        });
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            collect_document_symbols(children, Some(name), out);
        }
    }
}

pub(crate) fn parse_document_symbols(message: Value) -> Vec<DocumentSymbolItem> {
    let mut out = Vec::new();
    if let Some(items) = message.get("result").and_then(Value::as_array) {
        collect_document_symbols(items, None, &mut out);
    }
    out
}

/// Fast local heuristic symbol extractor for files without an active LSP server.
pub(crate) fn extract_local_symbols(path: &Path, source: &str) -> Vec<DocumentSymbolItem> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut out = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        match ext.as_str() {
            "md" | "markdown" => {
                let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
                if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
                    let title = trimmed[hashes..].trim();
                    if !title.is_empty() {
                        out.push(DocumentSymbolItem {
                            name: title.to_owned(),
                            kind: "heading",
                            line: line_no,
                            detail: Some(format!("H{hashes}")),
                        });
                    }
                }
            }
            "rs" => {
                let rest = trimmed
                    .strip_prefix("pub(crate) ")
                    .or_else(|| trimmed.strip_prefix("pub(super) "))
                    .or_else(|| trimmed.strip_prefix("pub "))
                    .unwrap_or(trimmed);
                let rest = rest.strip_prefix("async ").unwrap_or(rest);
                for (kw, kind) in [
                    ("fn ", "fn"),
                    ("struct ", "struct"),
                    ("enum ", "enum"),
                    ("trait ", "interface"),
                    ("impl ", "class"),
                    ("mod ", "mod"),
                    ("const ", "const"),
                ] {
                    if let Some(after) = rest.strip_prefix(kw) {
                        let name: String = after
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
                            .collect();
                        if !name.is_empty() {
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                            });
                        }
                        break;
                    }
                }
            }
            "go" => {
                if let Some(after) = trimmed.strip_prefix("func ") {
                    let (detail, sig) = if let Some(rest) = after.strip_prefix('(') {
                        if let Some((recv, tail)) = rest.split_once(')') {
                            (Some(recv.trim().to_owned()), tail.trim_start())
                        } else {
                            (None, after)
                        }
                    } else {
                        (None, after)
                    };
                    let name: String = sig
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        out.push(DocumentSymbolItem {
                            name,
                            kind: if detail.is_some() { "method" } else { "fn" },
                            line: line_no,
                            detail,
                        });
                    }
                } else if let Some(after) = trimmed.strip_prefix("type ") {
                    let name: String = after
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        let kind = if after.contains("interface") {
                            "interface"
                        } else {
                            "struct"
                        };
                        out.push(DocumentSymbolItem {
                            name,
                            kind,
                            line: line_no,
                            detail: None,
                        });
                    }
                }
            }
            "py" => {
                let rest = trimmed.strip_prefix("async ").unwrap_or(trimmed);
                for (kw, kind) in [("def ", "fn"), ("class ", "class")] {
                    if let Some(after) = rest.strip_prefix(kw) {
                        let name: String = after
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect();
                        if !name.is_empty() {
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                            });
                        }
                        break;
                    }
                }
            }
            "ts" | "tsx" | "js" | "jsx" => {
                let rest = trimmed
                    .strip_prefix("export default ")
                    .or_else(|| trimmed.strip_prefix("export "))
                    .unwrap_or(trimmed);
                let rest = rest.strip_prefix("async ").unwrap_or(rest);
                for (kw, kind) in [
                    ("function ", "fn"),
                    ("class ", "class"),
                    ("interface ", "interface"),
                    ("type ", "struct"),
                ] {
                    if let Some(after) = rest.strip_prefix(kw) {
                        let name: String = after
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                            .collect();
                        if !name.is_empty() {
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                            });
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}
