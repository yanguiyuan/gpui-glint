//! Pluggable Git history loader trait and default local `git` CLI backend.

use crate::components::{
    ChangeStatus, GitBranchFiles, GitCommit, GitCommitDetails, GitCommitFile, GitComparison,
    GitGraphData,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::process::Output;

/// Default number of commits requested per page before offering "Load more".
pub const DEFAULT_HISTORY_PAGE_SIZE: usize = 100;

/// Boxed `Send` future returned by [`GitHistoryLoader`] methods.
pub type GitHistoryFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;

/// Query parameters passed to [`GitHistoryLoader::load_history`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHistoryQuery {
    pub root: PathBuf,
    pub compare_branch: String,
    pub limit: usize,
    pub file_filter: Option<String>,
}

/// Result returned by [`GitHistoryLoader::load_history`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitHistoryLoadResult {
    pub data: GitGraphData,
    /// Maps commit hash to the repository-relative path at that commit when
    /// `file_filter` is set (tracking renames via `--follow`).
    pub file_paths: HashMap<String, String>,
}

/// Pluggable data source for [`super::GitHistoryPanel`].
///
/// The default [`LocalGitHistoryLoader`] runs local `git` CLI commands. Hosts
/// with custom transports (e.g. SSH remotes or in-memory fixtures) can supply
/// their own implementation.
pub trait GitHistoryLoader: Send + Sync + 'static {
    fn load_history(&self, query: GitHistoryQuery) -> GitHistoryFuture<GitHistoryLoadResult>;

    fn load_commit_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> GitHistoryFuture<GitCommitDetails>;
}

const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ad%x1f%s%x1f%D";
const FILE_HISTORY_FORMAT: &str = "--format=%x1e%H%x1f%P%x1f%an%x1f%ad%x1f%s%x1f%D%x1e";

#[derive(Clone, Debug, PartialEq, Eq)]
struct LocalRepository {
    worktree: PathBuf,
    current_branch: String,
    branches: Vec<String>,
}

/// Default [`GitHistoryLoader`] backed by local `git` subprocesses.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalGitHistoryLoader;

impl GitHistoryLoader for LocalGitHistoryLoader {
    fn load_history(&self, query: GitHistoryQuery) -> GitHistoryFuture<GitHistoryLoadResult> {
        Box::pin(async move {
            let root = query.root;
            let limit = query.limit.max(1);
            match query.file_filter {
                Some(path) => load_file_history(&root, &path, limit),
                None => load_graph_window(&root, &query.compare_branch, limit).map(|data| {
                    GitHistoryLoadResult {
                        data,
                        file_paths: HashMap::new(),
                    }
                }),
            }
        })
    }

    fn load_commit_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> GitHistoryFuture<GitCommitDetails> {
        Box::pin(async move { load_commit_details_sync(&root, &commit_id) })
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

fn discover_repository(root: &Path) -> Result<Option<LocalRepository>, String> {
    let top = run_git(root, &["rev-parse", "--show-toplevel"])?;
    if !top.status.success() {
        return Ok(None);
    }
    let worktree_raw = output_text(top)?;
    let worktree_path = PathBuf::from(&worktree_raw);
    let canonical = std::fs::canonicalize(&worktree_path).unwrap_or(worktree_path);
    let worktree = crate::paths::normalize_path_buf(canonical);

    let current_branch = {
        let sym = run_git(&worktree, &["symbolic-ref", "--short", "HEAD"])?;
        if sym.status.success() {
            output_text(sym)?
        } else {
            let short = run_git(&worktree, &["rev-parse", "--short", "HEAD"])?;
            if short.status.success() {
                output_text(short)?
            } else {
                "HEAD".to_owned()
            }
        }
    };

    let branches_out = run_git(
        &worktree,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname:strip=2)",
            "refs/heads/",
        ],
    )?;
    let branches = output_text(branches_out)?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();

    Ok(Some(LocalRepository {
        worktree,
        current_branch,
        branches,
    }))
}

fn current_user_name(root: &Path) -> Option<String> {
    let output = run_git(root, &["config", "--get", "user.name"]).ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn remote_branches(root: &Path) -> Result<Vec<String>, String> {
    let output = run_git(
        root,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname:strip=2)%09%(symref)",
            "refs/remotes/",
        ],
    )?;
    Ok(output_text(output)?
        .lines()
        .filter_map(|line| {
            let (name, symref) = line.split_once('\t').unwrap_or((line, ""));
            let name = name.trim();
            (symref.trim().is_empty() && !name.is_empty()).then(|| name.to_owned())
        })
        .collect())
}

pub(super) fn parse_commit_header(line: &str) -> Option<GitCommit> {
    let fields = line.splitn(6, '\x1f').collect::<Vec<_>>();
    if fields.len() != 6 || fields[0].trim().is_empty() {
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

pub(super) fn parse_file_history(
    source: &str,
    fallback_path: &str,
) -> (Vec<GitCommit>, HashMap<String, String>) {
    let mut commits = Vec::new();
    let mut paths = HashMap::new();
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
        commits.push(commit);
    }
    (commits, paths)
}

pub(super) fn parse_name_status(output: Output) -> Result<HashMap<String, ChangeStatus>, String> {
    if !output.status.success() {
        return Err(output_text(output).unwrap_err());
    }
    let raw = String::from_utf8(output.stdout).map_err(|_| "文件状态信息不是有效的 UTF-8")?;
    let mut tokens = raw.split('\0').filter(|s| !s.is_empty());
    let mut map = HashMap::new();
    while let Some(code) = tokens.next() {
        let first = code.as_bytes().first().copied().unwrap_or_default();
        let (status, path) = match first {
            b'A' => (Some(ChangeStatus::Added), tokens.next()),
            b'D' => (Some(ChangeStatus::Deleted), tokens.next()),
            b'M' | b'T' => (Some(ChangeStatus::Modified), tokens.next()),
            b'U' => (Some(ChangeStatus::Conflict), tokens.next()),
            b'R' | b'C' => {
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

pub(super) fn parse_diff_stats(output: Output) -> Result<Vec<GitCommitFile>, String> {
    if !output.status.success() {
        return Err(output_text(output).unwrap_err());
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

fn repo_relative_path(worktree: &Path, path: &str) -> Result<String, String> {
    let input = Path::new(path);
    let relative = if input.is_absolute() {
        let canonical = std::fs::canonicalize(input).unwrap_or_else(|_| input.to_path_buf());
        let normalized = crate::paths::normalize_path_buf(canonical);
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
            Component::Normal(part) => Ok(part.to_string_lossy().into_owned()),
            _ => Err("无效的仓库文件路径".to_owned()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.is_empty() {
        return Err("无效的仓库文件路径".to_owned());
    }
    Ok(parts.join("/"))
}

fn git_log(root: &Path, revision: &str, limit: usize) -> Result<(Vec<GitCommit>, bool), String> {
    let limit = limit.max(1);
    let max_count = format!("--max-count={}", limit + 1);
    let mut args = vec![
        "log",
        "--topo-order",
        max_count.as_str(),
        "--date=short",
        LOG_FORMAT,
        revision,
    ];
    if revision == "--all" {
        args.push("HEAD");
    }
    args.push("--");
    let text = output_text(run_git(root, &args)?)?;
    let mut commits: Vec<GitCommit> = text.lines().filter_map(parse_commit_header).collect();
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok((commits, has_more))
}

fn load_branch_files(root: &Path, base: String) -> Result<GitBranchFiles, String> {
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
    let tracked = run_git(root, &diff_args)?;
    let status_output = run_git(root, &status_args)?;
    let others = run_git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    if !others.status.success() {
        return Err(output_text(others).unwrap_err());
    }
    let statuses = parse_name_status(status_output).unwrap_or_default();
    let mut files: BTreeMap<String, GitCommitFile> = parse_diff_stats(tracked)?
        .into_iter()
        .map(|mut file| {
            file.status = statuses.get(&file.path).copied();
            (file.path.clone(), file)
        })
        .collect();
    let mut untracked = BTreeSet::new();
    let others = String::from_utf8(others.stdout).map_err(|_| "未跟踪文件名不是有效的 UTF-8")?;
    for path in others
        .split_terminator('\0')
        .filter(|path| !path.ends_with('/'))
    {
        untracked.insert(path.to_owned());
        files.entry(path.to_owned()).or_insert_with(|| GitCommitFile {
            path: path.to_owned(),
            ..Default::default()
        });
    }
    Ok(GitBranchFiles {
        base,
        files: files.into_values().collect(),
        untracked,
    })
}

fn load_graph_window(root: &Path, target: &str, limit: usize) -> Result<GitGraphData, String> {
    let repo = discover_repository(root)?.ok_or("当前项目尚未初始化 Git 仓库")?;
    let head = run_git(&repo.worktree, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let current_user = current_user_name(&repo.worktree);
    let remote = remote_branches(&repo.worktree)?;
    let mut data = GitGraphData {
        current_branch: repo.current_branch,
        branches: repo.branches,
        remote_branches: remote,
        compare_branch: target.to_owned(),
        current_user,
        ..Default::default()
    };
    if !head.status.success() {
        return Ok(data);
    }
    let head_id = output_text(head)?;
    let (commits, has_more) = git_log(&repo.worktree, "--all", limit)?;
    data.commits = commits;
    data.has_more = has_more;

    let target_ref = if data.branches.iter().any(|b| b == target) {
        format!("refs/heads/{target}^{{commit}}")
    } else if data.remote_branches.iter().any(|b| b == target) {
        format!("refs/remotes/{target}^{{commit}}")
    } else {
        data.comparison_error = Some(format!("分支 {target} 不存在，请选择对比分支"));
        return Ok(data);
    };

    let target_id = output_text(run_git(&repo.worktree, &["rev-parse", "--verify", &target_ref])?)?;
    let range = format!("{target_id}...{head_id}");
    let counts_text = output_text(run_git(
        &repo.worktree,
        &["rev-list", "--left-right", "--count", &range],
    )?)?;
    let counts: Vec<&str> = counts_text.split_whitespace().collect();
    let merge_base_output = run_git(&repo.worktree, &["merge-base", &target_id, &head_id])?;
    let merge_base = if merge_base_output.status.success() {
        Some(output_text(merge_base_output)?)
    } else {
        None
    };

    let (file_changes, branch_changes) = match merge_base {
        Some(base) if base == target_id => {
            let full = load_branch_files(&repo.worktree, target_id.clone());
            let branch = full.clone();
            (Some(full), Some(branch))
        }
        Some(base) => {
            let full = load_branch_files(&repo.worktree, target_id.clone());
            let branch = load_branch_files(&repo.worktree, base);
            (Some(full), Some(branch))
        }
        None => {
            let full = load_branch_files(&repo.worktree, target_id.clone());
            (
                Some(full),
                Some(Err("当前分支与对比分支没有共同祖先提交".to_owned())),
            )
        }
    };

    let current_only = git_log(&repo.worktree, &format!("{target_id}..{head_id}"), limit)?.0;
    let target_only = git_log(&repo.worktree, &format!("{head_id}..{target_id}"), limit)?.0;
    data.comparison = Some(GitComparison {
        target_count: counts.first().and_then(|v| v.parse().ok()).unwrap_or(0),
        current_count: counts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
        current_only,
        target_only,
        file_changes,
        branch_changes,
    });
    Ok(data)
}

fn load_file_history(root: &Path, path: &str, limit: usize) -> Result<GitHistoryLoadResult, String> {
    let repo = discover_repository(root)?.ok_or("当前项目尚未初始化 Git 仓库")?;
    let rel_path = repo_relative_path(&repo.worktree, path)?;
    let head = run_git(&repo.worktree, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let current_user = current_user_name(&repo.worktree);
    let remote = remote_branches(&repo.worktree)?;
    let mut data = GitGraphData {
        current_branch: repo.current_branch,
        branches: repo.branches,
        remote_branches: remote,
        file_filter: Some(rel_path.clone()),
        current_user,
        ..Default::default()
    };
    if !head.status.success() {
        return Ok(GitHistoryLoadResult {
            data,
            file_paths: HashMap::new(),
        });
    }
    let limit = limit.max(1);
    let max_count = format!("--max-count={}", limit + 1);
    let output = output_text(run_git(
        &repo.worktree,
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
    )?)?;
    let (mut commits, mut file_paths) = parse_file_history(&output, &rel_path);
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    let kept: HashSet<&str> = commits.iter().map(|c| c.id.as_str()).collect();
    file_paths.retain(|id, _| kept.contains(id.as_str()));
    data.commits = commits;
    data.has_more = has_more;
    Ok(GitHistoryLoadResult { data, file_paths })
}

fn load_commit_details_sync(root: &Path, id: &str) -> Result<GitCommitDetails, String> {
    if id.len() < 7 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("无效的提交标识".into());
    }
    let metadata = output_text(run_git(
        root,
        &[
            "show",
            "-s",
            "--format=%H%x00%P%x00%an%x00%aI%x00%cn%x00%cI%x00%B",
            id,
            "--",
        ],
    )?)?;
    let fields: Vec<&str> = metadata.splitn(7, '\0').collect();
    if fields.len() != 7 {
        return Err("提交信息格式无效".into());
    }
    let parents: Vec<String> = fields[1]
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let (numstat_out, status_out) = if let Some(parent) = parents.first() {
        let numstat = run_git(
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
        )?;
        let status = run_git(
            root,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-status",
                "-z",
                parent,
                fields[0],
                "--",
            ],
        )?;
        (numstat, status)
    } else {
        let numstat = run_git(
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
        )?;
        let status = run_git(
            root,
            &[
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
            ],
        )?;
        (numstat, status)
    };
    let statuses = parse_name_status(status_out).unwrap_or_default();
    let mut files = parse_diff_stats(numstat_out)?;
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
