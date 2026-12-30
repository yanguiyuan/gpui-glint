use super::{TableTabEvent, TableTabView, TableViewMode, search_input};
use crate::link_graph::field_label;
use gpui::{Context, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Icon, IconButton, PaginationBar, SegmentOption,
    SegmentedControl,
};
use gpui_glint::theme::active_theme;

impl TableTabView {
    fn render_link_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let theme = active_theme(cx);
        let header = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(theme.palette().text_muted));
        let label = div().flex_1().min_w_0().truncate();
        if let Some(start) = &self.link_start {
            return Some(
                header
                    .child(
                        Button::new("取消关联设置")
                            .theme(theme)
                            .size(ButtonSize::Small)
                            .render()
                            .flex_shrink_0()
                            .debug_selector(|| "db-link-cancel".into())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(TableTabEvent::CancelLink);
                            })),
                    )
                    .child(label.child(format!("右键选择目标字段  ·  {}", field_label(start)))),
            );
        }
        let prev = self.prev_table.as_ref()?;
        let status = if self.applied_filter.exact {
            "精确匹配  ·  "
        } else {
            ""
        };
        Some(
            header
                .child(
                    Button::new("返回")
                        .theme(theme)
                        .size(ButtonSize::Small)
                        .render()
                        .flex_shrink_0()
                        .debug_selector(|| "db-link-back".into())
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(TableTabEvent::NavigateBack);
                        })),
                )
                .child(label.child(format!("{status}来自 {prev}"))),
        )
    }
}

impl Render for TableTabView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let p = theme.palette();
        let header_border = if theme.uses_floating_islands() {
            theme.tokens().border_subtle
        } else {
            p.border
        };

        let weak_tab = cx.entity().downgrade();
        let mode_index = if self.view_mode == TableViewMode::Structure {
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
        .theme(theme)
        .on_change(move |idx, _, cx| {
            let mode = if idx == 1 {
                TableViewMode::Structure
            } else {
                TableViewMode::Data
            };
            let _ = weak_tab.update(cx, |this, cx| this.set_view_mode(mode, cx));
        });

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

        if self.view_mode == TableViewMode::Data {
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
                        .child(search_input(&self.row_search, theme))
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                            if this.row_search.read(cx).is_composing() {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "enter" => this.search_rows(false, cx),
                                "escape" => this.search_rows(true, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        })),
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
                            .theme(theme)
                            .render()
                            .debug_selector(|| "db-apply-filter".into())
                            .on_click(cx.listener(|this, _, _, cx| this.search_rows(false, cx))),
                    ),
                )
                .when(!split, |bar| {
                    bar.child(
                        div().flex_shrink_0().child(
                            Button::new("重置")
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| this.search_rows(true, cx))),
                        ),
                    )
                })
                .when(split && has_filter, |bar| {
                    bar.child(
                        IconButton::new(Icon::Close, "重置筛选")
                            .plain()
                            .theme(theme)
                            .render()
                            .id("db-reset-filter")
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, _, cx| this.search_rows(true, cx))),
                    )
                })
                .child(
                    IconButton::new(Icon::Refresh, "刷新当前表")
                        .plain()
                        .theme(theme)
                        .render()
                        .id("db-refresh-active-table")
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                )
                .when(has_rows, |bar| {
                    bar.child(
                        IconButton::new(Icon::Download, "复制当前页 CSV")
                            .plain()
                            .theme(theme)
                            .render()
                            .id("db-export-csv")
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, _, cx| this.copy_csv(cx))),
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
                        .child(search_input(&self.structure_search, theme))
                        .on_key_down(cx.listener(move |_, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" && !input.read(cx).is_composing() {
                                input.update(cx, |e, cx| e.set_value("", cx));
                                cx.stop_propagation();
                            }
                        })),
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
                        .theme(theme)
                        .render()
                        .id("db-refresh-structure")
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                );
        }

        let mut content = div().flex_1().min_h_0().size_full().flex().flex_col().child(toolbar);
        if let Some(link_banner) = self.render_link_banner(cx) {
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

        if self.view_mode == TableViewMode::Data {
            if let Some(table) = &self.browse_table {
                content = content.child(div().flex_1().min_h_0().child(table.clone()));
                if let Some(res) = &self.browse_result {
                    let weak = cx.entity().downgrade();
                    let weak_size = cx.entity().downgrade();
                    content = content.child(
                        PaginationBar::new(self.browse_page, self.browse_page_size, res.rows.len())
                            .total_items(res.total_rows)
                            .compact(self.host_split_pane)
                            .theme(theme)
                            .on_page_change(move |next_page, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.browse_page = next_page;
                                    this.reload(cx);
                                });
                            })
                            .on_page_size_change(move |next_size, _, cx| {
                                let _ = weak_size.update(cx, |this, cx| {
                                    this.browse_page_size = next_size;
                                    this.browse_page = 1;
                                    this.reload(cx);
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
                        .child(if self.load.is_loading() {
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

        content
    }
}
