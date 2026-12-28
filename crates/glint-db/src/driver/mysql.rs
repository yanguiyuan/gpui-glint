use super::{DbDriver, format_bytes_hex, looks_like_query, truncate_cell};
use crate::model::{ColumnInfo, ConnectionConfig, QueryResult, TableInfo};
use mysql::{params, prelude::Queryable};
use std::time::{Duration, Instant};

pub(super) struct MySqlDriver;

pub(super) fn open_mysql(
    config: &ConnectionConfig,
    database: Option<&str>,
) -> Result<mysql::Conn, String> {
    open_mysql_with_flags(config, database, mysql::consts::CapabilityFlags::empty())
}

pub(super) fn open_mysql_with_flags(
    config: &ConnectionConfig,
    database: Option<&str>,
    flags: mysql::consts::CapabilityFlags,
) -> Result<mysql::Conn, String> {
    let db = database
        .filter(|d| !d.trim().is_empty())
        .or_else(|| (!config.database.trim().is_empty()).then_some(config.database.trim()));
    let mut builder = mysql::OptsBuilder::new()
        .additional_capabilities(flags)
        .ip_or_hostname(Some(config.host.trim()))
        .tcp_port(if config.port == 0 { 3306 } else { config.port })
        .user(Some(config.username.trim()))
        .tcp_connect_timeout(Some(Duration::from_secs(5)))
        .read_timeout(Some(Duration::from_secs(15)))
        .write_timeout(Some(Duration::from_secs(15)));
    if !config.password.is_empty() {
        builder = builder.pass(Some(config.password.as_str()));
    }
    if let Some(db) = db {
        builder = builder.db_name(Some(db));
    }
    mysql::Conn::new(builder).map_err(|e| format!("连接 MySQL 失败：{e}"))
}

fn format_mysql_value(value: mysql::Value) -> String {
    match value {
        mysql::Value::NULL => "NULL".into(),
        mysql::Value::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(text) => truncate_cell(text),
            Err(err) => format_bytes_hex(err.as_bytes()),
        },
        mysql::Value::Int(v) => v.to_string(),
        mysql::Value::UInt(v) => v.to_string(),
        mysql::Value::Float(v) => v.to_string(),
        mysql::Value::Double(v) => v.to_string(),
        mysql::Value::Date(y, m, d, h, min, s, us) => {
            if h == 0 && min == 0 && s == 0 && us == 0 {
                format!("{y:04}-{m:02}-{d:02}")
            } else if us == 0 {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
            } else {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}.{us:06}")
            }
        }
        mysql::Value::Time(neg, days, h, min, s, us) => {
            let sign = if neg { "-" } else { "" };
            let total_h = days * 24 + u32::from(h);
            if us == 0 {
                format!("{sign}{total_h:02}:{min:02}:{s:02}")
            } else {
                format!("{sign}{total_h:02}:{min:02}:{s:02}.{us:06}")
            }
        }
    }
}

fn mysql_result(
    result: mysql::QueryResult<'_, '_, '_, impl mysql::prelude::Protocol>,
    last_column_is_snapshot: bool,
    started: Instant,
) -> Result<QueryResult, String> {
    let columns: Vec<String> = result
        .columns()
        .as_ref()
        .iter()
        .map(|c| c.name_str().into_owned())
        .collect();
    let col_count = columns.len();
    let mut rows = Vec::new();
    for row_res in result {
        let row = row_res.map_err(|e| format!("读取行失败：{e}"))?;
        let mut cells = Vec::with_capacity(col_count);
        for i in 0..col_count - usize::from(last_column_is_snapshot) {
            let val = row
                .get_opt::<mysql::Value, usize>(i)
                .transpose()
                .ok()
                .flatten()
                .unwrap_or(mysql::Value::NULL);
            cells.push(format_mysql_value(val));
        }
        if last_column_is_snapshot {
            cells.push(
                row.get_opt::<String, _>(col_count - 1)
                    .and_then(Result::ok)
                    .unwrap_or_default(),
            );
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
}

impl DbDriver for MySqlDriver {
    fn test_connection(&self, config: &ConnectionConfig) -> Result<String, String> {
        let started = Instant::now();
        let mut conn = open_mysql(config, None)?;
        let version: String = conn
            .query_first("SELECT VERSION()")
            .map_err(|e| format!("查询版本失败：{e}"))?
            .unwrap_or_else(|| "MySQL".into());
        Ok(format!(
            "连接成功（{version}，耗时 {} ms）",
            started.elapsed().as_millis()
        ))
    }

    fn list_databases(&self, config: &ConnectionConfig) -> Result<Vec<String>, String> {
        let mut conn = open_mysql(config, None)?;
        conn.query::<String, _>("SHOW DATABASES")
            .map_err(|e| format!("获取数据库列表失败：{e}"))
    }

    fn list_tables(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
    ) -> Result<Vec<TableInfo>, String> {
        let mut conn = open_mysql(config, database)?;
        let db = database
            .filter(|d| !d.trim().is_empty())
            .or_else(|| (!config.database.trim().is_empty()).then_some(config.database.trim()))
            .ok_or("请先选择要查看的 MySQL 数据库")?;
        let rows: Vec<(String, String)> = conn
            .exec(
                "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = ? ORDER BY TABLE_TYPE, TABLE_NAME",
                (db,),
            )
            .map_err(|e| format!("读取表列表失败：{e}"))?;
        Ok(rows
            .into_iter()
            .map(|(name, kind)| TableInfo {
                name,
                is_view: kind.eq_ignore_ascii_case("VIEW"),
            })
            .collect())
    }

    fn describe_table(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        table: &str,
    ) -> Result<Vec<ColumnInfo>, String> {
        let mut conn = open_mysql(config, database)?;
        let db = database
            .filter(|d| !d.trim().is_empty())
            .or_else(|| (!config.database.trim().is_empty()).then_some(config.database.trim()))
            .ok_or("请先选择 MySQL 数据库")?;
        let rows: Vec<(String, String, String, String, Option<String>)> = conn
            .exec(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT \
                 FROM information_schema.COLUMNS \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
                 ORDER BY ORDINAL_POSITION",
                (db, table),
            )
            .map_err(|e| format!("读取表结构失败：{e}"))?;
        Ok(rows
            .into_iter()
            .map(|(name, data_type, nullable, key, default)| ColumnInfo {
                name,
                data_type,
                nullable: nullable.eq_ignore_ascii_case("YES"),
                primary_key: key.eq_ignore_ascii_case("PRI"),
                default_value: default.unwrap_or_default(),
            })
            .collect())
    }

    fn count_rows(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        count_sql: &str,
        needle: Option<&str>,
    ) -> Option<u64> {
        let mut conn = open_mysql(config, database).ok()?;
        match needle {
            Some(value) => conn.exec_first(count_sql, params! {"needle" => value}),
            None => conn.query_first(count_sql),
        }
        .ok()
        .flatten()
    }

    fn execute_query_inner(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        sql: &str,
        last_column_is_snapshot: bool,
        needle: Option<&str>,
    ) -> Result<QueryResult, String> {
        let sql = sql.trim();
        if sql.is_empty() {
            return Err("SQL 语句不能为空".into());
        }
        let started = Instant::now();
        let mut conn = open_mysql(config, database)?;
        if looks_like_query(sql) {
            if let Some(value) = needle {
                let result = conn
                    .exec_iter(sql, params! {"needle" => value})
                    .map_err(|e| format!("MySQL 查询失败：{e}"))?;
                mysql_result(result, last_column_is_snapshot, started)
            } else {
                let result = conn
                    .query_iter(sql)
                    .map_err(|e| format!("MySQL 查询失败：{e}"))?;
                mysql_result(result, last_column_is_snapshot, started)
            }
        } else {
            conn.query_drop(sql)
                .map_err(|e| format!("MySQL 执行失败：{e}"))?;
            let affected = conn.affected_rows();
            Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                total_rows: None,
                affected_rows: Some(affected),
                elapsed_ms: started.elapsed().as_millis() as u64,
                message: Some(format!("执行成功，影响 {affected} 行")),
            })
        }
    }
}
