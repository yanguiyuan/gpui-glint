//! Reusable commit detail viewer panel showing commit metadata, message body,
//! and collapsible per-file diffs with lazy loading and pluggable backend.

mod loader;
mod panel;
#[cfg(test)]
mod tests;

pub use loader::{
    CommitDetailFuture, CommitDetailLoader, CommitFileDiff, LocalCommitDetailLoader,
    parse_unified_diff_lines,
};
pub use panel::{
    AUTO_EXPAND_FILE_LIMIT, CommitDetailPanel, CommitDetailPanelConfig, CommitDetailPanelEvent,
    CommitDetailToolbarContent, CommitDetailToolbarItem,
};
