use crate::cell_editor_ui::{CellContextMenuRequest, CellMenuSource};
use crate::driver;
use crate::model::{ConnectionConfig, QueryResult};
use crate::table_format::{format_result_csv, row_to_json};
use crate::table_tab_ui::{build_result_table, filter_local_table, search_input};
use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, MouseButton, Pixels, SharedString,
    Subscription, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, CodeCard, DataTable, Icon, ResizableDivider, TableEvent,
    TextEntry, ToastKind,
};
use gpui_glint::theme::active_theme;

const QUERY_EDITOR_MIN_HEIGHT: f32 = 96.;
const QUERY_EDITOR_MAX_HEIGHT: f32 = 420.;

pub(crate) enum SqlTabEvent {
    OpenCellMenu(CellContextMenuRequest),
    Toast(SharedString, ToastKind),
    StatusChanged,
}

pub struct SqlTabView {
    title: String,
    config: Option<ConnectionConfig>,
    database: Option<String>,
    sql_editor: Entity<CodeCard>,
    query_search: Entity<TextEntry>,
    query_result: Option<QueryResult>,
    query_table: Option<Entity<DataTable>>,
    query_editor_height: f32,
    query_split_resize: Option<(Pixels, f32)>,
    loading: bool,
    error: Option<String>,
    _query_task: Option<Task<()>>,
    _table_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SqlTabEvent> for SqlTabView {}

impl SqlTabView {
    pub(crate) fn new(
        title: String,
        default_sql: String,
        config: Option<ConnectionConfig>,
        database: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sql_editor = cx.new(|cx| CodeCard::new(cx, "sql", default_sql));
        let query_search = cx.new(|cx| TextEntry::new(cx, "在 SQL 结果中搜索", ""));
        let subscriptions = vec![cx.observe(&query_search, |this, input, cx| {
            filter_local_table(&this.query_table, &input, cx);
            cx.notify();
        })];
        Self {
            title,
            config,
            database,
            sql_editor,
            query_search,
            query_result: None,
            query_table: None,
            query_editor_height: 170.,
            query_split_resize: None,
            loading: false,
            error: None,
            _query_task: None,
            _table_subscriptions: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn query_result(&self) -> Option<&QueryResult> {
        self.query_result.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn sql_editor(&self) -> &Entity<CodeCard> {
        &self.sql_editor
    }

    #[cfg(test)]
    pub(crate) fn query_search(&self) -> &Entity<TextEntry> {
        &self.query_search
    }

    #[cfg(test)]
    pub(crate) fn query_table(&self) -> Option<&Entity<DataTable>> {
        self.query_table.as_ref()
    }

    pub(crate) fn copy_csv(&self, cx: &mut Context<Self>) {
        if let Some(res) = &self.query_result {
            let csv = format_result_csv(res);
            cx.write_to_clipboard(ClipboardItem::new_string(csv));
            cx.emit(SqlTabEvent::Toast(
                format!("已复制 {} 行 CSV 到剪贴板", res.rows.len()).into(),
                ToastKind::Success,
            ));
        }
    }

    pub fn run_query(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.config.clone() else {
            cx.emit(SqlTabEvent::Toast(
                "请先创建并选择一个数据库连接".into(),
                ToastKind::Warning,
            ));
            return;
        };
        let db = self.database.clone();
        self.query_search.update(cx, |e, cx| e.set_value("", cx));
        self.query_table = None;
        self.query_result = None;
        let sql = self.sql_editor.read(cx).content().to_owned();
        self.loading = true;
        self.error = None;
        cx.emit(SqlTabEvent::StatusChanged);
        cx.notify();

        self._query_task = Some(cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { driver::execute_query(&config, db.as_deref(), &sql) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match outcome {
                    Ok(res) => {
                        if let Some(msg) = &res.message {
                            cx.emit(SqlTabEvent::Toast(msg.clone().into(), ToastKind::Success));
                        }
                        this.query_table = if res.columns.is_empty() {
                            None
                        } else {
                            let table = build_result_table(&res, cx);
                            this.subscribe_table(&table, cx);
                            Some(table)
                        };
                        this.query_result = Some(res);
                        filter_local_table(&this.query_table, &this.query_search, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        cx.emit(SqlTabEvent::Toast(err.into(), ToastKind::Error));
                    }
                }
                cx.emit(SqlTabEvent::StatusChanged);
                cx.notify();
            });
        }));
    }

    fn subscribe_table(&mut self, table: &Entity<DataTable>, cx: &mut Context<Self>) {
        let sub = cx.subscribe(table, |this, entity, event: &TableEvent, cx| {
            if this.query_table.as_ref() != Some(&entity) {
                return;
            }
            if let TableEvent::CellContextMenu {
                row_index,
                column_label,
                value,
                position,
                ..
            } = event
            {
                let row_json = this.query_result.as_ref().and_then(|res| {
                    res.rows
                        .get(*row_index)
                        .map(|row| row_to_json(&res.columns, row))
                });
                cx.emit(SqlTabEvent::OpenCellMenu(CellContextMenuRequest {
                    source: CellMenuSource::Query,
                    table: None,
                    column_label: column_label.to_string(),
                    link_column: None,
                    value: value.to_string(),
                    row_json,
                    editable: None,
                    link_value: None,
                    position: *position,
                }));
            }
        });
        self._table_subscriptions.push(sub);
        if self._table_subscriptions.len() > 64 {
            let drain = self._table_subscriptions.len() - 64;
            self._table_subscriptions.drain(..drain);
        }
    }

    fn render_local_search_bar(
        &self,
        table: &Entity<DataTable>,
        total: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = active_theme(cx);
        let count = table.read(cx).matching_row_count();
        let entry = self.query_search.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_2()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(search_input(&self.query_search, theme))
                    .on_key_down(cx.listener(move |_, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" && !entry.read(cx).is_composing() {
                            entry.update(cx, |e, cx| e.set_value("", cx));
                            cx.stop_propagation();
                        }
                    })),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.palette().text_muted))
                    .child(format!("匹配 {count} / {total} 行")),
            )
            .when(!self.query_search.read(cx).value().is_empty(), |bar| {
                let input = self.query_search.clone();
                bar.child(
                    Button::new("清空")
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            input.update(cx, |e, cx| e.set_value("", cx))
                        })),
                )
            })
    }
}

impl Render for SqlTabView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let p = theme.palette();
        let stats = self.query_result.as_ref().map(|r| {
            if let Some(msg) = &r.message {
                format!("{msg} · {} ms", r.elapsed_ms)
            } else {
                format!("返回 {} 行 · 耗时 {} ms", r.rows.len(), r.elapsed_ms)
            }
        });
        let has_rows = self
            .query_result
            .as_ref()
            .is_some_and(|r| !r.rows.is_empty());
        let run_label = if cfg!(target_os = "macos") {
            "执行 SQL (⌘↵)"
        } else {
            "执行 SQL (Ctrl↵)"
        };

        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_y, start_h)) = this.query_split_resize {
                    if event.dragging() {
                        this.query_editor_height = (start_h
                            + f32::from(event.position.y - start_y))
                        .clamp(QUERY_EDITOR_MIN_HEIGHT, QUERY_EDITOR_MAX_HEIGHT);
                    } else {
                        this.query_split_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.query_split_resize = None;
                }),
            )
            .child(
                div()
                    .h(px(self.query_editor_height))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .p_2()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                Button::new(run_label)
                                    .icon(Icon::Play)
                                    .kind(ButtonKind::Primary)
                                    .size(ButtonSize::Small)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "db-run-sql".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.run_query(cx))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when_some(stats, |row, text| {
                                        row.child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .child(text),
                                        )
                                    })
                                    .when(has_rows, |row| {
                                        row.child(
                                            Button::new("复制 CSV")
                                                .icon(Icon::Download)
                                                .kind(ButtonKind::Glass)
                                                .size(ButtonSize::Mini)
                                                .theme(theme)
                                                .render()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.copy_csv(cx)),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                                let mods = event.keystroke.modifiers;
                                if event.keystroke.key == "enter"
                                    && (mods.platform || mods.control)
                                {
                                    this.run_query(cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(self.sql_editor.clone()),
                    ),
            )
            .child(
                ResizableDivider::vertical("db-query-split")
                    .theme(theme)
                    .dragging(self.query_split_resize.is_some())
                    .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                        this.query_split_resize =
                            Some((event.position.y, this.query_editor_height));
                        cx.stop_propagation();
                    })),
            )
            .when_some(self.query_table.as_ref(), |body, table| {
                let total = self.query_result.as_ref().map_or(0, |r| r.rows.len());
                body.child(self.render_local_search_bar(table, total, cx))
            })
            .child(div().flex_1().min_h_0().child(
                if let Some(table) = &self.query_table {
                    table.clone().into_any_element()
                } else if let Some(err) = &self.error {
                    div()
                        .m_2()
                        .p_3()
                        .rounded(px(8.))
                        .bg(rgb(p.surface_subtle))
                        .text_size(px(12.))
                        .text_color(rgb(theme.tokens().danger))
                        .child(err.clone())
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("输入 SQL 并点击“执行 SQL”查看结果")
                        .into_any_element()
                },
            ))
    }
}
