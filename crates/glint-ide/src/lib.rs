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

pub use glint_runtime::async_job;
pub mod atomic_file;
pub mod bridge;
pub mod change;
pub mod changes_watcher;
pub mod child_process;
pub mod commit_diff;
pub mod commit_tab_ui;
pub mod conflict_ui;
pub use conflict_ui as conflict_view;
pub use glint_platform::diff_hunk;
pub mod file_loader;
pub mod git_blame;
pub mod git_changes_ui;
pub mod git_project;
pub mod go_definition;
pub mod items_ui;
pub use items_ui as items;
pub mod language_tools;
pub mod local_history;
pub mod lsp;
pub mod lsp_installer;
pub mod lsp_ui;
pub mod merge_conflicts;
pub mod notifications;
pub mod outline_ui;
pub mod preview_source;
pub mod project_actions;
pub mod project_changes;
pub mod project_search_engine;
pub mod search_types;
pub mod settings;
pub mod shortcuts;
pub mod ssh_project;
pub mod symbol_definition;
pub mod test_runner;
pub mod user_path;
pub mod windows_defender;
pub mod workspace;
pub mod workspace_diff;
pub mod workspace_tree;
