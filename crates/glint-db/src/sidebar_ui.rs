use crate::model::{ConnectionConfig, TableInfo};
use crate::table_tab_ui::search_input;
use gpui::{
    AppContext, Context, Entity, EventEmitter, MouseButton, Pixels, Point, ScrollHandle,
    SharedString, Subscription, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{Icon, IconButton, ScrollFade, Select, SelectEvent, SelectOption, TextEntry};
use gpui_glint::theme::active_theme;
use uuid::Uuid;

pub enum SchemaSidebarEvent {
    SelectConnection(Uuid),
    SelectDatabase(String),
    SelectTable(String),
    RefreshConnection,
    OpenConnectionMenu(Point<Pixels>),
}

pub struct SchemaSidebar {
    connection_select: Entity<Select>,
    database_select: Entity<Select>,
    table_filter: Entity<TextEntry>,
    tables_scroll: ScrollHandle,
    tables_section_open: bool,
    views_section_open: bool,
    width: f32,
    hosted_in_shell: bool,
    active_connection: Option<Uuid>,
    databases: Vec<String>,
    active_database: Option<String>,
    tables: Vec<TableInfo>,
    active_table: Option<String>,
    open_table_names: Vec<String>,
    is_query_tab: bool,
    loading: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SchemaSidebarEvent> for SchemaSidebar {}

impl SchemaSidebar {
    pub fn new(width: f32, hosted_in_shell: bool, cx: &mut Context<Self>) -> Self {
        let connection_select = cx.new(|cx| {
            Select::new(Vec::<SelectOption>::new(), cx)
                .placeholder("选择数据库连接")
                .searchable(true)
                .full_width(true)
                .min_width(80.)
                .width(236.)
        });
        let database_select = cx.new(|cx| {
            Select::new(Vec::<SelectOption>::new(), cx)
                .placeholder("选择数据库")
                .searchable(true)
                .full_width(true)
                .min_width(80.)
                .width(220.)
        });
        let table_filter = cx.new(|cx| TextEntry::new(cx, "过滤表或视图…", ""));

        let subscriptions = vec![
            cx.subscribe(&connection_select, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                if let Ok(id) = Uuid::parse_str(value.as_ref())
                    && this.active_connection != Some(id)
                {
                    cx.emit(SchemaSidebarEvent::SelectConnection(id));
                }
            }),
            cx.subscribe(&database_select, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(db) = event;
                let db = db.to_string();
                if this.active_database.as_deref() != Some(db.as_str()) {
                    cx.emit(SchemaSidebarEvent::SelectDatabase(db));
                }
            }),
            cx.observe(&table_filter, |this, _, cx| {
                this.tables_scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            }),
        ];

        Self {
            connection_select,
            database_select,
            table_filter,
            tables_scroll: ScrollHandle::new(),
            tables_section_open: true,
            views_section_open: true,
            width,
            hosted_in_shell,
            active_connection: None,
            databases: Vec::new(),
            active_database: None,
            tables: Vec::new(),
            active_table: None,
            open_table_names: Vec::new(),
            is_query_tab: false,
            loading: false,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn connection_select(&self) -> &Entity<Select> {
        &self.connection_select
    }

    pub(crate) fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (self.width - width).abs() > 0.01 {
            self.width = width;
            cx.notify();
        }
    }

    pub(crate) fn set_connections(
        &mut self,
        connections: &[ConnectionConfig],
        active_connection: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        self.active_connection = active_connection;
        let options: Vec<SelectOption> = connections
            .iter()
            .map(|conn| {
                SelectOption::new(
                    conn.id.to_string(),
                    format!("{} ({})", conn.name, conn.kind.short_badge()),
                )
            })
            .collect();
        let selected = active_connection.map(|id| SharedString::from(id.to_string()));
        self.connection_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(selected, cx);
        });
        cx.notify();
    }

    pub(crate) fn set_schema_state(
        &mut self,
        databases: Vec<String>,
        active_database: Option<String>,
        tables: Vec<TableInfo>,
        loading: bool,
        cx: &mut Context<Self>,
    ) {
        self.databases = databases.clone();
        self.active_database = active_database.clone();
        self.tables = tables;
        self.loading = loading;
        let opts: Vec<SelectOption> = databases
            .into_iter()
            .map(|d| SelectOption::new(d.clone(), d))
            .collect();
        let selected = active_database.map(SharedString::from);
        self.database_select.update(cx, |sel, cx| {
            sel.set_options(opts, cx);
            sel.set_selected(selected, cx);
        });
        cx.notify();
    }

    pub(crate) fn set_tab_state(
        &mut self,
        active_table: Option<String>,
        open_table_names: Vec<String>,
        is_query_tab: bool,
        cx: &mut Context<Self>,
    ) {
        self.active_table = active_table;
        self.open_table_names = open_table_names;
        self.is_query_tab = is_query_tab;
        cx.notify();
    }

    pub(crate) fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }
}

impl Render for SchemaSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let p = theme.palette();
        let tokens = theme.tokens();
        let islands = theme.uses_floating_islands();
        let active_id = self.active_connection;
        let filter = self.table_filter.read(cx).value().trim().to_lowercase();
        let filtered_tables: Vec<&TableInfo> = self
            .tables
            .iter()
            .filter(|t| filter.is_empty() || t.name.to_lowercase().contains(&filter))
            .collect();
        let regular_tables: Vec<&TableInfo> = filtered_tables
            .iter()
            .copied()
            .filter(|t| !t.is_view)
            .collect();
        let views: Vec<&TableInfo> = filtered_tables
            .iter()
            .copied()
            .filter(|t| t.is_view)
            .collect();

        let mut table_list = div()
            .id("db-tables-scroll")
            .track_scroll(&self.tables_scroll)
            .size_full()
            .overflow_y_scroll()
            .px_2()
            .pb_3()
            .flex()
            .flex_col()
            .gap_0p5();

        if self.active_connection.is_none() {
            table_list = table_list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child("暂无连接，请在右上角新建数据库连接"),
            );
        } else if filtered_tables.is_empty() && !self.loading {
            table_list = table_list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(if self.tables.is_empty() {
                        "当前库暂无表或视图"
                    } else {
                        "没有匹配的表或视图"
                    }),
            );
        } else {
            let render_item = |table: &TableInfo, cx: &mut Context<Self>| {
                let selected = !self.is_query_tab
                    && self.active_table.as_deref() == Some(table.name.as_str());
                let is_open = self.open_table_names.iter().any(|name| name == &table.name);
                let name = table.name.clone();
                let icon = if table.is_view {
                    Icon::Eye
                } else {
                    Icon::Table
                };
                div()
                    .id(SharedString::from(format!("db-table-{}", table.name)))
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(rgb(p.accent_tint))
                            .text_color(rgb(p.accent))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!selected, |d| {
                        d.text_color(rgb(p.text))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                    })
                    .child(
                        icon.render(13.)
                            .text_color(rgb(if selected { p.accent } else { p.text_muted }))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .child(table.name.clone()),
                    )
                    .when(is_open && !selected, |d| {
                        d.child(
                            div()
                                .size(px(5.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(p.accent)),
                        )
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SchemaSidebarEvent::SelectTable(name.clone()));
                    }))
            };

            if !regular_tables.is_empty() {
                table_list = table_list.child(
                    div()
                        .id("db-section-tables")
                        .px_1p5()
                        .py_1()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                        .child(
                            if self.tables_section_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .render(11.),
                        )
                        .child(format!("数据表 ({})", regular_tables.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tables_section_open = !this.tables_section_open;
                            cx.notify();
                        })),
                );
                if self.tables_section_open {
                    for table in &regular_tables {
                        table_list = table_list.child(render_item(table, cx));
                    }
                }
            }

            if !views.is_empty() {
                table_list = table_list.child(
                    div()
                        .id("db-section-views")
                        .mt_1()
                        .px_1p5()
                        .py_1()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                        .child(
                            if self.views_section_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .render(11.),
                        )
                        .child(format!("视图 ({})", views.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.views_section_open = !this.views_section_open;
                            cx.notify();
                        })),
                );
                if self.views_section_open {
                    for view in &views {
                        table_list = table_list.child(render_item(view, cx));
                    }
                }
            }
        }

        let header_border = if islands {
            tokens.border_subtle
        } else {
            p.border
        };
        div()
            .w(px(self.width))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands || !self.hosted_in_shell, |el| el.bg(rgb(p.panel)))
            .child(
                div()
                    .p_2p5()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(header_border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(|| "db-connection-select".into())
                                    .child(self.connection_select.clone()),
                            )
                            .when_some(active_id, |row, _| {
                                row.child(
                                    IconButton::new(Icon::More, "连接操作")
                                        .plain()
                                        .theme(theme)
                                        .render()
                                        .id("db-connection-menu")
                                        .debug_selector(|| "db-connection-menu".into())
                                        .flex_shrink_0()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_, event: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                cx.emit(SchemaSidebarEvent::OpenConnectionMenu(
                                                    event.position,
                                                ));
                                            }),
                                        ),
                                )
                            }),
                    )
                    .when(!self.databases.is_empty(), |col| {
                        col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::Database
                                        .render(13.)
                                        .text_color(rgb(p.text_muted))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(|| "db-database-select".into())
                                        .child(self.database_select.clone()),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(search_input(&self.table_filter, theme)),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "刷新表列表")
                            .plain()
                            .theme(theme)
                            .render()
                            .flex_shrink_0()
                            .debug_selector(|| "db-refresh-tables".into())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(SchemaSidebarEvent::RefreshConnection);
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(table_list)
                    .child(
                        ScrollFade::new(p.panel)
                            .from_scroll(&self.tables_scroll)
                            .height(16.)
                            .render(),
                    ),
            )
    }
}
