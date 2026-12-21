//! Parsers and workspace-edit appliers for LSP P1 intelligence capabilities:
//! hover, signature help, completion, document highlight, code actions, and rename.

use reqwest::Url;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;

/// Convert a 0-based LSP `(line, character_utf16)` position into a UTF-8 byte offset in `source`.
pub fn lsp_pos_to_byte_offset(source: &str, line: usize, character_utf16: usize) -> usize {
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
pub struct HoverLink {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoverDocBlock {
    /// Regular paragraph text (may contain inline `` `code` `` spans).
    Paragraph(String),
    /// Bullet list items (`- item`, `* item`, `• item`).
    BulletList(Vec<String>),
    /// Secondary fenced code example inside documentation.
    CodeBlock {
        language: Option<String>,
        code: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverInfo {
    /// Raw Markdown string from the LSP server.
    pub contents: String,
    /// Optional package or module path (e.g. `conversion`, `std::collections`).
    pub package: Option<String>,
    /// Language tag of the primary symbol signature (e.g. `go`, `rust`, `typescript`).
    pub signature_lang: Option<String>,
    /// Primary symbol signature code with markdown fences stripped.
    pub signature_code: Option<String>,
    /// Structured documentation blocks rendered below the signature.
    pub doc_blocks: Vec<HoverDocBlock>,
    /// Extracted reference documentation links (e.g. `pkg.go.dev`, `docs.rs`).
    pub links: Vec<HoverLink>,
}

fn parse_standalone_markdown_link(line: &str) -> Option<HoverLink> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(')') {
        return None;
    }
    let sep = trimmed.find("](")?;
    let label = trimmed[1..sep].trim();
    let url = trimmed[sep + 2..trimmed.len() - 1].trim();
    if label.is_empty() || url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
        return None;
    }
    // Ensure there isn't a second link or trailing prose after the first `)`.
    if trimmed[sep + 2..trimmed.len() - 1].contains(')') {
        return None;
    }
    Some(HoverLink {
        label: label.to_owned(),
        url: url.to_owned(),
    })
}

fn is_horizontal_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3
        && (t.chars().all(|c| c == '-' || c == ' ') && t.contains("---")
            || t.chars().all(|c| c == '*' || c == ' ') && t.contains("***")
            || t.chars().all(|c| c == '_' || c == ' ') && t.contains("___"))
}

fn strip_bullet_prefix(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    for prefix in ["- ", "* ", "• ", "· "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let cleaned = rest.trim();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

fn is_module_path_block(code: &str) -> bool {
    let trimmed = code.trim();
    !trimmed.is_empty()
        && !trimmed.contains('\n')
        && !trimmed.contains(' ')
        && !trimmed.contains('(')
        && !trimmed.contains('{')
        && !trimmed.contains(';')
        && (trimmed.contains("::") || trimmed.contains('/') || trimmed.contains('.'))
}

fn infer_package_from_signature_or_links(
    signature_code: Option<&str>,
    links: &[HoverLink],
) -> Option<String> {
    if let Some(code) = signature_code {
        for line in code.lines() {
            let trimmed = line.trim();
            if let Some(pkg) = trimmed
                .strip_prefix("package ")
                .or_else(|| trimmed.strip_prefix("// package "))
            {
                let pkg = pkg.trim();
                if !pkg.is_empty() && !pkg.contains(' ') {
                    return Some(pkg.to_owned());
                }
            }
        }
        // Go imported symbol signature: `func pkg.Name(...)`, `type pkg.Name ...`, `var pkg.Name ...`, `const pkg.Name ...`
        let first = code.lines().next().unwrap_or("").trim();
        for prefix in ["func ", "type ", "var ", "const "] {
            if let Some(rest) = first.strip_prefix(prefix) {
                if !rest.starts_with('(') {
                    let head = rest
                        .split(|c: char| c == '(' || c == '[' || c.is_whitespace())
                        .next()
                        .unwrap_or("");
                    if let Some((pkg, sym)) = head.rsplit_once('.')
                        && !pkg.is_empty()
                        && !sym.is_empty()
                    {
                        return Some(pkg.to_owned());
                    }
                }
            }
        }
    }
    // Fallback: extract package prefix from `pkg.go.dev` link label like `` `conversion.ToStatus` on pkg.go.dev ``.
    for link in links {
        if let Some(rest) = link.label.strip_prefix('`')
            && let Some(end) = rest.find('`')
        {
            let qualified = &rest[..end];
            if let Some((pkg, _)) = qualified.rsplit_once('.')
                && !pkg.is_empty()
            {
                return Some(pkg.to_owned());
            }
        }
    }
    None
}

/// Parse an LSP Markdown hover payload into structured package, signature, doc blocks, and links.
pub fn parse_hover_markdown(raw: &str) -> HoverInfo {
    let mut package: Option<String> = None;
    let mut signature_lang: Option<String> = None;
    let mut signature_code: Option<String> = None;
    let mut doc_blocks: Vec<HoverDocBlock> = Vec::new();
    let mut links: Vec<HoverLink> = Vec::new();

    let mut pending_para: Vec<String> = Vec::new();
    let mut pending_bullets: Vec<String> = Vec::new();

    let flush_para = |pending: &mut Vec<String>, out: &mut Vec<HoverDocBlock>| {
        if !pending.is_empty() {
            let joined = pending.join(" ").trim().to_owned();
            if !joined.is_empty() {
                out.push(HoverDocBlock::Paragraph(joined));
            }
            pending.clear();
        }
    };
    let flush_bullets = |pending: &mut Vec<String>, out: &mut Vec<HoverDocBlock>| {
        if !pending.is_empty() {
            out.push(HoverDocBlock::BulletList(std::mem::take(pending)));
        }
    };

    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            flush_para(&mut pending_para, &mut doc_blocks);
            flush_bullets(&mut pending_bullets, &mut doc_blocks);
            let lang_tag = fence_rest.trim();
            let lang = (!lang_tag.is_empty()).then(|| lang_tag.to_owned());
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1; // skip closing ```
            }
            let code = code_lines.join("\n").trim().to_owned();
            if code.is_empty() {
                continue;
            }
            if signature_code.is_none() {
                signature_lang = lang;
                signature_code = Some(code);
            } else if package.is_none()
                && doc_blocks.is_empty()
                && signature_code
                    .as_deref()
                    .is_some_and(is_module_path_block)
            {
                // rust-analyzer emits module path as block 1 and symbol signature as block 2.
                package = signature_code.take();
                signature_lang = lang.or(signature_lang);
                signature_code = Some(code);
            } else {
                doc_blocks.push(HoverDocBlock::CodeBlock {
                    language: lang,
                    code,
                });
            }
            continue;
        }

        if trimmed.is_empty() || is_horizontal_rule(trimmed) {
            flush_para(&mut pending_para, &mut doc_blocks);
            flush_bullets(&mut pending_bullets, &mut doc_blocks);
            i += 1;
            continue;
        }

        if let Some(link) = parse_standalone_markdown_link(trimmed) {
            flush_para(&mut pending_para, &mut doc_blocks);
            flush_bullets(&mut pending_bullets, &mut doc_blocks);
            links.push(link);
            i += 1;
            continue;
        }

        if let Some(item) = strip_bullet_prefix(line) {
            flush_para(&mut pending_para, &mut doc_blocks);
            pending_bullets.push(item.to_owned());
            i += 1;
            continue;
        }

        flush_bullets(&mut pending_bullets, &mut doc_blocks);
        // Strip Go doc comment `// ` prefixes if an LSP returns raw comments.
        let cleaned = trimmed.strip_prefix("// ").unwrap_or(trimmed);
        pending_para.push(cleaned.to_owned());
        i += 1;
    }

    flush_para(&mut pending_para, &mut doc_blocks);
    flush_bullets(&mut pending_bullets, &mut doc_blocks);

    if package.is_none() {
        package = infer_package_from_signature_or_links(signature_code.as_deref(), &links);
    }

    HoverInfo {
        contents: raw.to_owned(),
        package,
        signature_lang,
        signature_code,
        doc_blocks,
        links,
    }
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

pub fn parse_hover(message: Value) -> Option<HoverInfo> {
    let contents = message.pointer("/result/contents")?;
    let text = extract_markup(contents)?;
    Some(parse_hover_markdown(&text))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInfo {
    pub label: String,
    pub active_parameter: Option<usize>,
    pub documentation: Option<String>,
}

pub fn parse_signature_help(message: Value) -> Option<SignatureInfo> {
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
pub struct CompletionEntry {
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

pub fn parse_completion(message: Value) -> Vec<CompletionEntry> {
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

pub fn parse_document_highlights(message: Value, source: &str) -> Vec<Range<usize>> {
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
pub struct TextEdit {
    pub start_line: usize,
    pub start_char: usize,
    pub end_line: usize,
    pub end_char: usize,
    pub new_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceEdit {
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

pub fn parse_workspace_edit(value: &Value) -> WorkspaceEdit {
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
pub fn apply_workspace_edit(edit: &WorkspaceEdit) -> Result<(usize, usize), String> {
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
pub struct CodeActionEntry {
    pub title: String,
    pub kind: Option<String>,
    pub edit: Option<WorkspaceEdit>,
}

pub fn parse_code_actions(message: Value) -> Vec<CodeActionEntry> {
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

    #[test]
    fn hover_markdown_parses_gopls_and_rust_analyzer_payloads() {
        let go_md = "```go\nfunc conversion.ParseStatus(raw string) (int, error)\n```\n\nParseStatus converts a status string into an internal integer code.\n\n- empty: returns default\n- active: returns 1\n- banned: returns 2\n\n[`conversion.ParseStatus` on pkg.go.dev](https://pkg.go.dev/example.com/conversion#ParseStatus)";
        let go_info = parse_hover_markdown(go_md);
        assert_eq!(go_info.package.as_deref(), Some("conversion"));
        assert_eq!(go_info.signature_lang.as_deref(), Some("go"));
        assert_eq!(
            go_info.signature_code.as_deref(),
            Some("func conversion.ParseStatus(raw string) (int, error)")
        );
        assert_eq!(go_info.doc_blocks.len(), 2);
        assert!(matches!(
            &go_info.doc_blocks[0],
            HoverDocBlock::Paragraph(p) if p.contains("ParseStatus converts")
        ));
        assert!(matches!(
            &go_info.doc_blocks[1],
            HoverDocBlock::BulletList(items) if items.len() == 3 && items[1] == "active: returns 1"
        ));
        assert_eq!(go_info.links.len(), 1);
        assert_eq!(
            go_info.links[0].url,
            "https://pkg.go.dev/example.com/conversion#ParseStatus"
        );

        let rust_md = "```rust\nmy_crate::router\n```\n\n```rust\npub fn dispatch(req: Request) -> Response\n```\n\n---\nDispatches a request through registered handlers.";
        let rust_info = parse_hover_markdown(rust_md);
        assert_eq!(rust_info.package.as_deref(), Some("my_crate::router"));
        assert_eq!(rust_info.signature_lang.as_deref(), Some("rust"));
        assert_eq!(
            rust_info.signature_code.as_deref(),
            Some("pub fn dispatch(req: Request) -> Response")
        );
        assert_eq!(
            rust_info.doc_blocks,
            vec![HoverDocBlock::Paragraph(
                "Dispatches a request through registered handlers.".to_owned()
            )]
        );
    }
}
