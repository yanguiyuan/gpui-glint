use super::*;
use crate::browser;

impl VaultPage {
    pub(super) fn connect_browser(&mut self, cx: &mut Context<Self>) {
        if self.vault.is_none() {
            return;
        }
        match Bridge::start(self.store.path()) {
            Ok(bridge) => {
                self.bridge = Some(bridge);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }
    pub(super) fn browser_tick(&mut self, cx: &mut Context<Self>) {
        if self
            .browser_pending
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(55))
        {
            self.reply_browser(false, cx);
        }
        let requests: Vec<_> = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.pending.try_iter().take(8).collect())
            .unwrap_or_default();
        for pending in requests {
            self.handle_browser_request(pending, cx);
        }
    }
    pub(super) fn handle_browser_request(&mut self, pending: Pending, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.as_ref() else {
            let _ = pending.respond.send(Reply::error("密码箱已锁定"));
            return;
        };
        let match_website = self.store.browser_match_website().unwrap_or(true);
        if pending.request.op == "list" {
            let offset = pending.request.offset.unwrap_or(0).min(10000);
            let entries: Vec<_> = vault
                .entries()
                .iter()
                .filter(|entry| {
                    !match_website || browser::matches(&entry.website, &pending.request.origin)
                })
                .skip(offset)
                .take(51)
                .collect();
            let next_offset = (entries.len() > 50).then_some(offset + 50);
            let matches: Vec<_> = entries.iter().take(50).map(|entry| serde_json::json!({"id":entry.id,"title":entry.title,"username":entry.username})).collect();
            let _ = pending
                .respond
                .send(Reply(serde_json::json!({"ok":true,"entries":matches,"next_offset":next_offset,"match_website":match_website})));
        } else if self.browser_pending.is_some() {
            let _ = pending.respond.send(Reply::error("请先处理当前填充请求"));
        } else if vault.entries().iter().any(|entry| {
            Some(&entry.id) == pending.request.entry_id.as_ref()
                && (!match_website || browser::matches(&entry.website, &pending.request.origin))
        }) {
            self.browser_pending = Some((pending, Instant::now()));
            // Read the shared preference for every request so disabling it
            // in another host takes effect without relying on the UI cache.
            if self.store.browser_auto_approve().unwrap_or(false) {
                self.reply_browser(true, cx);
                return;
            }
            cx.emit(VaultEvent::BrowserFillRequested);
            cx.activate(true);
            cx.notify();
        } else {
            let _ = pending.respond.send(Reply::error("该条目不属于当前网站"));
        }
    }
    pub(super) fn set_browser_auto_approve(&mut self, enabled: bool, cx: &mut Context<Self>) {
        match self.store.set_browser_auto_approve(enabled) {
            Ok(()) => self.browser_auto_approve = enabled,
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }
    pub(super) fn browser_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let weak = cx.entity().downgrade();
        let theme = self.theme(cx);
        let match_owner = weak.clone();
        let master_owner = weak.clone();
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .child(
                Switch::new("无需主密码")
                    .checked(self.no_master_password)
                    .theme(theme)
                    .on_change(move |enabled, _, cx| {
                        let _ = master_owner.update(cx, |this, cx| {
                            this.set_no_master_password(enabled, cx);
                        });
                    })
                    .render()
                    .debug_selector(|| "vault-no-master-password".into()),
            )
            .child(
                Switch::new("浏览器操作免二次确认")
                    .checked(self.browser_auto_approve)
                    .theme(theme)
                    .on_change(move |enabled, _, cx| {
                        let _ =
                            weak.update(cx, |this, cx| this.set_browser_auto_approve(enabled, cx));
                    })
                    .render()
                    .debug_selector(|| "vault-browser-auto-approve".into()),
            )
            .child(
                Switch::new("按当前网址匹配账号")
                    .checked(self.browser_match_website)
                    .theme(theme)
                    .on_change(move |enabled, _, cx| {
                        let _ = match_owner.update(cx, |this, cx| {
                            match this.store.set_browser_match_website(enabled) {
                                Ok(()) => this.browser_match_website = enabled,
                                Err(error) => this.notice = Some(error),
                            }
                            cx.notify();
                        });
                    })
                    .render()
                    .debug_selector(|| "vault-browser-match-website".into()),
            )
    }
    pub(super) fn reply_browser(&mut self, approved: bool, cx: &mut Context<Self>) {
        let Some((pending, _)) = self.browser_pending.take() else {
            return;
        };
        let reply = if approved {
            let match_website = self.store.browser_match_website().unwrap_or(true);
            match self.vault.as_ref().and_then(|vault| {
                vault.entries().iter().find(|entry| {
                    Some(&entry.id) == pending.request.entry_id.as_ref()
                        && (!match_website
                            || browser::matches(&entry.website, &pending.request.origin))
                })
            }) {
                Some(entry) if pending.request.op == "copy" => {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.password.clone()));
                    self.clipboard = Some((
                        Sha256::digest(entry.password.as_bytes()).into(),
                        Instant::now(),
                    ));
                    Reply(serde_json::json!({"ok":true,"copied":true}))
                }
                Some(entry) => Reply(
                    serde_json::json!({"ok":true,"origin":pending.request.origin,"username":entry.username,"password":entry.password}),
                ),
                None => Reply::error("密码箱已锁定或条目已改变"),
            }
        } else {
            Reply::error("已取消操作")
        };
        let _ = pending.respond.send(reply);

        cx.notify();
    }
    pub(super) fn browser_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (pending, _) = self.browser_pending.as_ref()?;
        let copying = pending.request.op == "copy";
        let title = self
            .vault
            .as_ref()?
            .entries()
            .iter()
            .find(|entry| Some(&entry.id) == pending.request.entry_id.as_ref())?
            .title
            .clone();
        let theme = self.theme(cx);
        let weak = cx.entity().downgrade();
        Some(
            Dialog::new(
                "vault-browser-confirm",
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if copying {
                                "允许复制密码？"
                            } else {
                                "允许浏览器填充密码？"
                            }),
                    )
                    .child(pending.request.origin.clone())
                    .child(title)
                    .child(
                        div()
                            .text_color(rgb(theme.palette().text_muted))
                            .child(if copying {
                                "将所选账号的密码复制到系统剪贴板，随后可手动粘贴。"
                            } else {
                                "仅将所选账号交给这个网站，不会自动提交登录。"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new(if copying {
                                    "允许本次复制"
                                } else {
                                    "允许本次填充"
                                })
                                .theme(theme)
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.reply_browser(true, cx)),
                                ),
                            )
                            .child(
                                Button::new("取消")
                                    .kind(ButtonKind::Gray)
                                    .theme(theme)
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.reply_browser(false, cx)),
                                    ),
                            ),
                    ),
            )
            .theme(theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.reply_browser(false, cx));
            })
            .render(),
        )
    }

}
