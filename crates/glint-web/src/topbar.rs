use super::*;

impl WebWorkspace {
    pub(super) fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme(cx);
        let tokens = theme.tokens();
        let active_app = self.active_app();
        let current_url = {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            {
                self.active_app_id
                    .as_deref()
                    .and_then(|id| self.sessions.iter().find(|s| s.app_id == id))
                    .map(|s| s.current_url.clone())
                    .or_else(|| active_app.map(|a| a.url.clone()))
                    .unwrap_or_default()
            }
            #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
            {
                active_app.map(|a| a.url.clone()).unwrap_or_default()
            }
        };

        let current_url = if active_app.is_some_and(|app| app.id == harness::ID) {
            self.harness.public_url().unwrap_or("本机服务").to_owned()
        } else { current_url };
        let active_policy = active_app
            .map(|a| a.tweak_policy)
            .unwrap_or(TweakPolicy::StyleOnly);
        let active_tweaks: Vec<WebTweakSpec> = if active_policy == TweakPolicy::Full {
            active_app
                .map(|app| {
                    self.matching_tweaks(&app.id, &current_url)
                        .into_iter()
                        .filter(|t| t.allows_script_on(&current_url))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut bar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .child(
                IconButton::new(Icon::Sidebar, "切换侧边栏")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_visible = !this.sidebar_visible;
                        this.persist_config();
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::ArrowLeft, "后退")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session
                                .webview
                                .read(cx)
                                .evaluate_script(bridge::js_history_back());
                        }
                        let _ = (this, cx);
                    })),
            )
            .child(
                IconButton::new(Icon::ChevronRight, "前进")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session
                                .webview
                                .read(cx)
                                .evaluate_script(bridge::js_history_forward());
                        }
                        let _ = (this, cx);
                    })),
            )
            .child(
                IconButton::new(Icon::Refresh, "刷新页面")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session.webview.update(cx, |v, cx| v.reload(cx));
                        }
                        let _ = (this, cx);
                    })),
            )
            .child({
                let can_copy_url = !current_url.is_empty() && current_url != "本机服务";
                let copy_url_value = current_url.clone();
                let url_copied = self.url_copied;
                div()
                    .id("web-topbar-url")
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .pl_2p5()
                    .pr_1p5()
                    .rounded(px(6.))
                    .bg(rgb(tokens.surface_subtle))
                    .border_1()
                    .border_color(rgb(tokens.border_subtle))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .when(can_copy_url, |el| {
                        el.cursor_pointer()
                            .hover(|s| {
                                s.bg(rgb(tokens.surface_hover))
                                    .border_color(rgb(tokens.border))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_url(copy_url_value.clone(), cx);
                            }))
                    })
                    .child(
                        Icon::Globe
                            .render(12.)
                            .text_color(rgb(tokens.text_muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(tokens.text_muted))
                            .child(SharedString::from(current_url.clone())),
                    )
                    .when(can_copy_url, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_1()
                                .py_0p5()
                                .rounded(px(4.))
                                .text_size(px(11.))
                                .text_color(rgb(if url_copied {
                                    tokens.success
                                } else {
                                    tokens.text_muted
                                }))
                                .child(
                                    (if url_copied { Icon::Check } else { Icon::Copy })
                                        .render(12.)
                                        .text_color(rgb(if url_copied {
                                            tokens.success
                                        } else {
                                            tokens.text_muted
                                        })),
                                )
                                .when(url_copied, |badge| badge.child("已复制")),
                        )
                    })
            });

        // Collapse plugin toolbar actions, send-to-agent, and tweak policy into one dropdown
        // so the topbar stays compact regardless of how many plugins are installed.
        if active_app.is_some_and(|app| app.id == harness::ID) {
            if self.harness.login_url.is_none() {
                return bar.into_any_element();
            }
            bar = bar.child(
                Button::new("停止服务")
                    .kind(ButtonKind::Plain)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.stop_harness(cx))),
            );
        } else if active_app.is_some() {
            let plugin_action_count: usize = active_tweaks
                .iter()
                .map(|t| t.toolbar_actions.len())
                .sum();
            let trigger_label = if plugin_action_count > 0 {
                format!("工具 ({plugin_action_count})")
            } else {
                "工具".to_owned()
            };
            let menu_open = self.actions_menu_window.is_some();
            bar = bar.child(
                div()
                    .id("web-actions-menu-trigger")
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(26.))
                    .px_2p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(if menu_open {
                        tokens.accent
                    } else {
                        tokens.text
                    }))
                    .bg(rgb(if menu_open {
                        tokens.accent_tint
                    } else {
                        tokens.surface_subtle
                    }))
                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                    .child(Icon::Puzzle.render(13.))
                    .child(SharedString::from(trigger_label))
                    .child(Icon::ChevronDown.render(12.))
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        this.toggle_actions_menu(event.position(), window, cx);
                    })),
            );

            if let Some(app) = active_app {
                for (idx, panel) in self
                    .right_sidebars
                    .iter()
                    .filter(|s| s.matches(&app.id, &current_url))
                    .enumerate()
                {
                    let panel_id = panel.id.clone();
                    let is_open =
                        self.active_right_sidebar_id.as_deref() == Some(panel.id.as_str());
                    bar = bar.child(
                        div()
                            .id(("web-right-sidebar-toggle", idx))
                            .flex()
                            .items_center()
                            .gap_1()
                            .h(px(26.))
                            .px_2p5()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(rgb(if is_open {
                                tokens.accent
                            } else {
                                tokens.text
                            }))
                            .bg(rgb(if is_open {
                                tokens.accent_tint
                            } else {
                                tokens.surface_subtle
                            }))
                            .hover(|s| s.bg(rgb(tokens.surface_hover)))
                            .child(Icon::Clock.render(13.))
                            .child(SharedString::from(panel.title.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_right_sidebar(panel_id.clone(), cx);
                            })),
                    );
                }
            }
        }

        let external_url = if active_app.is_some_and(|app| app.id == harness::ID) {
            self.harness.login_url.clone().unwrap_or_default()
        } else {
            current_url.clone()
        };
        bar = bar
            .child(
                IconButton::new(Icon::External, "在系统浏览器中打开")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if external_url.starts_with("http://")
                            || external_url.starts_with("https://")
                        {
                            cx.open_url(&external_url);
                        }
                    })),
            )
            .child(
                IconButton::new(Icon::Trash, "重置当前会话")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reset_active_session(cx);
                    })),
            );

        bar.into_any_element()
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme(cx);
        let tokens = theme.tokens();
        let mut list = div().flex_1().min_h_0().flex().flex_col().gap_1().p_2();

        for app in &self.apps {
            let selected = self.active_app_id.as_deref() == Some(app.id.as_str());
            let app_id = app.id.clone();
            let close_id = app.id.clone();
            let remove_id = app.id.clone();
            let is_live = {
                #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
                {
                    self.sessions.iter().any(|s| s.app_id == app.id)
                }
                #[cfg(not(all(
                    feature = "webview",
                    any(target_os = "macos", target_os = "windows")
                )))]
                {
                    false
                }
            };
            let tweak_count = self.matching_tweaks(&app.id, &app.url).len();

            let mut row = div()
                .id(SharedString::from(format!("web-app-{}", app.id)))
                .debug_selector(|| format!("web-app-{}", app.id))
                .w_full()
                .px_2p5()
                .py_2()
                .rounded(px(7.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .bg(if selected {
                    rgb(tokens.accent_tint)
                } else {
                    rgb(tokens.surface)
                })
                .hover(|s| {
                    s.bg(if selected {
                        rgb(tokens.accent_tint)
                    } else {
                        rgb(tokens.surface_subtle)
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_app(app_id.clone(), cx);
                }))
                .child(
                    app.icon
                        .to_icon()
                        .render(14.)
                        .text_color(if selected {
                            rgb(tokens.accent)
                        } else {
                            rgb(tokens.text_muted)
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(if selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(rgb(tokens.text))
                                .child(SharedString::from(app.name.clone())),
                        )
                        .when(tweak_count > 0, |col| {
                            col.child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(format!("{tweak_count} 个 UI 微调插件")),
                            )
                        }),
                );

            if is_live {
                row = row
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(rgb(tokens.success))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("web-app-close-{}", app.id)))
                            .p_0p5()
                            .rounded(px(4.))
                            .hover(|s| s.bg(rgb(tokens.border_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_session(&close_id, cx);
                            }))
                            .child(
                                Icon::Close
                                    .render(11.)
                                    .text_color(rgb(tokens.text_muted)),
                            ),
                    );
            } else {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("web-app-del-{}", app.id)))
                        .p_0p5()
                        .rounded(px(4.))
                        .hover(|s| s.bg(rgb(tokens.border_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_remove_dialog(remove_id.clone(), cx);
                        }))
                        .child(
                            Icon::Trash
                                .render(11.)
                                .text_color(rgb(tokens.text_muted)),
                        ),
                );
            }

            list = list.child(row);
        }

        let header = div()
            .h(px(38.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgb(tokens.border_subtle))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child("AI 网页"),
            )
            .child(
                IconButton::new(Icon::Plus, "添加自定义网页")
                    .plain()
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_add_dialog(cx);
                    })),
            );

        let footer = div()
            .px_2p5()
            .py_2()
            .border_t_1()
            .border_color(rgb(tokens.border_subtle))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(tokens.text_muted))
                    .child(format!("已加载 {} 个微调", self.tweaks.len())),
            )
            .when_some(self.open_plugins.clone(), |row, open_plugins| {
                row.child(
                    Button::new("插件")
                        .icon(Icon::Puzzle)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .on_click(move |_, window, cx| open_plugins(window, cx)),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(tokens.surface))
            .child(header)
            .child(list)
            .child(footer)
            .into_any_element()
    }
}
