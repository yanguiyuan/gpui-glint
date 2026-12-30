use crate::driver;
use crate::dsn::parse_dsn;
use crate::model::{ConnectionConfig, DbKind};
use gpui::{AppContext, Context, Entity, EventEmitter, SharedString, Subscription, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, FieldRow, SegmentOption, SegmentedControl, SideDrawer,
    TaskSlot, TextEntry, ToastKind,
};
use gpui_glint::theme::{ThemePreset, active_theme};
use uuid::Uuid;

pub enum ConnectionDialogEvent {
    Saved(ConnectionConfig),
    Closed,
    Toast(SharedString, ToastKind),
}

pub struct ConnectionDialog {
    editing_id: Option<Uuid>,
    kind: DbKind,
    dsn: Entity<TextEntry>,
    name: Entity<TextEntry>,
    file_path: Entity<TextEntry>,
    host: Entity<TextEntry>,
    port: Entity<TextEntry>,
    database: Entity<TextEntry>,
    username: Entity<TextEntry>,
    password: Entity<TextEntry>,
    test: TaskSlot,
    test_status: Option<Result<String, String>>,
    parse_hint: Option<String>,
    error: Option<String>,
    test_inputs: Vec<Subscription>,
}

impl EventEmitter<ConnectionDialogEvent> for ConnectionDialog {}

impl ConnectionDialog {
    pub fn new_connection(kind: DbKind, seq: usize, cx: &mut Context<Self>) -> Self {
        let config = ConnectionConfig::new_default(kind, format!("{} 连接 {seq}", kind.label()));
        Self::from_config(&config, None, cx)
    }

    pub fn edit_connection(config: &ConnectionConfig, cx: &mut Context<Self>) -> Self {
        Self::from_config(config, Some(config.id), cx)
    }

    fn from_config(
        config: &ConnectionConfig,
        editing_id: Option<Uuid>,
        cx: &mut Context<Self>,
    ) -> Self {
        let dsn = cx.new(|cx| {
            TextEntry::new(
                cx,
                "粘贴 DSN 自动解析：mysql:// / postgres:// / tcp(...)",
                "",
            )
        });
        let name = cx.new(|cx| TextEntry::new(cx, "例如：本地测试库", &config.name));
        let file_path =
            cx.new(|cx| TextEntry::new(cx, "/path/to/database.sqlite", &config.file_path));
        let host = cx.new(|cx| TextEntry::new(cx, "127.0.0.1", &config.host));
        let port = cx.new(|cx| {
            let port_val = if config.port > 0 {
                config.port.to_string()
            } else {
                String::new()
            };
            TextEntry::new(cx, "3306", &port_val)
        });
        let database = cx.new(|cx| TextEntry::new(cx, "数据库名（可选）", &config.database));
        let username = cx.new(|cx| TextEntry::new(cx, "用户名", &config.username));
        let password =
            cx.new(|cx| TextEntry::new(cx, "密码（可选）", &config.password).masked(true));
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
            test: TaskSlot::default(),
            test_status: None,
            parse_hint: None,
            error: None,
            test_inputs: Vec::new(),
        }
    }

    fn apply_dsn(&mut self, cx: &mut Context<Self>) {
        let raw = self.dsn.read(cx).value().to_owned();
        let parsed = match parse_dsn(&raw) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.parse_hint = None;
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        self.kind = parsed.kind;
        self.error = None;
        self.clear_test();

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
        cx.emit(ConnectionDialogEvent::Toast(msg.into(), ToastKind::Success));
        cx.notify();
    }

    fn set_kind(&mut self, kind: DbKind, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        self.clear_test();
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
        cx.notify();
    }

    fn to_config(&self, cx: &Context<Self>) -> Result<ConnectionConfig, String> {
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

    fn clear_test(&mut self) {
        self.test.cancel();
        self.test_inputs.clear();
        self.test_status = None;
    }

    fn test_connection(&mut self, cx: &mut Context<Self>) {
        self.clear_test();
        let config = match self.to_config(cx) {
            Ok(c) => c,
            Err(err) => {
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        self.error = None;
        let generation = self.test.begin();
        // Ignore focus and selection notifications. Invalidate both pending and
        // completed tests when an actual connection parameter changes.
        self.test_inputs = [
            &self.file_path, &self.host, &self.port, &self.database, &self.username, &self.password,
        ]
        .into_iter()
        .map(|field| {
            let tested = field.read(cx).value().to_owned();
            cx.observe(field, move |this, field, cx| {
                if field.read(cx).value() != tested {
                    this.clear_test();
                    cx.notify();
                }
            })
        })
        .collect();
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { driver::test_connection(&config) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if !this.test.finish(generation) {
                    return;
                }
                this.test_status = Some(result);
                cx.notify();
            });
        });
        self.test.attach(generation, task);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        match self.to_config(cx) {
            Ok(config) => {
                self.clear_test();
                cx.emit(ConnectionDialogEvent::Saved(config));
            }
            Err(err) => {
                self.error = Some(err);
                cx.notify();
            }
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.clear_test();
        cx.emit(ConnectionDialogEvent::Closed);
    }

    fn render_field_row(
        label: &'static str,
        input: gpui::AnyElement,
        theme: ThemePreset,
    ) -> gpui::Div {
        let p = theme.palette();
        FieldRow::new(
            label,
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
        .theme(theme)
        .render()
    }
}

impl Render for ConnectionDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let p = theme.palette();
        let title = if self.editing_id.is_some() {
            "编辑数据库连接"
        } else {
            "新建数据库连接"
        };
        let kind_index = DbKind::ALL
            .iter()
            .position(|k| *k == self.kind)
            .unwrap_or(0);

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
                            .child(div().w_full().min_w_0().child(self.dsn.clone())),
                    )
                    .child(
                        Button::new("解析填入")
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "db-dsn-parse".into())
                            .on_click(cx.listener(|this, _, _, cx| this.apply_dsn(cx))),
                    ),
            )
            .when_some(self.parse_hint.as_ref(), |el, hint| {
                el.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(theme.tokens().success))
                        .child(hint.clone()),
                )
            });

        let weak_kind = cx.entity().downgrade();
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
                .on_change(move |idx, _, cx| {
                    let kind = DbKind::ALL.get(idx).copied().unwrap_or(DbKind::Sqlite);
                    let _ = weak_kind.update(cx, |this, cx| this.set_kind(kind, cx));
                }),
            )
            .child(Self::render_field_row(
                "连接名称",
                self.name.clone().into_any_element(),
                theme,
            ));

        if self.kind.is_file_based() {
            fields = fields.child(Self::render_field_row(
                "SQLite 文件路径",
                self.file_path.clone().into_any_element(),
                theme,
            ));
        } else {
            fields = fields
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(Self::render_field_row(
                            "主机",
                            self.host.clone().into_any_element(),
                            theme,
                        )))
                        .child(div().w(px(108.)).flex_shrink_0().child(Self::render_field_row(
                            "端口",
                            self.port.clone().into_any_element(),
                            theme,
                        ))),
                )
                .child(Self::render_field_row(
                    "默认数据库",
                    self.database.clone().into_any_element(),
                    theme,
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(Self::render_field_row(
                            "用户名",
                            self.username.clone().into_any_element(),
                            theme,
                        )))
                        .child(div().flex_1().min_w_0().child(Self::render_field_row(
                            "密码",
                            self.password.clone().into_any_element(),
                            theme,
                        ))),
                );
        }

        if let Some(err) = &self.error {
            fields = fields.child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(rgb(p.surface_subtle))
                    .text_size(px(11.))
                    .text_color(rgb(theme.tokens().danger))
                    .child(err.clone()),
            );
        } else if let Some(status) = &self.test_status {
            let (color, msg) = match status {
                Ok(msg) => (theme.tokens().success, msg.clone()),
                Err(msg) => (theme.tokens().danger, msg.clone()),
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
                Button::new(if self.test.is_loading() {
                    "测试中…"
                } else {
                    "测试连接"
                })
                .kind(ButtonKind::Glass)
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .debug_selector(|| "db-dialog-test".into())
                .when(!self.test.is_loading(), |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.test_connection(cx)))
                }),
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
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(
                        Button::new("保存")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "db-dialog-save".into())
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            );

        let weak_close = cx.entity().downgrade();
        SideDrawer::right("db-connection-drawer", title)
            .subtitle("切页或分屏时草稿会自动保留")
            .width(420.)
            .floating_top(42.)
            .debug_selector("db-connection-drawer")
            .close_tooltip("关闭连接抽屉")
            .close_debug_selector("db-drawer-close")
            .theme(theme)
            .on_close(move |_, cx| {
                let _ = weak_close.update(cx, |this, cx| this.cancel(cx));
            })
            .body(
                div()
                    .id("db-connection-drawer-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(fields),
            )
            .footer(footer)
            .render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn connection_result_only_applies_to_tested_inputs(cx: &mut gpui::TestAppContext) {
        let cfg = ConnectionConfig::sqlite("sample", ":memory:");
        let dialog = cx.new(|cx| ConnectionDialog::edit_connection(&cfg, cx));
        let path = dialog.update(cx, |d, cx| {
            d.test_connection(cx);
            d.file_path.clone()
        });
        cx.run_until_parked();
        path.update(cx, |_, cx| cx.notify());
        dialog.update(cx, |d, _| {
            assert!(matches!(d.test_status, Some(Ok(_))));
        });
        path.update(cx, |input, cx| input.set_value("", cx));
        dialog.update(cx, |d, cx| {
            assert!(d.test_status.is_none());
            d.file_path.update(cx, |e, cx| e.set_value(":memory:", cx));
            d.test_connection(cx);
            assert!(d.test.is_loading());
            d.set_kind(DbKind::Postgres, cx);
        });
        cx.run_until_parked();
        dialog.update(cx, |d, _| {
            assert!(!d.test.is_loading());
            assert!(d.test_status.is_none());
        });
    }
}
