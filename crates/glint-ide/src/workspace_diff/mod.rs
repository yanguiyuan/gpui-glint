//! A batched Git inventory. File contents and Rust diffs are loaded only on disclosure.
mod git_ops;
mod inventory;
mod loading;
#[cfg(any(test, feature = "test-utils"))]
pub mod tests;

pub use git_ops::{
    apply_hunk_patch, cherry_pick_commit, commit_context, commit_staged,
    commit_staged_with_options, create_branch, file_git_blame, file_unified_hunks, git_pull,
    git_push, list_branches, merge_branch, rebase_branch, undo_last_commit_to_staged,
};
#[cfg(test)]
pub use inventory::{apply_statistics, layer_statistics, set_staged, statistics};
pub use inventory::{
    StageUpdate, delete_untracked, discard_directory, discard_tracked, inventory,
    scoped_statistics, source_for_path, stage_and_refresh, tree_git_statuses,
};
#[cfg(test)]
pub use loading::load;
pub(crate) use loading::{BatchBlob, batch_read_blobs};
pub use loading::{LoadError, load_with_options, worktree_text};

use crate::change::Change;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub const EAGER_STATS_LIMIT: usize = 512;

#[cfg(test)]
thread_local! { static GIT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    modified: Option<std::time::SystemTime>,
    created: Option<std::time::SystemTime>,
    len: u64,
    kind: (bool, bool),
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        len: meta.len(),
        kind: (meta.is_file(), meta.file_type().is_symlink()),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryStamp(Vec<(PathBuf, Option<FileStamp>)>);

/// Index/HEAD detection is a few metadata reads, never a periodic git status.
/// A linked worktree has its own index/HEAD and a shared refs directory.
pub fn repository_stamp(root: &Path) -> Option<RepositoryStamp> {
    fn small_text(path: &Path) -> Option<String> {
        use std::io::Read;
        let mut text = String::new();
        std::fs::File::open(path)
            .ok()?
            .take(8192)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git.clone()
    } else {
        let text = small_text(&dot_git)?;
        let target = text.trim().strip_prefix("gitdir:")?.trim();
        root.join(target)
    };
    let common = small_text(&git_dir.join("commondir"))
        .map(|path| git_dir.join(path.trim()))
        .unwrap_or_else(|| git_dir.clone());
    let mut paths = vec![
        dot_git,
        git_dir.join("index"),
        git_dir.join("HEAD"),
        common.join("packed-refs"),
        git_dir.join("MERGE_HEAD"),
        git_dir.join("rebase-merge"),
        git_dir.join("rebase-apply"),
    ];
    if let Some(head) = small_text(&git_dir.join("HEAD")) {
        if let Some(reference) = head.trim().strip_prefix("ref: ") {
            paths.push(common.join(reference));
        }
    }
    Some(RepositoryStamp(
        paths
            .into_iter()
            .map(|path| {
                let stamp = file_stamp(&path);
                (path, stamp)
            })
            .collect(),
    ))
}

#[derive(Clone, Debug)]
pub struct Source {
    root: PathBuf,
    version: (Vec<u8>, Option<FileStamp>),
    pub path: PathBuf,
    pub label: String,
    pub old_path: String,
    head: Option<String>,
    pub stats: Option<(usize, usize)>,
    pub stats_ready: bool,
    pub status: FileStatus,
    untracked: bool,
    staged_status: FileStatus,
    unstaged_status: FileStatus,
    pub staged: bool,
    pub unstaged: bool,
    pub layer: Option<bool>,
    pub staged_stats: Option<(usize, usize)>,
    pub unstaged_stats: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
}

impl From<FileStatus> for gpui_glint::components::ChangeStatus {
    fn from(status: FileStatus) -> Self {
        match status {
            FileStatus::Added => Self::Added,
            FileStatus::Modified => Self::Modified,
            FileStatus::Deleted => Self::Deleted,
            FileStatus::Renamed => Self::Renamed,
            FileStatus::Untracked => Self::Untracked,
        }
    }
}

impl FileStatus {
    fn from_status(status: &[u8]) -> Self {
        if status == b"??" {
            Self::Untracked
        } else if status.contains(&b'D') {
            Self::Deleted
        } else if status.contains(&b'R') {
            Self::Renamed
        } else if status.contains(&b'A') || status.contains(&b'C') {
            Self::Added
        } else {
            Self::Modified
        }
    }
}

pub struct Inventory {
    pub branch: Option<String>,
    pub root: PathBuf,
    pub head: Option<String>,
    pub files: Vec<Change>,
    pub sources: HashMap<PathBuf, Source>,
    pub conflict_labels: Vec<String>,
    pub conflict_versions: Vec<(Vec<u8>, Option<FileStamp>)>,
    pub stamp: Option<RepositoryStamp>,
}

fn git(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    #[cfg(test)]
    GIT_CALLS.with(|count| count.set(count.get() + 1));
    crate::child_process::command("git")
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .map_err(|e| e.to_string())
}
fn checked(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = git(root, args)?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}


impl Source {
    pub fn same_version(&self, other: &Self) -> bool {
        self.version == other.version && self.old_path == other.old_path
    }

    pub fn overlaps(&self, pending: &std::collections::HashSet<PathBuf>) -> bool {
        !pending.is_empty()
            && (pending.contains(&self.path)
                || self.old_path != self.label && pending.contains(&self.root.join(&self.old_path)))
    }

    pub fn affected_paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.path.clone()];
        if self.old_path != self.label {
            paths.push(self.root.join(&self.old_path));
        }
        paths
    }
}

impl Source {
    pub fn layer_status(&self, staged: bool) -> FileStatus {
        if staged {
            self.staged_status
        } else {
            self.unstaged_status
        }
    }

    pub fn layer_stats(&self, staged: bool) -> Option<(usize, usize)> {
        if staged {
            self.staged_stats
        } else {
            self.unstaged_stats
        }
    }

    pub fn for_layer(&self, staged: bool) -> Self {
        let mut source = self.clone();
        source.layer = Some(staged);
        source.status = self.layer_status(staged);
        source.stats = self.layer_stats(staged);
        source
    }
}
