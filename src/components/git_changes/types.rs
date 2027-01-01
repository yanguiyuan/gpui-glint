//! Data models and action types shared by [`super::GitChangesPanel`] and
//! [`super::GitChangesService`].

use crate::components::ChangeStatus;
use std::future::Future;
use std::pin::Pin;

/// Boxed `Send` future returned by [`super::GitChangesService`] methods.
pub type GitChangesFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;

/// Single file entry within the staged or unstaged layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitChangeEntry {
    pub path: String,
    pub status: ChangeStatus,
    pub staged: bool,
    pub additions: Option<usize>,
    pub deletions: Option<usize>,
    pub binary: bool,
}

/// Snapshot of working tree and index changes for one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitChangesSnapshot {
    pub entries: Vec<GitChangeEntry>,
    pub has_conflicts: bool,
}

impl GitChangesSnapshot {
    pub fn has_changes(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn staged_count(&self) -> usize {
        self.entries.iter().filter(|e| e.staged).count()
    }

    pub fn unstaged_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.staged).count()
    }
}

/// Summary row for a single Git stash entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStashItem {
    pub reference: String,
    pub message: String,
    pub branch: String,
    pub date_label: String,
}

/// Single file row inside an expanded stash entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStashFileItem {
    pub path: String,
    pub additions: Option<usize>,
    pub deletions: Option<usize>,
    pub untracked: bool,
}

/// Metadata for the repository's `HEAD` commit shown in the undo bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitLastCommit {
    pub id: String,
    pub summary: String,
    pub message: String,
    pub date: String,
    pub can_undo_to_staged: bool,
}

/// Ahead/behind status relative to the current branch's upstream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitSyncStatus {
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

/// In-progress multi-step Git operation detected in `.git/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitOpKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl GitOpKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "合并",
            Self::Rebase => "变基",
            Self::CherryPick => "拣选",
            Self::Revert => "还原",
        }
    }

    pub fn continue_label(self) -> &'static str {
        match self {
            Self::Merge => "完成合并",
            Self::Rebase => "继续变基",
            Self::CherryPick => "继续拣选",
            Self::Revert => "继续还原",
        }
    }

    pub fn abort_label(self) -> &'static str {
        match self {
            Self::Merge => "中止合并",
            Self::Rebase => "中止变基",
            Self::CherryPick => "中止拣选",
            Self::Revert => "中止还原",
        }
    }
}

/// State of an ongoing merge, rebase, cherry-pick, or revert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitOpState {
    pub kind: GitOpKind,
    pub unresolved_conflicts: usize,
}

/// Combined repository footer metadata loaded alongside the changes list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCommitSummary {
    pub last_commit: Option<GitLastCommit>,
    pub branch_sync: Option<GitSyncStatus>,
    pub operation: Option<GitOpState>,
}

/// Target scope for a stage or unstage action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStageTarget {
    Files(Vec<String>),
    Group { layer: bool },
    Directory { path: String, layer: bool },
}

/// Stash mutation requested by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStashAction {
    Push,
    Apply(String),
    Pop(String),
    Drop(String),
}
