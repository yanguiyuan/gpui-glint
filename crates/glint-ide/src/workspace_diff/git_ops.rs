use super::{checked, git};
use std::path::Path;

/// A bounded, model-readable summary of the staged diff — or of the working
/// tree when nothing is staged yet. Status lines come first so a truncated
/// file list still tells the model what changed.
pub fn commit_context(root: &Path) -> Result<String, String> {
    const FILE_LIMIT: usize = 60;
    const BYTE_LIMIT: usize = 12_000;
    let staged = git(root, &["diff", "--cached", "--quiet", "--exit-code"])?;
    let cached = matches!(staged.status.code(), Some(1));
    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
    if cached {
        args.push("--cached");
    }
    let mut context = String::new();
    let names = if cached {
        checked(root, &["diff", "--cached", "--name-status"])?
    } else {
        checked(root, &["diff", "--name-status"])?
    };
    let branch = checked(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default();
    context.push_str(if cached {
        "【已暂存】\n"
    } else {
        "【工作区未暂存】\n"
    });
    if !branch.is_empty() && branch != "HEAD" {
        context.push_str(&format!("当前分支：{branch}\n"));
    }
    let mut listed = 0;
    for line in names.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if listed == FILE_LIMIT {
            context.push_str("- …（更多文件省略）\n");
            break;
        }
        context.push_str(&format!("- {line}\n"));
        listed += 1;
    }
    if !cached {
        // Untracked files never show up in `git diff`, but they are still part
        // of what the reader changed.
        let untracked =
            checked(root, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
        let untracked = String::from_utf8_lossy(&untracked);
        for line in untracked.lines() {
            if listed == FILE_LIMIT {
                context.push_str("- …（更多文件省略）\n");
                break;
            }
            if line.trim().is_empty() {
                continue;
            }
            context.push_str(&format!("- ?? {line}\n"));
            listed += 1;
        }
    }
    args.push("--unified=2");
    let diff = checked(root, &args)?;
    let diff = String::from_utf8_lossy(&diff);
    let mut used = 0usize;
    context.push_str("\n【改动内容】\n");
    for line in diff.lines() {
        if used + line.len() + 1 > BYTE_LIMIT {
            context.push_str("…（改动内容已截断）\n");
            break;
        }
        context.push_str(line);
        context.push('\n');
        used += line.len() + 1;
    }
    if listed == 0 {
        return Err(if cached {
            "没有已暂存的更改。".into()
        } else {
            "没有可提交的更改。".into()
        });
    }
    Ok(context)
}

/// Commit the index as-is. Never stage working-tree changes implicitly.
pub fn commit_staged(root: &Path, message: &str) -> Result<(), String> {
    commit_staged_with_options(root, message, false)
}

/// Extract standalone unified-diff hunks for a single file (unstaged or staged).
pub fn file_unified_hunks(
    root: &Path,
    path: &Path,
    staged: bool,
) -> Result<Vec<crate::diff_hunk::DiffHunk>, String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let output = if staged {
        git(
            root,
            &[
                "diff",
                "--cached",
                "--diff-algorithm=histogram",
                "--no-color",
                "-U0",
                "--",
                &rel_str,
            ],
        )?
    } else {
        git(
            root,
            &[
                "diff",
                "--diff-algorithm=histogram",
                "--no-color",
                "-U0",
                "--",
                &rel_str,
            ],
        )?
    };
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(crate::diff_hunk::parse_unified_hunks(&text))
}

/// Apply a single-hunk unified diff patch to stage, unstage, or revert a hunk.
pub fn apply_hunk_patch(
    root: &Path,
    patch: &str,
    staged: bool,
    revert: bool,
) -> Result<(), String> {
    use std::io::Write;
    let mut cmd = crate::child_process::command("git");
    cmd.current_dir(root)
        .arg("apply")
        .arg("--unidiff-zero")
        .arg("--whitespace=nowarn");
    if staged {
        cmd.arg("--cached").arg("-R");
    } else if revert {
        cmd.arg("-R");
    } else {
        cmd.arg("--cached");
    }
    cmd.arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 git apply：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| format!("写入 hunk 补丁失败：{e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("等待 git apply 失败：{e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "应用 Hunk 失败".to_owned()
        } else {
            stderr
        });
    }
    Ok(())
}

/// Run `git blame --line-porcelain` on a file and return parsed per-line blame metadata.
pub fn file_git_blame(
    root: &Path,
    path: &Path,
) -> Result<Vec<crate::git_blame::BlameLine>, String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let output = git(root, &["blame", "--line-porcelain", "--", &rel_str])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "无法获取 Git Blame 信息".to_owned()
        } else {
            stderr
        });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(crate::git_blame::parse_blame_porcelain(&text))
}

/// List local branches and the currently checked-out branch name.
pub fn list_branches(root: &Path) -> Result<(String, Vec<String>), String> {
    let cur = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let current = String::from_utf8_lossy(&cur.stdout).trim().to_owned();
    let out = git(root, &["branch", "--format=%(refname:short)"])?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let branches = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    Ok((current, branches))
}

fn run_git_op(root: &Path, args: &[&str], ok_fallback: &str) -> Result<String, String> {
    let out = git(root, args)?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if out.status.success() {
        let msg = if !stdout.is_empty() {
            stdout
        } else if !stderr.is_empty() {
            stderr
        } else {
            ok_fallback.to_owned()
        };
        Ok(msg)
    } else {
        Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("git {} 失败", args.first().copied().unwrap_or_default())
        })
    }
}

pub fn create_branch(root: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("请输入分支名称".to_owned());
    }
    run_git_op(root, &["checkout", "-b", name], &format!("已创建并切换到分支 {name}"))
}

pub fn merge_branch(root: &Path, branch: &str) -> Result<String, String> {
    run_git_op(root, &["merge", "--no-edit", branch], &format!("已合并分支 {branch}"))
}

pub fn rebase_branch(root: &Path, branch: &str) -> Result<String, String> {
    run_git_op(root, &["rebase", branch], &format!("已变基到 {branch}"))
}

pub fn cherry_pick_commit(root: &Path, commit: &str) -> Result<String, String> {
    let commit = commit.trim();
    if commit.is_empty() {
        return Err("请输入要 Cherry-pick 的提交哈希".to_owned());
    }
    run_git_op(root, &["cherry-pick", commit], &format!("已 Cherry-pick {commit}"))
}

pub fn git_pull(root: &Path) -> Result<String, String> {
    run_git_op(root, &["pull", "--no-edit"], "Pull 已完成")
}

pub fn git_push(root: &Path) -> Result<String, String> {
    run_git_op(root, &["push"], "Push 已完成")
}

/// Commit the index (or amend `HEAD` when `amend` is true). Never stage
/// working-tree changes implicitly.
pub fn commit_staged_with_options(root: &Path, message: &str, amend: bool) -> Result<(), String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("请输入提交信息。".into());
    }
    if !checked(root, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err("请先解决所有合并冲突。".into());
    }
    let staged = git(root, &["diff", "--cached", "--quiet", "--exit-code"])?;
    match staged.status.code() {
        Some(1) => {}
        Some(0) if amend => {}
        Some(0) => return Err("没有已暂存的更改。".into()),
        _ => return Err(String::from_utf8_lossy(&staged.stderr).trim().to_owned()),
    }
    if amend {
        checked(root, &["commit", "--amend", "-m", message])?;
    } else {
        checked(root, &["commit", "-m", message])?;
    }
    Ok(())
}

/// Undo the latest commit while keeping its changes in the staging area.
pub fn undo_last_commit_to_staged(root: &Path) -> Result<(), String> {
    if !checked(root, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err("请先解决所有合并冲突。".into());
    }
    let has_parent = git(root, &["rev-parse", "--verify", "HEAD~1^{commit}"])?.status.success();
    if !has_parent {
        return Err("当前提交没有父提交，无法撤回到暂存区。".into());
    }
    checked(root, &["reset", "--soft", "HEAD~1"])?;
    Ok(())
}

