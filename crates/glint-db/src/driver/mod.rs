mod cell_edit;
mod mysql;
mod postgres;
mod sqlite;

pub(crate) use cell_edit::{BrowseEdits, CellUpdate};

use crate::model::{ColumnInfo, ConnectionConfig, DbKind, QueryResult, TableInfo};
use std::time::Instant;

const MAX_DISPLAY_BYTES: usize = 65_536;

pub(crate) trait DbDriver: Send + Sync {
    fn test_connection(&self, config: &ConnectionConfig) -> Result<String, String>;
    fn list_databases(&self, config: &ConnectionConfig) -> Result<Vec<String>, String>;
    fn list_tables(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
    ) -> Result<Vec<TableInfo>, String>;
    fn describe_table(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        table: &str,
    ) -> Result<Vec<ColumnInfo>, String>;
    fn count_rows(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        count_sql: &str,
        needle: Option<&str>,
    ) -> Option<u64>;
    fn execute_query_inner(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        sql: &str,
        last_column_is_snapshot: bool,
        needle: Option<&str>,
    ) -> Result<QueryResult, String>;
}

pub(crate) fn driver_for(kind: DbKind) -> &'static dyn DbDriver {
    match kind {
        DbKind::Sqlite => &sqlite::SqliteDriver,
        DbKind::MySql => &mysql::MySqlDriver,
        DbKind::Postgres => &postgres::PostgresDriver,
    }
}

pub(super) fn quote_ident(kind: DbKind, ident: &str) -> String {
    match kind {
        DbKind::Sqlite | DbKind::Postgres => format!("\"{}\"", ident.replace('"', "\"\"")),
        DbKind::MySql => format!("`{}`", ident.replace('`', "``")),
    }
}

pub(super) fn table_ident(kind: DbKind, table: &str) -> String {
    let table = quote_ident(kind, table);
    if kind == DbKind::Postgres {
        format!("public.{table}")
    } else {
        table
    }
}

pub(super) fn truncate_cell(value: String) -> String {
    if value.chars().count() > MAX_DISPLAY_BYTES {
        let mut short: String = value.chars().take(MAX_DISPLAY_BYTES).collect();
        short.push('…');
        short
    } else {
        value
    }
}

pub(super) fn format_bytes_hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "0x".into();
    }
    let preview: String = bytes.iter().take(32).map(|b| format!("{b:02x}")).collect();
    if bytes.len() > 32 {
        format!("0x{preview}… ({} bytes)", bytes.len())
    } else {
        format!("0x{preview}")
    }
}

pub(super) fn looks_like_query(sql: &str) -> bool {
    let trimmed = sql.trim_start();
    let first = trimmed
        .split(|c: char| c.is_whitespace() || c == '(' || c == ';')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        first.as_str(),
        "SELECT"
            | "WITH"
            | "PRAGMA"
            | "SHOW"
            | "DESCRIBE"
            | "DESC"
            | "EXPLAIN"
            | "VALUES"
            | "TABLE"
    )
}

pub fn test_connection(config: &ConnectionConfig) -> Result<String, String> {
    config.validate()?;
    driver_for(config.kind).test_connection(config)
}

pub fn list_databases(config: &ConnectionConfig) -> Result<Vec<String>, String> {
    driver_for(config.kind).list_databases(config)
}

pub fn list_tables(
    config: &ConnectionConfig,
    database: Option<&str>,
) -> Result<Vec<TableInfo>, String> {
    driver_for(config.kind).list_tables(config, database)
}

pub fn describe_table(
    config: &ConnectionConfig,
    database: Option<&str>,
    table: &str,
) -> Result<Vec<ColumnInfo>, String> {
    driver_for(config.kind).describe_table(config, database, table)
}

pub fn fetch_table_rows(
    config: &ConnectionConfig,
    database: Option<&str>,
    table: &str,
    page: usize,
    page_size: usize,
) -> Result<QueryResult, String> {
    fetch_rows(
        config,
        database,
        &table_ident(config.kind, table),
        page,
        page_size,
        None,
        &RowFilter::default(),
    )
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct RowFilter {
    pub exact: bool,
    pub keyword: String,
    pub column: Option<String>,
}

impl RowFilter {
    fn predicate(&self, kind: DbKind, columns: &[ColumnInfo]) -> Result<String, String> {
        if self.exact {
            let column = columns
                .iter()
                .find(|c| Some(&c.name) == self.column.as_ref())
                .ok_or("关联字段不存在，请检查关联配置")?;
            let col = quote_ident(kind, &column.name);
            // Keep indexed primary keys on the uncast side of the comparison.
            let condition = match kind {
                DbKind::Sqlite => format!("{col} = ?1"),
                DbKind::MySql => match column.data_type.split(['(', ' ']).next() {
                    Some("tinyint" | "smallint" | "mediumint" | "int" | "bigint") => format!(
                        "{col} = CAST(:needle AS DECIMAL(65,0)) AND CAST({col} AS CHAR) = :needle"
                    ),
                    _ => format!("{col} = :needle"),
                },
                DbKind::Postgres => match column.data_type.as_str() {
                    "smallint" | "integer" | "bigint" | "uuid" | "numeric" => {
                        format!("{col} = CAST($1::text AS {})", column.data_type)
                    }
                    _ => format!("{col}::text = $1::text"),
                },
            };
            return Ok(format!(" WHERE {condition}"));
        }
        if self.keyword.is_empty() {
            return Ok(String::new());
        }
        let terms = columns
            .iter()
            .filter(|c| self.column.as_ref().is_none_or(|name| name == &c.name))
            .map(|c| {
                let col = quote_ident(kind, &c.name);
                match kind {
                    DbKind::Sqlite => format!("instr(lower(CAST({col} AS TEXT)), lower(?1)) > 0"),
                    DbKind::Postgres => {
                        format!("strpos(lower(CAST({col} AS text)), lower($1::text)) > 0")
                    }
                    DbKind::MySql => {
                        format!("LOCATE(LOWER(:needle), LOWER(CAST({col} AS CHAR))) > 0")
                    }
                }
            })
            .collect::<Vec<_>>();
        if terms.is_empty() {
            return Err("找不到可搜索的字段，请重置筛选".into());
        }
        Ok(format!(" WHERE {}", terms.join(" OR ")))
    }
}

pub(crate) fn fetch_browse_rows(
    config: &ConnectionConfig,
    database: Option<&str>,
    table: &str,
    (page, page_size): (usize, usize),
    link_fields: Option<&[String]>,
    columns: &[ColumnInfo],
    filter: &RowFilter,
) -> Result<(QueryResult, Option<BrowseEdits>), String> {
    let mut edits = link_fields.and_then(|fields| {
        BrowseEdits::new(config.kind, columns)
            .or_else(|| BrowseEdits::links_only(config.kind, columns, fields))
    });
    let source = format!(
        "{}{}",
        table_ident(config.kind, table),
        filter.predicate(config.kind, columns)?
    );
    let projection = edits.as_ref().map(BrowseEdits::projection);
    match fetch_rows(
        config,
        database,
        &source,
        page,
        page_size,
        projection.as_deref(),
        filter,
    ) {
        Ok(mut result) => {
            if let Some(edits) = &mut edits {
                edits.take_snapshots(&mut result);
            }
            Ok((result, edits))
        }
        // Keep browsing available if the server cannot build edit snapshots.
        Err(_) if edits.is_some() => {
            fetch_rows(config, database, &source, page, page_size, None, filter)
                .map(|result| (result, None))
        }
        Err(error) => Err(error),
    }
}

fn fetch_rows(
    config: &ConnectionConfig,
    database: Option<&str>,
    source: &str,
    page: usize,
    page_size: usize,
    projection: Option<&str>,
    filter: &RowFilter,
) -> Result<QueryResult, String> {
    let page = page.max(1);
    let page_size = page_size.clamp(1, 500);
    let offset = (page - 1) * page_size;
    let needle = (filter.exact || !filter.keyword.is_empty()).then_some(filter.keyword.as_str());
    let started = Instant::now();

    let count_sql = format!("SELECT COUNT(*) FROM {source}");
    let extra = projection.map_or_else(String::new, |sql| format!(", {sql}"));
    let select_sql = format!("SELECT *{extra} FROM {source} LIMIT {page_size} OFFSET {offset}");

    let driver = driver_for(config.kind);
    let total_rows = driver.count_rows(config, database, &count_sql, needle);
    let mut result =
        driver.execute_query_inner(config, database, &select_sql, projection.is_some(), needle)?;
    result.total_rows = total_rows;
    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

pub fn execute_query(
    config: &ConnectionConfig,
    database: Option<&str>,
    sql: &str,
) -> Result<QueryResult, String> {
    driver_for(config.kind).execute_query_inner(config, database, sql, false, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    #[test]
    fn sqlite_driver_lists_tables_describes_columns_paginates_and_queries() {
        let file = NamedTempFile::new().unwrap();
        let path = file.path().to_string_lossy().into_owned();
        let config = ConnectionConfig::sqlite("test-sqlite", &path);

        let status = test_connection(&config).unwrap();
        assert!(status.contains("SQLite"));

        let create = execute_query(
            &config,
            None,
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL)",
        )
        .unwrap();
        assert_eq!(create.affected_rows, Some(0));

        for i in 1..=5 {
            execute_query(
                &config,
                None,
                &format!("INSERT INTO users (id, name, score) VALUES ({i}, 'user-{i}', {i}.5)"),
            )
            .unwrap();
        }

        let tables = list_tables(&config, None).unwrap();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].name, "users");
        assert!(!tables[0].is_view);

        let cols = describe_table(&config, None, "users").unwrap();
        assert_eq!(cols.len(), 3);
        assert!(cols[0].primary_key);
        assert_eq!(cols[1].name, "name");
        assert!(!cols[1].nullable);

        let page1 = fetch_table_rows(&config, None, "users", 1, 2).unwrap();
        assert_eq!(page1.total_rows, Some(5));
        assert_eq!(page1.rows.len(), 2);
        assert_eq!(page1.columns, vec!["id", "name", "score"]);

        let page3 = fetch_table_rows(&config, None, "users", 3, 2).unwrap();
        assert_eq!(page3.rows.len(), 1);
        assert_eq!(page3.rows[0][1], "user-5");
    }
}
