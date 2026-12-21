//! Git-independent Local History timeline snapshots for per-file comparison and rollback.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SNAPSHOTS_PER_FILE: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSnapshot {
    pub id: u64,
    pub path: PathBuf,
    pub timestamp_secs: u64,
    pub label: String,
    pub content: String,
}

#[derive(Default, Debug, Clone)]
pub struct LocalHistoryStore {
    next_id: u64,
    by_file: BTreeMap<PathBuf, Vec<LocalSnapshot>>,
}

impl LocalHistoryStore {
    fn normalize(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Record a snapshot for `path`, deduplicating identical consecutive content.
    /// Returns `true` if a new snapshot was stored.
    pub fn record(&mut self, path: &Path, label: impl Into<String>, content: String) -> bool {
        let key = Self::normalize(path);
        let list = self.by_file.entry(key.clone()).or_default();
        if list.last().is_some_and(|last| last.content == content) {
            return false;
        }
        self.next_id += 1;
        list.push(LocalSnapshot {
            id: self.next_id,
            path: key,
            timestamp_secs: Self::now_secs(),
            label: label.into(),
            content,
        });
        if list.len() > MAX_SNAPSHOTS_PER_FILE {
            let overflow = list.len() - MAX_SNAPSHOTS_PER_FILE;
            list.drain(0..overflow);
        }
        true
    }

    /// Return snapshots for `path`, ordered newest first.
    pub fn snapshots_for(&self, path: &Path) -> Vec<LocalSnapshot> {
        let key = Self::normalize(path);
        self.by_file
            .get(&key)
            .map(|list| list.iter().rev().cloned().collect())
            .unwrap_or_default()
    }

    pub fn count_for(&self, path: &Path) -> usize {
        let key = Self::normalize(path);
        self.by_file.get(&key).map_or(0, Vec::len)
    }
}

/// Compute a fast line-level `(added, removed)` delta between `old` and `new`.
pub fn line_delta(old: &str, new: &str) -> (usize, usize) {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut old_counts = std::collections::HashMap::<&str, usize>::new();
    for line in &old_lines {
        *old_counts.entry(*line).or_insert(0) += 1;
    }
    let mut added = 0usize;
    for line in &new_lines {
        if let Some(c) = old_counts.get_mut(*line)
            && *c > 0
        {
            *c -= 1;
        } else {
            added += 1;
        }
    }
    let removed: usize = old_counts.values().sum();
    (added, removed)
}

/// Restore a snapshot's content back to disk.
pub fn restore_snapshot(path: &Path, content: &str) -> Result<(), String> {
    std::fs::write(path, content.as_bytes())
        .map_err(|e| format!("无法回滚文件 {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_deduplicates_and_restores_local_snapshots() {
        let tmp = std::env::temp_dir().join("glint_local_history_test.txt");
        std::fs::write(&tmp, "v1\nline2\n").unwrap();

        let mut store = LocalHistoryStore::default();
        assert!(store.record(&tmp, "初始版本", "v1\nline2\n".into()));
        // Identical consecutive content is deduplicated.
        assert!(!store.record(&tmp, "重复保存", "v1\nline2\n".into()));
        assert!(store.record(&tmp, "本地保存", "v1\nline2\nline3\n".into()));

        let snaps = store.snapshots_for(&tmp);
        assert_eq!(snaps.len(), 2);
        assert_eq!(snaps[0].label, "本地保存");
        assert_eq!(snaps[1].label, "初始版本");

        let (added, removed) = line_delta(&snaps[1].content, &snaps[0].content);
        assert_eq!((added, removed), (1, 0));

        restore_snapshot(&tmp, &snaps[1].content).unwrap();
        assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "v1\nline2\n");
        let _ = std::fs::remove_file(&tmp);
    }
}
