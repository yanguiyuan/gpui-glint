use crate::model::DbKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedDsn {
    pub kind: DbKind,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
    pub file_path: String,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn split_host_port(authority: &str, default_port: u16) -> Result<(String, u16), String> {
    let trimmed = authority.trim();
    if trimmed.is_empty() {
        return Ok(("127.0.0.1".to_owned(), default_port));
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((host, after)) = rest.split_once(']') else {
            return Err("IPv6 主机地址缺少右括号 `]`".to_owned());
        };
        let port = if let Some(p) = after.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| format!("无效端口号：`{p}`"))?
        } else {
            default_port
        };
        return Ok((host.to_owned(), port));
    }
    if let Some((host, p)) = trimmed.rsplit_once(':')
        && !host.contains(':')
    {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("无效端口号：`{p}`"))?;
        return Ok((host.to_owned(), port));
    }
    Ok((trimmed.to_owned(), default_port))
}

/// Parses common database DSN / connection strings into structured connection fields:
/// - URI: `mysql://user:pass@host:3306/db`, `postgres://...`, `postgresql://...`, `mariadb://...`
/// - JDBC URI: `jdbc:mysql://...`, `jdbc:postgresql://...`
/// - Go MySQL DSN: `user:pass@tcp(host:3306)/dbname?charset=utf8mb4`
/// - PostgreSQL key-value DSN: `host=127.0.0.1 port=5432 user=postgres password=xxx dbname=app`
/// - SQLite: `sqlite:///path/to.db`, `file:/path/to.db`, or `*.sqlite` / `*.sqlite3` / `*.db`
pub fn parse_dsn(raw: &str) -> Result<ParsedDsn, String> {
    let mut s = raw.trim();
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        s = s[1..s.len() - 1].trim();
    }
    if s.is_empty() {
        return Err("请先粘贴 DSN 连接串或数据库文件路径".to_owned());
    }
    if let Some(stripped) = s.strip_prefix("jdbc:") {
        s = stripped.trim();
    }

    // SQLite URI or bare file path.
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("sqlite://") || lower.starts_with("sqlite3://") {
        let rest = s.split_once("://").map(|(_, r)| r).unwrap_or("");
        let path = rest.split_once('?').map(|(p, _)| p).unwrap_or(rest);
        let cleaned = percent_decode(path);
        return Ok(ParsedDsn {
            kind: DbKind::Sqlite,
            host: String::new(),
            port: 0,
            database: String::new(),
            username: String::new(),
            password: String::new(),
            file_path: cleaned,
        });
    }
    if lower.starts_with("file:") && !lower.starts_with("file://") {
        let rest = &s[5..];
        let path = rest.split_once('?').map(|(p, _)| p).unwrap_or(rest);
        return Ok(ParsedDsn {
            kind: DbKind::Sqlite,
            host: String::new(),
            port: 0,
            database: String::new(),
            username: String::new(),
            password: String::new(),
            file_path: percent_decode(path),
        });
    }

    // Standard URI: mysql://, mariadb://, postgres://, postgresql://
    if let Some((scheme, rest)) = s.split_once("://") {
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "mysql" | "mariadb" => DbKind::MySql,
            "postgres" | "postgresql" => DbKind::Postgres,
            other => {
                return Err(format!(
                    "暂不支持的协议 `{other}://`，支持 mysql / postgres / sqlite"
                ));
            }
        };
        let without_query = rest
            .split_once('#')
            .map(|(l, _)| l)
            .unwrap_or(rest)
            .split_once('?')
            .map(|(l, _)| l)
            .unwrap_or(rest);
        let (authority, path) = match without_query.split_once('/') {
            Some((a, p)) => (a, p),
            None => (without_query, ""),
        };
        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        let (username, password) = match userinfo {
            Some(u) => match u.split_once(':') {
                Some((user, pass)) => (percent_decode(user), percent_decode(pass)),
                None => (percent_decode(u), String::new()),
            },
            None => (String::new(), String::new()),
        };
        let (host, port) = split_host_port(hostport, kind.default_port())?;
        return Ok(ParsedDsn {
            kind,
            host,
            port,
            database: percent_decode(path.trim_matches('/')),
            username,
            password,
            file_path: String::new(),
        });
    }

    // Go MySQL driver DSN: [user[:pass]@]tcp(host[:port])/dbname[?params]
    if let Some(tcp_idx) = lower.find("tcp(") {
        let prefix = s[..tcp_idx].trim_end_matches('@');
        let after_tcp = &s[tcp_idx + 4..];
        let Some((addr, rest)) = after_tcp.split_once(')') else {
            return Err("Go MySQL DSN 的 tcp(...) 缺少右括号".to_owned());
        };
        let (username, password) = if prefix.is_empty() {
            (String::new(), String::new())
        } else if let Some((u, p)) = prefix.split_once(':') {
            (u.to_owned(), p.to_owned())
        } else {
            (prefix.to_owned(), String::new())
        };
        let (host, port) = split_host_port(addr, DbKind::MySql.default_port())?;
        let db_part = rest.strip_prefix('/').unwrap_or(rest);
        let database = db_part
            .split_once('?')
            .map(|(d, _)| d)
            .unwrap_or(db_part)
            .trim()
            .to_owned();
        return Ok(ParsedDsn {
            kind: DbKind::MySql,
            host,
            port,
            database,
            username,
            password,
            file_path: String::new(),
        });
    }

    // PostgreSQL key=value DSN: host=127.0.0.1 port=5432 user=postgres password=secret dbname=app
    if lower.contains("host=") {
        let mut host = String::new();
        let mut port = DbKind::Postgres.default_port();
        let mut database = String::new();
        let mut username = String::new();
        let mut password = String::new();
        for token in s.split_whitespace() {
            let Some((k, v)) = token.split_once('=') else {
                continue;
            };
            let val = v.trim().trim_matches('\'').trim_matches('"');
            match k.to_ascii_lowercase().as_str() {
                "host" => host = val.to_owned(),
                "port" => {
                    port = val
                        .parse::<u16>()
                        .map_err(|_| format!("无效端口号：`{val}`"))?;
                }
                "user" | "username" => username = val.to_owned(),
                "password" => password = val.to_owned(),
                "dbname" | "database" => database = val.to_owned(),
                _ => {}
            }
        }
        return Ok(ParsedDsn {
            kind: DbKind::Postgres,
            host,
            port,
            database,
            username,
            password,
            file_path: String::new(),
        });
    }

    // Bare SQLite file path.
    if lower.ends_with(".sqlite") || lower.ends_with(".sqlite3") || lower.ends_with(".db") {
        return Ok(ParsedDsn {
            kind: DbKind::Sqlite,
            host: String::new(),
            port: 0,
            database: String::new(),
            username: String::new(),
            password: String::new(),
            file_path: s.to_owned(),
        });
    }

    Err("无法识别 DSN 格式。支持：mysql://...、postgres://...、user:pass@tcp(host:3306)/db、host=... port=... 或 sqlite 文件路径".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mysql_and_postgres_uris_and_jdbc() {
        let mysql =
            parse_dsn("mysql://admin:p%40ss@db.local:3307/orders?ssl-mode=REQUIRED").unwrap();
        assert_eq!(mysql.kind, DbKind::MySql);
        assert_eq!(mysql.host, "db.local");
        assert_eq!(mysql.port, 3307);
        assert_eq!(mysql.username, "admin");
        assert_eq!(mysql.password, "p@ss");
        assert_eq!(mysql.database, "orders");

        let jdbc = parse_dsn("jdbc:postgresql://pg:secret@10.0.0.5/analytics").unwrap();
        assert_eq!(jdbc.kind, DbKind::Postgres);
        assert_eq!(jdbc.host, "10.0.0.5");
        assert_eq!(jdbc.port, 5432);
        assert_eq!(jdbc.username, "pg");
        assert_eq!(jdbc.password, "secret");
        assert_eq!(jdbc.database, "analytics");
    }

    #[test]
    fn parses_go_mysql_and_postgres_kv_and_sqlite() {
        let go = parse_dsn("root:123456@tcp(127.0.0.1:3308)/myapp?charset=utf8mb4").unwrap();
        assert_eq!(go.kind, DbKind::MySql);
        assert_eq!(go.host, "127.0.0.1");
        assert_eq!(go.port, 3308);
        assert_eq!(go.username, "root");
        assert_eq!(go.password, "123456");
        assert_eq!(go.database, "myapp");

        let kv = parse_dsn("host='10.1.2.3' port=5433 user=app password='pw' dbname=core").unwrap();
        assert_eq!(kv.kind, DbKind::Postgres);
        assert_eq!(kv.host, "10.1.2.3");
        assert_eq!(kv.port, 5433);
        assert_eq!(kv.username, "app");
        assert_eq!(kv.password, "pw");
        assert_eq!(kv.database, "core");

        let sqlite = parse_dsn("sqlite:///tmp/demo.sqlite3").unwrap();
        assert_eq!(sqlite.kind, DbKind::Sqlite);
        assert_eq!(sqlite.file_path, "/tmp/demo.sqlite3");

        let bare = parse_dsn("/Users/demo/data.db").unwrap();
        assert_eq!(bare.kind, DbKind::Sqlite);
        assert_eq!(bare.file_path, "/Users/demo/data.db");

        assert!(parse_dsn("not-a-valid-dsn").is_err());
    }

    #[test]
    fn parses_sqlite_file_uri_and_quoted_paths() {
        let uri = parse_dsn("\"file:/tmp/my%20app.db?mode=ro\"").unwrap();
        assert_eq!(uri.kind, DbKind::Sqlite);
        assert_eq!(uri.file_path, "/tmp/my app.db");
    }
}
