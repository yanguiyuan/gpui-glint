use super::file_diff::compare_worktree_file;
use super::{git_path, repository, run, text};
use gpui_glint::components::{
    ChangeStatus, DiffLineKind, GitBranchFiles, GitCommit, GitCommitDetails, GitCommitFile,
    GitComparison, GitGraphData,
};
use std::{path::Path, process::Output};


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

async fn remote_branches(root: &Path) -> Result<Vec<String>, String> {
    let output = run(
        root,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname:strip=2)%09%(symref)",
            "refs/remotes/",
        ],
    )
    .await?;
    Ok(text(output)?
        .lines()
        .filter_map(|line| {
            let (name, symref) = line.split_once('\t').unwrap_or((line, ""));
            (symref.is_empty() && !name.is_empty()).then(|| name.to_owned())
        })
        .collect())
}

pub async fn graph_window(
    root: &Path,
    target: String,
    limit: usize,
) -> Result<GitGraphData, String> {
    let repo = repository(root)
        .await?
        .ok_or("当前项目尚未初始化 Git 仓库")?;
    let (head, current_user, remote_branches) = tokio::join!(
        run(root, &["rev-parse", "--verify", "HEAD^{commit}"]),
        current_user_name(root),
        remote_branches(root),
    );
    let head = head?;
    let remote_branches = remote_branches?;
    let mut data = GitGraphData {
        current_branch: repo.current,
        branches: repo.branches,
        remote_branches,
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
    let target_ref = if data.branches.contains(&target) {
        format!("refs/heads/{target}^{{commit}}")
    } else if data.remote_branches.contains(&target) {
        format!("refs/remotes/{target}^{{commit}}")
    } else {
        data.comparison_error = Some(format!("分支 {target} 不存在，请选择对比分支"));
        return Ok(data);
    };
    let target_id = text(run(root, &["rev-parse", "--verify", &target_ref]).await?)?;
    let range = format!("{target_id}...{head}");
    let counts = text(run(root, &["rev-list", "--left-right", "--count", &range]).await?)?;
    let counts = counts.split_whitespace().collect::<Vec<_>>();
    let merge_base_output = run(root, &["merge-base", &target_id, &head]).await?;
    let merge_base = if merge_base_output.status.success() {
        Some(text(merge_base_output)?)
    } else {
        None
    };
    let (file_changes, branch_changes) = match merge_base {
        Some(base) if base == target_id => {
            let full = branch_files(&repo.worktree, target_id.clone()).await;
            let branch = full.clone();
            (Some(full), Some(branch))
        }
        Some(base) => {
            let (full, branch) = tokio::join!(
                branch_files(&repo.worktree, target_id.clone()),
                branch_files(&repo.worktree, base),
            );
            (Some(full), Some(branch))
        }
        None => {
            let full = branch_files(&repo.worktree, target_id.clone()).await;
            (
                Some(full),
                Some(Err("当前分支与对比分支没有共同祖先提交".to_owned())),
            )
        }
    };
    data.comparison = Some(GitComparison {
        target_count: counts.first().and_then(|v| v.parse().ok()).unwrap_or(0),
        current_count: counts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
        current_only: log(root, &format!("{target_id}..{head}"), limit).await?.0,
        target_only: log(root, &format!("{head}..{target_id}"), limit).await?.0,
        file_changes,
        branch_changes,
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
    let (head, current_user, remote_branches) = tokio::join!(
        run(root, &["rev-parse", "--verify", "HEAD^{commit}"]),
        current_user_name(root),
        remote_branches(root),
    );
    let head = head?;
    let remote_branches = remote_branches?;
    let mut data = GitGraphData {
        current_branch: repo.current,
        branches: repo.branches,
        remote_branches,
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
    let (output, status_output) = if let Some(parent) = parents.first() {
        let numstat_args = [
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--numstat",
            "-z",
            parent,
            fields[0],
            "--",
        ];
        let status_args = [
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-status",
            "-z",
            parent,
            fields[0],
            "--",
        ];
        tokio::try_join!(run(root, &numstat_args), run(root, &status_args))?
    } else {
        let numstat_args = [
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
        ];
        let status_args = [
            "diff-tree",
            "--root",
            "--no-commit-id",
            "-r",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-status",
            "-z",
            fields[0],
            "--",
        ];
        tokio::try_join!(run(root, &numstat_args), run(root, &status_args))?
    };
    let statuses = parse_name_status(status_output).unwrap_or_default();
    let mut files = diff_stats(output)?;
    for file in &mut files {
        file.status = statuses.get(&file.path).copied();
    }
    Ok(GitCommitDetails {
        id: fields[0].into(),
        parents,
        author: fields[2].into(),
        authored_at: fields[3].into(),
        committer: fields[4].into(),
        committed_at: fields[5].into(),
        message: fields[6].trim().into(),
        files,
    })
}

pub(super) fn parse_name_status(
    output: Output,
) -> Result<std::collections::HashMap<String, ChangeStatus>, String> {
    if !output.status.success() {
        return Err(text(output).unwrap_err());
    }
    let raw = String::from_utf8(output.stdout).map_err(|_| "文件状态信息不是有效的 UTF-8")?;
    let mut tokens = raw.split('\0').filter(|s| !s.is_empty());
    let mut map = std::collections::HashMap::new();
    while let Some(code) = tokens.next() {
        let first = code.as_bytes().first().copied().unwrap_or_default();
        let (status, path) = match first {
            b'A' => (Some(ChangeStatus::Added), tokens.next()),
            b'D' => (Some(ChangeStatus::Deleted), tokens.next()),
            b'M' | b'T' => (Some(ChangeStatus::Modified), tokens.next()),
            b'U' => (Some(ChangeStatus::Conflict), tokens.next()),
            b'R' | b'C' => {
                // Rename/copy records emit old path followed by new path.
                let _old = tokens.next();
                let status = if first == b'R' {
                    ChangeStatus::Renamed
                } else {
                    ChangeStatus::Added
                };
                (Some(status), tokens.next())
            }
            _ => (None, tokens.next()),
        };
        if let (Some(status), Some(path)) = (status, path) {
            map.insert(path.to_owned(), status);
        }
    }
    Ok(map)
}

pub(super) fn diff_stats(output: Output) -> Result<Vec<GitCommitFile>, String> {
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
                status: None,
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
    let status_args = [
        "--no-optional-locks",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-relative",
        "--name-status",
        "-z",
        &base,
        "--",
    ];
    let (tracked, status_output, others) = tokio::try_join!(
        run(root, &diff_args),
        run(root, &status_args),
        run(root, &["ls-files", "--others", "--exclude-standard", "-z"]),
    )?;
    if !others.status.success() {
        return Err(text(others).unwrap_err());
    }
    let statuses = parse_name_status(status_output).unwrap_or_default();
    let mut files: std::collections::BTreeMap<_, _> = diff_stats(tracked)?
        .into_iter()
        .map(|mut file| {
            file.status = statuses.get(&file.path).copied();
            (file.path.clone(), file)
        })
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

