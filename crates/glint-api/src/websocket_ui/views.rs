use super::*;

impl WebSocketView {
    fn render_detail_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let owner = cx.entity().downgrade();
        SegmentedControl::new([SegmentOption::new("原始事件"), SegmentOption::new("解密后")])
            .id("websocket-detail-tab")
            .selected(self.detail_tab)
            .theme(theme)
            .on_change(move |tab, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.menu = None;
                    this.detail_tab = tab;
                    cx.emit(WebSocketEvent::DetailTabChanged);
                    cx.notify();
                });
            })
            .render()
            .debug_selector(|| "websocket-detail-tab".into())
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let item = |label: &str, selector: &'static str| {
            let disabled = selector == "websocket-copy-payload"
                && (self.selected.is_none()
                    || (self.detail_tab == 1 && !matches!(self.decrypted, Some(Ok(_)))));
            let icon = match selector {
                "websocket-clear" => Icon::Trash,
                "websocket-decode-retry" => Icon::Refresh,
                _ => Icon::Copy,
            };
            MenuItem::new(selector, label.to_owned())
                .icon(icon)
                .disabled(disabled)
                .theme(theme)
                .render()
                .debug_selector(move || selector.into())
        };
        let separator = || div().my_1().h(px(1.)).bg(rgb(p.border));
        let content = {
            let copy_label = if self.detail_tab == 1 {
                "复制解密结果"
            } else if self
                .selected_event()
                .is_some_and(|event| event.kind == MessageKind::Binary)
            {
                "复制 Base64"
            } else {
                "复制原文"
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    item(copy_label, "websocket-copy-payload").on_click(cx.listener(
                        |this, _, _, cx| {
                            let text = if this.detail_tab == 1 {
                                match &this.decrypted {
                                    Some(Ok(text)) => Some(text.clone()),
                                    _ => None,
                                }
                            } else {
                                this.selected_event().map(|event| event.payload.clone())
                            };
                            if let Some(text) = text {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                let notice = if this.detail_tab == 1 {
                                    "已复制解密结果"
                                } else {
                                    "已复制事件原文"
                                };
                                cx.emit(WebSocketEvent::CopyNotice(notice.into()));
                            }
                            this.menu = None;
                            cx.notify();
                        },
                    )),
                )
                .when(self.detail_tab == 1, |menu| {
                    menu.child(separator()).child(
                        item("重新解密", "websocket-decode-retry").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.menu = None;
                                cx.emit(WebSocketEvent::RetryDecode);
                                cx.notify();
                            },
                        )),
                    )
                })
        }
        .child(separator())
        .child(
            item("清空消息", "websocket-clear").on_click(cx.listener(|this, _, _, cx| {
                this.clear_messages(cx);
                cx.emit(WebSocketEvent::ClearMessages);
            })),
        );
        let kind = WsMenu::Content;
        let open = self.menu == Some(kind);
        let owner = cx.entity().downgrade();
        DropdownMenu::new(
            "websocket-actions-menu",
            Button::new("操作")
                .disclosure(open)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Mini)
                .theme(theme)
                .render()
                .debug_selector(|| "websocket-content-trigger".into()),
            content.occlude(),
        )
        .open(open)
        .width(180.)
        .theme(theme)
        .on_open_change(move |open, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                // An outside click from the other menu must not close the newly opened one.
                if open {
                    this.menu = Some(kind);
                } else if this.menu == Some(kind) {
                    this.menu = None;
                }
                cx.notify();
            });
        })
        .render()
    }
}

impl Render for WebSocketView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let code_view = !self.raw && self.output.read(cx).json_valid() == Some(true);
        let selected = self.selected_event();
        let mut list = div()
            .id("websocket-event-list")
            .debug_selector(|| "websocket-event-list".into())
            .w(px(250.))
            .min_w(px(160.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .border_r_1()
            .border_color(rgb(p.border));
        for event in &self.log {
            let id = event.id;
            let active = self.selected == Some(id);
            let color = match event.kind {
                MessageKind::Received | MessageKind::Binary => p.accent,
                MessageKind::Error => 0xd9342b,
                _ => p.text_muted,
            };
            list = list.child(
                div()
                    .id(("websocket-event", id))
                    .debug_selector(move || format!("websocket-event-{id}"))
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .overflow_hidden()
                    .bg(rgb(if active { p.accent_tint } else { p.surface }))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.accent_tint)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(event.time.clone())
                            .child(div().text_color(rgb(color)).child(event.kind.label()))
                            .child(div().flex_1())
                            .child(format!("{} B", event.byte_len())),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(11.))
                            .child(event.title.as_ref().unwrap_or(&event.summary).clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.follow = false;
                        cx.emit(WebSocketEvent::SelectSyncRequested);
                        cx.notify();
                    })),
            );
        }
        div()
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_h(px(42.))
                    .py_1()
                    .flex_shrink_0()
                    .px_5()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child("WebSocket 消息")
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!(
                                "{} · {} 条",
                                if self.connected {
                                    "已连接"
                                } else if self.host.sending {
                                    "连接中 / 断开中"
                                } else {
                                    "未连接"
                                },
                                self.log.len()
                            )),
                    )
                    .child(div().flex_1())
                    .child(self.render_menu(cx))
                    .child(
                        Button::new("独立窗口")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "websocket-open-window".into())
                            .on_click(cx.listener(|_this, _, window, cx| {
                                let display_id = window.display(cx).map(|display| display.id());
                                cx.emit(WebSocketEvent::OpenWindow(display_id));
                            })),
                    )
                    .child(
                        Button::new("发送消息")
                            .when(!self.connected, |button| button.disabled())
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "websocket-send-message".into())
                            .on_click(cx.listener(|_this, _, _, cx| {
                                cx.emit(WebSocketEvent::SendMessage);
                            })),
                    ),
            )
            .child(if self.log.is_empty() {
                div()
                    .flex_1()
                    .px_5()
                    .py_4()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("连接后，收发事件会显示在这里。请求体可用于编辑待发送消息。")
            } else {
                div().flex_1().min_h_0().min_w_0().flex().child(list).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(38.))
                                .flex_shrink_0()
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .child(self.render_detail_tabs(cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(
                                            selected
                                                .map(|event| {
                                                    format!(
                                                        "{} · {} · {} B{}",
                                                        event.kind.label(),
                                                        event.time,
                                                        event.byte_len(),
                                                        if event.kind == MessageKind::Binary {
                                                            " · Base64"
                                                        } else {
                                                            ""
                                                        }
                                                    )
                                                })
                                                .unwrap_or_else(|| "选择事件查看消息体".into()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("websocket-event-detail")
                                .debug_selector(|| "websocket-event-detail".into())
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .when(!code_view, |body| {
                                    body.overflow_y_scroll().track_scroll(&self.detail_scroll)
                                })
                                .when(code_view, |body| body.flex().flex_col().overflow_hidden())
                                .font_family("Menlo")
                                .child(
                                    div()
                                        .id("websocket-editor-area")
                                        .debug_selector(|| "websocket-editor-area".into())
                                        .w_full()
                                        .min_w_0()
                                        .when(code_view, |area| {
                                            area.flex_1().min_h_0().flex().flex_col()
                                        })
                                        .child(self.output.clone()),
                                ),
                        ),
                )
            })
    }
}
