use super::*;

impl AgentWorkspace {
    pub(crate) fn settings_container(&self, page: gpui::Div) -> gpui::Div {
        settings_page_container(page)
    }

    pub(crate) fn overview_card(&self, cx: &App) -> gpui::Div {
        div()
            .w_full()
            .px_5()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(self.theme(cx).palette().border))
    }

    pub(crate) fn overview_row(&self, title: &str, description: String, value: String, cx: &App) -> gpui::Div {
        let muted = rgb(self.theme(cx).palette().text_muted);
        gpui_glint::components::SettingRow::new(
            title.to_owned(),
            div()
                .max_w(px(280.))
                .text_size(px(12.))
                .text_color(muted)
                .child(value),
        )
        .description(description)
        .theme(self.theme(cx))
        .render()
        .py_4()
        .gap_5()
    }

    pub(crate) fn theme_preset_gallery(
        &self,
        title: &'static str,
        presets: impl IntoIterator<Item = ThemePreset>,
        selected_for_mode: ThemePreset,
        ui_tokens: gpui_glint::theme::ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme(cx).palette();
        let active_theme = self.theme(cx);
        let is_active_group = active_theme.is_dark() == selected_for_mode.is_dark();
        let cards = presets.into_iter().map(|candidate| {
            let tp = candidate.palette();
            let tc = candidate.code_colors();
            let td = candidate.diff_colors();
            let is_selected = candidate == selected_for_mode;
            let is_active = candidate == active_theme;
            let card_id = SharedString::from(format!("theme-card-{}", candidate.id()));
            let selector = format!("theme-card-{}", candidate.id());
            let ring_border = if is_active {
                rgb(p.accent)
            } else if is_selected {
                gpui::rgba((p.accent << 8) | 0x8c)
            } else {
                rgb(ui_tokens.border_subtle)
            };
            let hover_border = if is_selected {
                rgb(p.accent)
            } else {
                rgb(ui_tokens.border_strong)
            };
            let dot_color = if candidate.is_dark() {
                gpui::rgba(0xffffff38)
            } else {
                gpui::rgba(0x00000024)
            };
            let bar = |w: f32, color: u32| div().w(px(w)).h(px(2.5)).rounded_full().bg(rgb(color));
            let liquid = candidate.is_liquid_glass();
            let preview_inner = div()
                .size_full()
                .rounded(px(if liquid { 7. } else { 6. }))
                .overflow_hidden()
                .when(liquid, |el| {
                    el.bg(gpui::linear_gradient(
                        135.0,
                        gpui::linear_color_stop(rgb(tp.preview_start), 0.0),
                        gpui::linear_color_stop(rgb(tp.preview_end), 1.0),
                    ))
                })
                .when(!liquid, |el| el.bg(rgb(tp.canvas)))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap(px(2.5))
                .child(
                    div()
                        .h(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(div().size(px(3.)).rounded_full().bg(dot_color))
                        .child(div().size(px(3.)).rounded_full().bg(dot_color))
                        .child(div().size(px(3.)).rounded_full().bg(dot_color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .gap(px(3.))
                        .child(
                            div()
                                .w(px(26.))
                                .h_full()
                                .rounded(px(if liquid { 5. } else { 3. }))
                                .bg(if liquid {
                                    gpui::rgba(candidate.panel_material())
                                } else {
                                    rgb(tp.panel).into()
                                })
                                .border_1()
                                .border_color(if liquid {
                                    gpui::rgba(candidate.glass_line())
                                } else {
                                    rgb(tp.border).into()
                                })
                                .p(px(2.5))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(bar(10., tp.text_muted))
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(1.5))
                                        .py(px(1.5))
                                        .rounded(px(if liquid { 999. } else { 2. }))
                                        .bg(rgb(tp.accent_tint))
                                        .child(bar(12., tp.accent)),
                                )
                                .child(bar(14., tp.text_muted))
                                .child(bar(9., tp.text_muted))
                                .child(bar(11., td.added_marker)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .rounded(px(if liquid { 5. } else { 3. }))
                                .bg(if liquid {
                                    gpui::rgba(candidate.workspace_material())
                                } else {
                                    rgb(tc.surface).into()
                                })
                                .border_1()
                                .border_color(if liquid {
                                    gpui::rgba(candidate.glass_line())
                                } else {
                                    rgb(tp.border).into()
                                })
                                .p(px(2.5))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .w(px(20.))
                                        .h(px(3.5))
                                        .rounded(px(if liquid { 999. } else { 1.5 }))
                                        .bg(rgb(tp.surface_subtle))
                                        .border_1()
                                        .border_color(if liquid {
                                            gpui::rgba(candidate.glass_line())
                                        } else {
                                            rgb(tp.border).into()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(bar(9., tc.key))
                                        .child(bar(14., tc.type_name))
                                        .child(bar(8., tc.text)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .pl(px(4.))
                                        .child(bar(7., tc.key))
                                        .child(bar(14., tc.string))
                                        .child(bar(7., tc.number)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .pl(px(4.))
                                        .child(bar(11., tc.type_name))
                                        .child(bar(9., tc.key))
                                        .child(bar(10., tc.text)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(2.))
                                        .py(px(1.))
                                        .rounded(px(1.5))
                                        .bg(rgb(td.added_row))
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(bar(10., td.added_marker))
                                        .child(bar(12., tc.string)),
                                ),
                        ),
                );
            let preview = div()
                .w(px(108.))
                .h(px(64.))
                .p(px(2.))
                .rounded(px(9.))
                .when(is_selected, |el| el.border_2())
                .when(!is_selected, |el| el.border_1())
                .border_color(ring_border)
                .hover(move |s| s.border_color(hover_border))
                .child(preview_inner);
            let card = div()
                .id(card_id)
                .debug_selector(move || selector.clone())
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .on_click(cx.listener(move |_, _, _, cx| {
                    gpui_glint::theme::set_active_theme(cx, candidate);
                }))
                .child(preview)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .text_size(px(11.5))
                        .when(is_selected, |el| {
                            el.font_weight(FontWeight::MEDIUM).text_color(rgb(p.text))
                        })
                        .when(!is_selected, |el| el.text_color(rgb(p.text_muted)))
                        .when(is_selected, |el| {
                            el.child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(if is_active {
                                        rgb(p.accent)
                                    } else {
                                        gpui::rgba((p.accent << 8) | 0x8c)
                                    }),
                            )
                        })
                        .child(candidate.name()),
                );
            Tooltip::new(card, candidate.description())
                .theme(self.theme(cx))
                .render(cx)
        });
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(if is_active_group {
                                p.accent
                            } else {
                                p.text_muted
                            }))
                            .child(if is_active_group {
                                format!("当前使用：{}", selected_for_mode.name())
                            } else {
                                format!("切换默认：{}", selected_for_mode.name())
                            }),
                    ),
            )
            .child(div().flex().flex_wrap().gap_2().children(cards))
    }

    pub(crate) fn commit_prompt_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let p = theme.palette();
        let editor = self.provider_settings.commit_prompt.read(cx);
        let settings = &self.history.commit_message;
        let custom = settings.custom_prompt();
        let changed = editor.value() != settings.prompt();
        let can_save = changed && !editor.is_composing();
        let can_reset = (changed || custom) && !editor.is_composing();
        let status = if changed {
            "未保存"
        } else if custom {
            "自定义提示语"
        } else {
            "内置提示语"
        };

        let save = Button::new("保存")
            .size(ButtonSize::Small)
            .theme(theme)
            .when(!can_save, |button| button.disabled())
            .render()
            .debug_selector(|| "save-commit-prompt".into())
            .when(can_save, |button| {
                button.on_click(cx.listener(|this, _, _, cx| {
                    let draft = this.provider_settings.commit_prompt.read(cx).value().trim();
                    this.history.commit_message.prompt = if draft == commit_message::DEFAULT_PROMPT
                    {
                        String::new()
                    } else {
                        draft.to_owned()
                    };
                    this.sync_saved_commit_prompt(cx);
                }))
            });
        let reset = Button::new("恢复默认")
            .kind(ButtonKind::Plain)
            .size(ButtonSize::Small)
            .theme(theme)
            .when(!can_reset, |button| button.disabled())
            .render()
            .debug_selector(|| "reset-commit-prompt".into())
            .when(can_reset, |button| {
                button.on_click(cx.listener(|this, _, _, cx| {
                    this.history.commit_message.prompt.clear();
                    this.sync_saved_commit_prompt(cx);
                }))
            });

        self.overview_card(cx)
            .child(
                self.overview_row(
                    "生成提示语",
                    "提交框中的魔法棒会按这段提示语生成提交信息。留空保存会使用内置提示语。".into(),
                    status.into(),
                    cx,
                )
                .debug_selector(|| "commit-prompt-status".into()),
            )
            .child(
                div()
                    .id("commit-prompt-editor")
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .px_3()
                    .py_2()
                    .child(self.provider_settings.commit_prompt.clone()),
            )
            .child(
                div()
                    .pt_3()
                    .pb_4()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(reset)
                    .child(save),
            )
    }

    pub(crate) fn sync_saved_commit_prompt(&mut self, cx: &mut Context<Self>) {
        let prompt = self.history.commit_message.prompt().to_owned();
        if self.provider_settings.commit_prompt.read(cx).value() != prompt {
            self.provider_settings
                .commit_prompt
                .update(cx, |editor, cx| editor.set_value(prompt, cx));
        }
        self.save(cx);
        cx.notify();
    }
}
