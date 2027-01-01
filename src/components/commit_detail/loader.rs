//! Pluggable loader trait, unified diff parser, and default local `git` CLI
//! implementation for [`super::CommitDetailPanel`].

use crate::components::git_history::{GitHistoryLoader, LocalGitHistoryLoader};
use crate::components::{DiffLine, DiffLineKind, GitCommitDetails};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Output;

/// Boxed `Send` future returned by [`CommitDetailLoader`].
pub type CommitDetailFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;

/// Diff payload for a single file inside a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitFileDiff {
    Lines(Vec<DiffLine>),
    Binary,
    Notice(String),
}

/// Pluggable async data source for [`super::CommitDetailPanel`].
pub trait CommitDetailLoader: Send + Sync + 'static {
    fn load_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> CommitDetailFuture<GitCommitDetails>;

    fn load_file_diff(
        &self,
        root: PathBuf,
        commit_id: String,
        path: String,
    ) -> CommitDetailFuture<CommitFileDiff>;
}

/// Default [`CommitDetailLoader`] backed by local `git` subprocesses.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalCommitDetailLoader;

impl CommitDetailLoader for LocalCommitDetailLoader {
    fn load_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> CommitDetailFuture<GitCommitDetails> {
        let history = LocalGitHistoryLoader;
        Box::pin(async move {
            let resolved = if commit_id.eq_ignore_ascii_case("HEAD") {
                resolve_commit_hash(&root, &commit_id)?
            } else {
                commit_id
            };
            history.load_commit_details(root, resolved).await
        })
    }

    fn load_file_diff(
        &self,
        root: PathBuf,
        commit_id: String,
        path: String,
    ) -> CommitDetailFuture<CommitFileDiff> {
        Box::pin(async move { load_commit_file_diff_sync(&root, &commit_id, &path) })
    }
}

fn run_git(root: &Path, args: &[&str]) -> Result<Output, String> {
    crate::process::background_command("git")
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .map_err(|err| format!("无法执行 git：{err}"))
}

fn resolve_commit_hash(root: &Path, rev: &str) -> Result<String, String> {
    let out = run_git(root, &["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("无法解析提交：{rev}")
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn load_commit_file_diff_sync(
    root: &Path,
    commit_id: &str,
    path: &str,
) -> Result<CommitFileDiff, String> {
    let parents_out = run_git(root, &["show", "-s", "--format=%P", commit_id, "--"])?;
    if !parents_out.status.success() {
        let stderr = String::from_utf8_lossy(&parents_out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "读取提交父节点失败".to_owned()
        } else {
            stderr
        });
    }
    let parents_raw = String::from_utf8_lossy(&parents_out.stdout);
    let first_parent = parents_raw.split_whitespace().next();

    let diff_out = if let Some(parent) = first_parent {
        run_git(
            root,
            &[
                "diff",
                "-U3",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                parent,
                commit_id,
                "--",
                path,
            ],
        )?
    } else {
        run_git(
            root,
            &[
                "diff-tree",
                "--root",
                "-p",
                "-U3",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                commit_id,
                "--",
                path,
            ],
        )?
    };
    if !diff_out.status.success() {
        let stderr = String::from_utf8_lossy(&diff_out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "读取文件差异失败".to_owned()
        } else {
            stderr
        });
    }
    let text = String::from_utf8_lossy(&diff_out.stdout);
    if text.lines().any(|line| {
        line.starts_with("Binary files ") && line.ends_with(" differ")
            || line == "GIT binary patch"
    }) {
        return Ok(CommitFileDiff::Binary);
    }
    let lines = parse_unified_diff_lines(&text);
    if lines.is_empty() {
        return Ok(CommitFileDiff::Notice("该文件在此提交中没有文本行差异".into()));
    }
    Ok(CommitFileDiff::Lines(lines))
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old_part, rest) = rest.split_once(" +")?;
    let (new_part, _) = rest.split_once(" @@")?;
    let old_start = old_part
        .split_once(',')
        .map_or(old_part, |(s, _)| s)
        .parse::<usize>()
        .ok()?;
    let new_start = new_part
        .split_once(',')
        .map_or(new_part, |(s, _)| s)
        .parse::<usize>()
        .ok()?;
    Some((old_start, new_start))
}

/// Parses standard unified diff output (e.g. `git diff -U3`) into [`DiffLine`] rows.
pub fn parse_unified_diff_lines(patch: &str) -> Vec<DiffLine> {
    let mut lines = Vec::new();
    let mut in_hunk = false;
    let mut old_line = 0usize;
    let mut new_line = 0usize;

    for raw in patch.lines() {
        if raw.starts_with("@@ ") {
            if let Some((o, n)) = parse_hunk_header(raw) {
                old_line = o;
                new_line = n;
                in_hunk = true;
            }
            continue;
        }
        if raw.starts_with("diff --git ")
            || raw.starts_with("index ")
            || raw.starts_with("--- ")
            || raw.starts_with("+++ ")
            || raw.starts_with("new file mode ")
            || raw.starts_with("deleted file mode ")
            || raw.starts_with("old mode ")
            || raw.starts_with("new mode ")
            || raw.starts_with("similarity index ")
            || raw.starts_with("rename from ")
            || raw.starts_with("rename to ")
        {
            if !raw.starts_with("diff --git ") && in_hunk {
                // Header lines inside a file shouldn't occur after @@ unless a new file started.
            } else {
                in_hunk = false;
                continue;
            }
        }
        if !in_hunk || raw.starts_with("\\ No newline") {
            continue;
        }
        let text = raw.get(1..).unwrap_or("").trim_end_matches('\r');
        match raw.as_bytes().first().copied() {
            Some(b'+') => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Added,
                    old_number: None,
                    new_number: Some(new_line),
                    text: text.to_owned().into(),
                });
                new_line += 1;
            }
            Some(b'-') => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Deleted,
                    old_number: Some(old_line),
                    new_number: None,
                    text: text.to_owned().into(),
                });
                old_line += 1;
            }
            Some(b' ') | None => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Context,
                    old_number: Some(old_line),
                    new_number: Some(new_line),
                    text: text.to_owned().into(),
                });
                old_line += 1;
                new_line += 1;
            }
            _ => {}
        }
    }
    lines
}
