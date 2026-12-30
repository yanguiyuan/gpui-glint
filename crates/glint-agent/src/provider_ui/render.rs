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
        let theme = self.theme(cx);
        let p = theme.palette();
        let settings = &self.provider_settings;
        if settings.selected.is_none() {
            return gpui_glint::components::SettingsPage::new(
                gpui_glint::components::SettingsPageHeader::new("供应商", theme),
            )
            .child(
                gpui_glint::components::SettingsEmptyCard::new("未选择供应商", theme)
                    .description("从左侧选择供应商，或添加一个新的连接。"),
            )
            .render();
        }
        let chatgpt = settings.kind == provider::Kind::ChatGpt;
        let title = settings.name.read(cx).value().to_owned();
        let protocol_desc = if chatgpt {
            "ChatGPT 订阅 · 浏览器授权"
        } else if settings.protocol == provider::Protocol::Anthropic {
            "Anthropic Messages 协议"
        } else {
            "OpenAI Chat Completions 协议"
        };
        let mut header = gpui_glint::components::SettingsPageHeader::new(title, theme)
            .subtitle(protocol_desc)
            .action(
                Button::new("保存")
                    .kind(ButtonKind::Glass)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.save_provider(false, cx))),
            )
            .action(
                Button::new(if self.catalog.active == settings.selected {
                    "当前使用"
                } else {
                    "用于对话"
                })
                .theme(theme)
                .render()
                .on_click(cx.listener(|this, _, _, cx| this.save_provider(true, cx))),
            );
        if let Some(id) = settings
            .selected
            .filter(|id| !self.provider_file_state.is_injected(*id))
        {
            header = header.action(
                IconButton::new(Icon::Trash, "移除供应商")
                    .plain()
                    .theme(theme)
                    .render()
                    .debug_selector(|| "remove-selected-provider".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_remove_provider(id, cx)
                    })),
            );
        }
        let mut page = gpui_glint::components::SettingsPage::new(header).child(
            SegmentedControl::new([
                SegmentOption::new("连接").debug_selector("provider-tab-connection"),
                SegmentOption::new(format!("模型 · {}", settings.models.len()))
                    .debug_selector("provider-tab-models"),
            ])
            .id("provider-tabs")
            .selected(usize::from(settings.tab == ProviderTab::Models))
            .theme(theme)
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
                .theme(theme)
                .render()
                .w_full()
        };
        if settings.tab == ProviderTab::Connection {
            let mut card = gpui_glint::components::SettingsCard::new(theme).row(
                gpui_glint::components::SettingsFormRow::input("名称", &settings.name, false, theme),
            );
            if chatgpt {
                card = card
                    .row(
                        gpui_glint::components::SettingsFormRow::new(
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
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.chatgpt_auth(ChatGptAuth::Login, cx)
                                    })),
                                )
                                .child(
                                    Button::new("检查登录状态")
                                        .kind(ButtonKind::Plain)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.chatgpt_auth(ChatGptAuth::Check, cx)
                                        })),
                                )
                                .child(
                                    Button::new("退出 ChatGPT")
                                        .kind(ButtonKind::Plain)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.chatgpt_auth(ChatGptAuth::SignOut, cx)
                                        })),
                                ),
                            theme,
                        )
                        .align_end(),
                    )
                    .raw_child(
                        div()
                            .pl(px(152.))
                            .pb_3p5()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("通过官方 ChatGPT 页面授权订阅；凭据保存在本机，无需 API Key。每个供应商对应一个账号授权。"),
                    );
                if let Some(account) = &settings.chatgpt_account {
                    card = card.row(
                        gpui_glint::components::SettingsFormRow::new(
                            "当前账号",
                            div().text_size(px(12.)).child(account.clone()),
                            theme,
                        )
                        .align_end(),
                    );
                }
            } else {
                card = card
                    .row(
                        gpui_glint::components::SettingsFormRow::new(
                            "协议",
                            SegmentedControl::new([
                                SegmentOption::new("Anthropic")
                                    .debug_selector("provider-protocol-anthropic"),
                                SegmentOption::new("OpenAI 兼容")
                                    .debug_selector("provider-protocol-openai"),
                            ])
                            .id("provider-protocol")
                            .selected(usize::from(settings.protocol == provider::Protocol::OpenAi))
                            .theme(theme)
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
                            theme,
                        )
                        .align_end(),
                    )
                    .row(gpui_glint::components::SettingsFormRow::input(
                        "Base URL",
                        &settings.url,
                        true,
                        theme,
                    ))
                    .row(
                        gpui_glint::components::SettingsFormRow::new(
                            "认证方式",
                            SegmentedControl::new([
                                SegmentOption::new("环境变量").debug_selector("provider-auth-env"),
                                SegmentOption::new("API Key").debug_selector("provider-auth-key"),
                            ])
                            .id("provider-auth")
                            .selected(usize::from(!settings.use_env))
                            .theme(theme)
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
                            theme,
                        )
                        .align_end(),
                    )
                    .row(if settings.use_env {
                        gpui_glint::components::SettingsFormRow::input(
                            "环境变量名",
                            &settings.key_env,
                            true,
                            theme,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .child(gpui_glint::components::SettingsFormRow::new(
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
                                                .theme(theme)
                                                .render()
                                                .w_full(),
                                        ),
                                    )
                                    .child(
                                        IconButton::new(Icon::Trash, "清除已保存的密钥")
                                            .plain()
                                            .theme(theme)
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
                                theme,
                            ))
                            .child(
                                div()
                                    .pl(px(152.))
                                    .pb_3()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("留空保留已保存的密钥；密钥只写在本机 SQLite。"),
                            )
                            .into_any_element()
                    });
            }
            card = card.row(div().py_2().child(settings.more_settings.clone()));
            if settings.is_deepseek(cx) {
                let balance_hint = if settings.balance_task.is_some() {
                    "正在查询 DeepSeek 账户余额…".to_owned()
                } else {
                    match settings
                        .selected
                        .and_then(|id| settings.deepseek_balances.get(&id))
                    {
                        Some(Ok(balance)) => balance.summary(),
                        Some(Err(err)) => format!("查询失败：{err}"),
                        None => "通过 DeepSeek /user/balance 查询当前可用余额与赠金。".to_owned(),
                    }
                };
                card = card.row(
                    div()
                        .debug_selector(|| "provider-deepseek-balance".into())
                        .child(
                            gpui_glint::components::SettingsFormRow::new(
                                "账户余额",
                                Button::new(if settings.balance_task.is_some() {
                                    "查询中…"
                                } else {
                                    "刷新余额"
                                })
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .render()
                                .debug_selector(|| "provider-refresh-balance".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_deepseek_balance(cx)
                                })),
                                theme,
                            )
                            .hint(balance_hint)
                            .align_end(),
                        ),
                );
            }
            card = card.row(
                gpui_glint::components::SettingsFormRow::new(
                    "连接测试",
                    Button::new(if settings.testing.is_some() {
                        "取消测试"
                    } else {
                        "测试连接"
                    })
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.test_provider(cx))),
                    theme,
                )
                .hint("使用默认模型发送一条简短请求。")
                .align_end(),
            );
            page = page.child(card);
        } else {
            let mut models = gpui_glint::components::SettingsCard::new(theme);
            if settings.models.is_empty() {
                models = models.row(
                    div()
                        .py_5()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(if chatgpt {
                            "请先获取账号可用模型并选择默认模型。"
                        } else {
                            "添加模型后即可用于对话。"
                        }),
                );
            }
            for model in &settings.models {
                let default_model = model == &settings.default_model;
                let make_default = model.clone();
                let remove = model.clone();
                models = models.row(
                    div()
                        .id(SharedString::from(format!("configured-model:{model}")))
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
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
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.provider_settings.default_model = make_default.clone();
                                cx.notify();
                            })),
                        )
                        .child(
                            IconButton::new(Icon::Close, format!("移除模型 {model}"))
                                .plain()
                                .theme(theme)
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
            let available: Vec<_> = settings.available_models.iter().collect();
            let mut discover_section = gpui_glint::components::SettingsSection::new(
                "服务中的可用模型",
                theme,
            )
            .trailing(
                Button::new(if settings.discovering.is_some() {
                    "正在获取…"
                } else {
                    "获取模型列表"
                })
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(theme)
                .when(settings.discovering.is_some(), |button| button.disabled())
                .render()
                .on_click(cx.listener(|this, _, _, cx| this.refresh_models(cx))),
            );
            if available.is_empty() && settings.discovering.is_some() {
                discover_section = discover_section.child(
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
                                .theme(theme),
                        ),
                );
            }
            if !available.is_empty() {
                discover_section = discover_section.child(
                    div()
                        .id("available-models")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .children(available.into_iter().map(|model| {
                            let add = model.clone();
                            available_model_row(
                                model,
                                settings.models.contains(model),
                                theme,
                                cx.listener(move |this, _, _, cx| this.add_model(add.clone(), cx)),
                            )
                        })),
                );
            }
            page = page
                .child(
                    gpui_glint::components::SettingsSection::new("已配置模型", theme)
                        .caption("上下文窗口支持 1M、256K（十进制）；留空使用接口值，手动填写优先。")
                        .child(models)
                        .child(
                            div()
                                .pt_1()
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
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let model = this
                                                .provider_settings
                                                .model
                                                .read(cx)
                                                .value()
                                                .to_owned();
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
                                                    if let Some(input) = this
                                                        .provider_settings
                                                        .window_inputs
                                                        .get(&model)
                                                    {
                                                        input.update(cx, |input, cx| {
                                                            input.set_value(window, cx)
                                                        });
                                                    }
                                                    this.provider_settings
                                                        .new_model_window
                                                        .update(cx, |input, cx| {
                                                            input.set_value("", cx)
                                                        });
                                                }
                                                Err(error) => {
                                                    this.provider_settings.message = Some(error)
                                                }
                                            }
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(discover_section);
        }
        page = page.when_some(settings.message.clone(), |page, message| {
            page.child(gpui_glint::components::SettingsNotice::new(message, theme))
        });
        page.render()
    }
}
