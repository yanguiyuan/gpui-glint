//! Burst-safe local filesystem watcher for the project Changes panel.
//!
//! Filters out noisy build/cache directories and internal `.git/objects` churn,
//! flags bulk-tracked directories such as `vendor/` for extended settle windows,
//! and uses bounded(1) wakeups + atomic counters so event storms never flood the
//! UI thread or spawn overlapping `git status` scans.

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub(crate) const NORMAL_DEBOUNCE: Duration = Duration::from_millis(350);
pub(crate) const BULK_DEBOUNCE: Duration = Duration::from_millis(1500);
pub(crate) const BURST_EVENT_THRESHOLD: usize = 24;
pub(crate) const MIN_REFRESH_COOLDOWN: Duration = Duration::from_millis(500);
pub(crate) const MAX_REFRESH_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathRelevance {
    /// Ignored entirely (build caches, `.git/objects`, transient lock/temp files).
    Ignore,
    /// Normal source or Git metadata change (short debounce).
    Normal,
    /// Heavy directory that may be Git-tracked (e.g. `vendor/`): coalesce with a
    /// longer quiet window so bulk operations like `go mod vendor` finish first.
    Bulk,
}

const IGNORED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".cache",
    ".next",
    ".nuxt",
    ".turbo",
    ".gradle",
    ".idea",
    ".parcel-cache",
    ".svelte-kit",
    "cmake-build-debug",
    "cmake-build-release",
];

const BULK_DIRS: &[&str] = &["vendor", "third_party", "Pods", "bower_components"];

pub(crate) fn classify_path(root: &Path, path: &Path) -> PathRelevance {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let mut components = rel.components().filter_map(|c| match c {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });

    let Some(first) = components.next() else {
        return PathRelevance::Ignore;
    };

    if first == ".git" {
        return classify_git_subpath(components);
    }

    let mut is_bulk = false;
    let mut last_name = first;
    for part in std::iter::once(first).chain(components) {
        last_name = part;
        if IGNORED_DIRS.iter().any(|dir| part.eq_ignore_ascii_case(dir)) {
            return PathRelevance::Ignore;
        }
        if BULK_DIRS.iter().any(|dir| part.eq_ignore_ascii_case(dir)) {
            is_bulk = true;
        }
    }

    if is_transient_file(last_name) {
        return PathRelevance::Ignore;
    }

    if is_bulk {
        PathRelevance::Bulk
    } else {
        PathRelevance::Normal
    }
}

fn classify_git_subpath<'a>(mut parts: impl Iterator<Item = &'a str>) -> PathRelevance {
    let Some(second) = parts.next() else {
        return PathRelevance::Ignore;
    };
    if is_transient_file(second) || second.ends_with(".lock") {
        return PathRelevance::Ignore;
    }
    match second {
        "index" | "HEAD" | "MERGE_HEAD" | "REBASE_HEAD" | "CHERRY_PICK_HEAD" | "ORIG_HEAD"
        | "packed-refs" | "rebase-merge" | "rebase-apply" => PathRelevance::Normal,
        "refs" => {
            if parts.any(|p| p.ends_with(".lock")) {
                PathRelevance::Ignore
            } else {
                PathRelevance::Normal
            }
        }
        "logs" => {
            // Only care about stash reflog updates; ignore branch commit reflog noise
            // (which already accompanies HEAD/refs updates).
            let rest: Vec<&str> = parts.collect();
            if rest.len() >= 2 && rest[0] == "refs" && rest[1] == "stash" {
                PathRelevance::Normal
            } else {
                PathRelevance::Ignore
            }
        }
        // objects, hooks, info, modules, worktrees, etc.
        _ => PathRelevance::Ignore,
    }
}

fn is_transient_file(name: &str) -> bool {
    name == ".DS_Store"
        || name == "Thumbs.db"
        || name.starts_with(".#")
        || name.ends_with('~')
        || name.ends_with(".tmp")
        || name.ends_with(".swp")
        || name.ends_with(".swx")
        || name.ends_with(".part")
        || name.ends_with(".crdownload")
        || name.ends_with(".lock")
}

/// Adaptive cooldown based on the last refresh duration so slow `git status`
/// runs on huge repositories cannot saturate CPU.
pub(crate) fn cooldown_for_refresh(elapsed: Duration) -> Duration {
    elapsed
        .saturating_mul(2)
        .clamp(MIN_REFRESH_COOLDOWN, MAX_REFRESH_COOLDOWN)
}

pub(crate) fn debounce_for_batch(event_count: usize, bulk_touched: bool) -> Duration {
    if bulk_touched || event_count >= BURST_EVENT_THRESHOLD {
        BULK_DEBOUNCE
    } else {
        NORMAL_DEBOUNCE
    }
}

#[derive(Default)]
pub(crate) struct WatcherSignal {
    event_count: AtomicUsize,
    bulk_touched: AtomicBool,
    tree_dirty: AtomicBool,
}

impl WatcherSignal {
    pub(crate) fn record(&self, relevance: PathRelevance, tree_dirty: bool) {
        if relevance == PathRelevance::Ignore {
            return;
        }
        self.event_count.fetch_add(1, Ordering::Relaxed);
        if relevance == PathRelevance::Bulk {
            self.bulk_touched.store(true, Ordering::Relaxed);
        }
        if tree_dirty {
            self.tree_dirty.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn record_rescan(&self) {
        self.event_count.fetch_add(1, Ordering::Relaxed);
        self.bulk_touched.store(true, Ordering::Relaxed);
        self.tree_dirty.store(true, Ordering::Relaxed);
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.event_count.load(Ordering::Relaxed) > 0
    }

    pub(crate) fn take(&self) -> (usize, bool, bool) {
        let count = self.event_count.swap(0, Ordering::AcqRel);
        let bulk = self.bulk_touched.swap(false, Ordering::AcqRel);
        let tree_dirty = self.tree_dirty.swap(false, Ordering::AcqRel);
        (count, bulk, tree_dirty)
    }
}

pub(crate) struct ChangesWatcher {
    pub(crate) root: PathBuf,
    _watcher: RecommendedWatcher,
    pub(crate) signal: Arc<WatcherSignal>,
    wake_tx: async_channel::Sender<()>,
}

impl ChangesWatcher {
    pub(crate) fn start(root: PathBuf) -> notify::Result<(Self, async_channel::Receiver<()>)> {
        let signal = Arc::new(WatcherSignal::default());
        let (wake_tx, wake_rx) = async_channel::bounded::<()>(1);

        let external_git_dir = resolve_external_git_dir(&root);

        let cb_root = root.clone();
        let cb_git_dir = external_git_dir.clone();
        let cb_signal = signal.clone();
        let cb_wake = wake_tx.clone();

        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else {
                cb_signal.record_rescan();
                let _ = cb_wake.try_send(());
                return;
            };
            if event.need_rescan() {
                cb_signal.record_rescan();
                let _ = cb_wake.try_send(());
                return;
            }
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            let structural = matches!(
                event.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(notify::event::ModifyKind::Name(_))
                    | EventKind::Any
                    | EventKind::Other
            );
            let mut matched = false;
            for path in &event.paths {
                let (relevance, is_git_internal) = if let Some(git_dir) = cb_git_dir.as_deref()
                    && let Ok(rel) = path.strip_prefix(git_dir)
                {
                    let parts = rel.components().filter_map(|c| match c {
                        Component::Normal(name) => name.to_str(),
                        _ => None,
                    });
                    (classify_git_subpath(parts), true)
                } else {
                    let is_git = path
                        .strip_prefix(&cb_root)
                        .ok()
                        .and_then(|rel| rel.components().next())
                        .is_some_and(|c| matches!(c, Component::Normal(name) if name == ".git"));
                    (classify_path(&cb_root, path), is_git)
                };
                if relevance != PathRelevance::Ignore {
                    cb_signal.record(relevance, structural && !is_git_internal);
                    matched = true;
                }
            }
            if matched {
                let _ = cb_wake.try_send(());
            }
        })?;

        watcher.watch(&root, RecursiveMode::Recursive)?;
        if let Some(git_dir) = external_git_dir {
            let _ = watcher.watch(&git_dir, RecursiveMode::NonRecursive);
            let refs_dir = git_dir.join("refs");
            if refs_dir.is_dir() {
                let _ = watcher.watch(&refs_dir, RecursiveMode::Recursive);
            }
        }

        Ok((
            Self {
                root,
                _watcher: watcher,
                signal,
                wake_tx,
            },
            wake_rx,
        ))
    }

    pub(crate) fn wake(&self) {
        self.signal.record(PathRelevance::Normal, false);
        let _ = self.wake_tx.try_send(());
    }

    pub(crate) fn wake_tree(&self) {
        self.signal.record(PathRelevance::Normal, true);
        let _ = self.wake_tx.try_send(());
    }
}

/// If `root/.git` is a worktree pointer file (`gitdir: ...`), return the resolved
/// gitdir path when it sits outside `root` so `git add`/`commit`/`stash` still
/// trigger change refreshes.
fn resolve_external_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if !dot_git.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(&dot_git).ok()?;
    let target = content.trim().strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    let resolved = if Path::new(target).is_absolute() {
        PathBuf::from(target)
    } else {
        root.join(target)
    };
    if resolved.is_dir() && !resolved.starts_with(root) {
        Some(resolved)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_path_filters_build_dirs_and_flags_vendor_as_bulk() {
        let root = Path::new("/repo");
        assert_eq!(
            classify_path(root, Path::new("/repo/internal/app/chat.go")),
            PathRelevance::Normal
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/vendor/github.com/pkg/errors/errors.go")),
            PathRelevance::Bulk
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/third_party/protobuf/a.proto")),
            PathRelevance::Bulk
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/target/debug/glint.exe")),
            PathRelevance::Ignore
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/node_modules/react/index.js")),
            PathRelevance::Ignore
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/src/main.rs.swp")),
            PathRelevance::Ignore
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/objects/ab/123456")),
            PathRelevance::Ignore
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/index.lock")),
            PathRelevance::Ignore
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/index")),
            PathRelevance::Normal
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/HEAD")),
            PathRelevance::Normal
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/refs/heads/main")),
            PathRelevance::Normal
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/logs/refs/stash")),
            PathRelevance::Normal
        );
        assert_eq!(
            classify_path(root, Path::new("/repo/.git/logs/HEAD")),
            PathRelevance::Ignore
        );
    }

    #[test]
    fn debounce_and_cooldown_scale_for_bulk_updates() {
        assert_eq!(debounce_for_batch(1, false), NORMAL_DEBOUNCE);
        assert_eq!(debounce_for_batch(1, true), BULK_DEBOUNCE);
        assert_eq!(debounce_for_batch(BURST_EVENT_THRESHOLD, false), BULK_DEBOUNCE);

        assert_eq!(
            cooldown_for_refresh(Duration::from_millis(50)),
            MIN_REFRESH_COOLDOWN
        );
        assert_eq!(
            cooldown_for_refresh(Duration::from_millis(600)),
            Duration::from_millis(1200)
        );
        assert_eq!(
            cooldown_for_refresh(Duration::from_secs(10)),
            MAX_REFRESH_COOLDOWN
        );
    }
}
