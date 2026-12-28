use super::*;

impl WebWorkspace {
    pub(super) fn open_remove_dialog(&mut self, app_id: String, cx: &mut Context<Self>) {
        if !self.apps.iter().any(|a| a.id == app_id) {
            return;
        }
        self.close_actions_menu(cx);
        self.pending_remove_app_id = Some(app_id);
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn close_remove_dialog(&mut self, cx: &mut Context<Self>) {
        self.pending_remove_app_id = None;
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn confirm_remove_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(app_id) = self.pending_remove_app_id.take() else {
            return;
        };
        self.remove_app(&app_id, cx);
    }

    fn remove_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.apps.iter().position(|a| a.id == app_id) else {
            return;
        };
        if app_id == harness::ID {
            self.stop_harness(cx);
        }
        let removed_name = self.apps[pos].name.clone();
        self.apps.remove(pos);
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(spos) = self.sessions.iter().position(|s| s.app_id == app_id) {
            let removed = self.sessions.remove(spos);
            let _ = removed
                .webview
                .update(cx, |v, cx| v.set_visible(false, cx));
        }
        if self.active_app_id.as_deref() == Some(app_id) {
            self.active_app_id = self.apps.first().map(|a| a.id.clone());
        }
        self.persist_config();
        self.sync_native_visibility(cx);
        self.push_toast(format!("已移除「{removed_name}」"), ToastKind::Info, cx);
        cx.notify();
    }

    pub(super) fn open_add_dialog(&mut self, cx: &mut Context<Self>) {
        self.close_actions_menu(cx);
        let theme = self.theme;
        let name = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "例如：Claude / Perplexity / 内部文档", "");
            e.set_theme(theme, cx);
            e
        });
        let url = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "https://...", "");
            e.set_theme(theme, cx);
            e
        });
        let proxy = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "留空跟随系统代理，如 http://127.0.0.1:7890", "");
            e.set_theme(theme, cx);
            e
        });
        self.add_dialog = Some(AddAppForm {
            name,
            url,
            proxy,
            isolated_profile: true,
            error: None,
        });
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn close_add_dialog(&mut self, cx: &mut Context<Self>) {
        self.add_dialog = None;
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn submit_add_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.add_dialog.as_ref() else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_owned();
        let raw_url = form.url.read(cx).value().trim().to_owned();
        let raw_proxy = form.proxy.read(cx).value().trim().to_owned();
        let isolated = form.isolated_profile;

        if name.is_empty() {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("请输入应用名称".into());
            }
            cx.notify();
            return;
        }
        let url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            raw_url
        } else if !raw_url.is_empty() {
            format!("https://{raw_url}")
        } else {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("请输入有效的 HTTP/HTTPS 地址".into());
            }
            cx.notify();
            return;
        };
        let Some(host) = model::extract_host(&url) else {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("无法解析网址域名，请检查格式".into());
            }
            cx.notify();
            return;
        };
        let id = format!("web-{}", uuid::Uuid::new_v4().simple());
        let profile = if isolated {
            ProfileScope::Isolated(model::sanitize_key(&name))
        } else {
            ProfileScope::Shared
        };
        let proxy = if raw_proxy.is_empty() {
            ProxyMode::System
        } else {
            ProxyMode::Custom(raw_proxy)
        };
        let spec = WebAppSpec {
            id: id.clone(),
            name,
            url,
            icon: WebAppIcon::Globe,
            profile,
            auth_domains: vec![host, "accounts.google.com".into()],
            user_agent: None,
            proxy,
            tweak_policy: TweakPolicy::StyleOnly,
            keep_alive: true,
            builtin: false,
        };
        self.apps.push(spec);
        self.active_app_id = Some(id);
        self.add_dialog = None;
        self.persist_config();
        self.sync_native_visibility(cx);
        cx.notify();
    }

    pub(super) fn render_add_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let form = self.add_dialog.as_ref()?;
        let weak_close = cx.entity().downgrade();
        let weak_toggle = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        let isolated = form.isolated_profile;

        Some(
            gpui_glint::components::FormDialog::new("web-add-app-dialog", "添加 Web 应用")
                .width(440.)
                .theme(self.theme)
                .submit_label("添加")
                .error(form.error.clone())
                .child(
                    gpui_glint::components::FieldRow::new("名称", form.name.clone())
                        .theme(self.theme),
                )
                .child(
                    gpui_glint::components::FieldRow::new("网址", form.url.clone())
                        .theme(self.theme),
                )
                .child(
                    gpui_glint::components::FieldRow::new("代理（可选）", form.proxy.clone())
                        .theme(self.theme),
                )
                .child(
                    gpui_glint::components::SettingRow::new(
                        "独立登录配置目录",
                        Switch::new("")
                            .checked(isolated)
                            .theme(self.theme)
                            .on_change(move |checked, _, cx| {
                                let _ = weak_toggle.update(cx, |this, cx| {
                                    if let Some(f) = this.add_dialog.as_mut() {
                                        f.isolated_profile = checked;
                                    }
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                    .description("开启后 Cookie 与默认站点隔离，适合多账号场景")
                    .theme(self.theme),
                )
                .on_cancel(move |_, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.close_add_dialog(cx);
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = weak_submit.update(cx, |this, cx| {
                        this.submit_add_dialog(cx);
                    });
                })
                .render(),
        )
    }

    pub(super) fn render_remove_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let app_id = self.pending_remove_app_id.as_deref()?;
        let app = self.apps.iter().find(|a| a.id == app_id)?;
        let tokens = self.theme.tokens();
        let weak_close = cx.entity().downgrade();

        let weak_confirm = cx.entity().downgrade();
        let detail = div()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(tokens.border_subtle))
            .bg(rgb(tokens.surface_subtle))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(tokens.text))
                    .child(SharedString::from(app.name.clone())),
            )
            .when(!app.url.is_empty(), |card| {
                card.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(tokens.text_muted))
                        .truncate()
                        .child(SharedString::from(app.url.clone())),
                )
            });

        Some(
            gpui_glint::components::ConfirmDialog::new("web-remove-app-dialog", "确认删除站点")
                .detail(detail)
                .description("将从 AI 网页侧边栏中移除该站点配置，后续可随时重新添加。")
                .confirm_label("删除")
                .danger(true)
                .width(420.)
                .theme(self.theme)
                .on_cancel(move |_, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.close_remove_dialog(cx);
                    });
                })
                .on_confirm(move |_, cx| {
                    let _ = weak_confirm.update(cx, |this, cx| {
                        this.confirm_remove_dialog(cx);
                    });
                })
                .render(),
        )
    }
}
