//! Pluggable Git Changes service trait and default local `git` CLI backend.

use super::types::{
    GitChangeEntry, GitChangesFuture, GitChangesSnapshot, GitCommitSummary, GitLastCommit,
    GitOpKind, GitOpState, GitStageTarget, GitStashAction, GitStashFileItem, GitStashItem,
    GitSyncStatus,
};
use crate::components::ChangeStatus;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Output;

/// Pluggable backend for [`super::GitChangesPanel`].
///
/// The default [`LocalGitChangesService`] runs local `git` CLI commands. Hosts
/// with custom transports (e.g. SSH remotes or shared cross-sidebar commit
/// coordinators) can supply their own implementation.
pub trait GitChangesService: Send + Sync + 'static {
    fn load_changes(&self, root: PathBuf) -> GitChangesFuture<GitChangesSnapshot>;

    fn stage(
        &self,
        root: PathBuf,
        target: GitStageTarget,
        staged: bool,
    ) -> GitChangesFuture<GitChangesSnapshot>;

    fn discard(&self, root: PathBuf, paths: Vec<String>) -> GitChangesFuture<GitChangesSnapshot>;

    fn load_summary(&self, root: PathBuf) -> GitChangesFuture<GitCommitSummary>;

    fn commit(
        &self,
        root: PathBuf,
        message: String,
        amend: bool,
        push: bool,
    ) -> GitChangesFuture<String>;

    fn sync_branch(&self, root: PathBuf) -> GitChangesFuture<String>;

    fn undo_last_commit(&self, root: PathBuf) -> GitChangesFuture<String>;

    fn continue_operation(
        &self,
        root: PathBuf,
        message: Option<String>,
    ) -> GitChangesFuture<String>;

    fn abort_operation(&self, root: PathBuf) -> GitChangesFuture<String>;

    fn list_stashes(&self, root: PathBuf) -> GitChangesFuture<Vec<GitStashItem>>;

    fn stash_files(
        &self,
        root: PathBuf,
        reference: String,
    ) -> GitChangesFuture<Vec<GitStashFileItem>>;

    fn run_stash(&self, root: PathBuf, action: GitStashAction) -> GitChangesFuture<String>;
}

/// Default [`GitChangesService`] backed by local `git` subprocesses.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalGitChangesService;

impl GitChangesService for LocalGitChangesService {
    fn load_changes(&self, root: PathBuf) -> GitChangesFuture<GitChangesSnapshot> {
        Box::pin(async move { load_changes_sync(&root) })
    }

    fn stage(
        &self,
        root: PathBuf,
        target: GitStageTarget,
        staged: bool,
    ) -> GitChangesFuture<GitChangesSnapshot> {
        Box::pin(async move { stage_sync(&root, target, staged) })
    }

    fn discard(&self, root: PathBuf, paths: Vec<String>) -> GitChangesFuture<GitChangesSnapshot> {
        Box::pin(async move { discard_sync(&root, &paths) })
    }

    fn load_summary(&self, root: PathBuf) -> GitChangesFuture<GitCommitSummary> {
        Box::pin(async move { load_summary_sync(&root) })
    }

    fn commit(
        &self,
        root: PathBuf,
        message: String,
        amend: bool,
        push: bool,
    ) -> GitChangesFuture<String> {
        Box::pin(async move { commit_sync(&root, &message, amend, push) })
    }

    fn sync_branch(&self, root: PathBuf) -> GitChangesFuture<String> {
        Box::pin(async move { sync_branch_sync(&root) })
    }

    fn undo_last_commit(&self, root: PathBuf) -> GitChangesFuture<String> {
        Box::pin(async move { undo_last_commit_sync(&root) })
    }

    fn continue_operation(
        &self,
        root: PathBuf,
        message: Option<String>,
    ) -> GitChangesFuture<String> {
        Box::pin(async move { continue_operation_sync(&root, message.as_deref()) })
    }

    fn abort_operation(&self, root: PathBuf) -> GitChangesFuture<String> {
        Box::pin(async move { abort_operation_sync(&root) })
    }

    fn list_stashes(&self, root: PathBuf) -> GitChangesFuture<Vec<GitStashItem>> {
        Box::pin(async move { list_stashes_sync(&root) })
    }

    fn stash_files(
        &self,
        root: PathBuf,
        reference: String,
    ) -> GitChangesFuture<Vec<GitStashFileItem>> {
        Box::pin(async move { stash_files_sync(&root, &reference) })
    }

    fn run_stash(&self, root: PathBuf, action: GitStashAction) -> GitChangesFuture<String> {
        Box::pin(async move { run_stash_sync(&root, action) })
    }
}

fn run_git(root: &Path, args: &[&str]) -> Result<Output, String> {
    crate::process::background_command("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|err| format!("无法执行 git：{err}"))
}

fn output_text(output: Output) -> Result<String, String> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let msg = if !stderr.is_empty() { stderr } else { stdout };
        return Err(if msg.is_empty() {
            "git 命令执行失败".to_owned()
        } else {
            msg
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn parse_numstat_map(output: &Output) -> HashMap<String, (Option<usize>, Option<usize>, bool)> {
    let mut map = HashMap::new();
    if !output.status.success() {
        return map;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for record in text.split('\0').filter(|s| !s.is_empty()) {
        let mut fields = record.splitn(3, '\t');
        let Some(add_raw) = fields.next() else {
            continue;
        };
        let Some(del_raw) = fields.next() else {
            continue;
        };
        let Some(path) = fields.next() else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let binary = add_raw == "-" && del_raw == "-";
        let additions = (!binary).then(|| add_raw.parse().ok()).flatten();
        let deletions = (!binary).then(|| del_raw.parse().ok()).flatten();
        map.insert(path.replace('\\', "/"), (additions, deletions, binary));
    }
    map
}

fn status_from_code(code: u8) -> ChangeStatus {
    match code {
        b'A' => ChangeStatus::Added,
        b'D' => ChangeStatus::Deleted,
        b'R' | b'C' => ChangeStatus::Renamed,
        b'U' => ChangeStatus::Conflict,
        _ => ChangeStatus::Modified,
    }
}

fn has_head_commit(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
        .is_ok_and(|out| out.status.success())
}

fn load_changes_sync(root: &Path) -> Result<GitChangesSnapshot, String> {
    let status_out = run_git(
        root,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    if !status_out.status.success() {
        return Err(output_text(status_out).unwrap_err());
    }
    let staged_stats = run_git(
        root,
        &[
            "--no-optional-locks",
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--numstat",
            "-z",
        ],
    )
    .ok()
    .map(|o| parse_numstat_map(&o))
    .unwrap_or_default();
    let unstaged_stats = run_git(
        root,
        &[
            "--no-optional-locks",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--numstat",
            "-z",
        ],
    )
    .ok()
    .map(|o| parse_numstat_map(&o))
    .unwrap_or_default();

    let mut entries = Vec::new();
    let mut has_conflicts = false;
    let mut fields = status_out.stdout.split(|b| *b == 0);
    while let Some(record) = fields.next() {
        if record.len() < 4 || record[2] != b' ' {
            continue;
        }
        let x = record[0];
        let y = record[1];
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let _old = fields.next();
        }
        let Ok(raw_path) = std::str::from_utf8(&record[3..]) else {
            continue;
        };
        let path = raw_path.replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        if (x, y) == (b'?', b'?') {
            entries.push(GitChangeEntry {
                path,
                status: ChangeStatus::Untracked,
                staged: false,
                additions: None,
                deletions: None,
                binary: false,
            });
            continue;
        }
        if (x, y) == (b'!', b'!') {
            continue;
        }
        let is_conflict = matches!(x, b'U') || matches!(y, b'U') || (x, y) == (b'A', b'A') || (x, y) == (b'D', b'D');
        if is_conflict {
            has_conflicts = true;
            let (additions, deletions, binary) =
                unstaged_stats.get(&path).copied().unwrap_or((None, None, false));
            entries.push(GitChangeEntry {
                path,
                status: ChangeStatus::Conflict,
                staged: false,
                additions,
                deletions,
                binary,
            });
            continue;
        }
        if x != b' ' {
            let (additions, deletions, binary) =
                staged_stats.get(&path).copied().unwrap_or((None, None, false));
            entries.push(GitChangeEntry {
                path: path.clone(),
                status: status_from_code(x),
                staged: true,
                additions,
                deletions,
                binary,
            });
        }
        if y != b' ' {
            let (additions, deletions, binary) =
                unstaged_stats.get(&path).copied().unwrap_or((None, None, false));
            entries.push(GitChangeEntry {
                path,
                status: status_from_code(y),
                staged: false,
                additions,
                deletions,
                binary,
            });
        }
    }

    Ok(GitChangesSnapshot {
        entries,
        has_conflicts,
    })
}

fn unstage_paths(root: &Path, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    if has_head_commit(root) {
        let mut args = vec!["reset", "HEAD", "--"];
        for p in paths {
            args.push(p.as_str());
        }
        let out = run_git(root, &args)?;
        if !out.status.success() {
            return Err(output_text(out).unwrap_err());
        }
    } else {
        let mut args = vec!["rm", "--cached", "-f", "--"];
        for p in paths {
            args.push(p.as_str());
        }
        let out = run_git(root, &args)?;
        if !out.status.success() {
            return Err(output_text(out).unwrap_err());
        }
    }
    Ok(())
}

fn stage_sync(
    root: &Path,
    target: GitStageTarget,
    staged: bool,
) -> Result<GitChangesSnapshot, String> {
    match target {
        GitStageTarget::Group { layer } => {
            if staged {
                let out = run_git(root, &["add", "-A"])?;
                if !out.status.success() {
                    return Err(output_text(out).unwrap_err());
                }
            } else {
                let snap = load_changes_sync(root)?;
                let paths: Vec<String> = snap
                    .entries
                    .into_iter()
                    .filter(|e| e.staged == layer)
                    .map(|e| e.path)
                    .collect();
                unstage_paths(root, &paths)?;
            }
        }
        GitStageTarget::Directory { path, layer } => {
            let snap = load_changes_sync(root)?;
            let prefix = format!("{}/", path.trim_end_matches('/'));
            let paths: Vec<String> = snap
                .entries
                .into_iter()
                .filter(|e| e.staged == layer && (e.path == path || e.path.starts_with(&prefix)))
                .map(|e| e.path)
                .collect();
            if staged {
                if !paths.is_empty() {
                    let mut args = vec!["add", "--"];
                    for p in &paths {
                        args.push(p.as_str());
                    }
                    let out = run_git(root, &args)?;
                    if !out.status.success() {
                        return Err(output_text(out).unwrap_err());
                    }
                }
            } else {
                unstage_paths(root, &paths)?;
            }
        }
        GitStageTarget::Files(paths) => {
            if paths.is_empty() {
                return load_changes_sync(root);
            }
            if staged {
                let mut args = vec!["add", "--"];
                for p in &paths {
                    args.push(p.as_str());
                }
                let out = run_git(root, &args)?;
                if !out.status.success() {
                    return Err(output_text(out).unwrap_err());
                }
            } else {
                unstage_paths(root, &paths)?;
            }
        }
    }
    load_changes_sync(root)
}

fn discard_sync(root: &Path, paths: &[String]) -> Result<GitChangesSnapshot, String> {
    if paths.is_empty() {
        return load_changes_sync(root);
    }
    let others_out = run_git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let untracked: HashSet<String> = if others_out.status.success() {
        String::from_utf8_lossy(&others_out.stdout)
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(|s| s.replace('\\', "/"))
            .collect()
    } else {
        HashSet::new()
    };

    let mut tracked_paths = Vec::new();
    let mut untracked_paths = Vec::new();
    for p in paths {
        let norm = p.replace('\\', "/");
        if untracked.contains(&norm) {
            untracked_paths.push(norm);
        } else {
            tracked_paths.push(norm);
        }
    }
    if !tracked_paths.is_empty() {
        let mut args = vec!["checkout", "--"];
        for p in &tracked_paths {
            args.push(p.as_str());
        }
        let out = run_git(root, &args)?;
        if !out.status.success() {
            return Err(output_text(out).unwrap_err());
        }
    }
    if !untracked_paths.is_empty() {
        let mut args = vec!["clean", "-fd", "--"];
        for p in &untracked_paths {
            args.push(p.as_str());
        }
        let out = run_git(root, &args)?;
        if !out.status.success() {
            return Err(output_text(out).unwrap_err());
        }
    }
    load_changes_sync(root)
}

fn detect_operation(root: &Path) -> Option<GitOpState> {
    let git_dir_out = run_git(root, &["rev-parse", "--git-dir"]).ok()?;
    if !git_dir_out.status.success() {
        return None;
    }
    let raw_dir = String::from_utf8_lossy(&git_dir_out.stdout).trim().to_owned();
    let git_dir = {
        let p = PathBuf::from(&raw_dir);
        if p.is_absolute() { p } else { root.join(p) }
    };
    let kind = if git_dir.join("MERGE_HEAD").exists() {
        GitOpKind::Merge
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        GitOpKind::Rebase
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        GitOpKind::CherryPick
    } else if git_dir.join("REVERT_HEAD").exists() {
        GitOpKind::Revert
    } else {
        return None;
    };
    let conflicts = run_git(root, &["diff", "--name-only", "--diff-filter=U"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        })
        .unwrap_or(0);
    Some(GitOpState {
        kind,
        unresolved_conflicts: conflicts,
    })
}

fn upstream_branch(root: &Path) -> Option<String> {
    let out = run_git(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn load_summary_sync(root: &Path) -> Result<GitCommitSummary, String> {
    let last_commit = run_git(
        root,
        &["log", "-1", "--date=short", "--format=%H%x00%s%x00%ad%x00%B"],
    )
    .ok()
    .filter(|o| o.status.success())
    .and_then(|o| {
        let text = String::from_utf8_lossy(&o.stdout);
        let fields: Vec<&str> = text.splitn(4, '\0').collect();
        if fields.len() != 4 || fields[0].trim().is_empty() {
            return None;
        }
        let can_undo_to_staged = run_git(root, &["rev-parse", "--verify", "HEAD~1"])
            .is_ok_and(|res| res.status.success());
        Some(GitLastCommit {
            id: fields[0].trim().to_owned(),
            summary: fields[1].trim().to_owned(),
            date: fields[2].trim().to_owned(),
            message: fields[3].trim().to_owned(),
            can_undo_to_staged,
        })
    });

    let upstream = upstream_branch(root);
    let branch_sync = if let Some(ref up) = upstream {
        let range = format!("{up}...HEAD");
        let counts = run_git(root, &["rev-list", "--left-right", "--count", &range])
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                let text = String::from_utf8_lossy(&o.stdout);
                let parts: Vec<&str> = text.split_whitespace().collect();
                let behind = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
                let ahead = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
                (behind, ahead)
            })
            .unwrap_or((0, 0));
        Some(GitSyncStatus {
            upstream: Some(up.clone()),
            behind: counts.0,
            ahead: counts.1,
        })
    } else {
        Some(GitSyncStatus {
            upstream: None,
            ahead: 0,
            behind: 0,
        })
    };

    let operation = detect_operation(root);
    Ok(GitCommitSummary {
        last_commit,
        branch_sync,
        operation,
    })
}

fn commit_sync(root: &Path, message: &str, amend: bool, push: bool) -> Result<String, String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err("请输入提交信息".to_owned());
    }
    let mut args = vec!["commit", "-m", trimmed];
    if amend {
        args.push("--amend");
    }
    let out = run_git(root, &args)?;
    if !out.status.success() {
        return Err(format!("提交失败：{}", output_text(out).unwrap_err()));
    }
    if push {
        let push_out = if upstream_branch(root).is_some() {
            run_git(root, &["push"])?
        } else {
            run_git(root, &["push", "-u", "origin", "HEAD"])?
        };
        if !push_out.status.success() {
            return Err(format!(
                "提交已成功，但推送失败：{}",
                output_text(push_out).unwrap_err()
            ));
        }
        return Ok("已提交并推送".to_owned());
    }
    Ok("已提交".to_owned())
}

fn sync_branch_sync(root: &Path) -> Result<String, String> {
    if upstream_branch(root).is_some() {
        let pull = run_git(root, &["pull", "--rebase"])?;
        if !pull.status.success() {
            return Err(format!("拉取失败：{}", output_text(pull).unwrap_err()));
        }
        let push = run_git(root, &["push"])?;
        if !push.status.success() {
            return Err(format!("推送失败：{}", output_text(push).unwrap_err()));
        }
        Ok("分支已同步".to_owned())
    } else {
        let push = run_git(root, &["push", "-u", "origin", "HEAD"])?;
        if !push.status.success() {
            return Err(format!("推送失败：{}", output_text(push).unwrap_err()));
        }
        Ok("已关联上游并推送".to_owned())
    }
}

fn undo_last_commit_sync(root: &Path) -> Result<String, String> {
    let out = run_git(root, &["reset", "--soft", "HEAD~1"])?;
    if !out.status.success() {
        return Err(format!("撤销失败：{}", output_text(out).unwrap_err()));
    }
    Ok("已撤销上次提交，改动保留在暂存区".to_owned())
}

fn continue_operation_sync(root: &Path, message: Option<&str>) -> Result<String, String> {
    let Some(op) = detect_operation(root) else {
        return Err("当前没有进行中的 Git 操作".to_owned());
    };
    let mut cmd = crate::process::background_command("git");
    cmd.current_dir(root).env("GIT_EDITOR", "true");
    match op.kind {
        GitOpKind::Merge => {
            if let Some(msg) = message.map(str::trim).filter(|s| !s.is_empty()) {
                cmd.args(["commit", "-m", msg]);
            } else {
                cmd.args(["merge", "--continue"]);
            }
        }
        GitOpKind::Rebase => {
            cmd.args(["rebase", "--continue"]);
        }
        GitOpKind::CherryPick => {
            cmd.args(["cherry-pick", "--continue"]);
        }
        GitOpKind::Revert => {
            cmd.args(["revert", "--continue"]);
        }
    }
    let out = cmd.output().map_err(|err| format!("无法执行 git：{err}"))?;
    if !out.status.success() {
        return Err(format!(
            "{}失败：{}",
            op.kind.continue_label(),
            output_text(out).unwrap_err()
        ));
    }
    Ok(format!("已{}", op.kind.continue_label()))
}

fn abort_operation_sync(root: &Path) -> Result<String, String> {
    let Some(op) = detect_operation(root) else {
        return Err("当前没有进行中的 Git 操作".to_owned());
    };
    let args = match op.kind {
        GitOpKind::Merge => ["merge", "--abort"],
        GitOpKind::Rebase => ["rebase", "--abort"],
        GitOpKind::CherryPick => ["cherry-pick", "--abort"],
        GitOpKind::Revert => ["revert", "--abort"],
    };
    let out = run_git(root, &args)?;
    if !out.status.success() {
        return Err(format!(
            "{}失败：{}",
            op.kind.abort_label(),
            output_text(out).unwrap_err()
        ));
    }
    Ok(format!("已{}", op.kind.abort_label()))
}

fn list_stashes_sync(root: &Path) -> Result<Vec<GitStashItem>, String> {
    let out = run_git(root, &["stash", "list", "--format=%gd%x1f%gs%x1f%cr"])?;
    if !out.status.success() {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in text.lines() {
        let mut fields = line.splitn(3, '\x1f');
        let Some(reference) = fields.next() else {
            continue;
        };
        let Some(subject) = fields.next() else {
            continue;
        };
        let date_label = fields.next().unwrap_or_default().trim().to_owned();
        if reference.trim().is_empty() {
            continue;
        }
        let (branch, message) = parse_stash_subject(subject.trim());
        items.push(GitStashItem {
            reference: reference.trim().to_owned(),
            message,
            branch,
            date_label,
        });
    }
    Ok(items)
}

fn parse_stash_subject(subject: &str) -> (String, String) {
    for prefix in ["WIP on ", "On "] {
        if let Some(rest) = subject.strip_prefix(prefix)
            && let Some((branch, msg)) = rest.split_once(':')
        {
            return (branch.trim().to_owned(), msg.trim().to_owned());
        }
    }
    (String::new(), subject.to_owned())
}

fn stash_files_sync(root: &Path, reference: &str) -> Result<Vec<GitStashFileItem>, String> {
    let out = run_git(
        root,
        &["stash", "show", "--include-untracked", "--numstat", "-z", reference],
    )?;
    let output = if out.status.success() {
        out
    } else {
        run_git(root, &["stash", "show", "--numstat", "-z", reference])?
    };
    if !output.status.success() {
        return Err(output_text(output).unwrap_err());
    }
    let mut files = Vec::new();
    let text = String::from_utf8_lossy(&output.stdout);
    for record in text.split('\0').filter(|s| !s.is_empty()) {
        let mut fields = record.splitn(3, '\t');
        let Some(add_raw) = fields.next() else {
            continue;
        };
        let Some(del_raw) = fields.next() else {
            continue;
        };
        let Some(path) = fields.next() else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        files.push(GitStashFileItem {
            path: path.replace('\\', "/"),
            additions: add_raw.parse().ok(),
            deletions: del_raw.parse().ok(),
            untracked: false,
        });
    }
    Ok(files)
}

fn run_stash_sync(root: &Path, action: GitStashAction) -> Result<String, String> {
    let (out, ok_msg) = match action {
        GitStashAction::Push => (run_git(root, &["stash", "push", "-u"])?, "已储藏当前更改"),
        GitStashAction::Apply(ref reference) => (
            run_git(root, &["stash", "apply", reference.as_str()])?,
            "已应用储藏",
        ),
        GitStashAction::Pop(ref reference) => (
            run_git(root, &["stash", "pop", reference.as_str()])?,
            "已弹出储藏",
        ),
        GitStashAction::Drop(ref reference) => (
            run_git(root, &["stash", "drop", reference.as_str()])?,
            "已删除储藏",
        ),
    };
    if !out.status.success() {
        return Err(format!("储藏操作失败：{}", output_text(out).unwrap_err()));
    }
    Ok(ok_msg.to_owned())
}
