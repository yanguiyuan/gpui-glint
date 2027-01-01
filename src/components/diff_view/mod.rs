//! Reusable full-pane diff viewer panel with context bar, hunk navigation,
//! style/wrap/whitespace toggles, peer navigation, and pluggable async loader.

mod panel;
#[cfg(test)]
mod tests;

pub use panel::{
    DiffViewContent, DiffViewFuture, DiffViewLoader, DiffViewPanel, DiffViewPanelConfig,
    DiffViewPanelEvent, DiffViewPeer, DiffViewToolbarContent, DiffViewToolbarItem,
};
