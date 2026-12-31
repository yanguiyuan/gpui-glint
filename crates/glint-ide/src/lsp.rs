//! Standalone multi-language LSP protocol parsers, diagnostics store, and workspace-edit engine.

pub mod diagnostics;
pub mod intelligence;
pub mod symbols;

pub use crate::go_definition::{GoDefinitions, ProcessState, Server};
pub use diagnostics::{
    DiagnosticItem, DiagnosticSeverity, DiagnosticsStore, diagnostics_at_offset,
    parse_publish_diagnostics, to_code_diagnostics,
};
pub use intelligence::{
    CodeActionEntry, CompletionEntry, HoverDocBlock, HoverInfo, HoverLink, SignatureInfo, TextEdit,
    WorkspaceEdit, apply_workspace_edit, lsp_pos_to_byte_offset, parse_code_actions,
    parse_completion, parse_document_highlights, parse_hover, parse_hover_markdown,
    parse_signature_help, parse_workspace_edit,
};
pub use symbols::{
    DocumentSymbolItem, active_symbol_for_line, extract_local_symbols, parse_document_symbols,
};
