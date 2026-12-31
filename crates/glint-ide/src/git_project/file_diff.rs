use super::history::details;
use super::{git_path, run, text};
use crate::workspace_diff::LoadError;
use gpui_glint::components::{DiffLine, diff_lines};
use std::path::Path;

pub(super) async fn blob(root: &Path, revision: Option<&str>, path: &str) -> Result<String, LoadError> {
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
    if !crate::ssh_project::is_remote(root) {
        return local_file_diff(root, id, path).await;
    }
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
            let mut args = vec![
                "diff",
                "--diff-algorithm=histogram",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "-U3",
            ];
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

async fn local_file_diff(root: &Path, id: &str, path: &str) -> Result<Vec<DiffLine>, LoadError> {
    let root_buf = root.to_path_buf();
    let id_owned = id.to_owned();
    let path_owned = path.to_owned();
    let batch = tokio::task::spawn_blocking(move || {
        let old_spec = format!("{id_owned}^1:{path_owned}");
        let new_spec = format!("{id_owned}:{path_owned}");
        let full_path = root_buf.join(&path_owned);
        crate::workspace_diff::batch_read_blobs(
            &root_buf,
            &[
                (old_spec.as_str(), full_path.as_path()),
                (new_spec.as_str(), full_path.as_path()),
            ],
            false,
        )
    })
    .await
    .map_err(|e| LoadError::Other(e.to_string()))?;

    match batch {
        Ok(mut blobs) if blobs.len() == 2 => {
            let new_blob = blobs.pop().unwrap_or(crate::workspace_diff::BatchBlob::Missing);
            let old_blob = blobs.pop().unwrap_or(crate::workspace_diff::BatchBlob::Missing);
            let both_missing = matches!(
                (&old_blob, &new_blob),
                (
                    crate::workspace_diff::BatchBlob::Missing,
                    crate::workspace_diff::BatchBlob::Missing
                )
            );
            let same_oid = old_blob.oid().is_some() && old_blob.oid() == new_blob.oid();
            if both_missing || same_oid {
                return Err("该文件不属于此提交的改动".into());
            }
            Ok(diff_lines(&old_blob.into_text(), &new_blob.into_text()))
        }
        Ok(_) => Err("Git 文件对象格式无效".into()),
        Err(LoadError::LargeFile(source)) => {
            let parent_spec = format!("{id}^1");
            let args = vec![
                "diff",
                "--diff-algorithm=histogram",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "-U3",
                parent_spec.as_str(),
                id,
                "--",
                path,
            ];
            let output = run(root, &args).await?;
            let output = if output.status.success() {
                output
            } else {
                // Root commit has no `^1` parent; fall back to `diff-tree --root`.
                run(
                    root,
                    &[
                        "diff-tree",
                        "-p",
                        "--root",
                        "--diff-algorithm=histogram",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-color",
                        "-U3",
                        id,
                        "--",
                        path,
                    ],
                )
                .await?
            };
            if output.status.success()
                && let Ok(raw) = String::from_utf8(output.stdout)
                && !raw.contains('\0')
            {
                let lines = crate::diff_hunk::unified_diff_lines(&raw);
                if !lines.is_empty() {
                    return Ok(lines);
                }
            }
            Err(LoadError::LargeFile(source))
        }
        Err(err) => Err(err),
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
    if !crate::ssh_project::is_remote(root) {
        let repo = if root.join(".git").exists() {
            root.to_path_buf()
        } else {
            let top = text(run(root, &["rev-parse", "--show-toplevel"]).await?)?;
            git_path(root, &top)?
        };
        if path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || !Path::new(path)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return Err("无效的仓库文件路径".into());
        }
        let base_owned = base.to_owned();
        let path_owned = path.to_owned();
        return tokio::task::spawn_blocking(move || {
            let repo = repo.canonicalize().map_err(|error| error.to_string())?;
            let file = repo.join(&path_owned);
            let new = if std::fs::symlink_metadata(&file).is_ok_and(|metadata| metadata.is_dir()) {
                String::new()
            } else {
                crate::workspace_diff::worktree_text(&repo, &file, false)?
            };
            let spec = format!("{base_owned}:{path_owned}");
            let mut blobs = crate::workspace_diff::batch_read_blobs(
                &repo,
                &[(spec.as_str(), file.as_path())],
                false,
            )?;
            let old = blobs
                .pop()
                .map_or_else(String::new, crate::workspace_diff::BatchBlob::into_text);
            Ok(diff_lines(&old, &new))
        })
        .await
        .map_err(|e| LoadError::Other(e.to_string()))?;
    }
    let top = text(run(root, &["rev-parse", "--show-toplevel"]).await?)?;
    compare_worktree_file(&git_path(root, &top)?, base, path).await
}

pub(super) async fn compare_worktree_file(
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

