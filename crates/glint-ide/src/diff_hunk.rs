//! Unified diff hunk parser & single-hunk patch builder for Stage Hunk / Revert Hunk.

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
        let mut patch = String::new();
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
}
