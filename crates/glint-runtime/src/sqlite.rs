use rusqlite::Connection;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use thiserror::Error;

/// Errors raised while opening or configuring SQLite databases.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("文件系统错误：{0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite 错误：{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("无法启用 SQLite WAL：{0}")]
    WalInit(String),
}

impl StorageError {
    /// Returns `true` when SQLite reported a transient lock or busy condition.
    pub fn is_busy_or_locked(&self) -> bool {
        match self {
            Self::Sqlite(error) => is_busy_or_locked(error),
            Self::WalInit(message) => {
                message.contains("database is locked") || message.contains("database is busy")
            }
            Self::Io(_) => false,
        }
    }
}

/// Returns `true` when `error` is a SQLite `BUSY` or `LOCKED` error code.
pub fn is_busy_or_locked(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Configures `busy_timeout`, `foreign_keys=ON`, `synchronous=NORMAL`, and WAL mode
/// on an already-opened connection (leaving `:memory:` connections in `"memory"` mode).
pub fn configure_wal(connection: &Connection, busy_timeout: Duration) -> Result<(), StorageError> {
    connection.busy_timeout(busy_timeout)?;
    connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    let journal: String = connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if journal.eq_ignore_ascii_case("memory") || journal.eq_ignore_ascii_case("wal") {
        return Ok(());
    }
    // Simultaneous first opens may race while switching journal modes.
    // SQLite can report BUSY here without invoking the busy handler.
    let deadline = Instant::now() + busy_timeout.min(Duration::from_secs(15));
    loop {
        match connection.execute_batch("PRAGMA journal_mode=WAL;") {
            Ok(()) => return Ok(()),
            Err(error) if is_busy_or_locked(&error) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(StorageError::WalInit(error.to_string())),
        }
    }
}

/// Creates parent directories if needed, opens `path`, and configures WAL + foreign keys.
pub fn open_wal(path: &Path, busy_timeout: Duration) -> Result<Connection, StorageError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let connection = Connection::open(path)?;
    configure_wal(&connection, busy_timeout)?;
    Ok(connection)
}

/// Per-path mutex registry backed by `Weak` references so unused entries are reclaimed.
#[derive(Default)]
pub struct PathLocks {
    locks: Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>,
}

impl PathLocks {
    /// Creates an empty path-lock registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a shared mutex keyed by the canonicalized parent directory and filename of `path`.
    pub fn lock_for(&self, path: &Path) -> Arc<Mutex<()>> {
        let key = lock_key(path);
        let mut map = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            return existing;
        }
        if map.len() > 32 {
            map.retain(|_, weak| weak.strong_count() > 0);
        }
        let lock = Arc::new(Mutex::new(()));
        map.insert(key, Arc::downgrade(&lock));
        lock
    }
}

fn lock_key(db_path: &Path) -> PathBuf {
    let parent = db_path
        .parent()
        .and_then(|dir| dir.canonicalize().ok())
        .or_else(|| db_path.parent().map(Path::to_path_buf));
    match (parent, db_path.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => db_path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_wal_enables_wal_and_foreign_keys() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("nested/state.sqlite3");
        let conn = open_wal(&db_path, Duration::from_secs(5)).unwrap();
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        assert_eq!(fk, 1);
    }

    #[test]
    fn configure_wal_keeps_in_memory_databases_working() {
        let conn = Connection::open_in_memory().unwrap();
        configure_wal(&conn, Duration::from_secs(2)).unwrap();
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "memory");
        assert_eq!(fk, 1);
    }

    #[test]
    fn path_locks_reuses_live_mutex_and_prunes_dead_entries() {
        let locks = PathLocks::new();
        let dir = tempfile::tempdir().unwrap();
        let path_a = dir.path().join("a.sqlite3");
        let a1 = locks.lock_for(&path_a);
        let a2 = locks.lock_for(&path_a);
        assert!(Arc::ptr_eq(&a1, &a2));
        drop(a1);
        drop(a2);

        for i in 0..40 {
            let _ = locks.lock_for(&dir.path().join(format!("ephemeral-{i}.sqlite3")));
        }
        let map = locks.locks.lock().unwrap();
        assert!(
            map.len() < 16,
            "expected dead locks to be evicted periodically, got {}",
            map.len()
        );
    }
}
