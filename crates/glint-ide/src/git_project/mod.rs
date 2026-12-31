//! Git I/O shared by the composer branch picker and GitGraph. Never force checkout.
mod branches;
mod file_diff;
mod history;
#[cfg(test)]
mod operation_tests;
mod stash;
#[cfg(test)]
mod tests;

pub use branches::{
    BranchSyncStatus, GitOperationKind, GitOperationState, LastCommitSummary, abort_git_operation,
    branch_sync_status, commit_and_push_staged, continue_git_operation, create_worktree,
    git_operation_state, last_commit_summary, remove_worktree, select_branch, select_worktree,
    stash_and_switch_branch, sync_branch, worktree_path,
};
#[cfg(test)]
pub use branches::switch;
pub use file_diff::{branch_file_diff, file_diff};
pub use history::{
    DEFAULT_HISTORY_LIMIT, details, file_history_window, graph_window,
};
#[cfg(test)]
pub use history::graph;
pub use stash::{
    GitStashEntry, GitStashFile, list_stashes, stash_apply, stash_drop, stash_file_diff,
    stash_files, stash_pop, stash_push,
};

use std::{
    path::{Path, PathBuf},
    process::Output,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: String,
    pub branch: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub locked: Option<String>,
    pub prunable: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BranchSelection {
    Switched,
    Worktree(PathBuf),
    NeedsStash { branch: String, detail: String },
}

#[derive(Debug, PartialEq, Eq)]
pub enum StashSwitchOutcome {
    SwitchedAndApplied,
    SwitchedNoStash,
    SwitchedWithConflict(String),
}

fn git_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    if crate::ssh_project::is_remote(root) {
        let mut remote = crate::ssh_project::Remote::from_path(root)?;
        remote.directory = path.into();
        Ok(remote.uri())
    } else {
        let path = PathBuf::from(path);
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        Ok(gpui_glint::paths::normalize_path_buf(path))
    }
}

fn parse_worktrees(root: &Path, bytes: &[u8]) -> Result<Vec<Worktree>, String> {
    let mut worktrees = Vec::new();
    let mut current: Option<Worktree> = None;
    for field in bytes.split(|byte| *byte == 0) {
        let field = std::str::from_utf8(field).map_err(|_| "Git worktree 信息包含无效 UTF-8")?;
        if field.is_empty() {
            if let Some(tree) = current.take() {
                worktrees.push(tree);
            }
            continue;
        }
        let (key, value) = field.split_once(' ').unwrap_or((field, ""));
        if key == "worktree" {
            if let Some(tree) = current.take() {
                worktrees.push(tree);
            }
            current = Some(Worktree {
                path: git_path(root, value)?,
                ..Default::default()
            });
        } else if let Some(tree) = &mut current {
            match key {
                "HEAD" => tree.head = value.into(),
                "branch" => tree.branch = Some(value.into()),
                "detached" => tree.detached = true,
                "bare" => tree.bare = true,
                "locked" => tree.locked = Some(value.into()),
                "prunable" => tree.prunable = Some(value.into()),
                _ => {}
            }
        }
    }
    if let Some(tree) = current {
        worktrees.push(tree);
    }
    Ok(worktrees)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub current: String,
    pub branches: Vec<String>,
    pub worktree: PathBuf,
    pub common_dir: PathBuf,
    pub worktrees: Vec<Worktree>,
}

async fn run(root: &Path, args: &[&str]) -> Result<Output, String> {
    let mut command = if crate::ssh_project::is_remote(root) {
        let remote = crate::ssh_project::Remote::from_path(root)?;
        let argv = args
            .iter()
            .map(|s| crate::ssh_project::quote(s))
            .collect::<Vec<_>>()
            .join(" ");
        remote.command(&format!(
            "cd -- {} && GIT_TERMINAL_PROMPT=0 GIT_EDITOR=true git {argv}",
            crate::ssh_project::quote(&remote.directory)
        ))
    } else {
        let mut command = crate::child_process::async_command("git");
        command.current_dir(root).args(args);
        command
    };
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .kill_on_drop(true);
    tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Git 操作超时".to_owned())?
        .map_err(|e| format!("无法运行 Git：{e}"))
}

fn text(output: Output) -> Result<String, String> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if error.is_empty() {
            format!("Git 操作失败：{}", output.status)
        } else {
            error
        })
    }
}

/// One inline git blame entry for a source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameNote {
    pub text: String,
    /// Full 40-char commit SHA, or `None` for uncommitted working-tree changes.
    pub commit: Option<String>,
}

/// One hover note per line of `path` (author, age, commit summary, and commit hash) from `git blame`.
pub async fn blame(root: &Path, path: &str) -> Result<Vec<BlameNote>, String> {
    let source = text(run(root, &["blame", "--porcelain", "--", path]).await?)?;
    Ok(parse_blame(&source, now_seconds()))
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn relative_age(seconds: i64) -> String {
    let (unit, size) = match seconds.max(0) {
        s if s < 3600 => ("分钟", 60),
        s if s < 86_400 => ("小时", 3600),
        s if s < 86_400 * 30 => ("天", 86_400),
        s if s < 86_400 * 365 => ("个月", 86_400 * 30),
        _ => ("年", 86_400 * 365),
    };
    let count = seconds.max(0) / size;
    if unit == "分钟" && count == 0 {
        "刚刚".to_owned()
    } else {
        format!("{count} {unit}前")
    }
}

fn parse_blame(source: &str, now: i64) -> Vec<BlameNote> {
    use std::collections::HashMap;
    let mut notes = HashMap::<String, BlameNote>::new();
    let mut lines = vec![];
    let mut current = String::new();
    let (mut author, mut time, mut summary) = (String::new(), 0i64, String::new());
    for line in source.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let _ = content;
            if !notes.contains_key(&current) {
                let note = if current.bytes().all(|b| b == b'0') {
                    BlameNote {
                        text: "未提交的更改".to_owned(),
                        commit: None,
                    }
                } else {
                    BlameNote {
                        text: format!("{author} · {} · {summary}", relative_age(now - time)),
                        commit: Some(current.clone()),
                    }
                };
                notes.insert(current.clone(), note);
            }
            lines.push(notes[&current].clone());
        } else if let Some(value) = line.strip_prefix("author ") {
            author = value.to_owned();
        } else if let Some(value) = line.strip_prefix("author-time ") {
            time = value.parse().unwrap_or(0);
        } else if let Some(value) = line.strip_prefix("summary ") {
            summary = value.to_owned();
        } else if let Some(sha) = line.split(' ').next()
            && sha.len() >= 40
            && sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            current = sha.to_owned();
        }
    }
    lines
}

#[cfg(test)]
pub async fn current_head(root: &Path) -> Result<Option<String>, String> {
    let symbolic = run(root, &["symbolic-ref", "--quiet", "HEAD"]).await?;
    match symbolic.status.code() {
        Some(0) => {
            let reference = text(symbolic)?;
            Ok(reference.strip_prefix("refs/heads/").map(str::to_owned))
        }
        Some(1) => detached_head(root).await.map(Some),
        Some(128) => Ok(None),
        _ => text(symbolic).map(Some),
    }
}

async fn detached_head(root: &Path) -> Result<String, String> {
    let commit = text(run(root, &["rev-parse", "--short", "HEAD"]).await?)?;
    Ok(format!("分离 HEAD · {commit}"))
}

pub async fn repository(root: &Path) -> Result<Option<Repository>, String> {
    let probe = run(root, &["rev-parse", "--is-inside-work-tree"]).await?;
    if !probe.status.success() || String::from_utf8_lossy(&probe.stdout).trim() != "true" {
        return Ok(None);
    }
    let (symbolic, branches, top, common, output) = tokio::try_join!(
        run(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]),
        run(
            root,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname:strip=2)",
                "refs/heads/"
            ]
        ),
        run(root, &["rev-parse", "--show-toplevel"]),
        run(
            root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"]
        ),
        run(root, &["worktree", "list", "--porcelain", "-z"]),
    )?;
    let current = if symbolic.status.success() {
        text(symbolic)?
    } else {
        detached_head(root).await?
    };
    let branches = text(branches)?.lines().map(str::to_owned).collect();
    let worktree = git_path(root, &text(top)?)?;
    let common_dir = git_path(root, &text(common)?)?;
    if !output.status.success() {
        return Err(text(output).unwrap_err());
    }
    let worktrees = parse_worktrees(root, &output.stdout)?;
    Ok(Some(Repository {
        current,
        branches,
        worktree,
        common_dir,
        worktrees,
    }))
}

