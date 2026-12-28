use super::*;

impl AgentWorkspace {
    pub fn settings_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let query = self
            .provider_settings
            .search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let mut navigation = div()
            .id("settings-navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .pb_4();
        for (section, icon) in [
            (Section::General, Icon::Settings),
            (Section::Appearance, Icon::HalfCircle),
            (Section::LanguageTools, Icon::Code),
            (Section::Layout, Icon::Sidebar),
            (Section::Storage, Icon::Folder),
            (Section::Vault, Icon::Key),
            (Section::Memory, Icon::Database),
            (Section::Skills, Icon::Sparkles),
            (Section::Mcp, Icon::Workflow),
            (Section::ExternalAgents, Icon::External),
            (Section::Tools, Icon::Puzzle),
            (Section::Shortcuts, Icon::Code),
        ] {
            if !query.is_empty()
                && !section.title().to_lowercase().contains(&query)
                && !(section == Section::LanguageTools
                    && "lsp formatter rustfmt gofmt prettier".contains(&query))
            {
                continue;
            }
            navigation = navigation.child(
                div()
                    .id(("settings-section", section as usize))
                    .h(px(38.))
                    .px_3()
                    .mb_1()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .when(self.provider_settings.section == section, |row| {
                        row.bg(rgb(p.surface_subtle))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .child(icon.render(17.))
                    .child(section.title())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.provider_settings.section = section;
                        if section == Section::Mcp {
                            let project = this.history.active().project.clone();
                            this.mcp_ui.update(cx, |view, cx| {
                                view.set_active_project(project);
                                view.reload_mcp(cx);
                            });
                        }
                        if section == Section::ExternalAgents {
                            let project = this.history.active().project.clone();
                            this.external_agent_ui.update(cx, |view, cx| {
                                view.set_active_project(project);
                                view.reload_external_agents(cx);
                            });
                        }
                        if section == Section::Skills {
                            this.reload_skills(cx);
                        }
                        if section == Section::Memory {
                            let project = this.history.active().project.clone();
                            this.memory_ui.update(cx, |view, cx| {
                                view.set_active_project(project);
                                view.reload_memories(cx);
                            });
                        }
                        window.focus(&this.provider_settings.search.focus_handle(cx), cx);
                        cx.notify();
                    })),
            );
        }
        navigation = navigation.child(
            div()
                .px_3()
                .pt_5()
                .pb_2()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child("供应商"),
                )
                .child(self.add_provider_menu(cx)),
        );
        for profile in &self.catalog.providers {
            if !query.is_empty()
                && !profile.name.to_lowercase().contains(&query)
                && !profile.base_url.to_lowercase().contains(&query)
            {
                continue;
            }
            let id = profile.id;
            let detected = self.provider_settings.discovered.iter().any(|found| {
                found.config.kind == profile.kind && found.config.base_url == profile.base_url
            });
            navigation = navigation.child(
                div()
                    .id(gpui::SharedString::from(format!("provider-{id}")))
                    .group(gpui::SharedString::from(format!("provider-row-{id}")))
                    .px_3()
                    .py_3()
                    .mb_1()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(
                        self.provider_settings.section == Section::Provider
                            && self.provider_settings.selected == Some(id),
                        |row| row.bg(rgb(p.surface_subtle)),
                    )
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                if profile.kind == provider::Kind::ChatGpt {
                                    Icon::User
                                } else {
                                    Icon::Globe
                                }
                                .render(17.),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .child(profile.name.clone()),
                            )
                            .when(self.catalog.active == Some(id), |row| {
                                row.child(Icon::CheckCircle.render(13.).text_color(rgb(p.accent)))
                            })
                            // 配置文件注入的供应商归文件管，不给移除按钮。
                            .when(!self.provider_file_state.is_injected(id), |row| {
                                let group = gpui::SharedString::from(format!("provider-row-{id}"));
                                row.child(
                                    div()
                                        .id(gpui::SharedString::from(format!(
                                            "remove-provider-{id}"
                                        )))
                                        .debug_selector(move || format!("remove-provider-{id}"))
                                        .size(px(22.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .opacity(0.)
                                        .group_hover(group, |style| style.opacity(1.))
                                        .hover(|style| style.bg(rgb(p.border)))
                                        .cursor_pointer()
                                        .child(
                                            Icon::Trash.render(13.).text_color(rgb(p.text_muted)),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.request_remove_provider(id, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .pl(px(29.))
                            .pt_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!(
                                "{} 个模型{}",
                                profile.models.len(),
                                if self.provider_file_state.is_injected(profile.id) {
                                    " · 配置文件"
                                } else if detected {
                                    " · 自动发现"
                                } else {
                                    ""
                                }
                            )),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.select_provider(id, window, cx)
                        }),
                    ),
            );
        }
        self.sidebar_column(cx)
            .child(
                div()
                    .px_5()
                    .pt_5()
                    .pb_4()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("设置"),
            )
            .child(
                div().px_3().pb_4().child(
                    SearchInput::new("搜索设置或供应商…")
                        .control(self.provider_settings.search.clone())
                        .theme(self.theme(cx))
                        .render()
                        .w_full(),
                ),
            )
            .child(navigation)
    }
}
