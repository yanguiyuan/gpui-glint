//! [`SettingsContributor`] adapter exposing Vault preferences to a host Settings shell.

use super::VaultPage;
use gpui::{AnyElement, App, Entity, IntoElement, Subscription, Window, prelude::*};
use gpui_glint::components::{
    BadgeTone, Button, ButtonKind, ButtonSize, Icon, SettingsCard, SettingsContributor,
    SettingsPage, SettingsPageHeader, SettingsRow, SettingsSection, SettingsSectionItem, Switch,
    ToneBadge,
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
        let status_tone = if unlocked {
            BadgeTone::Success
        } else {
            BadgeTone::Neutral
        };
        let status_desc = if unlocked {
            "凭据已解锁，已配置环境变量标识的条目会注入新启动的本地终端与命令。"
        } else if initialized {
            "密码箱已锁定，解锁后可查看账号与注入环境变量。"
        } else {
            "尚未初始化密码箱。"
        };
        let vault_entity = self.vault.clone();
        let vault_toggle = self.vault.clone();

        let card = SettingsCard::new(theme)
            .row(
                SettingsRow::new("当前状态", theme)
                    .description(status_desc)
                    .trailing(ToneBadge::new(status_label).tone(status_tone).theme(theme).render())
                    .trailing(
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
            .row(
                SettingsRow::new("无需主密码", theme)
                    .description("开启后启动应用时自动解锁密码箱，并自动注入已配置的环境变量；关闭后需输入主密码解锁。")
                    .trailing(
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

        let page = SettingsPage::new(
            SettingsPageHeader::new("密码箱", theme)
                .subtitle("管理本地凭据解锁状态与终端环境变量自动注入。"),
        )
        .child(SettingsSection::new("安全与解锁", theme).child(card));

        Some(page.into_any_element())
    }

    fn observe(&self, on_change: Rc<dyn Fn(&mut App)>, cx: &mut App) -> Vec<Subscription> {
        vec![cx.observe(&self.vault, move |_, cx| on_change(cx))]
    }
}
