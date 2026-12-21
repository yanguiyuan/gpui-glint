//! Standalone IDE domain crate decoupled from `glint-agent`.
//!
//! Provides:
//! - [`bridge`]: narrow [`bridge::AgentBridge`] trait replacing direct `WeakEntity<AgentWorkspace>` coupling.
//! - [`settings`]: unified [`settings::WorkbenchSettings`], [`settings::FeatureToggles`], and [`settings::ManagedFeature`].
//! - [`lsp`]: multi-language LSP protocol parsers, diagnostics store, and atomic `WorkspaceEdit` applicator.
//! - [`symbol_definition`]: language-agnostic local declaration finder.

pub mod bridge;
pub mod lsp;
pub mod settings;
pub mod symbol_definition;
