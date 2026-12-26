use super::*;

impl Render for DbWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let sidebar = self.render_sidebar(cx);
        let resize_handle = ResizableDivider::horizontal("db-sidebar-resize")
            .debug_selector("db-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize =
                    Some((event.position.x, this.effective_sidebar_width()));
                cx.stop_propagation();
            }));
        let content = self.render_main(cx);

        let status_bar = self.workspace_status();
        let main = if let Some(shell) = &self.shell {
            shell(WorkspaceSlots {
                topbar: self.render_topbar(cx),
                sidebar: sidebar.into_any_element(),
                content: content.into_any_element(),
                status_bar: Some(status_bar),
                sidebar_width: self.effective_sidebar_width(),
                sidebar_visible: self.sidebar_visible,
                sidebar_resize_handle: Some(resize_handle.into_any_element()),
                content_manages_islands: false,
                theme: self.theme,
            })
        } else {
            let row = div()
                .flex_1()
                .w_full()
                .flex()
                .min_h_0()
                .min_w_0()
                .when(self.sidebar_visible, |r| {
                    r.child(sidebar).child(resize_handle)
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
            status_bar.below(frame, self.theme).into_any_element()
        };

        let weak_kind = cx.entity().downgrade();
        let weak_parse = cx.entity().downgrade();
        let weak_test = cx.entity().downgrade();
        let weak_cancel = cx.entity().downgrade();
        let weak_save = cx.entity().downgrade();
        let dialog = self.dialog.as_ref().map(|form| {
            connection_dialog::render_connection_drawer(
                form,
                self.theme,
                move |kind, _, cx| {
                    let _ = weak_kind.update(cx, |this, cx| {
                        if let Some(f) = &mut this.dialog {
                            f.set_kind(kind, cx);
                            cx.notify();
                        }
                    });
                },
                move |_, _, cx| {
                    let _ = weak_parse.update(cx, |this, cx| this.parse_dialog_dsn(cx));
                },
                move |_, _, cx| {
                    let _ = weak_test.update(cx, |this, cx| this.test_dialog_connection(cx));
                },
                move |_, cx| {
                    let _ = weak_cancel.update(cx, |this, cx| this.close_dialog(cx));
                },
                move |_, _, cx| {
                    let _ = weak_save.update(cx, |this, cx| this.save_dialog_connection(cx));
                },
                cx,
            )
        });

        let cell_menu_overlay = self.cell_menu.as_ref().map(|menu| {
            let value_copy = menu.value.clone();
            let value_detail = menu.value.clone();
            let title_detail = menu.column_label.clone();
            let row_index = menu.row_index;
            let source = menu.source;
            let pos = menu.position;
            let can_edit = self.editable_cell(menu).is_some();
            let link_items = self.link_menu(menu, cx);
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
                                            this.copy_row_json(source, row_index, cx);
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

        let weak_detail_close = cx.entity().downgrade();
        let weak_detail_copy = cx.entity().downgrade();
        let cell_detail_dialog = self.cell_detail.as_ref().map(|detail| {
            let raw = detail.raw_value.clone();
            let content = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .font_family("Menlo")
                                .child(detail.title.clone()),
                        )
                        .child(
                            Button::new("复制全部")
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(move |_, _, cx| {
                                    let _ = weak_detail_copy.update(cx, |this, cx| {
                                        this.copy_cell_value(raw.clone(), cx);
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(420.))
                        .overflow_hidden()
                        .rounded(px(8.))
                        .child(detail.viewer.clone()),
                );
            Dialog::new("db-cell-detail-dialog", content)
                .width(640.)
                .theme(self.theme)
                .on_close(move |_, _, cx| {
                    let _ = weak_detail_close.update(cx, |this, cx| {
                        this.cell_detail = None;
                        cx.notify();
                    });
                })
                .render()
        });

        let delete_confirm_dialog = self.pending_delete.and_then(|conn_id| {
            let conn = self.connections.iter().find(|c| c.id == conn_id)?;
            let weak_cancel = cx.entity().downgrade();
            let weak_close = cx.entity().downgrade();
            let weak_confirm = cx.entity().downgrade();
            let summary = conn.summary();
            let conn_name = conn.name.clone();
            let content = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child("删除数据库连接"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "确定要删除连接「{conn_name}」（{summary}）吗？该连接下已保存的字段关联也会一并移除，不会影响数据库本身的数据。"
                        )),
                )
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("取消")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "db-delete-cancel".into())
                                .on_click(move |_, _, cx| {
                                    let _ = weak_cancel.update(cx, |this, cx| {
                                        this.pending_delete = None;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Button::new("确认删除")
                                .kind(ButtonKind::Danger)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "db-delete-confirm".into())
                                .on_click(move |_, _, cx| {
                                    let _ = weak_confirm.update(cx, |this, cx| {
                                        this.delete_connection(conn_id, cx);
                                        this.push_toast("连接已删除", ToastKind::Success, cx);
                                    });
                                }),
                        ),
                );
            Some(
                Dialog::new("db-delete-confirm-dialog", content)
                    .width(400.)
                    .theme(self.theme)
                    .on_close(move |_, _, cx| {
                        let _ = weak_close.update(cx, |this, cx| {
                            this.pending_delete = None;
                            cx.notify();
                        });
                    })
                    .render(),
            )
        });

        let connection_menu_overlay = self.connection_menu.and_then(|pos| {
            let conn_id = self.active_connection?;
            let summary = self.active_config().map(|c| c.summary());
            Some(
                div()
                    .id("db-conn-menu-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.connection_menu = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.connection_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(
                        gpui::anchored()
                            .position(pos)
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("db-conn-context-menu")
                                    .w(px(184.))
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
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        div()
                                            .id("db-conn-menu-edit")
                                            .debug_selector(|| "db-edit-connection".into())
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .child(Icon::Pencil.render(13.).text_color(rgb(p.text_muted)))
                                            .child("编辑当前连接")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.connection_menu = None;
                                                this.open_edit_connection(conn_id, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("db-conn-menu-refresh")
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .child(Icon::Refresh.render(13.).text_color(rgb(p.text_muted)))
                                            .child("刷新连接与表")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.connection_menu = None;
                                                this.connect_and_load(conn_id, cx);
                                            })),
                                    )
                                    .when_some(summary, |menu, text| {
                                        menu.child(
                                            div()
                                                .id("db-conn-menu-copy")
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(px(5.))
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                                .child(
                                                    Icon::Copy
                                                        .render(13.)
                                                        .text_color(rgb(p.text_muted)),
                                                )
                                                .child("复制连接概要")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.connection_menu = None;
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(text.clone()),
                                                    );
                                                    this.push_toast(
                                                        "已复制连接概要",
                                                        ToastKind::Success,
                                                        cx,
                                                    );
                                                    cx.notify();
                                                })),
                                        )
                                    })
                                    .child(div().my_1().h(px(1.)).bg(rgb(p.border)))
                                    .child(
                                        div()
                                            .id("db-conn-menu-new")
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .child(Icon::Plus.render(13.).text_color(rgb(p.text_muted)))
                                            .child("新建连接")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.connection_menu = None;
                                                this.open_new_connection(DbKind::Sqlite, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("db-conn-menu-delete")
                                            .debug_selector(|| "db-delete-connection".into())
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .text_color(rgb(0xd9342b))
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .child(Icon::Trash.render(13.).text_color(rgb(0xd9342b)))
                                            .child("删除当前连接")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.connection_menu = None;
                                                this.request_delete_connection(conn_id, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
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
                    } else {
                        this.sidebar_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_y, start_h)) = this.query_split_resize {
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
                    if this.sidebar_resize.take().is_some() {
                        this.persist();
                    }
                    this.query_split_resize = None;
                }),
            )
            .child(main)
            .children(dialog)
            .children(delete_confirm_dialog)
            .children(connection_menu_overlay)
            .children(cell_menu_overlay)
            .children(cell_detail_dialog)
            .children(self.render_cell_editor(cx))
            .child(self.toasts.clone())
    }
}

