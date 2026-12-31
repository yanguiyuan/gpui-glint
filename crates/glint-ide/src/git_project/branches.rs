use super::{
    BranchSelection, Repository, StashSwitchOutcome, Worktree, git_path, repository, run, text,
};
use std::path::{Path, PathBuf};

/// Recheck occupancy at click time; navigating never checks out another copy.
pub async fn select_worktree(root: &Path, path: &Path) -> Result<BranchSelection, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let tree = repo
        .worktrees
        .iter()
        .find(|tree| tree.path == path && !tree.bare)
        .ok_or("该 worktree 已不属于当前仓库，请刷新后重试")?;
    let target = repository(&tree.path)
        .await
        .map_err(|error| format!("无法打开 worktree {}：{error}", tree.path.display()))?
        .ok_or_else(|| format!("worktree 目录不可用：{}", tree.path.display()))?;
    if target.common_dir != repo.common_dir {
        return Err("worktree 已变更为其他仓库，请刷新后重试".into());
    }
    Ok(BranchSelection::Worktree(tree.path.clone()))
}

/// Anchor linked checkouts to the main project, even from another worktree.
pub fn worktree_path(repo: &Repository, branch: &str) -> Result<PathBuf, String> {
    if branch.is_empty()
        || branch.contains(['\\', ':', '\0'])
        || branch
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("请输入有效的分支名，例如 feat/abc-ef".into());
    }
    let main = &repo.worktrees.first().ok_or("找不到主工作目录")?.path;
    if crate::ssh_project::is_remote(main) {
        let mut remote = crate::ssh_project::Remote::from_path(main)?;
        let (parent, name) = remote
            .directory
            .trim_end_matches('/')
            .rsplit_once('/')
            .ok_or("项目没有父目录")?;
        remote.directory = format!("{parent}/worktree/{name}/{branch}");
        Ok(remote.uri())
    } else {
        let parent = main.parent().ok_or("项目没有父目录")?;
        let name = main.file_name().ok_or("项目名称无效")?;
        // Join branch segments separately so local paths use native separators,
        // while the Git ref keeps its original forward slashes.
        Ok(branch
            .split('/')
            .fold(parent.join("worktree").join(name), |path, segment| {
                path.join(segment)
            }))
    }
}

pub async fn create_worktree(root: &Path, branch: &str) -> Result<BranchSelection, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let path = worktree_path(&repo, branch)?;
    text(run(root, &["check-ref-format", &format!("refs/heads/{branch}")]).await?)?;
    text(run(root, &["check-ref-format", "--branch", branch]).await?)?;
    if repo.branches.iter().any(|name| name == branch) {
        return Err("分支已存在，请使用新的分支名".into());
    }
    let destination = if crate::ssh_project::is_remote(&path) {
        crate::ssh_project::Remote::from_path(&path)?.directory
    } else {
        path.to_str()
            .ok_or("worktree 路径不是有效 UTF-8")?
            .to_owned()
    };
    // Git creates parent directories; never reuse/reset a branch or overwrite files.
    text(
        run(
            root,
            &["worktree", "add", "-b", branch, "--", &destination, "HEAD"],
        )
        .await?,
    )?;
    Ok(BranchSelection::Worktree(git_path(root, &destination)?))
}

pub async fn remove_worktree(root: &Path, expected: &Worktree) -> Result<(), String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let tree = repo
        .worktrees
        .iter()
        .find(|tree| tree.path == expected.path)
        .ok_or("该 worktree 已不存在，请刷新后重试")?;
    if tree != expected {
        return Err("worktree 状态已变化，请重新确认删除".into());
    }
    if tree.path == repo.worktree || repo.worktrees.first() == Some(tree) || tree.bare {
        return Err("不能删除当前工作目录或主工作目录".into());
    }
    if tree.locked.is_some() {
        return Err("worktree 已锁定，请先解除锁定".into());
    }
    let destination = if crate::ssh_project::is_remote(&tree.path) {
        crate::ssh_project::Remote::from_path(&tree.path)?.directory
    } else {
        tree.path
            .to_str()
            .ok_or("worktree 路径不是有效 UTF-8")?
            .to_owned()
    };
    // No --force: Git protects dirty/untracked files and submodules. Keep the branch.
    text(run(root, &["worktree", "remove", "--", &destination]).await?)?;
    Ok(())
}

fn is_dirty_switch_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("would be overwritten by checkout")
        || lower.contains("would be overwritten by switch")
        || lower.contains("commit your changes or stash them")
        || lower.contains("move or remove them before you switch")
        || stderr.contains("将被检出操作覆盖")
        || stderr.contains("将会因为检出操作而被覆盖")
        || stderr.contains("提交或贮藏")
        || stderr.contains("提交或储藏")
}

async fn stash_top_oid(root: &Path) -> Option<String> {
    let out = run(root, &["rev-parse", "--verify", "-q", "refs/stash"])
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let oid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!oid.is_empty()).then_some(oid)
}

pub async fn select_branch(
    root: &Path,
    branch: &str,
    expected_worktree: Option<&Path>,
) -> Result<BranchSelection, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    if !repo.branches.iter().any(|name| name == branch) {
        return Err("该本地分支已不存在".into());
    }
    let reference = format!("refs/heads/{branch}");
    let occupied = repo
        .worktrees
        .iter()
        .find(|tree| tree.branch.as_deref() == Some(&reference) && tree.path != repo.worktree);
    if occupied.map(|tree| tree.path.as_path()) != expected_worktree {
        return Err("分支的 worktree 占用已变化，请刷新后重试".into());
    }
    if repo.current == branch {
        return Ok(BranchSelection::Switched);
    }
    if let Some(tree) = occupied {
        let target = repository(&tree.path)
            .await
            .map_err(|error| format!("无法打开 worktree {}：{error}", tree.path.display()))?
            .ok_or_else(|| format!("worktree 目录不可用：{}", tree.path.display()))?;
        if target.common_dir != repo.common_dir || target.current != branch {
            return Err("worktree 状态已变化，请刷新后重试".into());
        }
        return Ok(BranchSelection::Worktree(tree.path.clone()));
    }
    let out = run(root, &["switch", "--no-guess", "--", branch]).await?;
    if let Err(error) = text(out) {
        if is_dirty_switch_error(&error) {
            return Ok(BranchSelection::NeedsStash {
                branch: branch.to_owned(),
                detail: error,
            });
        }
        return Err(error);
    }
    Ok(BranchSelection::Switched)
}

pub async fn stash_and_switch_branch(
    root: &Path,
    branch: &str,
) -> Result<StashSwitchOutcome, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    if !repo.branches.iter().any(|name| name == branch) {
        return Err("该本地分支已不存在".into());
    }
    let reference = format!("refs/heads/{branch}");
    if repo
        .worktrees
        .iter()
        .any(|tree| tree.branch.as_deref() == Some(&reference) && tree.path != repo.worktree)
    {
        return Err("该分支已在其他 worktree 中检出，请先刷新分支列表".into());
    }
    if repo.current == branch {
        return Ok(StashSwitchOutcome::SwitchedNoStash);
    }

    let work_root = &repo.worktree;
    let prev_stash = stash_top_oid(work_root).await;
    let message = format!("glint: switch to {branch}");
    text(run(work_root, &["stash", "push", "-u", "-m", &message]).await?)?;
    let next_stash = stash_top_oid(work_root).await;
    let created_stash = next_stash.is_some() && next_stash != prev_stash;

    let switch_out = run(work_root, &["switch", "--no-guess", "--", branch]).await?;
    if let Err(switch_err) = text(switch_out) {
        if created_stash {
            let restore_note = match run(work_root, &["stash", "pop"]).await {
                Ok(pop_out) if pop_out.status.success() => {
                    "已自动恢复原分支的暂存改动。".to_owned()
                }
                Ok(pop_out) => {
                    let pop_err = String::from_utf8_lossy(&pop_out.stderr).trim().to_owned();
                    if pop_err.is_empty() {
                        "暂存改动仍保留在 stash@{0} 中，请手动恢复。".to_owned()
                    } else {
                        format!("自动恢复暂存失败（改动仍保留在 stash@{{0}}）：{pop_err}")
                    }
                }
                Err(pop_err) => {
                    format!("自动恢复暂存失败（改动仍保留在 stash@{{0}}）：{pop_err}")
                }
            };
            return Err(format!("{switch_err}\n{restore_note}"));
        }
        return Err(switch_err);
    }

    if !created_stash {
        return Ok(StashSwitchOutcome::SwitchedNoStash);
    }

    let pop_out = run(work_root, &["stash", "pop"]).await?;
    if pop_out.status.success() {
        Ok(StashSwitchOutcome::SwitchedAndApplied)
    } else {
        let stdout = String::from_utf8_lossy(&pop_out.stdout).trim().to_owned();
        let stderr = String::from_utf8_lossy(&pop_out.stderr).trim().to_owned();
        let detail = match (stderr.is_empty(), stdout.is_empty()) {
            (false, false) => format!("{stderr}\n{stdout}"),
            (false, true) => stderr,
            (true, false) => stdout,
            (true, true) => format!("git stash pop 退出状态：{}", pop_out.status),
        };
        Ok(StashSwitchOutcome::SwitchedWithConflict(detail))
    }
}

#[cfg(test)]
pub async fn switch(root: &Path, branch: &str) -> Result<(), String> {
    // Verify against local refs. No option injection, remote guessing, reset or stash.
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    if !repo.branches.iter().any(|b| b == branch) {
        return Err("该本地分支已不存在".into());
    }
    text(run(root, &["switch", "--no-guess", "--", branch]).await?)?;
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastCommitSummary {
    pub id: String,
    pub short_id: String,
    pub summary: String,
    pub message: String,
    pub author: String,
    pub date: String,
    pub can_undo_to_staged: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchSyncStatus {
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

pub async fn last_commit_summary(root: &Path) -> Result<Option<LastCommitSummary>, String> {
    let Some(repo) = repository(root).await? else {
        return Ok(None);
    };
    let work_root = &repo.worktree;
    let head = run(work_root, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    if !head.status.success() {
        return Ok(None);
    }
    let raw = text(
        run(
            work_root,
            &["log", "-1", "--format=%H%x1f%h%x1f%s%x1f%an%x1f%ad%x1f%B", "--date=short", "HEAD"],
        )
        .await?,
    )?;
    let fields = raw.splitn(6, '\x1f').collect::<Vec<_>>();
    if fields.len() != 6 {
        return Err("最近提交信息格式无效".into());
    }
    let can_undo_to_staged = run(work_root, &["rev-parse", "--verify", "HEAD~1^{commit}"])
        .await?
        .status
        .success();
    Ok(Some(LastCommitSummary {
        id: fields[0].to_owned(),
        short_id: fields[1].to_owned(),
        summary: fields[2].to_owned(),
        message: fields[5].trim_end_matches(['\r', '\n']).to_owned(),
        author: fields[3].to_owned(),
        date: fields[4].to_owned(),
        can_undo_to_staged,
    }))
}

pub async fn branch_sync_status(root: &Path) -> Result<BranchSyncStatus, String> {
    let Some(repo) = repository(root).await? else {
        return Ok(BranchSyncStatus::default());
    };
    let work_root = &repo.worktree;
    let head = run(work_root, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    if !head.status.success() {
        return Ok(BranchSyncStatus::default());
    }
    let upstream_out = run(
        work_root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"],
    )
    .await?;
    if !upstream_out.status.success() {
        return Ok(BranchSyncStatus {
            upstream: None,
            ahead: 0,
            behind: 0,
        });
    }
    let upstream = text(upstream_out)?;
    let counts = text(
        run(
            work_root,
            &["rev-list", "--left-right", "--count", "@{upstream}...HEAD"],
        )
        .await?,
    )?;
    let parts = counts.split_whitespace().collect::<Vec<_>>();
    let behind = parts.first().and_then(|v| v.parse().ok()).unwrap_or(0);
    let ahead = parts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
    Ok(BranchSyncStatus {
        upstream: Some(upstream),
        ahead,
        behind,
    })
}

pub async fn sync_branch(root: &Path) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let work_root = &repo.worktree;
    let status = branch_sync_status(work_root).await?;
    if status.upstream.is_none() {
        let branch = &repo.current;
        if branch == "HEAD" || branch.is_empty() {
            return Err("当前处于分离头指针状态，无法同步分支".into());
        }
        text(
            run(
                work_root,
                &["push", "--set-upstream", "origin", &format!("refs/heads/{branch}:refs/heads/{branch}")],
            )
            .await?,
        )?;
        return Ok(format!("已推送并关联上游 origin/{branch}"));
    }
    if status.behind > 0 {
        text(run(work_root, &["pull", "--rebase", "--autostash"]).await?)?;
    }
    let updated = branch_sync_status(work_root).await?;
    if updated.ahead > 0 {
        text(run(work_root, &["push"]).await?)?;
    }
    Ok(format!("分支 {} 已与上游同步", repo.current))
}

pub async fn commit_and_push_staged(
    root: &Path,
    message: &str,
    amend: bool,
) -> Result<String, String> {
    let work_root = root.to_path_buf();
    let msg = message.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::workspace_diff::commit_staged_with_options(&work_root, &msg, amend)
    })
    .await
    .map_err(|err| format!("提交任务异常：{err}"))??;
    sync_branch(root).await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitOperationKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl GitOperationKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Merge => "合并",
            Self::Rebase => "变基",
            Self::CherryPick => "拣选",
            Self::Revert => "还原",
        }
    }

    pub const fn continue_label(self) -> &'static str {
        match self {
            Self::Merge => "完成合并",
            Self::Rebase => "继续变基",
            Self::CherryPick => "继续拣选",
            Self::Revert => "继续还原",
        }
    }

    pub const fn abort_label(self) -> &'static str {
        match self {
            Self::Merge => "中止合并",
            Self::Rebase => "中止变基",
            Self::CherryPick => "中止拣选",
            Self::Revert => "中止还原",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitOperationState {
    pub kind: GitOperationKind,
    pub unresolved_conflicts: usize,
    pub default_message: Option<String>,
}

fn read_merge_message(git_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(git_dir.join("MERGE_MSG")).ok()?;
    let cleaned = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub async fn git_operation_state(root: &Path) -> Result<Option<GitOperationState>, String> {
    let Some(repo) = repository(root).await? else {
        return Ok(None);
    };
    if crate::ssh_project::is_remote(&repo.worktree) {
        return Ok(None);
    }
    let work_root = &repo.worktree;
    let raw_git_dir = text(run(work_root, &["rev-parse", "--git-dir"]).await?)?;
    let git_dir = PathBuf::from(&raw_git_dir);
    let git_dir = if git_dir.is_absolute() {
        git_dir
    } else {
        work_root.join(git_dir)
    };

    let kind = if git_dir.join("MERGE_HEAD").exists() {
        GitOperationKind::Merge
    } else if git_dir.join("rebase-merge").exists()
        || git_dir.join("rebase-apply").exists()
        || git_dir.join("REBASE_HEAD").exists()
    {
        GitOperationKind::Rebase
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        GitOperationKind::CherryPick
    } else if git_dir.join("REVERT_HEAD").exists() {
        GitOperationKind::Revert
    } else {
        return Ok(None);
    };

    let unmerged = text(run(work_root, &["diff", "--name-only", "--diff-filter=U"]).await?)?;
    let unresolved_conflicts = unmerged
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    let default_message = (kind == GitOperationKind::Merge)
        .then(|| read_merge_message(&git_dir))
        .flatten();

    Ok(Some(GitOperationState {
        kind,
        unresolved_conflicts,
        default_message,
    }))
}

pub async fn continue_git_operation(
    root: &Path,
    kind: GitOperationKind,
    custom_message: Option<&str>,
) -> Result<String, String> {
    let Some(state) = git_operation_state(root).await? else {
        return Err("当前没有进行中的合并或变基操作".into());
    };
    if state.unresolved_conflicts > 0 {
        return Err(format!(
            "仍有 {} 个冲突文件未解决，请先解决并暂存后再继续",
            state.unresolved_conflicts
        ));
    }
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let work_root = &repo.worktree;
    let active_kind = state.kind;
    let _ = kind;
    match active_kind {
        GitOperationKind::Merge => {
            if let Some(msg) = custom_message.map(str::trim).filter(|m| !m.is_empty()) {
                text(run(work_root, &["commit", "-m", msg]).await?)?;
            } else {
                text(run(work_root, &["commit", "--no-edit"]).await?)?;
            }
        }
        GitOperationKind::Rebase => {
            text(run(work_root, &["-c", "core.editor=true", "rebase", "--continue"]).await?)?;
        }
        GitOperationKind::CherryPick => {
            text(
                run(
                    work_root,
                    &["-c", "core.editor=true", "cherry-pick", "--continue"],
                )
                .await?,
            )?;
        }
        GitOperationKind::Revert => {
            text(run(work_root, &["-c", "core.editor=true", "revert", "--continue"]).await?)?;
        }
    }
    Ok(format!("已{}", active_kind.continue_label()))
}

pub async fn abort_git_operation(root: &Path, kind: GitOperationKind) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let work_root = &repo.worktree;
    let active_kind = git_operation_state(work_root)
        .await?
        .map_or(kind, |state| state.kind);
    let args: &[&str] = match active_kind {
        GitOperationKind::Merge => &["merge", "--abort"],
        GitOperationKind::Rebase => &["rebase", "--abort"],
        GitOperationKind::CherryPick => &["cherry-pick", "--abort"],
        GitOperationKind::Revert => &["revert", "--abort"],
    };
    text(run(work_root, args).await?)?;
    Ok(format!("已{}", active_kind.abort_label()))
}

