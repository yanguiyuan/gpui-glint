use super::*;
use gpui_glint::components::{
    BadgeTone, SettingsCard, SettingsNotice, SettingsPage, SettingsPageHeader, SettingsRow,
    SettingsSection, ToneBadge,
};

impl AgentWorkspace {
    pub(crate) fn settings_overview(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let p = theme.palette();
        let section = self.provider_settings.section;
        if section == Section::LanguageTools {
            return self.language_tool_settings(cx);
        }
        if section == Section::Shortcuts {
            return self.shortcuts_settings_page(cx);
        }
        match section {
            Section::General => {
                let quick_replies_weak = cx.entity().downgrade();
                let compaction_weak = cx.entity().downgrade();
                let card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("当前 Provider", theme)
                            .description("用于新消息的模型连接。")
                            .value(if self.provider.enabled {
                                self.provider.name.clone()
                            } else {
                                "未连接".into()
                            }),
                    )
                    .row(
                        SettingsRow::new("会话与草稿", theme)
                            .description("保存在本机，启动时恢复上次会话。")
                            .value("自动保存"),
                    )
                    .row(
                        SettingsRow::new("输入方式", theme)
                            .description("通过 Shift + Enter 插入新行。")
                            .value("Enter 发送"),
                    )
                    .row(
                        SettingsRow::new("快捷回复建议", theme)
                            .description("回复结束后生成可点击发送的建议，也可忽略。会额外调用当前模型。")
                            .trailing(
                                Switch::new("启用")
                                    .checked(self.history.quick_replies_enabled)
                                    .theme(theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = quick_replies_weak.update(cx, |this, cx| {
                                            this.set_quick_replies_enabled(enabled, cx)
                                        });
                                    })
                                    .render()
                                    .debug_selector(|| "quick-replies-enabled".into()),
                            ),
                    )
                    .row(
                        SettingsRow::new("自动压缩会话", theme)
                            .description("发送前检查上下文占用；达到阈值时摘要旧消息，保留最近两轮。")
                            .trailing(
                                Switch::new("启用")
                                    .checked(self.history.compaction_settings.enabled)
                                    .theme(theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = compaction_weak.update(cx, |this, cx| {
                                            this.history.compaction_settings.enabled = enabled;
                                            this.save(cx);
                                            cx.notify();
                                        });
                                    })
                                    .render(),
                            ),
                    )
                    .row(
                        SettingsRow::new("自动压缩阈值", theme)
                            .description("原始消息保留在本机。压缩会调用当前模型，产生额外用量；上下文占用未知时不会自动压缩，可在会话顶部手动压缩。")
                            .trailing(
                                div()
                                    .w(px(88.))
                                    .child(
                                        InputField::new("")
                                            .control(
                                                self.provider_settings
                                                    .compaction_threshold
                                                    .clone(),
                                            )
                                            .theme(theme)
                                            .render()
                                            .w_full(),
                                    ),
                            )
                            .trailing(div().text_size(px(12.)).text_color(rgb(p.text_muted)).child("%"))
                            .trailing(
                                Button::new("保存")
                                    .size(ButtonSize::Small)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "save-compaction-settings".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let value = this
                                            .provider_settings
                                            .compaction_threshold
                                            .read(cx)
                                            .value()
                                            .to_owned();
                                        match crate::compaction::parse_threshold(&value) {
                                            Ok(value) => {
                                                this.history
                                                    .compaction_settings
                                                    .threshold_percent = value;
                                                this.provider_settings.compaction_message =
                                                    Some("压缩设置已保存".into());
                                                this.save(cx);
                                            }
                                            Err(error) => {
                                                this.provider_settings.compaction_message =
                                                    Some(error)
                                            }
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some_raw(
                        self.provider_settings.compaction_message.clone(),
                        |message| {
                            div()
                                .pb_3()
                                .child(SettingsNotice::new(message, theme))
                        },
                    )
                    .row(
                        SettingsRow::new("单轮最大工具调用次数", theme)
                            .description(format!(
                                "单次用户提问最多可执行的工具调用次数（{}-{}，默认 {}）。达到上限后超出的调用标记为未执行。",
                                model::MIN_MAX_CALLS_PER_TURN,
                                model::MAX_MAX_CALLS_PER_TURN,
                                model::DEFAULT_MAX_CALLS_PER_TURN
                            ))
                            .trailing(
                                div().w(px(88.)).child(
                                    InputField::new("")
                                        .control(
                                            self.provider_settings.max_calls_per_turn.clone(),
                                        )
                                        .theme(theme)
                                        .render()
                                        .w_full(),
                                ),
                            )
                            .trailing(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("次"),
                            ),
                    )
                    .row(
                        SettingsRow::new("单轮最大调用轮次", theme)
                            .description(format!(
                                "单次用户提问最多与模型交互的工具轮次（{}-{}，默认 {}）。",
                                model::MIN_MAX_ROUNDS_PER_TURN,
                                model::MAX_MAX_ROUNDS_PER_TURN,
                                model::DEFAULT_MAX_ROUNDS_PER_TURN
                            ))
                            .trailing(
                                div().w(px(88.)).child(
                                    InputField::new("")
                                        .control(
                                            self.provider_settings.max_rounds_per_turn.clone(),
                                        )
                                        .theme(theme)
                                        .render()
                                        .w_full(),
                                ),
                            )
                            .trailing(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("轮"),
                            ),
                    )
                    .raw_child(
                        div()
                            .pb_3p5()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("恢复默认")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Small)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "reset-tool-budget-settings".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let defaults = model::ToolBudgetSettings::default();
                                        this.history.tool_budget = defaults;
                                        this.provider_settings.max_calls_per_turn.update(
                                            cx,
                                            |e, cx| {
                                                e.set_value(
                                                    defaults.max_calls_per_turn.to_string(),
                                                    cx,
                                                );
                                            },
                                        );
                                        this.provider_settings.max_rounds_per_turn.update(
                                            cx,
                                            |e, cx| {
                                                e.set_value(
                                                    defaults.max_rounds_per_turn.to_string(),
                                                    cx,
                                                );
                                            },
                                        );
                                        this.provider_settings.tool_budget_message =
                                            Some("已恢复默认额度（80 次 / 60 轮）".into());
                                        this.save(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("保存额度")
                                    .size(ButtonSize::Small)
                                    .theme(theme)
                                    .render()
                                    .debug_selector(|| "save-tool-budget-settings".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let calls_raw = this
                                            .provider_settings
                                            .max_calls_per_turn
                                            .read(cx)
                                            .value()
                                            .to_owned();
                                        let rounds_raw = this
                                            .provider_settings
                                            .max_rounds_per_turn
                                            .read(cx)
                                            .value()
                                            .to_owned();
                                        match (
                                            model::parse_max_calls_per_turn(&calls_raw),
                                            model::parse_max_rounds_per_turn(&rounds_raw),
                                        ) {
                                            (Ok(max_calls), Ok(max_rounds)) => {
                                                this.history.tool_budget =
                                                    model::ToolBudgetSettings {
                                                        max_calls_per_turn: max_calls,
                                                        max_rounds_per_turn: max_rounds,
                                                    };
                                                this.provider_settings.tool_budget_message =
                                                    Some("工具调用额度已保存".into());
                                                this.save(cx);
                                            }
                                            (Err(err), _) | (_, Err(err)) => {
                                                this.provider_settings.tool_budget_message =
                                                    Some(err);
                                            }
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some_raw(
                        self.provider_settings.tool_budget_message.clone(),
                        |message| div().pb_3().child(SettingsNotice::new(message, theme)),
                    );

                SettingsPage::new(
                    SettingsPageHeader::new(section.title(), theme)
                        .subtitle("会话行为、上下文自动压缩与单轮工具调用额度。"),
                )
                .child(SettingsSection::new("会话", theme).child(card))
                .child(
                    SettingsSection::new("提交信息", theme)
                        .child(self.commit_prompt_settings(cx)),
                )
                .render()
            }
            Section::Appearance => {
                let preferred_light = self.host_light_theme();
                let preferred_dark = self.host_dark_theme();
                let ui_tokens = theme.tokens();

                let theme_card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("窗口外观", theme)
                            .description(format!(
                                "当前为{} · 浅色默认「{}」，深色默认「{}」，左下角明暗切换将在这两套主题间切换。",
                                theme.name(),
                                preferred_light.name(),
                                preferred_dark.name()
                            ))
                            .trailing({
                                let weak = cx.entity().downgrade();
                                SegmentedControl::new([
                                    SegmentOption::new("浅色")
                                        .debug_selector("theme-appearance-light"),
                                    SegmentOption::new("深色")
                                        .debug_selector("theme-appearance-dark"),
                                ])
                                .id("theme-appearance")
                                .selected(appearance_segment(theme))
                                .theme(theme)
                                .on_change(move |index, _, cx| {
                                    let dark = index == 1;
                                    let _ = weak.update(cx, |this, cx| {
                                        this.set_host_dark_mode(dark, cx);
                                    });
                                })
                                .render()
                            }),
                    )
                    .row(
                        div()
                            .py_3p5()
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

                let git_card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("文件展示形态", theme)
                            .description("列表显示完整路径；树形目录按文件夹分组，可展开或折叠。")
                            .trailing({
                                let weak = cx.entity().downgrade();
                                SegmentedControl::new([
                                    SegmentOption::new("列表")
                                        .debug_selector("workspace-display-list"),
                                    SegmentOption::new("树形目录")
                                        .debug_selector("workspace-display-tree"),
                                ])
                                .id("workspace-display-mode")
                                .selected(usize::from(
                                    self.history.workspace_display
                                        == crate::workspace_tree::DisplayMode::Tree,
                                ))
                                .theme(theme)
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
                            }),
                    )
                    .row(
                        SettingsRow::new("Diff 展示形态", theme)
                            .description("经典按面板宽度切换单栏或并排；并排按行对齐补空；桥接分栏采用左右紧凑流与曲线连接带。")
                            .trailing({
                                let weak = cx.entity().downgrade();
                                let selected = match self.history.diff_style {
                                    gpui_glint::components::DiffStyle::Classic => 0,
                                    gpui_glint::components::DiffStyle::Split => 1,
                                    gpui_glint::components::DiffStyle::Bridge => 2,
                                };
                                SegmentedControl::new([
                                    SegmentOption::new("经典").debug_selector("diff-style-classic"),
                                    SegmentOption::new("并排").debug_selector("diff-style-split"),
                                    SegmentOption::new("桥接分栏")
                                        .debug_selector("diff-style-bridge"),
                                ])
                                .id("diff-display-style")
                                .selected(selected)
                                .theme(theme)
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
                            }),
                    );

                let doc_card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("正文宽度", theme)
                            .description("控制 Agent 消息流与 Markdown 文档的正文最大宽度：标准（820px）、较宽（1120px）或铺满窗口。")
                            .trailing({
                                let weak = cx.entity().downgrade();
                                let selected = match self.history.content_width {
                                    gpui_glint::components::DocumentContentWidth::Standard => 0,
                                    gpui_glint::components::DocumentContentWidth::Wide => 1,
                                    gpui_glint::components::DocumentContentWidth::Full => 2,
                                };
                                SegmentedControl::new([
                                    SegmentOption::new("标准")
                                        .debug_selector("content-width-standard"),
                                    SegmentOption::new("较宽")
                                        .debug_selector("content-width-wide"),
                                    SegmentOption::new("铺满")
                                        .debug_selector("content-width-full"),
                                ])
                                .id("document-content-width")
                                .selected(selected)
                                .theme(theme)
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
                            }),
                    )
                    .row(
                        SettingsRow::new("目录展示形态", theme)
                            .description("经典在左侧展开或收起目录栏；悬浮在文档左侧显示目录指示条，悬停展开目录卡片并支持固定。")
                            .trailing({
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
                                .theme(theme)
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
                            }),
                    );

                SettingsPage::new(
                    SettingsPageHeader::new(section.title(), theme)
                        .subtitle("主题外观、工作区视图形态与代码字体。"),
                )
                .child(SettingsSection::new("主题", theme).child(theme_card))
                .child(SettingsSection::new("Git 工作区", theme).child(git_card))
                .child(SettingsSection::new("文档与对话", theme).child(doc_card))
                .child(
                    SettingsSection::new("代码字体", theme).child(self.code_font_settings(cx)),
                )
                .render()
            }
            Section::Layout => {
                let terminal_card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("默认位置", theme)
                            .description("启动时终端面板显示的位置。修改后立即生效，也可在面板中临时切换。")
                            .trailing({
                                let weak = cx.entity().downgrade();
                                SegmentedControl::new([
                                    SegmentOption::new("下方")
                                        .debug_selector("terminal-position-bottom"),
                                    SegmentOption::new("右侧")
                                        .debug_selector("terminal-position-right"),
                                ])
                                .id("terminal-default-position")
                                .selected(usize::from(
                                    self.history.terminal_default_position
                                        == crate::terminal_ui::Position::Right,
                                ))
                                .theme(theme)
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
                    .row(
                        SettingsRow::new("AI 命令翻译模型", theme)
                            .description("终端按 Ctrl+K（或右键）将自然语言转为命令时使用的模型。默认跟随当前对话模型，也可指定内置模型或外部 Agent。外部 Agent 会收到输入和终端上下文。")
                            .trailing(self.provider_settings.terminal_ai_select.clone()),
                    );

                let ws = &self.history.workbench_settings;
                let toggle_row =
                    |title: &'static str,
                     desc: &'static str,
                     selector: &'static str,
                     checked: bool,
                     apply: Box<dyn Fn(&mut glint_ide::settings::WorkbenchSettings, bool)>,
                     cx: &mut Context<Self>| {
                        let weak = cx.entity().downgrade();
                        SettingsRow::new(title, theme)
                            .description(desc)
                            .trailing(
                                Switch::new("启用")
                                    .checked(checked)
                                    .theme(theme)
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

                let features_card = SettingsCard::new(theme)
                    .row(toggle_row(
                        "LSP 语言服务",
                        "提供跳转定义、查找引用与语义符号大纲。关闭后立即终止语言服务器进程并回退到本地解析。",
                        "feature-lsp-enabled",
                        ws.features.lsp_enabled,
                        Box::new(|s, v| s.features.lsp_enabled = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "Git 变更自动监听",
                        "后台监听工作区文件变动自动刷新变更树与 Diff。关闭后释放文件监听，仅保留手动刷新。",
                        "feature-git-auto-watch",
                        ws.features.git_auto_watch,
                        Box::new(|s, v| s.features.git_auto_watch = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "状态栏本机 CPU / 内存监控",
                        "在项目页状态栏空间充足时显示本机实时占用。关闭后立即停止后台采样。",
                        "feature-system-metrics-bar",
                        ws.features.system_metrics_bar,
                        Box::new(|s, v| s.features.system_metrics_bar = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "分屏编辑",
                        "允许将文件向右拆分双栏对照编辑。关闭后自动收起右侧分屏并隐藏拆分入口。",
                        "feature-split-editor",
                        ws.features.split_editor,
                        Box::new(|s, v| s.features.split_editor = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "编辑器 AI 协作入口",
                        "在标签右键菜单中显示「发送到对话」等 AI 联动操作。",
                        "feature-ai-editor-actions",
                        ws.features.ai_editor_actions,
                        Box::new(|s, v| s.features.ai_editor_actions = v),
                        cx,
                    ));

                let editor_card = SettingsCard::new(theme)
                    .row(toggle_row(
                        "括号成对高亮",
                        "光标贴近 () / [] / {} 时高亮匹配的另一侧括号。",
                        "editor-match-brackets",
                        ws.editor.match_brackets,
                        Box::new(|s, v| s.editor.match_brackets = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "自动闭合括号与引号",
                        "输入左括号或引号时自动补全配对字符、包裹选区与成对退格删除。",
                        "editor-auto-close-pairs",
                        ws.editor.auto_close_pairs,
                        Box::new(|s, v| s.editor.auto_close_pairs = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "同名变量高亮",
                        "选中或光标停留在标识符上时，高亮当前文件中所有同名引用。",
                        "editor-highlight-occurrences",
                        ws.editor.highlight_symbol_occurrences,
                        Box::new(|s, v| s.editor.highlight_symbol_occurrences = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "滚动条标记条（Overview Ruler）",
                        "在垂直滚动条轨道上按比例绘制搜索命中与同名引用色块。",
                        "editor-overview-ruler",
                        ws.editor.overview_ruler,
                        Box::new(|s, v| s.editor.overview_ruler = v),
                        cx,
                    ))
                    .row(toggle_row(
                        "多光标批量编辑",
                        "支持 Alt+J / Ctrl+D 依次选中下一个同名词并同步输入或删除。",
                        "editor-multi-cursor",
                        ws.editor.multi_cursor,
                        Box::new(|s, v| s.editor.multi_cursor = v),
                        cx,
                    ));

                SettingsPage::new(
                    SettingsPageHeader::new(section.title(), theme)
                        .subtitle("终端面板、工作台功能模块与编辑器辅助行为。"),
                )
                .child(SettingsSection::new("终端面板", theme).child(terminal_card))
                .child(SettingsSection::new("工作台功能模块", theme).child(features_card))
                .child(SettingsSection::new("编辑器行为", theme).child(editor_card))
                .render()
            }
            Section::Storage => {
                let card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("会话记录", theme)
                            .description("SQLite 保存会话、草稿、项目、供应商、日程与记忆。")
                            .value(format!("{} 个会话", self.history.sessions.len())),
                    )
                    .row(
                        SettingsRow::new("SQLite 数据库", theme)
                            .description(gpui_glint::paths::display_path(crate::database::path(
                                &self.path,
                            )))
                            .value("WAL"),
                    )
                    .row(
                        SettingsRow::new("数据目录", theme).description(
                            gpui_glint::paths::display_path(
                                self.path.parent().unwrap_or(std::path::Path::new(".")),
                            ),
                        ),
                    )
                    .row(
                        SettingsRow::new("API Key", theme)
                            .description("密钥以明文保存在本机 SQLite 独立表中。")
                            .value("本地 SQLite"),
                    );

                SettingsPage::new(
                    SettingsPageHeader::new(section.title(), theme)
                        .subtitle("本机数据目录与 SQLite 数据库信息。"),
                )
                .child(SettingsSection::new("本地数据", theme).child(card))
                .render()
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
                let status_tone = if unlocked {
                    BadgeTone::Success
                } else {
                    BadgeTone::Neutral
                };
                let status_desc = if unlocked {
                    "凭据已解锁，已配置环境变量标识的条目会注入新启动的本地终端与命令。"
                } else if initialized {
                    "密码箱已锁定，解锁后可查看账号与注入环境变量。"
                } else {
                    "尚未初始化密码箱。"
                };
                let vault_entity = self.vault.clone();
                let vault_toggle = self.vault.clone();
                let workspace_weak = cx.entity().downgrade();

                let card = SettingsCard::new(theme)
                    .row(
                        SettingsRow::new("当前状态", theme)
                            .description(status_desc)
                            .trailing(
                                ToneBadge::new(status_label)
                                    .tone(status_tone)
                                    .theme(theme)
                                    .render(),
                            )
                            .trailing(
                                Button::new(if unlocked {
                                    "立即锁定"
                                } else if no_master {
                                    "立即解锁"
                                } else {
                                    "打开密码箱"
                                })
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Small)
                                .theme(theme)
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
                    .row(
                        SettingsRow::new("无需主密码", theme)
                            .description("开启后启动应用时自动解锁密码箱，并自动注入已配置的环境变量；关闭后需输入主密码解锁。")
                            .trailing(
                                Switch::new("启用")
                                    .checked(no_master)
                                    .theme(theme)
                                    .on_change(move |enabled, _, cx| {
                                        let needs_vault_page = vault_toggle.update(
                                            cx,
                                            |vault, cx| {
                                                vault.set_no_master_password(enabled, cx);
                                                let needs_nav = (enabled && !vault.is_unlocked())
                                                    || (!enabled && vault.is_unlocked());
                                                if needs_nav {
                                                    vault.request_navigation(cx);
                                                }
                                                needs_nav
                                            },
                                        );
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

                SettingsPage::new(
                    SettingsPageHeader::new(section.title(), theme)
                        .subtitle("管理本地凭据解锁状态与终端环境变量自动注入。"),
                )
                .child(SettingsSection::new("安全与解锁", theme).child(card))
                .render()
            }
            _ => SettingsPage::new(SettingsPageHeader::new(section.title(), theme)).render(),
        }
    }
}
