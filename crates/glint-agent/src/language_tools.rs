use super::*;
pub use glint_ide::language_tools::{DEFAULTS, PluginLanguageTool, Tools};
use gpui_glint::components::{
    BadgeTone, CodeCard, CountBadge, RoundedCard, ToneBadge, settings_card,
};
use std::{cell::RefCell, collections::HashMap, path::Path};

pub(super) struct State {
    editor: Entity<CodeCard>,
    saved: Option<String>,
    notice: Option<String>,
    plugin_tools: Vec<PluginLanguageTool>,
    command_cache: RefCell<HashMap<String, bool>>,
    show_guide: bool,
}

impl State {
    pub(super) fn load(anchor: &Path, cx: &mut Context<AgentWorkspace>) -> (Self, Tools) {
        let result = crate::atomic_file::current(&anchor.with_file_name("language-tools.json"));
        let saved = result.as_ref().ok().cloned().flatten();
        let text = saved.as_deref().unwrap_or(DEFAULTS);
        let parsed = result.and_then(|_| Tools::parse(text));
        let notice = parsed
            .as_ref()
            .err()
            .map(|error| format!("已使用默认配置：{error}"));
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", text.to_owned())
                .viewport()
                .show_header(false)
        });
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        (
            Self {
                editor,
                saved,
                notice,
                plugin_tools: Vec::new(),
                command_cache: RefCell::new(HashMap::new()),
                show_guide: false,
            },
            parsed.unwrap_or_default(),
        )
    }

    pub(super) fn set_plugin_tools(&mut self, plugin_tools: Vec<PluginLanguageTool>) -> Tools {
        self.plugin_tools = plugin_tools;
        let text = self.saved.as_deref().unwrap_or(DEFAULTS);
        Tools::parse_with_plugins(text, &self.plugin_tools)
            .unwrap_or_else(|_| Tools::with_plugins(&self.plugin_tools))
    }

    fn command_installed(&self, cmd: &str) -> bool {
        let trimmed = cmd.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(&cached) = self.command_cache.borrow().get(trimmed) {
            return cached;
        }
        let installed =
            crate::external_agent::installer::detect_command_installed(trimmed).is_some();
        self.command_cache
            .borrow_mut()
            .insert(trimmed.to_owned(), installed);
        installed
    }

    fn clear_command_cache(&self) {
        self.command_cache.borrow_mut().clear();
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).content().trim() != self.saved.as_deref().unwrap_or(DEFAULTS).trim()
    }

    fn format_editor_json(&mut self, cx: &mut Context<AgentWorkspace>) {
        let raw = self.editor.read(cx).content().to_owned();
        match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(value) => match serde_json::to_string_pretty(&value) {
                Ok(pretty) => {
                    self.editor
                        .update(cx, |editor, cx| editor.set_content(pretty, cx));
                    self.notice = Some("已格式化 JSON".into());
                }
                Err(error) => {
                    self.notice = Some(format!("格式化失败：{error}"));
                }
            },
            Err(error) => {
                self.notice = Some(format!("JSON 语法错误，无法格式化：{error}"));
            }
        }
        cx.notify();
    }

    fn apply_preset(&mut self, preset_id: &str, cx: &mut Context<AgentWorkspace>) {
        let raw = self.editor.read(cx).content().to_owned();
        let mut root = if raw.trim().is_empty() {
            serde_json::Map::new()
        } else {
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(serde_json::Value::Object(map)) => map,
                _ => {
                    self.notice = Some("当前 JSON 不是有效对象，请先修正语法后再添加模板。".into());
                    cx.notify();
                    return;
                }
            }
        };

        let entries: &[(&str, &str)] = match preset_id {
            "ts" => &[
                (
                    "ts",
                    r#"{"languageId":"typescript","server":["typescript-language-server","--stdio"],"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
                (
                    "tsx",
                    r#"{"languageId":"typescriptreact","server":["typescript-language-server","--stdio"],"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
                (
                    "js",
                    r#"{"languageId":"javascript","server":["typescript-language-server","--stdio"],"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
                (
                    "jsx",
                    r#"{"languageId":"javascriptreact","server":["typescript-language-server","--stdio"],"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
            ],
            "py" => &[(
                "py",
                r#"{"languageId":"python","server":["pyright-langserver","--stdio"],"formatter":["ruff","format","--stdin-filename","{file}","-"]}"#,
            )],
            "cpp" => &[
                (
                    "c",
                    r#"{"languageId":"c","server":["clangd"],"formatter":["clang-format","--assume-filename={file}"]}"#,
                ),
                (
                    "cpp",
                    r#"{"languageId":"cpp","server":["clangd"],"formatter":["clang-format","--assume-filename={file}"]}"#,
                ),
                (
                    "h",
                    r#"{"languageId":"c","server":["clangd"],"formatter":["clang-format","--assume-filename={file}"]}"#,
                ),
                (
                    "hpp",
                    r#"{"languageId":"cpp","server":["clangd"],"formatter":["clang-format","--assume-filename={file}"]}"#,
                ),
            ],
            "web" => &[
                (
                    "json",
                    r#"{"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
                (
                    "css",
                    r#"{"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
                (
                    "html",
                    r#"{"formatter":["prettier","--stdin-filepath","{file}"]}"#,
                ),
            ],
            _ => return,
        };

        let mut added = Vec::new();
        for (ext, json_str) in entries {
            if !root.contains_key(*ext)
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str)
            {
                root.insert((*ext).to_owned(), val);
                added.push(format!(".{ext}"));
            }
        }

        if added.is_empty() {
            self.notice = Some("模板中的扩展名已存在，未覆盖现有配置。".into());
        } else if let Ok(pretty) = serde_json::to_string_pretty(&serde_json::Value::Object(root)) {
            self.editor
                .update(cx, |editor, cx| editor.set_content(pretty, cx));
            self.notice = Some(format!(
                "已添加模板 {}，确认后点击「保存并应用」。",
                added.join("、")
            ));
        }
        cx.notify();
    }

    fn save(&mut self, anchor: &Path, cx: &App) -> Result<Tools, String> {
        let text = self.editor.read(cx).content();
        let tools = Tools::parse_with_plugins(text, &self.plugin_tools)?;
        let path = anchor.with_file_name("language-tools.json");
        let parent = path.parent().ok_or("数据目录不可用")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let path = parent
            .canonicalize()
            .map_err(|error| error.to_string())?
            .join("language-tools.json");
        crate::atomic_file::replace(&path, self.saved.as_deref(), text)?;
        self.saved = Some(text.to_owned());
        Ok(tools)
    }
}

impl AgentWorkspace {
    pub(super) fn language_tool_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::ColorExt as _;

        let theme = self.theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        let dark = theme.is_dark();
        let mono_family = gpui_glint::code_font::family();
        let config_path = self.path.with_file_name("language-tools.json");
        let display_config_path = gpui_glint::paths::display_path(&config_path);

        let editor_text = self.language_tools.editor.read(cx).content().to_owned();
        let live_parsed =
            Tools::parse_with_plugins(&editor_text, &self.language_tools.plugin_tools);
        let user_keys: std::collections::HashSet<String> =
            serde_json::from_str::<serde_json::Value>(&editor_text)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .map(|map| map.keys().map(|k| k.to_ascii_lowercase()).collect())
                .unwrap_or_default();
        let plugin_exts: std::collections::HashSet<String> = self
            .language_tools
            .plugin_tools
            .iter()
            .flat_map(|pl| pl.extensions.iter().map(|ext| ext.to_ascii_lowercase()))
            .collect();
        let is_dirty = self.language_tools.is_dirty(cx);

        // 1. Unified header row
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
                            .child("语言服务与格式化"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("按文件扩展名配置本地项目的 LSP 跳转定义与外部格式化程序。"),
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
                        Button::new("恢复默认")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("reset-language-tools")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.language_tools
                                    .editor
                                    .update(cx, |editor, cx| editor.set_content(DEFAULTS, cx));
                                this.language_tools.notice =
                                    Some("已恢复默认模板，点击「保存并应用」生效。".into());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("保存并应用")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("save-language-tools")
                            .debug_selector(|| "save-language-tools".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.language_tools.notice =
                                    Some(match this.language_tools.save(&this.path, cx) {
                                        Ok(tools) => {
                                            this.for_each_project_files(
                                                |files, cx| {
                                                    files.update(cx, |files, cx| {
                                                        files.set_language_tools(tools.clone(), cx)
                                                    });
                                                },
                                                cx,
                                            );
                                            "已保存并应用到本地项目".into()
                                        }
                                        Err(error) => format!("保存失败：{error}"),
                                    });
                                cx.notify();
                            })),
                    ),
            );

        // 2. Live parsed rules overview card
        let render_cmd_cell = |cmd_opt: Option<&[String]>, empty_label: &'static str| {
            match cmd_opt {
                None => div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(6.))
                            .h(px(6.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(p.border)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child(empty_label),
                    ),
                Some([]) => div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(6.))
                            .h(px(6.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(p.text_muted).opacity(0.6)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("已禁用"),
                    ),
                Some(args) => {
                    let program = args.first().map(String::as_str).unwrap_or("");
                    let installed = self.language_tools.command_installed(program);
                    let display = args.join(" ");
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(6.))
                                .h(px(6.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(if installed { t.success } else { t.warning })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_family.clone())
                                .text_size(px(11.5))
                                .text_color(rgb(if installed { p.text } else { p.text_muted }))
                                .child(display),
                        )
                }
            }
        };

        let rules_count = live_parsed
            .as_ref()
            .map(|tools| tools.summaries().len())
            .unwrap_or(0);
        let rules_section = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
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
                                    .child("已生效语言规则"),
                            )
                            .when(live_parsed.is_ok(), |row| {
                                row.child(
                                    CountBadge::new(rules_count.to_string())
                                        .theme(theme)
                                        .render(),
                                )
                            }),
                    )
                    .child(
                        Button::new("重新检测环境")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.language_tools.clear_command_cache();
                                cx.notify();
                            })),
                    ),
            )
            .child(match &live_parsed {
                Ok(tools) => {
                    let summaries = tools.summaries();
                    if summaries.is_empty() {
                        settings_card(theme).py_4().child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child("当前没有配置任何语言规则，可点击下方模板快速添加。"),
                        )
                    } else {
                        let mut card = settings_card(theme).child(
                            div()
                                .py_2p5()
                                .flex()
                                .items_center()
                                .gap_4()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_muted))
                                .child(div().w(px(148.)).flex_shrink_0().child("扩展名 / 语言"))
                                .child(div().flex_1().min_w_0().child("LSP 服务 (server)"))
                                .child(div().flex_1().min_w_0().child("格式化 (formatter)")),
                        );
                        for entry in summaries {
                            let from_plugin = plugin_exts.contains(&entry.extension)
                                && !user_keys.contains(&entry.extension);
                            card = card
                                .child(div().border_t_1().border_color(rgb(p.border)))
                                .child(
                                    div()
                                        .py_3()
                                        .flex()
                                        .items_center()
                                        .gap_4()
                                        .child(
                                            div()
                                                .w(px(148.))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(2.))
                                                        .rounded(px(5.))
                                                        .bg(rgb(p.surface_subtle))
                                                        .font_family(mono_family.clone())
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child(format!(".{}", entry.extension)),
                                                )
                                                .when_some(
                                                    entry.language_id.as_ref(),
                                                    |row, lang| {
                                                        row.child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .text_color(rgb(p.text_muted))
                                                                .truncate()
                                                                .child(lang.clone()),
                                                        )
                                                    },
                                                )
                                                .when(from_plugin, |row| {
                                                    row.child(
                                                        ToneBadge::new("插件")
                                                            .tone(BadgeTone::Accent)
                                                            .theme(theme)
                                                            .render(),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div().flex_1().min_w_0().child(render_cmd_cell(
                                                entry.server.as_deref(),
                                                "未配置",
                                            )),
                                        )
                                        .child(
                                            div().flex_1().min_w_0().child(render_cmd_cell(
                                                entry.formatter.as_deref(),
                                                "未配置",
                                            )),
                                        ),
                                );
                        }
                        card
                    }
                }
                Err(error) => settings_card(theme).py_3p5().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(rgb(t.danger))
                        .child(format!("配置解析失败：{error}")),
                ),
            });

        // 3. Quick-add language presets bar
        let preset_btn = |id: &'static str, label: &'static str, selector: &'static str| {
            Button::new(label)
                .icon(Icon::Plus)
                .kind(ButtonKind::Glass)
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .id(SharedString::from(format!("language-tool-preset-{id}")))
                .debug_selector(move || selector.into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.language_tools.apply_preset(id, cx);
                }))
        };
        let presets_bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .pr_1()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text_muted))
                    .child("快速添加模板"),
            )
            .child(preset_btn(
                "ts",
                "TypeScript / JS",
                "language-tool-preset-ts",
            ))
            .child(preset_btn("py", "Python", "language-tool-preset-py"))
            .child(preset_btn("cpp", "C / C++", "language-tool-preset-cpp"))
            .child(preset_btn(
                "web",
                "JSON / CSS / HTML",
                "language-tool-preset-web",
            ));

        // 4. Framed JSON editor inside RoundedCard (clean corner clipping per AGENTS.md)
        let outer_bg = if dark {
            if theme.uses_floating_islands() {
                p.surface
            } else {
                p.canvas
            }
        } else {
            p.surface
        };
        let copy_path = display_config_path.clone();
        let editor_card = RoundedCard::new()
            .theme(theme)
            .radius(12.)
            .outer_bg(outer_bg)
            .border_color(p.border)
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .bg(rgb(p.surface_subtle))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(Icon::Code.render(13.).text_color(rgb(p.text_muted)))
                            .child(
                                div()
                                    .font_family(mono_family.clone())
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("language-tools.json"),
                            )
                            .child(
                                ToneBadge::new(if live_parsed.is_ok() {
                                    "语法有效"
                                } else {
                                    "语法错误"
                                })
                                .tone(if live_parsed.is_ok() {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Danger
                                })
                                .theme(theme)
                                .render(),
                            )
                            .when(is_dirty, |row| {
                                row.child(
                                    ToneBadge::new("未保存")
                                        .tone(BadgeTone::Warning)
                                        .theme(theme)
                                        .render(),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                Button::new("格式化 JSON")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(theme)
                                    .render()
                                    .id("format-language-tools-json")
                                    .debug_selector(|| "format-language-tools-json".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.language_tools.format_editor_json(cx);
                                    })),
                            )
                            .child(
                                Button::new("复制路径")
                                    .icon(Icon::Copy)
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            copy_path.clone(),
                                        ));
                                        this.language_tools.notice =
                                            Some("已复制配置文件路径".into());
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .h(px(320.))
                    .w_full()
                    .child(self.language_tools.editor.clone()),
            );

        // 5. Notice banner
        let notice_banner = self.language_tools.notice.as_ref().map(|notice| {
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

        // 6. Quiet reference footer + collapsible example
        let guide_footer = div()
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
                            .id("language-tools-guide-toggle")
                            .debug_selector(|| "language-tools-guide-toggle".into())
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(p.text)))
                            .child(Icon::disclosure(11., self.language_tools.show_guide))
                            .child("配置说明与示例")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.language_tools.show_guide = !this.language_tools.show_guide;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child("数组首项为程序，省略沿用默认值，[] 禁用；请仅配置可信程序"),
                    ),
            )
            .when(self.language_tools.show_guide, |el| {
                el.child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(rgb(p.surface_subtle).opacity(0.65))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child("• 键名为小写扩展名（不含点），server 用于跳转定义 / 引用，formatter 通过 stdin 读取并向 stdout 输出。")
                        .child("• 参数中可使用 {file} 占位符传递当前相对路径；打开文件时会自动启动对应语言服务。")
                        .child(
                            div()
                                .pt_1()
                                .font_family(mono_family.clone())
                                .text_size(px(11.))
                                .text_color(rgb(p.text))
                                .child(r#"{"js":{"languageId":"javascript","server":["typescript-language-server","--stdio"],"formatter":["prettier","--stdin-filepath","{file}"]}}"#),
                        )
                        .child(
                            div()
                                .pt_1()
                                .font_family(mono_family.clone())
                                .text_size(px(11.))
                                .child(format!("文件位置：{display_config_path}")),
                        ),
                )
            });

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_5()
            .child(header)
            .child(rules_section)
            .child(presets_bar)
            .child(editor_card)
            .when_some(notice_banner, |page, banner| page.child(banner))
            .child(guide_footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use glint_ide::language_tools::format;
    #[cfg(unix)]
    use std::time::Duration;

    #[test]
    fn overrides_merge_with_defaults_and_allow_explicit_disable() {
        let tools = Tools::parse(r#"{"rs":{"server":[]},"go":{"formatter":[]},"js":{"languageId":"javascript","server":["ts-ls","--stdio"]}}"#).unwrap();
        assert!(tools.server(Path::new("lib.rs")).is_none());
        assert_eq!(tools.formatter(Path::new("lib.rs")).unwrap()[0], "rustfmt");
        assert_eq!(
            tools.server(Path::new("main.go")).unwrap().command,
            ["gopls", "serve"]
        );
        assert!(tools.formatter(Path::new("main.go")).unwrap().is_empty());
        assert_eq!(
            tools.server(Path::new("app.JS")).unwrap().language,
            "javascript"
        );
        assert!(tools.formatter(Path::new("input.json")).is_none());
        for invalid in [
            r#"{".js":{}}"#,
            r#"{"js":{"format":[]}}"#,
            r#"{"js":{"server":[" "]}}"#,
            r#"{"js":{"server":["./local"]}}"#,
        ] {
            assert!(Tools::parse(invalid).is_err());
        }
    }

    #[test]
    fn plugin_language_tools_merge_below_user_overrides() {
        let plugins = vec![PluginLanguageTool {
            language: "xidl".into(),
            extensions: vec!["xidl".into()],
            command: vec!["node".into(), "server.js".into()],
            formatter: None,
        }];
        let merged = Tools::parse_with_plugins(DEFAULTS, &plugins).unwrap();
        let xidl = merged.server(Path::new("service.xidl")).unwrap();
        assert_eq!(xidl.language, "xidl");
        assert_eq!(xidl.command, ["node", "server.js"]);

        let disabled = Tools::parse_with_plugins(r#"{"xidl":{"server":[]}}"#, &plugins).unwrap();
        assert!(disabled.server(Path::new("service.xidl")).is_none());
    }

    #[gpui::test]
    fn settings_save_valid_json_only(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let anchor = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(anchor.clone(), cx);
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::LanguageTools;
            host
        });
        window.simulate_resize(size(px(1440.), px(1100.)));
        window.run_until_parked();
        let config = r#"{"py":{"formatter":["black","-"]}}"#;
        for text in [config, "{"] {
            host.update(window, |host, cx| {
                host.language_tools
                    .editor
                    .update(cx, |editor, cx| editor.set_content(text, cx))
            });
            window.run_until_parked();
            let button = window.debug_bounds("save-language-tools").unwrap();
            window.simulate_click(button.center(), gpui::Modifiers::default());
            window.run_until_parked();
            assert_eq!(
                std::fs::read_to_string(directory.path().join("language-tools.json")).unwrap(),
                config
            );
        }
        host.update(window, |_, cx| {
            let (_, restored) = State::load(&anchor, cx);
            assert_eq!(
                restored.formatter(Path::new("app.py")).unwrap(),
                ["black", "-"]
            );
        });
    }

    #[gpui::test]
    fn language_tools_preset_insert_and_format_json_work(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let anchor = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(anchor.clone(), cx);
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::LanguageTools;
            host
        });
        window.simulate_resize(size(px(1440.), px(1100.)));
        window.run_until_parked();

        assert!(window.debug_bounds("save-language-tools").is_some());
        let py_btn = window.debug_bounds("language-tool-preset-py").unwrap();
        window.simulate_click(py_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |host, cx| {
            let content = host.language_tools.editor.read(cx).content();
            let parsed = Tools::parse(content).unwrap();
            assert!(parsed.server(Path::new("main.go")).is_some());
            assert!(parsed.server(Path::new("lib.rs")).is_some());
            assert_eq!(
                parsed.server(Path::new("app.py")).unwrap().command,
                ["pyright-langserver", "--stdio"]
            );
            assert_eq!(parsed.formatter(Path::new("app.py")).unwrap()[0], "ruff");
        });

        host.update(window, |host, cx| {
            host.language_tools
                .editor
                .update(cx, |editor, cx| {
                    editor.set_content(r#"{"py":{"formatter":["black","-"]}}"#, cx)
                });
        });
        window.run_until_parked();
        let fmt_btn = window.debug_bounds("format-language-tools-json").unwrap();
        window.simulate_click(fmt_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |host, cx| {
            let content = host.language_tools.editor.read(cx).content();
            assert!(content.contains('\n'), "expected pretty-printed JSON, got: {content}");
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn formatter_menu_updates_an_open_file_without_saving(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("sample.foo");
        std::fs::write(&path, "hello").unwrap();
        let (files, window) = cx.add_window_view(|_, cx| project_files::ProjectFiles::new(cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        files.update(window, |files, cx| {
            files.set_root(root, cx);
            files.open_at(path.to_string_lossy().into_owned(), None, cx);
        });
        window.run_until_parked();
        files.update(window, |files, cx| {
            let tools = Tools::parse(r#"{"foo":{"formatter":["tr","a-z","A-Z"]}}"#).unwrap();
            files.set_language_tools(tools, cx);
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("project-file-preview").unwrap();
        window.simulate_mouse_down(
            gpui::point(bounds.left() + px(120.), bounds.top() + px(60.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let button = window.debug_bounds("code-card-format").unwrap();
        window.simulate_click(button.center(), Default::default());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if window.debug_bounds("project-file-save").is_some() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn formatter_pipes_source_and_rejects_empty_or_failed_output() {
        let directory = tempfile::tempdir().unwrap();
        let run = |script: &str| {
            format(
                vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    script.into(),
                    "tool".into(),
                    "{file}".into(),
                ],
                directory.path().to_owned(),
                "a b.js".into(),
                "hello".into(),
            )
        };
        assert_eq!(
            run(r#"cat; printf '%s' "$1""#).await.unwrap(),
            "helloa b.js"
        );
        assert!(run("cat >/dev/null").await.is_err());
        assert!(
            run("echo invalid >&2; exit 1")
                .await
                .unwrap_err()
                .contains("invalid")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn configured_stdio_server_receives_language_and_resolves_definition() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("app.foo");
        std::fs::write(&file, "hello").unwrap();
        let script = r#"
import json, sys
stream = sys.stdin.buffer
while True:
    length = int(stream.readline().split(b':')[1])
    assert stream.readline() == b'\r\n'
    message = json.loads(stream.read(length))
    if message['method'] == 'textDocument/didOpen':
        doc = message['params']['textDocument']
        assert doc['languageId'] == 'example' and doc['text'] == 'hello'
    if 'id' in message:
        result = {} if message['method'] == 'initialize' else {'uri':doc['uri'], 'range':{'start':{'line':0}}}
        if message['method'] == 'textDocument/references':
            assert message['params']['context']['includeDeclaration'] is False
            result = [{'uri':doc['uri'], 'range':{'start':{'line':0,'character':0},'end':{'line':0,'character':5}}}]
        body = json.dumps({'jsonrpc':'2.0','id':message['id'],'result':result})
        sys.stdout.write(f'Content-Length: {len(body)}\r\n\r\n{body}')
        sys.stdout.flush()
"#;
        let config =
            serde_json::json!({"foo":{"languageId":"example","server":["python3","-c",script]}});
        let server = Tools::parse(&config.to_string())
            .unwrap()
            .server(&file)
            .unwrap();
        let session =
            crate::go_definition::GoDefinitions::start(server, root.clone(), file.clone()).unwrap();
        let path = file.to_string_lossy().into_owned();
        let job = session.lookup(path.clone(), "hello".into(), 1).unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(8), job.result())
                .await
                .unwrap()
                .unwrap(),
            (path.clone(), 1)
        );
        let job = session.references(path, "hello".into(), 1, root).unwrap();
        let result = tokio::time::timeout(Duration::from_secs(8), job.result())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "app.foo");
        assert_eq!(result.matches[0].match_range, Some(0..5));
    }
}
