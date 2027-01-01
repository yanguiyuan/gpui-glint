//! Standalone Source Control / Git Changes panel combining a staged & unstaged
//! compacted change tree (`ChangeNavigation`), collapsible stash section, Git
//! operation banner, amend/sync controls, commit editor with extensible left
//! accessory slot, and last-commit undo bar.

mod panel;
mod service;
#[cfg(test)]
mod tests;
mod tree;
mod types;

pub use panel::{
    GitChangesCommitAccessoryBuilder, GitChangesContextMenuBuilder, GitChangesContextMenuInfo,
    GitChangesPanel, GitChangesPanelConfig, GitChangesPanelEvent, GitChangesToolbarContent,
    GitChangesToolbarItem,
};
pub use service::{GitChangesService, LocalGitChangesService};
pub use tree::build_change_rows;
pub use types::{
    GitChangeEntry, GitChangesFuture, GitChangesSnapshot, GitCommitSummary, GitLastCommit,
    GitOpKind, GitOpState, GitStageTarget, GitStashAction, GitStashFileItem, GitStashItem,
    GitSyncStatus,
};
