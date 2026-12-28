use super::*;

impl WebWorkspace {
    fn invoke_plugin_action(&mut self, key: &str, action_id: &str, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(id) = self.active_app_id.as_deref()
            && let Some(session) = self.sessions.iter().find(|s| s.app_id == id)
        {
            let _ = session
                .webview
                .read(cx)
                .evaluate_script(&bridge::js_invoke_action(key, action_id));
        }
        let _ = (key, action_id, cx);
    }

    fn extract_selection_to_agent(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(id) = self.active_app_id.as_deref()
            && let Some(session) = self.sessions.iter().find(|s| s.app_id == id)
        {
            let _ = session
                .webview
                .read(cx)
                .evaluate_script(bridge::js_extract_selection());
        }
        let _ = cx;
    }

    pub(super) fn close_actions_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.actions_menu_window.take() {
            let _ = handle.update(cx, |_, win, _| {
                win.remove_window();
            });
        }
    }

    pub(super) fn toggle_actions_menu(
        &mut self,
        click_pos: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.actions_menu_window.is_some() {
            self.close_actions_menu(cx);
            cx.notify();
            return;
        }
        let Some(active_app) = self.active_app().cloned() else {
            return;
        };
        let current_url = {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            {
                self.sessions
                    .iter()
                    .find(|s| s.app_id == active_app.id)
                    .map(|s| s.current_url.clone())
                    .unwrap_or_else(|| active_app.url.clone())
            }
            #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
            {
                active_app.url.clone()
            }
        };
        let active_policy = active_app.tweak_policy;
        let mut plugin_actions = Vec::new();
        if active_policy == TweakPolicy::Full {
            for tweak in self.matching_tweaks(&active_app.id, &current_url) {
                if !tweak.allows_script_on(&current_url) {
                    continue;
                }
                let runtime_key = tweak.runtime_key();
                for action in tweak.toolbar_actions {
                    let icon = action
                        .icon
                        .as_deref()
                        .map(WebAppIcon::from_name)
                        .unwrap_or(WebAppIcon::Wand)
                        .to_icon();
                    plugin_actions.push((runtime_key.clone(), action.id, action.title, icon));
                }
            }
        }
        let can_send_to_agent =
            self.send_to_agent.is_some() && active_policy != TweakPolicy::Disabled;

        let mut height: f32 = 24.0;
        if !plugin_actions.is_empty() {
            height += 24.0 + (plugin_actions.len() as f32) * 32.0 + 11.0;
        }
        if can_send_to_agent {
            height += 32.0 + 11.0;
        }
        // Policy header + 3 policy rows
        height += 24.0 + 3.0 * 32.0;

        let popup_w = px(236.);
        let popup_h = px(height);
        let win_bounds = window.bounds();
        let min_x = win_bounds.origin.x + px(8.);
        let max_x = (win_bounds.origin.x + win_bounds.size.width - popup_w - px(12.)).max(min_x);
        let popup_x = (win_bounds.origin.x + click_pos.x - popup_w + px(36.)).clamp(min_x, max_x);
        let popup_y = win_bounds.origin.y + px(42.);

        let theme = self.theme;
        let parent = cx.entity().downgrade();
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                gpui::point(popup_x, popup_y),
                gpui::size(popup_w, popup_h),
            ))),
            titlebar: None,
            focus: true,
            show: true,
            kind: gpui::WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            window_decorations: Some(gpui::WindowDecorations::Client),
            window_background: gpui::WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };

        if let Ok(handle) = cx.open_window(options, move |popup_window, cx| {
            let parent_for_close = parent.clone();
            cx.new(|cx| {
                let focus_handle = cx.focus_handle();
                popup_window.focus(&focus_handle, cx);
                let activation_sub = cx.observe_window_activation(popup_window, move |_, win, cx| {
                    if !win.is_window_active() {
                        let _ = parent_for_close.update(cx, |ws, cx| {
                            ws.actions_menu_window = None;
                            cx.notify();
                        });
                        win.remove_window();
                    }
                });
                ActionsMenuPopup {
                    theme,
                    focus_handle,
                    plugin_actions,
                    can_send_to_agent,
                    active_policy,
                    parent,
                    _activation_sub: activation_sub,
                }
            })
        }) {
            self.actions_menu_window = Some(handle);
            cx.notify();
        }
    }
}

pub(super) struct ActionsMenuPopup {
    theme: ThemePreset,
    focus_handle: gpui::FocusHandle,
    plugin_actions: Vec<(String, String, String, Icon)>,
    can_send_to_agent: bool,
    active_policy: TweakPolicy,
    parent: gpui::WeakEntity<WebWorkspace>,
    _activation_sub: gpui::Subscription,
}

impl ActionsMenuPopup {
    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |ws, cx| {
            ws.actions_menu_window = None;
            cx.notify();
        });
        window.remove_window();
    }
}

impl Render for ActionsMenuPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let mut panel = div()
            .id("web-actions-popup-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .py_1p5()
            .bg(rgb(tokens.surface))
            .border_1()
            .border_color(rgb(tokens.border))
            .flex()
            .flex_col()
            .gap_0p5()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }));

        if !self.plugin_actions.is_empty() {
            panel = panel.child(
                div()
                    .h(px(22.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(tokens.text_muted))
                    .child("插件动作"),
            );
            for (key, action_id, title, icon) in self.plugin_actions.clone() {
                let item_id = SharedString::from(format!("web-pop-act-{key}-{action_id}"));
                panel = panel.child(
                    div()
                        .id(item_id)
                        .h(px(30.))
                        .mx_1p5()
                        .px_2p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(rgb(tokens.text))
                        .hover(|s| s.bg(rgb(tokens.surface_hover)))
                        .child(icon.render(14.).text_color(rgb(tokens.text_muted)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(SharedString::from(title)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = this.parent.update(cx, |ws, cx| {
                                ws.actions_menu_window = None;
                                ws.invoke_plugin_action(&key, &action_id, cx);
                                cx.notify();
                            });
                            window.remove_window();
                        })),
                );
            }
            panel = panel.child(
                div()
                    .my_1()
                    .mx_2()
                    .h(px(1.))
                    .bg(rgb(tokens.border_subtle)),
            );
        }

        if self.can_send_to_agent {
            panel = panel
                .child(
                    div()
                        .id("web-pop-send-to-agent")
                        .h(px(30.))
                        .mx_1p5()
                        .px_2p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(rgb(tokens.text))
                        .hover(|s| s.bg(rgb(tokens.surface_hover)))
                        .child(Icon::Send.render(14.).text_color(rgb(tokens.text_muted)))
                        .child("选中发给 Agent")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let _ = this.parent.update(cx, |ws, cx| {
                                ws.actions_menu_window = None;
                                ws.extract_selection_to_agent(cx);
                                cx.notify();
                            });
                            window.remove_window();
                        })),
                )
                .child(
                    div()
                        .my_1()
                        .mx_2()
                        .h(px(1.))
                        .bg(rgb(tokens.border_subtle)),
                );
        }

        panel = panel.child(
            div()
                .h(px(22.))
                .px_3()
                .flex()
                .items_center()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(tokens.text_muted))
                .child("微调策略"),
        );

        for policy in [TweakPolicy::StyleOnly, TweakPolicy::Full, TweakPolicy::Disabled] {
            let selected = self.active_policy == policy;
            let row_id = SharedString::from(format!("web-pop-policy-{}", policy.label()));
            panel = panel.child(
                div()
                    .id(row_id)
                    .h(px(30.))
                    .mx_1p5()
                    .px_2p5()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(rgb(if selected {
                        tokens.accent
                    } else {
                        tokens.text
                    }))
                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::Shield.render(14.).text_color(rgb(if selected {
                                tokens.accent
                            } else {
                                tokens.text_muted
                            })))
                            .child(policy.label()),
                    )
                    .when(selected, |row| {
                        row.child(Icon::Check.render(13.).text_color(rgb(tokens.accent)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.parent.update(cx, |ws, cx| {
                            ws.actions_menu_window = None;
                            ws.set_active_tweak_policy(policy, cx);
                        });
                        window.remove_window();
                    })),
            );
        }

        panel
    }
}
