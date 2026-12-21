//! Parsers and workspace-edit appliers for LSP P1 intelligence capabilities:
//! hover, signature help, completion, document highlight, code actions, and rename.

use reqwest::Url;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;

/// Convert a 0-based LSP `(line, character_utf16)` position into a UTF-8 byte offset in `source`.
pub(crate) fn lsp_pos_to_byte_offset(source: &str, line: usize, character_utf16: usize) -> usize {
    let mut current_line = 0usize;
    let mut line_start = 0usize;
    if line > 0 {
        let bytes = source.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() && current_line < line {
            if bytes[i] == b'\n' {
                current_line += 1;
                line_start = i + 1;
            }
            i += 1;
        }
        if current_line < line {
            return source.len();
        }
    }
    let rest = &source[line_start..];
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line_str = rest[..line_end].trim_end_matches('\r');
    let mut utf16_col = 0usize;
    let mut byte_col = 0usize;
    for ch in line_str.chars() {
        if utf16_col >= character_utf16 {
            break;
        }
        utf16_col += ch.len_utf16();
        byte_col += ch.len_utf8();
    }
    (line_start + byte_col).min(source.len())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverInfo {
    pub contents: String,
}

fn extract_markup(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(obj) = value.as_object()
        && let Some(val) = obj.get("value").and_then(Value::as_str)
    {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(lang) = obj.get("language").and_then(Value::as_str) {
            return Some(format!("```{lang}\n{trimmed}\n```"));
        }
        return Some(trimmed.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let parts: Vec<String> = arr.iter().filter_map(extract_markup).collect();
        if !parts.is_empty() {
            return Some(parts.join("\n\n"));
        }
    }
    None
}

pub(crate) fn parse_hover(message: Value) -> Option<HoverInfo> {
    let contents = message.pointer("/result/contents")?;
    let text = extract_markup(contents)?;
    Some(HoverInfo { contents: text })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SignatureInfo {
    pub label: String,
    pub active_parameter: Option<usize>,
    pub documentation: Option<String>,
}

pub(crate) fn parse_signature_help(message: Value) -> Option<SignatureInfo> {
    let result = message.get("result")?;
    let signatures = result.get("signatures")?.as_array()?;
    let active_sig = result
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let sig = signatures.get(active_sig).or_else(|| signatures.first())?;
    let label = sig.get("label")?.as_str()?.trim().to_owned();
    if label.is_empty() {
        return None;
    }
    let active_parameter = sig
        .get("activeParameter")
        .or_else(|| result.get("activeParameter"))
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let documentation = sig.get("documentation").and_then(extract_markup);
    Some(SignatureInfo {
        label,
        active_parameter,
        documentation,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompletionEntry {
    pub label: String,
    pub detail: Option<String>,
    pub insert_text: String,
    pub kind: &'static str,
}

fn completion_kind_label(kind: u64) -> &'static str {
    match kind {
        2 => "method",
        3 => "fn",
        4 => "ctor",
        5 => "field",
        6 => "var",
        7 => "class",
        8 => "iface",
        9 => "mod",
        10 => "prop",
        12 => "val",
        13 => "enum",
        14 => "kw",
        15 => "snip",
        21 => "const",
        22 => "struct",
        _ => "item",
    }
}

/// Strip simple LSP snippet tabstop syntax (e.g. `foo($1)` -> `foo()`).
fn strip_snippet_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                // `${1:default}` -> `default`
                if let Some(close) = text[i + 2..].find('}') {
                    let inner = &text[i + 2..i + 2 + close];
                    if let Some((_, default_val)) = inner.split_once(':') {
                        out.push_str(default_val);
                    }
                    i = i + 2 + close + 1;
                    continue;
                }
            } else if i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                i += 2;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn parse_completion(message: Value) -> Vec<CompletionEntry> {
    let result = &message["result"];
    let items = if let Some(arr) = result.as_array() {
        arr
    } else if let Some(arr) = result.get("items").and_then(Value::as_array) {
        arr
    } else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len().min(60));
    for item in items.iter().take(60) {
        let Some(label) = item.get("label").and_then(Value::as_str) else {
            continue;
        };
        let raw_insert = item
            .pointer("/textEdit/newText")
            .and_then(Value::as_str)
            .or_else(|| item.get("insertText").and_then(Value::as_str))
            .unwrap_or(label);
        let insert_text = strip_snippet_placeholders(raw_insert);
        let detail = item
            .get("detail")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let kind = completion_kind_label(item.get("kind").and_then(Value::as_u64).unwrap_or(0));
        out.push(CompletionEntry {
            label: label.to_owned(),
            detail,
            insert_text,
            kind,
        });
    }
    out
}

pub(crate) fn parse_document_highlights(message: Value, source: &str) -> Vec<Range<usize>> {
    let Some(items) = message["result"].as_array() else {
        return Vec::new();
    };
    let mut ranges = Vec::with_capacity(items.len());
    for item in items {
        let Some(start) = item.pointer("/range/start") else {
            continue;
        };
        let Some(end) = item.pointer("/range/end") else {
            continue;
        };
        let sl = start.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
        let sc = start.get("character").and_then(Value::as_u64).unwrap_or(0) as usize;
        let el = end.get("line").and_then(Value::as_u64).unwrap_or(sl as u64) as usize;
        let ec = end.get("character").and_then(Value::as_u64).unwrap_or(sc as u64) as usize;
        let s_off = lsp_pos_to_byte_offset(source, sl, sc);
        let e_off = lsp_pos_to_byte_offset(source, el, ec);
        if s_off < e_off {
            ranges.push(s_off..e_off);
        }
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    ranges.dedup();
    ranges
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextEdit {
    pub start_line: usize,
    pub start_char: usize,
    pub end_line: usize,
    pub end_char: usize,
    pub new_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkspaceEdit {
    pub changes: BTreeMap<PathBuf, Vec<TextEdit>>,
}

impl WorkspaceEdit {
    pub fn is_empty(&self) -> bool {
        self.changes.values().all(Vec::is_empty)
    }
}

fn parse_text_edit(edit: &Value) -> Option<TextEdit> {
    let start = edit.pointer("/range/start")?;
    let end = edit.pointer("/range/end")?;
    let new_text = edit.get("newText")?.as_str()?.to_owned();
    Some(TextEdit {
        start_line: start.get("line")?.as_u64()? as usize,
        start_char: start.get("character")?.as_u64()? as usize,
        end_line: end.get("line")?.as_u64()? as usize,
        end_char: end.get("character")?.as_u64()? as usize,
        new_text,
    })
}

pub(crate) fn parse_workspace_edit(value: &Value) -> WorkspaceEdit {
    let mut edit = WorkspaceEdit::default();
    if let Some(changes) = value.get("changes").and_then(Value::as_object) {
        for (uri_str, edits) in changes {
            let Ok(uri) = Url::parse(uri_str) else {
                continue;
            };
            let Ok(path) = uri.to_file_path() else {
                continue;
            };
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            if let Some(arr) = edits.as_array() {
                let parsed: Vec<TextEdit> = arr.iter().filter_map(parse_text_edit).collect();
                if !parsed.is_empty() {
                    edit.changes.entry(path).or_default().extend(parsed);
                }
            }
        }
    }
    if let Some(doc_changes) = value.get("documentChanges").and_then(Value::as_array) {
        for doc_change in doc_changes {
            let Some(uri_str) = doc_change
                .pointer("/textDocument/uri")
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Ok(uri) = Url::parse(uri_str) else {
                continue;
            };
            let Ok(path) = uri.to_file_path() else {
                continue;
            };
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            if let Some(arr) = doc_change.get("edits").and_then(Value::as_array) {
                let parsed: Vec<TextEdit> = arr.iter().filter_map(parse_text_edit).collect();
                if !parsed.is_empty() {
                    edit.changes.entry(path).or_default().extend(parsed);
                }
            }
        }
    }
    edit
}

/// Apply all edits in a `WorkspaceEdit` to disk. Returns `(files_modified, edits_applied)`.
pub(crate) fn apply_workspace_edit(edit: &WorkspaceEdit) -> Result<(usize, usize), String> {
    if edit.is_empty() {
        return Err("没有可应用的修改".to_owned());
    }
    let mut prepared: Vec<(PathBuf, String, usize)> = Vec::new();
    for (path, edits) in &edit.changes {
        if edits.is_empty() {
            continue;
        }
        let mut content = std::fs::read_to_string(path)
            .map_err(|e| format!("无法读取文件 {}: {e}", path.display()))?;
        let mut byte_edits: Vec<(usize, usize, &str)> = edits
            .iter()
            .map(|e| {
                let start = lsp_pos_to_byte_offset(&content, e.start_line, e.start_char);
                let end = lsp_pos_to_byte_offset(&content, e.end_line, e.end_char);
                (start.min(end), start.max(end), e.new_text.as_str())
            })
            .collect();
        // Sort descending by start offset so earlier offsets stay valid when splicing.
        byte_edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let count = byte_edits.len();
        for (start, end, replacement) in byte_edits {
            if content.is_char_boundary(start) && content.is_char_boundary(end) {
                content.replace_range(start..end, replacement);
            }
        }
        prepared.push((path.clone(), content, count));
    }
    let mut files_modified = 0usize;
    let mut edits_applied = 0usize;
    for (path, content, count) in prepared {
        std::fs::write(&path, content)
            .map_err(|e| format!("无法写入文件 {}: {e}", path.display()))?;
        files_modified += 1;
        edits_applied += count;
    }
    Ok((files_modified, edits_applied))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeActionEntry {
    pub title: String,
    pub kind: Option<String>,
    pub edit: Option<WorkspaceEdit>,
}

pub(crate) fn parse_code_actions(message: Value) -> Vec<CodeActionEntry> {
    let Some(items) = message["result"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(title) = item.get("title").and_then(Value::as_str) else {
            continue;
        };
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let edit = item
            .get("edit")
            .map(parse_workspace_edit)
            .filter(|e| !e.is_empty());
        out.push(CodeActionEntry {
            title: title.to_owned(),
            kind,
            edit,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::diagnostics::{DiagnosticSeverity, parse_publish_diagnostics, to_code_diagnostics};
    use serde_json::json;

    #[test]
    fn lsp_parsers_handle_hover_completion_highlight_and_diagnostics() {
        let source = "fn greet(name: &str) {\n    println!(\"{}\", name);\n}\n";
        let hover = parse_hover(json!({
            "result": { "contents": { "kind": "markdown", "value": "```rust\nfn greet(name: &str)\n```" } }
        }))
        .unwrap();
        assert!(hover.contents.contains("fn greet"));

        let sig = parse_signature_help(json!({
            "result": {
                "signatures": [{ "label": "greet(name: &str)" }],
                "activeSignature": 0,
                "activeParameter": 0
            }
        }))
        .unwrap();
        assert_eq!(sig.label, "greet(name: &str)");
        assert_eq!(sig.active_parameter, Some(0));

        let completions = parse_completion(json!({
            "result": {
                "items": [
                    { "label": "greet", "kind": 3, "insertText": "greet(${1:name})", "detail": "fn(&str)" }
                ]
            }
        }));
        assert_eq!(completions.len(), 1);
        assert_eq!(completions[0].insert_text, "greet(name)");
        assert_eq!(completions[0].kind, "fn");

        let highlights = parse_document_highlights(
            json!({
                "result": [
                    { "range": { "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 13 } } },
                    { "range": { "start": { "line": 1, "character": 19 }, "end": { "line": 1, "character": 23 } } }
                ]
            }),
            source,
        );
        assert_eq!(highlights.len(), 2);
        assert_eq!(&source[highlights[0].clone()], "name");
        assert_eq!(&source[highlights[1].clone()], "name");

        let tmp = std::env::temp_dir().join("glint_lsp_test_diag.rs");
        let uri = Url::from_file_path(&tmp).unwrap();
        let (_, diags) = parse_publish_diagnostics(&json!({
            "uri": uri.as_str(),
            "diagnostics": [{
                "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 8 } },
                "severity": 1,
                "message": "unused function"
            }]
        }))
        .unwrap();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        let code_diags = to_code_diagnostics(source, &diags);
        assert_eq!(code_diags.len(), 1);
        assert_eq!(&source[code_diags[0].range.clone()], "greet");
    }

    #[test]
    fn workspace_edit_applies_multiple_edits_safely() {
        let tmp = std::env::temp_dir().join("glint_lsp_rename_test.rs");
        std::fs::write(&tmp, "let alpha = 1;\nlet beta = alpha + alpha;\n").unwrap();
        let uri = Url::from_file_path(&tmp).unwrap();
        let edit = parse_workspace_edit(&json!({
            "changes": {
                uri.as_str(): [
                    { "range": { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 9 } }, "newText": "count" },
                    { "range": { "start": { "line": 1, "character": 11 }, "end": { "line": 1, "character": 16 } }, "newText": "count" },
                    { "range": { "start": { "line": 1, "character": 19 }, "end": { "line": 1, "character": 24 } }, "newText": "count" }
                ]
            }
        }));
        let (files, applied) = apply_workspace_edit(&edit).unwrap();
        assert_eq!(files, 1);
        assert_eq!(applied, 3);
        let updated = std::fs::read_to_string(&tmp).unwrap();
        assert_eq!(updated, "let count = 1;\nlet beta = count + count;\n");
        let _ = std::fs::remove_file(&tmp);
    }
}
