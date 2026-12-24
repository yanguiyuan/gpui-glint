//! Git I/O shared by the composer branch picker and GitGraph. Never force checkout.
use crate::workspace_diff::LoadError;
use gpui_glint::components::{
    DiffLine, DiffLineKind, GitBranchFiles, GitCommit, GitCommitDetails, GitCommitFile,
    GitComparison, GitGraphData, diff_lines,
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
            "cd -- {} && GIT_TERMINAL_PROMPT=0 git {argv}",
            crate::ssh_project::quote(&remote.directory)
        ))
    } else {
        let mut command = crate::child_process::async_command("git");
        command.current_dir(root).args(args);
        command
    };
    command.env("GIT_TERMINAL_PROMPT", "0").kill_on_drop(true);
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

/// One hover note per line of `path` (author, age, commit summary) from `git blame`.
pub async fn blame(root: &Path, path: &str) -> Result<Vec<String>, String> {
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

fn parse_blame(source: &str, now: i64) -> Vec<String> {
    use std::collections::HashMap;
    let mut notes = HashMap::<String, String>::new();
    let mut lines = vec![];
    let mut current = String::new();
    let (mut author, mut time, mut summary) = (String::new(), 0i64, String::new());
    for line in source.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let _ = content;
            if !notes.contains_key(&current) {
                let note = if current.bytes().all(|b| b == b'0') {
                    "未提交的更改".to_owned()
                } else {
                    format!("{author} · {} · {summary}", relative_age(now - time))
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStashEntry {
    pub reference: String,
    pub message: String,
    pub branch: String,
    pub date_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStashFile {
    pub path: String,
    pub additions: Option<usize>,
    pub deletions: Option<usize>,
    pub untracked: bool,
}

fn format_stash_date(timestamp_secs: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(dt) = Local.timestamp_opt(timestamp_secs, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("%H:%M").to_string()
    } else if dt.format("%Y").to_string() == now.format("%Y").to_string() {
        format!("{}月{}日", dt.format("%-m"), dt.format("%-d"))
    } else {
        format!(
            "{}年{}月{}日",
            dt.format("%Y"),
            dt.format("%-m"),
            dt.format("%-d")
        )
    }
}

fn parse_stash_subject(subject: &str) -> (String, String) {
    let trimmed = subject.trim();
    for prefix in ["On ", "WIP on "] {
        if let Some(rest) = trimmed.strip_prefix(prefix)
            && let Some((branch, msg)) = rest.split_once(':')
        {
            let branch = branch.trim().to_owned();
            let msg = msg.trim();
            let message = if msg.is_empty() {
                trimmed.to_owned()
            } else {
                msg.to_owned()
            };
            return (branch, message);
        }
    }
    (String::new(), trimmed.to_owned())
}

fn parse_stash_list(output: &str) -> Vec<GitStashEntry> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\x1f');
            let reference = parts.next()?.trim();
            let timestamp: i64 = parts.next()?.trim().parse().ok().unwrap_or(0);
            let subject = parts.next()?.trim();
            if reference.is_empty() {
                return None;
            }
            let (branch, message) = parse_stash_subject(subject);
            Some(GitStashEntry {
                reference: reference.to_owned(),
                message,
                branch,
                date_label: format_stash_date(timestamp),
            })
        })
        .collect()
}

pub async fn list_stashes(root: &Path) -> Result<Vec<GitStashEntry>, String> {
    let repo = repository(root).await?;
    let Some(repo) = repo else {
        return Ok(Vec::new());
    };
    let out = run(
        &repo.worktree,
        &["stash", "list", "--format=%gd%x1f%ct%x1f%gs"],
    )
    .await?;
    if !out.status.success() {
        return Ok(Vec::new());
    }
    Ok(parse_stash_list(&String::from_utf8_lossy(&out.stdout)))
}

pub async fn stash_push(
    root: &Path,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
        args.push("-m");
        args.push(msg);
    }
    let out = run(&repo.worktree, &args).await?;
    text(out)
}

pub async fn stash_apply(root: &Path, reference: &str) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let out = run(&repo.worktree, &["stash", "apply", reference]).await?;
    text(out)
}

pub async fn stash_pop(root: &Path, reference: &str) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let out = run(&repo.worktree, &["stash", "pop", reference]).await?;
    text(out)
}

pub async fn stash_drop(root: &Path, reference: &str) -> Result<String, String> {
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let out = run(&repo.worktree, &["stash", "drop", reference]).await?;
    text(out)
}

pub async fn stash_files(root: &Path, reference: &str) -> Result<Vec<GitStashFile>, String> {
    if reference.is_empty() || reference.starts_with('-') {
        return Err("无效的储藏引用".into());
    }
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let work_root = &repo.worktree;
    let parent = format!("{reference}^1");
    let tracked_out = run(
        work_root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--numstat",
            "-z",
            &parent,
            reference,
            "--",
        ],
    )
    .await?;
    let mut files: std::collections::BTreeMap<String, GitStashFile> = diff_stats(tracked_out)?
        .into_iter()
        .map(|file| {
            let path = file.path;
            (
                path.clone(),
                GitStashFile {
                    path,
                    additions: file.additions,
                    deletions: file.deletions,
                    untracked: false,
                },
            )
        })
        .collect();

    let untracked_ref = format!("{reference}^3");
    let has_untracked = run(
        work_root,
        &["rev-parse", "--verify", "--quiet", &format!("{untracked_ref}^{{tree}}")],
    )
    .await?;
    if has_untracked.status.success() {
        let tree_out = run(
            work_root,
            &["ls-tree", "-r", "-z", "--name-only", &untracked_ref],
        )
        .await?;
        if tree_out.status.success() {
            let listing = String::from_utf8_lossy(&tree_out.stdout);
            for path in listing.split('\0').filter(|p| !p.is_empty()) {
                files.entry(path.to_owned()).or_insert_with(|| GitStashFile {
                    path: path.to_owned(),
                    additions: None,
                    deletions: None,
                    untracked: true,
                });
            }
        }
    }

    Ok(files.into_values().collect())
}

pub async fn stash_file_diff(
    root: &Path,
    reference: &str,
    path: &str,
    untracked: bool,
) -> Result<Vec<DiffLine>, LoadError> {
    if reference.is_empty() || reference.starts_with('-') {
        return Err("无效的储藏引用".into());
    }
    let repo = repository(root).await?.ok_or("当前项目不是 Git 工作区")?;
    let work_root = &repo.worktree;
    if untracked {
        let untracked_ref = format!("{reference}^3");
        let new = blob(work_root, Some(&untracked_ref), path).await?;
        Ok(diff_lines("", &new))
    } else {
        let parent = format!("{reference}^1");
        let old = blob(work_root, Some(&parent), path).await?;
        let new = blob(work_root, Some(reference), path).await?;
        Ok(diff_lines(&old, &new))
    }
}

const FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ad%x1f%s%x1f%D";
const FILE_HISTORY_FORMAT: &str = "--format=%x1e%H%x1f%P%x1f%an%x1f%ad%x1f%s%x1f%D%x1e";
fn parse_commit_header(line: &str) -> Option<GitCommit> {
    let fields = line.splitn(6, '\x1f').collect::<Vec<_>>();
    if fields.len() != 6 {
        return None;
    }
    Some(GitCommit {
        id: fields[0].into(),
        parents: fields[1].split_whitespace().map(str::to_owned).collect(),
        author: fields[2].into(),
        date: fields[3].into(),
        summary: fields[4].into(),
        references: fields[5].into(),
    })
}

fn commits(source: &str) -> Vec<GitCommit> {
    source.lines().filter_map(parse_commit_header).collect()
}

fn parse_file_history(
    source: &str,
    fallback_path: &str,
) -> (Vec<GitCommit>, std::collections::HashMap<String, String>) {
    let mut result = Vec::new();
    let mut paths = std::collections::HashMap::new();
    let mut parts = source.split('\x1e');
    let _ = parts.next();
    while let Some(header) = parts.next() {
        let files_section = parts.next().unwrap_or_default();
        let Some(commit) = parse_commit_header(header.trim()) else {
            continue;
        };
        let commit_path = files_section
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or(fallback_path)
            .to_owned();
        paths.insert(commit.id.clone(), commit_path);
        result.push(commit);
    }
    (result, paths)
}

fn repo_relative_path(root: &Path, worktree: &Path, path: &str) -> Result<String, String> {
    if crate::ssh_project::is_remote(root) {
        let repo_dir = crate::ssh_project::Remote::from_path(worktree)?.directory;
        let repo_dir = repo_dir.trim_end_matches('/');
        let candidate = if path.starts_with("ssh://") {
            crate::ssh_project::Remote::from_path(Path::new(path))?.directory
        } else {
            path.to_owned()
        };
        let relative = if let Some(rest) = candidate.strip_prefix(repo_dir) {
            rest.trim_start_matches('/').to_owned()
        } else if candidate.starts_with('/') {
            return Err("该文件不在当前 Git 仓库内".into());
        } else {
            candidate
        };
        if relative.is_empty() {
            return Err("无效的仓库文件路径".into());
        }
        return Ok(relative);
    }
    let input = Path::new(path);
    let relative = if input.is_absolute() {
        let normalized = git_path(root, path)?;
        normalized
            .strip_prefix(worktree)
            .map(Path::to_path_buf)
            .map_err(|_| "该文件不在当前 Git 仓库内".to_owned())?
    } else {
        input.to_path_buf()
    };
    let parts = relative
        .components()
        .map(|component| match component {
            std::path::Component::Normal(part) => Ok(part.to_string_lossy().into_owned()),
            _ => Err("无效的仓库文件路径".to_owned()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.is_empty() {
        return Err("无效的仓库文件路径".into());
    }
    Ok(parts.join("/"))
}

async fn log(root: &Path, revision: &str, limit: usize) -> Result<(Vec<GitCommit>, bool), String> {
    // Read one extra commit so the viewer knows whether a wider window exists.
    let limit = limit.max(1);
    let max_count = format!("--max-count={}", limit + 1);
    let mut args = vec![
        "log",
        "--topo-order",
        max_count.as_str(),
        "--date=short",
        FORMAT,
        revision,
    ];
    if revision == "--all" {
        args.push("HEAD");
    }
    args.push("--");
    let mut commits = commits(&text(run(root, &args).await?)?);
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok((commits, has_more))
}

/// Commits fetched in one page before the viewer offers "load more".
pub const DEFAULT_HISTORY_LIMIT: usize = 100;

/// Read one default history window; hosts page with [`graph_window`] instead.
#[cfg(test)]
pub async fn graph(root: &Path, target: String) -> Result<GitGraphData, String> {
    graph_window(root, target, DEFAULT_HISTORY_LIMIT).await
}

async fn current_user_name(root: &Path) -> Option<String> {
    let output = run(root, &["config", "--get", "user.name"]).await.ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

pub async fn graph_window(
    root: &Path,
    target: String,
    limit: usize,
) -> Result<GitGraphData, String> {
    let repo = repository(root)
        .await?
        .ok_or("当前项目尚未初始化 Git 仓库")?;
    let head = run(root, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    let current_user = current_user_name(root).await;
    let mut data = GitGraphData {
        current_branch: repo.current,
        branches: repo.branches,
        compare_branch: target.clone(),
        current_user,
        ..Default::default()
    };
    if !head.status.success() {
        return Ok(data);
    } // An initialized, unborn repository.
    let head = text(head)?;
    let (commits, has_more) = log(root, "--all", limit).await?;
    data.commits = commits;
    data.has_more = has_more;
    if !data.branches.contains(&target) {
        data.comparison_error = Some(format!("分支 {target} 不存在，请选择对比分支"));
        return Ok(data);
    }
    let target_id = text(
        run(
            root,
            &[
                "rev-parse",
                "--verify",
                &format!("refs/heads/{target}^{{commit}}"),
            ],
        )
        .await?,
    )?;
    let range = format!("{target_id}...{head}");
    let counts = text(run(root, &["rev-list", "--left-right", "--count", &range]).await?)?;
    let counts = counts.split_whitespace().collect::<Vec<_>>();
    data.comparison = Some(GitComparison {
        target_count: counts.first().and_then(|v| v.parse().ok()).unwrap_or(0),
        current_count: counts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
        current_only: log(root, &format!("{target_id}..{head}"), limit).await?.0,
        target_only: log(root, &format!("{head}..{target_id}"), limit).await?.0,
        file_changes: Some(branch_files(&repo.worktree, target_id).await),
    });
    Ok(data)
}

pub async fn file_history_window(
    root: &Path,
    path: &str,
    limit: usize,
) -> Result<(GitGraphData, std::collections::HashMap<String, String>), String> {
    let repo = repository(root)
        .await?
        .ok_or("当前项目尚未初始化 Git 仓库")?;
    let rel_path = repo_relative_path(root, &repo.worktree, path)?;
    let head = run(root, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    let current_user = current_user_name(root).await;
    let mut data = GitGraphData {
        current_branch: repo.current,
        branches: repo.branches,
        file_filter: Some(rel_path.clone()),
        current_user,
        ..Default::default()
    };
    if !head.status.success() {
        return Ok((data, std::collections::HashMap::new()));
    }
    let limit = limit.max(1);
    let max_count = format!("--max-count={}", limit + 1);
    let output = text(
        run(
            root,
            &[
                "-c",
                "core.quotePath=false",
                "log",
                "--follow",
                "--name-only",
                max_count.as_str(),
                "--date=short",
                FILE_HISTORY_FORMAT,
                "HEAD",
                "--",
                &rel_path,
            ],
        )
        .await?,
    )?;
    let (mut commits, mut file_paths) = parse_file_history(&output, &rel_path);
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    let kept: std::collections::HashSet<&str> =
        commits.iter().map(|commit| commit.id.as_str()).collect();
    file_paths.retain(|id, _| kept.contains(id.as_str()));
    data.commits = commits;
    data.has_more = has_more;
    Ok((data, file_paths))
}

pub async fn details(root: &Path, id: &str) -> Result<GitCommitDetails, String> {
    if id.len() < 7 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("无效的提交标识".into());
    }
    let metadata = text(
        run(
            root,
            &[
                "show",
                "-s",
                "--format=%H%x00%P%x00%an%x00%aI%x00%cn%x00%cI%x00%B",
                id,
                "--",
            ],
        )
        .await?,
    )?;
    let fields = metadata.splitn(7, '\0').collect::<Vec<_>>();
    if fields.len() != 7 {
        return Err("提交信息格式无效".into());
    }
    let parents = fields[1]
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let output = if let Some(parent) = parents.first() {
        run(
            root,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--numstat",
                "-z",
                parent,
                fields[0],
                "--",
            ],
        )
        .await?
    } else {
        run(
            root,
            &[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "-r",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--numstat",
                "-z",
                fields[0],
                "--",
            ],
        )
        .await?
    };
    Ok(GitCommitDetails {
        id: fields[0].into(),
        parents,
        author: fields[2].into(),
        authored_at: fields[3].into(),
        committer: fields[4].into(),
        committed_at: fields[5].into(),
        message: fields[6].trim().into(),
        files: diff_stats(output)?,
    })
}

fn diff_stats(output: Output) -> Result<Vec<GitCommitFile>, String> {
    if !output.status.success() {
        return Err(text(output).unwrap_err());
    }
    let stats = String::from_utf8(output.stdout).map_err(|_| "改动文件名不是有效的 UTF-8")?;
    stats
        .split_terminator('\0')
        .map(|record| {
            let mut fields = record.splitn(3, '\t');
            let additions = fields.next().and_then(|value| value.parse().ok());
            let deletions = fields.next().and_then(|value| value.parse().ok());
            let path = fields.next().ok_or("文件改动信息格式无效")?.to_owned();
            Ok(GitCommitFile {
                path,
                additions,
                deletions,
            })
        })
        .collect()
}

async fn branch_files(root: &Path, base: String) -> Result<GitBranchFiles, String> {
    let diff_args = [
        "--no-optional-locks",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-relative",
        "--numstat",
        "-z",
        &base,
        "--",
    ];
    let (tracked, others) = tokio::try_join!(
        run(root, &diff_args),
        run(root, &["ls-files", "--others", "--exclude-standard", "-z"]),
    )?;
    if !others.status.success() {
        return Err(text(others).unwrap_err());
    }
    let mut files: std::collections::BTreeMap<_, _> = diff_stats(tracked)?
        .into_iter()
        .map(|file| (file.path.clone(), file))
        .collect();
    let mut untracked = std::collections::BTreeSet::new();
    let others = String::from_utf8(others.stdout).map_err(|_| "未跟踪文件名不是有效的 UTF-8")?;
    for path in others
        .split_terminator('\0')
        .filter(|path| !path.ends_with('/'))
    {
        let mut file = GitCommitFile {
            path: path.to_owned(),
            ..Default::default()
        };
        // A file removed from the index can still exist in the working tree.
        // Replace Git's deletion row with the net content comparison in that case.
        if files.contains_key(path)
            && let Ok(lines) = compare_worktree_file(root, &base, path).await
        {
            let additions = lines
                .iter()
                .filter(|line| line.kind == DiffLineKind::Added)
                .count();
            let deletions = lines
                .iter()
                .filter(|line| line.kind == DiffLineKind::Deleted)
                .count();
            if additions == 0 && deletions == 0 {
                files.remove(path);
                continue;
            }
            file.additions = Some(additions);
            file.deletions = Some(deletions);
        }
        untracked.insert(path.to_owned());
        files.insert(path.to_owned(), file);
    }
    Ok(GitBranchFiles {
        base,
        files: files.into_values().collect(),
        untracked,
    })
}

async fn blob(root: &Path, revision: Option<&str>, path: &str) -> Result<String, LoadError> {
    let Some(revision) = revision else {
        return Ok(String::new());
    };
    let entry = text(
        run(
            root,
            &[
                "--literal-pathspecs",
                "ls-tree",
                "--full-tree",
                "-z",
                revision,
                "--",
                path,
            ],
        )
        .await?,
    )?;
    if entry.is_empty() {
        return Ok(String::new());
    }
    let fields = entry
        .split_once('\t')
        .ok_or("Git 文件对象格式无效")?
        .0
        .split_whitespace()
        .collect::<Vec<_>>();
    if fields.len() != 3 {
        return Err("Git 文件对象格式无效".into());
    }
    if fields[1] == "commit" {
        return Ok(format!("Subproject commit {}\n", fields[2]));
    }
    if fields[1] == "tree" {
        return Ok(String::new());
    }
    if fields[1] != "blob" {
        return Err("所选改动不是文件".into());
    }
    let size = text(run(root, &["cat-file", "-s", fields[2]]).await?)?
        .parse::<usize>()
        .map_err(|_| "文件大小无效")?;
    let origin = || {
        crate::preview_source::PreviewSource::blob(root, &root.join(path), fields[2], size as u64)
    };
    if size > 2 * 1024 * 1024 {
        if !crate::ssh_project::is_remote(root) {
            return Err(LoadError::LargeFile(origin()));
        }
        return Err("文件超过 2 MiB，暂不支持在侧栏预览".into());
    }
    let output = run(root, &["cat-file", "blob", fields[2]]).await?;
    if !output.status.success() {
        return Err(text(output).unwrap_err().into());
    }
    if !crate::ssh_project::is_remote(root)
        && (output.stdout.contains(&0) || std::str::from_utf8(&output.stdout).is_err())
    {
        return Err(LoadError::Binary(origin()));
    }
    if output.stdout.contains(&0) {
        return Err("二进制文件不支持文本 Diff 预览".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "文件不是 UTF-8 文本，暂不支持 Diff 预览".into())
}

pub async fn file_diff(root: &Path, id: &str, path: &str) -> Result<Vec<DiffLine>, LoadError> {
    let commit = details(root, id).await?;
    if !commit.files.iter().any(|file| file.path == path) {
        return Err("该文件不属于此提交的改动".into());
    }
    let parent = commit.parents.first().map(String::as_str);
    let old = blob(root, parent, path).await;
    let new = blob(root, Some(&commit.id), path).await;
    match (old, new) {
        (Ok(old), Ok(new)) => Ok(diff_lines(&old, &new)),
        (Err(LoadError::LargeFile(source)), _) | (_, Err(LoadError::LargeFile(source))) => {
            let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-U3"];
            if let Some(parent) = parent {
                args.push(parent);
                args.push(&commit.id);
            } else {
                args.push("--root");
                args.push(&commit.id);
            }
            args.push("--");
            args.push(path);
            let output = run(root, &args).await?;
            if output.status.success() {
                if let Ok(raw) = String::from_utf8(output.stdout)
                    && !raw.contains('\0')
                {
                    let lines = crate::diff_hunk::unified_diff_lines(&raw);
                    if !lines.is_empty() {
                        return Ok(lines);
                    }
                }
            }
            Err(LoadError::LargeFile(source))
        }
        (Err(err), _) | (_, Err(err)) => Err(err),
    }
}

pub async fn branch_file_diff(
    root: &Path,
    base: &str,
    path: &str,
) -> Result<Vec<DiffLine>, LoadError> {
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("无效的分支比较快照".into());
    }
    let top = text(run(root, &["rev-parse", "--show-toplevel"]).await?)?;
    compare_worktree_file(&git_path(root, &top)?, base, path).await
}

async fn compare_worktree_file(
    root: &Path,
    base: &str,
    path: &str,
) -> Result<Vec<DiffLine>, LoadError> {
    if path.split('/').any(|part| matches!(part, "" | "." | ".."))
        || !Path::new(path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Err("无效的仓库文件路径".into());
    }
    let old = blob(root, Some(base), path).await?;
    let new = if crate::ssh_project::is_remote(root) {
        let remote = crate::ssh_project::Remote::from_path(root)?;
        remote
            .action(
                "diff_worktree_file",
                serde_json::json!({"path": path}),
                false,
            )
            .await?
            .as_str()
            .ok_or("远程文件响应无效")?
            .to_owned()
    } else {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let file = root.join(path);
        if std::fs::symlink_metadata(&file).is_ok_and(|metadata| metadata.is_dir()) {
            String::new()
        } else {
            crate::workspace_diff::worktree_text(&root, &file, false)?
        }
    };
    Ok(diff_lines(&old, &new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn worktree_creation_and_removal_preserve_branches_and_local_changes() {
        let parent = tempfile::tempdir().unwrap();
        let main = parent.path().join("gpui-glint");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-b", "master"]);
        commit(&main, "initial");
        let repo = repository(&main).await.unwrap().unwrap();
        let path = worktree_path(&repo, "feat/abc-ef").unwrap();
        #[cfg(windows)]
        assert!(
            !path.to_string_lossy().contains('/'),
            "Windows preview and Git destination must use native separators"
        );
        assert_eq!(
            path,
            repo.worktree
                .parent()
                .unwrap()
                .join("worktree/gpui-glint/feat/abc-ef")
        );
        assert_eq!(
            create_worktree(&main, "feat/abc-ef").await.unwrap(),
            BranchSelection::Worktree(path.clone())
        );
        assert_eq!(git(&main, &["branch", "--show-current"]), "master");
        let linked = repository(&path).await.unwrap().unwrap();
        assert_eq!(linked.current, "feat/abc-ef");
        assert_eq!(
            worktree_path(&linked, "feat/next").unwrap(),
            repo.worktree
                .parent()
                .unwrap()
                .join("worktree/gpui-glint/feat/next")
        );
        let tree = linked
            .worktrees
            .iter()
            .find(|tree| tree.path == path)
            .unwrap()
            .clone();
        assert!(remove_worktree(&path, &tree).await.is_err());
        assert!(remove_worktree(&path, &linked.worktrees[0]).await.is_err());
        std::fs::write(path.join("draft.txt"), "keep untracked").unwrap();
        assert!(remove_worktree(&main, &tree).await.is_err());
        assert_eq!(
            std::fs::read_to_string(path.join("draft.txt")).unwrap(),
            "keep untracked"
        );
        std::fs::remove_file(path.join("draft.txt")).unwrap();
        std::fs::write(path.join("file.txt"), "keep tracked").unwrap();
        assert!(remove_worktree(&main, &tree).await.is_err());
        assert_eq!(
            std::fs::read_to_string(path.join("file.txt")).unwrap(),
            "keep tracked"
        );
        std::fs::write(path.join("file.txt"), "initial").unwrap();
        git(&main, &["worktree", "lock", path.to_str().unwrap()]);
        assert!(remove_worktree(&main, &tree).await.is_err());
        git(&main, &["worktree", "unlock", path.to_str().unwrap()]);
        assert!(create_worktree(&main, "feat/abc-ef").await.is_err());
        for invalid in [
            "../escape",
            "/absolute",
            "feat/../../escape",
            "feat\\escape",
            "C:/escape",
            "-option",
            "bad name",
            "@{-1}",
        ] {
            assert!(create_worktree(&main, invalid).await.is_err(), "{invalid}");
        }
        let mut stale = tree.clone();
        stale.head = "stale".into();
        assert!(remove_worktree(&main, &stale).await.is_err());
        remove_worktree(&main, &tree).await.unwrap();
        assert!(!path.exists());
        assert!(
            repository(&main)
                .await
                .unwrap()
                .unwrap()
                .branches
                .contains(&"feat/abc-ef".into())
        );
        assert!(remove_worktree(&main, &tree).await.is_err());
    }

    #[test]
    fn remote_worktree_path_uses_remote_parent_and_main_project() {
        let repo = Repository {
            current: "main".into(),
            branches: vec![],
            worktree: PathBuf::from("ssh://user@host/work/worktree/demo/feat/old"),
            common_dir: PathBuf::from("ssh://user@host/work/demo/.git"),
            worktrees: vec![Worktree {
                path: PathBuf::from("ssh://user@host/work/demo"),
                ..Default::default()
            }],
        };
        assert_eq!(
            worktree_path(&repo, "feat/abc-ef").unwrap(),
            PathBuf::from("ssh://user@host/work/worktree/demo/feat/abc-ef")
        );
    }

    #[test]
    fn worktree_porcelain_preserves_paths_and_state_flags() {
        let trees = parse_worktrees(Path::new("."), b"worktree /tmp/main\0HEAD abc\0branch refs/heads/main\0\0worktree /tmp/space \xe4\xb8\xad\xe6\x96\x87\nline\0HEAD def\0detached\0locked maintenance\0prunable missing directory\0\0worktree /tmp/bare\0bare\0\0").unwrap();
        assert_eq!(trees.len(), 3);
        assert_eq!(trees[0].branch.as_deref(), Some("refs/heads/main"));
        assert_eq!(trees[1].path, PathBuf::from("/tmp/space 中文\nline"));
        assert!(trees[1].detached);
        assert_eq!(trees[1].locked.as_deref(), Some("maintenance"));
        assert_eq!(trees[1].prunable.as_deref(), Some("missing directory"));
        assert!(trees[2].bare);
        let remote = parse_worktrees(
            Path::new("ssh://user@example.test:2222/repo"),
            b"worktree /other/worktree\0branch refs/heads/feature\0\0",
        )
        .unwrap();
        assert!(crate::ssh_project::is_remote(&remote[0].path));
        assert_eq!(
            crate::ssh_project::Remote::from_path(&remote[0].path)
                .unwrap()
                .directory,
            "/other/worktree"
        );
    }

    #[tokio::test]
    async fn occupied_branches_open_worktrees_and_stale_occupancy_never_switches() {
        let main = init();
        commit(main.path(), "base");
        let parent = tempfile::tempdir().unwrap();
        let linked = parent.path().join("linked 中文 spaces");
        git(
            main.path(),
            &["worktree", "add", "-b", "feature", linked.to_str().unwrap()],
        );
        git(
            main.path(),
            &[
                "worktree",
                "lock",
                "--reason",
                "keep",
                linked.to_str().unwrap(),
            ],
        );
        std::fs::write(main.path().join("draft.txt"), "main-only").unwrap();
        std::fs::write(linked.join("draft.txt"), "linked-only").unwrap();
        let repo = repository(main.path()).await.unwrap().unwrap();
        let tree = repo
            .worktrees
            .iter()
            .find(|tree| tree.branch.as_deref() == Some("refs/heads/feature"))
            .unwrap();
        assert!(tree.locked.is_some());
        assert_eq!(
            select_branch(main.path(), "feature", Some(&tree.path))
                .await
                .unwrap(),
            BranchSelection::Worktree(tree.path.clone())
        );
        assert_eq!(
            select_worktree(main.path(), &tree.path).await.unwrap(),
            BranchSelection::Worktree(tree.path.clone())
        );
        assert!(select_worktree(main.path(), parent.path()).await.is_err());
        assert_eq!(
            git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
            "master"
        );
        assert_eq!(
            std::fs::read_to_string(linked.join("draft.txt")).unwrap(),
            "linked-only"
        );
        assert!(
            select_branch(main.path(), "feature", None)
                .await
                .unwrap_err()
                .contains("占用已变化")
        );
        assert_eq!(
            git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
            "master"
        );
        git(main.path(), &["branch", "free"]);
        assert!(
            select_branch(main.path(), "free", Some(&tree.path))
                .await
                .is_err()
        );
        assert_eq!(
            git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
            "master"
        );
        assert_eq!(
            select_branch(main.path(), "free", None).await.unwrap(),
            BranchSelection::Switched
        );
        assert_eq!(
            git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
            "free"
        );
    }
    fn git(root: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=GitGraph Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=disabled-hooks",
            ])
            .args(args)
            .output()
            .unwrap();
        text(output).unwrap()
    }
    fn init() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-b", "master"]);
        dir
    }
    fn commit(root: &Path, value: &str) {
        std::fs::write(root.join("file.txt"), value).unwrap();
        git(root, &["add", "file.txt"]);
        git(root, &["commit", "-m", value]);
    }

    #[tokio::test]
    async fn current_head_reads_branch_of_each_worktree() {
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(current_head(plain.path()).await.unwrap(), None);
        let repo = init();
        let root = repo.path();
        assert_eq!(current_head(root).await.unwrap().as_deref(), Some("master"));
        commit(root, "initial");
        let worktree = plain.path().join("feature");
        git(
            root,
            &[
                "worktree",
                "add",
                "-b",
                "feature/ui",
                worktree.to_str().unwrap(),
            ],
        );
        assert_eq!(
            current_head(&worktree).await.unwrap().as_deref(),
            Some("feature/ui")
        );
        assert_eq!(current_head(root).await.unwrap().as_deref(), Some("master"));
        git(&worktree, &["switch", "--detach"]);
        let short = git(&worktree, &["rev-parse", "--short", "HEAD"]);
        assert_eq!(
            current_head(&worktree).await.unwrap(),
            Some(format!("分离 HEAD · {short}"))
        );
    }

    #[tokio::test]
    async fn structured_files_and_historical_diff_handle_root_rename_delete_and_binary() {
        use gpui_glint::components::DiffLineKind;
        let dir = init();
        let root = dir.path();
        let original = "中文 [v1] file.txt";
        std::fs::write(root.join(original), "committed text\n").unwrap();
        git(root, &["add", "--", original]);
        git(root, &["commit", "-m", "Root commit\n\nDetails body"]);
        let id = git(root, &["rev-parse", "HEAD"]);
        let info = details(root, &id).await.unwrap();
        assert_eq!(info.id, id);
        assert!(info.parents.is_empty());
        assert_eq!(info.files[0].path, original);
        assert_eq!(info.files[0].additions, Some(1));
        assert!(info.message.contains("Details body"));
        let lines = file_diff(root, &id, original).await.unwrap();
        assert!(
            lines
                .iter()
                .any(|l| l.kind == DiffLineKind::Added && l.text.as_ref() == "committed text")
        );

        git(root, &["mv", "--", original, "renamed.txt"]);
        git(root, &["commit", "-m", "Rename"]);
        let renamed = git(root, &["rev-parse", "HEAD"]);
        let info = details(root, &renamed).await.unwrap();
        assert_eq!(info.files.len(), 2); // Explicit delete/add keeps exact paths without rename heuristics.
        std::fs::write(root.join("renamed.txt"), "uncommitted content").unwrap();
        let lines = file_diff(root, &renamed, "renamed.txt").await.unwrap();
        assert!(lines.iter().any(|l| l.text.as_ref() == "committed text"));
        assert!(!lines.iter().any(|l| l.text.contains("uncommitted")));
        assert!(
            file_diff(root, &renamed, original)
                .await
                .unwrap()
                .iter()
                .any(|l| l.kind == DiffLineKind::Deleted)
        );

        git(root, &["rm", "-f", "renamed.txt"]);
        git(root, &["commit", "-m", "Delete"]);
        let deleted = git(root, &["rev-parse", "HEAD"]);
        assert!(
            file_diff(root, &deleted, "renamed.txt")
                .await
                .unwrap()
                .iter()
                .any(|l| l.kind == DiffLineKind::Deleted)
        );

        std::fs::write(root.join("binary.dat"), [0, 1, 2, 3]).unwrap();
        git(root, &["add", "binary.dat"]);
        git(root, &["commit", "-m", "Binary"]);
        let binary = git(root, &["rev-parse", "HEAD"]);
        assert_eq!(
            details(root, &binary).await.unwrap().files[0].additions,
            None
        );
        assert!(
            file_diff(root, &binary, "binary.dat")
                .await
                .unwrap_err()
                .to_string()
                .contains("二进制")
        );
        assert!(file_diff(root, &binary, "unrelated.txt").await.is_err());
    }
    #[tokio::test]
    async fn merge_details_and_diff_compare_against_first_parent() {
        let dir = init();
        let root = dir.path();
        commit(root, "base");
        git(root, &["checkout", "-b", "feature"]);
        std::fs::write(root.join("feature.txt"), "feature\n").unwrap();
        git(root, &["add", "feature.txt"]);
        git(root, &["commit", "-m", "Feature file"]);
        git(root, &["checkout", "master"]);
        commit(root, "master update");
        git(
            root,
            &["merge", "--no-ff", "feature", "-m", "Merge feature"],
        );
        let id = git(root, &["rev-parse", "HEAD"]);
        let details = details(root, &id).await.unwrap();
        assert_eq!(details.parents.len(), 2);
        assert_eq!(
            details
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            vec!["feature.txt"]
        );
        assert!(
            !file_diff(root, &id, "feature.txt")
                .await
                .unwrap()
                .is_empty()
        );
    }
    #[tokio::test]
    async fn no_repository_unborn_detached_and_worktree_are_distinguished() {
        let plain = tempfile::tempdir().unwrap();
        assert!(repository(plain.path()).await.unwrap().is_none());
        let dir = init();
        let root = dir.path();
        assert_eq!(repository(root).await.unwrap().unwrap().current, "master");
        assert!(
            graph(root, "master".into())
                .await
                .unwrap()
                .commits
                .is_empty()
        );
        commit(root, "base");
        let worktree_parent = tempfile::tempdir().unwrap();
        let worktree = worktree_parent.path().join("linked");
        git(
            root,
            &[
                "worktree",
                "add",
                "-b",
                "linked",
                worktree.to_str().unwrap(),
                "master",
            ],
        );
        assert!(worktree.join(".git").is_file());
        assert_eq!(
            repository(&worktree).await.unwrap().unwrap().current,
            "linked"
        );
        git(root, &["checkout", "--detach"]);
        let detached = repository(root).await.unwrap().unwrap();
        assert!(detached.current.starts_with("分离 HEAD"));
        assert_eq!(
            select_worktree(&worktree, &detached.worktree)
                .await
                .unwrap(),
            BranchSelection::Worktree(detached.worktree)
        );
        assert!(
            !graph(root, "master".into())
                .await
                .unwrap()
                .commits
                .is_empty()
        );
    }
    #[tokio::test]
    async fn switch_refuses_conflicting_work_and_comparison_counts_both_sides() {
        let dir = init();
        let root = dir.path();
        commit(root, "base");
        git(root, &["branch", "feature"]);
        commit(root, "master-only");
        switch(root, "feature").await.unwrap();
        commit(root, "feature-only");
        let graph = graph(root, "master".into()).await.unwrap();
        let comparison = graph.comparison.unwrap();
        assert_eq!((comparison.current_count, comparison.target_count), (1, 1));
        assert_eq!(comparison.current_only[0].summary, "feature-only");
        assert_eq!(comparison.target_only[0].summary, "master-only");
        let detail = details(root, &comparison.current_only[0].id).await.unwrap();
        assert_eq!(detail.message, "feature-only");
        assert_eq!(detail.files[0].path, "file.txt");
        std::fs::write(root.join("file.txt"), "unsaved work").unwrap();
        let error = switch(root, "master").await.unwrap_err();
        assert!(error.contains("file.txt"));
        assert_eq!(repository(root).await.unwrap().unwrap().current, "feature");
        assert_eq!(
            std::fs::read_to_string(root.join("file.txt")).unwrap(),
            "unsaved work"
        );
        assert!(switch(root, "--discard-changes").await.is_err());
        assert!(
            super::graph(root, "missing".into())
                .await
                .unwrap()
                .comparison_error
                .is_some()
        );
    }

    #[tokio::test]
    async fn branch_file_comparison_includes_the_live_worktree_and_keeps_the_base_pinned() {
        let dir = init();
        let root = dir.path();
        let literal = "src [1].txt";
        std::fs::write(root.join(literal), "base content\n").unwrap();
        std::fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
        std::fs::write(root.join("gone.txt"), "old contents\n").unwrap();
        std::fs::write(root.join("same.txt"), "same contents\n").unwrap();
        git(
            root,
            &[
                "--literal-pathspecs",
                "add",
                literal,
                ".gitignore",
                "gone.txt",
                "same.txt",
            ],
        );
        commit(root, "base");
        git(root, &["checkout", "-b", "feature"]);
        commit(root, "temporary change");
        std::fs::write(root.join(literal), "head content\n").unwrap();
        git(root, &["--literal-pathspecs", "add", literal]);
        commit(root, "base");

        std::fs::write(root.join(literal), "worktree only\n").unwrap();
        std::fs::write(root.join("staged.txt"), "staged only\n").unwrap();
        std::fs::write(root.join("untracked.txt"), "untracked\n").unwrap();
        std::fs::write(root.join("ignored.txt"), "ignored\n").unwrap();
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        git(root, &["add", "staged.txt"]);
        git(root, &["rm", "--cached", "same.txt"]);

        let comparison = graph(root, "master".into())
            .await
            .unwrap()
            .comparison
            .unwrap();
        assert_eq!(comparison.current_count, 2);
        let files = comparison.file_changes.unwrap().unwrap();
        assert_eq!(
            files
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            ["gone.txt", literal, "staged.txt", "untracked.txt"]
        );
        assert!(files.untracked.contains("untracked.txt"));

        git(root, &["branch", "-f", "master", "HEAD"]);
        let text = |lines: Vec<DiffLine>| {
            lines
                .into_iter()
                .map(|line| line.text.to_string())
                .collect::<Vec<_>>()
        };
        let compare = |path: &'static str| branch_file_diff(root, &files.base, path);
        assert_eq!(
            text(compare(literal).await.unwrap()),
            ["base content", "worktree only"]
        );
        assert_eq!(text(compare("staged.txt").await.unwrap()), ["staged only"]);
        assert_eq!(text(compare("untracked.txt").await.unwrap()), ["untracked"]);
        assert_eq!(text(compare("gone.txt").await.unwrap()), ["old contents"]);
        std::fs::write(root.join(literal), "updated worktree\n").unwrap();
        assert_eq!(
            text(compare(literal).await.unwrap()),
            ["base content", "updated worktree"]
        );
    }

    #[tokio::test]
    async fn file_history_window_follows_renames_and_tracks_historical_paths() {
        let dir = init();
        let root = dir.path();
        std::fs::write(root.join("alpha.txt"), "v1\n").unwrap();
        git(root, &["add", "alpha.txt"]);
        commit(root, "add alpha");

        std::fs::write(root.join("other.txt"), "unrelated\n").unwrap();
        git(root, &["add", "other.txt"]);
        commit(root, "add other");

        git(root, &["mv", "alpha.txt", "beta.txt"]);
        commit(root, "rename alpha to beta");

        std::fs::write(root.join("beta.txt"), "v2\n").unwrap();
        git(root, &["add", "beta.txt"]);
        commit(root, "update beta");

        let abs_path = root.join("beta.txt").to_string_lossy().into_owned();
        let (data, paths) = file_history_window(root, &abs_path, 10).await.unwrap();
        assert_eq!(data.file_filter.as_deref(), Some("beta.txt"));
        assert!(!data.has_more);
        let summaries: Vec<&str> = data
            .commits
            .iter()
            .map(|commit| commit.summary.as_str())
            .collect();
        assert_eq!(
            summaries,
            vec!["update beta", "rename alpha to beta", "add alpha"]
        );
        assert_eq!(
            paths.get(&data.commits[0].id).map(String::as_str),
            Some("beta.txt")
        );
        assert_eq!(
            paths.get(&data.commits[2].id).map(String::as_str),
            Some("alpha.txt")
        );

        let diff = file_diff(
            root,
            &data.commits[2].id,
            paths.get(&data.commits[2].id).unwrap(),
        )
        .await
        .unwrap();
        assert!(diff.iter().any(|line| line.text.as_ref() == "v1"));
    }

    #[tokio::test]
    async fn stash_files_and_diff_cover_tracked_and_untracked_changes() {
        let dir = init();
        let root = dir.path();
        std::fs::write(root.join("tracked.txt"), "line1\nline2\n").unwrap();
        git(root, &["add", "tracked.txt"]);
        commit(root, "initial tracked");

        std::fs::write(root.join("tracked.txt"), "line1\nline2 updated\n").unwrap();
        std::fs::write(root.join("new_file.txt"), "brand new\n").unwrap();

        stash_push(root, Some("demo stash"), true).await.unwrap();

        let stashes = list_stashes(root).await.unwrap();
        assert_eq!(stashes.len(), 1);
        assert_eq!(stashes[0].reference, "stash@{0}");
        assert_eq!(stashes[0].message, "demo stash");

        let files = stash_files(root, "stash@{0}").await.unwrap();
        assert_eq!(files.len(), 2);
        let tracked = files
            .iter()
            .find(|file| file.path == "tracked.txt")
            .expect("tracked file should be listed in stash");
        assert!(!tracked.untracked);
        assert_eq!(tracked.additions, Some(1));
        assert_eq!(tracked.deletions, Some(1));

        let untracked = files
            .iter()
            .find(|file| file.path == "new_file.txt")
            .expect("untracked file should be listed in stash");
        assert!(untracked.untracked);

        let tracked_diff = stash_file_diff(root, "stash@{0}", "tracked.txt", false)
            .await
            .unwrap();
        assert!(tracked_diff.iter().any(|line| {
            line.kind == gpui_glint::components::DiffLineKind::Deleted
                && line.text.as_ref() == "line2"
        }));
        assert!(tracked_diff.iter().any(|line| {
            line.kind == gpui_glint::components::DiffLineKind::Added
                && line.text.as_ref() == "line2 updated"
        }));

        let untracked_diff = stash_file_diff(root, "stash@{0}", "new_file.txt", true)
            .await
            .unwrap();
        assert!(untracked_diff.iter().any(|line| {
            line.kind == gpui_glint::components::DiffLineKind::Added
                && line.text.as_ref() == "brand new"
        }));
    }

    #[tokio::test]
    async fn select_branch_reports_needs_stash_and_stash_and_switch_reapplies_changes() {
        let dir = init();
        let root = dir.path();
        std::fs::write(root.join("shared.txt"), "line1\nline2\nline3\n").unwrap();
        git(root, &["add", "shared.txt"]);
        git(root, &["commit", "-m", "base"]);

        git(root, &["checkout", "-b", "feature"]);
        std::fs::write(root.join("shared.txt"), "line1\nline2\nline3-feature\n").unwrap();
        git(root, &["add", "shared.txt"]);
        git(root, &["commit", "-m", "feature change"]);

        git(root, &["checkout", "master"]);
        // Modify a non-overlapping line on master plus add an untracked file.
        std::fs::write(root.join("shared.txt"), "line1-local\nline2\nline3\n").unwrap();
        std::fs::write(root.join("notes.txt"), "untracked note").unwrap();

        let selection = select_branch(root, "feature", None).await.unwrap();
        assert!(matches!(
            selection,
            BranchSelection::NeedsStash { ref branch, .. } if branch == "feature"
        ));
        assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "master");

        let outcome = stash_and_switch_branch(root, "feature").await.unwrap();
        assert_eq!(outcome, StashSwitchOutcome::SwitchedAndApplied);
        assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "feature");
        assert_eq!(
            std::fs::read_to_string(root.join("shared.txt")).unwrap(),
            "line1-local\nline2\nline3-feature\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "untracked note"
        );
        assert!(list_stashes(root).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn stash_and_switch_preserves_stash_when_reapply_conflicts() {
        let dir = init();
        let root = dir.path();
        commit(root, "base");

        git(root, &["checkout", "-b", "feature"]);
        commit(root, "feature-version");

        git(root, &["checkout", "master"]);
        std::fs::write(root.join("file.txt"), "local-edit").unwrap();

        let outcome = stash_and_switch_branch(root, "feature").await.unwrap();
        assert!(matches!(
            outcome,
            StashSwitchOutcome::SwitchedWithConflict(_)
        ));
        assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "feature");
        // git stash pop keeps the stash entry on conflict so user work is never lost.
        assert_eq!(list_stashes(root).await.unwrap().len(), 1);
    }
}
