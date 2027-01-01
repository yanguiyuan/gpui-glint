//! Reusable interactive merge conflict resolver panel with diff3 marker parser,
//! cached side-by-side previews, live editable result, and extensible slots.

mod panel;
mod parser;
#[cfg(test)]
mod tests;

pub use panel::{
    ConflictMergePanel, ConflictMergePanelConfig, ConflictMergePanelEvent,
    ConflictMergeToolbarContent, ConflictMergeToolbarItem,
};
pub use parser::{
    ConflictChoice, ConflictHunk, ConflictKind, has_conflict_markers, parse_conflict_hunks,
    resolve_all_hunks, resolve_hunk_in_text,
};
