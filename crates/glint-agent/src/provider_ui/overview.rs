use super::*;

impl AgentWorkspace {
    pub(crate) fn settings_overview(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let section = self.provider_settings.section;
        if section == Section::LanguageTools {
            return self.settings_container(self.language_tool_settings(cx));
        }
        let row = |title: &str, description: String, value: String| {
            self.overview_row(title, description, value, cx)
        };
        let mut card = self.overview_card(cx);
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
                            .theme(self.theme(cx))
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
                            .kind(ButtonKind::Plain).size(ButtonSize::Small).theme(self.theme(cx)).render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history.compaction_settings.enabled = !this.history.compaction_settings.enabled;
                                this.save(cx); cx.notify();
                            }))))
                    .child(div().py_4().flex().items_center().gap_3()
                        .child(div().flex_1().child("自动压缩阈值"))
                        .child(div().w(px(110.)).child(self.provider_settings.compaction_threshold.clone()))
                        .child("%")
                        .child(Button::new("保存").size(ButtonSize::Small).theme(self.theme(cx)).render()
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
                        .child(Button::new("保存额度").size(ButtonSize::Small).theme(self.theme(cx)).render()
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
                        .child(Button::new("恢复默认").kind(ButtonKind::Plain).size(ButtonSize::Small).theme(self.theme(cx)).render()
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
                let ui_tokens = self.theme(cx).tokens();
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
                                            self.theme(cx).name(),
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
                            .selected(appearance_segment(self.theme(cx)))
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                            .theme(self.theme(cx))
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
                    .child(div().mt_4().font_weight(FontWeight::SEMIBOLD).child("代码字体"))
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
                            .theme(self.theme(cx))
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
                                    .theme(self.theme(cx))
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
                                .theme(self.theme(cx))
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
                                    .theme(self.theme(cx))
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
                page = self.append_shortcuts_section(page, cx);
            }
            _ => {}
        }
        self.settings_container(page)
    }
}

