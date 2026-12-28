use super::{DbDriver, format_bytes_hex, looks_like_query, truncate_cell};
use crate::model::{ColumnInfo, ConnectionConfig, QueryResult, TableInfo};
use std::time::{Duration, Instant};

pub(super) struct PostgresDriver;

pub(super) fn open_postgres(
    config: &ConnectionConfig,
    database: Option<&str>,
) -> Result<postgres::Client, String> {
    let db = database
        .filter(|d| !d.trim().is_empty())
        .or_else(|| (!config.database.trim().is_empty()).then_some(config.database.trim()))
        .unwrap_or("postgres");
    let mut pg = postgres::Config::new();
    pg.host(config.host.trim());
    pg.port(if config.port == 0 { 5432 } else { config.port });
    pg.user(config.username.trim());
    if !config.password.is_empty() {
        pg.password(config.password.as_str());
    }
    pg.dbname(db);
    pg.connect_timeout(Duration::from_secs(5));
    pg.connect(postgres::NoTls)
        .map_err(|e| format!("连接 PostgreSQL 失败：{e}"))
}

fn format_postgres_cell(row: &postgres::Row, index: usize) -> String {
    use postgres::types::Type;
    let ty = row.columns()[index].type_();
    if *ty == Type::BOOL {
        return row
            .try_get::<_, Option<bool>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::INT2 {
        return row
            .try_get::<_, Option<i16>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::INT4 {
        return row
            .try_get::<_, Option<i32>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::INT8 {
        return row
            .try_get::<_, Option<i64>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::FLOAT4 {
        return row
            .try_get::<_, Option<f32>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::FLOAT8 {
        return row
            .try_get::<_, Option<f64>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::BYTEA {
        return row
            .try_get::<_, Option<Vec<u8>>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |b| format_bytes_hex(&b));
    }
    if *ty == Type::OID {
        return row
            .try_get::<_, Option<u32>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| v.to_string());
    }
    if *ty == Type::TIMESTAMPTZ {
        return row
            .try_get::<_, Option<chrono::DateTime<chrono::FixedOffset>>>(index)
            .ok()
            .flatten()
            .map_or_else(
                || "NULL".into(),
                |dt| {
                    dt.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                },
            );
    }
    if *ty == Type::TIMESTAMP {
        return row
            .try_get::<_, Option<chrono::NaiveDateTime>>(index)
            .ok()
            .flatten()
            .map_or_else(
                || "NULL".into(),
                |dt| dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            );
    }
    if *ty == Type::DATE {
        return row
            .try_get::<_, Option<chrono::NaiveDate>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |d| d.format("%Y-%m-%d").to_string());
    }
    if *ty == Type::TIME {
        return row
            .try_get::<_, Option<chrono::NaiveTime>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |t| t.format("%H:%M:%S").to_string());
    }
    if *ty == Type::UUID {
        return row
            .try_get::<_, Option<uuid::Uuid>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |u| u.to_string());
    }
    if *ty == Type::JSON || *ty == Type::JSONB {
        return row
            .try_get::<_, Option<serde_json::Value>>(index)
            .ok()
            .flatten()
            .map_or_else(|| "NULL".into(), |v| truncate_cell(v.to_string()));
    }
    match row.try_get::<_, Option<String>>(index) {
        Ok(Some(text)) => truncate_cell(text),
        Ok(None) => "NULL".into(),
        Err(_) => format!("<{}>", ty.name()),
    }
}

fn postgres_params<'a>(needle: &'a Option<&str>) -> Vec<&'a (dyn postgres::types::ToSql + Sync)> {
    needle
        .iter()
        .map(|value| value as &(dyn postgres::types::ToSql + Sync))
        .collect()
}

impl DbDriver for PostgresDriver {
    fn test_connection(&self, config: &ConnectionConfig) -> Result<String, String> {
        let started = Instant::now();
        let mut client = open_postgres(config, None)?;
        let row = client
            .query_one("SELECT current_database()", &[])
            .map_err(|e| format!("查询数据库失败：{e}"))?;
        let db: String = row.get(0);
        Ok(format!(
            "连接成功（数据库 {db}，耗时 {} ms）",
            started.elapsed().as_millis()
        ))
    }

    fn list_databases(&self, config: &ConnectionConfig) -> Result<Vec<String>, String> {
        let mut client = open_postgres(config, None)?;
        let rows = client
            .query(
                "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname",
                &[],
            )
            .map_err(|e| format!("获取数据库列表失败：{e}"))?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    fn list_tables(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
    ) -> Result<Vec<TableInfo>, String> {
        let mut client = open_postgres(config, database)?;
        let rows = client
            .query(
                "SELECT table_name, table_type FROM information_schema.tables \
                 WHERE table_schema = 'public' ORDER BY table_type, table_name",
                &[],
            )
            .map_err(|e| format!("读取表列表失败：{e}"))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                let kind: String = r.get(1);
                TableInfo {
                    name,
                    is_view: kind.eq_ignore_ascii_case("VIEW"),
                }
            })
            .collect())
    }

    fn describe_table(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        table: &str,
    ) -> Result<Vec<ColumnInfo>, String> {
        let mut client = open_postgres(config, database)?;
        let rows = client
            .query(
                "SELECT c.column_name, c.data_type, c.is_nullable, c.column_default, \
                 EXISTS ( \
                   SELECT 1 FROM information_schema.table_constraints tc \
                   JOIN information_schema.key_column_usage kcu \
                     ON tc.constraint_name = kcu.constraint_name \
                    AND tc.table_schema = kcu.table_schema \
                    AND tc.table_name = kcu.table_name \
                   WHERE tc.table_schema = c.table_schema \
                     AND tc.table_name = c.table_name \
                     AND kcu.column_name = c.column_name \
                     AND tc.constraint_type = 'PRIMARY KEY' \
                 ) AS is_pk \
                 FROM information_schema.columns c \
                 WHERE c.table_schema = 'public' AND c.table_name = $1 \
                 ORDER BY c.ordinal_position",
                &[&table],
            )
            .map_err(|e| format!("读取表结构失败：{e}"))?;
        Ok(rows
            .into_iter()
            .map(|r| ColumnInfo {
                name: r.get(0),
                data_type: r.get(1),
                nullable: r.get::<_, String>(2).eq_ignore_ascii_case("YES"),
                default_value: r.get::<_, Option<String>>(3).unwrap_or_default(),
                primary_key: r.get(4),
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
        let mut client = open_postgres(config, database).ok()?;
        client
            .query_one(count_sql, postgres_params(&needle).as_slice())
            .ok()
            .map(|r| r.get::<_, i64>(0).max(0) as u64)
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
        let mut client = open_postgres(config, database)?;
        if looks_like_query(sql) {
            let pg_rows = client
                .query(sql, &postgres_params(&needle))
                .map_err(|e| format!("PostgreSQL 查询失败：{e}"))?;
            let columns: Vec<String> = pg_rows
                .first()
                .map(|r| r.columns().iter().map(|c| c.name().to_owned()).collect())
                .unwrap_or_default();
            let col_count = columns.len();
            let mut rows = Vec::with_capacity(pg_rows.len());
            for row in &pg_rows {
                let mut cells = Vec::with_capacity(col_count);
                for i in 0..col_count - usize::from(last_column_is_snapshot) {
                    cells.push(format_postgres_cell(row, i));
                }
                if last_column_is_snapshot {
                    cells.push(row.try_get::<_, String>(col_count - 1).unwrap_or_default());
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
            let affected = client
                .execute(sql, &[])
                .map_err(|e| format!("PostgreSQL 执行失败：{e}"))?;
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
