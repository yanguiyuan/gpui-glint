use super::{McpHistoryEvent, McpHistoryView};
use crate::{mcp, tab_button};
use gpui::{ClipboardItem, Context, FontWeight, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Icon, IconButton, SegmentOption, SegmentedControl};

impl McpHistoryView {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let show_source_badge =
            self.selected_source.is_none() && !self.sources.is_empty();
        let mut list = div()
            .id("mcp-history-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3();
        let mut day = String::new();
        for row in &self.rows {
            let date = row.date();
            if day != date {
                day = date.clone();
                let count = self
                    .rows
                    .iter()
                    .filter(|row| row.date() == date)
                    .count();
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .pt_4()
                        .pb_2()
                        .debug_selector(move || format!("mcp-history-day-{date}").into())
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .font_weight(FontWeight::MEDIUM)
                        .child(day.clone())
                        .child(div().flex_1())
                        .child(format!("{count} 次")),
                );
            }
            let selected = self
                .selected
                .as_ref()
                .is_some_and(|record| record.summary.id == row.id);
            let id = row.id;
            let color = self.theme(cx).color(if row.success { 0x24864c } else { 0xd9342b });
            let source_badge = show_source_badge.then(|| self.source_display_name(&row.source_id));
            list = list.child(
                div()
                    .id(("mcp-history-call", id as u64))
                    .debug_selector(move || format!("mcp-history-call-{id}").into())
                    .px_2()
                    .py_2()
                    .mb_1()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(p.accent_tint)))
                    .hover(|s| s.bg(rgb(p.panel)))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(rgb(color)).text_size(px(10.)).child("●"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family("Menlo")
                                    .text_size(px(11.))
                                    .child(
                                        row.tool
                                            .strip_prefix("glint_")
                                            .unwrap_or(&row.tool)
                                            .to_owned(),
                                    ),
                            )
                            .when_some(source_badge, |title_row, badge| {
                                title_row.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(9.))
                                        .text_color(rgb(p.text_muted))
                                        .child(badge),
                                )
                            }),
                    )
                    .when(!row.arg_preview.is_empty(), |item| {
                        item.child(
                            div()
                                .pl(px(15.))
                                .min_w_0()
                                .truncate()
                                .font_family("Menlo")
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(row.arg_preview.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pl(px(15.))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(row.time())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(row.client.clone()),
                            )
                            .child(format!("{} ms", row.duration_ms)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_mcp_history(id, cx))),
            );
        }
        if self.rows.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_4()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(
                        if self.search.read(cx).value().is_empty()
                            && self.filter == 0
                        {
                            "暂无调用记录"
                        } else {
                            "没有匹配的调用"
                        },
                    ),
            );
        }
        let owner = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .pt_4()
                    .pb_3()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("调用历史")
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!("{} 次", self.total)),
                            )
                            .child(
                                IconButton::new(Icon::Database, "管理数据源")
                                    .plain()
                                    .theme(self.theme(cx))
                                    .render()
                                    .size(px(24.))
                                    .debug_selector(|| "mcp-history-manage-sources".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_tool_sources_dialog(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .debug_selector(|| "mcp-history-source-filter".into())
                            .child(self.source_filter.clone()),
                    )
                    .child(self.search.clone())
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("全部"),
                            SegmentOption::new("成功"),
                            SegmentOption::new("失败"),
                        ])
                        .id("mcp-history-outcome")
                        .selected(self.filter)
                        .theme(self.theme(cx))
                        .on_change(move |index, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.filter = index;
                                this.before = None;
                                this.pages.clear();
                                this.reload_history(cx);
                            });
                        })
                        .render(),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("上一页")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .when(self.pages.is_empty(), |b| b.disabled())
                            .render()
                            .debug_selector(|| "mcp-history-previous".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(before) = this.pages.pop() {
                                    this.before = before;
                                    this.reload_history(cx);
                                }
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .text_center()
                            .child(format!("第 {} 页", self.pages.len() + 1)),
                    )
                    .child(
                        Button::new("下一页")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .when(!self.has_more, |b| b.disabled())
                            .render()
                            .debug_selector(|| "mcp-history-next".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.has_more {
                                    let before = this.rows.last().map(|row| row.id);
                                    this.pages.push(this.before);
                                    this.before = before;
                                    this.reload_history(cx);
                                }
                            })),
                    ),
            )
    }

    pub(crate) fn render_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let connected = self.host_status.connected;
        let enabled_external = self
            .sources
            .iter()
            .filter(|s| s.enabled)
            .count();
        let status_text = if self.syncing {
            "● 同步中…".to_owned()
        } else if enabled_external > 0 {
            format!(
                "{} · {} 个外部数据源",
                if connected { "● 已就绪" } else { "○ MCP 未启动" },
                enabled_external
            )
        } else if connected {
            "● 已就绪".to_owned()
        } else {
            "○ 未启动".to_owned()
        };
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.surface))
            .debug_selector(|| "mcp-history-workspace".into())
            .child(
                div()
                    .flex_shrink_0()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Agent 调用历史"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("按日期聚合查看内置 MCP 与外部数据源的 agent 工具调用"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(status_text),
                    )
                    .child(
                        Button::new("数据源")
                            .icon(Icon::Database)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector(|| "mcp-history-sources-button".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_tool_sources_dialog(cx);
                            })),
                    )
                    .child(
                        Button::new("刷新")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sync_enabled_tool_sources(cx);
                                this.reload_history(cx);
                            })),
                    )
                    .child(
                        Button::new("复制连接配置")
                            .icon(Icon::Copy)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Regular)
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector(|| "mcp-history-copy-config".into())
                            .on_click(cx.listener(|_this, _, _, cx| {
                                match mcp::configuration() {
                                    Ok(config) => {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            serde_json::to_string_pretty(&config).unwrap(),
                                        ));
                                        cx.emit(McpHistoryEvent::Notice("已复制 MCP 连接配置".into()));
                                    }
                                    Err(error) => cx.emit(McpHistoryEvent::Notice(error)),
                                };
                                cx.notify();
                            })),
                    ),
            )
            .when_some(
                self.host_status
                    .server_error
                    .as_ref()
                    .or(self.error.as_ref())
                    .cloned(),
                |s, error| {
                    s.child(
                        div()
                            .px_5()
                            .py_2()
                            .text_size(px(11.))
                            .text_color(rgb(self.theme(cx).tokens().danger))
                            .child(format!("数据源提示：{error}")),
                    )
                },
            );
        if let Some(record) = &self.selected {
            let summary = &record.summary;
            let source_name = self.source_display_name(&summary.source_id);
            let has_error = record.error.is_some();
            let has_meta = record.meta.is_some();
            body = body
                .child(
                    div()
                        .px_5()
                        .py_3()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family("Menlo")
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(summary.tool.clone()),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child(source_name),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(self.theme(cx).color(if summary.success {
                                            0x24864c
                                        } else {
                                            0xd9342b
                                        })))
                                        .child(if summary.success { "成功" } else { "失败" }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(summary.timestamp())
                                .child(summary.client.clone())
                                .child(format!("{} ms", summary.duration_ms))
                                .child(format!("请求 {}", summary.rpc_id))
                                .when(!summary.turn_id.is_empty(), |meta| {
                                    meta.child(format!("Turn {}", summary.turn_id))
                                })
                                .when(!summary.session_id.is_empty(), |meta| {
                                    meta.child(format!("会话 {}", summary.session_id))
                                })
                                .when(!summary.workspace.is_empty(), |meta| {
                                    meta.child(summary.workspace.clone())
                                }),
                        ),
                )
                .child(
                    div()
                        .h(px(40.))
                        .flex_shrink_0()
                        .px_5()
                        .flex()
                        .items_center()
                        .gap_5()
                        .child(
                            tab_button("参数", self.tab == 0, self.theme(cx))
                                .debug_selector(|| "mcp-history-arguments-tab".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tab = 0;
                                    this.sync_mcp_history_detail(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            tab_button("结果", self.tab == 1, self.theme(cx))
                                .debug_selector(|| "mcp-history-result-tab".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tab = 1;
                                    this.sync_mcp_history_detail(cx);
                                    cx.notify();
                                })),
                        )
                        .when(has_error, |tabs| {
                            tabs.child(
                                tab_button("错误", self.tab == 2, self.theme(cx))
                                    .debug_selector(|| "mcp-history-error-tab".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.tab = 2;
                                        this.sync_mcp_history_detail(cx);
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(has_meta, |tabs| {
                            tabs.child(
                                tab_button("元信息", self.tab == 3, self.theme(cx))
                                    .debug_selector(|| "mcp-history-meta-tab".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.tab = 3;
                                        this.sync_mcp_history_detail(cx);
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when_some(
                            (self.tab == 1)
                                .then(|| {
                                    self.preview
                                        .as_ref()
                                        .and_then(|p| p.copy_text())
                                        .map(ToOwned::to_owned)
                                })
                                .flatten(),
                            |tabs, copy_text| {
                                tabs.child(
                                    Button::new("复制文本")
                                        .icon(Icon::Copy)
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .debug_selector(|| "mcp-history-copy-preview-text".into())
                                        .on_click(cx.listener(move |_this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_text.clone(),
                                            ));
                                            cx.emit(McpHistoryEvent::Notice("已复制文本内容".into()));
                                            cx.notify();
                                        })),
                                )
                            },
                        )
                        .when(
                            self.tab == 1 && self.preview.is_some(),
                            |tabs| {
                                let owner = cx.entity().downgrade();
                                tabs.child(
                                    SegmentedControl::new([
                                        SegmentOption::new("预览"),
                                        SegmentOption::new("JSON"),
                                    ])
                                    .id("mcp-history-result-mode")
                                    .compact()
                                    .selected(if self.preview_mode { 0 } else { 1 })
                                    .theme(self.theme(cx))
                                    .on_change(move |index, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.preview_mode = index == 0;
                                            cx.notify();
                                        });
                                    })
                                    .render(),
                                )
                            },
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child("密钥字段已隐藏"),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .px_5()
                        .pb_4()
                        .child(
                            if self.tab == 1
                                && self.preview_mode
                                && let Some(preview) = &self.preview
                            {
                                {
                                    let weak = cx.entity().downgrade();
                                    preview
                                        .render_with_copy(self.theme(cx), move |value, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(value));
                                            let _ = weak.update(cx, |_, cx| {
                                                cx.emit(McpHistoryEvent::Notice("已复制字段值".into()));
                                            });
                                        })
                                        .into_any_element()
                                }
                            } else {
                                self.detail.clone().into_any_element()
                            },
                        ),
                );
        } else {
            body = body.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Workflow.render(30.))
                    .child(div().text_size(px(14.)).text_color(rgb(p.text)).child(
                        if self.total == 0 {
                            "还没有工具调用记录"
                        } else {
                            "选择一条调用查看详情"
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .child("内置 MCP 调用或配置的外部数据源（如 DevSpace / JSONL）会聚合显示在这里"),
                    ),
            );
        }
        body
    }

}
