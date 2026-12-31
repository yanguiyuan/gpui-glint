//! Pluggable directory tree loader trait and default local filesystem + Git
//! status backend.

use crate::components::{FilePreviewEntry, TreeGitStatus};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

/// Default maximum number of entries loaded per directory.
pub const DEFAULT_MAX_ENTRIES: usize = 1000;

/// Directory tree entry (aliases [`FilePreviewEntry`] for zero-cost interop).
pub type FileTreeEntry = FilePreviewEntry;

/// Boxed `Send` future returned by [`FileTreeLoader`] methods.
pub type FileTreeFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;

/// Result of reading a single directory level.
#[derive(Clone, Debug, Default)]
pub struct FileTreeLoadPage {
    pub entries: Vec<FileTreeEntry>,
    pub truncated: bool,
}

/// Pluggable data source for [`super::FileTreePanel`].
///
/// The default [`LocalFileTreeLoader`] reads local directories via `std::fs`
/// and optionally queries `git status`. Hosts with custom transports (e.g. SSH
/// remotes or virtual workspaces) can supply their own implementation.
pub trait FileTreeLoader: Send + Sync + 'static {
    fn read_directory(&self, root: PathBuf, dir_path: String) -> FileTreeFuture<FileTreeLoadPage>;

    fn load_git_statuses(&self, _root: PathBuf) -> FileTreeFuture<HashMap<String, TreeGitStatus>> {
        Box::pin(async { Ok(HashMap::new()) })
    }
}

/// Default [`FileTreeLoader`] backed by local `std::fs::read_dir` and `git status`.
#[derive(Clone, Debug)]
pub struct LocalFileTreeLoader {
    pub max_entries: usize,
    pub show_hidden: bool,
    pub load_git_status: bool,
}

impl Default for LocalFileTreeLoader {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
            show_hidden: true,
            load_git_status: true,
        }
    }
}

impl FileTreeLoader for LocalFileTreeLoader {
    fn read_directory(&self, _root: PathBuf, dir_path: String) -> FileTreeFuture<FileTreeLoadPage> {
        let max_entries = self.max_entries.max(1);
        let show_hidden = self.show_hidden;
        Box::pin(async move { read_local_directory(&dir_path, max_entries, show_hidden) })
    }

    fn load_git_statuses(&self, root: PathBuf) -> FileTreeFuture<HashMap<String, TreeGitStatus>> {
        let enabled = self.load_git_status;
        Box::pin(async move {
            if !enabled {
                return Ok(HashMap::new());
            }
            load_local_git_statuses(&root)
        })
    }
}

fn read_local_directory(
    dir_path: &str,
    max_entries: usize,
    show_hidden: bool,
) -> Result<FileTreeLoadPage, String> {
    let dir = Path::new(dir_path);
    if !dir.is_dir() {
        return Err("目录不存在或不可访问".to_owned());
    }
    let mut entries = Vec::new();
    let iter = std::fs::read_dir(dir).map_err(|_| "无法读取目录".to_owned())?;
    for item in iter {
        let item = item.map_err(|_| "无法读取目录条目".to_owned())?;
        let name = item.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = item.path();
        entries.push(FileTreeEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            directory: path.is_dir(),
            previewable: path.is_file(),
        });
        if entries.len() > max_entries {
            break;
        }
    }
    entries.sort_by(|a, b| b.directory.cmp(&a.directory).then(a.name.cmp(&b.name)));
    let truncated = entries.len() > max_entries;
    entries.truncate(max_entries);
    Ok(FileTreeLoadPage { entries, truncated })
}

fn load_local_git_statuses(root: &Path) -> Result<HashMap<String, TreeGitStatus>, String> {
    let Ok(top_out) = crate::process::background_command("git")
        .current_dir(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
    else {
        return Ok(HashMap::new());
    };
    if !top_out.status.success() {
        return Ok(HashMap::new());
    }
    let Ok(top_str) = std::str::from_utf8(&top_out.stdout) else {
        return Ok(HashMap::new());
    };
    let Ok(repo_top) = PathBuf::from(top_str.trim_end_matches(['\r', '\n'])).canonicalize() else {
        return Ok(HashMap::new());
    };
    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let output = crate::process::background_command("git")
        .current_dir(&repo_top)
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ])
        .output()
        .map_err(|e| format!("无法执行 git：{e}"))?;
    if !output.status.success() {
        return Ok(HashMap::new());
    }

    let mut statuses = HashMap::<String, TreeGitStatus>::new();
    let merge = |map: &mut HashMap<String, TreeGitStatus>, path: &Path, status: TreeGitStatus| {
        let key = path.to_string_lossy().into_owned();
        map.entry(key)
            .and_modify(|existing| {
                if status.priority() > existing.priority() {
                    *existing = status;
                }
            })
            .or_insert(status);
    };

    let mut fields = output.stdout.split(|b| *b == 0);
    while let Some(record) = fields.next() {
        if record.len() < 4 || record[2] != b' ' {
            continue;
        }
        let x = record[0];
        let y = record[1];
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let _ = fields.next();
        }
        let Ok(raw_rel) = std::str::from_utf8(&record[3..]) else {
            continue;
        };
        let rel = raw_rel.trim_end_matches(['/', '\\']);
        if rel.is_empty() {
            continue;
        }
        let status = match (x, y) {
            (b'!', b'!') => TreeGitStatus::Ignored,
            (b'?', b'?') => TreeGitStatus::Untracked,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => TreeGitStatus::Conflict,
            _ if x == b'M' || y == b'M' => TreeGitStatus::Modified,
            _ if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') => TreeGitStatus::Renamed,
            _ if x == b'A' || y == b'A' => TreeGitStatus::Added,
            _ if x == b'D' || y == b'D' => TreeGitStatus::Deleted,
            _ => TreeGitStatus::Modified,
        };

        let abs_canon = repo_top.join(rel);
        let Ok(rel_to_view) = abs_canon.strip_prefix(&canon_root) else {
            continue;
        };
        if rel_to_view.as_os_str().is_empty() {
            continue;
        }
        let display_path = root.join(rel_to_view);
        merge(&mut statuses, &display_path, status);
        if status != TreeGitStatus::Ignored {
            let mut parent = display_path.parent();
            while let Some(dir) = parent {
                if dir == root || !dir.starts_with(root) {
                    break;
                }
                merge(&mut statuses, dir, status);
                parent = dir.parent();
            }
        }
    }
    Ok(statuses)
}
