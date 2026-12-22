//! Standalone IDE domain crate decoupled from `glint-agent`.
//!
//! Provides:
//! - [`bridge`]: narrow [`bridge::AgentBridge`] trait replacing direct `WeakEntity<AgentWorkspace>` coupling.
//! - [`settings`]: unified [`settings::WorkbenchSettings`], [`settings::FeatureToggles`], and [`settings::ManagedFeature`].
//! - [`lsp`]: multi-language LSP protocol parsers, diagnostics store, and atomic `WorkspaceEdit` applicator.
//! - [`symbol_definition`]: language-agnostic local declaration finder.
//! - [`test_runner`]: Go/Rust unit test discovery, command builder, and structured result parsers.
//! - [`git_blame`]: inline `git blame --line-porcelain` parser and formatter.
//! - [`diff_hunk`]: unified diff hunk splitter and standalone patch builder for Stage/Revert Hunk.

pub mod bridge;
pub mod diff_hunk;
pub mod git_blame;
pub mod local_history;
pub mod lsp;
pub mod lsp_installer;
pub mod notifications;
pub mod settings;
pub mod symbol_definition;
pub mod test_runner;
pub mod windows_defender;
