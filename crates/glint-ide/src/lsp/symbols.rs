//! Document symbol parsing (LSP `textDocument/documentSymbol`) and local heuristic fallback.

use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentSymbolItem {
    pub name: String,
    pub kind: &'static str,
    pub line: usize,
    pub detail: Option<String>,
    pub depth: usize,
}

/// Returns the index of the last symbol declared at or before `line` (1-indexed).
pub fn active_symbol_for_line(symbols: &[DocumentSymbolItem], line: usize) -> Option<usize> {
    if line == 0 || symbols.is_empty() {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    for (idx, sym) in symbols.iter().enumerate() {
        if sym.line <= line && best.is_none_or(|(_, best_line)| sym.line >= best_line) {
            best = Some((idx, sym.line));
        }
    }
    best.map(|(idx, _)| idx)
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
    depth: usize,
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
            depth,
        });
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            collect_document_symbols(children, Some(name), depth + 1, out);
        }
    }
}

pub fn parse_document_symbols(message: Value) -> Vec<DocumentSymbolItem> {
    let mut out = Vec::new();
    if let Some(items) = message.get("result").and_then(Value::as_array) {
        collect_document_symbols(items, None, 0, &mut out);
    }
    out
}

fn leading_indent(raw: &str) -> usize {
    let mut indent = 0;
    for byte in raw.bytes() {
        match byte {
            b' ' => indent += 1,
            b'\t' => indent += 4,
            _ => break,
        }
    }
    indent
}

fn push_symbol_depth(indent_stack: &mut Vec<usize>, indent: usize) -> usize {
    while indent_stack.last().is_some_and(|&top| top >= indent) {
        indent_stack.pop();
    }
    let depth = indent_stack.len();
    indent_stack.push(indent);
    depth
}

/// Fast local heuristic symbol extractor for files without an active LSP server.
pub fn extract_local_symbols(path: &Path, source: &str) -> Vec<DocumentSymbolItem> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut out = Vec::new();
    let mut indent_stack: Vec<usize> = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let indent = leading_indent(raw);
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
                            depth: hashes.saturating_sub(1),
                        });
                    }
                }
            }
            "rs" => {
                if trimmed.starts_with('}') {
                    while indent_stack.last().is_some_and(|&top| top >= indent) {
                        indent_stack.pop();
                    }
                    continue;
                }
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
                            let depth = push_symbol_depth(&mut indent_stack, indent);
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                                depth,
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
                            depth: 0,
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
                            depth: 0,
                        });
                    }
                }
            }
            "py" => {
                if trimmed.starts_with('#') {
                    continue;
                }
                let rest = trimmed.strip_prefix("async ").unwrap_or(trimmed);
                let mut matched = false;
                for (kw, kind) in [("def ", "fn"), ("class ", "class")] {
                    if let Some(after) = rest.strip_prefix(kw) {
                        let name: String = after
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect();
                        if !name.is_empty() {
                            let depth = push_symbol_depth(&mut indent_stack, indent);
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                                depth,
                            });
                            matched = true;
                        }
                        break;
                    }
                }
                if !matched
                    && !trimmed.starts_with(')')
                    && !trimmed.starts_with(']')
                    && !trimmed.starts_with('}')
                {
                    while indent_stack.last().is_some_and(|&top| top >= indent) {
                        indent_stack.pop();
                    }
                }
            }
            "ts" | "tsx" | "js" | "jsx" => {
                if trimmed.starts_with('}') {
                    while indent_stack.last().is_some_and(|&top| top >= indent) {
                        indent_stack.pop();
                    }
                    continue;
                }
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
                            let depth = push_symbol_depth(&mut indent_stack, indent);
                            out.push(DocumentSymbolItem {
                                name,
                                kind,
                                line: line_no,
                                detail: None,
                                depth,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_depths_and_resolves_active_symbol_for_line() {
        let rs = "\
pub struct Foo {
    x: i32,
}
impl Foo {
    pub(crate) fn helper(&self) {}
}
fn top() {}
";
        let syms = extract_local_symbols(Path::new("demo.rs"), rs);
        assert_eq!(syms.len(), 4);
        assert_eq!((syms[0].name.as_str(), syms[0].depth), ("Foo", 0));
        assert_eq!((syms[1].name.as_str(), syms[1].depth), ("Foo", 0));
        assert_eq!((syms[2].name.as_str(), syms[2].depth), ("helper", 1));
        assert_eq!((syms[3].name.as_str(), syms[3].depth), ("top", 0));

        assert_eq!(active_symbol_for_line(&syms, 0), None);
        assert_eq!(active_symbol_for_line(&syms, 1), Some(0));
        assert_eq!(active_symbol_for_line(&syms, 3), Some(0));
        assert_eq!(active_symbol_for_line(&syms, 5), Some(2));
        assert_eq!(active_symbol_for_line(&syms, 99), Some(3));

        let md = "# Title\n## Section\n### Detail\n";
        let md_syms = extract_local_symbols(Path::new("README.md"), md);
        assert_eq!(md_syms.iter().map(|s| s.depth).collect::<Vec<_>>(), vec![0, 1, 2]);

        let lsp = serde_json::json!({
            "result": [{
                "name": "Server",
                "kind": 23,
                "selectionRange": { "start": { "line": 0 } },
                "children": [{
                    "name": "start",
                    "kind": 6,
                    "selectionRange": { "start": { "line": 4 } }
                }]
            }]
        });
        let parsed = parse_document_symbols(lsp);
        assert_eq!(parsed.len(), 2);
        assert_eq!((parsed[0].name.as_str(), parsed[0].depth), ("Server", 0));
        assert_eq!((parsed[1].name.as_str(), parsed[1].depth), ("start", 1));
    }

    #[test]
    fn active_symbol_for_line_handles_unsorted_and_same_line_symbols() {
        let make = |name: &str, line: usize| DocumentSymbolItem {
            name: name.to_owned(),
            kind: "fn",
            line,
            detail: None,
            depth: 0,
        };

        let pair = vec![make("later", 10), make("earlier", 3)];
        assert_eq!(active_symbol_for_line(&pair, 5), Some(1));
        assert_eq!(active_symbol_for_line(&pair, 2), None);
        assert_eq!(active_symbol_for_line(&pair, 10), Some(0));

        let mixed = vec![make("a", 10), make("b", 3), make("c", 5), make("d", 2)];
        assert_eq!(active_symbol_for_line(&mixed, 7), Some(2));

        let ties = vec![make("after", 10), make("first", 5), make("second", 5)];
        assert_eq!(active_symbol_for_line(&ties, 5), Some(2));
    }

    #[test]
    fn extracts_nested_depths_for_rust_python_and_js_ts() {
        let rs = "\
mod outer {
    impl Foo {
        pub(crate) fn helper(&self) {
            fn leaf() {}
        }
        fn sibling(&self) {}
    }
}
fn top() {}
";
        let rs_syms = extract_local_symbols(Path::new("nested.rs"), rs);
        assert_eq!(
            rs_syms
                .iter()
                .map(|s| (s.name.as_str(), s.depth))
                .collect::<Vec<_>>(),
            vec![
                ("outer", 0),
                ("Foo", 1),
                ("helper", 2),
                ("leaf", 3),
                ("sibling", 2),
                ("top", 0),
            ]
        );

        let py = "\
class Service:
    def run(self):
        def inner():
            pass
    @staticmethod
    def other():
        pass
if __name__ == \"__main__\":
    def main_helper():
        pass
";
        let py_syms = extract_local_symbols(Path::new("nested.py"), py);
        assert_eq!(
            py_syms
                .iter()
                .map(|s| (s.name.as_str(), s.depth))
                .collect::<Vec<_>>(),
            vec![
                ("Service", 0),
                ("run", 1),
                ("inner", 2),
                ("other", 1),
                ("main_helper", 0),
            ]
        );

        let ts = "\
export function outer() {
    function mid() {
        async function leaf() {}
    }
    function sibling() {}
}
class Top {}
";
        let ts_syms = extract_local_symbols(Path::new("nested.ts"), ts);
        assert_eq!(
            ts_syms
                .iter()
                .map(|s| (s.name.as_str(), s.depth))
                .collect::<Vec<_>>(),
            vec![
                ("outer", 0),
                ("mid", 1),
                ("leaf", 2),
                ("sibling", 1),
                ("Top", 0),
            ]
        );
    }
}
