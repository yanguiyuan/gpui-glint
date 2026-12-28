use super::*;

impl AgentWorkspace {
    pub(super) fn append_shortcuts_section(
        &self,
        mut page: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme(cx).palette();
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
        let shortcut_card = || {
            div()
                .w_full()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .px_4()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
        };
        let group_title = |title: &str, caption: &str| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(caption.to_owned()),
                )
        };
        // Keep shortcut rows independent of the generic settings row's description layout.
        let mut common = shortcut_card();
        for (index, (title, key)) in [
            ("发送消息", "Enter".into()),
            ("换行", "Shift + Enter".into()),
            ("新建会话", format!("{modifier} + N")),
            ("搜索会话", format!("{modifier} + K")),
            ("打开设置", format!("{modifier} + ,")),
        ]
        .into_iter()
        .enumerate()
        {
            common = common.child(
                div()
                    .h(px(52.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_4()
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(rgb(p.border))
                    })
                    .child(div().flex_1().min_w_0().text_size(px(13.)).child(title))
                    .child(keycaps(key)),
            );
        }
        let mut project = shortcut_card();
        for action in crate::shortcuts::ProjectAction::ALL {
            let recording = self.provider_settings.shortcut_recording == Some(action);
            let shortcut_label = action.label(&self.history);
            let record_selector = format!("record-{}-shortcut", action.id());
            let reset_selector = format!("reset-{}-shortcut", action.id());
            project = project.child(
                div()
                    .py_4()
                    .when(action != crate::shortcuts::ProjectAction::Terminal, |row| {
                        row.border_t_1().border_color(rgb(p.border))
                    })
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_size(px(13.)).child(action.title()))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(action.description()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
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
                                        this.provider_settings.shortcut_recording =
                                            Some(action);
                                        this.provider_settings.shortcut_message = None;
                                        window.focus(&this.focus, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("恢复默认")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme(cx))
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
                    ),
            );
        }
        use crate::shortcuts::DefinitionModifier;
        let modifier = self.history.definition_modifier;
        let owner = cx.entity().downgrade();
        let project = project.child(
            div()
                .py_4()
                .border_t_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_size(px(13.)).child("跳转到 Go 定义"))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("按住修饰键悬停查看可跳转符号，左键打开定义"),
                        ),
                )
                .child(
                    SegmentedControl::new(DefinitionModifier::ALL.map(|modifier| {
                        SegmentOption::new(modifier.label()).debug_selector(format!(
                            "go-definition-modifier-{}",
                            modifier.label()
                        ))
                    }))
                    .id("go-definition-modifier")
                    .theme(self.theme(cx))
                    .selected(
                        DefinitionModifier::ALL
                            .iter()
                            .position(|key| *key == modifier)
                            .unwrap_or_default(),
                    )
                    .on_change(move |index, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.set_definition_modifier(
                                DefinitionModifier::ALL[index],
                                cx,
                            );
                        });
                    })
                    .render(),
                )
                .child(keycaps("左键".into()))
                .child(
                    Button::new("恢复默认")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .id("reset-go-definition-shortcut")
                        .debug_selector(|| "reset-go-definition-shortcut".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_definition_modifier(DefinitionModifier::default(), cx);
                        })),
                ),
        );
        let recording = self.provider_settings.shortcut_recording.is_some();
        let project = project
            .child(
                div()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if recording {
                        "按下包含 Ctrl、Alt 或 Command 的组合键，Esc 取消。"
                    } else {
                        "点击按键修改快捷键，更改后立即生效。"
                    }),
            )
            .when_some(
                self.provider_settings.shortcut_message.clone(),
                |card, message| {
                    card.child(
                        div()
                            .pb_3()
                            .text_size(px(11.))
                            .text_color(rgb(self.theme(cx).tokens().danger))
                            .child(message),
                    )
                },
            );
        page = page
            .debug_selector(|| "shortcuts-settings-page".into())
            .child(
                div()
                    .mt(px(-12.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("用键盘更快地发送消息、切换会话和进入项目。"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(group_title("消息与会话", "默认快捷键"))
                    .child(common),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(group_title("项目", "支持自定义"))
                    .child(project),
            );
        page
    }
}
