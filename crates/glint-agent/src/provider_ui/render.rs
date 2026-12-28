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
        let p = self.theme(cx).palette();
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
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.save_provider(false, cx))),
                    )
                    .child(
                        Button::new(if self.catalog.active == settings.selected {
                            "当前使用"
                        } else {
                            "用于对话"
                        })
                        .theme(self.theme(cx))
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
                                    .theme(self.theme(cx))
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
                .theme(self.theme(cx))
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
                .theme(self.theme(cx))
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
                .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.chatgpt_auth(ChatGptAuth::Login, cx)),
                                ),
                            )
                            .child(
                                Button::new("检查登录状态")
                                    .kind(ButtonKind::Plain)
                                    .theme(self.theme(cx))
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.chatgpt_auth(ChatGptAuth::Check, cx)),
                                    ),
                            )
                            .child(
                                Button::new("退出 ChatGPT")
                                    .kind(ButtonKind::Plain)
                                    .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                                                .theme(self.theme(cx))
                                                .render()
                                                .w_full(),
                                        ),
                                    )
                                    .child(
                                        IconButton::new(Icon::Trash, "清除已保存的密钥")
                                            .plain()
                                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                                .theme(self.theme(cx)),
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
                                self.theme(cx),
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
}
