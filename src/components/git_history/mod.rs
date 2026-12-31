//! Reusable Git history panel combining [`GitGraph`] with pluggable async
//! loading, built-in refresh/close header controls, and extensible toolbar slots.

mod loader;
mod panel;
#[cfg(test)]
mod tests;

pub use loader::{
    DEFAULT_HISTORY_PAGE_SIZE, GitHistoryFuture, GitHistoryLoadResult, GitHistoryLoader,
    GitHistoryQuery, LocalGitHistoryLoader,
};
pub use panel::{
    GitHistoryPanel, GitHistoryPanelConfig, GitHistoryPanelEvent, GitHistoryToolbarContent,
    GitHistoryToolbarItem,
};
