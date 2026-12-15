//! Cached Git state and per-path staging intents for the project Changes page.
use crate::workspace_diff::{self, Source, StageUpdate};
use gpui::Task;
use gpui_glint::components::{ChangeRow, ChangeStatus};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(super) struct ChangeSnapshot {
    root: PathBuf,
    sources: HashMap<PathBuf, Source>,
    conflicts: Vec<String>,
    stamp: Option<workspace_diff::RepositoryStamp>,
}

impl ChangeSnapshot {
    pub fn read(root: &Path) -> Result<Self, String> {
        let mut inventory = workspace_diff::inventory(root)?;
        // The inventory never carries numstat counts, so read them for the whole list
        // once. Without them every row would look like a binary change.
        let labels: Vec<String> = inventory
            .sources
            .values()
            .flat_map(|source| {
                let mut paths = vec![source.label.clone()];
                if source.old_path != source.label {
                    paths.push(source.old_path.clone());
                }
                paths
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let counts = workspace_diff::scoped_statistics(&inventory.root, &labels);
        let known = counts.is_ok();
        let (staged_counts, unstaged_counts) = counts.unwrap_or_default();
        for source in inventory.sources.values_mut() {
            source.stats_ready = known;
            source.staged_stats = staged_counts.get(&source.label).copied();
            source.unstaged_stats = unstaged_counts.get(&source.label).copied();
        }
        Ok(Self {
            root: inventory.root,
            sources: inventory.sources,
            conflicts: inventory.conflict_labels,
            stamp: inventory.stamp,
        })
    }

    pub fn has_changes(&self) -> bool {
        !self.sources.is_empty() || !self.conflicts.is_empty()
    }

    pub fn conflict_label(&self, path: &str) -> Option<&str> {
        let target = Path::new(path);
        self.conflicts
            .iter()
            .find(|label| self.root.join(label.as_str()) == target)
            .map(String::as_str)
    }

    pub fn source(&self, path: &Path) -> Option<&Source> {
        self.sources.get(path)
    }

    pub fn layer_file_paths(&self, staged: bool) -> Vec<String> {
        let mut entries: Vec<_> = self
            .sources
            .values()
            .filter(|source| if staged { source.staged } else { source.unstaged })
            .map(|source| {
                (
                    source.label.clone(),
                    source.path.to_string_lossy().into_owned(),
                )
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries.into_iter().map(|(_, path)| path).collect()
    }

    pub fn directory_sources(&self, directory: &str) -> Vec<Source> {
        self.sources
            .values()
            .filter(|source| {
                source.label == directory
                    || source
                        .label
                        .strip_prefix(directory)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            })
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub fn rows(&self) -> Vec<ChangeRow> {
        self.tree_rows(&HashMap::new())
    }

    pub fn tree_rows(&self, collapsed: &HashMap<String, HashSet<String>>) -> Vec<ChangeRow> {
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();
        let mut untracked = Vec::new();
        for source in self.sources.values() {
            let path = source.path.to_string_lossy().into_owned();
            if source.staged {
                staged.push((
                    source.label.clone(),
                    path.clone(),
                    source.layer_status(true),
                    source.layer_stats(true),
                    source.stats_ready && source.old_path == source.label,
                ));
            }
            if source.unstaged {
                let status = source.layer_status(false);
                let entry = (
                    source.label.clone(),
                    path,
                    status,
                    source.layer_stats(false),
                    source.stats_ready,
                );
                if status == workspace_diff::FileStatus::Untracked {
                    untracked.push(entry);
                } else {
                    unstaged.push(entry);
                }
            }
        }
        let groups = [
            ("已暂存", "staged", Some(true), staged),
            ("未暂存", "unstaged", Some(false), unstaged),
            ("未跟踪", "untracked", None, untracked),
        ];
        let empty_collapsed = HashSet::new();
        let mut rows = Vec::new();
        let mut conflicts = self.conflicts.clone();
        if !conflicts.is_empty() {
            conflicts.sort();
            rows.push(ChangeRow::Group {
                title: "待解决冲突".into(),
                count: conflicts.len(),
                staged: None,
            });
            let tree = crate::workspace_tree::rows_for_labels(
                conflicts.iter().map(String::as_str),
                collapsed.get("conflicts").unwrap_or(&empty_collapsed),
            );
            for node in tree {
                match node {
                    crate::workspace_tree::Row::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                    } => rows.push(ChangeRow::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                        staged: None,
                    }),
                    crate::workspace_tree::Row::File { index, depth } => {
                        let full_label = &conflicts[index];
                        let name = full_label.rsplit('/').next().unwrap_or(full_label);
                        rows.push(ChangeRow::File {
                            path: self.root.join(full_label).to_string_lossy().into_owned(),
                            label: name.to_owned(),
                            depth,
                            status: Some(ChangeStatus::Conflict),
                            staged: false,
                            additions: None,
                            deletions: None,
                            binary: false,
                        });
                    }
                }
            }
        }
        for (title, scope, layer, mut entries) in groups {
            if entries.is_empty() {
                continue;
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            rows.push(ChangeRow::Group {
                title: title.to_owned(),
                count: entries.len(),
                staged: layer,
            });
            let tree = crate::workspace_tree::rows_for_labels(
                entries.iter().map(|(label, ..)| label.as_str()),
                collapsed.get(scope).unwrap_or(&empty_collapsed),
            );
            for node in tree {
                match node {
                    crate::workspace_tree::Row::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                    } => rows.push(ChangeRow::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                        staged: layer,
                    }),
                    crate::workspace_tree::Row::File { index, depth } => {
                        let (full_label, path, status, stats, known) = &entries[index];
                        let name = full_label.rsplit('/').next().unwrap_or(full_label);
                        rows.push(ChangeRow::File {
                            path: path.clone(),
                            label: name.to_owned(),
                            depth,
                            status: Some((*status).into()),
                            staged: layer.unwrap_or(false),
                            additions: stats.map(|(added, _)| added),
                            deletions: stats.map(|(_, removed)| removed),
                            // Only trust "no numstat row" once the counts were actually read.
                            binary: *known && layer.is_some() && stats.is_none(),
                        });
                    }
                }
            }
        }
        rows
    }

    fn apply(&mut self, update: StageUpdate) -> bool {
        let refresh = self.stamp != update.before_stamp
            || update
                .inventory
                .sources
                .values()
                .any(|source| !source.stats_ready);
        self.sources
            .retain(|_, source| !source.overlaps(&update.affected));
        self.sources.extend(update.inventory.sources);
        self.stamp = update.inventory.stamp;
        refresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_batches_same_direction_and_coalesces_clicks_before_and_during_sync() {
        let repo = workspace_diff::tests::many_files(3);
        let snapshot = ChangeSnapshot::read(repo.path()).unwrap();
        let paths = ["0000", "0001", "0002"].map(|name| {
            snapshot
                .root
                .join(format!("vendor/{name}.rs"))
                .to_string_lossy()
                .into_owned()
        });
        let mut changes = ProjectChanges {
            snapshot: Some(snapshot),
            ..Default::default()
        };
        changes.enqueue(StageSelection::Files(&paths), true);
        changes.enqueue(StageSelection::Files(&paths[..1]), false);
        assert!(!changes.intents().contains_key(&paths[0]));

        let (staged, files) = changes.take_batch().unwrap();
        assert!(staged);
        assert_eq!(files.len(), 2);
        changes.enqueue(StageSelection::Files(&paths[1..]), false);
        changes.enqueue(StageSelection::Files(&paths[2..]), true);
        assert_eq!(changes.intents()[&paths[1]], false);
        assert_eq!(changes.intents()[&paths[2]], true);

        changes.complete(workspace_diff::stage_and_refresh(&files, staged));
        let (staged, files) = changes.take_batch().unwrap();
        assert!(!staged);
        assert_eq!(files.len(), 1);
        changes.complete(workspace_diff::stage_and_refresh(&files, staged));
        assert!(!changes.busy());
        assert!(changes.error.is_none());
        let snapshot = workspace_diff::inventory(repo.path()).unwrap();
        assert!(!snapshot.sources[Path::new(&paths[0])].staged);
        assert!(!snapshot.sources[Path::new(&paths[1])].staged);
        assert!(snapshot.sources[Path::new(&paths[2])].staged);
    }

    #[test]
    fn tree_rows_groups_directories_toggles_and_stages_directory() {
        let repo = workspace_diff::tests::many_files(2);
        std::fs::create_dir_all(repo.path().join("internal/logic")).unwrap();
        std::fs::write(
            repo.path().join("internal/logic/chat.go"),
            "package logic\n",
        )
        .unwrap();
        let mut snapshot = ChangeSnapshot::read(repo.path()).unwrap();
        snapshot.conflicts = vec!["internal/logic/chat.go".into()];
        let mut changes = ProjectChanges {
            snapshot: Some(snapshot),
            ..Default::default()
        };

        let rows = changes
            .snapshot
            .as_ref()
            .unwrap()
            .tree_rows(&changes.collapsed_directories);
        assert!(rows.iter().any(|row| matches!(
            row,
            ChangeRow::Directory { path, label, count: 1, collapsed: false, staged: None, .. }
                if path == "internal/logic" && label == "internal/logic"
        )));
        assert!(rows.iter().any(|row| matches!(
            row,
            ChangeRow::Directory { path, label, count: 2, collapsed: false, staged: Some(false), .. }
                if path == "vendor" && label == "vendor"
        )));
        assert!(rows.iter().any(|row| matches!(
            row,
            ChangeRow::File { label, depth: 1, .. } if label == "0000.rs"
        )));
        let conflict_abs = changes
            .snapshot
            .as_ref()
            .unwrap()
            .root
            .join("internal/logic/chat.go");
        assert_eq!(
            changes
                .snapshot
                .as_ref()
                .unwrap()
                .conflict_label(&conflict_abs.to_string_lossy()),
            Some("internal/logic/chat.go")
        );

        changes.toggle_directory("vendor", Some(false));
        let collapsed_rows = changes
            .snapshot
            .as_ref()
            .unwrap()
            .tree_rows(&changes.collapsed_directories);
        assert!(!collapsed_rows.iter().any(|row| matches!(
            row,
            ChangeRow::File { label, .. } if label == "0000.rs"
        )));

        changes.enqueue(
            StageSelection::Directory {
                path: "vendor",
                layer: false,
            },
            true,
        );
        let (staged, files) = changes.take_batch().unwrap();
        assert!(staged);
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.label.starts_with("vendor/")));
    }
}

pub(super) enum StageSelection<'a> {
    Files(&'a [String]),
    Group(bool),
    Directory { path: &'a str, layer: bool },
}

/// Shared optimistic batch staging queue used by both the project Changes sidebar
/// and the Agent diff sidebar's Git workspace view.
#[derive(Default)]
pub(super) struct StagingQueue {
    pending: BTreeMap<PathBuf, bool>,
    running: BTreeMap<PathBuf, bool>,
    pub debounce: Option<Task<()>>,
    pub task: Option<Task<()>>,
    pub refresh_pending: bool,
}

impl StagingQueue {
    pub fn busy(&self) -> bool {
        !self.pending.is_empty() || !self.running.is_empty()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.running.clear();
        self.debounce = None;
        self.task = None;
        self.refresh_pending = false;
    }

    pub fn enqueue(
        &mut self,
        sources: &HashMap<PathBuf, Source>,
        selection: StageSelection<'_>,
        staged: bool,
    ) {
        let paths: Vec<_> = match selection {
            StageSelection::Files(paths) => paths.iter().map(PathBuf::from).collect(),
            StageSelection::Group(layer) => sources
                .values()
                .filter(|source| if layer { source.staged } else { source.unstaged })
                .map(|source| source.path.clone())
                .collect(),
            StageSelection::Directory { path, layer } => sources
                .values()
                .filter(|source| {
                    (if layer { source.staged } else { source.unstaged })
                        && source
                            .label
                            .strip_prefix(path)
                            .is_some_and(|suffix| suffix.starts_with('/'))
                })
                .map(|source| source.path.clone())
                .collect(),
        };
        self.enqueue_paths(sources, paths, staged);
    }

    pub fn enqueue_sources(
        &mut self,
        all_sources: &HashMap<PathBuf, Source>,
        selected: &[Source],
        staged: bool,
    ) {
        let paths: Vec<_> = selected.iter().map(|source| source.path.clone()).collect();
        self.enqueue_paths(all_sources, paths, staged);
    }

    fn enqueue_paths(
        &mut self,
        sources: &HashMap<PathBuf, Source>,
        paths: Vec<PathBuf>,
        staged: bool,
    ) {
        for path in paths {
            let Some(source) = sources.get(&path) else {
                continue;
            };
            if let Some(in_flight) = self.running.get(&path) {
                if *in_flight == staged {
                    self.pending.remove(&path);
                } else {
                    self.pending.insert(path, staged);
                }
            } else if let Some(queued) = self.pending.get(&path) {
                if *queued != staged {
                    self.pending.remove(&path);
                }
            } else if if staged {
                source.unstaged
            } else {
                source.staged
            } {
                self.pending.insert(path, staged);
            }
        }
        if self.pending.is_empty() {
            self.debounce = None;
        }
    }

    pub fn intents(&self) -> HashMap<String, bool> {
        self.running
            .iter()
            .chain(self.pending.iter())
            .map(|(path, staged)| (path.to_string_lossy().into_owned(), *staged))
            .collect()
    }

    pub fn take_batch(&mut self, sources: &HashMap<PathBuf, Source>) -> Option<(bool, Vec<Source>)> {
        self.pending.retain(|path, _| sources.contains_key(path));
        let staged = *self.pending.first_key_value()?.1;
        let batch: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, target)| **target == staged)
            .map(|(path, _)| sources[path].clone())
            .collect();
        for source in &batch {
            self.pending.remove(&source.path);
            self.running.insert(source.path.clone(), staged);
        }
        Some((staged, batch))
    }

    pub fn finish_ok(&mut self, needs_refresh: bool) {
        self.running.clear();
        self.refresh_pending |= needs_refresh;
    }

    pub fn finish_err(&mut self) {
        self.running.clear();
        self.pending.clear();
        self.debounce = None;
        self.refresh_pending = true;
    }
}

#[derive(Default)]
pub(super) struct ProjectChanges {
    pub snapshot: Option<ChangeSnapshot>,
    pub collapsed_directories: HashMap<String, HashSet<String>>,
    pub staging: StagingQueue,
    pub error: Option<String>,
}

impl ProjectChanges {
    pub fn toggle_directory(&mut self, path: &str, staged: Option<bool>) {
        let scope = match staged {
            Some(true) => "staged",
            Some(false) => "unstaged",
            None if self
                .snapshot
                .as_ref()
                .is_some_and(|s| !s.conflicts.is_empty()) =>
            {
                "conflicts"
            }
            None => "untracked",
        };
        let entry = self
            .collapsed_directories
            .entry(scope.to_owned())
            .or_default();
        if !entry.remove(path) {
            entry.insert(path.to_owned());
        }
    }

    pub fn busy(&self) -> bool {
        self.staging.busy()
    }

    pub fn enqueue(&mut self, selection: StageSelection<'_>, staged: bool) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        self.staging.enqueue(&snapshot.sources, selection, staged);
    }

    pub fn intents(&self) -> HashMap<String, bool> {
        self.staging.intents()
    }

    pub fn take_batch(&mut self) -> Option<(bool, Vec<Source>)> {
        let snapshot = self.snapshot.as_ref()?;
        self.staging.take_batch(&snapshot.sources)
    }

    pub fn complete(&mut self, result: Result<StageUpdate, String>) {
        match result {
            Ok(update) => {
                let needs_refresh = self
                    .snapshot
                    .as_mut()
                    .is_some_and(|snapshot| snapshot.apply(update));
                self.staging.finish_ok(needs_refresh);
            }
            Err(error) => {
                self.staging.finish_err();
                self.error = Some(format!("暂存区同步失败：{error}"));
            }
        }
    }
}
