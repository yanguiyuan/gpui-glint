use super::*;

impl DbWorkspace {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let tokens = self.theme.tokens();
        let islands = self.theme.uses_floating_islands();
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
                let selected = self.tab != WorkspaceTab::Query
                    && self.selected_table.as_deref() == Some(table.name.as_str());
                let is_open = self.open_tabs.iter().any(|t| match &t.kind {
                    OpenDbTabKind::Table(state) => state.table == table.name,
                    OpenDbTabKind::Sql(_) => false,
                });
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_table(name.clone(), cx);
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
            .w(px(self.effective_sidebar_width()))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.panel)))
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
                                        .theme(self.theme)
                                        .render()
                                        .id("db-connection-menu")
                                        .debug_selector(|| "db-connection-menu".into())
                                        .flex_shrink_0()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                this.connection_menu = Some(event.position);
                                                cx.notify();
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
                            .child(self.search_input(&self.table_filter)),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "刷新表列表")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .flex_shrink_0()
                            .debug_selector(|| "db-refresh-tables".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(id) = this.active_connection {
                                    this.connect_and_load(id, cx);
                                }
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

    pub(super) fn workspace_status(&self) -> gpui_glint::components::WorkspaceStatusBar {
        let mut path = vec!["数据库"];
        if let Some(connection) = self.active_config() {
            path.push(&connection.name);
        }
        if let Some(database) = &self.selected_database {
            path.push(database);
        }
        if self.tab != WorkspaceTab::Query
            && let Some(table) = &self.selected_table
        {
            path.push(table);
        }
        let status = if self.loading {
            "加载中".to_owned()
        } else if self.error.is_some() {
            "操作失败".to_owned()
        } else if self.active_connection.is_none() {
            "未选择连接".to_owned()
        } else {
            match self.tab {
                WorkspaceTab::Browse => self.browse_result.as_ref().map_or_else(
                    || format!("{} 张表", self.tables.len()),
                    |result| format!("浏览  ·  本页 {} 行", result.rows.len()),
                ),
                WorkspaceTab::Structure => {
                    format!("表结构  ·  {} 个字段", self.structure_columns.len())
                }
                WorkspaceTab::Query => self.query_result.as_ref().map_or_else(
                    || "SQL 查询".to_owned(),
                    |result| {
                        format!(
                            "SQL  ·  {} 行  ·  {} ms",
                            result.rows.len(),
                            result.elapsed_ms
                        )
                    },
                ),
            }
        };
        gpui_glint::components::WorkspaceStatusBar::text(path.join("  ›  "), status)
    }

    pub(super) fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme.palette();
        let split = self.host_split_pane;
        let conn_summary = self.active_config().map(|conn| {
            if let Some(db) = &self.selected_database {
                format!("{} / {}", conn.name, db)
            } else {
                conn.name.clone()
            }
        });

        div()
            .size_full()
            .flex()
            .items_center()
            .when(split, |d| d.gap_1p5().pr_1())
            .when(!split, |d| d.gap_2().pr_3())
            .text_size(px(12.))
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起数据源导航")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .id("db-topbar-sidebar")
                    .flex_shrink_0()
                    .when(self.sidebar_visible, |b| b.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_visible = !this.sidebar_visible;
                        cx.notify();
                    })),
            )
            .when_some(conn_summary, |bar, summary| {
                bar.child(
                    div()
                        .id("db-topbar-conn-status")
                        .min_w_0()
                        .flex_shrink_1()
                        .px_2()
                        .py(px(3.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(0x22c55e)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(summary),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.sidebar_visible {
                                this.sidebar_visible = true;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(if split {
                div().flex_1().min_w_0().into_any_element()
            } else {
                gpui_glint::components::window_drag_region().into_any_element()
            })
            .child(
                div().flex_shrink_0().child(
                    Button::new(if split { "SQL" } else { "新建 SQL" })
                        .icon(Icon::Sql)
                        .kind(ButtonKind::Glass)
                        .size(if split {
                            ButtonSize::Mini
                        } else {
                            ButtonSize::Small
                        })
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "db-new-sql-tab".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_sql_tab(cx);
                        })),
                ),
            )
            .child(
                div().flex_shrink_0().child(
                    Button::new(if split { "新建" } else { "新建连接" })
                        .kind(ButtonKind::Primary)
                        .size(if split {
                            ButtonSize::Mini
                        } else {
                            ButtonSize::Small
                        })
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "db-create-connection".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    pub(super) fn search_input(&self, entry: &Entity<TextEntry>) -> gpui::Div {
        SearchInput::new("")
            .pill()
            .full_width()
            .theme(self.theme)
            .control(entry.clone())
            .render()
    }

    pub(super) fn local_search_bar(
        &self,
        input: &Entity<TextEntry>,
        table: &Entity<DataTable>,
        total: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let count = table.read(cx).matching_row_count();
        let entry = input.clone();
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
                    .child(self.search_input(input))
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
                    .text_color(rgb(self.theme.palette().text_muted))
                    .child(format!("匹配 {count} / {total} 行")),
            )
            .when(!input.read(cx).value().is_empty(), |bar| {
                let input = input.clone();
                bar.child(
                    Button::new("清空")
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            input.update(cx, |e, cx| e.set_value("", cx))
                        })),
                )
            })
    }

    pub(super) fn render_main(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let islands = self.theme.uses_floating_islands();
        if self.active_connection.is_none() {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Icon::Database.render(36.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child("数据库管理"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("支持 SQLite、MySQL 与 PostgreSQL 连接、表浏览与 SQL 查询"),
                )
                .child(
                    Button::new("新建数据库连接")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                );
        }

        let header_border = if islands {
            self.theme.tokens().border_subtle
        } else {
            p.border
        };

        let weak_tab = cx.entity().downgrade();
        let body: gpui::AnyElement = if self.open_tabs.is_empty() && self.tab != WorkspaceTab::Query {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2p5()
                .child(Icon::Table.render(28.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(p.text_muted))
                        .child("从左侧选择一张表，或点击右上角新建 SQL 查询"),
                )
                .child(
                    Button::new("新建 SQL 查询")
                        .icon(Icon::Sql)
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_sql_tab(cx);
                        })),
                )
                .into_any_element()
        } else {
            match self.tab {
                WorkspaceTab::Browse | WorkspaceTab::Structure => {
                    let mode_index = if self.tab == WorkspaceTab::Structure {
                        1
                    } else {
                        0
                    };
                    let mode_switch = SegmentedControl::new([
                        SegmentOption::new("数据").debug_selector("db-tab-browse"),
                        SegmentOption::new("结构").debug_selector("db-tab-structure"),
                    ])
                    .id("db-workspace-tabs")
                    .compact()
                    .selected(mode_index)
                    .theme(self.theme)
                    .on_change(move |idx, _, cx| {
                        let _ = weak_tab.update(cx, |this, cx| {
                            this.tab = if idx == 1 {
                                WorkspaceTab::Structure
                            } else {
                                WorkspaceTab::Browse
                            };
                            cx.notify();
                        });
                    });

                    let mut content = div().flex_1().min_h_0().flex().flex_col();
                    if self.selected_table.is_some() {
                        let mut toolbar = div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py_1p5()
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(rgb(header_border))
                            .child(div().flex_shrink_0().child(mode_switch));

                        if self.tab == WorkspaceTab::Browse {
                            let pending = self.draft_filter(cx) != self.applied_filter;
                            let has_rows = self
                                .browse_result
                                .as_ref()
                                .is_some_and(|r| !r.rows.is_empty());
                            let has_filter = !self.row_search.read(cx).value().is_empty()
                                || !self.applied_filter.keyword.is_empty()
                                || self.applied_filter.column.is_some();
                            let split = self.host_split_pane;
                            toolbar = toolbar
                                .child(
                                    div()
                                        .debug_selector(|| "db-field-select".into())
                                        .when(split, |d| d.w(px(92.)))
                                        .when(!split, |d| d.w(px(132.)))
                                        .flex_shrink_0()
                                        .child(self.field_select.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.search_input(&self.row_search))
                                        .on_key_down(cx.listener(
                                            |this, event: &gpui::KeyDownEvent, _, cx| {
                                                if this.row_search.read(cx).is_composing() {
                                                    return;
                                                }
                                                match event.keystroke.key.as_str() {
                                                    "enter" => this.search_rows(false, cx),
                                                    "escape" => this.search_rows(true, cx),
                                                    _ => return,
                                                }
                                                cx.stop_propagation();
                                            },
                                        )),
                                )
                                .child(
                                    div().flex_shrink_0().child(
                                        Button::new(if pending { "应用" } else { "搜索" })
                                            .kind(ButtonKind::Primary)
                                            .size(if split {
                                                ButtonSize::Mini
                                            } else {
                                                ButtonSize::Small
                                            })
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "db-apply-filter".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.search_rows(false, cx)
                                            })),
                                    ),
                                )
                                .when(!split, |bar| {
                                    bar.child(
                                        div().flex_shrink_0().child(
                                            Button::new("重置")
                                                .kind(ButtonKind::Glass)
                                                .size(ButtonSize::Small)
                                                .theme(self.theme)
                                                .render()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.search_rows(true, cx)
                                                })),
                                        ),
                                    )
                                })
                                .when(split && has_filter, |bar| {
                                    bar.child(
                                        IconButton::new(Icon::Close, "重置筛选")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .id("db-reset-filter")
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.search_rows(true, cx)
                                            })),
                                    )
                                })
                                .child(
                                    IconButton::new(Icon::Refresh, "刷新当前表")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("db-refresh-active-table")
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reload_active_table(cx);
                                        })),
                                )
                                .when(has_rows, |bar| {
                                    bar.child(
                                        IconButton::new(Icon::Download, "复制当前页 CSV")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .id("db-export-csv")
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_result_csv(CellMenuSource::Browse, cx);
                                            })),
                                    )
                                });
                        } else {
                            let input = self.structure_search.clone();
                            let count = self
                                .structure_table
                                .as_ref()
                                .map_or(self.structure_columns.len(), |t| {
                                    t.read(cx).matching_row_count()
                                });
                            let total = self.structure_columns.len();
                            toolbar = toolbar
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.search_input(&self.structure_search))
                                        .on_key_down(cx.listener(
                                            move |_, event: &gpui::KeyDownEvent, _, cx| {
                                                if event.keystroke.key == "escape"
                                                    && !input.read(cx).is_composing()
                                                {
                                                    input.update(cx, |e, cx| e.set_value("", cx));
                                                    cx.stop_propagation();
                                                }
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("{count} / {total} 列")),
                                )
                                .child(
                                    IconButton::new(Icon::Refresh, "刷新表结构")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("db-refresh-structure")
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reload_active_table(cx);
                                        })),
                                );
                        }
                        content = content.child(toolbar);
                    }

                    if let Some(link_banner) = self.link_header(cx) {
                        content = content.child(
                            div()
                                .px_2p5()
                                .py_1()
                                .flex_shrink_0()
                                .border_b_1()
                                .border_color(rgb(header_border))
                                .bg(rgb(p.accent_tint))
                                .child(link_banner),
                        );
                    }

                    if self.tab == WorkspaceTab::Browse {
                        if let Some(table) = &self.browse_table {
                            content = content.child(div().flex_1().min_h_0().child(table.clone()));
                            if let Some(res) = &self.browse_result {
                                let weak = cx.entity().downgrade();
                                let weak_size = cx.entity().downgrade();
                                content = content.child(
                                    PaginationBar::new(
                                        self.browse_page,
                                        self.browse_page_size,
                                        res.rows.len(),
                                    )
                                    .total_items(res.total_rows)
                                    .compact(self.host_split_pane)
                                    .theme(self.theme)
                                    .on_page_change(move |next_page, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.browse_page = next_page;
                                            this.reload_active_table(cx);
                                        });
                                    })
                                    .on_page_size_change(move |next_size, _, cx| {
                                        let _ = weak_size.update(cx, |this, cx| {
                                            this.browse_page_size = next_size;
                                            this.browse_page = 1;
                                            this.reload_active_table(cx);
                                        });
                                    })
                                    .render(),
                                );
                            }
                        } else {
                            content = content.child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if self.loading {
                                        "正在加载数据…".to_owned()
                                    } else {
                                        self.error
                                            .clone()
                                            .unwrap_or_else(|| "从左侧选择一张表查看数据".into())
                                    }),
                            );
                        }
                    } else if let Some(table) = &self.structure_table {
                        content = content.child(div().flex_1().min_h_0().child(table.clone()));
                    } else {
                        content = content.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child("从左侧选择一张表查看字段结构"),
                        );
                    }
                    content.into_any_element()
                }
                WorkspaceTab::Query => {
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
                        .flex()
                        .flex_col()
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
                                                .theme(self.theme)
                                                .render()
                                                .debug_selector(|| "db-run-sql".into())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.run_sql_query(cx);
                                                })),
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
                                                            .theme(self.theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.copy_result_csv(
                                                                        CellMenuSource::Query,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .on_key_down(cx.listener(
                                            |this, event: &gpui::KeyDownEvent, _, cx| {
                                                let mods = event.keystroke.modifiers;
                                                if event.keystroke.key == "enter"
                                                    && (mods.platform || mods.control)
                                                {
                                                    this.run_sql_query(cx);
                                                    cx.stop_propagation();
                                                }
                                            },
                                        ))
                                        .child(self.sql_editor.clone()),
                                ),
                        )
                        .child(
                            ResizableDivider::vertical("db-query-split")
                                .theme(self.theme)
                                .dragging(self.query_split_resize.is_some())
                                .on_drag_start(cx.listener(
                                    |this, event: &gpui::MouseDownEvent, _, cx| {
                                        this.query_split_resize =
                                            Some((event.position.y, this.query_editor_height));
                                        cx.stop_propagation();
                                    },
                                )),
                        )
                        .when_some(self.query_table.as_ref(), |body, table| {
                            let total = self.query_result.as_ref().map_or(0, |r| r.rows.len());
                            body.child(self.local_search_bar(&self.query_search, table, total, cx))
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
                                    .text_color(rgb(0xd9342b))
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
                        .into_any_element()
                }
            }
        };

        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_add = cx.entity().downgrade();
        let tab_items: Vec<ClosableTab> = self
            .open_tabs
            .iter()
            .map(|open| match &open.kind {
                OpenDbTabKind::Table(state) => {
                    let is_active = self.active_tab_id == Some(open.id);
                    let in_structure = if is_active {
                        self.tab == WorkspaceTab::Structure
                    } else {
                        state.view_mode == TableViewMode::Structure
                    };
                    let mut tab = ClosableTab::new(open.id, state.table.clone()).icon(
                        if state.is_view {
                            Icon::Eye
                        } else {
                            Icon::Table
                        },
                    );
                    if in_structure {
                        tab = tab.badge("结构");
                    }
                    tab
                }
                OpenDbTabKind::Sql(state) => {
                    ClosableTab::new(open.id, state.title.clone()).icon(Icon::Sql)
                }
            })
            .collect();

        let tabs = ClosableTabs::new(tab_items)
            .variant(ClosableTabsVariant::DocumentPill)
            .selected(self.active_tab_id)
            .theme(self.theme)
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, _, cx| {
                let _ = weak_select.update(cx, |this, cx| this.switch_to_tab(id, cx));
            })
            .on_close(move |id, _, cx| {
                let _ = weak_close.update(cx, |this, cx| this.close_tab(id, cx));
            })
            .on_add(move |_, cx| {
                let _ = weak_add.update(cx, |this, cx| this.open_new_sql_tab(cx));
            });
        let tabs = if self.loading {
            tabs.trailing(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .child("加载中…"),
                    ),
            )
        } else {
            tabs
        };
        let tabs = if let Some(active_id) = self.active_tab_id {
            tabs.content(active_id, body)
        } else {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.workspace)))
                .child(tabs.render())
                .child(body);
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.workspace)))
            .child(tabs.render())
    }
}
