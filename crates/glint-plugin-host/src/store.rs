use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

const MIGRATED_KEY: &str = "migrated_from_api_v1";

pub struct PluginStateStore {
    connection: Connection,
}

impl PluginStateStore {
    pub fn default_path() -> Result<PathBuf, String> {
        if let Some(path) = std::env::var_os("GLINT_PLUGIN_DB_PATH") {
            return Ok(path.into());
        }
        Ok(crate::data_dir()?.join("plugins.sqlite3"))
    }

    pub fn legacy_api_db_path() -> Result<PathBuf, String> {
        if let Some(path) = std::env::var_os("GLINT_API_DB_PATH") {
            return Ok(path.into());
        }
        Ok(crate::data_dir()?.join("workspace.sqlite3"))
    }

    pub fn open_default() -> Result<Self, String> {
        let path = Self::default_path()?;
        let legacy = Self::legacy_api_db_path().ok();
        Self::open_with_legacy_migration(&path, legacy.as_deref())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let connection = Connection::open(path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Self::from_connection(connection)
    }

    pub fn open_with_legacy_migration(
        path: &Path,
        legacy_path: Option<&Path>,
    ) -> Result<Self, String> {
        let store = Self::open(path)?;
        if let Some(legacy) = legacy_path
            && legacy.is_file()
            && !paths_equal(path, legacy)
        {
            store.migrate_from_legacy_api_db(legacy);
        }
        Ok(store)
    }

    pub fn memory() -> Result<Self, String> {
        Self::from_connection(Connection::open_in_memory().map_err(|e| e.to_string())?)
    }

    fn from_connection(connection: Connection) -> Result<Self, String> {
        glint_runtime::sqlite::configure_wal(&connection, Duration::from_secs(2))
            .map_err(|e| e.to_string())?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS disabled_plugins (family TEXT PRIMARY KEY NOT NULL);
                 CREATE TABLE IF NOT EXISTS agent_plugin_approvals (fingerprint TEXT PRIMARY KEY NOT NULL);
                 CREATE TABLE IF NOT EXISTS plugin_settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS plugin_sessions (plugin_id TEXT NOT NULL, cache_key TEXT NOT NULL, value_json TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (plugin_id, cache_key));",
            )
            .map_err(|e| e.to_string())?;
        Ok(Self { connection })
    }

    fn migrate_from_legacy_api_db(&self, legacy_path: &Path) {
        let already: bool = self
            .connection
            .query_row(
                "SELECT value FROM meta WHERE key=?1",
                [MIGRATED_KEY],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .is_some_and(|v| v == "1");
        if already {
            return;
        }
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let Ok(legacy) = Connection::open_with_flags(legacy_path, flags) else {
            return;
        };
        let _ = legacy.busy_timeout(Duration::from_secs(2));

        // 1. disabled_plugins
        if let Ok(mut stmt) = legacy.prepare("SELECT family FROM disabled_plugins")
            && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
        {
            for family in rows.flatten() {
                let _ = self.connection.execute(
                    "INSERT OR IGNORE INTO disabled_plugins(family) VALUES(?1)",
                    [family],
                );
            }
        }
        // 2. agent_plugin_approvals
        if let Ok(mut stmt) = legacy.prepare("SELECT fingerprint FROM agent_plugin_approvals")
            && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
        {
            for fp in rows.flatten() {
                let _ = self.connection.execute(
                    "INSERT OR IGNORE INTO agent_plugin_approvals(fingerprint) VALUES(?1)",
                    [fp],
                );
            }
        }
        // 3. plugin_settings
        if let Ok(mut stmt) = legacy.prepare("SELECT key, value FROM plugin_settings")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
        {
            for (key, value) in rows.flatten() {
                let _ = self.connection.execute(
                    "INSERT OR IGNORE INTO plugin_settings(key, value) VALUES(?1, ?2)",
                    [key, value],
                );
            }
        }
        // 4. plugin_sessions
        if let Ok(mut stmt) =
            legacy.prepare("SELECT plugin_id, cache_key, value_json, updated_at FROM plugin_sessions")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
        {
            for (plugin_id, cache_key, value_json, updated_at) in rows.flatten() {
                let _ = self.connection.execute(
                    "INSERT OR IGNORE INTO plugin_sessions(plugin_id, cache_key, value_json, updated_at) VALUES(?1, ?2, ?3, ?4)",
                    rusqlite::params![plugin_id, cache_key, value_json, updated_at],
                );
            }
        }

        let _ = self.connection.execute(
            "INSERT INTO meta(key, value) VALUES(?1, '1')
             ON CONFLICT(key) DO UPDATE SET value='1'",
            [MIGRATED_KEY],
        );
    }

    pub fn disabled_plugins(&self) -> Result<HashSet<String>, String> {
        let mut statement = self
            .connection
            .prepare("SELECT family FROM disabled_plugins")
            .map_err(|e| e.to_string())?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn set_plugin_enabled(&self, family: &str, enabled: bool) -> Result<(), String> {
        if enabled {
            self.connection
                .execute("DELETE FROM disabled_plugins WHERE family=?1", [family])
        } else {
            self.connection.execute(
                "INSERT OR IGNORE INTO disabled_plugins(family) VALUES(?1)",
                [family],
            )
        }
        .map(|_| ())
        .map_err(|e| format!("无法保存插件启用状态：{e}"))
    }

    pub fn plugin_settings(&self) -> Result<BTreeMap<String, String>, String> {
        let mut statement = self
            .connection
            .prepare("SELECT key, value FROM plugin_settings")
            .map_err(|e| e.to_string())?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn set_plugin_setting(&self, key: &str, value: &str) -> Result<(), String> {
        if key.is_empty() || key.len() > 300 || value.len() > 4096 {
            return Err("插件配置无效".into());
        }
        if value.trim().is_empty() {
            self.connection
                .execute("DELETE FROM plugin_settings WHERE key=?1", [key])
        } else {
            self.connection.execute(
                "INSERT INTO plugin_settings(key,value) VALUES(?1,?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [key, value],
            )
        }
        .map(|_| ())
        .map_err(|e| format!("无法保存插件配置：{e}"))
    }

    pub fn plugin_sessions(&self) -> Result<BTreeMap<String, BTreeMap<String, Value>>, String> {
        let mut statement = self
            .connection
            .prepare("SELECT plugin_id, cache_key, value_json FROM plugin_sessions")
            .map_err(|e| e.to_string())?;
        let mut map: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (plugin_id, cache_key, value_json) = row.map_err(|e| e.to_string())?;
            if let Ok(value) = serde_json::from_str::<Value>(&value_json) {
                map.entry(plugin_id).or_default().insert(cache_key, value);
            }
        }
        Ok(map)
    }

    pub fn set_plugin_session(
        &self,
        plugin_id: &str,
        cache_key: &str,
        value: Option<&Value>,
    ) -> Result<(), String> {
        if plugin_id.is_empty()
            || plugin_id.len() > 200
            || cache_key.is_empty()
            || cache_key.len() > 300
        {
            return Err("插件会话键无效".into());
        }
        match value {
            None => self.connection.execute(
                "DELETE FROM plugin_sessions WHERE plugin_id=?1 AND cache_key=?2",
                [plugin_id, cache_key],
            ),
            Some(val) => {
                let json =
                    serde_json::to_string(val).map_err(|e| format!("序列化会话失败：{e}"))?;
                if json.len() > 32 * 1024 {
                    return Err("插件会话数据过大".into());
                }
                let now = chrono::Utc::now().timestamp();
                self.connection.execute(
                    "INSERT INTO plugin_sessions(plugin_id,cache_key,value_json,updated_at) VALUES(?1,?2,?3,?4)
                     ON CONFLICT(plugin_id,cache_key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
                    rusqlite::params![plugin_id, cache_key, json, now],
                )
            }
        }
        .map(|_| ())
        .map_err(|e| format!("无法保存插件会话：{e}"))
    }

    pub fn approved_agent_plugins(&self) -> Result<HashSet<String>, String> {
        let mut statement = self
            .connection
            .prepare("SELECT fingerprint FROM agent_plugin_approvals")
            .map_err(|e| e.to_string())?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn set_agent_plugin_approved(
        &self,
        fingerprint: &str,
        approved: bool,
    ) -> Result<(), String> {
        let sql = if approved {
            "INSERT OR IGNORE INTO agent_plugin_approvals(fingerprint) VALUES(?1)"
        } else {
            "DELETE FROM agent_plugin_approvals WHERE fingerprint=?1"
        };
        self.connection
            .execute(sql, [fingerprint])
            .map(|_| ())
            .map_err(|e| format!("无法保存 Agent 插件授权：{e}"))
    }
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}
