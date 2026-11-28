//! Language-agnostic "go to definition": finds the declaration of an identifier by
//! scanning project sources for declaration keywords (`fn`, `class`, `def`, …).
use std::path::{Path, PathBuf};

const KEYWORDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "trait",
    "type",
    "const",
    "static",
    "mod",
    "union",
    "macro_rules!",
    "function",
    "class",
    "interface",
    "def",
    "let",
    "var",
    "val",
    "func",
    "object",
    "protocol",
    "typealias",
    "module",
    "record",
    "namespace",
    "extension",
    "defmodule",
    "defp",
    "sub",
    "package",
];
const MAX_FILE_SIZE: u64 = 1024 * 1024;

fn is_ident(ch: char) -> bool {
    ch == '_' || ch == '$' || ch.is_alphanumeric()
}

/// Whether `line` declares `ident` (e.g. `pub fn ident(`, `class ident:`, `ident = 1`).
fn declares(line: &str, ident: &str) -> bool {
    let mut from = 0;
    while let Some(found) = line[from..].find(ident) {
        let start = from + found;
        let end = start + ident.len();
        from = end;
        if line[..start].chars().next_back().is_some_and(is_ident)
            || line[end..].chars().next().is_some_and(is_ident)
        {
            continue;
        }
        let before = line[..start].trim_end();
        if before.len() < line[..start].len()
            && let Some(word) = before.rsplit(|c: char| c.is_whitespace()).next()
            && KEYWORDS.contains(&word.trim_start_matches(['(', '{']))
        {
            return true;
        }
        // `mut`/`ref` bindings and `def self.name` style prefixes.
        if before.ends_with(" mut") || before.ends_with(" ref") {
            let bare = before[..before.len() - 4].trim_end();
            if bare.ends_with("let") || bare.ends_with("static") {
                return true;
            }
        }
        // Top-level assignment: `NAME = value` / `NAME := value`.
        if start == 0 {
            let rest = line[end..].trim_start();
            if (rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>"))
                || rest.starts_with(":=")
            {
                return true;
            }
        }
    }
    false
}

fn first_declaration(path: &Path, ident: &str) -> Option<usize> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_SIZE {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .position(|line| line.contains(ident) && declares(line, ident))
        .map(|index| index + 1)
}

/// The declaration of `ident`, preferring `current` and then files of the same type.
pub(super) fn find(root: &Path, current: &Path, ident: &str) -> Result<(String, usize), String> {
    if ident.is_empty() || ident.chars().all(|c| c.is_ascii_digit()) {
        return Err("光标处不是符号".into());
    }
    if let Some(line) = first_declaration(current, ident) {
        return Ok((current.to_string_lossy().into_owned(), line));
    }
    let extension = current.extension().map(|e| e.to_os_string());
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(root)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .filter(|path| path != current && path.extension().map(|e| e.to_os_string()) == extension)
        .collect();
    files.sort();
    for path in files {
        if let Some(line) = first_declaration(&path, ident) {
            return Ok((path.to_string_lossy().into_owned(), line));
        }
    }
    Err(format!("未找到 {ident} 的定义"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_declarations_but_not_uses() {
        assert!(declares("    pub async fn open_at(&mut self) {", "open_at"));
        assert!(declares("pub(super) struct GoSymbol {", "GoSymbol"));
        assert!(declares("class Foo(Base):", "Foo"));
        assert!(declares("let mut count = 0;", "count"));
        assert!(declares("MAX = 10", "MAX"));
        assert!(!declares("self.open_at(path, line, cx);", "open_at"));
        assert!(!declares("fn open_at_end() {}", "open_at"));
        assert!(!declares("if MAX == 10 {", "MAX"));
    }
}
