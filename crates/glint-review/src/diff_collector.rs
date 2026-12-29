//! Git diff collector & line mapper reusing `glint_ide::diff_hunk`.

use crate::model::ReviewTarget;
use glint_ide::diff_hunk::{self, DiffHunk};
use globset::{Glob, GlobSet, GlobSetBuilder};
use gpui_glint::components::{DiffLine, DiffLineKind};
use std::collections::BTreeSet;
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
        let raw_lang = glint_ide::change::language(Path::new(&rel_path));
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
    let mut files: BTreeSet<String> = BTreeSet::new();

    match target {
        ReviewTarget::WorkingTree => {
            if let Ok(out) = run_git(repo_root, &["diff", "--name-only", "--diff-filter=ACMR"]) {
                for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    files.insert(line.replace('\\', "/"));
                }
            }
            if let Ok(out) = run_git(
                repo_root,
                &["diff", "--cached", "--name-only", "--diff-filter=ACMR"],
            ) {
                for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    files.insert(line.replace('\\', "/"));
                }
            }
            if let Ok(out) =
                run_git(repo_root, &["ls-files", "--others", "--exclude-standard"])
            {
                for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    files.insert(line.replace('\\', "/"));
                }
            }
        }
        ReviewTarget::Staged => {
            let out = run_git(
                repo_root,
                &["diff", "--cached", "--name-only", "--diff-filter=ACMR"],
            )?;
            for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                files.insert(line.replace('\\', "/"));
            }
        }
        ReviewTarget::BranchDiff { base } => {
            let range = format!("{base}...HEAD");
            let out = run_git(
                repo_root,
                &["diff", "--name-only", "--diff-filter=ACMR", &range],
            )?;
            for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                files.insert(line.replace('\\', "/"));
            }
        }
    }

    let mut result = Vec::new();
    for rel_path in files {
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

        let raw_diff = match target {
            ReviewTarget::WorkingTree => {
                let d = run_git(repo_root, &["diff", "HEAD", "-U3", "--", &rel_path])
                    .or_else(|_| run_git(repo_root, &["diff", "-U3", "--", &rel_path]))
                    .unwrap_or_default();
                if d.trim().is_empty() {
                    synthesize_added_file_diff(&rel_path, &content)
                } else {
                    d
                }
            }
            ReviewTarget::Staged => {
                run_git(repo_root, &["diff", "--cached", "-U3", "--", &rel_path])
                    .unwrap_or_default()
            }
            ReviewTarget::BranchDiff { base } => {
                let range = format!("{base}...HEAD");
                run_git(repo_root, &["diff", "-U3", &range, "--", &rel_path]).unwrap_or_default()
            }
        };

        if raw_diff.trim().is_empty() {
            continue;
        }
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
