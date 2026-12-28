use super::{OAuthEvent, OAuthView};
use crate::{plugins, template};
use gpui::{App, Context, Entity, FontWeight, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Checkbox, Icon, IconButton, Popover, SegmentOption,
    SegmentedControl, Switch, TextEntry,
};
use gpui_glint::theme::active_theme;

impl OAuthView {
    fn render_preset_menu(
        &self,
        presets: &[plugins::PresetEntry],
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if presets.is_empty() {
            return None;
        }
        let theme = active_theme(cx);
        let p = theme.palette();
        let owner = cx.entity().downgrade();
        let mut menu = div()
            .id("oauth-preset-options")
            .max_h(px(280.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for preset in presets {
            let key = preset.key.clone();
            let selector = format!("oauth-preset-{}", preset.key);
            menu = menu.child(
                div()
                    .id(gpui::SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .px_2()
                    .h(px(28.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(p.surface_subtle)))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(12.))
                            .truncate()
                            .child(preset.title.clone()),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(OAuthEvent::ApplyPreset(key.clone()));
                    })),
            );
        }
        let trigger = Button::new("授权预设")
            .disclosure(self.show_presets)
            .kind(ButtonKind::Plain)
            .size(ButtonSize::Mini)
            .theme(theme)
            .render()
            .debug_selector(|| "oauth-preset-trigger".into());
        Some(
            Popover::new("oauth-presets-popover", trigger, menu)
                .theme(theme)
                .width(180.)
                .padding(4.)
                .trigger_height(21.)
                .open(self.show_presets)
                .on_open_change(move |open, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.show_presets = open;
                        cx.notify();
                    });
                })
                .render()
                .into_any_element(),
        )
    }

    fn render_input(
        &self,
        entry: &Entity<TextEntry>,
        selector: &'static str,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let p = active_theme(cx).palette();
        div()
            .id(selector)
            .debug_selector(move || selector.into())
            .h(px(32.))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .px_3()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .child(div().flex_1().min_w_0().child(entry.clone()))
    }

    fn render_labeled_input(
        &self,
        label: &'static str,
        entry: &Entity<TextEntry>,
        selector: &'static str,
        cx: &App,
    ) -> gpui::Div {
        div()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(self.render_input(entry, selector, cx))
    }

    fn render_field_row(
        &self,
        label: &'static str,
        index: usize,
        selector: &'static str,
        cx: &App,
    ) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(76.))
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(active_theme(cx).palette().text_muted))
                    .child(label),
            )
            .child(self.render_input(&self.fields[index], selector, cx))
    }
}

impl Render for OAuthView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host_ctx) = self.host_context.clone() else {
            return div();
        };
        let theme = active_theme(cx);
        let p = theme.palette();
        let selected = host_ctx.selected_auth.as_deref();
        let inherited = selected.is_some_and(|s| s.starts_with("profile:"));
        let mode = if inherited {
            self.inherited_mode
        } else {
            match selected {
                Some("oauth2") => 2,
                Some("bearer") => 1,
                _ => 0,
            }
        };
        let owner = cx.entity().downgrade();
        let switch_owner = owner.clone();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("No Auth"),
                            SegmentOption::new("Bearer"),
                            SegmentOption::new("OAuth 2.0"),
                        ])
                        .id("oauth-auth-mode")
                        .selected(mode)
                        .theme(theme)
                        .on_change(move |index, _, cx| {
                            let _ = owner.update(cx, |_, cx| {
                                cx.emit(OAuthEvent::ChangeAuthMode {
                                    mode: index,
                                    inherit: inherited && index != 0,
                                });
                            });
                        })
                        .render(),
                    )
                    .child(
                        Switch::new("继承")
                            .checked(inherited)
                            .theme(theme)
                            .on_change(move |value, _, cx| {
                                let _ = switch_owner.update(cx, |_, cx| {
                                    cx.emit(OAuthEvent::ChangeAuthMode {
                                        mode,
                                        inherit: value,
                                    });
                                });
                            })
                            .render()
                            .debug_selector(|| "auth-inherit-switch".into()),
                    ),
            )
            .when(mode == 2 && !inherited, |header| {
                header.when_some(self.render_preset_menu(&host_ctx.presets, cx), |header, menu| {
                    header.child(menu)
                })
            });

        let inherited_picker = || {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_size(px(11.)).child("目录授权方案"))
                .child(self.inheritance.clone())
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(
                            "配置跟随目录更新；同一环境复用授权。切换类型可选择对应的授权方案。",
                        ),
                )
        };

        if mode != 2 {
            let mut view = div().flex().flex_col().gap_3().child(header);
            if inherited {
                view = view
                    .child(inherited_picker())
                    .children(self.error.clone());
            } else if mode == 1 {
                view = view
                    .child(div().text_size(px(11.)).child("Token"))
                    .child(
                        div()
                            .id("bearer-token-input")
                            .debug_selector(|| "bearer-token-input".into())
                            .h(px(32.))
                            .px_3()
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded_md()
                            .child(host_ctx.bearer_input),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("支持直接输入 Token 或使用 {{access_token}} 等环境变量。"),
                    );
            } else {
                view = view.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child("此请求不自动生成 Authorization 请求头。"),
                );
            }
            return view;
        }

        let mut form = div()
            .id("oauth-form-scroll")
            .track_scroll(&self.form_scroll)
            .debug_selector(|| "oauth-form-scroll".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .pb_1()
                    .child(
                        self.render_labeled_input(
                            "Client ID",
                            &self.fields[2],
                            "oauth-client-id",
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        self.render_labeled_input(
                            "Client Secret（选填）",
                            &self.secret,
                            "oauth-client-secret",
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(self.render_field_row("授权地址", 0, "oauth-authorization-url", cx))
            .child(self.render_field_row("Token 地址", 1, "oauth-token-url", cx))
            .child(self.render_field_row("回调地址", 3, "oauth-redirect-uri", cx))
            .child(self.render_labeled_input("Scope", &self.fields[4], "oauth-scope", cx));

        let protocol = format!(
            "{}{} · {}",
            if self.config.pkce {
                "PKCE S256 · "
            } else {
                ""
            },
            if self.config.basic_auth {
                "Basic 认证"
            } else {
                "表单认证"
            },
            if self.config.manual_callback {
                "手动回调"
            } else {
                "自动接收回调"
            }
        );
        form = form.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .pt_1()
                .child(
                    Button::new("高级设置")
                        .disclosure(self.show_advanced)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "oauth-advanced-toggle".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_advanced = !this.show_advanced;
                            if this.show_advanced {
                                this.form_scroll.scroll_to_bottom();
                            } else {
                                this.form_scroll.set_offset(gpui::point(px(0.), px(0.)));
                            }
                            cx.notify();
                        })),
                )
                .when(!self.show_advanced, |row| {
                    row.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(protocol),
                    )
                }),
        );
        if self.show_advanced {
            let pkce_owner = cx.entity().downgrade();
            let basic_owner = cx.entity().downgrade();
            let callback_owner = cx.entity().downgrade();
            let advanced = div()
                .id("oauth-advanced-panel")
                .debug_selector(|| "oauth-advanced-panel".into())
                .rounded(px(6.))
                .bg(rgb(p.surface_subtle))
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Checkbox::new("使用 PKCE S256")
                        .checked(self.config.pkce)
                        .theme(theme)
                        .on_change(move |value, _, cx| {
                            let _ = pkce_owner.update(cx, |this, cx| {
                                this.cancel();
                                this.ready = None;
                                this.config.pkce = value;
                                cx.notify();
                            });
                        })
                        .render()
                        .text_size(px(11.)),
                )
                .child(
                    Checkbox::new("使用 Basic 发送客户端凭据")
                        .checked(self.config.basic_auth)
                        .theme(theme)
                        .on_change(move |value, _, cx| {
                            let _ = basic_owner.update(cx, |this, cx| {
                                this.cancel();
                                this.ready = None;
                                this.config.basic_auth = value;
                                cx.notify();
                            });
                        })
                        .render()
                        .text_size(px(11.)),
                )
                .child(
                    Checkbox::new("手动粘贴回调地址")
                        .checked(self.config.manual_callback)
                        .theme(theme)
                        .on_change(move |value, _, cx| {
                            let _ = callback_owner.update(cx, |this, cx| {
                                this.cancel();
                                this.ready = None;
                                this.config.manual_callback = value;
                                cx.notify();
                            });
                        })
                        .render()
                        .text_size(px(11.)),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(
                            "回调地址需在服务商后台登记。Secret 随授权配置保存，打开时直接回填。",
                        ),
                )
                .child(
                    div().flex().justify_start().child(
                        Button::new("清除本地授权")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(OAuthEvent::ForgetToken);
                            })),
                    ),
                );
            form = form.child(advanced);
        }
        if inherited {
            form = div()
                .id("oauth-inherited-form")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(inherited_picker())
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            self.render_labeled_input(
                                "Client ID",
                                &self.inherited_fields[0],
                                "oauth-client-id",
                                cx,
                            )
                            .flex_1(),
                        )
                        .child(
                            self.render_labeled_input(
                                "Client Secret（选填）",
                                &self.secret,
                                "oauth-client-secret",
                                cx,
                            )
                            .flex_1(),
                        ),
                )
                .child(self.render_labeled_input(
                    "Scope",
                    &self.inherited_fields[1],
                    "oauth-scope",
                    cx,
                ));
        }

        let pending = self.pending.is_some();
        let busy = self.task.is_some() || host_ctx.sending;
        if let Some(error) = &self.error {
            form = form.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(theme.tokens().danger))
                    .child(error.clone()),
            );
        }

        let resolver = template::TemplateResolver::new(&host_ctx.environment_values);
        let scope = format!("{}\n{}", host_ctx.oauth_namespace, host_ctx.environment_name);
        let connected = self.ready.as_ref().is_some_and(|(key, access)| {
            access.valid()
                && self
                    .snapshot(cx)
                    .resolve(&resolver)
                    .is_ok_and(|config| *key == config.key(&scope))
        });

        let (status, color) = if self.error.is_some() {
            ("需要处理", theme.tokens().danger)
        } else if pending || busy {
            ("授权进行中", p.accent)
        } else if connected {
            ("已授权", theme.color(0x25845b))
        } else {
            ("授权待检查", p.text_muted)
        };
        let details = if pending {
            if self.config.manual_callback {
                "在上方粘贴浏览器的回调地址".to_owned()
            } else {
                "请在浏览器中完成授权".to_owned()
            }
        } else if connected {
            self.message.trim_start_matches("已授权 · ").to_owned()
        } else {
            "发送时自动检查并刷新凭据".to_owned()
        };
        let footer = div()
            .id("oauth-action-bar")
            .debug_selector(|| "oauth-action-bar".into())
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.border))
            .pt_3()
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
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(status),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(details),
                    ),
            )
            .when(!pending, |row| {
                row.child(
                    IconButton::new(Icon::Refresh, "刷新 OAuth Token")
                        .plain()
                        .theme(theme)
                        .render()
                        .debug_selector(|| "oauth-refresh".into())
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(OAuthEvent::RefreshToken);
                        })),
                )
            })
            .when(pending, |row| {
                row.child(
                    Button::new("取消")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "oauth-cancel".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel();
                            this.message = "已取消授权".into();
                            this.callback.update(cx, |e, cx| e.set_value("", cx));
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new(if pending && self.config.manual_callback {
                    "完成授权"
                } else if pending {
                    "等待浏览器…"
                } else if connected {
                    "重新授权"
                } else {
                    "浏览器授权"
                })
                .when(
                    busy || pending && !self.config.manual_callback,
                    |button| button.disabled(),
                )
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .debug_selector(|| "oauth-authorize".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.pending.is_some() && this.config.manual_callback {
                        cx.emit(OAuthEvent::ExchangeManual);
                    } else {
                        cx.emit(OAuthEvent::Authorize);
                    }
                })),
            );

        div()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(form)
            .when(self.config.manual_callback && pending, |view| {
                view.child(
                    div()
                        .id("oauth-manual-callback")
                        .debug_selector(|| "oauth-manual-callback".into())
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .child("粘贴浏览器跳转后的完整回调地址"),
                        )
                        .child(self.render_input(&self.callback, "oauth-callback-input", cx)),
                )
            })
            .child(footer)
    }
}
