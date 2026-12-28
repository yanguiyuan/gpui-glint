use crate::cell_editor_ui::{CellContextMenuRequest, CellMenuSource};
use crate::link_graph::field_label;
use crate::model::{DbKind, WorkspaceTab};
use crate::storage::Field;
use crate::table_tab_ui::TableViewMode;
use crate::workbench::{DbWorkbench, OpenDbTabKind, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};
use gpui::{ClipboardItem, Context, MouseButton, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, ClosableTab, ClosableTabs, ClosableTabsVariant, ConfirmDialog,
    ContextMenu, EmptyState, Icon, IconButton, MenuItem, ResizableDivider, ToastKind,
    WorkspaceSlots, WorkspaceStatusBar, menu_separator, window_drag_region,
};

impl DbWorkbench {
    fn workspace_status(&self, cx: &gpui::App) -> WorkspaceStatusBar {
        let mut path = vec!["数据库".to_owned()];
        if let Some(connection) = self.active_config() {
            path.push(connection.name.clone());
        }
        if let Some(database) = &self.selected_database {
            path.push(database.clone());
        }
        let active_ws_tab = self.active_workspace_tab(cx);
        if active_ws_tab != WorkspaceTab::Query
            && let Some(tab) = self.active_table_tab()
        {
            path.push(tab.read(cx).table_name().to_owned());
        }
        let status = if self.is_any_loading(cx) {
            "加载中".to_owned()
        } else if self.active_error(cx).is_some() {
            "操作失败".to_owned()
        } else if self.active_connection.is_none() {
            "未选择连接".to_owned()
        } else {
            match active_ws_tab {
                WorkspaceTab::Browse => self
                    .active_table_tab()
                    .and_then(|t| t.read(cx).browse_result().map(|r| r.rows.len()))
                    .map_or_else(
                        || format!("{} 张表", self.tables.len()),
                        |count| format!("浏览  ·  本页 {count} 行"),
                    ),
                WorkspaceTab::Structure => {
                    let count = self
                        .active_table_tab()
                        .map_or(0, |t| t.read(cx).structure_columns().len());
                    format!("表结构  ·  {count} 个字段")
                }
                WorkspaceTab::Query => self
                    .active_sql_tab()
                    .and_then(|t| {
                        t.read(cx)
                            .query_result()
                            .map(|r| (r.rows.len(), r.elapsed_ms))
                    })
                    .map_or_else(
                        || "SQL 查询".to_owned(),
                        |(rows, ms)| format!("SQL  ·  {rows} 行  ·  {ms} ms"),
                    ),
            }
        };
        WorkspaceStatusBar::text(path.join("  ›  "), status)
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme(cx);
        let p = theme.palette();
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
                    .theme(theme)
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
                window_drag_region().into_any_element()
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
                        .theme(theme)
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
                        .theme(theme)
                        .render()
                        .debug_selector(|| "db-create-connection".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_main(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let p = theme.palette();
        let islands = theme.uses_floating_islands();
        if self.active_connection.is_none() {
            return EmptyState::new("数据库管理")
                .icon(Icon::Database)
                .icon_size(36.)
                .icon_color(p.text_muted)
                .description("支持 SQLite、MySQL 与 PostgreSQL 连接、表浏览与 SQL 查询")
                .theme(theme)
                .action(
                    Button::new("新建数据库连接")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                )
                .render_div()
                .flex_1()
                .min_w_0();
        }

        let body: gpui::AnyElement = match self.active_tab().map(|t| &t.kind) {
            Some(OpenDbTabKind::Table(tab)) => tab.clone().into_any_element(),
            Some(OpenDbTabKind::Sql(tab)) => tab.clone().into_any_element(),
            None => EmptyState::new("从左侧选择一张表，或点击右上角新建 SQL 查询")
                .icon(Icon::Table)
                .icon_size(28.)
                .icon_color(p.text_muted)
                .debug_selector("db-empty-state")
                .theme(theme)
                .action(
                    Button::new("新建 SQL 查询")
                        .icon(Icon::Sql)
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_sql_tab(cx);
                        })),
                )
                .render_div()
                .flex_1()
                .min_h_0()
                .into_any_element(),
        };

        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_add = cx.entity().downgrade();
        let tab_items: Vec<ClosableTab> = self
            .open_tabs
            .iter()
            .map(|open| match &open.kind {
                OpenDbTabKind::Table(tab) => {
                    let read = tab.read(cx);
                    let mut item = ClosableTab::new(open.id, read.table_name().to_owned()).icon(
                        if read.is_view() {
                            Icon::Eye
                        } else {
                            Icon::Table
                        },
                    );
                    if read.view_mode() == TableViewMode::Structure {
                        item = item.badge("结构");
                    }
                    item
                }
                OpenDbTabKind::Sql(tab) => {
                    ClosableTab::new(open.id, tab.read(cx).title().to_owned()).icon(Icon::Sql)
                }
            })
            .collect();

        let tabs = ClosableTabs::new(tab_items)
            .variant(ClosableTabsVariant::DocumentPill)
            .selected(self.active_tab_id)
            .theme(theme)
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
        let tabs = if self.is_any_loading(cx) {
            tabs.trailing(
                div().flex().items_center().gap_2().child(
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
            tabs.empty_content(body)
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

    fn render_link_menu_items(
        &self,
        menu: &CellContextMenuRequest,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut items = Vec::new();
        let (Some(table), Some(column)) = (menu.table.as_ref(), menu.link_column.as_ref()) else {
            return items;
        };
        let field = Field {
            table: table.clone(),
            column: column.clone(),
        };
        let theme = self.theme(cx);
        let p = theme.palette();
        let item = |id: &'static str, index: usize, label: String| {
            div()
                .id((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .px_2p5()
                .py_1p5()
                .rounded(px(5.))
                .cursor_pointer()
                .truncate()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .child(label)
        };
        let targets = self.linked_targets(table, column);
        for (index, target) in targets.iter().cloned().enumerate() {
            if menu.source == CellMenuSource::Browse {
                items.push(
                    item("db-jump", index, format!("跳转到  {}", field_label(&target)))
                        .text_color(rgb(p.accent))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.follow_link(target.clone(), cx)),
                        )
                        .into_any_element(),
                );
            }
        }
        if let Some(start) = self.link_start.clone() {
            if start != field && !targets.contains(&start) {
                let to = field.clone();
                items.push(
                    item(
                        "db-link-end",
                        0,
                        format!("与 {} 建立关联", field_label(&start)),
                    )
                    .text_color(rgb(p.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_link(start.clone(), to.clone(), cx)
                    }))
                    .into_any_element(),
                );
            }
        } else {
            let from = field.clone();
            items.push(
                item("db-link-start", 0, format!("建立关联  ·  {}", from.column))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cell_menu = None;
                        this.link_start = Some(from.clone());
                        this.sync_link_context_to_tabs(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        for (index, to) in targets.into_iter().enumerate() {
            let from = field.clone();
            items.push(
                item("db-unlink", index, format!("解除关联  ·  {}", field_label(&to)))
                    .text_color(rgb(p.text_muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_link(from.clone(), to.clone(), cx)
                    }))
                    .into_any_element(),
            );
        }
        items
    }
}

impl Render for DbWorkbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        let p = theme.palette();
        let resize_handle = ResizableDivider::horizontal("db-sidebar-resize")
            .debug_selector("db-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.effective_sidebar_width()));
                cx.stop_propagation();
            }));
        let content = self.render_main(cx);
        let status_bar = self.workspace_status(cx);

        let main = if let Some(shell) = &self.shell {
            shell(WorkspaceSlots {
                topbar: self.render_topbar(cx),
                sidebar: self.sidebar.clone().into_any_element(),
                content: content.into_any_element(),
                status_bar: Some(status_bar),
                sidebar_width: self.effective_sidebar_width(),
                sidebar_visible: self.sidebar_visible,
                sidebar_resize_handle: Some(resize_handle.into_any_element()),
                content_manages_islands: false,
                theme,
            })
        } else {
            let row = div()
                .flex_1()
                .w_full()
                .flex()
                .min_h_0()
                .min_w_0()
                .when(self.sidebar_visible, |r| {
                    r.child(self.sidebar.clone()).child(resize_handle)
                })
                .child(content);
            let frame = div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .child(
                    div()
                        .w_full()
                        .h(px(42.))
                        .flex_shrink_0()
                        .pl_3()
                        .bg(rgb(p.canvas))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(self.render_topbar(cx)),
                )
                .child(row);
            status_bar.below(frame, theme).into_any_element()
        };

        let cell_menu_overlay = self.cell_menu.as_ref().map(|menu| {
            let value_copy = menu.value.clone();
            let value_detail = menu.value.clone();
            let title_detail = menu.column_label.clone();
            let row_json = menu.row_json.clone();
            let pos = menu.position;
            let can_edit = menu.editable.is_some();
            let link_items = self.render_link_menu_items(menu, cx);
            div()
                .id("db-cell-menu-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.cell_menu = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.cell_menu = None;
                        cx.notify();
                    }),
                )
                .child(
                    gpui::anchored()
                        .position(pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .id("db-cell-context-menu")
                                .max_h(px(360.))
                                .overflow_y_scroll()
                                .w(px(270.))
                                .p_1()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface))
                                .shadow_lg()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .text_size(px(12.))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .children(link_items)
                                .when(can_edit, |menu| {
                                    menu.child(
                                        div()
                                            .id("db-ctx-edit-cell")
                                            .debug_selector(|| "db-ctx-edit-cell".into())
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .child("编辑单元格")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_cell_editor(window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    div()
                                        .id("db-ctx-copy-cell")
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .child("复制单元格值")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_cell_value(value_copy.clone(), cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id("db-ctx-copy-row")
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .child("复制整行 (JSON)")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_row_json(row_json.clone(), cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id("db-ctx-inspect")
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .child("查看完整内容")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_cell_detail(
                                                title_detail.clone(),
                                                value_detail.clone(),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
        });

        let delete_confirm_dialog = self.pending_delete.and_then(|conn_id| {
            let conn = self.connections.iter().find(|c| c.id == conn_id)?;
            let weak_cancel = cx.entity().downgrade();
            let weak_confirm = cx.entity().downgrade();
            let summary = conn.summary();
            let conn_name = conn.name.clone();
            Some(
                ConfirmDialog::new("db-delete-confirm-dialog", "删除数据库连接")
                    .description(format!(
                        "确定要删除连接「{conn_name}」（{summary}）吗？该连接下已保存的字段关联也会一并移除，不会影响数据库本身的数据。"
                    ))
                    .confirm_label("确认删除")
                    .danger(true)
                    .cancel_kind(ButtonKind::Gray)
                    .button_size(ButtonSize::Small)
                    .cancel_debug_selector("db-delete-cancel")
                    .confirm_debug_selector("db-delete-confirm")
                    .width(400.)
                    .theme(theme)
                    .on_cancel(move |_, cx| {
                        let _ = weak_cancel.update(cx, |this, cx| {
                            this.pending_delete = None;
                            cx.notify();
                        });
                    })
                    .on_confirm(move |_, cx| {
                        let _ = weak_confirm.update(cx, |this, cx| {
                            this.delete_connection(conn_id, cx);
                            this.push_toast("连接已删除", ToastKind::Success, cx);
                        });
                    })
                    .render(),
            )
        });

        let connection_menu_overlay = self.connection_menu.and_then(|pos| {
            let conn_id = self.active_connection?;
            let summary = self.active_config().map(|c| c.summary());
            let weak_dismiss = cx.entity().downgrade();
            let mut menu = ContextMenu::new("db-conn-context-menu", pos)
                .width(184.)
                .theme(theme)
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        this.connection_menu = None;
                        cx.notify();
                    });
                })
                .child(
                    MenuItem::new("db-conn-menu-edit", "编辑当前连接")
                        .icon(Icon::Pencil)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "db-edit-connection".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connection_menu = None;
                            this.open_edit_connection(conn_id, cx);
                        })),
                )
                .child(
                    MenuItem::new("db-conn-menu-refresh", "刷新连接与表")
                        .icon(Icon::Refresh)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connection_menu = None;
                            this.connect_and_load(conn_id, cx);
                        })),
                );
            if let Some(text) = summary {
                menu = menu.child(
                    MenuItem::new("db-conn-menu-copy", "复制连接概要")
                        .icon(Icon::Copy)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connection_menu = None;
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            this.push_toast("已复制连接概要", ToastKind::Success, cx);
                            cx.notify();
                        })),
                );
            }
            menu = menu
                .child(menu_separator(theme))
                .child(
                    MenuItem::new("db-conn-menu-new", "新建连接")
                        .icon(Icon::Plus)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.connection_menu = None;
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                )
                .child(
                    MenuItem::new("db-conn-menu-delete", "删除当前连接")
                        .icon(Icon::Trash)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "db-delete-connection".into())
                        .text_color(rgb(theme.tokens().danger))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connection_menu = None;
                            this.request_delete_connection(conn_id, cx);
                        })),
                );
            Some(menu.render(cx))
        });

        div()
            .relative()
            .size_full()
            .when(self.shell.is_none(), |el| el.bg(rgb(p.workspace)))
            .text_color(rgb(p.text))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    if event.dragging() {
                        this.sidebar_width = (start_w + f32::from(event.position.x - start_x))
                            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                        let effective = this.effective_sidebar_width();
                        this.sidebar.update(cx, |s, cx| s.set_width(effective, cx));
                    } else {
                        this.sidebar_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.sidebar_resize.take().is_some() {
                        this.persist();
                    }
                }),
            )
            .child(main)
            .children(self.connection_dialog.clone())
            .children(delete_confirm_dialog)
            .children(connection_menu_overlay)
            .children(cell_menu_overlay)
            .children(self.cell_detail.clone())
            .children(self.cell_editor.clone())
            .child(self.toasts.clone())
    }
}
