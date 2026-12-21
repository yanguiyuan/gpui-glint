//! Multi-language LSP facade: re-exports standalone protocol/intelligence modules from `glint-ide`
//! alongside the workspace process session client.

#[allow(unused_imports)]
pub(crate) use crate::go_definition::{GoDefinitions, ProcessState, Server};
#[allow(unused_imports)]
pub(crate) use glint_ide::lsp::{
    CodeActionEntry, CompletionEntry, DiagnosticItem, DiagnosticSeverity, DiagnosticsStore,
    DocumentSymbolItem, HoverDocBlock, HoverInfo, HoverLink, SignatureInfo, WorkspaceEdit,
    apply_workspace_edit, diagnostics, extract_local_symbols, intelligence, parse_code_actions,
    parse_completion, parse_document_highlights, parse_document_symbols, parse_hover,
    parse_publish_diagnostics, parse_signature_help, parse_workspace_edit, symbols,
    to_code_diagnostics,
};
