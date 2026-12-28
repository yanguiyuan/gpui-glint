use super::{
    mysql::open_mysql_with_flags, postgres::open_postgres, quote_ident, sqlite::open_sqlite,
    table_ident,
};
use crate::model::{ColumnInfo, ConnectionConfig, DbKind, QueryResult};
use mysql::prelude::Queryable;
use serde_json::Value;

pub(crate) struct BrowseEdits {
    kind: DbKind,
    columns: Vec<ColumnInfo>,
    rows: Vec<Vec<Value>>,
    read_only: bool,
}

impl BrowseEdits {
    pub(crate) fn new(kind: DbKind, columns: &[ColumnInfo]) -> Option<Self> {
        let total_keys = columns.iter().filter(|c| c.primary_key).count();
        let columns: Vec<_> = columns
            .iter()
            .filter(|column| editable_type(kind, &column.data_type).is_some())
            .cloned()
            .collect();
        let supported_keys = columns.iter().filter(|c| c.primary_key).count();
        (supported_keys > 0
            && supported_keys == total_keys
            && columns.iter().any(|c| !c.primary_key))
        .then_some(Self {
            kind,
            columns,
            rows: Vec::new(),
            read_only: false,
        })
    }

    // A junction table may consist entirely of keys or have no declared key.
    // Capture its linked values without enabling writes.
    pub(super) fn links_only(
        kind: DbKind,
        columns: &[ColumnInfo],
        fields: &[String],
    ) -> Option<Self> {
        let columns: Vec<_> = columns
            .iter()
            .filter(|c| fields.contains(&c.name) && editable_type(kind, &c.data_type).is_some())
            .cloned()
            .collect();
        (!columns.is_empty()).then_some(Self {
            kind,
            columns,
            rows: Vec::new(),
            read_only: true,
        })
    }

    pub(crate) fn link_value(&self, row: usize, name: &str) -> Option<&str> {
        let index = self.columns.iter().position(|c| c.name == name)?;
        let value = self.rows.get(row)?.get(index)?.as_str()?;
        if self.kind == DbKind::Sqlite {
            value.split_once(':').map(|(_, v)| v)
        } else {
            Some(value)
        }
    }

    pub(crate) fn projection(&self) -> String {
        let expressions = self
            .columns
            .iter()
            .map(|column| {
                let quoted = quote_ident(self.kind, &column.name);
                let text = snapshot_expr(self.kind, &quoted);
                if self.kind == DbKind::Sqlite {
                    format!(
                        "CASE WHEN typeof({quoted}) = 'blob' THEN json('false') ELSE {text} END"
                    )
                } else {
                    text
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        match self.kind {
            DbKind::Sqlite => format!("json_array({expressions})"),
            DbKind::MySql => format!("JSON_ARRAY({expressions})"),
            DbKind::Postgres => format!("to_json(ARRAY[{expressions}])::text"),
        }
    }

    pub(crate) fn take_snapshots(&mut self, result: &mut QueryResult) {
        result.columns.pop();
        self.rows = result
            .rows
            .iter_mut()
            .map(|row| {
                row.pop()
                    .and_then(|json| serde_json::from_str(&json).ok())
                    .unwrap_or_default()
            })
            .collect();
    }

    pub(crate) fn cell(&self, row_index: usize, name: &str) -> Option<CellUpdate> {
        if self.read_only {
            return None;
        }
        let row = self.rows.get(row_index)?;
        let index = self
            .columns
            .iter()
            .position(|c| !c.primary_key && c.name == name)?;
        let original = match row.get(index)? {
            Value::Null => None,
            Value::String(value) => Some(value.clone()),
            _ => return None,
        };
        let keys = self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| c.primary_key)
            .map(|(index, column)| Some((column.clone(), row.get(index)?.as_str()?.to_owned())))
            .collect::<Option<Vec<_>>>()?;
        Some(CellUpdate {
            column: self.columns[index].clone(),
            original,
            keys,
        })
    }
}

#[derive(Clone)]
pub(crate) struct CellUpdate {
    pub(crate) column: ColumnInfo,
    original: Option<String>,
    keys: Vec<(ColumnInfo, String)>,
}

impl CellUpdate {
    pub(crate) fn original_value(&self, kind: DbKind) -> Option<&str> {
        self.original.as_deref().map(|value| {
            if kind == DbKind::Sqlite {
                value
                    .split_once(':')
                    .expect("SQLite snapshot has a type prefix")
                    .1
            } else {
                value
            }
        })
    }

    pub(crate) fn save(
        &self,
        config: &ConnectionConfig,
        database: Option<&str>,
        table: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        if value == self.original_value(config.kind) {
            return Ok(());
        }
        let kind = config.kind;
        let table_name = table;
        let table = table_ident(kind, table);
        let column = quote_ident(kind, &self.column.name);
        let mut params = vec![value];
        let mut predicates = Vec::new();
        for (key, value) in &self.keys {
            params.push(Some(value.as_str()));
            predicates.push(snapshot_equals(
                kind,
                &quote_ident(kind, &key.name),
                params.len(),
            ));
        }
        params.push(self.original.as_deref());
        predicates.push(snapshot_equals(kind, &column, params.len()));
        let assignment = match kind {
            DbKind::Sqlite | DbKind::MySql => "?".to_owned(),
            DbKind::Postgres => {
                let ty = editable_type(kind, &self.column.data_type).expect("editable column type");
                format!("CAST($1::text AS {ty})")
            }
        };
        let conditions = predicates.join(" AND ");
        let sql = format!("UPDATE {table} SET {column} = {assignment} WHERE {conditions}");
        let db_error = |error: &dyn std::fmt::Display| format!("保存单元格失败：{error}");

        match kind {
            DbKind::Sqlite => {
                let mut conn = open_sqlite(config)?;
                conn.pragma_update(None, "foreign_keys", true)
                    .map_err(|e| db_error(&e))?;
                let tx = conn.transaction().map_err(|e| db_error(&e))?;
                let affected = tx
                    .execute(&sql, rusqlite::params_from_iter(params))
                    .map_err(|e| db_error(&e))?;
                check_affected(affected as u64)?;
                tx.commit().map_err(|e| db_error(&e))
            }
            DbKind::MySql => {
                let mut conn = open_mysql_with_flags(
                    config,
                    database,
                    mysql::consts::CapabilityFlags::CLIENT_FOUND_ROWS,
                )?;
                conn.query_drop("SET SESSION sql_mode = CONCAT_WS(',', NULLIF(@@sql_mode, ''), 'STRICT_ALL_TABLES')")
                    .map_err(|e| db_error(&e))?;
                let mut tx = conn
                    .start_transaction(mysql::TxOpts::default())
                    .map_err(|e| db_error(&e))?;
                // Open the table inside the transaction before checking its engine so DDL
                // cannot replace it between the engine check and UPDATE.
                tx.query_drop(format!("SELECT 1 FROM {table} LIMIT 0"))
                    .map_err(|e| db_error(&e))?;
                let engine: Option<String> = tx.exec_first(
                    "SELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND CAST(TABLE_NAME AS BINARY) = CAST(? AS BINARY)",
                    (table_name,),
                ).map_err(|e| db_error(&e))?;
                if engine.as_deref() != Some("InnoDB") {
                    return Err("当前仅支持编辑 MySQL InnoDB 表".into());
                }
                tx.exec_drop(
                    sql,
                    mysql::Params::Positional(params.into_iter().map(mysql::Value::from).collect()),
                )
                .map_err(|e| db_error(&e))?;
                check_affected(tx.affected_rows())?;
                tx.commit().map_err(|e| db_error(&e))
            }
            DbKind::Postgres => {
                let mut client = open_postgres(config, database)?;
                let mut tx = client.transaction().map_err(|e| db_error(&e))?;
                let params: Vec<&(dyn postgres::types::ToSql + Sync)> = params
                    .iter()
                    .map(|value| value as &(dyn postgres::types::ToSql + Sync))
                    .collect();
                check_affected(tx.execute(&sql, &params).map_err(|e| {
                    e.as_db_error()
                        .map(|error| format!("保存单元格失败：{}", error.message()))
                        .unwrap_or_else(|| db_error(&e))
                })?)?;
                tx.commit().map_err(|e| db_error(&e))
            }
        }
    }
}

fn check_affected(count: u64) -> Result<(), String> {
    match count {
        1 => Ok(()),
        0 => Err("记录已被修改或删除，请刷新表格后重试".into()),
        _ => Err("主键匹配了多条记录，已取消保存".into()),
    }
}

fn snapshot_expr(kind: DbKind, column: &str) -> String {
    match kind {
        DbKind::Sqlite => format!(
            "typeof({column}) || ':' || CASE WHEN typeof({column}) = 'real' THEN printf('%!.26g', {column}) ELSE CAST({column} AS TEXT) END"
        ),
        DbKind::MySql => format!("CAST({column} AS CHAR CHARACTER SET utf8mb4)"),
        DbKind::Postgres => format!("{column}::text"),
    }
}

fn snapshot_equals(kind: DbKind, column: &str, parameter: usize) -> String {
    let snapshot = snapshot_expr(kind, column);
    match kind {
        DbKind::Sqlite => {
            format!("(typeof({column}) <> 'blob' AND ({snapshot}) COLLATE BINARY IS ?)")
        }
        DbKind::MySql => format!("CAST({snapshot} AS BINARY) <=> CAST(? AS BINARY)"),
        DbKind::Postgres => {
            format!("({snapshot}) COLLATE \"C\" IS NOT DISTINCT FROM ${parameter}::text")
        }
    }
}

// PostgreSQL types are fixed SQL fragments. Other backends let the column
// apply its native conversion rules to the bound text.
fn editable_type(kind: DbKind, ty: &str) -> Option<&'static str> {
    match kind {
        DbKind::Sqlite => (!ty.eq_ignore_ascii_case("BLOB")).then_some(""),
        DbKind::MySql => {
            let base = ty.split(['(', ' ']).next()?;
            match base {
                "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext"
                | "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "decimal" | "date"
                | "datetime" | "timestamp" | "time" | "year" | "enum" | "set" | "json" => Some(""),
                _ => None,
            }
        }
        DbKind::Postgres => Some(match ty {
            "text" | "character varying" | "character" => "text",
            "smallint" => "smallint",
            "integer" => "integer",
            "bigint" => "bigint",
            "numeric" => "numeric",
            "boolean" => "boolean",
            "real" => "real",
            "double precision" => "double precision",
            "uuid" => "uuid",
            "date" => "date",
            "timestamp without time zone" => "timestamp",
            "timestamp with time zone" => "timestamptz",
            "time without time zone" => "time",
            "time with time zone" => "timetz",
            "json" => "json",
            "jsonb" => "jsonb",
            _ => return None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{RowFilter, describe_table, execute_query, fetch_browse_rows};

    fn edits(config: &ConnectionConfig) -> BrowseEdits {
        let columns = describe_table(config, None, "cell_edits").unwrap();
        fetch_browse_rows(
            config,
            None,
            "cell_edits",
            (1, 50),
            Some(&[]),
            &columns,
            &RowFilter::default(),
        )
        .unwrap()
        .1
        .unwrap()
    }

    #[test]
    fn sqlite_cell_edit_preserves_full_values_and_rejects_stale_changes() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let config = ConnectionConfig::sqlite("test", file.path().to_str().unwrap());
        let conn = open_sqlite(&config).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE cell_edits (part INTEGER, "key" TEXT, "link""value" TEXT, PRIMARY KEY (part, "key"))"#,
        ).unwrap();
        let original = format!("{}\nend", "字".repeat(70_000));
        for (key, value) in [("same'part", Some(original.as_str())), ("other", None)] {
            conn.execute("INSERT INTO cell_edits VALUES (1, ?, ?)", (key, value))
                .unwrap();
        }

        let page = edits(&config);
        let cells: Vec<_> = (0..2)
            .map(|i| page.cell(i, "link\"value").unwrap())
            .collect();
        let long = cells.iter().find(|cell| cell.original.is_some()).unwrap();
        let null = cells.iter().find(|cell| cell.original.is_none()).unwrap();
        assert_eq!(long.original_value(config.kind), Some(original.as_str()));
        let new_value = "http://minio-local:9000/new'path\nsecond line";
        long.save(&config, None, "cell_edits", Some(new_value))
            .unwrap();
        assert!(
            long.save(&config, None, "cell_edits", Some("stale"))
                .is_err()
        );
        null.save(&config, None, "cell_edits", Some("NULL"))
            .unwrap();

        let page = edits(&config);
        let literal = (0..2)
            .find_map(|i| {
                let cell = page.cell(i, "link\"value")?;
                (cell.original_value(config.kind) == Some("NULL")).then_some(cell)
            })
            .unwrap();
        literal.save(&config, None, "cell_edits", None).unwrap();
        let rows: Vec<Option<String>> = conn
            .prepare(r#"SELECT "link""value" FROM cell_edits ORDER BY "key" DESC"#)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, [Some(new_value.into()), None]);
    }

    #[test]
    fn edits_require_every_primary_key_column() {
        let key = |name: &str, ty: &str| ColumnInfo {
            name: name.into(),
            data_type: ty.into(),
            nullable: false,
            primary_key: true,
            default_value: String::new(),
        };
        let mut value = key("url", "text");
        value.primary_key = false;
        assert!(BrowseEdits::new(DbKind::Postgres, &[value.clone()]).is_none());
        assert!(
            BrowseEdits::new(
                DbKind::Postgres,
                &[key("id", "integer"), key("part", "bytea"), value]
            )
            .is_none()
        );
    }

    #[test]
    fn sqlite_search_filters_before_paging_and_keeps_edit_identity() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let config = ConnectionConfig::sqlite("test", file.path().to_str().unwrap());
        let conn = open_sqlite(&config).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE items(id INTEGER PRIMARY KEY, "a""b" TEXT, note TEXT);
            INSERT INTO items VALUES (1, NULL, 'other'), (2, 'A%_''中',NULL), (3,'other','a%_''中');
            CREATE VIEW listed AS SELECT * FROM items;"#,
        )
        .unwrap();
        let columns = describe_table(&config, None, "items").unwrap();
        let search = |table, page, keyword: &str, column: Option<&str>| {
            fetch_browse_rows(
                &config,
                None,
                table,
                (page, 1),
                (table == "items").then_some(&[][..]),
                &columns,
                &RowFilter {
                    exact: false,
                    keyword: keyword.into(),
                    column: column.map(str::to_owned),
                },
            )
            .unwrap()
        };
        let (rows, edits) = search("items", 2, "a%_'中", None);
        assert_eq!(rows.total_rows, Some(2));
        assert_eq!(rows.rows[0][0], "3");
        edits
            .unwrap()
            .cell(0, "note")
            .unwrap()
            .save(&config, None, "items", Some("edited"))
            .unwrap();
        assert_eq!(
            execute_query(&config, None, "SELECT note FROM items WHERE id=3")
                .unwrap()
                .rows[0][0],
            "edited"
        );
        assert_eq!(search("items", 1, "%_", Some("a\"b")).0.total_rows, Some(1));
        assert_eq!(
            search("items", 1, "' OR 1=1 --", None).0.total_rows,
            Some(0)
        );
        let (rows, edits) = search("listed", 1, "2", Some("id"));
        assert_eq!(rows.total_rows, Some(1));
        assert!(edits.is_none());
    }

    #[test]
    #[ignore = "requires a disposable PostgreSQL or MySQL database"]
    fn server_cell_edit_round_trip() {
        let config = ConnectionConfig {
            port: std::env::var("GLINT_DB_TEST_PORT")
                .unwrap()
                .parse()
                .unwrap(),
            username: std::env::var("GLINT_DB_TEST_USER").unwrap(),
            password: std::env::var("GLINT_DB_TEST_PASSWORD").unwrap_or_default(),
            database: std::env::var("GLINT_DB_TEST_DATABASE").unwrap_or_else(|_| "postgres".into()),
            ..ConnectionConfig::new_default(
                if std::env::var("GLINT_DB_TEST_MYSQL").is_ok() {
                    DbKind::MySql
                } else {
                    DbKind::Postgres
                },
                "cell edit test",
            )
        };
        let query = |sql| execute_query(&config, None, sql).unwrap();
        query(
            "CREATE TABLE cell_edits (id BIGINT PRIMARY KEY, url VARCHAR(80), number INTEGER NOT NULL)",
        );
        query("INSERT INTO cell_edits VALUES (1, 'old', 5), (2, NULL, 7)");
        let columns = describe_table(&config, None, "cell_edits").unwrap();
        let (rows, page) = fetch_browse_rows(
            &config,
            None,
            "cell_edits",
            (1, 50),
            Some(&[]),
            &columns,
            &RowFilter {
                exact: false,
                keyword: "OLD".into(),
                column: None,
            },
        )
        .unwrap();
        assert_eq!(rows.total_rows, Some(1));
        assert_eq!(rows.rows.len(), 1);
        let page = page.unwrap();
        let key = page.link_value(0, "id").unwrap();
        let (exact, _) = fetch_browse_rows(
            &config,
            None,
            "cell_edits",
            (1, 50),
            Some(&[]),
            &columns,
            &RowFilter {
                exact: true,
                keyword: key.into(),
                column: Some("id".into()),
            },
        )
        .unwrap();
        assert_eq!(exact.total_rows, Some(1));
        assert_eq!(exact.rows, rows.rows);
        let cell = page.cell(0, "url").unwrap();
        assert_eq!(cell.original_value(config.kind), Some("old"));
        cell.save(
            &config,
            None,
            "cell_edits",
            Some("minio-local:9000/path'测试"),
        )
        .unwrap();
        assert!(
            cell.save(&config, None, "cell_edits", Some("stale"))
                .is_err()
        );

        let page = edits(&config);
        let number = (0..2)
            .map(|i| page.cell(i, "number").unwrap())
            .find(|cell| cell.original_value(config.kind) == Some("5"))
            .unwrap();
        assert!(
            number
                .save(&config, None, "cell_edits", Some("invalid"))
                .is_err()
        );
        number.save(&config, None, "cell_edits", Some("9")).unwrap();
        let rows = query("SELECT url, number FROM cell_edits ORDER BY id").rows;
        assert_eq!(rows, [["minio-local:9000/path'测试", "9"], ["NULL", "7"]]);
        query("DROP TABLE cell_edits");
    }
}
