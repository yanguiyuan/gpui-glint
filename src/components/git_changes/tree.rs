//! Builds compacted staged/unstaged directory rows for [`ChangeNavigation`].

use super::types::GitChangeEntry;
use crate::components::ChangeRow;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct DirNode<'a> {
    directories: BTreeMap<String, DirNode<'a>>,
    files: Vec<(String, &'a GitChangeEntry)>,
}

impl<'a> DirNode<'a> {
    fn file_count(&self) -> usize {
        self.files.len()
            + self
                .directories
                .values()
                .map(DirNode::file_count)
                .sum::<usize>()
    }
}

/// Groups `entries` into staged (`已暂存`) and unstaged (`未暂存`) layers,
/// compacting single-child directory chains (e.g. `crates/glint-ide/src`).
pub fn build_change_rows(
    entries: &[GitChangeEntry],
    collapsed_dirs: &HashSet<(bool, String)>,
) -> Vec<ChangeRow> {
    let mut rows = Vec::new();
    for (layer, title) in [(true, "已暂存"), (false, "未暂存")] {
        let layer_entries: Vec<&GitChangeEntry> =
            entries.iter().filter(|e| e.staged == layer).collect();
        if layer_entries.is_empty() {
            continue;
        }
        rows.push(ChangeRow::Group {
            title: title.to_owned(),
            count: layer_entries.len(),
            staged: Some(layer),
        });
        let mut root = DirNode::default();
        for entry in layer_entries {
            let norm = entry.path.replace('\\', "/");
            let mut parts: Vec<&str> = norm.split('/').filter(|p| !p.is_empty()).collect();
            let Some(file_name) = parts.pop() else {
                continue;
            };
            let mut cursor = &mut root;
            for part in parts {
                cursor = cursor.directories.entry(part.to_owned()).or_default();
            }
            cursor.files.push((file_name.to_owned(), entry));
        }
        flatten_node(&root, "", 0, layer, collapsed_dirs, &mut rows);
    }
    rows
}

fn flatten_node(
    node: &DirNode<'_>,
    prefix: &str,
    depth: usize,
    layer: bool,
    collapsed_dirs: &HashSet<(bool, String)>,
    rows: &mut Vec<ChangeRow>,
) {
    for (name, child) in &node.directories {
        let mut label = name.clone();
        let mut full_path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let mut current = child;
        while current.files.is_empty() && current.directories.len() == 1 {
            let (next_name, next_node) = current.directories.iter().next().unwrap();
            label = format!("{label}/{next_name}");
            full_path = format!("{full_path}/{next_name}");
            current = next_node;
        }
        let collapsed = collapsed_dirs.contains(&(layer, full_path.clone()));
        rows.push(ChangeRow::Directory {
            path: full_path.clone(),
            label,
            depth,
            count: current.file_count(),
            collapsed,
            staged: Some(layer),
        });
        if !collapsed {
            flatten_node(current, &full_path, depth + 1, layer, collapsed_dirs, rows);
        }
    }

    let mut files: Vec<&(String, &GitChangeEntry)> = node.files.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (file_name, entry) in files {
        rows.push(ChangeRow::File {
            path: entry.path.clone(),
            label: file_name.clone(),
            depth,
            status: Some(entry.status),
            staged: entry.staged,
            additions: entry.additions,
            deletions: entry.deletions,
            binary: entry.binary,
        });
    }
}
