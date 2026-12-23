use super::*;

impl AgentWorkspace {
    pub fn external_agents_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::ColorExt as _;
        use gpui_glint::components::Switch;
        let p = self.theme.palette();
        let dark = self.theme.is_dark();
        let theme = self.theme;
        let state = &self.external_agent_ui;
        let agents = &state.catalog.agents;
        let count = agents.len();
        let quiet = |label: &str| {
            Button::new(label.to_owned())
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
        };
        let caption = |text: &str| {
            div()
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(text.to_owned())
        };
        let input_bg = if dark {
            rgb(p.surface_subtle)
        } else {
            rgb(p.surface)
        };
        let field = |label: &str, hint: &str, input: &Entity<TextEntry>, mono: bool| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(34.))
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(input_bg)
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .when(mono, |s| s.font_family("monospace"))
                        .child(input.clone()),
                )
                .when(!hint.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(hint.to_owned()),
                    )
                })
        };

        let mut list =
            div()
                .w(px(208.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h(px(30.))
                        .mb_2()
                        .px_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child(format!("代理 · {count}")),
                        )
                        .child(quiet("刷新").on_click(
                            cx.listener(|this, _, _, cx| this.reload_external_agents(cx)),
                        )),
                );
        for (index, (id, config)) in agents.iter().enumerate() {
            let selected = state.selected.as_ref() == Some(id);
            let id_click = id.clone();
            let status_text = if !config.enabled {
                "已停用".to_owned()
            } else if !config.models.is_empty() {
                format!("已启用 · {} 个模型", config.models.len())
            } else {
                format!("已启用 · {}", config.protocol.label())
            };
            list =
                list.child(
                    div()
                        .id(("external-agent-item", index))
                        .w_full()
                        .px_3()
                        .py(px(9.))
                        .flex()
                        .gap_3()
                        .items_center()
                        .rounded(px(9.))
                        .border_1()
                        .border_color(if selected {
                            rgb(p.border)
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .cursor_pointer()
                        .when(selected, |s| s.bg(rgb(p.surface_subtle)))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(
                            if config.enabled {
                                p.accent
                            } else {
                                p.text_muted
                            },
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(id.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(status_text),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_external_agent(Some(id_click.clone()), cx)
                        })),
                );
        }
        if count == 0 {
            list = list.child(
                div()
                    .px_3()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_size(px(13.)).child("还没有外部代理"))
                    .child(caption(
                        "接入本地 ACP 编码代理，由主 Agent 编排协同或隔离执行。",
                    )),
            );
        }
        let creating = state.selected.is_none();
        list = list.child(
            div().mt_2().child(
                div()
                    .id("external-agent-add")
                    .w_full()
                    .h(px(34.))
                    .rounded(px(9.))
                    .border_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(creating, |s| {
                        s.bg(rgb(p.accent_tint))
                            .border_color(rgb(p.accent).opacity(0.45))
                            .text_color(rgb(p.accent))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!creating, |s| {
                        s.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                            .border_color(rgb(p.border))
                            .text_color(rgb(p.text))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                    })
                    .child("＋ 添加代理")
                    .on_click(cx.listener(|this, _, _, cx| this.select_external_agent(None, cx))),
            ),
        );

        let active_name = state.name.read(cx).value().trim().to_owned();
        let preset_button = |id: &'static str, expected_name: &'static str, label: &'static str| {
            Button::new(label)
                .kind(if active_name == expected_name {
                    ButtonKind::Tinted
                } else {
                    ButtonKind::Glass
                })
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .on_click(
                    cx.listener(move |this, _, _, cx| this.apply_external_agent_preset(id, cx)),
                )
        };
        let presets = div()
            .debug_selector(|| "external-agent-presets".into())
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(if dark {
                rgb(p.surface_subtle).opacity(0.35)
            } else {
                rgb(p.surface_subtle).opacity(0.4)
            })
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("快速预设"),
            )
            .child(preset_button("claude-cli", "claude-code", "Claude Code CLI"))
            .child(preset_button("codex-cli", "codex", "Codex CLI"))
            .child(preset_button("antigravity", "antigravity", "Antigravity ACP"))
            .child(preset_button("opencode", "opencode", "OpenCode ACP"));

        let mut configured = Vec::new();
        let env_val = state.env.read(cx).value().trim().to_owned();
        if !env_val.is_empty() && env_val != "{}" {
            configured.push("环境变量");
        }
        if !state.auth_method.read(cx).value().trim().is_empty() {
            configured.push("认证方式");
        }
        if !state.description.read(cx).value().trim().is_empty() {
            configured.push("能力描述");
        }
        let timeout_val = state.timeout.read(cx).value().trim().to_owned();
        if !timeout_val.is_empty() && timeout_val != "300" {
            configured.push("超时");
        }
        let advanced_summary = if configured.is_empty() {
            "环境变量 · 认证方式 · 能力描述 · 超时".to_owned()
        } else {
            format!("已配置：{}", configured.join(" · "))
        };

        let switch_weak = cx.entity().downgrade();
        let selected_protocol = state.protocol;
        let caps = selected_protocol.capabilities();
        let mut cap_labels = Vec::new();
        if caps.native_resume {
            cap_labels.push("原生续接");
        }
        if caps.structured_stream {
            cap_labels.push("流式事件");
        }
        if caps.interactive_approval {
            cap_labels.push("交互审批");
        }
        if caps.persistent_process {
            cap_labels.push("常驻进程池");
        }
        let protocol_row = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("驱动协议 (AgentDriver)"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(cap_labels.join(" · ")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(Protocol::all().into_iter().map(|proto| {
                        let active = selected_protocol == proto;
                        Button::new(proto.label())
                            .size(ButtonSize::Small)
                            .kind(if active {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Glass
                            })
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.external_agent_ui.protocol = proto;
                                this.external_agent_ui.invalidate();
                                cx.notify();
                            }))
                    })),
            );
        let current_command = state.command.read(cx).value().trim().to_owned();
        let install_recipe = install_recipe_for(&current_command);
        let detected_path = install_recipe
            .as_ref()
            .and_then(|_| state.resolved_command_path(&current_command));
        let (has_bun, _) = if install_recipe.is_some_and(|r| r.package.is_some()) {
            state.detected_pm_flags()
        } else {
            (false, false)
        };
        let detected_pm = install_recipe
            .as_ref()
            .filter(|r| r.package.is_some())
            .and_then(|r| state.resolved_package_manager(r.prefers_npm()));
        let installing = state.installing.is_some();
        let installing_bun = installing && state.installing_bun;
        let installing_agent = installing && !state.installing_bun;
        let install_banner = install_recipe.map(|recipe| {
            let install_cmd = recipe.command_for(detected_pm);
            let mut box_div = div()
                .debug_selector(|| "external-agent-install-banner".into())
                .px_3()
                .py_2p5()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(if dark {
                    rgb(p.surface_subtle).opacity(0.45)
                } else {
                    rgb(p.surface_subtle).opacity(0.55)
                })
                .flex()
                .flex_col()
                .gap_2();

            let top_row = if let Some(found) = detected_path.as_ref() {
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(theme.tokens().success)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .flex_shrink_0()
                            .child("已安装"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family("monospace")
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(gpui_glint::paths::display_path(found)),
                    );
                if recipe.package.is_some() {
                    row = row.child(
                        Button::new(if installing_agent { "更新中…" } else { "更新" })
                            .icon(Icon::Download)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .when(installing, |b| b.disabled())
                            .render()
                            .debug_selector(|| "external-agent-quick-install".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.install_external_agent(recipe, cx);
                            })),
                    );
                }
                row.child(
                    Button::new("官网")
                        .icon(Icon::External)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.open_url(recipe.docs_url);
                        })),
                )
            } else {
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(theme.tokens().warning)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("未检测到本机命令 `{current_command}`")),
                    );
                if let Some(cmd_copy) = install_cmd.clone() {
                    row = row
                        .child(
                            Button::new(if installing_agent { "安装中…" } else { "一键安装" })
                                .icon(Icon::Download)
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Mini)
                                .theme(theme)
                                .when(installing, |b| b.disabled())
                                .render()
                                .debug_selector(|| "external-agent-quick-install".into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.install_external_agent(recipe, cx);
                                })),
                        )
                        .child(
                            Button::new("复制命令")
                                .icon(Icon::Copy)
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        cmd_copy.clone(),
                                    ));
                                    this.external_agent_ui.notice =
                                        Some(format!("已复制安装命令：{cmd_copy}"));
                                    cx.notify();
                                })),
                        );
                } else {
                    row = row.child(
                        Button::new("打开下载页")
                            .icon(Icon::External)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.open_url(recipe.docs_url);
                            })),
                    );
                }
                row.when(recipe.package.is_some(), |r| {
                    r.child(
                        Button::new("官网")
                            .icon(Icon::External)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.open_url(recipe.docs_url);
                            })),
                    )
                })
            };

            box_div = box_div.child(top_row);
            if detected_path.is_none() {
                if let Some(cmd_text) = install_cmd {
                    box_div = box_div.child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(input_bg)
                            .border_1()
                            .border_color(rgb(p.border))
                            .font_family("monospace")
                            .text_size(px(11.))
                            .text_color(rgb(p.text))
                            .child(cmd_text),
                    );
                }
                box_div = box_div.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(recipe.note),
                );
                if recipe.package.is_some()
                    && !has_bun
                    && (!recipe.prefers_npm() || detected_pm.is_none())
                {
                    let bun_hint = if detected_pm == Some(PackageManager::Npm) {
                        "当前将使用 npm 安装；安装 Bun 后可大幅提速"
                    } else {
                        "未检测到 bun 或 npm，推荐先一键安装 Bun"
                    };
                    box_div = box_div.child(
                        div()
                            .pt_1p5()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(bun_hint),
                            )
                            .child(
                                Button::new(if installing_bun {
                                    "安装 Bun 中…"
                                } else {
                                    "安装 Bun"
                                })
                                .icon(Icon::Download)
                                .kind(if detected_pm.is_none() {
                                    ButtonKind::Tinted
                                } else {
                                    ButtonKind::Plain
                                })
                                .size(ButtonSize::Mini)
                                .theme(theme)
                                .when(installing, |b| b.disabled())
                                .render()
                                .debug_selector(|| "external-agent-install-bun".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_bun(cx);
                                })),
                            )
                            .child(
                                Button::new("复制 Bun 命令")
                                    .icon(Icon::Copy)
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            BUN_INSTALL_DISPLAY_COMMAND.to_owned(),
                                        ));
                                        this.external_agent_ui.notice = Some(format!(
                                            "已复制 Bun 安装命令：{BUN_INSTALL_DISPLAY_COMMAND}"
                                        ));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("Bun 官网")
                                    .icon(Icon::External)
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(BUN_DOCS_URL);
                                    })),
                            ),
                    );
                }
            }
            if let Some(log) = &state.install_log {
                box_div = box_div.child(
                    div()
                        .px_2p5()
                        .py_2()
                        .rounded(px(6.))
                        .bg(input_bg)
                        .border_1()
                        .border_color(rgb(p.border))
                        .font_family("monospace")
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .child(log.clone()),
                );
            }
            box_div
        });

        let form = div()
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(protocol_row)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(div().w(px(190.)).flex_shrink_0().child(field(
                        "代理 ID",
                        "主 Agent 委派标识",
                        &state.name,
                        true,
                    )))
                    .child(div().flex_1().min_w_0().child(field(
                        "启动命令",
                        "可执行文件名或绝对路径",
                        &state.command,
                        true,
                    ))),
            )
            .child(field(
                "启动参数",
                "JSON 字符串数组，例如 [\"acp\"]",
                &state.args,
                true,
            ))
            .when_some(install_banner, |form, banner| form.child(banner))
            .child(
                gpui_glint::components::CollapsibleSection::new(
                    "external-agent-advanced-toggle",
                    "高级设置",
                    state.show_advanced,
                )
                .debug_selector("external-agent-advanced-toggle")
                .bordered(true)
                .summary(advanced_summary)
                .theme(theme)
                .on_toggle(cx.listener(|this, _, _, cx| {
                    this.external_agent_ui.show_advanced = !this.external_agent_ui.show_advanced;
                    cx.notify();
                }))
                .child(
                    div()
                        .debug_selector(|| "external-agent-advanced-fields".into())
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pt_1()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_3()
                                .child(div().flex_1().min_w_0().child(field(
                                    "认证方式（可选）",
                                    "如 oauth-personal / gemini-api-key，留空自动协商",
                                    &state.auth_method,
                                    true,
                                )))
                                .child(div().w(px(150.)).flex_shrink_0().child(field(
                                    "默认超时（秒）",
                                    "1–3600，审批期间暂停",
                                    &state.timeout,
                                    true,
                                ))),
                        )
                        .child(field(
                            "环境变量",
                            "JSON 字符串对象；以明文保存在本机，不会注入主模型提示词",
                            &state.env,
                            true,
                        ))
                        .child(field(
                            "能力描述",
                            "说明该外部代理适合的任务类型（例如：架构审查、大型重构）",
                            &state.description,
                            false,
                        )),
                ),
            );

        let mut card = div()
            .flex_1()
            .min_w_0()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.panel))
            .overflow_hidden()
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if state.selected.is_some() {
                                        "编辑外部代理"
                                    } else {
                                        "新建外部代理"
                                    }),
                            )
                            .child(caption(
                                "通过标准 ACP (stdio NDJSON) 作为异构子代理协同执行任务",
                            )),
                    )
                    .child(Icon::External.render(18.).text_color(rgb(p.text_muted))),
            )
            .when(creating, |card| card.child(presets))
            .child(form)
            .child(
                div()
                    .mx_5()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(13.)).child("允许主 Agent 委派"))
                            .child(caption("启用后，将在下次请求对主 Agent 公开该代理能力")),
                    )
                    .child(
                        Switch::new("")
                            .checked(state.enabled)
                            .theme(theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = switch_weak.update(cx, |this, cx| {
                                    this.external_agent_ui.enabled = enabled;
                                    cx.notify();
                                });
                            })
                            .render(),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().when(state.selected.is_some(), |s| {
                        s.child(
                            gpui_glint::components::InlineConfirm::new(
                                "external-agent-delete",
                                state.confirm_delete,
                            )
                            .idle_label("删除代理")
                            .confirm_label("确认删除")
                            .theme(theme)
                            .on_request(cx.listener(|this, _, _, cx| {
                                this.external_agent_ui.confirm_delete = true;
                                cx.notify();
                            }))
                            .on_confirm(cx.listener(|this, _, _, cx| {
                                this.save_external_agent(true, cx);
                            }))
                            .on_cancel(cx.listener(|this, _, _, cx| {
                                this.external_agent_ui.confirm_delete = false;
                                cx.notify();
                            })),
                        )
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(if state.testing.is_some() && !state.syncing_models {
                                    "探测中…"
                                } else {
                                    "测试连接"
                                })
                                .kind(ButtonKind::Plain)
                                .theme(theme)
                                .when(state.testing.is_some(), |b| b.disabled())
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.test_external_agent(cx)),
                                ),
                            )
                            .child(
                                Button::new(if state.testing.is_some() && state.syncing_models {
                                    "同步中…"
                                } else {
                                    "同步模型"
                                })
                                .kind(ButtonKind::Plain)
                                .theme(theme)
                                .when(state.testing.is_some(), |b| b.disabled())
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.sync_external_agent_models(cx)
                                    }),
                                ),
                            )
                            .child(Button::new("保存配置").theme(theme).render().on_click(
                                cx.listener(|this, _, _, cx| this.save_external_agent(false, cx)),
                            )),
                    ),
            );
        if let Some(notice) = &state.notice {
            card = card.child(
                div()
                    .px_5()
                    .py_3()
                    .bg(rgb(p.surface_subtle))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_size(px(12.))
                    .child(notice.clone()),
            );
        }

        let mut detail = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(card)
            .child(caption(
                "测试连接仅发送 ACP initialize 握手；实际任务仍遵守当前对话的权限模式与审批弹窗（外部代理自身沙箱规则同时生效）。",
            ));

        if let Some(info) = &state.probe_info {
            let caps = if info.capabilities.is_empty() {
                "未声明额外扩展能力".to_owned()
            } else {
                info.capabilities.join(" · ")
            };
            detail = detail.child(
                div()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("握手信息"),
                    )
                    .child(caption(&format!(
                        "协议版本：v{} · 名称：{} {}",
                        info.protocol_version,
                        info.agent_name.as_deref().unwrap_or("未知"),
                        info.agent_version.as_deref().unwrap_or("")
                    )))
                    .child(caption(&format!("声明能力：{caps}")))
                    .when(!info.auth_methods.is_empty(), |card| {
                        card.child(caption(&format!(
                            "可用认证方式：{}",
                            info.auth_methods.join(" · ")
                        )))
                    }),
            );
        }

        if !state.models.is_empty() {
            let list_preview = state
                .models
                .iter()
                .map(|m| m.display_name().to_owned())
                .collect::<Vec<_>>()
                .join(" · ");
            let default_label = state
                .default_model
                .as_deref()
                .map(|def| format!(" · 默认：{def}"))
                .unwrap_or_default();
            detail = detail.child(
                div()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "已同步模型 ({}){default_label}",
                                state.models.len()
                            )),
                    )
                    .child(caption(&list_preview)),
            );
        }

        self.settings_container(
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("外部 Agent"),
                        )
                        .child(caption(
                            "接入本机已登录的 Antigravity / Claude Code / Codex / OpenCode 等 ACP 编码代理；支持在输入框模型菜单直接对话，或由主 Agent 按需并行委派与 Worktree 协同。",
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap_5()
                        .child(list)
                        .child(detail),
                )
                .child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .id("external-agent-config-location")
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::disclosure(11., state.show_path))
                                .child("配置文件位置")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.external_agent_ui.show_path =
                                        !this.external_agent_ui.show_path;
                                    cx.notify();
                                })),
                        )
                        .when(state.show_path, |s| {
                            s.child(caption(&gpui_glint::paths::display_path(
                                crate::external_agent::config_path(&self.path),
                            )))
                        }),
                ),
        )
    }
}

