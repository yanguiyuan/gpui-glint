//! Shared file-change diff model and language-detection helper used across IDE and Agent views.

use gpui_glint::components::{DiffLine, DiffLineKind, diff_lines};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub id: uuid::Uuid,
    pub path: PathBuf,
    pub label: String,
    pub before: Option<Arc<str>>,
    pub after: Arc<str>,
    pub added: usize,
    pub removed: usize,
    #[serde(skip)]
    pub lines: Arc<OnceLock<Vec<DiffLine>>>,
}

impl Change {
    pub fn preview(
        path: PathBuf,
        label: String,
        before: Option<Arc<str>>,
        after: Arc<str>,
        stats: Option<(usize, usize)>,
    ) -> Self {
        let mut change = Self {
            id: uuid::Uuid::new_v4(),
            path,
            label,
            before,
            after,
            added: 0,
            removed: 0,
            lines: Default::default(),
        };
        if let Some((added, removed)) = stats {
            change.added = added;
            change.removed = removed;
        } else {
            change.count();
        }
        change
    }

    /// Build a lightweight change backed by pre-parsed unified diff lines
    /// (used for large tracked files without loading both full blobs into memory).
    pub fn from_diff_lines(path: PathBuf, label: String, diff: Vec<DiffLine>) -> Self {
        let added = diff
            .iter()
            .filter(|line| line.kind == DiffLineKind::Added)
            .count();
        let removed = diff
            .iter()
            .filter(|line| line.kind == DiffLineKind::Deleted)
            .count();
        let cache = OnceLock::new();
        let _ = cache.set(diff);
        Self {
            id: uuid::Uuid::new_v4(),
            path,
            label,
            before: None,
            after: Arc::from(""),
            added,
            removed,
            lines: Arc::new(cache),
        }
    }

    pub fn lines(&self) -> Vec<DiffLine> {
        self.lines
            .get_or_init(|| diff_lines(self.before.as_deref().unwrap_or(""), &self.after))
            .clone()
    }

    /// Move a newly loaded diff into its renderer without retaining a second
    /// per-line vector in the content snapshot. Shared snapshots keep their cache.
    pub fn take_lines(&mut self) -> Vec<DiffLine> {
        Arc::get_mut(&mut self.lines)
            .and_then(|cache| cache.take())
            .unwrap_or_else(|| self.lines())
    }

    pub fn count(&mut self) {
        let lines = self
            .lines
            .get_or_init(|| diff_lines(self.before.as_deref().unwrap_or(""), &self.after));
        self.added = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Added)
            .count();
        self.removed = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Deleted)
            .count();
    }
}

pub fn language(path: &Path) -> &'static str {
    if gpui_glint::syntax::is_ignore_file(&path.to_string_lossy()) {
        return "ignore";
    }
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
    {
        "rs" => "rust",
        "js" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "py" => "python",
        "go" => "go",
        _ => "text",
    }
}
