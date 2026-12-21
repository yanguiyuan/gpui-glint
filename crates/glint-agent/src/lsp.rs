//! Multi-language LSP module: client sessions, document symbols, diagnostics, and intelligence.

pub(crate) mod diagnostics;
pub(crate) mod intelligence;
pub(crate) mod symbols;

#[allow(unused_imports)]
pub(crate) use crate::go_definition::{GoDefinitions, ProcessState, Server};
#[allow(unused_imports)]
pub(crate) use diagnostics::{
    DiagnosticItem, DiagnosticSeverity, DiagnosticsStore, parse_publish_diagnostics,
    to_code_diagnostics,
};
#[allow(unused_imports)]
pub(crate) use intelligence::{
    CodeActionEntry, CompletionEntry, HoverInfo, SignatureInfo, WorkspaceEdit,
    apply_workspace_edit, parse_code_actions, parse_completion, parse_document_highlights,
    parse_hover, parse_signature_help, parse_workspace_edit,
};
#[allow(unused_imports)]
pub(crate) use symbols::{DocumentSymbolItem, extract_local_symbols, parse_document_symbols};
