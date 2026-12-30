use super::*;
use gpui_glint::components::{
    BannerTone, SettingsCard, SettingsNotice, SettingsPage, SettingsPageHeader, SettingsRow,
    SettingsSection,
};

impl AgentWorkspace {
    pub(super) fn shortcuts_settings_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let p = theme.palette();
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let keycaps = |label: String| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .children(
                    label
                        .split(" + ")
                        .map(|key| {
                            div()
                                .min_w(px(28.))
                                .h(px(28.))
                                .px_2()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.panel))
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .font_weight(FontWeight::MEDIUM)
                                .child(key.to_owned())
                        })
                        .collect::<Vec<_>>(),
                )
        };

        let mut common = SettingsCard::new(theme);
        for (title, key) in [
            ("发送消息", "Enter".into()),
            ("换行", "Shift + Enter".into()),
            ("新建会话", format!("{modifier} + N")),
            ("搜索会话", format!("{modifier} + K")),
            ("打开设置", format!("{modifier} + ,")),
        ] {
            common = common.row(SettingsRow::new(title, theme).trailing(keycaps(key)));
        }

        let mut project = SettingsCard::new(theme);
        for action in crate::shortcuts::ProjectAction::ALL {
            let recording = self.provider_settings.shortcut_recording == Some(action);
            let shortcut_label = action.label(&self.history);
            let record_selector = format!("record-{}-shortcut", action.id());
            let reset_selector = format!("reset-{}-shortcut", action.id());
            project = project.row(
                SettingsRow::new(action.title(), theme)
                    .description(action.description())
                    .wrap()
                    .trailing(
                        div()
                            .id(SharedString::from(format!(
                                "{}-shortcut-trigger",
                                action.id()
                            )))
                            .debug_selector(move || record_selector.clone())
                            .cursor_pointer()
                            .rounded(px(6.))
                            .p_1()
                            .bg(rgb(if recording {
                                p.accent_tint
                            } else {
                                p.surface
                            }))
                            .hover(|style| style.bg(rgb(p.accent_tint)))
                            .child(if recording {
                                div()
                                    .h(px(28.))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.accent))
                                    .child("请按组合键…")
                            } else {
                                keycaps(shortcut_label)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.provider_settings.shortcut_recording = Some(action);
                                this.provider_settings.shortcut_message = None;
                                window.focus(&this.focus, cx);
                                cx.notify();
                            })),
                    )
                    .trailing(
                        Button::new("恢复默认")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id(SharedString::from(format!(
                                "reset-{}-shortcut",
                                action.id()
                            )))
                            .debug_selector(move || reset_selector.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reset_project_shortcut(action, cx)
                            })),
                    ),
            );
        }

        use crate::shortcuts::DefinitionModifier;
        let modifier = self.history.definition_modifier;
        let owner = cx.entity().downgrade();
        let recording = self.provider_settings.shortcut_recording.is_some();
        project = project
            .row(
                SettingsRow::new("跳转到 Go 定义", theme)
                    .description("按住修饰键悬停查看可跳转符号，左键打开定义")
                    .wrap()
                    .trailing(
                        SegmentedControl::new(DefinitionModifier::ALL.map(|modifier| {
                            SegmentOption::new(modifier.label()).debug_selector(format!(
                                "go-definition-modifier-{}",
                                modifier.label()
                            ))
                        }))
                        .id("go-definition-modifier")
                        .theme(theme)
                        .selected(
                            DefinitionModifier::ALL
                                .iter()
                                .position(|key| *key == modifier)
                                .unwrap_or_default(),
                        )
                        .on_change(move |index, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.set_definition_modifier(DefinitionModifier::ALL[index], cx);
                            });
                        })
                        .render(),
                    )
                    .trailing(keycaps("左键".into()))
                    .trailing(
                        Button::new("恢复默认")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("reset-go-definition-shortcut")
                            .debug_selector(|| "reset-go-definition-shortcut".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_definition_modifier(DefinitionModifier::default(), cx);
                            })),
                    ),
            )
            .row(
                div()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(if recording {
                        "按下包含 Ctrl、Alt 或 Command 的组合键，Esc 取消。"
                    } else {
                        "点击按键修改快捷键，更改后立即生效。"
                    }),
            )
            .when_some_raw(
                self.provider_settings.shortcut_message.clone(),
                |message| {
                    div().pb_3().child(
                        SettingsNotice::new(message, theme).tone(BannerTone::Danger),
                    )
                },
            );

        SettingsPage::new(
            SettingsPageHeader::new("键盘快捷键", theme)
                .subtitle("用键盘更快地发送消息、切换会话和进入项目。"),
        )
        .debug_selector("shortcuts-settings-page")
        .child(
            SettingsSection::new("消息与会话", theme)
                .caption("默认快捷键")
                .child(common),
        )
        .child(
            SettingsSection::new("项目", theme)
                .caption("支持自定义")
                .child(project),
        )
        .render()
    }
}
