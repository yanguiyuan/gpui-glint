use super::*;

impl AgentWorkspace {
    pub fn settings_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.provider_settings.section == Section::Mcp {
            return div().size_full().child(self.mcp_ui.clone());
        }
        if self.provider_settings.section == Section::ExternalAgents {
            return div().size_full().child(self.external_agent_ui.clone());
        }
        if self.provider_settings.section == Section::Tools {
            return self.tools_page(cx);
        }
        if self.provider_settings.section == Section::Skills {
            return div().size_full().child(self.skills_ui.clone());
        }
        if self.provider_settings.section == Section::Memory {
            return div().size_full().child(self.memory_ui.clone());
        }
        if self.provider_settings.section != Section::Provider {
            return self.settings_overview(cx);
        }
        let p = self.theme.palette();
        let settings = &self.provider_settings;
        if settings.selected.is_none() {
            return self.settings_container(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("供应商"),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.text_muted))
                            .child("从左侧选择供应商，或添加一个新的连接。"),
                    ),
            );
        }
        let chatgpt = settings.kind == provider::Kind::ChatGpt;
        let title = settings.name.read(cx).value().to_owned();
        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        Button::new("保存")
                            .kind(ButtonKind::Glass)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.save_provider(false, cx))),
                    )
                    .child(
                        Button::new(if self.catalog.active == settings.selected {
                            "当前使用"
                        } else {
                            "用于对话"
                        })
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.save_provider(true, cx))),
                    )
                    .when_some(
                        settings
                            .selected
                            .filter(|id| !self.provider_file_state.is_injected(*id)),
                        |row, id| {
                            row.child(
                                IconButton::new(Icon::Trash, "移除供应商")
                                    .plain()
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "remove-selected-provider".into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.request_remove_provider(id, cx)
                                    })),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child(if chatgpt {
                        "ChatGPT 订阅 · 浏览器授权"
                    } else {
                        if settings.protocol == provider::Protocol::Anthropic {
                            "Anthropic Messages 协议"
                        } else {
                            "OpenAI Chat Completions 协议"
                        }
                    }),
            )
            .child(
                SegmentedControl::new([
                    SegmentOption::new("连接").debug_selector("provider-tab-connection"),
                    SegmentOption::new(format!("模型 · {}", settings.models.len()))
                        .debug_selector("provider-tab-models"),
                ])
                .id("provider-tabs")
                .selected(usize::from(settings.tab == ProviderTab::Models))
                .theme(self.theme)
                .on_change({
                    let weak = cx.entity().downgrade();
                    move |index, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.provider_settings.tab = if index == 1 {
                                ProviderTab::Models
                            } else {
                                ProviderTab::Connection
                            };
                            this.provider_settings.message = None;
                            cx.notify();
                        });
                    }
                })
                .render()
                .self_start(),
            );
        let field = |label: &str, entry: &Entity<TextEntry>| {
            InputField::new("")
                .label(label.to_owned())
                .control(entry.clone())
                .theme(self.theme)
                .render()
                .w_full()
        };
        // Connection form rows: label on the left, value/control right-aligned.
        let label_col = |label: &str| {
            div()
                .w(px(128.))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text_muted))
                .child(label.to_owned())
        };
        let hint_col = |hint: &str| {
            div()
                .pl(px(144.))
                .text_size(px(11.))
                .text_color(rgb(p.text_muted))
                .child(hint.to_owned())
        };
        let setting_row = |label: &str, control: gpui::Div| {
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(label_col(label))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(control),
                )
        };
        let field_row = |label: &str, entry: &Entity<TextEntry>| {
            let input = InputField::new("")
                .control(entry.clone())
                .theme(self.theme)
                .render()
                .w_full();
            setting_row(label, div().w_full().child(input))
        };
        if settings.tab == ProviderTab::Connection {
            let mut card = div()
                .p_5()
                .flex()
                .flex_col()
                .gap_5()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .child(field_row("名称", &settings.name));
            if chatgpt {
                card = card
                    .child(setting_row(
                        "订阅授权",
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap_3()
                            .child(
                                Button::new(if settings.auth_task.is_some() {
                                    "取消登录 / 检查"
                                } else {
                                    "Continue with ChatGPT"
                                })
                                .kind(ButtonKind::Glass)
                                .theme(self.theme)
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.chatgpt_auth(ChatGptAuth::Login, cx)),
                                ),
                            )
                            .child(
                                Button::new("检查登录状态")
                                    .kind(ButtonKind::Plain)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.chatgpt_auth(ChatGptAuth::Check, cx)),
                                    ),
                            )
                            .child(
                                Button::new("退出 ChatGPT")
                                    .kind(ButtonKind::Plain)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| this.chatgpt_auth(ChatGptAuth::SignOut, cx))),
                            ),
                    ))
                    .child(hint_col(
                        "通过官方 ChatGPT 页面授权订阅；凭据保存在本机，无需 API Key。每个供应商对应一个账号授权。",
                    ));
                if let Some(account) = &settings.chatgpt_account {
                    card = card.child(setting_row(
                        "当前账号",
                        div().text_size(px(12.)).child(account.clone()),
                    ));
                }
            } else {
                card = card
                    .child(setting_row(
                        "协议",
                        div().flex().items_center().gap_2().child(
                            SegmentedControl::new([
                                SegmentOption::new("Anthropic")
                                    .debug_selector("provider-protocol-anthropic"),
                                SegmentOption::new("OpenAI 兼容")
                                    .debug_selector("provider-protocol-openai"),
                            ])
                            .id("provider-protocol")
                            .selected(usize::from(settings.protocol == provider::Protocol::OpenAi))
                            .theme(self.theme)
                            .on_change({
                                let weak = cx.entity().downgrade();
                                move |index, _, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        let protocol = if index == 1 {
                                            provider::Protocol::OpenAi
                                        } else {
                                            provider::Protocol::Anthropic
                                        };
                                        this.provider_settings.protocol = protocol;
                                        let address = this.provider_settings.url.read(cx).value();
                                        if matches!(
                                            address.trim_end_matches('/'),
                                            "https://api.deepseek.com"
                                                | "https://api.deepseek.com/v1"
                                                | "https://api.deepseek.com/anthropic"
                                        ) {
                                            let url = if protocol == provider::Protocol::Anthropic {
                                                "https://api.deepseek.com/anthropic"
                                            } else {
                                                "https://api.deepseek.com"
                                            };
                                            this.provider_settings
                                                .url
                                                .update(cx, |entry, cx| entry.set_value(url, cx));
                                            this.provider_settings.original.models_url =
                                                Some("https://api.deepseek.com/models".into());
                                        }
                                        cx.notify();
                                    });
                                }
                            })
                            .render(),
                        ),
                    ))
                    .child(field_row("Base URL", &settings.url))
                    .child(setting_row(
                        "认证方式",
                        div().flex().items_center().gap_2().child(
                            SegmentedControl::new([
                                SegmentOption::new("环境变量").debug_selector("provider-auth-env"),
                                SegmentOption::new("API Key").debug_selector("provider-auth-key"),
                            ])
                            .id("provider-auth")
                            .selected(usize::from(!settings.use_env))
                            .theme(self.theme)
                            .on_change({
                                let weak = cx.entity().downgrade();
                                move |index, _, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.provider_settings.use_env = index == 0;
                                        cx.notify();
                                    });
                                }
                            })
                            .render(),
                        ),
                    ))
                    .child(if settings.use_env {
                        field_row("环境变量名", &settings.key_env)
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(setting_row(
                                "API Key",
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            InputField::new("")
                                                .control(settings.key.clone())
                                                .theme(self.theme)
                                                .render()
                                                .w_full(),
                                        ),
                                    )
                                    .child(
                                        IconButton::new(Icon::Trash, "清除已保存的密钥")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.provider_settings.message = Some(
                                                    match this
                                                        .provider_settings
                                                        .original
                                                        .remove_key()
                                                    {
                                                        Ok(()) => {
                                                            "已清除 SQLite 中保存的密钥。".into()
                                                        }
                                                        Err(error) => error,
                                                    },
                                                );
                                                cx.notify();
                                            })),
                                    ),
                            ))
                            .child(hint_col("留空保留已保存的密钥；密钥只写在本机 SQLite。"))
                    });
            }
            card = card.child(settings.more_settings.clone());
            card = card.child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(setting_row(
                        "连接测试",
                        div().flex().items_center().gap_3().child(
                            Button::new(if settings.testing.is_some() {
                                "取消测试"
                            } else {
                                "测试连接"
                            })
                            .kind(ButtonKind::Glass)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.test_provider(cx))),
                        ),
                    ))
                    .child(hint_col("使用默认模型发送一条简短请求。")),
            );
            page = page.child(card);
        } else {
            let mut models = div()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col();
            if settings.models.is_empty() {
                models =
                    models.child(div().p_5().text_color(rgb(p.text_muted)).child(if chatgpt {
                        "请先获取账号可用模型并选择默认模型。"
                    } else {
                        "添加模型后即可用于对话。"
                    }));
            }
            for (index, model) in settings.models.iter().enumerate() {
                let default_model = model == &settings.default_model;
                let make_default = model.clone();
                let remove = model.clone();
                models = models.child(
                    div()
                        .id(SharedString::from(format!("configured-model:{model}")))
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(rgb(p.border))
                        })
                        .child(Icon::Workflow.render(15.).text_color(rgb(p.text_muted)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(model.clone()),
                                )
                                .when_some(
                                    settings.context_windows.get(model),
                                    |label, capacity| {
                                        label.child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(format!("接口窗口：{capacity} tokens")),
                                        )
                                    },
                                ),
                        )
                        .when_some(settings.window_inputs.get(model), |row, input| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text_muted))
                                            .child("上下文窗口（tokens）"),
                                    )
                                    .child(div().w(px(180.)).child(input.clone())),
                            )
                        })
                        .child(
                            Button::new(if default_model {
                                "默认模型"
                            } else {
                                "设为默认"
                            })
                            .kind(if default_model {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Plain
                            })
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.provider_settings.default_model = make_default.clone();
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            IconButton::new(Icon::Close, format!("移除模型 {model}"))
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.provider_settings
                                        .models
                                        .retain(|model| model != &remove);
                                    this.provider_settings.window_inputs.remove(&remove);
                                    if this.provider_settings.default_model == remove {
                                        this.provider_settings.default_model = this
                                            .provider_settings
                                            .models
                                            .first()
                                            .cloned()
                                            .unwrap_or_default();
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            page = page
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child("上下文窗口支持 1M、256K（十进制）；留空使用接口值，手动填写优先。"),
                )
                .child(models)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap_3()
                        .child(div().flex_1().child(field("手动添加模型", &settings.model)))
                        .child(
                            div()
                                .w(px(180.))
                                .child(field("上下文窗口（tokens）", &settings.new_model_window)),
                        )
                        .child(
                            Button::new("添加")
                                .kind(ButtonKind::Glass)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let model =
                                        this.provider_settings.model.read(cx).value().to_owned();
                                    if model.trim().is_empty() {
                                        this.provider_settings.message =
                                            Some("请输入模型 ID".into());
                                        cx.notify();
                                        return;
                                    }
                                    let window = this
                                        .provider_settings
                                        .new_model_window
                                        .read(cx)
                                        .value()
                                        .to_owned();
                                    match parse_context_window(&window) {
                                        Ok(_) => {
                                            let model = model.trim().to_owned();
                                            this.add_model(model.clone(), cx);
                                            if let Some(input) =
                                                this.provider_settings.window_inputs.get(&model)
                                            {
                                                input.update(cx, |input, cx| {
                                                    input.set_value(window, cx)
                                                });
                                            }
                                            this.provider_settings
                                                .new_model_window
                                                .update(cx, |input, cx| input.set_value("", cx));
                                        }
                                        Err(error) => this.provider_settings.message = Some(error),
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::MEDIUM)
                                .child("服务中的可用模型"),
                        )
                        .child(
                            Button::new(if settings.discovering.is_some() {
                                "正在获取…"
                            } else {
                                "获取模型列表"
                            })
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .when(settings.discovering.is_some(), |button| button.disabled())
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_models(cx))),
                        ),
                );
            let available: Vec<_> = settings.available_models.iter().collect();
            if available.is_empty() && settings.discovering.is_some() {
                page = page.child(
                    div()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .debug_selector(|| "models-loading-skeleton".into())
                        .child(
                            Skeleton::new("available-models-loading")
                                .lines(5)
                                .height(12.)
                                .gap(20.)
                                .theme(self.theme),
                        ),
                );
            }
            if !available.is_empty() {
                page = page.child(
                    div()
                        .id("available-models")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .children(available.into_iter().map(|model| {
                            let add = model.clone();
                            available_model_row(
                                model,
                                settings.models.contains(model),
                                self.theme,
                                cx.listener(move |this, _, _, cx| this.add_model(add.clone(), cx)),
                            )
                        })),
                );
            }
        }
        page = page.when_some(settings.message.clone(), |page, message| {
            page.child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .bg(rgb(p.surface_subtle))
                    .text_size(px(12.))
                    .child(message),
            )
        });
        self.settings_container(page)
    }

    pub fn settings_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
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
        self.sidebar_column()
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
                        .theme(self.theme)
                        .render()
                        .w_full(),
                ),
            )
            .child(navigation)
    }
    pub(crate) fn settings_container(&self, page: gpui::Div) -> gpui::Div {
        settings_page_container(page)
    }

    pub(crate) fn overview_card(&self) -> gpui::Div {
        div()
            .w_full()
            .px_5()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(self.theme.palette().border))
    }

    pub(crate) fn overview_row(&self, title: &str, description: String, value: String) -> gpui::Div {
        let muted = rgb(self.theme.palette().text_muted);
        div()
            .py_4()
            .flex()
            .items_center()
            .gap_5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(description),
                    ),
            )
            .child(
                div()
                    .max_w(px(280.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(value),
            )
    }

    pub(crate) fn theme_preset_gallery(
        &self,
        title: &'static str,
        presets: impl IntoIterator<Item = ThemePreset>,
        selected_for_mode: ThemePreset,
        ui_tokens: gpui_glint::theme::ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme.palette();
        let active_theme = self.theme;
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_host_theme(candidate, cx);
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
                .theme(self.theme)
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
        let theme = self.theme;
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

        self.overview_card()
            .child(
                self.overview_row(
                    "生成提示语",
                    "提交框中的魔法棒会按这段提示语生成提交信息。留空保存会使用内置提示语。".into(),
                    status.into(),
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

    pub(crate) fn settings_overview(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let section = self.provider_settings.section;
        let row = |title: &str, description: String, value: String| {
            self.overview_row(title, description, value)
        };
        let mut card = self.overview_card();
        let mut page = div().w_full().flex().flex_col().gap_6().child(
            div()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(section.title()),
        );
        match section {
            Section::General => {
                let quick_replies_weak = cx.entity().downgrade();
                page = page.child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("会话"));
                card = card
                    .child(row(
                        "当前 Provider",
                        "用于新消息的模型连接。".into(),
                        if self.provider.enabled {
                            self.provider.name.clone()
                        } else {
                            "未连接".into()
                        },
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(row(
                        "会话与草稿",
                        "保存在本机，启动时恢复上次会话。".into(),
                        "自动保存".into(),
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(row(
                        "输入方式",
                        "通过 Shift + Enter 插入新行。".into(),
                        "Enter 发送".into(),
                    ));
                card = card
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child("快捷回复建议")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("回复结束后生成可点击发送的建议，也可忽略。会额外调用当前模型。")))
                        .child(Switch::new("启用")
                            .checked(self.history.quick_replies_enabled)
                            .theme(self.theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = quick_replies_weak.update(cx, |this, cx| this.set_quick_replies_enabled(enabled, cx));
                            })
                            .render()
                            .debug_selector(|| "quick-replies-enabled".into())))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child("自动压缩会话")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("发送前检查上下文占用；达到阈值时摘要旧消息，保留最近两轮。")))
                        .child(Button::new(if self.history.compaction_settings.enabled { "已开启" } else { "已关闭" })
                            .kind(ButtonKind::Plain).size(ButtonSize::Small).theme(self.theme).render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history.compaction_settings.enabled = !this.history.compaction_settings.enabled;
                                this.save(cx); cx.notify();
                            }))))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().child("自动压缩阈值"))
                        .child(div().w(px(110.)).child(self.provider_settings.compaction_threshold.clone()))
                        .child("%")
                        .child(Button::new("保存").size(ButtonSize::Small).theme(self.theme).render()
                            .debug_selector(|| "save-compaction-settings".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let value = this.provider_settings.compaction_threshold.read(cx).value().to_owned();
                                match crate::compaction::parse_threshold(&value) {
                                    Ok(value) => {
                                        this.history.compaction_settings.threshold_percent = value;
                                        this.provider_settings.compaction_message = Some("压缩设置已保存".into());
                                        this.save(cx);
                                    }
                                    Err(error) => this.provider_settings.compaction_message = Some(error),
                                }
                                cx.notify();
                            }))))
                    .child(div().pb_4().text_size(px(12.)).text_color(rgb(p.text_muted))
                        .child("原始消息保留在本机。压缩会调用当前模型，产生额外用量；上下文占用未知时不会自动压缩，可在会话顶部手动压缩。"))
                    .when_some(self.provider_settings.compaction_message.clone(), |card, message| {
                        card.child(div().pb_4().text_size(px(12.)).child(message))
                    })
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child("单轮最大工具调用次数")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child(format!("单次用户提问最多可执行的工具调用次数（{}-{}，默认 {}）。达到上限后超出的调用标记为未执行。", model::MIN_MAX_CALLS_PER_TURN, model::MAX_MAX_CALLS_PER_TURN, model::DEFAULT_MAX_CALLS_PER_TURN))))
                        .child(div().w(px(110.)).child(self.provider_settings.max_calls_per_turn.clone()))
                        .child("次"))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child("单轮最大调用轮次")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child(format!("单次用户提问最多与模型交互的工具轮次（{}-{}，默认 {}）。", model::MIN_MAX_ROUNDS_PER_TURN, model::MAX_MAX_ROUNDS_PER_TURN, model::DEFAULT_MAX_ROUNDS_PER_TURN))))
                        .child(div().w(px(110.)).child(self.provider_settings.max_rounds_per_turn.clone()))
                        .child("轮"))
                    .child(div().pb_4().flex().items_center().gap_2()
                        .child(Button::new("保存额度").size(ButtonSize::Small).theme(self.theme).render()
                            .debug_selector(|| "save-tool-budget-settings".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let calls_raw = this.provider_settings.max_calls_per_turn.read(cx).value().to_owned();
                                let rounds_raw = this.provider_settings.max_rounds_per_turn.read(cx).value().to_owned();
                                match (
                                    model::parse_max_calls_per_turn(&calls_raw),
                                    model::parse_max_rounds_per_turn(&rounds_raw),
                                ) {
                                    (Ok(max_calls), Ok(max_rounds)) => {
                                        this.history.tool_budget = model::ToolBudgetSettings {
                                            max_calls_per_turn: max_calls,
                                            max_rounds_per_turn: max_rounds,
                                        };
                                        this.provider_settings.tool_budget_message = Some("工具调用额度已保存".into());
                                        this.save(cx);
                                    }
                                    (Err(err), _) | (_, Err(err)) => {
                                        this.provider_settings.tool_budget_message = Some(err);
                                    }
                                }
                                cx.notify();
                            })))
                        .child(Button::new("恢复默认").kind(ButtonKind::Plain).size(ButtonSize::Small).theme(self.theme).render()
                            .debug_selector(|| "reset-tool-budget-settings".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let defaults = model::ToolBudgetSettings::default();
                                this.history.tool_budget = defaults;
                                this.provider_settings.max_calls_per_turn.update(cx, |e, cx| {
                                    e.set_value(defaults.max_calls_per_turn.to_string(), cx);
                                });
                                this.provider_settings.max_rounds_per_turn.update(cx, |e, cx| {
                                    e.set_value(defaults.max_rounds_per_turn.to_string(), cx);
                                });
                                this.provider_settings.tool_budget_message = Some("已恢复默认额度（80 次 / 60 轮）".into());
                                this.save(cx);
                                cx.notify();
                            }))))
                    .when_some(self.provider_settings.tool_budget_message.clone(), |card, message| {
                        card.child(div().pb_4().text_size(px(12.)).child(message))
                    });
                page = page.child(card);
                page = page
                    .child(
                        div()
                            .mt_4()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("提交信息"),
                    )
                    .child(self.commit_prompt_settings(cx));
            }
            Section::LanguageTools => page = page.child(self.language_tool_settings(cx)),
            Section::Appearance => {
                let preferred_light = self.host_light_theme();
                let preferred_dark = self.host_dark_theme();
                let ui_tokens = self.theme.tokens();
                page = page.child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("主题"));
                card = card.child(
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
                                .child("窗口外观")
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!(
                                            "当前为{} · 浅色默认「{}」，深色默认「{}」，左下角明暗切换将在这两套主题间切换。",
                                            self.theme.name(),
                                            preferred_light.name(),
                                            preferred_dark.name()
                                        )),
                                ),
                        )
                        .child({
                            let weak = cx.entity().downgrade();
                            SegmentedControl::new([
                                SegmentOption::new("浅色").debug_selector("theme-appearance-light"),
                                SegmentOption::new("深色").debug_selector("theme-appearance-dark"),
                            ])
                            .id("theme-appearance")
                            .selected(appearance_segment(self.theme))
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let dark = index == 1;
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_host_dark_mode(dark, cx);
                                });
                            })
                            .render()
                        }),
                )
                .child(div().border_t_1().border_color(rgb(p.border)))
                .child(
                    div()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.theme_preset_gallery(
                            "浅色主题",
                            ThemePreset::ALL.into_iter().filter(|t| !t.is_dark()),
                            preferred_light,
                            ui_tokens,
                            cx,
                        ))
                        .child(div().border_t_1().border_color(rgb(ui_tokens.border_subtle)))
                        .child(self.theme_preset_gallery(
                            "深色主题",
                            ThemePreset::ALL.into_iter().filter(|t| t.is_dark()),
                            preferred_dark,
                            ui_tokens,
                            cx,
                        )),
                );
                page = page.child(card)
                    .child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("Git 工作区"))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child("文件展示形态")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("列表显示完整路径；树形目录按文件夹分组，可展开或折叠。")))
                        .child({
                            let weak = cx.entity().downgrade();
                            SegmentedControl::new([
                                SegmentOption::new("列表").debug_selector("workspace-display-list"),
                                SegmentOption::new("树形目录").debug_selector("workspace-display-tree"),
                            ])
                            .id("workspace-display-mode")
                            .selected(usize::from(self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree))
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let mode = if index == 1 {
                                    crate::workspace_tree::DisplayMode::Tree
                                } else {
                                    crate::workspace_tree::DisplayMode::List
                                };
                                let _ = weak.update(cx, |this, cx| {
                                    this.history.workspace_display = mode;
                                    this.save(cx);
                                    cx.notify();
                                });
                            })
                            .render()
                        }))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child("Diff 展示形态")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("经典按面板宽度切换单栏或并排；并排按行对齐补空；桥接分栏采用左右紧凑流与曲线连接带。")))
                        .child({
                            let weak = cx.entity().downgrade();
                            let selected = match self.history.diff_style {
                                gpui_glint::components::DiffStyle::Classic => 0,
                                gpui_glint::components::DiffStyle::Split => 1,
                                gpui_glint::components::DiffStyle::Bridge => 2,
                            };
                            SegmentedControl::new([
                                SegmentOption::new("经典").debug_selector("diff-style-classic"),
                                SegmentOption::new("并排").debug_selector("diff-style-split"),
                                SegmentOption::new("桥接分栏").debug_selector("diff-style-bridge"),
                            ])
                            .id("diff-display-style")
                            .selected(selected)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let style = match index {
                                    1 => gpui_glint::components::DiffStyle::Split,
                                    2 => gpui_glint::components::DiffStyle::Bridge,
                                    _ => gpui_glint::components::DiffStyle::Classic,
                                };
                                let _ = weak.update(cx, |this, cx| {
                                    this.history.diff_style = style;
                                    this.apply_diff_style(cx);
                                    this.save(cx);
                                });
                            })
                            .render()
                        }))
                    .child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("文档与对话"))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child("正文宽度")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("控制 Agent 消息流与 Markdown 文档的正文最大宽度：标准（820px）、较宽（1120px）或铺满窗口。")))
                        .child({
                            let weak = cx.entity().downgrade();
                            let selected = match self.history.content_width {
                                gpui_glint::components::DocumentContentWidth::Standard => 0,
                                gpui_glint::components::DocumentContentWidth::Wide => 1,
                                gpui_glint::components::DocumentContentWidth::Full => 2,
                            };
                            SegmentedControl::new([
                                SegmentOption::new("标准").debug_selector("content-width-standard"),
                                SegmentOption::new("较宽").debug_selector("content-width-wide"),
                                SegmentOption::new("铺满").debug_selector("content-width-full"),
                            ])
                            .id("document-content-width")
                            .selected(selected)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let width = match index {
                                    1 => gpui_glint::components::DocumentContentWidth::Wide,
                                    2 => gpui_glint::components::DocumentContentWidth::Full,
                                    _ => gpui_glint::components::DocumentContentWidth::Standard,
                                };
                                let _ = weak.update(cx, |this, cx| {
                                    this.history.content_width = width;
                                    this.apply_content_width(cx);
                                    this.save(cx);
                                    cx.notify();
                                });
                            })
                            .render()
                        }))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child("目录展示形态")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("经典在左侧展开或收起目录栏；悬浮在文档左侧显示目录指示条，悬停展开目录卡片并支持固定。")))
                        .child({
                            let weak = cx.entity().downgrade();
                            let selected = usize::from(
                                self.history.toc_style
                                    == gpui_glint::components::DocumentTocStyle::Floating,
                            );
                            SegmentedControl::new([
                                SegmentOption::new("经典").debug_selector("toc-style-classic"),
                                SegmentOption::new("悬浮").debug_selector("toc-style-floating"),
                            ])
                            .id("document-toc-style")
                            .selected(selected)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let style = if index == 1 {
                                    gpui_glint::components::DocumentTocStyle::Floating
                                } else {
                                    gpui_glint::components::DocumentTocStyle::Classic
                                };
                                let _ = weak.update(cx, |this, cx| {
                                    this.history.toc_style = style;
                                    this.apply_toc_style(cx);
                                    this.save(cx);
                                    cx.notify();
                                });
                            })
                            .render()
                        }))
                    .child(self.code_font_settings(cx));
            }
            Section::Layout => {
                page = page.child(
                    div()
                        .mt_4()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("终端面板"),
                );
                card = card.child(
                    div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child("默认位置")
                            .child(div().text_size(px(12.)).text_color(rgb(p.text_muted))
                                .child("启动时终端面板显示的位置。修改后立即生效，也可在面板中临时切换。")))
                        .child({
                            let weak = cx.entity().downgrade();
                            SegmentedControl::new([
                                SegmentOption::new("下方").debug_selector("terminal-position-bottom"),
                                SegmentOption::new("右侧").debug_selector("terminal-position-right"),
                            ])
                            .id("terminal-default-position")
                            .selected(usize::from(self.history.terminal_default_position == crate::terminal_ui::Position::Right))
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let position = if index == 1 {
                                    crate::terminal_ui::Position::Right
                                } else {
                                    crate::terminal_ui::Position::Bottom
                                };
                                let _ = weak.update(cx, |this, cx| {
                                    this.history.terminal_default_position = position;
                                    this.set_terminal_position(position);
                                    this.save(cx);
                                    cx.notify();
                                });
                            })
                            .render()
                        }),
                )
                .child(
                    div()
                        .py_4()
                        .border_t_1()
                        .border_color(rgb(p.border))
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
                                .child("AI 命令翻译模型")
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .child("终端按 Ctrl+K（或右键）将自然语言转为命令时使用的模型。默认跟随当前对话内置模型，也可单独指定轻量快速模型。"),
                                ),
                        )
                        .child(self.provider_settings.terminal_ai_select.clone()),
                );
                page = page.child(card);

                let ws = &self.history.workbench_settings;
                let toggle_row =
                    |title: &'static str,
                     desc: &'static str,
                     selector: &'static str,
                     checked: bool,
                     apply: Box<dyn Fn(&mut glint_ide::settings::WorkbenchSettings, bool)>,
                     cx: &mut Context<Self>| {
                        let weak = cx.entity().downgrade();
                        div()
                            .py_3()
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
                                    .child(title)
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text_muted))
                                            .child(desc),
                                    ),
                            )
                            .child(
                                Switch::new("启用")
                                    .checked(checked)
                                    .theme(self.theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            apply(&mut this.history.workbench_settings, enabled);
                                            this.apply_workbench_settings(cx);
                                        });
                                    })
                                    .render()
                                    .debug_selector(move || selector.into()),
                            )
                    };

                page = page.child(
                    div()
                        .mt_4()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("工作台功能模块"),
                );
                let features_card = div()
                    .px_5()
                    .py_1()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .flex()
                    .flex_col()
                    .child(toggle_row(
                        "LSP 语言服务",
                        "提供跳转定义、查找引用与语义符号大纲。关闭后立即终止语言服务器进程并回退到本地解析。",
                        "feature-lsp-enabled",
                        ws.features.lsp_enabled,
                        Box::new(|s, v| s.features.lsp_enabled = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "Git 变更自动监听",
                        "后台监听工作区文件变动自动刷新变更树与 Diff。关闭后释放文件监听，仅保留手动刷新。",
                        "feature-git-auto-watch",
                        ws.features.git_auto_watch,
                        Box::new(|s, v| s.features.git_auto_watch = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "状态栏本机 CPU / 内存监控",
                        "在项目页状态栏空间充足时显示本机实时占用。关闭后立即停止后台采样。",
                        "feature-system-metrics-bar",
                        ws.features.system_metrics_bar,
                        Box::new(|s, v| s.features.system_metrics_bar = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "分屏编辑",
                        "允许将文件向右拆分双栏对照编辑。关闭后自动收起右侧分屏并隐藏拆分入口。",
                        "feature-split-editor",
                        ws.features.split_editor,
                        Box::new(|s, v| s.features.split_editor = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "编辑器 AI 协作入口",
                        "在标签右键菜单中显示「发送到对话」等 AI 联动操作。",
                        "feature-ai-editor-actions",
                        ws.features.ai_editor_actions,
                        Box::new(|s, v| s.features.ai_editor_actions = v),
                        cx,
                    ));
                page = page.child(features_card);

                page = page.child(
                    div()
                        .mt_4()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("编辑器行为"),
                );
                let editor_card = div()
                    .px_5()
                    .py_1()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .flex()
                    .flex_col()
                    .child(toggle_row(
                        "括号成对高亮",
                        "光标贴近 () / [] / {} 时高亮匹配的另一侧括号。",
                        "editor-match-brackets",
                        ws.editor.match_brackets,
                        Box::new(|s, v| s.editor.match_brackets = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "自动闭合括号与引号",
                        "输入左括号或引号时自动补全配对字符、包裹选区与成对退格删除。",
                        "editor-auto-close-pairs",
                        ws.editor.auto_close_pairs,
                        Box::new(|s, v| s.editor.auto_close_pairs = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "同名变量高亮",
                        "选中或光标停留在标识符上时，高亮当前文件中所有同名引用。",
                        "editor-highlight-occurrences",
                        ws.editor.highlight_symbol_occurrences,
                        Box::new(|s, v| s.editor.highlight_symbol_occurrences = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "滚动条标记条（Overview Ruler）",
                        "在垂直滚动条轨道上按比例绘制搜索命中与同名引用色块。",
                        "editor-overview-ruler",
                        ws.editor.overview_ruler,
                        Box::new(|s, v| s.editor.overview_ruler = v),
                        cx,
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(toggle_row(
                        "多光标批量编辑",
                        "支持 Alt+J / Ctrl+D 依次选中下一个同名词并同步输入或删除。",
                        "editor-multi-cursor",
                        ws.editor.multi_cursor,
                        Box::new(|s, v| s.editor.multi_cursor = v),
                        cx,
                    ));
                page = page.child(editor_card);
            }
            Section::Storage => {
                page = page.child(
                    div()
                        .mt_4()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("本地数据"),
                );
                card = card
                    .child(row(
                        "会话记录",
                        "SQLite 保存会话、草稿、项目、供应商、日程与记忆。".into(),
                        format!("{} 个会话", self.history.sessions.len()),
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(row(
                        "SQLite 数据库",
                        gpui_glint::paths::display_path(crate::database::path(&self.path)),
                        "WAL".into(),
                    ))
                    .child(row(
                        "数据目录",
                        gpui_glint::paths::display_path(
                            self.path.parent().unwrap_or(std::path::Path::new(".")),
                        ),
                        "".into(),
                    ))
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(row(
                        "API Key",
                        "密钥以明文保存在本机 SQLite 独立表中。".into(),
                        "本地 SQLite".into(),
                    ));
                page = page.child(card);
            }
            Section::Vault => {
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
                let workspace_weak = cx.entity().downgrade();
                page = page.child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("密码箱"));
                card = card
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
                                .theme(self.theme)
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
                                    .theme(self.theme)
                                    .on_change(move |enabled, _, cx| {
                                        let needs_vault_page = vault_toggle.update(cx, |vault, cx| {
                                            vault.set_no_master_password(enabled, cx);
                                            let needs_nav = (enabled && !vault.is_unlocked())
                                                || (!enabled && vault.is_unlocked());
                                            if needs_nav {
                                                vault.request_navigation(cx);
                                            }
                                            needs_nav
                                        });
                                        if needs_vault_page {
                                            let _ = workspace_weak.update(cx, |this, cx| {
                                                if !this.host_owns_vault {
                                                    this.page = crate::Page::Vault;
                                                }
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .render()
                                    .debug_selector(|| "settings-vault-no-master-password".into()),
                            ),
                    );
                page = page.child(card);
            }
            Section::Shortcuts => {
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
                                            .theme(self.theme)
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
                            .theme(self.theme)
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
                                .theme(self.theme)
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
                                    .text_color(rgb(self.theme.color(0xd9342b)))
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
            }
            _ => {}
        }
        self.settings_container(page)
    }
}

