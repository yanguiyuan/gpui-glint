//! Local SQLite state. Legacy JSON is imported by each domain only after it
//! has been parsed and validated; original files remain untouched.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

pub fn path(anchor: &Path) -> PathBuf {
    anchor
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("glint-agent.sqlite3")
}

fn write_mutex(db_path: &Path) -> Arc<Mutex<()>> {
    static WRITE_LOCKS: OnceLock<glint_runtime::sqlite::PathLocks> = OnceLock::new();
    WRITE_LOCKS.get_or_init(Default::default).lock_for(db_path)
}

pub(crate) fn is_lock_error_message(message: &str) -> bool {
    message.contains("database is locked")
        || message.contains("database table is locked")
        || message.contains("database schema is locked")
}

fn retry_on_lock<T>(mut f: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut backoff = Duration::from_millis(10);
    loop {
        match f() {
            Ok(value) => return Ok(value),
            Err(error) if is_lock_error_message(&error) && Instant::now() < deadline => {
                tracing::warn!(error = %error, backoff_ms = backoff.as_millis() as u64, "retrying SQLite operation after lock conflict");
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_millis(150));
            }
            Err(error) => return Err(error),
        }
    }
}

fn open_raw(anchor: &Path) -> Result<(PathBuf, Connection), String> {
    let db_path = path(anchor);
    let connection =
        glint_runtime::sqlite::open_wal(&db_path, Duration::from_secs(15)).map_err(|error| {
            match error {
                glint_runtime::sqlite::StorageError::WalInit(message) => {
                    format!("无法启用 SQLite WAL：{message}")
                }
                other => other.to_string(),
            }
        })?;
    Ok((db_path, connection))
}

const SCHEMA_VERSION: u32 = 5;

fn ensure_schema_inner(connection: &Connection) -> Result<(), String> {
    let version: u32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if version > SCHEMA_VERSION {
        return Err("数据库版本高于当前应用，请使用较新版本打开".into());
    }
    if version < 2 {
        connection
            .execute_batch("BEGIN IMMEDIATE;")
            .map_err(|error| error.to_string())?;
        let version: u32 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if version == 0 {
            connection.execute_batch(r#"CREATE TABLE app_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE projects(path TEXT PRIMARY KEY, ordinal INTEGER NOT NULL);
CREATE TABLE sessions(id TEXT PRIMARY KEY, ordinal INTEGER NOT NULL, project TEXT, title TEXT NOT NULL, updated TEXT NOT NULL, draft TEXT NOT NULL, payload TEXT NOT NULL);
CREATE INDEX sessions_project ON sessions(project, updated DESC);
CREATE TABLE messages(session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL, time TEXT NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(session_id, ordinal));
CREATE TABLE providers(id TEXT PRIMARY KEY, ordinal INTEGER NOT NULL, payload TEXT NOT NULL);
CREATE TABLE schedules(id TEXT PRIMARY KEY, run_at INTEGER NOT NULL, enabled INTEGER NOT NULL, running INTEGER NOT NULL, payload TEXT NOT NULL);
CREATE INDEX schedules_due ON schedules(enabled, running, run_at);
CREATE TABLE memories(id TEXT PRIMARY KEY, project TEXT, title TEXT NOT NULL, summary TEXT NOT NULL, content TEXT NOT NULL, keywords TEXT NOT NULL, terms TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, source TEXT NOT NULL, fingerprint TEXT NOT NULL, UNIQUE(project, fingerprint));
CREATE VIRTUAL TABLE memory_fts USING fts5(id UNINDEXED, terms, tokenize='unicode61');
CREATE VIRTUAL TABLE memory_grams USING fts5(id UNINDEXED, terms, tokenize='unicode61');
CREATE UNIQUE INDEX memory_unique_scope ON memories(ifnull(project,''),fingerprint);
CREATE TABLE memory_settings(id INTEGER PRIMARY KEY CHECK(id=1), payload TEXT NOT NULL);
CREATE TABLE memory_cursors(session_id TEXT PRIMARY KEY, message_count INTEGER NOT NULL, byte_offset INTEGER NOT NULL DEFAULT 0);
CREATE TABLE memory_archive_jobs(id TEXT PRIMARY KEY, scheduled_day TEXT NOT NULL, status TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT, error TEXT, lease_until TEXT);
CREATE INDEX memory_archive_day ON memory_archive_jobs(scheduled_day, status);
PRAGMA user_version=2;"#).map_err(|e| e.to_string())?;
        }
        if version == 1 {
            connection.execute_batch("CREATE VIRTUAL TABLE memory_grams USING fts5(id UNINDEXED,terms,tokenize='unicode61'); CREATE UNIQUE INDEX memory_unique_scope ON memories(ifnull(project,''),fingerprint); ALTER TABLE memory_cursors ADD COLUMN byte_offset INTEGER NOT NULL DEFAULT 0; ALTER TABLE memory_archive_jobs ADD COLUMN lease_until TEXT; PRAGMA user_version=2;").map_err(|e|e.to_string())?;
        }
        connection
            .execute_batch("COMMIT;")
            .map_err(|error| error.to_string())?;
    }
    if version < 3 {
        connection
            .execute_batch(crate::partners::SCHEMA)
            .map_err(|e| e.to_string())?;
    }
    if version < 4 {
        connection.execute_batch("BEGIN IMMEDIATE;
            CREATE TABLE IF NOT EXISTS partner_group_memories(memory_id TEXT PRIMARY KEY REFERENCES partner_memories(id) ON DELETE CASCADE);
            PRAGMA user_version=4;
            COMMIT;").map_err(|e| e.to_string())?;
    }
    if version < 5 {
        connection
            .execute_batch(
                "BEGIN IMMEDIATE;
            CREATE TABLE IF NOT EXISTS workflows(
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                project TEXT,
                updated_at TEXT NOT NULL,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS workflow_runs(
                id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
                status TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                payload TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS workflow_runs_workflow ON workflow_runs(workflow_id, updated_at DESC);
            CREATE INDEX IF NOT EXISTS workflow_runs_status ON workflow_runs(status, updated_at DESC);
            PRAGMA user_version=5;
            COMMIT;",
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn ensure_schema(connection: &Connection) -> Result<(), String> {
    let result = ensure_schema_inner(connection);
    if result.is_err() && !connection.is_autocommit() {
        let _ = connection.execute_batch("ROLLBACK;");
    }
    result
}

pub fn open(anchor: &Path) -> Result<Connection, String> {
    retry_on_lock(|| {
        let (db_path, connection) = open_raw(anchor)?;
        let version: u32 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if version > SCHEMA_VERSION {
            return Err("数据库版本高于当前应用，请使用较新版本打开".into());
        }
        if version < SCHEMA_VERSION {
            let mutex = write_mutex(&db_path);
            let _guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
            ensure_schema(&connection)?;
        }
        Ok(connection)
    })
}

/// Serialize in-process SQLite writes per database file and retry transient lock contention.
pub fn write<T>(
    anchor: &Path,
    mut f: impl FnMut(&mut Connection) -> Result<T, String>,
) -> Result<T, String> {
    let db_path = path(anchor);
    let mutex = write_mutex(&db_path);
    let _guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    retry_on_lock(|| {
        let (_, mut connection) = open_raw(anchor)?;
        ensure_schema(&connection)?;
        f(&mut connection)
    })
}

/// Serialize an `IMMEDIATE` write transaction per database file and retry transient lock contention.
pub fn write_transaction<T>(
    anchor: &Path,
    mut f: impl FnMut(&rusqlite::Transaction<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let db_path = path(anchor);
    let mutex = write_mutex(&db_path);
    let _guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    retry_on_lock(|| {
        let (_, mut connection) = open_raw(anchor)?;
        ensure_schema(&connection)?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let value = f(&transaction)?;
        transaction.commit().map_err(|e| e.to_string())?;
        Ok(value)
    })
}

pub(crate) fn table_exists(connection: &Connection, name: &str) -> Result<bool, String> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [name],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())
}

// Kept separate from provider JSON so generic config views/exports omit keys.
fn ensure_provider_secrets_table(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS provider_secrets(credential_id TEXT PRIMARY KEY, secret TEXT NOT NULL);",
        )
        .map_err(|_| "无法打开 API Key 存储表".to_owned())
}

pub fn provider_secret(anchor: &Path, id: uuid::Uuid) -> Result<Option<String>, String> {
    let connection = open(anchor)?;
    if !table_exists(&connection, "provider_secrets").map_err(|_| "无法从 SQLite 读取 API Key")?
    {
        return Ok(None);
    }
    connection
        .query_row(
            "SELECT secret FROM provider_secrets WHERE credential_id=?1",
            [id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| "无法从 SQLite 读取 API Key".into())
}

pub fn save_provider_secret(anchor: &Path, id: uuid::Uuid, secret: &str) -> Result<(), String> {
    let key = id.to_string();
    write(anchor, |connection| {
        ensure_provider_secrets_table(connection)?;
        connection
            .execute(
                "INSERT INTO provider_secrets VALUES(?1,?2) ON CONFLICT(credential_id) DO UPDATE SET secret=excluded.secret",
                params![key, secret],
            )
            .map_err(|_| "无法保存 API Key 到 SQLite".to_owned())?;
        Ok(())
    })
}

pub fn remove_provider_secret(anchor: &Path, id: uuid::Uuid) -> Result<(), String> {
    let key = id.to_string();
    write(anchor, |connection| {
        ensure_provider_secrets_table(connection)?;
        connection
            .execute(
                "DELETE FROM provider_secrets WHERE credential_id=?1",
                [&key],
            )
            .map_err(|_| "无法清除 SQLite 中的 API Key".to_owned())?;
        Ok(())
    })
}

fn meta(connection: &Connection, key: &str) -> Result<Option<Value>, String> {
    let value: Option<String> = connection
        .query_row("SELECT value FROM app_meta WHERE key=?1", [key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|e| e.to_string())?;
    value
        .map(|value| serde_json::from_str(&value).map_err(|e| e.to_string()))
        .transpose()
}
fn set_meta_raw(connection: &Connection, key: &str, value: &str) -> Result<(), String> {
    connection
        .execute(
            "INSERT INTO app_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value!=excluded.value",
            params![key, value],
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}
fn set_meta(connection: &Connection, key: &str, value: &Value) -> Result<(), String> {
    set_meta_raw(connection, key, &value.to_string())
}
fn strings(connection: &Connection, sql: &str) -> Result<Vec<String>, String> {
    let mut stmt = connection.prepare(sql).map_err(|e| e.to_string())?;
    stmt.query_map([], |row| row.get(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}
#[derive(serde::Deserialize)]
struct StoredMessagePayload {
    #[serde(default)]
    checkpoint: bool,
    #[serde(default)]
    steered: bool,
    #[serde(default)]
    compacted_at: Option<chrono::DateTime<chrono::Local>>,
    #[serde(default)]
    display: Option<crate::model::MessageDisplay>,
    #[serde(default)]
    quick_replies: Vec<String>,
    #[serde(default)]
    thinking_ms: std::collections::BTreeMap<usize, u64>,
    #[serde(default)]
    blocks: Vec<crate::generation::ContentBlock>,
    #[serde(default)]
    tools: Vec<crate::tools::ToolRecord>,
    #[serde(default)]
    stats: Option<crate::generation::GenerationStats>,
    #[serde(default)]
    images: Vec<crate::model::MessageImage>,
    #[serde(default)]
    memory_recall: Option<crate::memory::Recall>,
}

fn decode_message_row(
    role: String,
    text: String,
    time: String,
    payload: String,
) -> Result<crate::model::Message, String> {
    let role = match role.as_str() {
        "User" => crate::model::Role::User,
        "Agent" => crate::model::Role::Agent,
        "Notice" => crate::model::Role::Notice,
        other => serde_json::from_str(&format!("\"{other}\"")).map_err(|e| e.to_string())?,
    };
    let time = chrono::DateTime::parse_from_rfc3339(&time)
        .map(|dt| dt.with_timezone(&chrono::Local))
        .map_err(|e| e.to_string())?;
    let extra: StoredMessagePayload = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
    Ok(crate::model::Message {
        checkpoint: extra.checkpoint,
        steered: extra.steered,
        compacted_at: extra.compacted_at,
        display: extra.display,
        quick_replies: extra.quick_replies,
        thinking_ms: extra.thinking_ms,
        blocks: extra.blocks,
        tools: extra.tools,
        stats: extra.stats,
        images: extra.images,
        memory_recall: extra.memory_recall,
        role,
        text,
        time,
    })
}

fn query_session_messages(
    connection: &Connection,
    session_id: &str,
) -> Result<Vec<crate::model::Message>, String> {
    let mut message_stmt = connection
        .prepare_cached(
            "SELECT role,text,time,payload FROM messages WHERE session_id=?1 ORDER BY ordinal",
        )
        .map_err(|e| e.to_string())?;
    message_stmt
        .query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .map(|row| {
            let (role, text, time, payload) = row.map_err(|e| e.to_string())?;
            decode_message_row(role, text, time, payload)
        })
        .collect()
}

/// Loads messages for a single session directly into typed `Message` structs without intermediate `Value` trees.
pub fn load_session_messages(
    anchor: &Path,
    session_id: uuid::Uuid,
) -> Result<Vec<crate::model::Message>, String> {
    let database = open(anchor)?;
    query_session_messages(&database, &session_id.to_string())
}

/// Fast startup peek of the saved theme preference without loading sessions or messages.
pub fn peek_active_theme(anchor: &Path) -> gpui_glint::theme::ThemePreset {
    let db_path = path(anchor);
    if !db_path.exists() {
        return gpui_glint::theme::ThemePreset::Moonstone;
    }
    let Ok((_, connection)) = open_raw(anchor) else {
        return gpui_glint::theme::ThemePreset::Moonstone;
    };
    let raw: Option<String> = connection
        .query_row("SELECT value FROM app_meta WHERE key='history'", [], |row| {
            row.get(0)
        })
        .optional()
        .ok()
        .flatten();
    let Some(raw) = raw else {
        return gpui_glint::theme::ThemePreset::Moonstone;
    };
    #[derive(serde::Deserialize)]
    struct ThemeOnly {
        #[serde(default)]
        theme_preferences: crate::model::ThemePreferences,
    }
    serde_json::from_str::<ThemeOnly>(&raw)
        .map(|parsed| parsed.theme_preferences.active_theme())
        .unwrap_or(gpui_glint::theme::ThemePreset::Moonstone)
}

/// Loads all session metadata and ONLY the active session's messages, leaving inactive sessions unloaded until opened.
pub fn load_history_lazy(anchor: &Path) -> Result<Option<crate::model::History>, String> {
    let mut database = open(anchor)?;
    let connection = database.transaction().map_err(|e| e.to_string())?;
    let Some(mut history_val) = meta(&connection, "history")? else {
        return Ok(None);
    };
    history_val["projects"] = json!(strings(
        &connection,
        "SELECT path FROM projects ORDER BY ordinal"
    )?);
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    {
        let mut count_stmt = connection
            .prepare("SELECT session_id, COUNT(*) FROM messages GROUP BY session_id")
            .map_err(|e| e.to_string())?;
        let count_rows = count_stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for row in count_rows {
            let (id, count) = row.map_err(|e| e.to_string())?;
            counts.insert(id, count.max(0) as usize);
        }
    }
    let mut sessions = Vec::new();
    {
        let mut stmt = connection
            .prepare("SELECT id,project,title,updated,draft,payload FROM sessions ORDER BY ordinal")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, project, title, updated, draft, payload) = row.map_err(|e| e.to_string())?;
            let mut session: Value = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
            session["id"] = json!(id);
            session["project"] = json!(project);
            session["title"] = json!(title);
            session["updated"] = json!(updated);
            session["draft"] = json!(draft);
            session["messages"] = json!([]);
            sessions.push(session);
        }
    }
    history_val["sessions"] = json!(sessions);
    let mut history: crate::model::History =
        serde_json::from_value(history_val).map_err(|e| e.to_string())?;
    let active_id = if history.sessions.iter().any(|s| s.id == history.active) {
        Some(history.active)
    } else {
        history.sessions.first().map(|s| s.id)
    };
    for session in &mut history.sessions {
        let id_str = session.id.to_string();
        let hint = counts.get(&id_str).copied().unwrap_or(0);
        session.message_count_hint = hint;
        if Some(session.id) == active_id {
            session.messages = query_session_messages(&connection, &id_str)?;
            session.message_count_hint = session.messages.len();
            session.messages_unloaded = false;
        } else {
            session.messages_unloaded = true;
        }
    }
    Ok(Some(history))
}

pub fn load_history(anchor: &Path) -> Result<Option<Value>, String> {
    let mut database = open(anchor)?;
    let connection = database.transaction().map_err(|e| e.to_string())?;
    let Some(mut history) = meta(&connection, "history")? else {
        return Ok(None);
    };
    history["projects"] = json!(strings(
        &connection,
        "SELECT path FROM projects ORDER BY ordinal"
    )?);
    let mut sessions = Vec::new();
    let mut stmt = connection
        .prepare("SELECT id,project,title,updated,draft,payload FROM sessions ORDER BY ordinal")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (id, project, title, updated, draft, payload) = row.map_err(|e| e.to_string())?;
        let mut session: Value = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        session["id"] = json!(id);
        session["project"] = json!(project);
        session["title"] = json!(title);
        session["updated"] = json!(updated);
        session["draft"] = json!(draft);
        let mut message_stmt = connection
            .prepare(
                "SELECT role,text,time,payload FROM messages WHERE session_id=?1 ORDER BY ordinal",
            )
            .map_err(|e| e.to_string())?;
        let messages = message_stmt
            .query_map([&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .map(|row| {
                let (role, text, time, payload) = row.map_err(|e| e.to_string())?;
                let mut message: Value =
                    serde_json::from_str(&payload).map_err(|e| e.to_string())?;
                message["role"] = json!(role);
                message["text"] = json!(text);
                message["time"] = json!(time);
                Ok(message)
            })
            .collect::<Result<Vec<Value>, String>>()?;
        session["messages"] = json!(messages);
        sessions.push(session);
    }
    history["sessions"] = json!(sessions);
    Ok(Some(history))
}
struct PreparedMessage {
    role: String,
    text: String,
    time: String,
    payload: String,
}

struct PreparedSession {
    id: String,
    ordinal: i64,
    project: Option<String>,
    title: String,
    updated: String,
    draft: String,
    partner_id: Option<String>,
    payload: Value,
    payload_json: String,
    messages_unloaded: bool,
    messages: Vec<PreparedMessage>,
    partner_events: Vec<crate::partners::CapturedEvent>,
}

fn prepare_session(
    ordinal: usize,
    session: &crate::model::Session,
) -> Result<PreparedSession, String> {
    let id = session.id.to_string();
    let payload = session.metadata_payload_value()?;
    let payload_json = payload.to_string();
    let (messages, partner_events) = if session.messages_unloaded {
        (Vec::new(), Vec::new())
    } else {
        let mut messages = Vec::with_capacity(session.messages.len());
        for message in &session.messages {
            let mut msg_payload = serde_json::to_value(message).map_err(|e| e.to_string())?;
            let role = msg_payload["role"].as_str().unwrap_or("Notice").to_owned();
            let map = msg_payload.as_object_mut().unwrap();
            for key in ["role", "text", "time"] {
                map.remove(key);
            }
            messages.push(PreparedMessage {
                role,
                text: message.text.clone(),
                time: message.time.to_rfc3339(),
                payload: msg_payload.to_string(),
            });
        }
        (messages, crate::partners::prepare_capture(session))
    };
    Ok(PreparedSession {
        id,
        ordinal: ordinal as i64,
        project: session
            .project
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        title: session.title.clone(),
        updated: session.updated.to_rfc3339(),
        draft: session.draft.clone(),
        partner_id: session.partner_id.map(|id| id.to_string()),
        payload,
        payload_json,
        messages_unloaded: session.messages_unloaded,
        messages,
        partner_events,
    })
}

/// Update navigation and drafts without touching historical message payloads.
fn save_prepared_session(
    transaction: &rusqlite::Transaction<'_>,
    prepared: &PreparedSession,
    partner_ids: &HashSet<String>,
) -> Result<(), String> {
    let patched_payload = if prepared
        .partner_id
        .as_ref()
        .is_some_and(|pid| !partner_ids.contains(pid))
    {
        let mut copy = prepared.payload.clone();
        copy["partner_id"] = Value::Null;
        copy["partner_goal"] = Value::Null;
        Some(copy.to_string())
    } else {
        None
    };
    let payload_json = patched_payload.as_deref().unwrap_or(&prepared.payload_json);
    {
        let mut stmt = transaction
            .prepare_cached("INSERT INTO sessions VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET ordinal=excluded.ordinal,project=excluded.project,title=excluded.title,updated=excluded.updated,draft=excluded.draft,payload=excluded.payload WHERE ordinal!=excluded.ordinal OR project IS NOT excluded.project OR title!=excluded.title OR updated!=excluded.updated OR draft!=excluded.draft OR payload!=excluded.payload")
            .map_err(|e| e.to_string())?;
        stmt.execute(params![
            prepared.id,
            prepared.ordinal,
            prepared.project,
            prepared.title,
            prepared.updated,
            prepared.draft,
            payload_json
        ])
        .map_err(|e| e.to_string())?;
    }
    if !prepared.messages_unloaded {
        {
            let mut msg_stmt = transaction
                .prepare_cached("INSERT INTO messages VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(session_id,ordinal) DO UPDATE SET role=excluded.role,text=excluded.text,time=excluded.time,payload=excluded.payload WHERE role!=excluded.role OR text!=excluded.text OR time!=excluded.time OR payload!=excluded.payload")
                .map_err(|e| e.to_string())?;
            for (index, message) in prepared.messages.iter().enumerate() {
                msg_stmt
                    .execute(params![
                        prepared.id,
                        index as i64,
                        message.role,
                        message.text,
                        message.time,
                        message.payload
                    ])
                    .map_err(|e| e.to_string())?;
            }
        }
        crate::partners::write_captured(transaction, &prepared.partner_events, partner_ids)?;
        {
            let mut del_stmt = transaction
                .prepare_cached("DELETE FROM messages WHERE session_id=?1 AND ordinal>=?2")
                .map_err(|e| e.to_string())?;
            del_stmt
                .execute(params![prepared.id, prepared.messages.len() as i64])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn apply_ui_state(
    transaction: &rusqlite::Transaction<'_>,
    drafts: &[(uuid::Uuid, String)],
    draft_attachments: &[(uuid::Uuid, String, String)],
    navigation: Option<(uuid::Uuid, Option<uuid::Uuid>)>,
    access_mode: Option<crate::tools::AccessMode>,
) -> Result<(), String> {
    if navigation.is_some() || access_mode.is_some() {
        let mut state = meta(transaction, "history")?.ok_or("会话尚未保存，需要重试完整保存")?;
        if let Some((active, partner)) = navigation {
            state["active"] = json!(active);
            let partner = match partner {
                Some(id)
                    if transaction
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM partners WHERE id=?1)",
                            [id.to_string()],
                            |row| row.get::<_, bool>(0),
                        )
                        .map_err(|e| e.to_string())? =>
                {
                    Some(id)
                }
                _ => None,
            };
            state["preferred_partner"] = json!(partner);
        }
        if let Some(mode) = access_mode {
            state["access_mode"] = json!(mode);
        }
        set_meta(transaction, "history", &state)?;
    }
    for (id, draft) in drafts {
        let updated = transaction
            .execute(
                "UPDATE sessions SET draft=?2 WHERE id=?1",
                params![id.to_string(), draft],
            )
            .map_err(|e| e.to_string())?;
        if updated == 0 {
            return Err("草稿所属会话尚未保存，需要重试完整保存".into());
        }
    }
    for (id, references, files) in draft_attachments {
        let updated = transaction
            .execute(
                "UPDATE sessions SET payload=json_set(payload,'$.draft_references',json(?2),'$.draft_image_files',json(?3)) WHERE id=?1",
                params![id.to_string(), references, files],
            )
            .map_err(|e| e.to_string())?;
        if updated == 0 {
            return Err("草稿所属会话尚未保存，需要重试完整保存".into());
        }
    }
    Ok(())
}

pub fn save_ui_state(
    anchor: &Path,
    drafts: &[(uuid::Uuid, String)],
    draft_attachments: std::collections::HashMap<uuid::Uuid, crate::storage::DraftAttachments>,
    navigation: Option<(uuid::Uuid, Option<uuid::Uuid>)>,
    access_mode: Option<crate::tools::AccessMode>,
) -> Result<(), String> {
    let draft_attachments = draft_attachments
        .into_iter()
        .map(|(id, attachments)| {
            let files = crate::model::persist_draft_images(anchor, &attachments.images)
                .map_err(|e| e.to_string())?;
            Ok((
                id,
                serde_json::to_string(&attachments.references).map_err(|e| e.to_string())?,
                serde_json::to_string(&files).map_err(|e| e.to_string())?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    write_transaction(anchor, |transaction| {
        apply_ui_state(
            transaction,
            drafts,
            &draft_attachments,
            navigation,
            access_mode,
        )
    })
}

pub fn save_dirty_sessions(
    anchor: &Path,
    session_order: &[uuid::Uuid],
    dirty_sessions: &[(usize, crate::model::Session)],
    drafts: &[(uuid::Uuid, String)],
    draft_attachments: std::collections::HashMap<uuid::Uuid, crate::storage::DraftAttachments>,
    navigation: Option<(uuid::Uuid, Option<uuid::Uuid>)>,
    access_mode: Option<crate::tools::AccessMode>,
) -> Result<(), String> {
    let draft_attachments = draft_attachments
        .into_iter()
        .map(|(id, attachments)| {
            let files = crate::model::persist_draft_images(anchor, &attachments.images)
                .map_err(|e| e.to_string())?;
            Ok((
                id,
                serde_json::to_string(&attachments.references).map_err(|e| e.to_string())?,
                serde_json::to_string(&files).map_err(|e| e.to_string())?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let prepared_sessions: Vec<_> = dirty_sessions
        .iter()
        .map(|(ordinal, session)| prepare_session(*ordinal, session))
        .collect::<Result<_, _>>()?;
    let order_ids: Vec<String> = session_order.iter().map(ToString::to_string).collect();
    write_transaction(anchor, |transaction| {
        if meta(transaction, "history")?.is_none() {
            return Err("会话尚未保存，需要重试完整保存".into());
        }
        let partner_ids: HashSet<String> = strings(transaction, "SELECT id FROM partners")?
            .into_iter()
            .collect();
        {
            let mut order_stmt = transaction
                .prepare_cached("UPDATE sessions SET ordinal=?2 WHERE id=?1 AND ordinal!=?2")
                .map_err(|e| e.to_string())?;
            for (ordinal, id) in order_ids.iter().enumerate() {
                order_stmt
                    .execute(params![id, ordinal as i64])
                    .map_err(|e| e.to_string())?;
            }
        }
        for prepared in &prepared_sessions {
            save_prepared_session(transaction, prepared, &partner_ids)?;
        }
        apply_ui_state(
            transaction,
            drafts,
            &draft_attachments,
            navigation,
            access_mode,
        )
    })
}

pub fn save_history(anchor: &Path, history: &crate::model::History) -> Result<(), String> {
    let projects: Vec<String> = history
        .projects
        .iter()
        .map(|project| project.to_string_lossy().into_owned())
        .collect();
    let prepared_sessions: Vec<_> = history
        .sessions
        .iter()
        .enumerate()
        .map(|(ordinal, session)| prepare_session(ordinal, session))
        .collect::<Result<_, _>>()?;
    let mut base_state = serde_json::to_value(history).map_err(|e| e.to_string())?;
    base_state.as_object_mut().unwrap().remove("sessions");
    base_state.as_object_mut().unwrap().remove("projects");
    write_transaction(anchor, |transaction| {
        transaction
            .execute_batch("CREATE TEMP TABLE keep_sessions(id TEXT PRIMARY KEY); CREATE TEMP TABLE keep_projects(path TEXT PRIMARY KEY);")
            .map_err(|e| e.to_string())?;
        {
            let mut keep_stmt = transaction
                .prepare_cached("INSERT INTO keep_projects VALUES(?1)")
                .map_err(|e| e.to_string())?;
            let mut upsert_stmt = transaction
                .prepare_cached("INSERT INTO projects(path,ordinal) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET ordinal=excluded.ordinal WHERE ordinal!=excluded.ordinal")
                .map_err(|e| e.to_string())?;
            for (ordinal, path) in projects.iter().enumerate() {
                keep_stmt.execute([path]).map_err(|e| e.to_string())?;
                upsert_stmt
                    .execute(params![path, ordinal as i64])
                    .map_err(|e| e.to_string())?;
            }
        }
        transaction
            .execute(
                "DELETE FROM projects WHERE path NOT IN(SELECT path FROM keep_projects)",
                [],
            )
            .map_err(|e| e.to_string())?;
        let partner_ids: HashSet<String> = strings(transaction, "SELECT id FROM partners")?
            .into_iter()
            .collect();
        {
            let mut keep_stmt = transaction
                .prepare_cached("INSERT INTO keep_sessions VALUES(?1)")
                .map_err(|e| e.to_string())?;
            for prepared in &prepared_sessions {
                keep_stmt
                    .execute([&prepared.id])
                    .map_err(|e| e.to_string())?;
                save_prepared_session(transaction, prepared, &partner_ids)?;
            }
        }
        transaction
            .execute(
                "DELETE FROM sessions WHERE id NOT IN(SELECT id FROM keep_sessions)",
                [],
            )
            .map_err(|e| e.to_string())?;
        let mut state = base_state.clone();
        if history
            .preferred_partner
            .is_some_and(|id| !partner_ids.contains(&id.to_string()))
        {
            state["preferred_partner"] = Value::Null;
        }
        set_meta(transaction, "history", &state)
    })
}
pub fn load_catalog(anchor: &Path) -> Result<Option<Value>, String> {
    let mut database = open(anchor)?;
    let connection = database.transaction().map_err(|e| e.to_string())?;
    let Some(mut catalog) = meta(&connection, "catalog")? else {
        return Ok(None);
    };
    catalog["providers"] = json!(
        strings(
            &connection,
            "SELECT payload FROM providers ORDER BY ordinal"
        )?
        .into_iter()
        .map(|value| serde_json::from_str::<Value>(&value).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?
    );
    Ok(Some(catalog))
}
pub fn save_catalog(
    anchor: &Path,
    catalog: &crate::provider_catalog::ProviderCatalog,
) -> Result<(), String> {
    let rows: Vec<(String, i64, String)> = catalog
        .providers
        .iter()
        .enumerate()
        .map(|(ordinal, provider)| {
            Ok((
                provider.id.to_string(),
                ordinal as i64,
                serde_json::to_string(provider).map_err(|e| e.to_string())?,
            ))
        })
        .collect::<Result<_, String>>()?;
    let meta_json = json!({
        "active": catalog.active,
        "active_model": catalog.active_model,
        "terminal_provider": catalog.terminal_provider,
        "terminal_external_agent": catalog.terminal_external_agent,
        "terminal_model": catalog.terminal_model,
    })
    .to_string();
    write_transaction(anchor, |transaction| {
        transaction
            .execute("DELETE FROM providers", [])
            .map_err(|e| e.to_string())?;
        let mut stmt = transaction
            .prepare_cached("INSERT INTO providers VALUES(?1,?2,?3)")
            .map_err(|e| e.to_string())?;
        for (id, ordinal, payload) in &rows {
            stmt.execute(params![id, ordinal, payload])
                .map_err(|e| e.to_string())?;
        }
        set_meta_raw(transaction, "catalog", &meta_json)
    })
}
pub fn load_web_search_config(anchor: &Path) -> Result<Option<Value>, String> {
    let connection = open(anchor)?;
    meta(&connection, "web_search")
}
pub fn save_web_search_config(anchor: &Path, config: &Value) -> Result<(), String> {
    write(anchor, |connection| {
        set_meta(connection, "web_search", config)
    })
}
pub fn load_schedules(anchor: &Path) -> Result<Option<Vec<crate::schedules::Schedule>>, String> {
    let connection = open(anchor)?;
    if meta(&connection, "schedules")?.is_none() {
        return Ok(None);
    }
    strings(
        &connection,
        "SELECT payload FROM schedules ORDER BY run_at,id",
    )?
    .iter()
    .map(|value| serde_json::from_str(value).map_err(|e| e.to_string()))
    .collect::<Result<Vec<_>, _>>()
    .map(Some)
}
pub fn save_schedules(anchor: &Path, tasks: &[crate::schedules::Schedule]) -> Result<(), String> {
    let rows: Vec<(String, i64, bool, bool, String)> = tasks
        .iter()
        .map(|task| {
            Ok((
                task.id.to_string(),
                task.run_at.timestamp(),
                task.enabled,
                task.running,
                serde_json::to_string(task).map_err(|e| e.to_string())?,
            ))
        })
        .collect::<Result<_, String>>()?;
    write_transaction(anchor, |transaction| {
        transaction
            .execute("DELETE FROM schedules", [])
            .map_err(|e| e.to_string())?;
        set_meta(transaction, "schedules", &json!(true))?;
        let mut stmt = transaction
            .prepare_cached("INSERT INTO schedules VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET run_at=excluded.run_at,enabled=excluded.enabled,running=excluded.running,payload=excluded.payload")
            .map_err(|e| e.to_string())?;
        for (id, run_at, enabled, running, payload) in &rows {
            stmt.execute(params![id, run_at, enabled, running, payload])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}
pub fn put_schedule(
    connection: &Connection,
    task: &crate::schedules::Schedule,
) -> Result<(), String> {
    set_meta(connection, "schedules", &json!(true))?;
    connection.execute("INSERT INTO schedules VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET run_at=excluded.run_at,enabled=excluded.enabled,running=excluded.running,payload=excluded.payload",params![task.id.to_string(),task.run_at.timestamp(),task.enabled,task.running,serde_json::to_string(task).map_err(|e|e.to_string())?]).map_err(|e|e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::History, provider::Config, provider_catalog::ProviderCatalog,
        schedules::ScheduleStore,
    };

    #[test]
    fn sqlite_engine_contains_the_wal_mutex_deadlock_fix() {
        // 3.51.1 recursively enters the Unix VFS mutex in unixIsSharingShmNode.
        // Both the deadlock and the subsequent WAL-reset fix must be included.
        assert!(
            rusqlite::version_number() >= 3_051_003,
            "SQLite {} is too old",
            rusqlite::version()
        );
    }
    #[test]
    fn legacy_domains_import_once_into_one_database_and_preserve_originals() {
        let dir = tempfile::tempdir().unwrap();
        let history_path = dir.path().join("sessions.json");
        let catalog_path = dir.path().join("providers.json");
        let schedule_path = dir.path().join("schedules.json");
        let mut history = History::default();
        history.projects.push("/empty-project".into());
        history.active_mut().draft = "草稿".into();
        let catalog = ProviderCatalog {
            providers: vec![Config::default()],
            active: None,
            active_model: String::new(),
            terminal_external_agent: None,
            terminal_provider: None,
            terminal_model: String::new(),
        };
        let old = serde_json::to_vec(&history).unwrap();
        std::fs::write(&history_path, &old).unwrap();
        std::fs::write(&catalog_path, serde_json::to_vec(&catalog).unwrap()).unwrap();
        std::fs::write(&schedule_path, b"[]").unwrap();
        History::load(&history_path).unwrap();
        ProviderCatalog::load(&catalog_path, &[]).unwrap();
        ScheduleStore::open(schedule_path.clone()).unwrap();
        assert_eq!(path(&history_path), path(&catalog_path));
        let conn = open(&history_path).unwrap();
        assert_eq!(
            conn.query_row("SELECT count(*) FROM providers", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(std::fs::read(&history_path).unwrap(), old);
        history.active_mut().draft = "数据库中的新草稿".into();
        history.save(&history_path).unwrap();
        assert_eq!(
            History::load(&history_path).unwrap().active().draft,
            "数据库中的新草稿"
        );
        assert_eq!(std::fs::read(&history_path).unwrap(), old);
        assert_eq!(
            History::load(&history_path).unwrap().projects,
            history.projects
        );
    }
    #[test]
    fn concurrent_first_open_and_independent_domain_writes_preserve_each_other() {
        for _ in 0..16 {
            let dir = tempfile::tempdir().unwrap();
            let anchor = dir.path().join("sessions.json");
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
            let workers: Vec<_> = (0..3)
                .map(|i| {
                    let anchor = anchor.clone();
                    let barrier = barrier.clone();
                    std::thread::spawn(move || {
                        barrier.wait();
                        match i {
                            0 => save_history(&anchor, &History::default()),
                            1 => save_catalog(
                                &anchor,
                                &ProviderCatalog {
                                    providers: vec![Config::default()],
                                    active: None,
                                    active_model: String::new(),
                                    terminal_external_agent: None,
                                    terminal_provider: None,
                                    terminal_model: String::new(),
                                },
                            ),
                            _ => save_schedules(&anchor, &[]),
                        }
                        .unwrap();
                    })
                })
                .collect();
            for worker in workers {
                worker.join().unwrap();
            }
            assert!(load_history(&anchor).unwrap().is_some());
            assert_eq!(
                load_catalog(&anchor).unwrap().unwrap()["providers"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            assert!(load_schedules(&anchor).unwrap().is_some());
        }
    }
    #[test]
    fn newer_database_is_rejected_without_rewriting_version() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let conn = open(&anchor).unwrap();
        conn.execute_batch("PRAGMA user_version=999").unwrap();
        assert!(open(&anchor).is_err());
        assert_eq!(
            conn.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
                .unwrap(),
            999
        );
    }

    #[test]
    fn concurrent_command_runs_and_session_writes_never_hit_database_locked() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let mut history = History::default();
        let active_id = history.active;
        history.active_mut().title = "concurrency".into();
        save_history(&anchor, &history).unwrap();
        let mut schedule_store = ScheduleStore::open(dir.path().join("schedules.json")).unwrap();
        let sched_id = uuid::Uuid::new_v4();
        schedule_store
            .upsert(crate::schedules::Schedule {
                wake_mode: crate::schedules::WakeMode::Work,
                self_wake: false,
                partner_id: None,
                partner_goal: None,
                id: sched_id,
                title: "concurrent task".into(),
                prompt: "echo hi".into(),
                run_at: chrono::Local::now(),
                repeat: crate::schedules::Repeat::Once,
                enabled: true,
                project: None,
                provider_id: None,
                model: String::new(),
                running: true,
                last_run: None,
                last_error: None,
            })
            .unwrap();
        let schedule_path = dir.path().join("schedules.json");

        let barrier = Arc::new(std::sync::Barrier::new(8));
        let workers: Vec<_> = (0..8)
            .map(|worker_id| {
                let anchor = anchor.clone();
                let history = history.clone();
                let schedule_path = schedule_path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    match worker_id {
                        0 => {
                            for i in 0..20 {
                                let mut h = history.clone();
                                h.active_mut().draft = format!("full-{i}");
                                save_history(&anchor, &h).unwrap();
                            }
                        }
                        1 => {
                            for i in 0..20 {
                                let mut s = history.sessions[0].clone();
                                s.draft = format!("dirty-{i}");
                                save_dirty_sessions(
                                    &anchor,
                                    &[active_id],
                                    &[(0, s)],
                                    &[],
                                    Default::default(),
                                    Some((active_id, None)),
                                    None,
                                )
                                .unwrap();
                            }
                        }
                        2 => {
                            for i in 0..30 {
                                save_ui_state(
                                    &anchor,
                                    &[(active_id, format!("ui-{i}"))],
                                    Default::default(),
                                    Some((active_id, None)),
                                    None,
                                )
                                .unwrap();
                            }
                        }
                        3 | 4 => {
                            let mut ids = Vec::new();
                            for i in 0..25 {
                                let id = uuid::Uuid::new_v4();
                                save_command_run(
                                    &anchor,
                                    id,
                                    &json!({"worker": worker_id, "step": i}),
                                )
                                .unwrap();
                                ids.push(id);
                            }
                            remove_command_runs(&anchor, &ids).unwrap();
                        }
                        5 => {
                            let (events, _) = async_channel::unbounded();
                            let context = crate::tools::ToolContext {
                                agentspace: None,
                                steering: None,
                                todos: Default::default(),
                                subagents: Default::default(),
                                delegation: Default::default(),
                                registry: Default::default(),
                                skills: Arc::new(crate::skills::Catalog::empty(anchor.clone())),
                                memory: crate::memory::Repository::new(anchor.clone()),
                                access: Arc::new(Mutex::new(crate::tools::AccessMode::AutoApprove)),
                                root: None,
                                schedules: Arc::new(Mutex::new(
                                    ScheduleStore::open(schedule_path.clone()).unwrap(),
                                )),
                                provider_id: uuid::Uuid::new_v4(),
                                model: "test".into(),
                                events,
                                recall: None,
                                session_id: Some(active_id),
                                changes: Default::default(),
                                trajectory: Default::default(),
                                trajectory_depth: 0,
                            };
                            for i in 0..15 {
                                let change = crate::edits::Change::preview(
                                    PathBuf::from(format!("f{i}.rs")),
                                    format!("f{i}.rs"),
                                    None,
                                    Arc::from(format!("content {i}")),
                                    None,
                                );
                                crate::edit_journal::prepare(&context, &change, "write_file")
                                    .unwrap();
                                crate::edit_journal::finish(&anchor, change.id, "committed", None)
                                    .unwrap();
                            }
                        }
                        6 => {
                            let repo = crate::memory::Repository::new(anchor.clone());
                            for i in 0..20 {
                                repo.save(
                                    crate::memory::Draft {
                                        title: format!("title-{i}"),
                                        summary: format!("summary-{i}"),
                                        content: format!("content-{i}"),
                                        category: "测试".into(),
                                        ..Default::default()
                                    },
                                    None,
                                    json!({}),
                                )
                                .unwrap();
                            }
                        }
                        _ => {
                            let mut store = ScheduleStore::open(schedule_path).unwrap();
                            for _ in 0..20 {
                                store.finish(sched_id, None).unwrap();
                            }
                        }
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(load_history(&anchor).unwrap().is_some());
    }

    #[test]
    fn external_writer_lock_is_waited_and_retried_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let history = History::default();
        let active_id = history.active;
        save_history(&anchor, &history).unwrap();

        let db_path = path(&anchor);
        let ready = Arc::new(std::sync::Barrier::new(2));
        let ready_ext = ready.clone();
        let ext = std::thread::spawn(move || {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE; INSERT INTO app_meta VALUES('ext','1');")
                .unwrap();
            ready_ext.wait();
            std::thread::sleep(Duration::from_millis(250));
            conn.execute_batch("COMMIT;").unwrap();
        });

        ready.wait();
        let cmd_id = uuid::Uuid::new_v4();
        save_command_run(&anchor, cmd_id, &json!({"status": "running"})).unwrap();
        save_ui_state(
            &anchor,
            &[(active_id, "after-lock".into())],
            Default::default(),
            Some((active_id, None)),
            None,
        )
        .unwrap();
        ext.join().unwrap();
        assert_eq!(
            command_run(&anchor, cmd_id).unwrap(),
            Some(json!({"status": "running"}))
        );
    }
}

pub fn save_command_run(anchor: &Path, id: uuid::Uuid, value: &Value) -> Result<(), String> {
    let key = format!("command_run:{id}");
    let payload = value.to_string();
    write(anchor, |connection| {
        set_meta_raw(connection, &key, &payload)
    })
}
pub fn command_run(anchor: &Path, id: uuid::Uuid) -> Result<Option<Value>, String> {
    meta(&open(anchor)?, &format!("command_run:{id}"))
}

pub fn remove_command_runs(anchor: &Path, ids: &[uuid::Uuid]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let keys: Vec<String> = ids.iter().map(|id| format!("command_run:{id}")).collect();
    write_transaction(anchor, |transaction| {
        let mut stmt = transaction
            .prepare_cached("DELETE FROM app_meta WHERE key=?1")
            .map_err(|e| e.to_string())?;
        for key in &keys {
            stmt.execute([key]).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

pub fn load_workflows(anchor: &Path) -> Result<Vec<Value>, String> {
    let connection = open(anchor)?;
    let mut stmt = connection
        .prepare_cached("SELECT payload FROM workflows ORDER BY updated_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| e.to_string())?;
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            out.push(value);
        }
    }
    Ok(out)
}

pub fn save_workflow(
    anchor: &Path,
    id: uuid::Uuid,
    name: &str,
    project: Option<&str>,
    updated_at: &str,
    payload: &Value,
) -> Result<(), String> {
    let id_str = id.to_string();
    let payload_str = payload.to_string();
    write(anchor, |connection| {
        connection
            .execute(
                "INSERT INTO workflows(id, name, project, updated_at, payload) VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name, project=excluded.project, updated_at=excluded.updated_at, payload=excluded.payload",
                params![id_str, name, project, updated_at, payload_str],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn delete_workflow(anchor: &Path, id: uuid::Uuid) -> Result<(), String> {
    let id_str = id.to_string();
    write(anchor, |connection| {
        connection
            .execute("DELETE FROM workflows WHERE id=?1", params![id_str])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn load_workflow_runs(anchor: &Path, limit: usize) -> Result<Vec<Value>, String> {
    let connection = open(anchor)?;
    let mut stmt = connection
        .prepare_cached("SELECT payload FROM workflow_runs ORDER BY updated_at DESC LIMIT ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([limit as i64], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| e.to_string())?;
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            out.push(value);
        }
    }
    Ok(out)
}

pub fn load_workflow_run(anchor: &Path, id: uuid::Uuid) -> Result<Option<Value>, String> {
    let connection = open(anchor)?;
    let raw: Option<String> = connection
        .query_row(
            "SELECT payload FROM workflow_runs WHERE id=?1",
            [id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    raw.map(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
        .transpose()
}

pub fn save_workflow_run(
    anchor: &Path,
    id: uuid::Uuid,
    workflow_id: uuid::Uuid,
    status: &str,
    updated_at: &str,
    payload: &Value,
) -> Result<(), String> {
    let id_str = id.to_string();
    let wf_str = workflow_id.to_string();
    let payload_str = payload.to_string();
    write(anchor, |connection| {
        connection
            .execute(
                "INSERT INTO workflow_runs(id, workflow_id, status, updated_at, payload) VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET status=excluded.status, updated_at=excluded.updated_at, payload=excluded.payload",
                params![id_str, wf_str, status, updated_at, payload_str],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn delete_workflow_run(anchor: &Path, id: uuid::Uuid) -> Result<(), String> {
    let id_str = id.to_string();
    write(anchor, |connection| {
        connection
            .execute("DELETE FROM workflow_runs WHERE id=?1", params![id_str])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}
