//! Reusable, self-contained file directory tree panel (`FileTreePanel`) with
//! pluggable async directory loading, optional Git status annotation, sticky
//! ancestor headers, fold animations, and extensible header/context-menu hooks.

mod loader;
mod panel;
#[cfg(test)]
mod tests;

pub use loader::{
    DEFAULT_MAX_ENTRIES, FileTreeEntry, FileTreeFuture, FileTreeLoadPage, FileTreeLoader,
    LocalFileTreeLoader,
};
pub use panel::{
    FileTreeContextMenuBuilder, FileTreeContextMenuInfo, FileTreePanel, FileTreePanelConfig,
    FileTreePanelEvent, FileTreeToolbarContent, FileTreeToolbarItem,
};
