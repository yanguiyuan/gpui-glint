use super::*;

impl gpui::Render for ExternalAgentView {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::ColorExt as _;
        use gpui_glint::components::{
            BadgeTone, CountBadge, InlineConfirm, InputField, SegmentOption, SegmentedControl,
            Switch, ToneBadge, settings_card, settings_page_container,
        };

        let theme = self.theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        let dark = theme.is_dark();
        let state = &*self;
        let agents = &state.catalog.agents;
        let count = agents.len();
        let creating = state.selected.is_none();
        let selected_protocol = state.protocol;
        let mono_family = gpui_glint::code_font::family();

        let input_bg = if dark {
            rgb(p.surface_subtle)
        } else {
            rgb(p.surface)
        };

        let label_col = |label: &str, hint: &str| {
            div()
                .w(px(136.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(label.to_owned()),
                )
                .when(!hint.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(hint.to_owned()),
                    )
                })
        };

        let form_row = |label: &str, hint: &str, control: gpui::AnyElement| {
            div()
                .py_3p5()
                .flex()
                .items_center()
                .gap_4()
                .child(label_col(label, hint))
                .child(div().flex_1().min_w_0().child(control))
        };

        let input_row = |label: &str, hint: &str, input: &Entity<TextEntry>, mono: bool| {
            let control = div()
                .w_full()
                .min_w_0()
                .when(mono, |el| el.font_family(mono_family.clone()))
                .child(
                    InputField::new("")
                        .control(input.clone())
                        .theme(theme)
                        .render()
                        .w_full(),
                )
                .into_any_element();
            form_row(label, hint, control)
        };

        // 1. Page header
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("外部 Agent"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("接入本机已登录的 ACP / CLI 编码代理，用于对话直连或主 Agent 并行委派。"),
                    ),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new("刷新")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.reload_external_agents(cx)),
                            ),
                    )
                    .child(
                        Button::new("添加代理")
                            .icon(Icon::Plus)
                            .kind(if creating {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Glass
                            })
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("external-agent-add")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.select_external_agent(None, cx)),
                            ),
                    ),
            );

        // 2. Horizontal agent profile strip (replaces double-sidebar list)
        let profile_strip = if count == 0 {
            div()
                .w_full()
                .px_4()
                .py_3p5()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("还没有已配置的外部代理"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child("从下方快速预设中选择一个编码代理开始接入。"),
                        ),
                )
        } else {
            let mut strip = div().w_full().flex().flex_wrap().gap_2p5();
            for (index, (id, config)) in agents.iter().enumerate() {
                let selected = state.selected.as_ref() == Some(id);
                let id_click = id.clone();
                let status_text = if !config.enabled {
                    "已停用".to_owned()
                } else if !config.models.is_empty() {
                    format!("{} 个模型", config.models.len())
                } else {
                    "未同步模型".to_owned()
                };
                let dot_color = if config.enabled {
                    t.success
                } else {
                    p.text_muted
                };
                strip = strip.child(
                    div()
                        .id(("external-agent-item", index))
                        .min_w(px(196.))
                        .max_w(px(268.))
                        .flex_1()
                        .px_3p5()
                        .py_2p5()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if selected {
                            rgb(p.accent).opacity(0.65)
                        } else {
                            rgb(p.border)
                        })
                        .when(selected, |s| s.bg(rgb(p.accent_tint)))
                        .when(!selected, |s| {
                            s.bg(if dark {
                                rgb(p.surface_subtle).opacity(0.28)
                            } else {
                                rgb(p.panel)
                            })
                            .hover(|h| h.bg(rgb(p.surface_subtle)))
                        })
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(6.))
                                        .h(px(6.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(dot_color)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(id.clone()),
                                )
                                .child(
                                    ToneBadge::new(config.protocol.short_badge())
                                        .tone(if selected {
                                            BadgeTone::Accent
                                        } else {
                                            BadgeTone::Neutral
                                        })
                                        .theme(theme)
                                        .render(),
                                ),
                        )
                        .child(
                            div()
                                .pl(px(14.))
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(status_text),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_external_agent(Some(id_click.clone()), cx)
                        })),
                );
            }
            strip
        };

        // 3. Preset quick-start cards when creating a new agent
        let active_name = state.name.read(cx).value().trim().to_owned();
        let preset_card =
            |id: &'static str, expected_name: &'static str, title: &'static str, tag: &'static str| {
                let active = active_name == expected_name;
                div()
                    .id(SharedString::from(format!("external-agent-preset-{id}")))
                    .flex_1()
                    .min_w(px(160.))
                    .px_3p5()
                    .py_2p5()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if active {
                        rgb(p.accent).opacity(0.65)
                    } else {
                        rgb(p.border)
                    })
                    .when(active, |el| el.bg(rgb(p.accent_tint)))
                    .when(!active, |el| {
                        el.bg(if dark {
                            rgb(p.surface_subtle).opacity(0.28)
                        } else {
                            rgb(p.panel)
                        })
                        .hover(|h| h.bg(rgb(p.surface_subtle)))
                    })
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(tag),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_external_agent_preset(id, cx)
                    }))
            };
        let presets = div()
            .debug_selector(|| "external-agent-presets".into())
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_muted))
                    .child("快速预设"),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(preset_card(
                        "claude-cli",
                        "claude-code",
                        "Claude Code CLI",
                        "原生 CLI · stream-json",
                    ))
                    .child(preset_card(
                        "codex-cli",
                        "codex",
                        "Codex CLI",
                        "原生 CLI · JSONL",
                    ))
                    .child(preset_card(
                        "antigravity",
                        "antigravity",
                        "Antigravity ACP",
                        "ACP · stdio NDJSON",
                    ))
                    .child(preset_card(
                        "opencode",
                        "opencode",
                        "OpenCode ACP",
                        "ACP · stdio NDJSON",
                    )),
            );

        // 4. Identity & primary action bar for the active agent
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
        let identity_title = state
            .selected
            .clone()
            .unwrap_or_else(|| "新建外部代理".to_owned());
        let switch_weak = cx.entity().downgrade();
        let probing = state.testing.is_some() && !state.syncing_models;
        let syncing = state.testing.is_some() && state.syncing_models;

        let identity_bar = div()
            .pt_1()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(identity_title),
                            )
                            .child(
                                ToneBadge::new(selected_protocol.short_badge())
                                    .tone(BadgeTone::Accent)
                                    .theme(theme)
                                    .render(),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child(cap_labels.join(" · ")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        Switch::new("启用")
                            .checked(state.enabled)
                            .theme(theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = switch_weak.update(cx, |this, cx| {
                                    this.enabled = enabled;
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                    .child(
                        Button::new(if probing { "探测中…" } else { "测试连接" })
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .when(state.testing.is_some(), |b| b.disabled())
                            .render()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.test_external_agent(cx)),
                            ),
                    )
                    .child(
                        Button::new("保存配置")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.save_external_agent(false, cx)),
                            ),
                    ),
            );

        // 5. Connection & runtime configuration card (aligned key-value rows)
        let protocols = Protocol::all();
        let selected_proto_idx = protocols
            .iter()
            .position(|proto| *proto == selected_protocol)
            .unwrap_or(0);
        let weak_proto = cx.entity().downgrade();
        let protocol_control = SegmentedControl::new([
            SegmentOption::new(protocols[0].label()),
            SegmentOption::new(protocols[1].label()),
            SegmentOption::new(protocols[2].label()),
        ])
        .id("external-agent-protocol")
        .selected(selected_proto_idx)
        .theme(theme)
        .on_change(move |index, _, cx| {
            let next = protocols.get(index).copied().unwrap_or(Protocol::Acp);
            let _ = weak_proto.update(cx, |this, cx| {
                this.protocol = next;
                this.invalidate();
                cx.notify();
            });
        })
        .render();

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

        let runtime_row = install_recipe.map(|recipe| {
            let install_cmd = recipe.command_for(detected_pm);
            let mut content = div()
                .debug_selector(|| "external-agent-install-banner".into())
                .w_full()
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
                            .bg(rgb(t.success)),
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
                            .font_family(mono_family.clone())
                            .text_size(px(11.5))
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
                            .bg(rgb(t.warning)),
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
                            Button::new(if installing_agent {
                                "安装中…"
                            } else {
                                "一键安装"
                            })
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
                                    this.notice = Some(format!("已复制安装命令：{cmd_copy}"));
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

            content = content.child(top_row);
            if detected_path.is_none() {
                if let Some(cmd_text) = install_cmd {
                    content = content.child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(input_bg)
                            .border_1()
                            .border_color(rgb(p.border))
                            .font_family(mono_family.clone())
                            .text_size(px(11.))
                            .text_color(rgb(p.text))
                            .child(cmd_text),
                    );
                }
                content = content.child(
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
                    content = content.child(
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
                                        this.notice = Some(format!(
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
                content = content.child(
                    div()
                        .px_2p5()
                        .py_2()
                        .rounded(px(6.))
                        .bg(input_bg)
                        .border_1()
                        .border_color(rgb(p.border))
                        .font_family(mono_family.clone())
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .child(log.clone()),
                );
            }
            form_row("本机运行环境", "", content.into_any_element())
        });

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

        let connection_card = settings_card(theme)
            .child(form_row(
                "驱动协议",
                "选择与代理通信的协议",
                protocol_control.into_any_element(),
            ))
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(input_row(
                "代理 ID",
                "主 Agent 委派标识",
                &state.name,
                true,
            ))
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(input_row(
                "启动命令",
                "可执行文件名或绝对路径",
                &state.command,
                true,
            ))
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(input_row(
                "启动参数",
                "JSON 字符串数组",
                &state.args,
                true,
            ))
            .when_some(runtime_row, |card, row| {
                card.child(div().border_t_1().border_color(rgb(p.border)))
                    .child(row)
            })
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                div()
                    .id("external-agent-advanced-toggle")
                    .debug_selector(|| "external-agent-advanced-toggle".into())
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::disclosure(12., state.show_advanced))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("高级设置"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(advanced_summary),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_advanced = !this.show_advanced;
                        cx.notify();
                    })),
            )
            .when(state.show_advanced, |card| {
                card.child(
                    div()
                        .debug_selector(|| "external-agent-advanced-fields".into())
                        .pb_2()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .child(input_row(
                            "认证方式（可选）",
                            "留空自动协商",
                            &state.auth_method,
                            true,
                        ))
                        .child(div().border_t_1().border_color(rgb(p.border)))
                        .child(input_row(
                            "默认超时（秒）",
                            "1–3600，审批期间暂停",
                            &state.timeout,
                            true,
                        ))
                        .child(div().border_t_1().border_color(rgb(p.border)))
                        .child(input_row(
                            "环境变量",
                            "JSON 对象，仅存本机",
                            &state.env,
                            true,
                        ))
                        .child(div().border_t_1().border_color(rgb(p.border)))
                        .child(input_row(
                            "能力描述",
                            "供主 Agent 编排参考",
                            &state.description,
                            false,
                        )),
                )
            });

        // 6. Available models card (interactive default selection chips)
        let models_card = settings_card(theme)
            .child(
                div()
                    .py_3p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("可用模型"),
                            )
                            .when(!state.models.is_empty(), |row| {
                                row.child(
                                    CountBadge::new(state.models.len().to_string())
                                        .theme(theme)
                                        .render(),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child("点击模型设为默认"),
                                )
                            }),
                    )
                    .child(
                        Button::new(if syncing { "同步中…" } else { "同步模型" })
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .when(state.testing.is_some(), |b| b.disabled())
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sync_external_agent_models(cx)
                            })),
                    ),
            )
            .child(
                div()
                    .pb_4()
                    .when(state.models.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child("尚未同步模型列表，点击右上角「同步模型」获取可用模型。"),
                        )
                    })
                    .when(!state.models.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap_2().children(
                            state.models.iter().enumerate().map(|(idx, model)| {
                                let is_default =
                                    state.default_model.as_deref() == Some(model.id.as_str());
                                let model_id = model.id.clone();
                                let selector = format!("external-agent-model-{}", model.id);
                                div()
                                    .id(("external-agent-model", idx))
                                    .debug_selector(move || selector.clone())
                                    .px_2p5()
                                    .py_1()
                                    .rounded(px(7.))
                                    .border_1()
                                    .border_color(if is_default {
                                        rgb(p.accent).opacity(0.75)
                                    } else {
                                        rgb(p.border)
                                    })
                                    .when(is_default, |chip| {
                                        chip.bg(rgb(p.accent_tint))
                                            .text_color(rgb(p.accent))
                                            .font_weight(FontWeight::MEDIUM)
                                    })
                                    .when(!is_default, |chip| {
                                        chip.bg(rgb(p.surface_subtle))
                                            .text_color(rgb(p.text))
                                            .hover(|h| h.border_color(rgb(p.accent).opacity(0.45)))
                                    })
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(11.5))
                                    .child(model.display_name().to_owned())
                                    .when(is_default, |chip| {
                                        chip.child(
                                            div()
                                                .px_1()
                                                .rounded(px(4.))
                                                .bg(rgb(p.accent).opacity(0.14))
                                                .text_size(px(10.))
                                                .child("默认"),
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_default_model(model_id.clone(), cx);
                                    }))
                            }),
                        ))
                    }),
            );

        // 7. Notice & handshake info cards
        let notice_banner = state.notice.as_ref().map(|notice| {
            div()
                .w_full()
                .px_4()
                .py_2p5()
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface_subtle))
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .child(notice.clone())
        });

        let probe_card = state.probe_info.as_ref().map(|info| {
            let caps = if info.capabilities.is_empty() {
                "未声明额外扩展能力".to_owned()
            } else {
                info.capabilities.join(" · ")
            };
            settings_card(theme)
                .py_3p5()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("握手信息"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "协议版本：v{} · 名称：{} {}",
                            info.protocol_version,
                            info.agent_name.as_deref().unwrap_or("未知"),
                            info.agent_version.as_deref().unwrap_or("")
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!("声明能力：{caps}")),
                )
                .when(!info.auth_methods.is_empty(), |card| {
                    card.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child(format!("可用认证方式：{}", info.auth_methods.join(" · "))),
                    )
                })
        });

        // 8. Quiet footer with config path & demoted destructive delete
        let footer = div()
            .pt_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div()
                                    .id("external-agent-config-location")
                                    .flex_shrink_0()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.text_muted))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .hover(|s| s.text_color(rgb(p.text)))
                                    .child(Icon::disclosure(11., state.show_path))
                                    .child("配置文件位置")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_path = !this.show_path;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child("测试连接仅发送握手；实际执行遵守当前对话权限与审批规则"),
                            ),
                    )
                    .when(state.selected.is_some(), |row| {
                        row.child(
                            InlineConfirm::new("external-agent-delete", state.confirm_delete)
                                .idle_label("删除代理")
                                .confirm_label("确认删除")
                                .theme(theme)
                                .on_request(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = true;
                                    cx.notify();
                                }))
                                .on_confirm(cx.listener(|this, _, _, cx| {
                                    this.save_external_agent(true, cx);
                                }))
                                .on_cancel(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = false;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(state.show_path, |el| {
                el.child(
                    div()
                        .font_family(mono_family.clone())
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(gpui_glint::paths::display_path(
                            crate::external_agent::config_path(&state.anchor),
                        )),
                )
            });

        settings_page_container(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_5()
                .child(header)
                .child(profile_strip)
                .when(creating, |page| page.child(presets))
                .child(identity_bar)
                .child(connection_card)
                .when_some(notice_banner, |page, banner| page.child(banner))
                .when_some(probe_card, |page, card| page.child(card))
                .child(models_card)
                .child(footer),
        )
    }
}
