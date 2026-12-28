use super::super::*;
use crate::tool_sources::SourceDriver;

impl Workbench {
    pub(crate) fn tool_sources_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.mcp_history.show_sources_dialog {
            return None;
        }
        let p = self.theme.palette();
        let editing = self.mcp_history.editing_source_id.is_some();
        let selected_driver = self
            .mcp_history
            .source_driver
            .read(cx)
            .value()
            .map(|v| SourceDriver::parse(v.as_ref()))
            .unwrap_or(SourceDriver::DevSpaceSqlite);

        let mut source_list = div().flex().flex_col().gap_2().child(
            div()
                .px_3()
                .py_2p5()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface_subtle))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child("Glint MCP"),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.panel))
                                        .text_size(px(9.))
                                        .text_color(rgb(p.text_muted))
                                        .child("内置"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child("Glint API 本地 MCP 服务实时写入当前工作区"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(if self.mcp_history.server.is_some() {
                            "运行中"
                        } else {
                            "未启动"
                        }),
                ),
        );

        for source in &self.mcp_history.sources {
            let source_clone = source.clone();
            let toggle_id = source.id.clone();
            let sync_id = source.id.clone();
            let delete_id = source.id.clone();
            let owner = cx.entity().downgrade();
            let status_hint = if let Some(err) = &source.last_error {
                format!("同步异常：{err}")
            } else if let Some(ts) = source.last_sync_at_ms {
                let summary = mcp_history::Summary {
                    id: 0,
                    started_at_ms: ts,
                    client: String::new(),
                    rpc_id: String::new(),
                    tool: String::new(),
                    duration_ms: 0,
                    success: true,
                    source_id: String::new(),
                    external_id: String::new(),
                    workspace: String::new(),
                    session_id: String::new(),
                    turn_id: String::new(),
                    arg_preview: String::new(),
                };
                format!(
                    "上次同步 {} · 间隔 {}s",
                    summary.time(),
                    source.config.poll_interval_secs
                )
            } else {
                format!("尚未同步 · 间隔 {}s", source.config.poll_interval_secs)
            };
            let has_err = source.last_error.is_some();
            source_list = source_list.child(
                div()
                    .px_3()
                    .py_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if self.mcp_history.editing_source_id.as_deref()
                        == Some(source.id.as_str())
                    {
                        p.accent
                    } else {
                        p.border
                    }))
                    .bg(rgb(p.surface))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(source.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgb(p.surface_subtle))
                                            .text_size(px(9.))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!(
                                                "{} · {}",
                                                source.mode.label(),
                                                source.driver.short_label()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(source.config.path.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(if has_err {
                                        self.theme.tokens().danger
                                    } else {
                                        p.text_muted
                                    }))
                                    .truncate()
                                    .child(status_hint),
                            ),
                    )
                    .child(
                        Switch::new("")
                            .checked(source.enabled)
                            .theme(self.theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.toggle_tool_source(&toggle_id, enabled, cx);
                                });
                            })
                            .render(),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "立即同步")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.sync_single_tool_source(&sync_id, cx);
                            })),
                    )
                    .child(
                        IconButton::new(Icon::Pencil, "编辑数据源")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_tool_source(&source_clone, cx);
                            })),
                    )
                    .child(
                        IconButton::new(Icon::Trash, "删除数据源")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_tool_source(&delete_id, cx);
                            })),
                    ),
            );
        }

        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .debug_selector(|| "tool-sources-dialog".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("调用历史数据源"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("配置外部工具的拉取数据源（DevSpace SQLite / JSONL），增量同步并统一脱敏展示"),
                            ),
                    ),
            )
            .child(
                div()
                    .max_h(px(210.))
                    .id("tool-sources-list-scroll")
                    .overflow_y_scroll()
                    .child(source_list),
            )
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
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
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if editing {
                                        "编辑数据源"
                                    } else {
                                        "添加拉取数据源"
                                    }),
                            )
                            .when(editing, |row| {
                                row.child(
                                    Button::new("取消编辑")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_tool_source_form(cx);
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child("数据源名称"),
                                    )
                                    .child(self.mcp_history.source_name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child("驱动类型（拉取模式）"),
                                    )
                                    .child(self.mcp_history.source_driver.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child(match selected_driver {
                                                SourceDriver::DevSpaceSqlite => {
                                                    "DevSpace SQLite 文件路径（只读 WAL 访问）"
                                                }
                                                SourceDriver::JsonlFile => "JSONL 日志文件路径",
                                            }),
                                    )
                                    .when(selected_driver == SourceDriver::DevSpaceSqlite, |row| {
                                        row.child(
                                            Button::new("填入默认路径")
                                                .kind(ButtonKind::Plain)
                                                .size(ButtonSize::Mini)
                                                .theme(self.theme)
                                                .render()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let default_path =
                                                        tool_sources::default_devspace_db_path();
                                                    if this
                                                        .mcp_history
                                                        .source_name
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .is_empty()
                                                    {
                                                        this.mcp_history.source_name.update(
                                                            cx,
                                                            |e, cx| e.set_value("DevSpace", cx),
                                                        );
                                                    }
                                                    this.mcp_history.source_path.update(
                                                        cx,
                                                        |e, cx| e.set_value(default_path, cx),
                                                    );
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .child(self.mcp_history.source_path.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("轮询间隔（秒）"),
                            )
                            .child(div().w(px(80.)).child(self.mcp_history.source_interval.clone()))
                            .child(div().flex_1())
                            .child(
                                Button::new("测试连接")
                                    .kind(ButtonKind::Gray)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "tool-source-test".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.test_tool_source_form(cx);
                                    })),
                            )
                            .child(
                                Button::new(if editing { "保存修改" } else { "添加并同步" })
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "tool-source-save".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_tool_source_form(cx);
                                    })),
                            ),
                    )
                    .when_some(self.mcp_history.source_message.clone(), |form, (ok, msg)| {
                        form.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(self.theme.color(if ok {
                                    0x24864c
                                } else {
                                    0xd9342b
                                })))
                                .child(msg),
                        )
                    }),
            );

        Some(
            Dialog::new("tool-sources-dialog", content)
                .focus_handles([
                    self.mcp_history.source_name.read(cx).focus_handle(cx),
                    self.mcp_history.source_path.read(cx).focus_handle(cx),
                    self.mcp_history.source_interval.read(cx).focus_handle(cx),
                ])
                .theme(self.theme)
                .width(560.)
                .on_close(cx.listener(|this, _, window, cx| {
                    this.mcp_history.show_sources_dialog = false;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .render(),
        )
    }
}
