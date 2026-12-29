//! [`SettingsContributor`] adapter exposing Vault preferences to a host Settings shell.

use super::VaultPage;
use gpui::{
    AnyElement, App, Entity, FontWeight, Subscription, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Icon, SettingsContributor, SettingsSectionItem, Switch,
    settings_card, settings_page_container,
};
use std::rc::Rc;

pub const VAULT_SETTINGS_ITEM_ID: &str = "vault.general";

pub struct VaultSettingsContributor {
    vault: Entity<VaultPage>,
}

impl VaultSettingsContributor {
    pub fn new(vault: Entity<VaultPage>) -> Self {
        Self { vault }
    }
}

impl SettingsContributor for VaultSettingsContributor {
    fn contributor_id(&self) -> &'static str {
        "glint-vault"
    }

    fn items(&self, _cx: &App) -> Vec<SettingsSectionItem> {
        vec![
            SettingsSectionItem::new(VAULT_SETTINGS_ITEM_ID, "密码箱", Icon::Key)
                .keywords("vault password secrets credentials 密码箱 密码 凭据")
                .order(60)
                .debug_selector("settings-section-vault"),
        ]
    }

    fn render_page(
        &self,
        item_id: &str,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if item_id != VAULT_SETTINGS_ITEM_ID {
            return None;
        }
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let vault_state = self.vault.read(cx);
        let unlocked = vault_state.is_unlocked();
        let initialized = vault_state.is_initialized();
        let no_master = vault_state.no_master_password_enabled();
        let status_label = if unlocked {
            "已解锁"
        } else if initialized {
            "已锁定"
        } else {
            "未创建"
        };
        let vault_entity = self.vault.clone();
        let vault_toggle = self.vault.clone();

        let card = settings_card(theme)
            .child(
                div()
                    .py_4()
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
                            .child("当前状态")
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if unlocked {
                                        "凭据已解锁，已配置环境变量标识的条目会注入新启动的本地终端与命令。"
                                    } else if initialized {
                                        "密码箱已锁定，解锁后可查看账号与注入环境变量。"
                                    } else {
                                        "尚未初始化密码箱。"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child(status_label),
                    )
                    .child(
                        Button::new(if unlocked {
                            "立即锁定"
                        } else if no_master {
                            "立即解锁"
                        } else {
                            "打开密码箱"
                        })
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .debug_selector(|| "settings-vault-action".into())
                        .on_click(move |_, _, cx| {
                            vault_entity.update(cx, |vault, cx| {
                                if vault.is_unlocked() {
                                    vault.lock(cx);
                                } else if vault.no_master_password_enabled() {
                                    vault.unlock_passwordless_now(cx);
                                } else {
                                    vault.request_navigation(cx);
                                }
                            });
                        }),
                    ),
            )
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                div()
                    .py_4()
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
                            .child("无需主密码")
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("开启后启动应用时自动解锁密码箱，并自动注入已配置的环境变量；关闭后需输入主密码解锁。"),
                            ),
                    )
                    .child(
                        Switch::new("启用")
                            .checked(no_master)
                            .theme(theme)
                            .on_change(move |enabled, _, cx| {
                                vault_toggle.update(cx, |vault, cx| {
                                    vault.set_no_master_password(enabled, cx);
                                    let needs_nav = (enabled && !vault.is_unlocked())
                                        || (!enabled && vault.is_unlocked());
                                    if needs_nav {
                                        vault.request_navigation(cx);
                                    }
                                });
                            })
                            .render()
                            .debug_selector(|| "settings-vault-no-master-password".into()),
                    ),
            );

        let page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("密码箱"),
            )
            .child(
                div()
                    .mt_4()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("密码箱"),
            )
            .child(card);

        Some(settings_page_container(page).into_any_element())
    }

    fn observe(&self, on_change: Rc<dyn Fn(&mut App)>, cx: &mut App) -> Vec<Subscription> {
        vec![cx.observe(&self.vault, move |_, cx| on_change(cx))]
    }
}
