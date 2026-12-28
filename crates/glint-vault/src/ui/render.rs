use super::*;

impl VaultPage {
    fn enable_master_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let theme = self.theme(cx);
        if !self.enabling_master {
            return None;
        }
        let weak = cx.entity().downgrade();
        Some(
            Dialog::new(
                "vault-enable-master-dialog",
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("开启主密码保护"),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme.palette().text_muted))
                            .child("开启后下次启动应用需输入主密码解锁。请妥善保管主密码，遗忘后无法恢复。"),
                    )
                    .child(
                        InputField::new("")
                            .label("新主密码 · 至少 12 个字符")
                            .control(self.new_master.clone())
                            .theme(theme)
                            .render()
                            .w_full(),
                    )
                    .child(
                        InputField::new("")
                            .label("确认新主密码")
                            .control(self.new_master_confirm.clone())
                            .theme(theme)
                            .render()
                            .w_full(),
                    )
                    .when_some(self.notice.clone(), |dialog, notice| {
                        dialog.child(
                            div()
                                .text_color(rgb(theme.tokens().danger))
                                .child(notice),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("确认开启")
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "vault-confirm-enable-master".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let pwd = Zeroizing::new(
                                            this.new_master.read(cx).value().to_string(),
                                        );
                                        if pwd.as_str()
                                            != this.new_master_confirm.read(cx).value()
                                        {
                                            this.notice = Some("两次输入的主密码不一致".into());
                                            cx.notify();
                                            return;
                                        }
                                        if let Some(vault) = this.vault.as_mut() {
                                            match vault.enable_master_password(&pwd) {
                                                Ok(()) => {
                                                    this.no_master_password = false;
                                                    this.enabling_master = false;
                                                    this.notice = None;
                                                    this.new_master.update(cx, |e, cx| {
                                                        e.set_value("", cx)
                                                    });
                                                    this.new_master_confirm.update(cx, |e, cx| {
                                                        e.set_value("", cx)
                                                    });
                                                    this.toasts.update(cx, |host, cx| {
                                                        host.push(
                                                            Toast::new("已开启主密码保护")
                                                                .kind(ToastKind::Success)
                                                                .duration(Some(
                                                                    Duration::from_secs(3),
                                                                )),
                                                            cx,
                                                        )
                                                    });
                                                }
                                                Err(error) => this.notice = Some(error),
                                            }
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("取消")
                                    .kind(ButtonKind::Gray)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.enabling_master = false;
                                        this.notice = None;
                                        this.new_master
                                            .update(cx, |e, cx| e.set_value("", cx));
                                        this.new_master_confirm
                                            .update(cx, |e, cx| e.set_value("", cx));
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .theme(theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.enabling_master = false;
                    this.notice = None;
                    cx.notify();
                });
            })
            .render(),
        )
    }

    fn field(&self, index: usize, label: &str, theme: ThemePreset) -> gpui::Div {
        InputField::new("")
            .label(SharedString::from(label.to_owned()))
            .control(self.fields[index].clone())
            .theme(theme)
            .render()
            .w_full()
    }
    fn locked_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let p = theme.palette();
        let busy = self.unlock_task.is_some();
        let passwordless_create = !self.initialized && self.no_master_password;
        let weak = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .w_full()
                    .max_w(px(390.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(Icon::Key.render(32.).text_color(rgb(p.accent)))
                    .child(
                        div()
                            .text_size(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.initialized {
                                "解锁密码箱"
                            } else {
                                "创建你的密码箱"
                            }),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.text_muted))
                            .child(if passwordless_create {
                                "无需设置主密码，直接创建并在打开应用时自动解锁。"
                            } else if self.initialized && self.pending_disable_master {
                                "验证一次当前主密码以关闭主密码保护，之后打开将自动解锁。"
                            } else if self.initialized {
                                "输入主密码，查看保存在本机的账号。"
                            } else {
                                "请妥善保管主密码，遗忘后无法恢复。"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py_1()
                            .child(
                                Switch::new("无需主密码")
                                    .checked(
                                        self.no_master_password || self.pending_disable_master,
                                    )
                                    .theme(theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            if this.initialized {
                                                this.pending_disable_master = enabled;
                                                if !enabled && this.no_master_password {
                                                    let _ = this.store.set_no_master_password(false);
                                                    this.no_master_password = false;
                                                }
                                                this.notice = enabled.then(|| {
                                                    "验证一次当前主密码后将关闭主密码保护。"
                                                        .into()
                                                });
                                            } else {
                                                this.no_master_password = enabled;
                                                this.notice = None;
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .render()
                                    .debug_selector(|| "vault-no-master-password-locked".into()),
                            ),
                    )
                    .when(!passwordless_create, |page| {
                        page.child(
                            InputField::new("")
                                .label(if self.initialized {
                                    "主密码"
                                } else {
                                    "主密码 · 至少 12 个字符"
                                })
                                .control(self.master.clone())
                                .theme(theme)
                                .render()
                                .w_full(),
                        )
                        .when(!self.initialized, |page| {
                            page.child(
                                InputField::new("")
                                    .label("确认主密码")
                                    .control(self.confirmation.clone())
                                    .theme(theme)
                                    .render()
                                    .w_full(),
                            )
                        })
                    })
                    .when_some(self.notice.clone(), |page, notice| {
                        page.child(div().text_color(rgb(p.text_muted)).child(notice))
                    })
                    .child(
                        Button::new(if busy {
                            "正在解锁…"
                        } else if passwordless_create {
                            "创建并进入密码箱"
                        } else if self.initialized && self.pending_disable_master {
                            "解锁并关闭主密码"
                        } else if self.initialized {
                            "解锁"
                        } else {
                            "创建密码箱"
                        })
                        .theme(theme)
                        .when(busy || !self.storage_ok, |button| button.disabled())
                        .render()
                        .debug_selector(|| "vault-unlock".into())
                        .on_click(cx.listener(|this, _, _, cx| this.unlock(cx))),
                    ),
            )
    }
}
impl Render for VaultPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        if self.browser_pending.is_some() && !self.browser_focus.is_focused(window) {
            window.focus(&self.browser_focus, cx);
        }
        let p = theme.palette();
        let content = match self.vault.as_ref() {
            None => self.locked_page(cx),
            Some(vault) => {
                let query = self.search.read(cx).value().to_lowercase();
                let entries: Vec<_> = vault
                    .entries()
                    .iter()
                    .filter(|entry| {
                        query.is_empty()
                            || entry.title.to_lowercase().contains(&query)
                            || entry.username.to_lowercase().contains(&query)
                            || entry.website.to_lowercase().contains(&query)
                    })
                    .map(|entry| {
                        (
                            entry.id.clone(),
                            entry.title.clone(),
                            entry.username.clone(),
                        )
                    })
                    .collect();
                let mut list = div()
                    .id("vault-entries")
                    .w(px(250.))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(rgb(p.border))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("全部条目 · {}", entries.len())),
                    )
                    .child(
                        SearchInput::new("搜索密码箱")
                            .control(self.search.clone())
                            .width(224.)
                            .theme(theme)
                            .render(),
                    );
                for (id, title, username) in entries {
                    let active = self.selected.as_ref() == Some(&id);
                    let selected = id.clone();
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("vault-entry:{id}")))
                            .p_3()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(active, |row| row.bg(rgb(p.accent_tint)))
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(username),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select(Some(selected.clone()), false, cx)
                            })),
                    );
                }
                let details = if !self.editing {
                    gpui_glint::components::EmptyState::new("选择一个条目，或添加第一个密码")
                        .icon(Icon::Key)
                        .icon_size(28.)
                        .icon_color(p.text_muted)
                        .theme(theme)
                        .action(
                            Button::new("添加密码")
                                .theme(theme)
                                .render()
                                .debug_selector(|| "vault-add-empty".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.select(None, false, cx)
                                })),
                        )
                        .render_div()
                        .id("vault-empty")
                        .into_any_element()
                } else {
                    let weak = cx.entity().downgrade();
                    let delete_confirmation = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child("确定删除这个密码条目？")
                        .child(
                            Button::new("删除条目")
                                .kind(ButtonKind::Danger)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let (Some(vault), Some(id)) =
                                        (this.vault.as_mut(), this.selected.clone())
                                    {
                                        match vault.delete(&id) {
                                            Ok(()) => {
                                                this.sync_environment();
                                                this.select(None, true, cx);
                                                this.editing = false;
                                            }
                                            Err(error) => this.notice = Some(error),
                                        }
                                    }
                                    this.deleting = false;
                                    cx.notify();
                                })),
                        );
                    div()
                    .id("vault-details")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(650.))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if self.selected.is_some() {
                                        "账号详情"
                                    } else {
                                        "添加密码"
                                    }),
                            )
                            .child(self.field(0, "名称", theme))
                            .child(self.field(1, "账号", theme))
                            .child(self.field(2, "密码", theme))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        Button::new(if self.revealed {
                                            "隐藏密码"
                                        } else {
                                            "显示密码"
                                        })
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Small)
                                        .theme(theme)
                                        .render()
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.revealed = !this.revealed;
                                                this.fields[2].update(cx, |field, cx| {
                                                    field.set_masked(!this.revealed, cx)
                                                });
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new("复制密码")
                                            .kind(ButtonKind::Gray)
                                            .size(ButtonSize::Small)
                                            .theme(theme)
                                            .render()
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.copy_password(cx)
                                                }),
                                            ),
                                    )
                                    .child(
                                        Button::new("生成密码 · 24 位")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                match generate_password(24) {
                                                    Ok(password) => {
                                                        this.fields[2].update(cx, |field, cx| {
                                                            field.set_value(
                                                                password.as_str().to_owned(),
                                                                cx,
                                                            )
                                                        })
                                                    }
                                                    Err(error) => this.notice = Some(error),
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(self.field(3, "网站", theme))
                            .child(self.field(5, "环境变量标识（可选，自动转大写）", theme))
                            .child(div().text_size(px(12.)).child("解锁后注入新启动的本地 Agent 终端 / 命令：GLINT_标识_PWD。修改或锁定后，已启动的进程需重启。"))
                            .child(self.field(4, "备注", theme))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_3()
                                    .child(
                                        Button::new("保存条目")
                                            .theme(theme)
                                            .render()
                                            .debug_selector(|| "vault-save".into())
                                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                                    )
                                    .child(
                                        Button::new("取消修改")
                                            .kind(ButtonKind::Gray)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.select(this.selected.clone(), true, cx)
                                            })),
                                    )
                                    .when(self.selected.is_some(), |row| {
                                        row.child(
                                            Popover::new(
                                                "vault-delete",
                                                Button::new("删除")
                                                    .kind(ButtonKind::Plain)
                                                    .theme(theme)
                                                    .render(),
                                                delete_confirmation,
                                            )
                                            .open(self.deleting)
                                            .theme(theme)
                                            .on_open_change(move |open, _, cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.deleting = open;
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("vault-toolbar")
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .p_4()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(Icon::Key.render(20.).text_color(rgb(p.accent)))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("密码箱"))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("本机加密 · 本次运行已解锁"),
                            )
                            .child(div().flex_1())
                            .child(self.browser_settings(cx))
                            .child(
                                Button::new("添加密码")
                                    .kind(ButtonKind::Gray)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "vault-add-toolbar".into())
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.select(None, false, cx)),
                                    ),
                            )
                            .child(
                                IconButton::new(Icon::Refresh, "让浏览器连接这个窗口")
                                    .theme(theme)
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.connect_browser(cx)),
                                    ),
                            )
                            .child(
                                IconButton::new(Icon::Shield, "立即锁定")
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| this.lock(cx))),
                            ),
                    )
                    .when_some(self.notice.clone(), |page, notice| {
                        page.child(div().px_4().py_2().bg(rgb(p.surface_subtle)).child(notice))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .child(div().flex_1().min_w_0().child(details)),
                    )
            }
        };
        div()
            .relative()
            .track_focus(&self.browser_focus)
            .size_full()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_size(px(13.))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.browser_pending.is_some() && event.keystroke.key == "escape" {
                    this.reply_browser(false, cx);
                    cx.stop_propagation();
                }
            }))
            .child(content)
            .child(self.toasts.clone())
            .children(self.browser_dialog(cx))
            .children(self.enable_master_dialog(cx))
    }
}

