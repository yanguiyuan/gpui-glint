//! Git diff collector & line mapper reusing `glint_platform::diff_hunk`.

use crate::model::ReviewTarget;
use glint_platform::diff_hunk::{self, DiffHunk};
use globset::{Glob, GlobSet, GlobSetBuilder};
use gpui_glint::components::{DiffLine, DiffLineKind};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_IGNORED_GLOBS: &[&str] = &[
    "**/Cargo.lock",
    "**/package-lock.json",
    "**/yarn.lock",
    "**/pnpm-lock.yaml",
    "**/go.sum",
    "vendor/**",
    "node_modules/**",
    "target/**",
];

#[derive(Clone, Debug)]
pub struct FileDiffContext {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub language: Option<String>,
    pub raw_unified_diff: String,
    pub hunks: Vec<DiffHunk>,
    pub diff_lines: Vec<DiffLine>,
    /// 1-indexed line numbers added/modified in the new file.
    pub added_new_lines: BTreeSet<usize>,
    /// Full content of the new file (when readable and reasonably sized).
    pub content: String,
}

impl FileDiffContext {
    pub fn from_raw_diff(
        root: &Path,
        rel_path: String,
        raw_diff: String,
        content: String,
    ) -> Self {
        let abs_path = root.join(&rel_path);
        let hunks = diff_hunk::parse_unified_hunks(&raw_diff);
        let diff_lines = diff_hunk::unified_diff_lines(&raw_diff);
        let added_new_lines = diff_lines
            .iter()
            .filter(|l| l.kind == DiffLineKind::Added)
            .filter_map(|l| l.new_number)
            .collect();
        let raw_lang = diff_hunk::language_for_path(Path::new(&rel_path));
        let language = (!raw_lang.is_empty()).then(|| raw_lang.to_owned());
        Self {
            rel_path,
            abs_path,
            language,
            raw_unified_diff: raw_diff,
            hunks,
            diff_lines,
            added_new_lines,
            content,
        }
    }
}

fn run_git(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo_root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("执行 git {} 失败: {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("git {} 执行失败", args.join(" "))
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_git_diff(repo_root: &Path, extra_args: &[&str]) -> Result<String, String> {
    let mut args = vec![
        "-c",
        "core.quotepath=false",
        "-c",
        "diff.noprefix=false",
        "-c",
        "diff.mnemonicPrefix=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "-U3",
        "--diff-filter=ACMR",
    ];
    args.extend_from_slice(extra_args);
    run_git(repo_root, &args)
}

/// Decodes a git path, unescaping C-quoted paths (`"..."` with octal UTF-8 escapes).
fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('\r');
    if !(trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"')) {
        return trimmed.to_owned();
    }
    let bytes = trimmed[1..trimmed.len() - 1].as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
            match bytes[i] {
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'a' => out.push(0x07),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0c),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'v' => out.push(0x0b),
                d @ b'0'..=b'7' => {
                    if i + 2 < bytes.len()
                        && matches!(bytes[i + 1], b'0'..=b'7')
                        && matches!(bytes[i + 2], b'0'..=b'7')
                    {
                        let val = ((d - b'0') << 6)
                            | ((bytes[i + 1] - b'0') << 3)
                            | (bytes[i + 2] - b'0');
                        out.push(val);
                        i += 2;
                    } else {
                        out.push(b'\\');
                        out.push(d);
                    }
                }
                other => {
                    out.push(b'\\');
                    out.push(other);
                }
            }
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn normalize_git_rel_path(path: String) -> String {
    path.replace('\\', "/")
}

fn parse_diff_git_dest(header_line: &str) -> Option<String> {
    let rest = header_line.strip_prefix("diff --git ")?;
    if rest.starts_with('"') {
        let mut i = 1;
        let bytes = rest.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                i += 1;
                break;
            }
            i += 1;
        }
        let b_part = rest.get(i..)?.strip_prefix(' ')?;
        let decoded = unquote_git_path(b_part);
        let stripped = decoded.strip_prefix("b/").unwrap_or(&decoded);
        return (!stripped.is_empty()).then(|| normalize_git_rel_path(stripped.to_owned()));
    }
    // Check identical `a/<p> b/<p>` first so paths containing " b/" stay unambiguous.
    if let Some(after_a) = rest.strip_prefix("a/")
        && after_a.len() >= 3
        && (after_a.len() - 3) % 2 == 0
    {
        let p_len = (after_a.len() - 3) / 2;
        if after_a.is_char_boundary(p_len)
            && after_a.is_char_boundary(p_len + 3)
            && &after_a[p_len..p_len + 3] == " b/"
            && &after_a[..p_len] == &after_a[p_len + 3..]
        {
            let p = &after_a[..p_len];
            return (!p.is_empty()).then(|| normalize_git_rel_path(p.to_owned()));
        }
    }
    let (_, b_path) = rest.rsplit_once(" b/")?;
    (!b_path.is_empty()).then(|| normalize_git_rel_path(b_path.to_owned()))
}

fn extract_chunk_rel_path(chunk: &str) -> Option<String> {
    let mut header_line: Option<&str> = None;
    let mut rename_or_copy_to: Option<String> = None;
    let mut plus_path: Option<String> = None;
    let mut deleted = false;

    for raw_line in chunk.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.starts_with("@@ ") {
            break;
        }
        if header_line.is_none() {
            header_line = Some(line);
        }
        if let Some(rest) = line
            .strip_prefix("rename to ")
            .or_else(|| line.strip_prefix("copy to "))
        {
            rename_or_copy_to = Some(normalize_git_rel_path(unquote_git_path(rest)));
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            if rest == "/dev/null" {
                deleted = true;
            } else {
                let raw_target = if rest.starts_with('"') {
                    rest
                } else {
                    rest.strip_suffix('\t').unwrap_or(rest)
                };
                let decoded = unquote_git_path(raw_target);
                let stripped = decoded.strip_prefix("b/").unwrap_or(&decoded);
                if !stripped.is_empty() {
                    plus_path = Some(normalize_git_rel_path(stripped.to_owned()));
                }
            }
        }
    }

    if let Some(path) = rename_or_copy_to {
        return Some(path);
    }
    if deleted {
        return None;
    }
    plus_path.or_else(|| header_line.and_then(parse_diff_git_dest))
}

/// Splits a multi-file unified `git diff` stream into per-file chunks keyed by normalized new path.
pub(crate) fn parse_multi_file_diff(raw_output: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut chunk_start: Option<usize> = None;
    let mut offset = 0usize;

    for line in raw_output.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.starts_with("diff --git ") {
            if let Some(start) = chunk_start.replace(offset) {
                let chunk = &raw_output[start..offset];
                if let Some(rel_path) = extract_chunk_rel_path(chunk) {
                    map.insert(rel_path, chunk.to_owned());
                }
            }
        }
        offset += line.len();
    }
    if let Some(start) = chunk_start {
        let chunk = &raw_output[start..];
        if let Some(rel_path) = extract_chunk_rel_path(chunk) {
            map.insert(rel_path, chunk.to_owned());
        }
    }
    map
}

fn build_globset(patterns: &[String]) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for p in DEFAULT_IGNORED_GLOBS {
        if let Ok(g) = Glob::new(p) {
            builder.add(g);
        }
    }
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            builder.add(g);
        }
    }
    builder.build().unwrap_or_else(|_| GlobSet::empty())
}

/// Collects changed files and unified diffs for `target`, skipping ignored paths.
pub fn collect_diffs(
    repo_root: &Path,
    target: &ReviewTarget,
    extra_ignore_globs: &[String],
) -> Result<Vec<FileDiffContext>, String> {
    let ignore = build_globset(extra_ignore_globs);
    let mut entries: BTreeMap<String, Option<String>> = BTreeMap::new();

    match target {
        ReviewTarget::WorkingTree => {
            if let Ok(out) = run_git_diff(repo_root, &["HEAD"]) {
                for (path, diff) in parse_multi_file_diff(&out) {
                    entries.insert(path, Some(diff));
                }
            } else {
                // Unborn HEAD (no commits yet): combine staged and unstaged diffs.
                let staged = run_git_diff(repo_root, &["--cached"]).unwrap_or_default();
                let unstaged = run_git_diff(repo_root, &[]).unwrap_or_default();
                for (path, diff) in parse_multi_file_diff(&staged) {
                    entries.insert(path, Some(diff));
                }
                for (path, diff) in parse_multi_file_diff(&unstaged) {
                    match entries.get_mut(&path) {
                        // Newly staged file also modified in working tree: synthesize full diff.
                        Some(slot) => *slot = None,
                        None => {
                            entries.insert(path, Some(diff));
                        }
                    }
                }
            }
            if let Ok(out) = run_git(
                repo_root,
                &[
                    "-c",
                    "core.quotepath=false",
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                ],
            ) {
                for line in out
                    .lines()
                    .map(|l| l.trim_end_matches('\r'))
                    .filter(|l| !l.trim().is_empty())
                {
                    let rel_path = normalize_git_rel_path(unquote_git_path(line));
                    entries.entry(rel_path).or_insert(None);
                }
            }
        }
        ReviewTarget::Staged => {
            let out = run_git_diff(repo_root, &["--cached"])?;
            for (path, diff) in parse_multi_file_diff(&out) {
                entries.insert(path, Some(diff));
            }
        }
        ReviewTarget::BranchDiff { base } => {
            let range = format!("{base}...HEAD");
            let out = run_git_diff(repo_root, &[&range])?;
            for (path, diff) in parse_multi_file_diff(&out) {
                entries.insert(path, Some(diff));
            }
        }
    }

    let mut result = Vec::new();
    for (rel_path, diff_opt) in entries {
        if ignore.is_match(&rel_path) {
            continue;
        }
        let abs_path = repo_root.join(&rel_path);
        let Ok(meta) = std::fs::metadata(&abs_path) else {
            continue;
        };
        // Skip very large files (> 1 MB) or directories.
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&abs_path) else {
            continue;
        };

        let raw_diff = match diff_opt {
            Some(d) => {
                if d.trim().is_empty() {
                    continue;
                }
                d
            }
            None => synthesize_added_file_diff(&rel_path, &content),
        };

        result.push(FileDiffContext::from_raw_diff(
            repo_root, rel_path, raw_diff, content,
        ));
    }

    Ok(result)
}

fn synthesize_added_file_diff(rel_path: &str, content: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let count = lines.len().max(1);
    let mut out = format!(
        "--- /dev/null\n+++ b/{rel_path}\n@@ -0,0 +1,{count} @@\n"
    );
    for line in lines {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_run(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git command");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn parses_multi_file_diff_with_renames_spaces_unicode_quotes_and_deletes() {
        let raw = "\
diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,3 @@
 fn a() {}
+fn b() {}
 fn c() {}
diff --git a/src/old.rs b/src/renamed.rs
similarity index 90%
rename from src/old.rs
rename to src/renamed.rs
index 3333333..4444444 100644
--- a/src/old.rs
+++ b/src/renamed.rs
@@ -1 +1,2 @@
 fn r() {}
+fn r2() {}
diff --git a/src/new file.rs b/src/new file.rs
new file mode 100644
index 0000000..5555555
--- /dev/null
+++ b/src/new file.rs\t
@@ -0,0 +1 @@
+pub fn spaced() {}
diff --git \"a/src/\\344\\270\\255\\346\\226\\207.rs\" \"b/src/\\344\\270\\255\\346\\226\\207.rs\"
new file mode 100644
index 0000000..6666666
--- /dev/null
+++ \"b/src/\\344\\270\\255\\346\\226\\207.rs\"
@@ -0,0 +1 @@
+pub fn cjk() {}
diff --git a/src/deleted.rs b/src/deleted.rs
deleted file mode 100644
index 7777777..0000000
--- a/src/deleted.rs
+++ /dev/null
@@ -1 +0,0 @@
-fn gone() {}
diff --git a/src/中文直接.rs b/src/中文直接.rs
new file mode 100644
index 0000000..8888888
--- /dev/null
+++ b/src/中文直接.rs
@@ -0,0 +1 @@
+pub fn utf8() {}
";
        let map = parse_multi_file_diff(raw);
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec![
                "src/a.rs",
                "src/new file.rs",
                "src/renamed.rs",
                "src/中文.rs",
                "src/中文直接.rs",
            ]
        );
        assert!(map["src/a.rs"].contains("+fn b() {}"));
        assert!(map["src/renamed.rs"].contains("+fn r2() {}"));
        assert!(map["src/new file.rs"].contains("+pub fn spaced() {}"));
        assert!(map["src/中文.rs"].contains("+pub fn cjk() {}"));
        assert!(map["src/中文直接.rs"].contains("+pub fn utf8() {}"));
        assert!(!map.contains_key("src/deleted.rs"));
    }

    #[test]
    fn collects_working_tree_staged_and_branch_diffs_in_batch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git_run(root, &["init", "-b", "main"]);
        git_run(root, &["config", "user.email", "test@example.com"]);
        git_run(root, &["config", "user.name", "Test"]);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/base.rs"), "fn base() {}\n").unwrap();
        std::fs::write(root.join("src/old_name.rs"), "fn moved() {}\n").unwrap();
        std::fs::write(root.join("src/skip.log"), "ignored\n").unwrap();
        git_run(root, &["add", "."]);
        git_run(root, &["commit", "-m", "initial"]);

        // Modify, stage, rename, add spaced + unicode untracked, and add ignored file.
        std::fs::write(root.join("src/base.rs"), "fn base() {}\nfn modified() {}\n").unwrap();
        std::fs::write(root.join("src/staged.rs"), "fn staged() {}\n").unwrap();
        git_run(root, &["add", "src/staged.rs"]);
        git_run(root, &["mv", "src/old_name.rs", "src/new_name.rs"]);
        std::fs::write(root.join("src/my file.rs"), "fn spaced() {}\n").unwrap();
        std::fs::write(root.join("src/中文.rs"), "fn cjk() {}\n").unwrap();
        std::fs::write(root.join("src/ignored.log"), "should skip\n").unwrap();

        let ignores = vec!["**/*.log".to_owned()];

        let wt = collect_diffs(root, &ReviewTarget::WorkingTree, &ignores).unwrap();
        let wt_paths: Vec<&str> = wt.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            wt_paths,
            vec![
                "src/base.rs",
                "src/my file.rs",
                "src/new_name.rs",
                "src/staged.rs",
                "src/中文.rs",
            ]
        );
        assert!(wt[0].added_new_lines.contains(&2));
        assert!(wt[1].added_new_lines.contains(&1));
        assert!(wt[3].added_new_lines.contains(&1));
        assert!(wt[4].added_new_lines.contains(&1));

        let staged = collect_diffs(root, &ReviewTarget::Staged, &ignores).unwrap();
        let staged_paths: Vec<&str> = staged.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(staged_paths, vec!["src/new_name.rs", "src/staged.rs"]);

        // Commit and verify BranchDiff against HEAD~1.
        git_run(root, &["add", "."]);
        git_run(root, &["commit", "-m", "second"]);
        let branch = collect_diffs(
            root,
            &ReviewTarget::BranchDiff {
                base: "HEAD~1".into(),
            },
            &ignores,
        )
        .unwrap();
        let branch_paths: Vec<&str> = branch.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            branch_paths,
            vec![
                "src/base.rs",
                "src/my file.rs",
                "src/new_name.rs",
                "src/staged.rs",
                "src/中文.rs",
            ]
        );
    }

    #[test]
    fn collects_working_tree_with_unborn_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git_run(root, &["init", "-b", "main"]);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/staged_only.rs"), "fn s() {}\n").unwrap();
        std::fs::write(root.join("src/staged_and_edited.rs"), "fn v1() {}\n").unwrap();
        git_run(root, &["add", "."]);
        std::fs::write(
            root.join("src/staged_and_edited.rs"),
            "fn v1() {}\nfn v2() {}\n",
        )
        .unwrap();
        std::fs::write(root.join("src/untracked.rs"), "fn u() {}\n").unwrap();

        let files = collect_diffs(root, &ReviewTarget::WorkingTree, &[]).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "src/staged_and_edited.rs",
                "src/staged_only.rs",
                "src/untracked.rs",
            ]
        );
        // Synthesized full diff covers both lines 1 and 2.
        assert!(files[0].added_new_lines.contains(&1));
        assert!(files[0].added_new_lines.contains(&2));
    }
}
