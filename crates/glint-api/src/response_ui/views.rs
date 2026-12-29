use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent};

impl ResponsePanel {
    fn render_trace_view(&self, cx: &App) -> gpui::Stateful<gpui::Div> {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let entries = &self.host.traces;
        let mut body = div()
            .id("execution-trace-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(11.));
        if entries.is_empty() {
            return body
                .text_color(rgb(p.text_muted))
                .child("发送请求后显示执行轨迹。");
        }
        body = body.child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text))
                .child(format!(
                    "{} 条记录 · {}",
                    entries.len(),
                    entries.last().unwrap().message
                )),
        );
        for entry in entries {
            body = body.child(
                div()
                    .flex()
                    .gap_3()
                    .items_start()
                    .flex_shrink_0()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_shrink_0()
                            .font_family("Menlo")
                            .text_color(rgb(p.text_muted))
                            .child(format!("+{} ms", entry.elapsed_ms)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(p.text))
                            .child(entry.message.clone()),
                    ),
            );
        }
        body
    }

    fn render_request_view(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let mut view = div().flex_1().min_h_0().flex().flex_col();
        if let Some(content) = self.host.sent_request.clone() {
            view = view
                .child(
                    div()
                        .h(px(36.))
                        .flex_shrink_0()
                        .px_5()
                        .flex()
                        .items_center()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child("最近一次发送的 HTTP 请求 · 后续编辑不会改变此快照")
                        .child(div().flex_1())
                        .child(
                            Button::new("复制请求")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        content.clone(),
                                    ))
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .px_5()
                        .child(self.request_preview.clone()),
                );
        } else {
            view = view
                .items_center()
                .justify_center()
                .text_color(rgb(p.text_muted))
                .child("发送请求后，在这里查看最终 URL、请求头和请求体");
        }
        view
    }

    fn render_search_controls(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        div()
            .id("response-search-bar")
            .debug_selector(|| "response-search-bar".into())
            .w(px(340.))
            .min_w(px(180.))
            .h(px(28.))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface_subtle))
            .child(
                Icon::Search
                    .render(12.)
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.response_search.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(format!(
                        "{}/{}",
                        self.response_search_index.map_or(0, |i| i + 1),
                        self.response_search_count
                    )),
            )
            .child(
                IconButton::new(Icon::ChevronUp, "上一处（Shift+Enter）")
                    .plain()
                    .theme(theme)
                    .render()
                    .size(px(22.))
                    .on_click(cx.listener(|this, _, _, cx| this.step_search(true, cx))),
            )
            .child(
                IconButton::new(Icon::ChevronDown, "下一处（Enter）")
                    .plain()
                    .theme(theme)
                    .render()
                    .size(px(22.))
                    .on_click(cx.listener(|this, _, _, cx| this.step_search(false, cx))),
            )
            .child(
                IconButton::new(Icon::Close, "关闭搜索（Esc）")
                    .plain()
                    .theme(theme)
                    .render()
                    .size(px(22.))
                    .debug_selector(|| "response-search-close".into())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_search(window, cx))),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.response_search.read(cx).is_composing() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "enter" => this.step_search(event.keystroke.modifiers.shift, cx),
                    "escape" => this.toggle_search(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
                window.prevent_default();
            }))
    }

    /// Built-in copy rows plus the declarative plugin entries; no plugin code runs to open it.
    fn render_header_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (index, position) = self.response_header_menu?;
        let (name, value) = self.host.header_menu_target.clone()?;
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let weak_dismiss = cx.entity().downgrade();
        let mut menu = gpui_glint::components::ContextMenu::new(
            "response-header-context-menu",
            position,
        )
        .width(300.)
        .theme(theme)
        .priority(40)
        .debug_selector("response-header-context-menu")
        .on_dismiss(move |_, cx| {
            let _ = weak_dismiss.update(cx, |this, cx| {
                this.response_header_menu = None;
                cx.notify();
            });
        })
        .child(
            div()
                .px_2()
                .pb_1()
                .text_size(px(10.))
                .text_color(rgb(p.text_muted))
                .truncate()
                .child(format!("{name}: {value}")),
        );
        for (row, (label, text)) in [("复制值", value.clone()), ("复制名称", name.clone())]
            .into_iter()
            .enumerate()
        {
            menu = menu.child(
                MenuItem::new(("response-header-copy", row), label)
                    .theme(theme)
                    .render()
                    .debug_selector(move || format!("response-header-copy-{row}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.response_header_menu = None;
                        cx.emit(ResponsePanelEvent::CopyText {
                            text: text.clone(),
                            notice: format!("已复制响应头{label}"),
                        });
                        cx.notify();
                    })),
            );
        }
        for (row, entry) in self.host.header_menu_actions.iter().cloned().enumerate() {
            let title = entry.title.clone();
            menu = menu.child(
                MenuItem::new(("response-header-action", row), title)
                    .theme(theme)
                    .render()
                    .debug_selector(move || format!("response-header-action-{row}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.response_header_menu = None;
                        cx.emit(ResponsePanelEvent::RunHeaderAction {
                            index,
                            entry: entry.clone(),
                        });
                        cx.notify();
                    })),
            );
        }
        Some(menu.render(cx))
    }

    fn render_json_response_view(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut view = div()
            .id("json-response-source")
            .debug_selector(|| "json-response-source".into())
            .size_full()
            .relative()
            .child(self.response.clone())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.json_pick.is_none() {
                    return;
                }
                let node = this.json_node_at(event.position, cx);
                if this.json_hover != node {
                    this.json_hover = node;
                    let range = node.map(|index| this.json_nodes[index].range.clone());
                    this.response
                        .update(cx, |editor, cx| editor.set_source_highlight(range, cx));
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(row) = this.json_pick
                        && let Some(index) = this.json_node_at(event.position, cx)
                    {
                        let node = this.json_nodes[index].clone();
                        cx.emit(ResponsePanelEvent::AssignJsonNode {
                            node,
                            target: Some(row),
                            window: window.window_handle(),
                        });
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some(index) = this.json_node_at(event.position, cx) {
                        this.json_menu = Some((this.json_nodes[index].clone(), event.position));
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            );
        if let Some((node, position)) = &self.json_menu {
            let node = node.clone();
            let theme = gpui_glint::theme::active_theme(cx);
            let p = theme.palette();
            let menu = gpui_glint::components::context_menu_surface_with_preferences(
                "json-path-context-menu",
                theme,
                260.,
                cx,
            )
            .p_2()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.json_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .truncate()
                    .child(node.path.clone()),
            )
            .child(
                Button::new("添加为提取规则")
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "add-json-extractor".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.json_menu = None;
                        cx.emit(ResponsePanelEvent::AssignJsonNode {
                            node: node.clone(),
                            target: None,
                            window: window.window_handle(),
                        });
                        cx.notify();
                    })),
            );
            view = view.child(
                gpui::deferred(
                    gpui::anchored()
                        .position(*position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(40),
            );
        }
        view
    }

    fn render_response_body_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.html_preview {
            if let Some(view) = &self.html_webview {
                return div().size_full().child(view.clone()).into_any_element();
            }
        }
        self.render_json_response_view(cx).into_any_element()
    }
}

impl Render for ResponsePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let mut head = div()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_4()
            .px_5()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().font_weight(FontWeight::MEDIUM).child("响应"));
        for (i, label) in ["响应体", "响应头", "测试", "轨迹", "请求"]
            .iter()
            .enumerate()
        {
            head = head.child(tab_button(label, i == self.response_tab, theme).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.set_tab(i, cx);
                }),
            ));
        }
        head = head.child(div().flex_1()).child(
            Button::new("复制 cURL")
                .icon(Icon::Copy)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Mini)
                .theme(theme)
                .when(!self.host.has_sent_curl, |button| button.disabled())
                .render()
                .debug_selector(|| "export-response-curl".into())
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ResponsePanelEvent::CopyResponseCurl);
                })),
        );
        if let Some(status) = self.host.status {
            head = head.child(
                div()
                    .font_family("Menlo")
                    .text_size(px(10.))
                    .text_color(rgb(theme.color(if status < 400 {
                        0x24864c
                    } else {
                        0xd9342b
                    })))
                    .child(format!(
                        "● {}   {} ms   {} B{}",
                        status_label(status),
                        self.host.elapsed_ms,
                        self.host.bytes,
                        if self.host.sending && self.host.is_event_stream {
                            " · SSE 接收中"
                        } else {
                            ""
                        }
                    )),
            );
        }
        let content = if self.response_tab == 4 {
            self.render_request_view(cx)
        } else if self.response_tab == 3 {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.render_trace_view(cx))
        } else if !self.host.has_response {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_color(rgb(p.text_muted))
                .child(Icon::Play.render(28.))
                .child(div().text_size(px(13.)).text_color(rgb(p.text)).child(
                    if self.host.sending {
                        "正在等待服务器响应"
                    } else if self.host.error.is_some() {
                        "无法发送请求"
                    } else {
                        "发送请求，查看响应"
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.))
                        .child(self.host.error.clone().unwrap_or_else(|| {
                            if self.host.sending {
                                "点击取消可终止本次请求".into()
                            } else {
                                "配置参数后点击发送，或按 ⌘ / Ctrl + Enter".into()
                            }
                        })),
                )
        } else if self.response_tab == 1 {
            let mut headers = div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .id("response-headers-scroll")
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.response_headers_scroll)
                        .px_5()
                        .py_3()
                        .child(self.response_headers_table.clone()),
                );
            if let Some(menu) = self.render_header_menu(cx) {
                headers = headers.child(menu);
            }
            headers
        } else if self.response_tab == 2 {
            let success = self.host.status.is_some_and(|s| s < 400);
            div()
                .p_5()
                .text_size(px(12.))
                .text_color(rgb(theme.color(if success {
                    0x24864c
                } else {
                    0xd9342b
                })))
                .child(format!(
                    "{} 状态码小于 400\n{} 响应为有效 JSON",
                    if success { "✓" } else { "✕" },
                    if self.host.is_json { "✓" } else { "✕" }
                ))
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("response-body-toolbar")
                        .debug_selector(|| "response-body-toolbar".into())
                        .h(px(36.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_5()
                        .child({
                            let html = self.host.is_html;
                            let mut options = vec![
                                SegmentOption::new(if self.host.is_json {
                                    "格式化"
                                } else {
                                    "源码"
                                }),
                                SegmentOption::new("原始"),
                            ];
                            if html {
                                options.push(SegmentOption::new("预览"));
                            }
                            let owner = cx.entity().downgrade();
                            SegmentedControl::new(options)
                                .id("response-format-segments")
                                .selected(if self.html_preview && html {
                                    2
                                } else if self.pretty {
                                    0
                                } else {
                                    1
                                })
                                .theme(theme)
                                .on_change(move |selected, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if selected == 2 {
                                            this.preview_html(window, cx);
                                        } else {
                                            this.pretty = selected == 0;
                                            cx.emit(ResponsePanelEvent::FormatChanged);
                                        }
                                        cx.notify();
                                    });
                                })
                                .render()
                                .flex_shrink_0()
                        })
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .max_w(px(280.))
                                .truncate()
                                .child(if self.json_pick.is_some() {
                                    self.json_hover
                                        .and_then(|index| self.json_nodes.get(index))
                                        .map(|node| node.path.clone())
                                        .unwrap_or_else(|| "点击字段选取 · Esc 取消".into())
                                } else if self.host.is_html {
                                    "HTML 响应".to_owned()
                                } else if self.host.is_json {
                                    "JSON 响应".to_owned()
                                } else {
                                    "文本响应".to_owned()
                                }),
                        )
                        .when(self.json_pick.is_some(), |toolbar| {
                            toolbar.child(
                                Button::new("取消选取")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "cancel-json-pick".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_json_pick(cx);
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when(self.show_response_search, |toolbar| {
                            toolbar.child(self.render_search_controls(cx))
                        })
                        .when(!self.show_response_search, |toolbar| {
                            toolbar.child(
                                IconButton::new(Icon::Search, "搜索响应体（⌘ / Ctrl + F）")
                                    .plain()
                                    .theme(theme)
                                    .render()
                                    .size(px(26.))
                                    .id("response-search-toggle")
                                    .debug_selector(|| "response-search-toggle".into())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_search(window, cx)
                                    })),
                            )
                        })
                        .child(
                            IconButton::new(Icon::Copy, "复制响应")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(26.))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(ResponsePanelEvent::CopyResponse);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("response-scroll")
                        .debug_selector(|| "response-scroll".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .pb_3()
                        .child(self.render_response_body_view(cx)),
                )
        };
        div()
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(head)
            .child(content)
    }
}
