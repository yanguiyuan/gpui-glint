use super::{
    EAGER_STATS_LIMIT, FileStatus, Inventory, RepositoryStamp, Source, checked, file_stamp, git,
    repository_stamp,
};
use crate::change::Change;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn tree_git_statuses(
    root: &Path,
) -> Result<HashMap<String, gpui_glint::components::TreeGitStatus>, String> {
    use gpui_glint::components::TreeGitStatus;

    if crate::ssh_project::is_remote(root) {
        return Ok(HashMap::new());
    }
    let Ok(top) = checked(root, &["rev-parse", "--show-toplevel"]) else {
        return Ok(HashMap::new());
    };
    let Ok(top_str) = std::str::from_utf8(&top) else {
        return Ok(HashMap::new());
    };
    let repo_top = PathBuf::from(top_str.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let output = checked(
        &repo_top,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )?;

    let mut statuses = HashMap::<String, TreeGitStatus>::new();
    let merge = |map: &mut HashMap<String, TreeGitStatus>, path: &Path, status: TreeGitStatus| {
        let key = path.to_string_lossy().into_owned();
        map.entry(key)
            .and_modify(|existing| {
                if status.priority() > existing.priority() {
                    *existing = status;
                }
            })
            .or_insert(status);
    };

    let mut fields = output.split(|b| *b == 0);
    while let Some(record) = fields.next() {
        if record.len() < 4 || record[2] != b' ' {
            continue;
        }
        let x = record[0];
        let y = record[1];
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let _ = fields.next();
        }
        let Ok(raw_rel) = std::str::from_utf8(&record[3..]) else {
            continue;
        };
        let rel = raw_rel.trim_end_matches(['/', '\\']);
        if rel.is_empty() {
            continue;
        }
        let status = match (x, y) {
            (b'!', b'!') => TreeGitStatus::Ignored,
            (b'?', b'?') => TreeGitStatus::Untracked,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => TreeGitStatus::Conflict,
            _ if x == b'M' || y == b'M' => TreeGitStatus::Modified,
            _ if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') => TreeGitStatus::Renamed,
            _ if x == b'A' || y == b'A' => TreeGitStatus::Added,
            _ if x == b'D' || y == b'D' => TreeGitStatus::Deleted,
            _ => TreeGitStatus::Modified,
        };

        let abs_canon = repo_top.join(rel);
        let Ok(rel_to_view) = abs_canon.strip_prefix(&canon_root) else {
            continue;
        };
        if rel_to_view.as_os_str().is_empty() {
            continue;
        }
        let display_path = root.join(rel_to_view);
        merge(&mut statuses, &display_path, status);
        if status != TreeGitStatus::Ignored {
            let mut parent = display_path.parent();
            while let Some(dir) = parent {
                if dir == root || !dir.starts_with(root) {
                    break;
                }
                merge(&mut statuses, dir, status);
                parent = dir.parent();
            }
        }
    }
    Ok(statuses)
}

fn repo_root(root: &Path) -> Result<PathBuf, String> {
    if root.join(".git").exists() {
        return root.canonicalize().map_err(|e| e.to_string());
    }
    let top = checked(root, &["rev-parse", "--show-toplevel"])?;
    PathBuf::from(
        std::str::from_utf8(&top)
            .map_err(|_| "Git 路径不是 UTF-8")?
            .trim_end_matches(['\r', '\n']),
    )
    .canonicalize()
    .map_err(|e| e.to_string())
}

pub fn inventory(root: &Path) -> Result<Inventory, String> {
    let root = repo_root(root)?;
    let stamp = repository_stamp(&root);
    let status = checked(
        &root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let mut inventory = parse_inventory(root, None, &status)?;
    inventory.stamp = stamp;
    Ok(inventory)
}

/// Fast path-scoped status lookup for a single file when opening a worktree diff
/// without a warm `ChangeSnapshot` cache.
pub fn source_for_path(root: &Path, target: &Path) -> Result<Option<Source>, String> {
    let repo = repo_root(root)?;
    let rel = target
        .strip_prefix(&repo)
        .or_else(|_| target.strip_prefix(root))
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty());
    let Some(rel) = rel else {
        return Ok(None);
    };
    let status = checked(
        &repo,
        &[
            "--literal-pathspecs",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--",
            &rel,
        ],
    )?;
    let inv = parse_inventory(repo, None, &status)?;
    Ok(inv.sources.into_values().next())
}

fn remove_untracked_file(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path.strip_prefix(root).map_err(|_| "文件不在当前仓库内")?;
    if relative
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("文件路径无效".into());
    }
    let parent = path
        .parent()
        .ok_or("文件路径无效")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !parent.starts_with(root) {
        return Err("文件不在当前仓库内".into());
    }
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if metadata.is_dir() {
        return Err("仅支持删除文件".into());
    }
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

/// Recheck Git immediately before removing a single untracked file.
pub fn delete_untracked(source: &Source) -> Result<(), String> {
    let fresh = inventory(&source.root)?;
    let current = fresh
        .sources
        .get(&source.path)
        .ok_or("文件状态已变化，请刷新后重试")?;
    if current.status != FileStatus::Untracked || !current.untracked || current.staged {
        return Err("文件已被 Git 跟踪或暂存，已取消删除".into());
    }
    remove_untracked_file(&source.root, &source.path)
}

/// Discard both index and worktree changes for this tracked path (including rename pairs).
pub fn discard_tracked(source: &Source) -> Result<(), String> {
    let fresh = inventory(&source.root)?;
    let current = fresh
        .sources
        .get(&source.path)
        .ok_or("文件状态已变化，请刷新后重试")?;
    if current.untracked || !current.same_version(source) || fresh.head != source.head {
        return Err("文件或 HEAD 已变化，请刷新后重新确认撤销".into());
    }
    if current.old_path != current.label
        && fresh
            .sources
            .get(&current.root.join(&current.old_path))
            .is_some_and(|other| other.untracked)
    {
        return Err("重命名前的路径存在未跟踪文件，已取消撤销".into());
    }
    let mut args = vec!["--literal-pathspecs"];
    if let Some(head) = fresh.head.as_deref() {
        args.extend([
            "restore",
            "--source",
            head,
            "--staged",
            "--worktree",
            "--",
            &current.label,
        ]);
        if current.old_path != current.label {
            args.push(&current.old_path);
        }
    } else {
        // An unborn branch has an empty baseline; discarding a staged addition removes it.
        args.extend(["rm", "--force", "--", &current.label]);
    }
    checked(&source.root, &args).map(|_| ())
}

/// Discard all tracked and untracked changes under a repository-relative directory.
pub fn discard_directory(root: &Path, directory: &str, sources: &[Source]) -> Result<(), String> {
    let fresh = inventory(root)?;
    if sources.first().is_some_and(|s| fresh.head != s.head) {
        return Err("HEAD 已变化，请刷新后重新确认撤销".into());
    }
    let targets: Vec<&Source> = fresh
        .sources
        .values()
        .filter(|source| {
            source.label == directory
                || source
                    .label
                    .strip_prefix(directory)
                    .is_some_and(|suffix| suffix.starts_with('/'))
        })
        .collect();
    if targets.is_empty() {
        return Ok(());
    }
    let mut tracked_paths: Vec<&str> = Vec::new();
    let mut untracked_paths: Vec<&Path> = Vec::new();
    for current in targets {
        if current.untracked {
            if current.status == FileStatus::Untracked && !current.staged {
                untracked_paths.push(&current.path);
            }
            continue;
        }
        if current.old_path != current.label
            && fresh
                .sources
                .get(&current.root.join(&current.old_path))
                .is_some_and(|other| other.untracked)
        {
            return Err("重命名前的路径存在未跟踪文件，已取消撤销".into());
        }
        tracked_paths.push(&current.label);
        if current.old_path != current.label {
            tracked_paths.push(&current.old_path);
        }
    }
    for chunk in tracked_paths.chunks(100) {
        let mut args = vec!["--literal-pathspecs"];
        if let Some(head) = fresh.head.as_deref() {
            args.extend(["restore", "--source", head, "--staged", "--worktree", "--"]);
        } else {
            args.extend(["rm", "--force", "--"]);
        }
        args.extend_from_slice(chunk);
        checked(root, &args)?;
    }
    for path in untracked_paths {
        remove_untracked_file(root, path)?;
    }
    Ok(())
}

fn parse_inventory(
    root: PathBuf,
    head: Option<String>,
    status: &[u8],
) -> Result<Inventory, String> {
    let mut result = Inventory {
        branch: None,
        root: root.clone(),
        head: head.clone(),
        files: Vec::new(),
        sources: HashMap::new(),
        conflict_labels: Vec::new(),
        conflict_versions: Vec::new(),
        stamp: None,
    };
    let mut fields = status.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        let (status, label, old_path) = match field.first() {
            Some(b'#') => {
                if let Some(oid) = field.strip_prefix(b"# branch.oid ") {
                    if oid != b"(initial)" && !oid.is_empty() {
                        result.head = Some(String::from_utf8_lossy(oid).into_owned());
                    }
                } else if let Some(branch) = field.strip_prefix(b"# branch.head ") {
                    let branch = String::from_utf8_lossy(branch);
                    result.branch = Some(if branch == "(detached)" {
                        format!(
                            "游离 HEAD · {}",
                            result
                                .head
                                .as_deref()
                                .unwrap_or("")
                                .chars()
                                .take(8)
                                .collect::<String>()
                        )
                    } else {
                        branch.into_owned()
                    });
                }
                continue;
            }
            Some(b'!') => continue,
            Some(b'?') => (
                b"??".as_slice(),
                std::str::from_utf8(field.get(2..).ok_or("Git 状态格式无效")?)
                    .map_err(|_| "文件名不是 UTF-8")?,
                None,
            ),
            Some(b'1' | b'2' | b'u') => {
                let count = match field[0] {
                    b'1' => 9,
                    b'2' => 10,
                    _ => 11,
                };
                let parts: Vec<_> = field.splitn(count, |byte| *byte == b' ').collect();
                if parts.len() != count || parts[1].len() != 2 {
                    return Err("Git 状态格式无效".into());
                }
                let label =
                    std::str::from_utf8(parts[count - 1]).map_err(|_| "文件名不是 UTF-8")?;
                let old = if field[0] == b'2' {
                    Some(
                        std::str::from_utf8(fields.next().ok_or("重命名记录不完整")?)
                            .map_err(|_| "文件名不是 UTF-8")?,
                    )
                } else {
                    None
                };
                if field[0] == b'u' {
                    result.conflict_labels.push(label.into());
                    result
                        .conflict_versions
                        .push((field.to_vec(), file_stamp(&root.join(label))));
                    continue;
                }
                (parts[1], label, old)
            }
            _ => return Err("Git 状态格式无效".into()),
        };
        let normalized = [
            if status[0] == b'.' { b' ' } else { status[0] },
            if status[1] == b'.' { b' ' } else { status[1] },
        ];
        let status = normalized.as_slice();
        let old_path = old_path.unwrap_or(label);
        let stats = None;
        let path = root.join(label);
        // Empty placeholders deliberately never compute a diff or retain file content.
        result.files.push(Change::preview(
            path.clone(),
            label.into(),
            None,
            Arc::from(""),
            Some(stats.unwrap_or_default()),
        ));
        result.sources.insert(
            path.clone(),
            Source {
                root: root.clone(),
                version: (field.to_vec(), file_stamp(&path)),
                path,
                label: label.into(),
                old_path: old_path.into(),
                head: result.head.clone(),
                stats,
                stats_ready: false,
                status: FileStatus::from_status(status),
                untracked: status == b"??",
                staged_status: FileStatus::from_status(&status[..1]),
                unstaged_status: if status == b"??" {
                    FileStatus::Untracked
                } else {
                    FileStatus::from_status(&status[1..2])
                },
                staged: status[0] != b' ' && status[0] != b'?',
                unstaged: status[1] != b' ' || status == b"??",
                layer: None,
                staged_stats: None,
                unstaged_stats: None,
            },
        );
    }
    Ok(result)
}

#[cfg(test)]
pub fn statistics(
    root: &Path,
    head: Option<&str>,
) -> Result<HashMap<String, (usize, usize)>, String> {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--numstat",
        "-z",
    ];
    if let Some(head) = head {
        args.push(head);
    } else {
        args.push("--cached");
    }
    args.push("--");
    let stats = checked(&root, &args)?;
    let mut counts = HashMap::new();
    for record in stats.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let text = std::str::from_utf8(record).map_err(|_| "Git 文件名不是 UTF-8")?;
        let mut fields = text.splitn(3, '\t');
        let added = fields.next().and_then(|s| s.parse::<usize>().ok());
        let removed = fields.next().and_then(|s| s.parse::<usize>().ok());
        let path = fields.next().ok_or("Git 统计格式无效")?;
        if let (Some(added), Some(removed)) = (added, removed) {
            counts.insert(path.to_owned(), (added, removed));
        }
    }
    Ok(counts)
}

#[cfg(test)]
pub fn layer_statistics(
    root: &Path,
) -> Result<
    (
        HashMap<String, (usize, usize)>,
        HashMap<String, (usize, usize)>,
    ),
    String,
> {
    scoped_statistics(root, &[])
}

fn path_batches(paths: &[String]) -> Vec<Vec<&str>> {
    let mut batches = vec![Vec::new()];
    let mut length = 0;
    for path in paths {
        // Windows command lines have a finite UTF-16 budget. Leave room for
        // quoting and Git arguments, including filenames containing quotes.
        let cost = path.encode_utf16().count() * 2 + 4;
        if length + cost > 12_000 && !batches.last().unwrap().is_empty() {
            batches.push(Vec::new());
            length = 0;
        }
        batches.last_mut().unwrap().push(path.as_str());
        length += cost;
    }
    batches
}

pub fn scoped_statistics(
    root: &Path,
    paths: &[String],
) -> Result<
    (
        HashMap<String, (usize, usize)>,
        HashMap<String, (usize, usize)>,
    ),
    String,
> {
    fn read(
        root: &Path,
        paths: &[String],
        staged: bool,
    ) -> Result<HashMap<String, (usize, usize)>, String> {
        let mut counts = HashMap::new();
        for batch in path_batches(paths) {
            let mut args = vec![
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--numstat",
                "-z",
            ];
            if staged {
                args.push("--cached");
            }
            args.push("--");
            args.extend(batch);
            let bytes = checked(root, &args)?;
            for record in bytes.split(|b| *b == 0).filter(|r| !r.is_empty()) {
                let text = std::str::from_utf8(record).map_err(|_| "Git 文件名不是 UTF-8")?;
                let mut fields = text.splitn(3, '\t');
                let added = fields.next().and_then(|s| s.parse().ok());
                let removed = fields.next().and_then(|s| s.parse().ok());
                let path = fields.next().ok_or("Git 统计格式无效")?;
                if let (Some(a), Some(r)) = (added, removed) {
                    counts.insert(path.to_owned(), (a, r));
                }
            }
        }
        Ok(counts)
    }
    Ok((read(root, paths, true)?, read(root, paths, false)?))
}

pub struct StageUpdate {
    pub before_stamp: Option<RepositoryStamp>,
    pub affected: std::collections::HashSet<PathBuf>,
    pub inventory: Inventory,
}

fn scoped_inventory(sources: &[Source], head: Option<String>) -> Result<Inventory, String> {
    let first = sources.first().ok_or("未选择文件")?;
    let stamp = repository_stamp(&first.root);
    let mut status = Vec::new();
    // Keep each rename pair in one query so Git can recognize the rename.
    let mut batch = Vec::<String>::new();
    let mut length = 0;
    let read = |paths: &[String], bytes: &mut Vec<u8>| -> Result<(), String> {
        let mut args = vec![
            "--literal-pathspecs",
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        bytes.extend(checked(&first.root, &args)?);
        Ok(())
    };
    if sources.iter().any(|source| source.root != first.root) {
        return Err("文件不在同一仓库".into());
    }
    if sources.len() > EAGER_STATS_LIMIT {
        read(&[], &mut status)?;
    } else {
        for source in sources {
            let cost =
                (source.label.encode_utf16().count() + source.old_path.encode_utf16().count()) * 2
                    + 8;
            if length + cost > 12_000 && !batch.is_empty() {
                read(&batch, &mut status)?;
                batch.clear();
                length = 0;
            }
            batch.push(source.label.clone());
            if source.old_path != source.label {
                batch.push(source.old_path.clone());
            }
            length += cost;
        }
        if !batch.is_empty() {
            read(&batch, &mut status)?;
        }
    }
    let mut inventory = parse_inventory(first.root.clone(), head, &status)?;
    let allowed: std::collections::HashSet<_> =
        sources.iter().flat_map(Source::affected_paths).collect();
    inventory.sources.retain(|path, source| {
        allowed.contains(path) || allowed.contains(&source.root.join(&source.old_path))
    });
    let mut seen = std::collections::HashSet::new();
    inventory.files.retain(|file| {
        inventory.sources.contains_key(&file.path) && seen.insert(file.path.clone())
    });
    inventory.stamp = stamp;
    Ok(inventory)
}

/// Explicit file/group checkbox action. Paths are NUL-delimited on stdin so
/// large groups and names containing pathspec metacharacters remain literal.
#[cfg(test)]
pub fn set_staged(sources: &[Source], staged: bool) -> Result<(), String> {
    stage_and_refresh(sources, staged).map(|_| ())
}

pub fn stage_and_refresh(sources: &[Source], staged: bool) -> Result<StageUpdate, String> {
    use std::io::Write;
    use std::process::Stdio;
    let first = sources.first().ok_or("未选择文件")?;
    let head = git(&first.root, &["rev-parse", "--verify", "HEAD"])?;
    let head = head
        .status
        .success()
        .then(|| String::from_utf8_lossy(&head.stdout).trim().to_owned());
    let fresh = scoped_inventory(sources, head.clone())?;
    let mut paths = std::collections::BTreeSet::new();
    for source in sources {
        if source.root != first.root
            || fresh
                .sources
                .get(&source.path)
                .is_none_or(|current| current.old_path != source.old_path)
        {
            return Err("Git 文件状态已变化，请刷新后重试".into());
        }
        paths.insert(source.label.clone());
        if !staged && source.old_path != source.label {
            paths.insert(source.old_path.clone());
        }
    }
    let mut command = crate::child_process::command("git");
    command
        .current_dir(&first.root)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    if staged {
        command.args(["add"]);
    } else if fresh.head.is_some() {
        command.args(["reset", "--quiet", "HEAD"]);
    } else {
        command.args(["rm", "--cached", "--force", "--quiet"]);
    }
    command.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("无法打开 Git 输入")?;
    let write_result = paths.iter().try_for_each(|path| {
        input
            .write_all(path.as_bytes())
            .and_then(|_| input.write_all(&[0]))
    });
    drop(input);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    write_result.map_err(|e| e.to_string())?;
    let mut inventory = scoped_inventory(sources, head)?;
    let mut affected = std::collections::HashSet::new();
    let mut labels = std::collections::BTreeSet::new();
    for source in sources
        .iter()
        .chain(fresh.sources.values())
        .chain(inventory.sources.values())
    {
        affected.insert(source.path.clone());
        affected.insert(source.root.join(&source.old_path));
        labels.insert(source.label.clone());
        labels.insert(source.old_path.clone());
    }
    // Counts are optional; a failed statistic must not hide a successful index update.
    let eager = sources.len() <= EAGER_STATS_LIMIT;
    let counts = eager
        .then(|| scoped_statistics(&first.root, &labels.into_iter().collect::<Vec<_>>()).ok())
        .flatten();
    let stats_ready = counts.is_some();
    let (staged_counts, unstaged_counts) = counts.unwrap_or_default();
    for source in inventory.sources.values_mut() {
        source.stats_ready = stats_ready;
        source.staged_stats = (source.old_path == source.label)
            .then(|| staged_counts.get(&source.label).copied())
            .flatten();
        source.unstaged_stats = unstaged_counts.get(&source.label).copied();
    }
    Ok(StageUpdate {
        before_stamp: fresh.stamp,
        affected,
        inventory,
    })
}


#[cfg(test)]
pub fn apply_statistics(
    files: &mut [Change],
    sources: &mut HashMap<PathBuf, Source>,
    counts: &HashMap<String, (usize, usize)>,
) {
    for file in files {
        if let Some(source) = sources.get_mut(&file.path) {
            source.stats = if source.old_path == source.label {
                counts.get(&source.label).copied()
            } else {
                None
            };
            if let Some((added, removed)) = source.stats {
                file.added = added;
                file.removed = removed;
            }
        }
    }
}

