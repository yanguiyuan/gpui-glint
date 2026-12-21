//! Diagnostics data model prepared for P1 `textDocument/publishDiagnostics` integration.

use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[allow(dead_code)]
pub(crate) enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct DiagnosticItem {
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: Option<String>,
}

/// Per-file diagnostics store keyed by canonical path.
#[derive(Default, Debug)]
#[allow(dead_code)]
pub(crate) struct DiagnosticsStore {
    by_file: BTreeMap<PathBuf, Vec<DiagnosticItem>>,
}

#[allow(dead_code)]
impl DiagnosticsStore {
    pub fn set_file_diagnostics(&mut self, path: PathBuf, items: Vec<DiagnosticItem>) {
        if items.is_empty() {
            self.by_file.remove(&path);
        } else {
            self.by_file.insert(path, items);
        }
    }

    pub fn clear(&mut self) {
        self.by_file.clear();
    }

    pub fn for_file(&self, path: &PathBuf) -> &[DiagnosticItem] {
        self.by_file.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn counts(&self) -> (usize, usize) {
        let mut errors = 0usize;
        let mut warnings = 0usize;
        for items in self.by_file.values() {
            for item in items {
                match item.severity {
                    DiagnosticSeverity::Error => errors += 1,
                    DiagnosticSeverity::Warning => warnings += 1,
                    _ => {}
                }
            }
        }
        (errors, warnings)
    }
}
