use super::{DbDriver, format_bytes_hex, looks_like_query, quote_ident, truncate_cell};
use crate::model::{ColumnInfo, ConnectionConfig, DbKind, QueryResult, TableInfo};
use rusqlite::types::ValueRef;
use std::time::{Duration, Instant};

pub(super) struct SqliteDriver;

pub(super) fn open_sqlite(config: &ConnectionConfig) -> Result<rusqlite::Connection, String> {
    if config.file_path.trim().is_empty() {
        return Err("SQLite 文件路径不能为空".into());
    }
    let conn = rusqlite::Connection::open(config.file_path.trim())
        .map_err(|e| format!("打开 SQLite 失败：{e}"))?;
    let _ = conn.busy_timeout(Duration::from_secs(3));
    Ok(conn)
}

fn format_sqlite_value(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(v) => v.to_string(),
        ValueRef::Real(v) => v.to_string(),
        ValueRef::Text(bytes) => truncate_cell(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => format_bytes_hex(bytes),
    }
}

impl DbDriver for SqliteDriver {
    fn test_connection(&self, config: &ConnectionConfig) -> Result<String, String> {
        let started = Instant::now();
        let conn = open_sqlite(config)?;
        let version: String = conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .map_err(|e| format!("查询版本失败：{e}"))?;
        Ok(format!(
            "连接成功（SQLite {version}，耗时 {} ms）",
            started.elapsed().as_millis()
        ))
    }

    fn list_databases(&self, _config: &ConnectionConfig) -> Result<Vec<String>, String> {
        Ok(vec!["main".into()])
    }

    fn list_tables(
        &self,
        config: &ConnectionConfig,
        _database: Option<&str>,
    ) -> Result<Vec<TableInfo>, String> {
        let conn = open_sqlite(config)?;
        let mut stmt = conn
            .prepare(
                "SELECT name, type FROM sqlite_master \
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' \
                 ORDER BY type, name",
            )
            .map_err(|e| format!("读取表列表失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let name: String = row.get(0)?;
                let kind: String = row.get(1)?;
                Ok(TableInfo {
                    name,
                    is_view: kind == "view",
                })
            })
            .map_err(|e| format!("读取表列表失败：{e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取表列表失败：{e}"))
    }

    fn describe_table(
        &self,
        config: &ConnectionConfig,
        _database: Option<&str>,
        table: &str,
    ) -> Result<Vec<ColumnInfo>, String> {
        let conn = open_sqlite(config)?;
        let sql = format!("PRAGMA table_info({})", quote_ident(DbKind::Sqlite, table));
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("读取表结构失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let name: String = row.get(1)?;
                let data_type: String = row.get(2)?;
                let notnull: i64 = row.get(3)?;
                let dflt = format_sqlite_value(row.get_ref(4)?);
                let pk: i64 = row.get(5)?;
                Ok(ColumnInfo {
                    name,
                    data_type: if data_type.is_empty() {
                        "ANY".into()
                    } else {
                        data_type
                    },
                    nullable: notnull == 0,
                    primary_key: pk > 0,
                    default_value: if dflt == "NULL" { String::new() } else { dflt },
                })
            })
            .map_err(|e| format!("读取表结构失败：{e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取表结构失败：{e}"))
    }

    fn count_rows(
        &self,
        config: &ConnectionConfig,
        _database: Option<&str>,
        count_sql: &str,
        needle: Option<&str>,
    ) -> Option<u64> {
        let conn = open_sqlite(config).ok()?;
        conn.query_row(count_sql, rusqlite::params_from_iter(needle), |r| {
            r.get::<_, i64>(0)
        })
        .ok()
        .map(|n| n.max(0) as u64)
    }

    fn execute_query_inner(
        &self,
        config: &ConnectionConfig,
        _database: Option<&str>,
        sql: &str,
        last_column_is_snapshot: bool,
        needle: Option<&str>,
    ) -> Result<QueryResult, String> {
        let sql = sql.trim();
        if sql.is_empty() {
            return Err("SQL 语句不能为空".into());
        }
        let started = Instant::now();
        let conn = open_sqlite(config)?;
        if looks_like_query(sql) {
            let mut stmt = conn
                .prepare(sql)
                .map_err(|e| format!("SQL 语法或执行错误：{e}"))?;
            let columns: Vec<String> = stmt
                .column_names()
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            let col_count = columns.len();
            let mut rows_iter = stmt
                .query(rusqlite::params_from_iter(needle))
                .map_err(|e| format!("查询执行失败：{e}"))?;
            let mut rows = Vec::new();
            while let Some(row) = rows_iter
                .next()
                .map_err(|e| format!("读取结果行失败：{e}"))?
            {
                let mut cells = Vec::with_capacity(col_count);
                for i in 0..col_count - usize::from(last_column_is_snapshot) {
                    let cell = row
                        .get_ref(i)
                        .map(format_sqlite_value)
                        .unwrap_or_else(|_| "<err>".into());
                    cells.push(cell);
                }
                if last_column_is_snapshot {
                    cells.push(row.get::<_, String>(col_count - 1).unwrap_or_default());
                }
                rows.push(cells);
            }
            Ok(QueryResult {
                columns,
                rows,
                total_rows: None,
                affected_rows: None,
                elapsed_ms: started.elapsed().as_millis() as u64,
                message: None,
            })
        } else {
            let affected = conn
                .execute(sql, [])
                .map_err(|e| format!("执行失败：{e}"))?;
            Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                total_rows: None,
                affected_rows: Some(affected as u64),
                elapsed_ms: started.elapsed().as_millis() as u64,
                message: Some(format!("执行成功，影响 {affected} 行")),
            })
        }
    }
}
