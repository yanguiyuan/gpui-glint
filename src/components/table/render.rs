use super::*;

impl Render for DataTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        if self
            .last_theme
            .replace(theme)
            .is_some_and(|prev| prev != theme)
        {
            self.row_list.remeasure();
            self.list_width.set(px(-1.));
        }
        let palette = theme.palette();
        let width = self.columns.iter().map(|column| column.width).sum::<f32>()
            + if self.document { 0. } else { 80. };
        let outer_radius = if self.document { 10. } else { 12. };
        let inner_radius = if self.embedded { 0. } else { outer_radius - 1. };
        let mut header = div()
            .debug_selector(|| "table-header".into())
            .h(px(if self.compact { 28. } else { 35. }))
            .flex()
            .flex_shrink_0()
            .rounded_t(px(inner_radius))
            .bg(rgb(palette.surface_subtle))
            .border_b_1()
            .border_color(rgb(palette.border))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme.tokens().text_muted));
        for (index, column) in self.columns.iter().enumerate() {
            let mut cell = column
                .container(self.compact)
                .h_full()
                .overflow_hidden()
                .debug_selector(move || format!("table-header-cell-{index}"));
            if let Some(control) = &column.control {
                cell = cell.child(control.clone());
            } else {
                cell = cell.child(div().min_w_0().truncate().child(column.label.clone()));
            }
            if column.sortable {
                let mut sortable = cell
                    .id(("table-sort", index))
                    .focusable()
                    .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                            cx.stop_propagation();
                            this.sort_column(index, cx);
                        }
                    }))
                    .cursor_pointer()
                    .gap(px(4.))
                    .hover(move |style| style.text_color(rgb(theme.tokens().accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sort_column(index, cx);
                    }));
                sortable = sortable.child(
                    if self.sort == Some((index, false)) {
                        Icon::ArrowUp
                    } else if self.sort == Some((index, true)) {
                        Icon::ArrowDown
                    } else {
                        Icon::Sort
                    }
                    .render(10.),
                );
                header = header.child(sortable);
            } else {
                cell = cell.cursor_default();
                header = header.child(cell);
            }
        }
        if !self.document {
            header = header.child(
                div()
                    .w(px(80.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child("操作"),
            );
        }
        let visible = if let Some(rows) = &self.page_cache {
            rows.clone()
        } else {
            let rows = Rc::new(
                self.order()
                    .iter()
                    .copied()
                    .skip(self.page.saturating_mul(self.page_size))
                    .take(self.page_size)
                    .collect::<Vec<_>>(),
            );
            self.page_cache = Some(rows.clone());
            rows
        };
        let item_count = visible.len().max(1);
        let mut body = div()
            .id("table-body-scroll")
            .debug_selector(|| "table-body-scroll".into())
            .w_full()
            .min_h_0()
            .flex()
            .flex_col();
        if visible.is_empty() && self.fill_height {
            body = body.flex_1().child(self.render_empty(theme));
        } else if self.max_height.is_some() || self.fill_height {
            self.sync_list(&visible, item_count, cx);
            if self.pending_focus.is_some() {
                self.row_list.scroll_to_end();
            }
            let state = self.row_list.clone();
            let last_width = self.list_width.clone();
            let row_height = px(if self.compact { 34. } else { 53. });
            body = body
                .flex_1()
                .relative()
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(
                    gpui::list(
                        self.row_list.clone(),
                        cx.processor(move |this, position, _, cx| {
                            this.render_item(position, &visible, cx)
                        }),
                    )
                    .with_sizing_behavior(gpui::ListSizingBehavior::Infer)
                    .size_full()
                    .min_h_0(),
                )
                .child(
                    gpui::canvas(
                        move |_, _, _| {
                            let width = state.viewport_bounds().size.width;
                            if last_width.replace(width) != width {
                                // GPUI clears all size hints on the initial layout and width
                                // changes. Restore estimates after prepaint so a large wheel
                                // gesture can reach rows that have not been measured yet.
                                let measured_height = state
                                    .bounds_for_item(state.logical_scroll_top().item_ix)
                                    .map_or(row_height, |bounds| bounds.size.height);
                                state
                                    .clone()
                                    .with_uniform_item_height(measured_height.max(row_height));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(self.render_scrollbar(theme));
        } else {
            for position in 0..item_count {
                body = body.child(self.render_item(position, &visible, cx));
            }
        }
        if let Some(id) = self.pending_focus.take() {
            let focus = self
                .rows
                .iter()
                .find(|row| row.id == id)
                .and_then(|row| row.focus.clone())
                .or_else(|| self.row_focus.get(&id).cloned());
            if let Some(focus) = focus {
                window.focus(&focus, cx);
            }
        }
        let mut pager = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface_subtle));
        for link in page_links(self.page, self.page_count()) {
            if let Some(page) = link {
                let active = page == self.page;
                pager = pager.child(
                    div()
                        .id(("table-page", page))
                        .focusable()
                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                                cx.stop_propagation();
                                this.change_page(page, cx);
                            }
                        }))
                        .min_w(px(28.))
                        .h(px(24.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if active {
                            rgb(palette.surface)
                        } else {
                            rgba(0xffffff00)
                        })
                        .text_color(rgb(palette.text))
                        .cursor_pointer()
                        .hover(move |style| {
                            style.bg(if theme.is_dark() {
                                rgb(theme.palette().surface_subtle)
                            } else {
                                rgba(0xffffffbb)
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.change_page(page, cx)))
                        .child((page + 1).to_string()),
                );
            } else {
                pager = pager.child(div().w(px(28.)).text_center().child("…"));
            }
        }
        let footer = div()
            .debug_selector(|| "table-footer".into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(rgb(theme.tokens().border_subtle))
            .text_size(px(12.))
            .text_color(rgb(theme.tokens().text_muted))
            .child(format!(
                "共 {} 项 · 已选 {} 项",
                self.rows.len(),
                self.selected.len()
            ))
            .child(div().flex_1())
            .child(pager);
        div()
            .id("glass-data-table")
            .debug_selector(|| "data-table".into())
            .w_full()
            .min_w_0()
            .when(self.fill_height, |table| table.flex_1().h_full().min_h_0())
            .when_some(self.max_height, |table, height| table.max_h(px(height)))
            .when(!self.fill_height, |table| table.flex_shrink_0())
            .relative()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .tab_index(0)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if !this.document {
                    this.keyboard(&event.keystroke.key, cx);
                }
            }))
            .overflow_hidden()
            .when(!self.embedded, |table| {
                table
                    .rounded(px(outer_radius))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .shadow_sm()
            })
            .bg(rgb(if self.document {
                palette.panel
            } else {
                palette.surface
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .when(self.fill_height || self.max_height.is_some(), |d| {
                        d.flex_1().min_h_0()
                    })
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("table-horizontal-scroll")
                            .track_scroll(&self.horizontal_scroll)
                            .flex()
                            .flex_col()
                            .w_full()
                            .min_w_0()
                            .min_h_0()
                            .when(self.fill_height || self.max_height.is_some(), |d| {
                                d.flex_1()
                            })
                            .overflow_x_scroll()
                            .rounded_t(px(inner_radius))
                            .child(
                                div()
                                    .w_full()
                                    .min_w(px(if self.document {
                                        width
                                    } else {
                                        width.max(660.)
                                    }))
                                    .min_h_0()
                                    .when(self.fill_height || self.max_height.is_some(), |d| {
                                        d.flex_1()
                                    })
                                    .flex()
                                    .flex_col()
                                    .child(header)
                                    .child(body),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(12.))
                            .child(
                                crate::components::Scrollbar::horizontal(
                                    &self.horizontal_scroll,
                                    &self.horizontal_scrollbar_drag,
                                )
                                .theme(theme)
                                .render(),
                            ),
                    )
                    .child(table_wheel_guard(&self.horizontal_scroll)),
            )
            .children(self.add_row_label.as_ref().map(|_| self.render_add_row(cx)))
            .children((!self.document).then_some(footer))
    }
}

