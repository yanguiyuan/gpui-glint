//! Compatibility re-export of `glint_ide::workspace::IdeWorkspace`.
//!
//! Only [`bridge_adapter`] lives here because it adapts `WeakEntity<AgentWorkspace>`
//! to the narrow [`glint_ide::bridge::AgentBridge`] trait.

pub(crate) mod bridge_adapter;

pub use glint_ide::workspace::{ExplorerMode, ProjectEditorAction, ProjectExcerpt, ProjectFiles};
