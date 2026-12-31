use super::file_diff::blob;
use super::history::diff_stats;
use super::{repository, run, text};
use crate::workspace_diff::LoadError;
use gpui_glint::components::{DiffLine, diff_lines};
use std::path::Path;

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
