//! Unified diff hunk parser, single-hunk patch builder, and file language helper
//! shared across IDE and Code Review features without cross-feature crate coupling.

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub index: usize,
    pub header: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub added: usize,
    pub removed: usize,
    /// Standalone unified diff patch containing file headers + this single hunk,
    /// directly consumable by `git apply --cached` or `git apply -R`.
    pub patch: String,
}

fn parse_range(token: &str) -> (usize, usize) {
    let trimmed = token.trim_start_matches(['-', '+']);
    if let Some((start, count)) = trimmed.split_once(',') {
        (
            start.parse::<usize>().unwrap_or(0),
            count.parse::<usize>().unwrap_or(1),
        )
    } else {
        (trimmed.parse::<usize>().unwrap_or(0), 1)
    }
}

/// Split a single-file unified `git diff` output into standalone hunk patches.
pub fn parse_unified_hunks(raw_diff: &str) -> Vec<DiffHunk> {
    let mut file_headers = Vec::new();
    let mut hunks = Vec::new();
    let mut current_header: Option<String> = None;
    let mut current_lines: Vec<&str> = Vec::new();

    let flush = |hunks: &mut Vec<DiffHunk>,
                 file_headers: &[&str],
                 header: String,
                 body: Vec<&str>| {
        let mut parts = header.split_whitespace();
        let _at = parts.next();
        let (old_start, old_count) = parts.next().map(parse_range).unwrap_or((0, 0));
        let (new_start, new_count) = parts.next().map(parse_range).unwrap_or((0, 0));
        let mut added = 0usize;
        let mut removed = 0usize;
        let estimated_len = file_headers.iter().map(|h| h.len() + 1).sum::<usize>()
            + header.len()
            + 1
            + body.iter().map(|l| l.len() + 1).sum::<usize>();
        let mut patch = String::with_capacity(estimated_len);
        for h in file_headers {
            patch.push_str(h);
            patch.push('\n');
        }
        patch.push_str(&header);
        patch.push('\n');
        for line in &body {
            if line.starts_with('+') && !line.starts_with("+++") {
                added += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                removed += 1;
            }
            patch.push_str(line);
            patch.push('\n');
        }
        let index = hunks.len();
        hunks.push(DiffHunk {
            index,
            header,
            old_start,
            old_count,
            new_start,
            new_count,
            added,
            removed,
            patch,
        });
    };

    for line in raw_diff.lines() {
        if line.starts_with("@@ ") {
            if let Some(prev) = current_header.take() {
                flush(&mut hunks, &file_headers, prev, std::mem::take(&mut current_lines));
            }
            current_header = Some(line.to_owned());
        } else if current_header.is_some() {
            current_lines.push(line);
        } else {
            file_headers.push(line);
        }
    }
    if let Some(prev) = current_header.take() {
        flush(&mut hunks, &file_headers, prev, current_lines);
    }
    hunks
}

/// Convert unified `git diff -U3` output directly into [`gpui_glint::components::DiffLine`]
/// entries with original line numbers, avoiding reading full blobs for large text files.
pub fn unified_diff_lines(raw_diff: &str) -> Vec<gpui_glint::components::DiffLine> {
    use gpui_glint::components::{DiffLine, DiffLineKind};

    let mut lines = Vec::with_capacity(raw_diff.len() / 48);
    let mut old_line: Option<usize> = None;
    let mut new_line: Option<usize> = None;

    let make_line_text = |content: &str| -> gpui::SharedString {
        let mut s = String::with_capacity(content.len() + 1);
        s.push_str(content);
        s.push('\n');
        s.into()
    };

    for raw in raw_diff.lines() {
        if let Some(rest) = raw.strip_prefix("@@ ") {
            let mut parts = rest.split_whitespace();
            let (old_start, _) = parts.next().map(parse_range).unwrap_or((1, 0));
            let (new_start, _) = parts.next().map(parse_range).unwrap_or((1, 0));
            old_line = Some(old_start);
            new_line = Some(new_start);
            continue;
        }
        let (Some(old_no), Some(new_no)) = (old_line.as_mut(), new_line.as_mut()) else {
            continue;
        };
        if let Some(content) = raw.strip_prefix('+') {
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_number: None,
                new_number: Some(*new_no),
                text: make_line_text(content),
            });
            *new_no += 1;
        } else if let Some(content) = raw.strip_prefix('-') {
            lines.push(DiffLine {
                kind: DiffLineKind::Deleted,
                old_number: Some(*old_no),
                new_number: None,
                text: make_line_text(content),
            });
            *old_no += 1;
        } else if let Some(content) = raw.strip_prefix(' ') {
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(*old_no),
                new_number: Some(*new_no),
                text: make_line_text(content),
            });
            *old_no += 1;
            *new_no += 1;
        }
    }
    lines
}

/// Maps a file path to its canonical short language identifier.
pub fn language_for_path(path: &Path) -> &'static str {
    if gpui_glint::syntax::is_ignore_file(&path.to_string_lossy()) {
        return "ignore";
    }
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
    {
        "rs" => "rust",
        "js" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "py" => "python",
        "go" => "go",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_unified_diff_into_standalone_hunk_patches() {
        let diff = "\
diff --git a/src/demo.rs b/src/demo.rs
index 1111111..2222222 100644
--- a/src/demo.rs
+++ b/src/demo.rs
@@ -1,3 +1,4 @@
 fn a() {}
+fn b() {}
 fn c() {}
@@ -10,3 +11,2 @@
 fn x() {}
-fn y() {}
 fn z() {}
";
        let hunks = parse_unified_hunks(diff);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].added, 1);
        assert_eq!(hunks[0].removed, 0);
        assert_eq!(hunks[0].new_start, 1);
        assert!(hunks[0].patch.contains("--- a/src/demo.rs"));
        assert!(hunks[0].patch.contains("+fn b() {}"));
        assert!(!hunks[0].patch.contains("-fn y() {}"));

        assert_eq!(hunks[1].added, 0);
        assert_eq!(hunks[1].removed, 1);
        assert_eq!(hunks[1].old_start, 10);
        assert!(hunks[1].patch.contains("--- a/src/demo.rs"));
        assert!(hunks[1].patch.contains("-fn y() {}"));
        assert!(!hunks[1].patch.contains("+fn b() {}"));
    }

    #[test]
    fn converts_unified_diff_output_to_diff_lines_with_line_numbers() {
        use gpui_glint::components::DiffLineKind;

        let diff = "\
diff --git a/spec/apis.yaml b/spec/apis.yaml
index 1111111..2222222 100644
--- a/spec/apis.yaml
+++ b/spec/apis.yaml
@@ -53136,4 +53136,5 @@ components:
   nullable: true
   type: object
+  x-omitempty: true
   identity:
";
        let lines = unified_diff_lines(diff);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].kind, DiffLineKind::Context);
        assert_eq!(lines[0].old_number, Some(53136));
        assert_eq!(lines[0].new_number, Some(53136));
        assert_eq!(lines[2].kind, DiffLineKind::Added);
        assert_eq!(lines[2].old_number, None);
        assert_eq!(lines[2].new_number, Some(53138));
        assert_eq!(lines[2].text.as_ref(), "  x-omitempty: true\n");
    }
}
