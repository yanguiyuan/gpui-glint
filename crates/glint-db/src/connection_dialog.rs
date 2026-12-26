use crate::model::{ConnectionConfig, DbKind};
use gpui::{AppContext, Context, Entity, MouseButton, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Icon, IconButton, SegmentOption, SegmentedControl, TextEntry,
};
use gpui_glint::theme::ThemePreset;
use uuid::Uuid;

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
                return Err(format!("暂不支持的协议 `{other}://`，支持 mysql / postgres / sqlite"));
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

pub struct ConnectionForm {
    pub editing_id: Option<Uuid>,
    pub kind: DbKind,
    pub dsn: Entity<TextEntry>,
    pub name: Entity<TextEntry>,
    pub file_path: Entity<TextEntry>,
    pub host: Entity<TextEntry>,
    pub port: Entity<TextEntry>,
    pub database: Entity<TextEntry>,
    pub username: Entity<TextEntry>,
    pub password: Entity<TextEntry>,
    pub testing: bool,
    pub test_status: Option<Result<String, String>>,
    pub parse_hint: Option<String>,
    pub error: Option<String>,
}

impl ConnectionForm {
    pub fn from_config(
        config: &ConnectionConfig,
        editing_id: Option<Uuid>,
        theme: ThemePreset,
        cx: &mut gpui::App,
    ) -> Self {
        let dsn = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                "粘贴 DSN 自动解析：mysql:// / postgres:// / tcp(...)",
                "",
            );
            e.set_theme(theme, cx);
            e
        });
        let name = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "例如：本地测试库", &config.name);
            e.set_theme(theme, cx);
            e
        });
        let file_path = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "/path/to/database.sqlite", &config.file_path);
            e.set_theme(theme, cx);
            e
        });
        let host = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "127.0.0.1", &config.host);
            e.set_theme(theme, cx);
            e
        });
        let port = cx.new(|cx| {
            let port_val = if config.port > 0 {
                config.port.to_string()
            } else {
                String::new()
            };
            let mut e = TextEntry::new(cx, "3306", &port_val);
            e.set_theme(theme, cx);
            e
        });
        let database = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "数据库名（可选）", &config.database);
            e.set_theme(theme, cx);
            e
        });
        let username = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "用户名", &config.username);
            e.set_theme(theme, cx);
            e
        });
        let password = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "密码（可选）", &config.password).masked(true);
            e.set_theme(theme, cx);
            e
        });
        Self {
            editing_id,
            kind: config.kind,
            dsn,
            name,
            file_path,
            host,
            port,
            database,
            username,
            password,
            testing: false,
            test_status: None,
            parse_hint: None,
            error: None,
        }
    }

    pub fn apply_dsn(&mut self, cx: &mut gpui::App) -> Result<String, String> {
        let raw = self.dsn.read(cx).value().to_owned();
        let parsed = parse_dsn(&raw)?;
        self.kind = parsed.kind;
        self.error = None;
        self.test_status = None;

        if parsed.kind.is_file_based() {
            let fp = parsed.file_path.clone();
            self.file_path.update(cx, |e, cx| e.set_value(&fp, cx));
        } else {
            self.host
                .update(cx, |e, cx| e.set_value(&parsed.host, cx));
            self.port
                .update(cx, |e, cx| e.set_value(parsed.port.to_string(), cx));
            self.database
                .update(cx, |e, cx| e.set_value(&parsed.database, cx));
            self.username
                .update(cx, |e, cx| e.set_value(&parsed.username, cx));
            self.password
                .update(cx, |e, cx| e.set_value(&parsed.password, cx));
        }

        let current_name = self.name.read(cx).value().trim().to_owned();
        let is_default_name = current_name.is_empty()
            || DbKind::ALL
                .iter()
                .any(|k| current_name.starts_with(&format!("{} 连接 ", k.label())));
        if is_default_name {
            let auto_name = if parsed.kind.is_file_based() {
                std::path::Path::new(&parsed.file_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| format!("SQLite · {n}"))
                    .unwrap_or_else(|| "SQLite 连接".to_owned())
            } else if parsed.database.is_empty() {
                format!("{} · {}", parsed.kind.short_badge(), parsed.host)
            } else {
                format!(
                    "{} · {}/{}",
                    parsed.kind.short_badge(),
                    parsed.host,
                    parsed.database
                )
            };
            self.name.update(cx, |e, cx| e.set_value(&auto_name, cx));
        }

        let msg = format!("已解析 {} 连接参数", parsed.kind.label());
        self.parse_hint = Some(msg.clone());
        Ok(msg)
    }

    pub fn set_kind(&mut self, kind: DbKind, cx: &mut gpui::App) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        self.test_status = None;
        self.parse_hint = None;
        self.error = None;
        let cur_name = self.name.read(cx).value().trim().to_owned();
        for old_kind in DbKind::ALL {
            let prefix = format!("{} 连接 ", old_kind.label());
            if let Some(suffix) = cur_name.strip_prefix(&prefix) {
                let next_name = format!("{} 连接 {suffix}", kind.label());
                self.name.update(cx, |e, cx| e.set_value(&next_name, cx));
                break;
            }
        }
        if !kind.is_file_based() {
            let cur_port = self.port.read(cx).value().trim().to_owned();
            if cur_port.is_empty() || cur_port == "3306" || cur_port == "5432" {
                self.port
                    .update(cx, |e, cx| e.set_value(kind.default_port().to_string(), cx));
            }
            if self.host.read(cx).value().trim().is_empty() {
                self.host.update(cx, |e, cx| e.set_value("127.0.0.1", cx));
            }
            let cur_user = self.username.read(cx).value().trim().to_owned();
            if cur_user.is_empty() || cur_user == "root" || cur_user == "postgres" {
                let default_user = match kind {
                    DbKind::MySql => "root",
                    DbKind::Postgres => "postgres",
                    DbKind::Sqlite => "",
                };
                self.username
                    .update(cx, |e, cx| e.set_value(default_user, cx));
            }
            let cur_db = self.database.read(cx).value().trim().to_owned();
            if kind == DbKind::Postgres && cur_db.is_empty() {
                self.database
                    .update(cx, |e, cx| e.set_value("postgres", cx));
            } else if kind == DbKind::MySql && cur_db == "postgres" {
                self.database.update(cx, |e, cx| e.set_value("", cx));
            }
        }
    }

    pub fn to_config(&self, cx: &gpui::App) -> Result<ConnectionConfig, String> {
        let port_str = self.port.read(cx).value().trim().to_owned();
        let port = if self.kind.is_file_based() {
            0
        } else if port_str.is_empty() {
            self.kind.default_port()
        } else {
            port_str
                .parse::<u16>()
                .map_err(|_| "端口必须是 1-65535 的数字".to_owned())?
        };
        let cfg = ConnectionConfig {
            id: self.editing_id.unwrap_or_else(Uuid::new_v4),
            name: self.name.read(cx).value().trim().to_owned(),
            kind: self.kind,
            file_path: self.file_path.read(cx).value().trim().to_owned(),
            host: self.host.read(cx).value().trim().to_owned(),
            port,
            database: self.database.read(cx).value().trim().to_owned(),
            username: self.username.read(cx).value().trim().to_owned(),
            password: self.password.read(cx).value().to_owned(),
        };
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn set_theme(&self, theme: ThemePreset, cx: &mut gpui::App) {
        for entry in [
            &self.dsn,
            &self.name,
            &self.file_path,
            &self.host,
            &self.port,
            &self.database,
            &self.username,
            &self.password,
        ] {
            entry.update(cx, |e, cx| e.set_theme(theme, cx));
        }
    }
}

fn field_row(
    label: &'static str,
    input: gpui::AnyElement,
    p: gpui_glint::theme::ThemePalette,
) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(p.text_muted))
                .child(label),
        )
        .child(
            div()
                .w_full()
                .h(px(32.))
                .px_2p5()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.workspace))
                .flex()
                .items_center()
                .child(div().w_full().min_w_0().child(input)),
        )
}

/// Renders the connection editor as a non-modal right-side drawer so users can
/// freely switch pages or open split panes without losing unsaved form drafts.
pub fn render_connection_drawer<V: 'static>(
    form: &ConnectionForm,
    theme: ThemePreset,
    on_kind: impl Fn(DbKind, &mut Window, &mut gpui::App) + 'static,
    on_parse_dsn: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_test: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_cancel: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    _cx: &mut Context<V>,
) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette();
    let title = if form.editing_id.is_some() {
        "编辑数据库连接"
    } else {
        "新建数据库连接"
    };
    let kind_index = DbKind::ALL
        .iter()
        .position(|k| *k == form.kind)
        .unwrap_or(0);

    let close_cb = on_cancel.clone();
    let header = div()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(rgb(p.border))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .child("切页或分屏时草稿会自动保留"),
                ),
        )
        .child(
            IconButton::new(Icon::Close, "关闭连接抽屉")
                .plain()
                .theme(theme)
                .render()
                .debug_selector(|| "db-drawer-close".into())
                .on_click(move |_, window, cx| close_cb(window, cx)),
        );

    let dsn_block = div()
        .w_full()
        .p_2p5()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface_subtle))
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(p.text_muted))
                .child("快速粘贴 DSN / 连接串"),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(30.))
                        .px_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.workspace))
                        .flex()
                        .items_center()
                        .child(div().w_full().min_w_0().child(form.dsn.clone())),
                )
                .child(
                    Button::new("解析填入")
                        .kind(ButtonKind::Tinted)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "db-dsn-parse".into())
                        .on_click(on_parse_dsn),
                ),
        )
        .when_some(form.parse_hint.as_ref(), |el, hint| {
            el.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(theme.tokens().success))
                    .child(hint.clone()),
            )
        });

    let mut fields = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .child(dsn_block)
        .child(
            SegmentedControl::new([
                SegmentOption::new("SQLite").debug_selector("db-kind-sqlite"),
                SegmentOption::new("MySQL").debug_selector("db-kind-mysql"),
                SegmentOption::new("PostgreSQL").debug_selector("db-kind-postgres"),
            ])
            .id("db-kind-segment")
            .selected(kind_index)
            .theme(theme)
            .on_change(move |idx, window, cx| {
                let kind = DbKind::ALL.get(idx).copied().unwrap_or(DbKind::Sqlite);
                on_kind(kind, window, cx);
            }),
        )
        .child(field_row(
            "连接名称",
            form.name.clone().into_any_element(),
            p,
        ));

    if form.kind.is_file_based() {
        fields = fields.child(field_row(
            "SQLite 文件路径",
            form.file_path.clone().into_any_element(),
            p,
        ));
    } else {
        fields = fields
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(field_row(
                        "主机",
                        form.host.clone().into_any_element(),
                        p,
                    )))
                    .child(div().w(px(108.)).flex_shrink_0().child(field_row(
                        "端口",
                        form.port.clone().into_any_element(),
                        p,
                    ))),
            )
            .child(field_row(
                "默认数据库",
                form.database.clone().into_any_element(),
                p,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(field_row(
                        "用户名",
                        form.username.clone().into_any_element(),
                        p,
                    )))
                    .child(div().flex_1().min_w_0().child(field_row(
                        "密码",
                        form.password.clone().into_any_element(),
                        p,
                    ))),
            );
    }

    if let Some(err) = &form.error {
        fields = fields.child(
            div()
                .px_2p5()
                .py_1p5()
                .rounded(px(6.))
                .bg(rgb(p.surface_subtle))
                .text_size(px(11.))
                .text_color(rgb(0xd9342b))
                .child(err.clone()),
        );
    } else if let Some(status) = &form.test_status {
        let (color, msg) = match status {
            Ok(msg) => (0x34a853, msg.clone()),
            Err(msg) => (0xd9342b, msg.clone()),
        };
        fields = fields.child(
            div()
                .px_2p5()
                .py_1p5()
                .rounded(px(6.))
                .bg(rgb(p.surface_subtle))
                .text_size(px(11.))
                .text_color(rgb(color))
                .child(msg),
        );
    }

    let cancel_btn_cb = on_cancel;
    let footer = div()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.panel))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            Button::new(if form.testing {
                "测试中…"
            } else {
                "测试连接"
            })
            .kind(ButtonKind::Glass)
            .size(ButtonSize::Small)
            .theme(theme)
            .render()
            .debug_selector(|| "db-dialog-test".into())
            .when(!form.testing, |b| b.on_click(on_test)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Gray)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(move |_, window, cx| cancel_btn_cb(window, cx)),
                )
                .child(
                    Button::new("保存")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "db-dialog-save".into())
                        .on_click(on_save),
                ),
        );

    div()
        .id("db-connection-drawer")
        .debug_selector(|| "db-connection-drawer".into())
        .absolute()
        .top(px(42.))
        .right_0()
        .bottom_0()
        .w(px(420.))
        .max_w_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(rgb(p.border))
        .shadow_lg()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(header)
        .child(
            div()
                .id("db-connection-drawer-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .child(fields),
        )
        .child(footer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mysql_and_postgres_uris_and_jdbc() {
        let mysql = parse_dsn("mysql://admin:p%40ss@db.local:3307/orders?ssl-mode=REQUIRED").unwrap();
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
}
