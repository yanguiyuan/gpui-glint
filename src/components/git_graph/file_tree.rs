use super::*;

#[derive(Default)]
pub(super) struct BranchFileTreeNode {
    pub(super) directories: std::collections::BTreeMap<String, BranchFileTreeNode>,
    pub(super) files: std::collections::BTreeMap<String, Vec<usize>>,
    pub(super) count: usize,
}

pub(super) fn build_branch_file_tree_rows(
    files: &GitBranchFiles,
    collapsed: &std::collections::HashSet<String>,
) -> Vec<ChangeRow> {
    let mut root = BranchFileTreeNode::default();
    let display_paths: Vec<String> = files
        .files
        .iter()
        .map(|file| crate::paths::display_path(&file.path).replace('\\', "/"))
        .collect();
    for (index, display) in display_paths.iter().enumerate() {
        let mut parts = display.split('/').filter(|p| !p.is_empty()).peekable();
        let mut node = &mut root;
        node.count += 1;
        let mut inserted = false;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                node.files.entry(part.to_owned()).or_default().push(index);
                inserted = true;
            } else {
                node = node.directories.entry(part.to_owned()).or_default();
                node.count += 1;
            }
        }
        if !inserted {
            node.files.entry(display.clone()).or_default().push(index);
        }
    }

    fn flatten(
        node: &BranchFileTreeNode,
        prefix: &str,
        depth: usize,
        files: &GitBranchFiles,
        collapsed: &std::collections::HashSet<String>,
        rows: &mut Vec<ChangeRow>,
    ) {
        for (dir_name, child) in &node.directories {
            let mut path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            let mut label = dir_name.clone();
            let mut child = child;
            while child.files.is_empty()
                && child.directories.len() == 1
                && !collapsed.contains(&path)
            {
                let (next_label, next) = child.directories.first_key_value().unwrap();
                path.push('/');
                path.push_str(next_label);
                label.push('/');
                label.push_str(next_label);
                child = next;
            }
            let is_collapsed = collapsed.contains(&path);
            rows.push(ChangeRow::Directory {
                path: path.clone(),
                label,
                depth,
                count: child.count,
                collapsed: is_collapsed,
                staged: None,
            });
            if !is_collapsed {
                flatten(child, &path, depth + 1, files, collapsed, rows);
            }
        }
        for (file_name, indices) in &node.files {
            for &index in indices {
                let file = &files.files[index];
                let untracked = files.untracked.contains(&file.path);
                rows.push(ChangeRow::File {
                    path: file.path.clone(),
                    label: file_name.clone(),
                    depth,
                    status: if untracked {
                        Some(crate::components::ChangeStatus::Untracked)
                    } else {
                        file.status
                    },
                    staged: false,
                    additions: file.additions,
                    deletions: file.deletions,
                    binary: !untracked && file.additions.is_none(),
                });
            }
        }
    }

    let mut rows = Vec::with_capacity(files.files.len());
    flatten(&root, "", 0, files, collapsed, &mut rows);
    rows
}

pub(super) enum CommitFileTreeRow {
    Directory {
        path: String,
        label: String,
        depth: usize,
        count: usize,
        collapsed: bool,
    },
    File {
        index: usize,
        label: String,
        depth: usize,
    },
}

pub(super) fn build_commit_file_tree_rows(
    files: &[GitCommitFile],
    collapsed: &std::collections::HashSet<String>,
) -> (Vec<CommitFileTreeRow>, Vec<String>) {
    let mut root = BranchFileTreeNode::default();
    let display_paths: Vec<String> = files
        .iter()
        .map(|file| crate::paths::display_path(&file.path).replace('\\', "/"))
        .collect();
    for (index, display) in display_paths.iter().enumerate() {
        let mut parts = display.split('/').filter(|p| !p.is_empty()).peekable();
        let mut node = &mut root;
        node.count += 1;
        let mut inserted = false;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                node.files.entry(part.to_owned()).or_default().push(index);
                inserted = true;
            } else {
                node = node.directories.entry(part.to_owned()).or_default();
                node.count += 1;
            }
        }
        if !inserted {
            node.files.entry(display.clone()).or_default().push(index);
        }
    }

    fn flatten(
        node: &BranchFileTreeNode,
        prefix: &str,
        depth: usize,
        collapsed: &std::collections::HashSet<String>,
        rows: &mut Vec<CommitFileTreeRow>,
        all_dirs: &mut Vec<String>,
    ) {
        for (dir_name, child) in &node.directories {
            let mut path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            let mut label = dir_name.clone();
            let mut child = child;
            while child.files.is_empty()
                && child.directories.len() == 1
                && !collapsed.contains(&path)
            {
                let (next_label, next) = child.directories.first_key_value().unwrap();
                path.push('/');
                path.push_str(next_label);
                label.push('/');
                label.push_str(next_label);
                child = next;
            }
            all_dirs.push(path.clone());
            let is_collapsed = collapsed.contains(&path);
            rows.push(CommitFileTreeRow::Directory {
                path: path.clone(),
                label,
                depth,
                count: child.count,
                collapsed: is_collapsed,
            });
            if !is_collapsed {
                flatten(child, &path, depth + 1, collapsed, rows, all_dirs);
            }
        }
        for (file_name, indices) in &node.files {
            for &index in indices {
                rows.push(CommitFileTreeRow::File {
                    index,
                    label: file_name.clone(),
                    depth,
                });
            }
        }
    }

    let mut rows = Vec::with_capacity(files.len());
    let mut all_dirs = Vec::new();
    flatten(&root, "", 0, collapsed, &mut rows, &mut all_dirs);
    (rows, all_dirs)
}
