//! External tool call history data sources (Pull: DevSpace SQLite & JSONL; Push reserved for phase 2).
use crate::{
    mcp_history::{self, EXTERNAL_WORKSPACE_ID, Record, Summary},
    storage::Store,
    workspace_service::redact,
};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_PULL_BATCH: usize = 500;
const MAX_JSONL_LINES_PER_SYNC: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceMode {
    Pull,
    Push,
}

impl SourceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pull => "pull",
            Self::Push => "push",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "push" => Self::Push,
            _ => Self::Pull,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pull => "拉取",
            Self::Push => "推送",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceDriver {
    DevSpaceSqlite,
    JsonlFile,
}

impl SourceDriver {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DevSpaceSqlite => "devspace_sqlite",
            Self::JsonlFile => "jsonl_file",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "jsonl_file" => Self::JsonlFile,
            _ => Self::DevSpaceSqlite,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DevSpaceSqlite => "DevSpace (SQLite)",
            Self::JsonlFile => "JSONL 日志文件",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::DevSpaceSqlite => "SQLite",
            Self::JsonlFile => "JSONL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceConfig {
    pub path: String,
    #[serde(default = "default_poll_interval_secs")]
    pub poll_interval_secs: u64,
}

fn default_poll_interval_secs() -> u64 {
    5
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSource {
    pub id: String,
    pub name: String,
    pub mode: SourceMode,
    pub driver: SourceDriver,
    pub config: SourceConfig,
    pub cursor: String,
    pub enabled: bool,
    pub last_sync_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SyncBatch {
    pub source_id: String,
    pub records: Vec<Record>,
    pub next_cursor: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncOutcome {
    pub inserted: usize,
    pub fetched: usize,
}

pub fn default_devspace_db_path() -> String {
    let home = home_dir();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(configured) = configured_devspace_state_dir(&home) {
        candidates.push(configured.join("devspace.sqlite"));
        candidates.push(configured.join("database.sqlite"));
    }
    if let Some(ref home) = home {
        candidates.push(
            home.join("devspace-local")
                .join("windows")
                .join("state")
                .join("devspace.sqlite"),
        );
        candidates.push(
            home.join("devspace-local")
                .join("state")
                .join("devspace.sqlite"),
        );
        candidates.push(
            home.join(".local")
                .join("share")
                .join("devspace")
                .join("devspace.sqlite"),
        );
        candidates.push(home.join(".devspace").join("devspace.sqlite"));
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        candidates.push(
            PathBuf::from(local_app_data)
                .join("devspace")
                .join("devspace.sqlite"),
        );
    }
    for candidate in &candidates {
        if candidate.is_file() {
            return gpui_glint::paths::display_path(candidate);
        }
    }
    candidates
        .into_iter()
        .next()
        .map(|p| gpui_glint::paths::display_path(&p))
        .unwrap_or_else(|| "devspace.sqlite".into())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

fn configured_devspace_state_dir(home: &Option<PathBuf>) -> Option<PathBuf> {
    let config_dir = std::env::var_os("DEVSPACE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(|v| expand_tilde(&v.to_string_lossy()))
        .or_else(|| home.as_ref().map(|h| h.join(".devspace")))?;
    for filename in ["config.jsonc", "config.json"] {
        let path = config_dir.join(filename);
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Some(state_dir) = parse_devspace_state_dir(&raw)
        {
            return Some(expand_tilde(&state_dir));
        }
    }
    None
}

fn parse_devspace_state_dir(raw: &str) -> Option<String> {
    let stripped = strip_json_comments(raw);
    let value: Value = serde_json::from_str(&stripped).ok()?;
    value
        .get("storage")
        .and_then(|s| s.get("stateDir"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }
        if ch == '/' {
            match chars.peek() {
                Some('/') => {
                    chars.next();
                    while let Some(&c) = chars.peek() {
                        chars.next();
                        if c == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                    continue;
                }
                Some('*') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '*' && chars.peek() == Some(&'/') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.push(ch);
    }
    out
}

fn join_normalized_segments(base: &Path, rest: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for segment in rest.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let mut trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed = trimmed[1..trimmed.len() - 1].trim();
    }
    let stripped_uri = gpui_glint::paths::strip_file_uri(trimmed);
    let normalized_verbatim = gpui_glint::paths::normalize_windows_verbatim_path(
        stripped_uri.as_deref().unwrap_or(trimmed),
    );
    let text = normalized_verbatim.as_ref();

    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        if let Some(home) = home_dir() {
            return join_normalized_segments(&home, rest);
        }
    } else if text == "~" {
        if let Some(home) = home_dir() {
            return home;
        }
    }
    if cfg!(windows) {
        let bytes = text.as_bytes();
        if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let root = format!("{}\\", &text[..2]);
            return join_normalized_segments(Path::new(&root), &text[2..]);
        }
    }
    PathBuf::from(text)
}

pub fn resolve_source_path(driver: SourceDriver, raw: &str) -> PathBuf {
    let expanded = expand_tilde(raw);
    if driver == SourceDriver::DevSpaceSqlite && expanded.is_dir() {
        for candidate in [
            expanded.join("devspace.sqlite"),
            expanded.join("state").join("devspace.sqlite"),
            expanded.join("database.sqlite"),
        ] {
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    expanded
}

pub fn validate_source_input(
    name: &str,
    driver: SourceDriver,
    config: &SourceConfig,
) -> Result<(String, SourceConfig), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("数据源名称须为 1–64 个字符".into());
    }
    let raw_path = config.path.trim();
    if raw_path.is_empty() {
        return Err(match driver {
            SourceDriver::DevSpaceSqlite => "请填写 DevSpace 的 devspace.sqlite 文件路径".into(),
            SourceDriver::JsonlFile => "请填写 JSONL 日志文件路径".into(),
        });
    }
    let resolved = resolve_source_path(driver, raw_path);
    let cleaned_path = if raw_path.starts_with('~') {
        // Keep ~ shorthand tidy with platform separators when user explicitly typed ~
        raw_path
            .trim_matches('"')
            .trim_matches('\'')
            .replace(
                if cfg!(windows) { '/' } else { '\\' },
                if cfg!(windows) { "\\" } else { "/" },
            )
    } else {
        gpui_glint::paths::display_path(&resolved)
    };
    let poll_interval_secs = config.poll_interval_secs.clamp(2, 3600);
    Ok((
        name.to_owned(),
        SourceConfig {
            path: cleaned_path,
            poll_interval_secs,
        },
    ))
}

pub fn test_source_config(driver: SourceDriver, config: &SourceConfig) -> Result<String, String> {
    let resolved = resolve_source_path(driver, &config.path);
    let display = gpui_glint::paths::display_path(&resolved);
    if !resolved.exists() {
        return Err(format!("文件不存在：{display}"));
    }
    if !resolved.is_file() {
        return Err(format!("目标不是文件（请选择具体的 SQLite 文件）：{display}"));
    }
    match driver {
        SourceDriver::DevSpaceSqlite => {
            let conn = open_readonly_sqlite(&resolved)?;
            let has_table: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='workspace_turn_tool_calls'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| format!("读取 SQLite 元数据失败：{e}"))?;
            if has_table == 0 {
                return Err(
                    "未检测到 DevSpace 的 workspace_turn_tool_calls 表，请确认选择了正确的 database.sqlite"
                        .into(),
                );
            }
            let total: i64 = conn
                .query_row("SELECT COUNT(*) FROM workspace_turn_tool_calls", [], |row| {
                    row.get(0)
                })
                .map_err(|e| format!("查询调用记录数失败：{e}"))?;
            Ok(format!("连接成功 · 检测到 {total} 条 DevSpace 工具调用记录"))
        }
        SourceDriver::JsonlFile => {
            let file = File::open(&resolved).map_err(|e| format!("无法打开文件：{e}"))?;
            let metadata = file
                .metadata()
                .map_err(|e| format!("无法读取文件信息：{e}"))?;
            let mut reader = BufReader::new(file);
            let mut valid = 0usize;
            let mut checked = 0usize;
            let mut line = String::new();
            while checked < 20 {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("读取文件失败：{e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                checked += 1;
                if serde_json::from_str::<Value>(trimmed).is_ok_and(|v| v.is_object()) {
                    valid += 1;
                }
            }
            if checked > 0 && valid == 0 {
                return Err("文件前 20 行未检测到有效的 JSON 对象，请确认格式为 JSONL".into());
            }
            Ok(format!(
                "连接成功 · 文件大小 {} 字节{}",
                metadata.len(),
                if checked == 0 {
                    "（当前为空文件）".to_owned()
                } else {
                    format!(" · 抽样 {valid}/{checked} 行有效")
                }
            ))
        }
    }
}

/// Pulls new records from a source without touching Glint's SQLite connection (safe for background threads).
pub fn fetch_source_batch(source: &DataSource) -> Result<SyncBatch, String> {
    match source.driver {
        SourceDriver::DevSpaceSqlite => fetch_devspace_sqlite(source),
        SourceDriver::JsonlFile => fetch_jsonl_file(source),
    }
}

fn open_readonly_sqlite(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("无法以只读方式打开 SQLite：{e}"))?;
    let _ = conn.busy_timeout(Duration::from_secs(2));
    Ok(conn)
}

fn parse_json_or_raw(text: &str) -> Value {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return json!({});
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "raw": trimmed }))
}

fn parse_optional_json(text: Option<String>) -> Option<Value> {
    let text = text?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "raw": trimmed })))
}

fn sanitize_value(mut value: Value) -> Value {
    redact(&mut value);
    mcp_history::bounded(value)
}

fn parse_timestamp_ms(raw: &str) -> i64 {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw.trim()) {
        return dt.timestamp_millis();
    }
    if let Ok(num) = raw.trim().parse::<i64>() {
        return if num.abs() < 10_000_000_000 {
            num.saturating_mul(1000)
        } else {
            num
        };
    }
    chrono::Utc::now().timestamp_millis()
}

fn fetch_devspace_sqlite(source: &DataSource) -> Result<SyncBatch, String> {
    let resolved = resolve_source_path(source.driver, &source.config.path);
    let display = gpui_glint::paths::display_path(&resolved);
    if !resolved.exists() {
        return Err(format!("DevSpace 数据库不存在：{display}"));
    }
    if !resolved.is_file() {
        return Err(format!("DevSpace 数据库路径不是文件：{display}"));
    }
    let conn = open_readonly_sqlite(&resolved)?;
    let last_id = source.cursor.trim().parse::<i64>().unwrap_or(0);
    let mut stmt = conn
        .prepare(
            "SELECT
                tc.id,
                tc.tool_name,
                tc.origin,
                COALESCE(tc.request_id, ''),
                tc.arguments_json,
                tc.result_json,
                tc.error_json,
                tc.is_error,
                tc.started_at,
                tc.duration_ms,
                t.sequence,
                ws.id,
                ws.root
            FROM workspace_turn_tool_calls tc
            JOIN workspace_turns t ON t.id = tc.turn_id
            JOIN workspace_sessions ws ON ws.id = t.workspace_session_id
            WHERE tc.id > ?1
            ORDER BY tc.id ASC
            LIMIT ?2",
        )
        .map_err(|e| format!("查询 DevSpace 调用表失败：{e}"))?;

    let mut records = Vec::new();
    let mut max_id = last_id;
    let rows = stmt
        .query_map(params![last_id, MAX_PULL_BATCH as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, String>(11)?,
                row.get::<_, String>(12)?,
            ))
        })
        .map_err(|e| format!("读取 DevSpace 记录失败：{e}"))?;

    for row in rows {
        let (
            row_id,
            tool_name,
            origin,
            request_id,
            arguments_json,
            result_json,
            error_json,
            is_error,
            started_at,
            duration_ms,
            turn_seq,
            workspace_id,
            workspace_root,
        ) = row.map_err(|e| format!("解析 DevSpace 行失败：{e}"))?;
        if row_id > max_id {
            max_id = row_id;
        }
        let success = is_error == 0;
        let arguments = sanitize_value(parse_json_or_raw(&arguments_json));
        let parsed_result = parse_optional_json(result_json);
        let parsed_error = parse_optional_json(error_json).map(sanitize_value);
        let result = match (parsed_result, &parsed_error) {
            (Some(val), _) => sanitize_value(val),
            (None, Some(err)) => err.clone(),
            (None, None) => json!({}),
        };
        let meta = Some(sanitize_value(json!({
            "source": source.name,
            "driver": source.driver.as_str(),
            "origin": origin,
            "workspace": workspace_root,
            "session_id": workspace_id,
            "turn": turn_seq,
        })));
        let client = if origin.trim().is_empty() {
            source.name.clone()
        } else {
            format!("{} · {}", source.name, origin.trim())
        };
        let fallback_rpc_id = row_id.to_string();
        records.push(Record {
            summary: Summary {
                id: 0,
                started_at_ms: parse_timestamp_ms(&started_at),
                client: mcp_history::clip(&client, 128),
                rpc_id: mcp_history::clip(
                    if request_id.trim().is_empty() {
                        &fallback_rpc_id
                    } else {
                        request_id.trim()
                    },
                    256,
                ),
                tool: mcp_history::clip(&tool_name, 256),
                duration_ms: duration_ms.max(0) as u64,
                success,
                source_id: source.id.clone(),
                external_id: row_id.to_string(),
                workspace: mcp_history::clip(&workspace_root, 512),
                session_id: mcp_history::clip(&workspace_id, 128),
                turn_id: turn_seq.to_string(),
                arg_preview: String::new(),
            },
            arguments,
            result,
            error: parsed_error,
            meta,
        });
    }

    Ok(SyncBatch {
        source_id: source.id.clone(),
        records,
        next_cursor: max_id.to_string(),
    })
}

fn fetch_jsonl_file(source: &DataSource) -> Result<SyncBatch, String> {
    let resolved = resolve_source_path(source.driver, &source.config.path);
    let display = gpui_glint::paths::display_path(&resolved);
    if !resolved.exists() {
        return Err(format!("JSONL 文件不存在：{display}"));
    }
    let mut file = File::open(&resolved).map_err(|e| format!("无法打开 JSONL 文件：{e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("无法读取文件大小：{e}"))?
        .len();
    let mut offset = source.cursor.trim().parse::<u64>().unwrap_or(0);
    if file_len < offset {
        // File was truncated or rotated; restart from the beginning.
        offset = 0;
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("定位文件偏移失败：{e}"))?;
    let mut reader = BufReader::new(file);
    let mut records = Vec::new();
    let mut next_offset = offset;
    let mut buf = String::new();
    let mut processed = 0usize;

    while processed < MAX_JSONL_LINES_PER_SYNC {
        buf.clear();
        let bytes_read = reader
            .read_line(&mut buf)
            .map_err(|e| format!("读取 JSONL 行失败：{e}"))?;
        if bytes_read == 0 {
            break;
        }
        // Only consume complete lines ending in '\n' (or if EOF has a complete JSON object).
        let line_offset = next_offset;
        let trimmed = buf.trim();
        let ended_with_newline = buf.ends_with('\n');
        if trimmed.is_empty() {
            if ended_with_newline {
                next_offset += bytes_read as u64;
                continue;
            }
            break;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_) if !ended_with_newline => {
                // Partial line still being written; retry on next poll.
                break;
            }
            Err(_) => {
                // Skip malformed complete line so sync doesn't stall forever.
                next_offset += bytes_read as u64;
                continue;
            }
        };
        next_offset += bytes_read as u64;
        processed += 1;
        if let Some(record) = parse_jsonl_entry(source, line_offset, parsed) {
            records.push(record);
        }
    }

    Ok(SyncBatch {
        source_id: source.id.clone(),
        records,
        next_cursor: next_offset.to_string(),
    })
}

fn parse_jsonl_entry(source: &DataSource, line_offset: u64, value: Value) -> Option<Record> {
    let obj = value.as_object()?;
    let str_field = |keys: &[&str]| -> Option<String> {
        for key in keys {
            if let Some(val) = obj.get(*key) {
                if let Some(s) = val.as_str() {
                    let s = s.trim();
                    if !s.is_empty() {
                        return Some(s.to_owned());
                    }
                } else if val.is_number() {
                    return Some(val.to_string());
                }
            }
        }
        None
    };

    let tool = str_field(&["tool", "tool_name", "toolName", "name", "event"])?;
    let started_at_ms = ["started_at_ms", "startedAtMs", "ts", "timestamp", "time", "started_at"]
        .iter()
        .find_map(|key| obj.get(*key))
        .map(extract_timestamp_ms)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let duration_ms = ["duration_ms", "durationMs", "elapsed_ms", "elapsedMs"]
        .iter()
        .find_map(|key| obj.get(*key))
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.) as u64)))
        .unwrap_or(0);
    let error_val = obj
        .get("error")
        .or_else(|| obj.get("error_json"))
        .filter(|v| !v.is_null())
        .cloned()
        .map(sanitize_value);
    let success = obj
        .get("success")
        .or_else(|| obj.get("ok"))
        .and_then(Value::as_bool)
        .or_else(|| {
            obj.get("is_error")
                .or_else(|| obj.get("isError"))
                .and_then(Value::as_bool)
                .map(|is_err| !is_err)
        })
        .unwrap_or_else(|| {
            if error_val.is_some() {
                return false;
            }
            !matches!(
                obj.get("level").and_then(Value::as_str),
                Some("error" | "warn")
            )
        });

    let client = str_field(&["client", "origin", "agent", "source"])
        .unwrap_or_else(|| source.name.clone());
    let request_id = str_field(&["request_id", "requestId", "rpc_id", "rpcId", "id"])
        .unwrap_or_else(|| format!("L{line_offset}"));
    let external_id = str_field(&["external_id", "externalId", "id"])
        .unwrap_or_else(|| format!("offset:{line_offset}"));
    let workspace = str_field(&["workspace", "workspace_root", "root", "cwd"]).unwrap_or_default();
    let session_id =
        str_field(&["session_id", "sessionId", "workspace_id", "workspaceId"]).unwrap_or_default();
    let turn_id = str_field(&["turn_id", "turnId", "turn", "sequence"]).unwrap_or_default();

    let arguments = obj
        .get("arguments")
        .or_else(|| obj.get("args"))
        .or_else(|| obj.get("input"))
        .or_else(|| obj.get("params"))
        .cloned()
        .map(sanitize_value)
        .unwrap_or_else(|| sanitize_value(value.clone()));
    let result = obj
        .get("result")
        .or_else(|| obj.get("output"))
        .cloned()
        .map(sanitize_value)
        .or_else(|| error_val.clone())
        .unwrap_or_else(|| json!({ "ok": success }));
    let meta = obj
        .get("meta")
        .cloned()
        .map(sanitize_value)
        .or_else(|| Some(sanitize_value(json!({ "source": source.name, "driver": source.driver.as_str() }))));

    Some(Record {
        summary: Summary {
            id: 0,
            started_at_ms,
            client: mcp_history::clip(&client, 128),
            rpc_id: mcp_history::clip(&request_id, 256),
            tool: mcp_history::clip(&tool, 256),
            duration_ms,
            success,
            source_id: source.id.clone(),
            external_id: mcp_history::clip(&external_id, 256),
            workspace: mcp_history::clip(&workspace, 512),
            session_id: mcp_history::clip(&session_id, 128),
            turn_id: mcp_history::clip(&turn_id, 64),
            arg_preview: String::new(),
        },
        arguments,
        result,
        error: error_val,
        meta,
    })
}

fn extract_timestamp_ms(value: &Value) -> i64 {
    if let Some(s) = value.as_str() {
        return parse_timestamp_ms(s);
    }
    if let Some(n) = value.as_i64() {
        return if n.abs() < 10_000_000_000 {
            n.saturating_mul(1000)
        } else {
            n
        };
    }
    if let Some(f) = value.as_f64() {
        return if f.abs() < 10_000_000_000.0 {
            (f * 1000.0) as i64
        } else {
            f as i64
        };
    }
    chrono::Utc::now().timestamp_millis()
}

impl Store {
    pub fn tool_call_sources(&self) -> Result<Vec<DataSource>, String> {
        let mut stmt = self
            .connection
            .prepare(
                "SELECT id,name,mode,driver,config_json,cursor,enabled,last_sync_at_ms,last_error FROM tool_call_sources ORDER BY rowid ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let config_text: String = row.get(4)?;
                let config = serde_json::from_str(&config_text).unwrap_or(SourceConfig {
                    path: String::new(),
                    poll_interval_secs: default_poll_interval_secs(),
                });
                Ok(DataSource {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    mode: SourceMode::parse(&row.get::<_, String>(2)?),
                    driver: SourceDriver::parse(&row.get::<_, String>(3)?),
                    config,
                    cursor: row.get(5)?,
                    enabled: row.get::<_, i64>(6)? != 0,
                    last_sync_at_ms: row.get(7)?,
                    last_error: row.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn upsert_tool_call_source(
        &mut self,
        id: Option<&str>,
        name: &str,
        driver: SourceDriver,
        config: &SourceConfig,
        enabled: bool,
    ) -> Result<DataSource, String> {
        let (name, config) = validate_source_input(name, driver, config)?;
        let existing = self.tool_call_sources()?;
        if existing
            .iter()
            .any(|s| s.name == name && Some(s.id.as_str()) != id)
        {
            return Err("数据源名称已存在".into());
        }
        let config_json = serde_json::to_string(&config).map_err(|e| e.to_string())?;
        if let Some(existing_id) = id {
            let previous = existing
                .iter()
                .find(|s| s.id == existing_id)
                .ok_or("数据源不存在")?;
            // Reset cursor when path or driver changes so the new file is read from scratch.
            let reset_cursor =
                previous.driver != driver || previous.config.path != config.path;
            let cursor = if reset_cursor {
                String::new()
            } else {
                previous.cursor.clone()
            };
            self.connection
                .execute(
                    "UPDATE tool_call_sources SET name=?1,driver=?2,config_json=?3,cursor=?4,enabled=?5,last_error=NULL WHERE id=?6",
                    params![
                        name,
                        driver.as_str(),
                        config_json,
                        cursor,
                        i64::from(enabled),
                        existing_id
                    ],
                )
                .map_err(|e| e.to_string())?;
            Ok(DataSource {
                id: existing_id.to_owned(),
                name,
                mode: SourceMode::Pull,
                driver,
                config,
                cursor,
                enabled,
                last_sync_at_ms: previous.last_sync_at_ms,
                last_error: None,
            })
        } else {
            let new_id = format!("src-{}", uuid::Uuid::new_v4());
            self.connection
                .execute(
                    "INSERT INTO tool_call_sources(id,name,mode,driver,config_json,cursor,enabled) VALUES(?1,?2,?3,?4,?5,'',?6)",
                    params![
                        new_id,
                        name,
                        SourceMode::Pull.as_str(),
                        driver.as_str(),
                        config_json,
                        i64::from(enabled)
                    ],
                )
                .map_err(|e| e.to_string())?;
            Ok(DataSource {
                id: new_id,
                name,
                mode: SourceMode::Pull,
                driver,
                config,
                cursor: String::new(),
                enabled,
                last_sync_at_ms: None,
                last_error: None,
            })
        }
    }

    pub fn set_tool_call_source_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let updated = self
            .connection
            .execute(
                "UPDATE tool_call_sources SET enabled=?1 WHERE id=?2",
                params![i64::from(enabled), id],
            )
            .map_err(|e| e.to_string())?;
        if updated != 1 {
            return Err("数据源不存在".into());
        }
        Ok(())
    }

    pub fn delete_tool_call_source(
        &mut self,
        id: &str,
        delete_records: bool,
    ) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        if delete_records {
            tx.execute(
                "DELETE FROM mcp_calls WHERE workspace_id=?1 AND source_id=?2",
                params![EXTERNAL_WORKSPACE_ID, id],
            )
            .map_err(|e| e.to_string())?;
        }
        let removed = tx
            .execute("DELETE FROM tool_call_sources WHERE id=?1", params![id])
            .map_err(|e| e.to_string())?;
        if removed != 1 {
            return Err("数据源不存在".into());
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn apply_sync_batch(&mut self, batch: &SyncBatch) -> Result<SyncOutcome, String> {
        let fetched = batch.records.len();
        let inserted = self.append_external_calls(&batch.source_id, &batch.records)?;
        let now = chrono::Utc::now().timestamp_millis();
        self.connection
            .execute(
                "UPDATE tool_call_sources SET cursor=?1,last_sync_at_ms=?2,last_error=NULL WHERE id=?3",
                params![batch.next_cursor, now, batch.source_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(SyncOutcome { inserted, fetched })
    }

    pub fn record_source_sync_error(&mut self, source_id: &str, error: &str) -> Result<(), String> {
        let now = chrono::Utc::now().timestamp_millis();
        self.connection
            .execute(
                "UPDATE tool_call_sources SET last_sync_at_ms=?1,last_error=?2 WHERE id=?3",
                params![now, mcp_history::clip(error, 512), source_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(test)]
    pub fn sync_tool_call_source(&mut self, id: &str) -> Result<SyncOutcome, String> {
        let source = self
            .tool_call_sources()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or("数据源不存在")?;
        match fetch_source_batch(&source) {
            Ok(batch) => self.apply_sync_batch(&batch),
            Err(error) => {
                let _ = self.record_source_sync_error(id, &error);
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn create_mock_devspace_db(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE workspace_sessions (
                id TEXT PRIMARY KEY,
                root TEXT NOT NULL
             );
             CREATE TABLE workspace_turns (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                workspace_session_id TEXT NOT NULL,
                sequence INTEGER NOT NULL
             );
             CREATE TABLE workspace_turn_tool_calls (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                turn_id INTEGER NOT NULL,
                origin TEXT NOT NULL DEFAULT 'model',
                conversation_scope_id TEXT,
                request_id TEXT,
                tool_name TEXT NOT NULL,
                arguments_json TEXT NOT NULL,
                result_json TEXT,
                error_json TEXT,
                is_error INTEGER NOT NULL DEFAULT 0,
                started_at TEXT NOT NULL,
                completed_at TEXT NOT NULL,
                duration_ms INTEGER NOT NULL
             );
             INSERT INTO workspace_sessions(id, root) VALUES('ws_demo', 'D:\\Workspace\\OpenSource\\gpui-glint');
             INSERT INTO workspace_turns(id, workspace_session_id, sequence) VALUES(1, 'ws_demo', 1);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn devspace_sqlite_pull_is_incremental_idempotent_and_redacts_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let devspace_db = dir.path().join("devspace.sqlite");
        let glint_db = dir.path().join("glint.sqlite3");

        let dev_conn = create_mock_devspace_db(&devspace_db);
        dev_conn
            .execute(
                "INSERT INTO workspace_turn_tool_calls(turn_id,origin,request_id,tool_name,arguments_json,result_json,error_json,is_error,started_at,completed_at,duration_ms) VALUES(1,'model','req-1','bash',?1,?2,NULL,0,'2026-12-14T08:00:00Z','2026-12-14T08:00:01Z',120)",
                params![
                    r#"{"command":"git status","authorization":"Bearer secret-token-xyz"}"#,
                    r#"{"result":"clean","token":"top-secret-key"}"#,
                ],
            )
            .unwrap();
        dev_conn
            .execute(
                "INSERT INTO workspace_turn_tool_calls(turn_id,origin,request_id,tool_name,arguments_json,result_json,error_json,is_error,started_at,completed_at,duration_ms) VALUES(1,'model','req-2','edit',?1,NULL,?2,1,'2026-12-14T08:01:00Z','2026-12-14T08:01:00Z',15)",
                params![r#"{"path":"src/lib.rs"}"#, r#"{"error":"old_text not found"}"#],
            )
            .unwrap();

        let mut store = Store::open(&glint_db).unwrap();
        let config = SourceConfig {
            path: devspace_db.to_string_lossy().into_owned(),
            poll_interval_secs: 5,
        };
        assert!(test_source_config(SourceDriver::DevSpaceSqlite, &config).is_ok());

        let source = store
            .upsert_tool_call_source(None, "DevSpace", SourceDriver::DevSpaceSqlite, &config, true)
            .unwrap();
        let first = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(first.fetched, 2);
        assert_eq!(first.inserted, 2);

        // Second sync with no new rows inserts nothing.
        let second = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(second.fetched, 0);
        assert_eq!(second.inserted, 0);

        // Verify records, source filter, error tab, and secret redaction.
        let page = store
            .mcp_call_page_for_source(Some(&source.id), "", None, None, 50)
            .unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.rows[0].tool, "edit");
        assert!(!page.rows[0].success);
        assert_eq!(page.rows[0].workspace, "D:\\Workspace\\OpenSource\\gpui-glint");
        assert_eq!(page.rows[0].session_id, "ws_demo");
        assert_eq!(page.rows[0].turn_id, "1");

        let ok_record = store.mcp_call_record(page.rows[1].id).unwrap();
        assert!(!ok_record.arguments.to_string().contains("secret-token-xyz"));
        assert!(!ok_record.result.to_string().contains("top-secret-key"));
        assert_eq!(ok_record.arguments["authorization"], "[REDACTED]");
        assert_eq!(ok_record.result["token"], "[REDACTED]");

        let err_record = store.mcp_call_record(page.rows[0].id).unwrap();
        assert!(err_record.error.is_some());
        assert!(err_record.meta.is_some());

        // Appending a 3rd row in DevSpace pulls only the new row.
        dev_conn
            .execute(
                "INSERT INTO workspace_turn_tool_calls(turn_id,origin,request_id,tool_name,arguments_json,result_json,error_json,is_error,started_at,completed_at,duration_ms) VALUES(1,'model','req-3','read',?1,?2,NULL,0,'2026-12-14T08:02:00Z','2026-12-14T08:02:00Z',5)",
                params![r#"{"path":"README.md"}"#, r#"{"result":"ok"}"#],
            )
            .unwrap();
        let third = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(third.fetched, 1);
        assert_eq!(third.inserted, 1);

        // Deleting the source with delete_records=true cleans up imported rows.
        store.delete_tool_call_source(&source.id, true).unwrap();
        let after = store
            .mcp_call_page_for_source(Some(&source.id), "", None, None, 50)
            .unwrap();
        assert_eq!(after.total, 0);
    }

    #[test]
    fn jsonl_pull_tracks_byte_offset_handles_append_and_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("agent.jsonl");
        let glint_db = dir.path().join("glint.sqlite3");

        {
            let mut f = File::create(&log_path).unwrap();
            writeln!(
                f,
                r#"{{"id":"evt-1","ts":"2026-12-14T09:00:00Z","tool":"kdev_logs","client":"kdev","duration_ms":34,"success":true,"args":{{"token":"plain-token"}},"output":{{"lines":10}}}}"#
            )
            .unwrap();
            // Partial trailing line without newline should not stall or be lost.
            write!(f, r#"{{"id":"evt-2","tool":"incomp"#).unwrap();
        }

        let mut store = Store::open(&glint_db).unwrap();
        let config = SourceConfig {
            path: log_path.to_string_lossy().into_owned(),
            poll_interval_secs: 3,
        };
        assert!(test_source_config(SourceDriver::JsonlFile, &config).is_ok());

        let source = store
            .upsert_tool_call_source(None, "kdev 日志", SourceDriver::JsonlFile, &config, true)
            .unwrap();
        let first = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(first.fetched, 1);
        assert_eq!(first.inserted, 1);

        // Complete the trailing line and append another record.
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&log_path)
                .unwrap();
            writeln!(
                f,
                r#"lete","ts":"2026-12-14T09:01:00Z","success":false,"error":"timeout"}}"#
            )
            .unwrap();
        }
        let second = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(second.fetched, 1);
        assert_eq!(second.inserted, 1);

        let page = store
            .mcp_call_page_for_source(Some(&source.id), "", None, None, 50)
            .unwrap();
        assert_eq!(page.total, 2);
        let first_rec = store.mcp_call_record(page.rows[1].id).unwrap();
        assert_eq!(first_rec.arguments["token"], "[REDACTED]");
        assert_eq!(page.rows[0].tool, "incomplete");
        assert!(!page.rows[0].success);

        // Simulate file truncation/rotation with a shorter new file.
        {
            let mut f = File::create(&log_path).unwrap();
            writeln!(
                f,
                r#"{{"id":"evt-3","ts":"2026-12-14T09:05:00Z","tool":"kdev_status","success":true}}"#
            )
            .unwrap();
        }
        let third = store.sync_tool_call_source(&source.id).unwrap();
        assert_eq!(third.fetched, 1);
        assert_eq!(third.inserted, 1);
        assert_eq!(
            store
                .mcp_call_page_for_source(Some(&source.id), "", None, None, 50)
                .unwrap()
                .total,
            3
        );
    }

    #[test]
    fn path_normalization_strips_quotes_resolves_directories_and_parses_jsonc_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("windows").join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let db_file = state_dir.join("devspace.sqlite");
        create_mock_devspace_db(&db_file);

        // Quoted path copied from Explorer resolves cleanly.
        let quoted = format!("\"{}\"", db_file.display());
        assert_eq!(
            resolve_source_path(SourceDriver::DevSpaceSqlite, &quoted),
            db_file
        );

        // Passing either the state directory or parent workspace directory resolves to devspace.sqlite.
        assert_eq!(
            resolve_source_path(
                SourceDriver::DevSpaceSqlite,
                &state_dir.to_string_lossy()
            ),
            db_file
        );
        assert_eq!(
            resolve_source_path(
                SourceDriver::DevSpaceSqlite,
                &dir.path().join("windows").to_string_lossy()
            ),
            db_file
        );

        // Tilde expansion never leaves mixed forward/backward slashes.
        let expanded = expand_tilde("~/.local/share/devspace/devspace.sqlite");
        let expanded_str = expanded.to_string_lossy();
        if cfg!(windows) {
            assert!(!expanded_str.contains('/'), "unexpected slash in {expanded_str}");
        }

        // JSONC config parser extracts storage.stateDir while ignoring comments.
        let jsonc = r#"{
            // comment with "fake": "value"
            "storage": {
                /* block comment */
                "stateDir": "~/devspace-local/windows/state"
            }
        }"#;
        assert_eq!(
            parse_devspace_state_dir(jsonc).as_deref(),
            Some("~/devspace-local/windows/state")
        );
    }
}
