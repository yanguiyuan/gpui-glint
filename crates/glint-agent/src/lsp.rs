//! Multi-language LSP module: client sessions, document symbols, and diagnostics scaffolding.

pub(crate) mod diagnostics;
pub(crate) mod symbols;

#[allow(unused_imports)]
pub(crate) use crate::go_definition::{GoDefinitions, ProcessState, Server};
#[allow(unused_imports)]
pub(crate) use symbols::{DocumentSymbolItem, extract_local_symbols, parse_document_symbols};
