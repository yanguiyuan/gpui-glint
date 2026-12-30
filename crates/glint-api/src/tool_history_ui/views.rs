use super::*;

impl ToolHistorySidebar {
    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = self.theme(cx).tokens();
        let filters = [(0, "全部"), (1, "成功"), (2, "失败")];
        let show_group_select = self.config.group_by != WebSidebarGroupBy::None;

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2p5()
            .border_b_1()
            .border_color(rgb(tokens.border_subtle))
            .bg(rgb(tokens.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(Icon::Clock.render(14.).text_color(rgb(tokens.accent)))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(tokens.text))
                                    .child(SharedString::from(self.config.title.clone())),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(999.))
                                    .bg(rgb(tokens.surface_subtle))
                                    .text_size(px(10.5))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(format!("{}", self.total)),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "立即同步并刷新")
                            .plain()
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh(true, cx);
                            })),
                    ),
            )
            .when(show_group_select, |col| {
                col.child(div().w_full().min_w_0().child(self.group_select.clone()))
            })
            .child(self.search.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(filters.into_iter().map(|(idx, label)| {
                        let active = self.status_filter == idx;
                        div()
                            .id(("web-sidebar-filter", idx))
                            .px_2p5()
                            .py(px(3.))
                            .rounded(px(999.))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .bg(rgb(if active {
                                tokens.accent_tint
                            } else {
                                tokens.surface_subtle
                            }))
                            .text_color(rgb(if active {
                                tokens.accent
                            } else {
                                tokens.text_muted
                            }))
                            .hover(|s| s.bg(rgb(tokens.surface_hover)))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.status_filter != idx {
                                    this.status_filter = idx;
                                    this.refresh(false, cx);
                                    cx.notify();
                                }
                            }))
                    })),
            )
    }

    fn render_inline_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme(cx).tokens();
        let Some(record) = self.selected.as_ref() else {
            return div()
                .px_3()
                .py_3()
                .border_t_1()
                .border_color(rgb(tokens.border_subtle))
                .text_size(px(11.5))
                .text_color(rgb(tokens.text_muted))
                .child(match &self.detail_error {
                    Some(error) => format!("加载详情失败：{error}"),
                    None => "正在加载详情…".to_owned(),
                })
                .into_any_element();
        };

        let tabs = [(0, "结果"), (1, "参数"), (2, "元信息")];
        let copy_payload = if self.detail_tab == 0 {
            self.preview
                .as_ref()
                .and_then(|p| p.copy_text())
                .map(str::to_owned)
                .unwrap_or_else(|| serde_json::to_string_pretty(&record.result).unwrap_or_default())
        } else {
            self.detail_raw.read(cx).content().to_string()
        };

        let body = if self.detail_tab == 0
            && let Some(preview) = &self.preview
        {
            preview.render_embedded(self.theme(cx)).into_any_element()
        } else {
            div()
                .size_full()
                .min_h_0()
                .child(self.detail_raw.clone())
                .into_any_element()
        };

        div()
            .flex_shrink_0()
            .rounded_b(px(7.))
            .border_t_1()
            .border_color(rgb(tokens.border_subtle))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .px_2p5()
                    .py_1p5()
                    .border_b_1()
                    .border_color(rgb(tokens.border_subtle))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(tabs.into_iter().map(|(idx, label)| {
                                let active = self.detail_tab == idx;
                                div()
                                    .id(("web-sidebar-detail-tab", idx))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .bg(rgb(if active {
                                        tokens.accent_tint
                                    } else {
                                        tokens.surface
                                    }))
                                    .text_color(rgb(if active {
                                        tokens.accent
                                    } else {
                                        tokens.text_muted
                                    }))
                                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.detail_tab != idx {
                                            this.detail_tab = idx;
                                            this.sync_detail_raw(cx);
                                            cx.notify();
                                        }
                                    }))
                            })),
                    )
                    .child(
                        IconButton::new(Icon::Copy, "复制当前内容")
                            .plain()
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_payload.clone(),
                                ));
                            })),
                    ),
            )
            .child(
                div()
                    .h(px(260.))
                    .min_h_0()
                    .p_2()
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme(cx).tokens();
        if let Some(err) = &self.error {
            return div()
                .flex_1()
                .min_h_0()
                .p_3()
                .text_size(px(12.))
                .text_color(rgb(tokens.danger))
                .child(SharedString::from(format!("加载失败：{err}")))
                .into_any_element();
        }

        let rows = self.visible_rows();
        if rows.len() == 0 {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_size(px(12.))
                .text_color(rgb(tokens.text_muted))
                .child(if self.refresh_task.is_loading() {
                    "正在加载调用记录…"
                } else {
                    "暂无匹配的调用记录"
                })
                .into_any_element();
        }

        let mut list = div()
            .id("web-tool-history-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2();

        for row in rows {
            let row_id = row.id;
            let is_expanded = self.expanded_call_id == Some(row_id);
            let dot_color = if row.success {
                tokens.success
            } else {
                tokens.danger
            };
            let preview_line = if row.arg_preview.is_empty() {
                row.client.clone()
            } else {
                row.arg_preview.clone()
            };

            let header = div()
                .id(("web-sidebar-call", row_id as usize))
                .px_2p5()
                .py_2()
                .cursor_pointer()
                .when(is_expanded, |el| {
                    el.rounded_t(px(7.)).bg(rgb(tokens.accent_tint))
                })
                .when(!is_expanded, |el| el.rounded(px(7.)))
                .hover(|s| {
                    s.bg(rgb(if is_expanded {
                        tokens.accent_tint
                    } else {
                        tokens.surface_hover
                    }))
                })
                .flex()
                .flex_col()
                .gap_0p5()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_call(row_id, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .child(
                                    (if is_expanded {
                                        Icon::ChevronDown
                                    } else {
                                        Icon::ChevronRight
                                    })
                                    .render(11.)
                                    .text_color(rgb(tokens.text_muted)),
                                )
                                .child(
                                    div()
                                        .w(px(6.))
                                        .h(px(6.))
                                        .rounded(px(999.))
                                        .flex_shrink_0()
                                        .bg(rgb(dot_color)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(tokens.text))
                                        .child(SharedString::from(row.tool.clone())),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .text_color(rgb(tokens.text_muted))
                                .child(format!("{} · {} ms", row.time(), row.duration_ms)),
                        ),
                )
                .when(!preview_line.is_empty(), |item| {
                    item.child(
                        div()
                            .pl(px(22.))
                            .truncate()
                            .font_family("Menlo")
                            .text_size(px(10.5))
                            .text_color(rgb(tokens.text_muted))
                            .child(SharedString::from(preview_line)),
                    )
                });

            let mut card = RoundedCard::new()
                .theme(self.theme(cx))
                .radius(8.)
                .bg(tokens.surface)
                .outer_bg(tokens.canvas)
                .border_color(if is_expanded {
                    tokens.accent
                } else {
                    tokens.border_subtle
                })
                .child(header);

            if is_expanded {
                card = card.child(self.render_inline_detail(cx));
            }

            list = list.child(card);
        }

        list.into_any_element()
    }
}

impl Render for ToolHistorySidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme(cx).tokens();
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(tokens.canvas))
            .child(self.render_header(cx))
            .child(self.render_list(cx))
    }
}
