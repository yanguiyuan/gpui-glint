use super::super::*;

impl Workbench {
    pub(crate) fn proxy_settings_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.workspace.proxies.is_empty() {
            return div()
                .p_6()
                .child("新建代理后，可在环境设置中绑定；多个环境可以共用同一代理。");
        }
        let index = self.proxy.editing;
        let profile = &self.workspace.proxies[index];
        let input = &self.proxy.profile_inputs[index];
        let p = self.theme.palette();
        let bound = self
            .workspace
            .environments
            .iter()
            .filter(|env| env.variables.proxy_id.as_ref() == Some(&profile.id))
            .map(|env| env.name.clone())
            .collect::<Vec<_>>();
        let owner = cx.entity().downgrade();
        let dirty = self.proxy.profile_names[index].read(cx).value().trim() != profile.name
            || self.profile_draft(index, cx).as_ref().ok() != Some(&profile.settings);
        let type_owner = owner.clone();
        let basic_card = div()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("基本信息"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(if input.enabled {
                                        "环境代理已启用"
                                    } else {
                                        "环境代理已停用"
                                    }),
                            )
                            .child(
                                Switch::new("")
                                    .checked(input.enabled)
                                    .theme(self.theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.proxy.profile_inputs[index].enabled = enabled;
                                            this.variables.error = None;
                                            cx.notify();
                                        });
                                    })
                                    .render()
                                    .id("environment-proxy-enabled")
                                    .debug_selector(|| "environment-proxy-enabled".into()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(52.))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted))
                                    .child("名称"),
                            )
                            .child(
                                gpui_glint::components::InputField::new("代理名称")
                                    .control(self.proxy.profile_names[index].clone())
                                    .width(260.)
                                    .theme(self.theme)
                                    .render(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted))
                                    .child("类型"),
                            )
                            .child(
                                SegmentedControl::new([
                                    SegmentOption::new("内置映射"),
                                    SegmentOption::new("外部代理"),
                                ])
                                .id("environment-proxy-built-in")
                                .compact()
                                .selected(usize::from(!input.built_in))
                                .theme(self.theme)
                                .on_change(move |mode, _, cx| {
                                    let _ = type_owner.update(cx, |this, cx| {
                                        this.proxy.profile_inputs[index].built_in = mode == 0;
                                        this.variables.error = None;
                                        cx.notify();
                                    });
                                })
                                .render()
                                .debug_selector(|| "environment-proxy-built-in".into()),
                            ),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if bound.is_empty() {
                        "尚未绑定环境".into()
                    } else {
                        format!("已绑定环境（{}）", bound.len())
                    })
                    .children(bound.into_iter().map(|name| {
                        div()
                            .min_w_0()
                            .max_w_full()
                            .truncate()
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(rgb(p.surface_subtle))
                            .text_color(rgb(p.text))
                            .child(name)
                    })),
            );
        let footer = div()
            .id("proxy-settings-footer")
            .debug_selector(|| "proxy-settings-footer".into())
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .px_6()
            .py_3()
            .child(
                div()
                    .w_full()
                    .max_w(px(980.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when_some(self.variables.error.clone(), |body, error| {
                        body.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(self.theme.tokens().danger))
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("保存代理")
                                    .size(ButtonSize::Small)
                                    .when(!dirty, |button| button.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "proxy-save".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_proxy_profile(cx)
                                    })),
                            )
                            .child(
                                Button::new("丢弃修改")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .when(!dirty, |button| button.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let profile = this.workspace.proxies[index].clone();
                                        this.proxy.profile_inputs[index] =
                                            this.new_proxy_input(&profile.settings, cx);
                                        this.proxy.profile_names[index].update(cx, |entry, cx| {
                                            entry.set_value(profile.name, cx)
                                        });
                                        this.variables.error = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .pl_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(if dirty { p.accent } else { p.text_muted }))
                                    .child(if dirty {
                                        "有未保存修改"
                                    } else {
                                        "已保存"
                                    }),
                            )
                            .child(div().flex_1())
                            .child(self.proxy_delete_popover(cx)),
                    ),
            );
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("proxy-workspace")
                    .debug_selector(|| "proxy-settings-scroll".into())
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.proxy.settings_scroll)
                    .overflow_y_scroll()
                    .px_6()
                    .py_5()
                    .child(
                        div()
                            .id("proxy-settings-content")
                            .debug_selector(|| "proxy-settings-content".into())
                            .w_full()
                            .max_w(px(980.))
                            .mx_auto()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .text_size(px(12.))
                            .child(basic_card)
                            .child(self.proxy_profile_settings(cx))
                            .child(self.proxy_listener_settings(cx)),
                    ),
            )
            .child(footer)
    }

    pub(crate) fn environment_proxy_binding(&self, _: &mut Context<Self>) -> gpui::Div {
        self.request_setting_row(
            "绑定代理",
            "代理在左侧代理管理中配置，可由多个环境共用；保存环境后生效。",
            div()
                .id("environment-proxy-binding")
                .debug_selector(|| "environment-proxy-binding".into())
                .child(
                    self.proxy.inputs[self.variables.editing_environment]
                        .select
                        .clone(),
                ),
        )
    }
    pub(crate) fn proxy_profile_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let index = self.proxy.editing;
        let input = &self.proxy.profile_inputs[index];
        let p = self.theme.palette();
        let tls_owner = cx.entity().downgrade();
        let table = div()
            .id("proxy-mapping-table")
            .debug_selector(|| "proxy-mapping-table".into())
            .w_full()
            .min_w_0()
            .child(input.table.clone());
        let skip_tls_row = div()
            .pt_2()
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if input.built_in {
                        "连接指定 IP 时保留原域名；复制 Hosts 文本后可直接导入。"
                    } else {
                        "支持 HTTP / HTTPS，例如 http://127.0.0.1:7890"
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("跳过 TLS 证书校验"),
                    )
                    .child(
                        Switch::new("")
                            .checked(input.skip_tls_verification)
                            .theme(self.theme)
                            .on_change(move |skip, _, cx| {
                                let _ = tls_owner.update(cx, |this, cx| {
                                    this.proxy.profile_inputs[index].skip_tls_verification = skip;
                                    cx.notify();
                                });
                            })
                            .render()
                            .id("environment-proxy-skip-tls")
                            .debug_selector(|| "environment-proxy-skip-tls".into()),
                    ),
            );
        div()
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .when(input.built_in, |body| {
                body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if input.search.read(cx).value().trim().is_empty() {
                                    format!("域名映射 · {} 条", input.mappings.len())
                                } else {
                                    format!(
                                        "域名映射 · {} / {} 条",
                                        input.table.read(cx).matching_row_count(),
                                        input.mappings.len()
                                    )
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .min_w_0()
                                .w(px(220.))
                                .id("proxy-mapping-search")
                                .debug_selector(|| "proxy-mapping-search".into())
                                .child(
                                    SearchInput::new("搜索域名或 IP")
                                        .control(input.search.clone())
                                        .theme(self.theme)
                                        .render()
                                        .w_full(),
                                ),
                        )
                        .child(self.proxy_hosts_menu(cx)),
                )
                .child(table)
            })
            .when(!input.built_in, |body| {
                body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("外部代理地址"),
                        )
                        .child(
                            gpui_glint::components::InputField::new("http://127.0.0.1:7890")
                                .control(input.url.clone())
                                .width(360.)
                                .theme(self.theme)
                                .render(),
                        ),
                )
            })
            .child(skip_tls_row)
    }
}
