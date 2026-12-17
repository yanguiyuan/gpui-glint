use crate::model::{PluginDescriptor, PluginSettingField, SourceConfig, SourceKind};
use crate::runner;
use gpui::{AppContext, Context, Entity, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Dialog, SegmentOption, SegmentedControl, TextEntry,
};
use gpui_glint::theme::ThemePreset;
use std::collections::BTreeMap;
use uuid::Uuid;

pub struct SettingEntry {
    pub field: PluginSettingField,
    pub input: Entity<TextEntry>,
}

pub struct SourceForm {
    pub editing_id: Option<Uuid>,
    pub kind: SourceKind,
    pub name: Entity<TextEntry>,
    pub plugin_dir: Entity<TextEntry>,
    pub descriptor: Option<PluginDescriptor>,
    pub setting_entries: Vec<SettingEntry>,
    pub error: Option<String>,
}

impl SourceForm {
    pub fn from_config(
        config: &SourceConfig,
        editing_id: Option<Uuid>,
        theme: ThemePreset,
        cx: &mut gpui::App,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "例如：项目需求池 / Issue Tracker", &config.name);
            e.set_theme(theme, cx);
            e
        });
        let plugin_dir = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                r"插件目录路径（包含 glint-plugin.json）",
                &config.plugin_dir,
            );
            e.set_theme(theme, cx);
            e
        });
        let mut form = Self {
            editing_id,
            kind: config.kind,
            name,
            plugin_dir,
            descriptor: None,
            setting_entries: Vec::new(),
            error: None,
        };
        if config.kind == SourceKind::Plugin && !config.plugin_dir.trim().is_empty() {
            form.load_plugin_fields(&config.settings, theme, cx);
        }
        form
    }

    pub fn load_plugin_fields(
        &mut self,
        existing: &BTreeMap<String, String>,
        theme: ThemePreset,
        cx: &mut gpui::App,
    ) {
        let dir = self.plugin_dir.read(cx).value().trim().to_owned();
        match runner::inspect_plugin(&dir) {
            Ok(desc) => {
                let mut entries = Vec::new();
                for field in &desc.settings {
                    let current = existing
                        .get(&field.id)
                        .cloned()
                        .unwrap_or_else(|| field.default.clone());
                    let placeholder = field
                        .placeholder
                        .clone()
                        .unwrap_or_else(|| field.title.clone());
                    let lower = field.id.to_ascii_lowercase();
                    let is_secret = lower.contains("token")
                        || lower.contains("secret")
                        || lower.contains("password")
                        || lower.contains("ones_lt")
                        || lower.contains("cookie");
                    let input = cx.new(|cx| {
                        let mut e = TextEntry::new(cx, placeholder, &current);
                        if is_secret {
                            e = e.masked(true);
                        }
                        e.set_theme(theme, cx);
                        e
                    });
                    entries.push(SettingEntry {
                        field: field.clone(),
                        input,
                    });
                }
                if self.name.read(cx).value().trim().is_empty() {
                    let plugin_name = desc.name.clone();
                    self.name.update(cx, |e, cx| e.set_value(plugin_name, cx));
                }
                self.descriptor = Some(desc);
                self.setting_entries = entries;
                self.error = None;
            }
            Err(err) => {
                self.descriptor = None;
                self.setting_entries.clear();
                self.error = Some(err);
            }
        }
    }

    pub fn collect_current_settings(&self, cx: &gpui::App) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for entry in &self.setting_entries {
            let val = entry.input.read(cx).value().trim().to_owned();
            if !val.is_empty() {
                map.insert(entry.field.id.clone(), val);
            }
        }
        map
    }

    pub fn build_config(&self, cx: &gpui::App) -> Result<SourceConfig, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err("请输入数据源名称".into());
        }
        let plugin_dir = self.plugin_dir.read(cx).value().trim().to_owned();
        if self.kind == SourceKind::Plugin {
            if plugin_dir.is_empty() {
                return Err("请填写插件目录路径".into());
            }
            runner::inspect_plugin(&plugin_dir)?;
        }
        Ok(SourceConfig {
            id: self.editing_id.unwrap_or_else(Uuid::new_v4),
            name,
            kind: self.kind,
            plugin_dir,
            settings: self.collect_current_settings(cx),
            enabled: true,
            managed_identity: None,
            managed_plugin: None,
        })
    }

    pub fn render<V: 'static>(
        &self,
        theme: ThemePreset,
        cx: &mut Context<V>,
        on_kind: impl Fn(&mut V, SourceKind, &mut Window, &mut Context<V>) + 'static,
        on_inspect: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        on_save: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        on_delete: Option<Box<dyn Fn(&mut V, &mut Window, &mut Context<V>)>>,
        on_cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> impl IntoElement {
        let tokens = theme.tokens();
        let title = if self.editing_id.is_some() {
            "编辑需求数据源"
        } else {
            "添加需求数据源"
        };
        let selected_idx = match self.kind {
            SourceKind::Plugin => 0,
            SourceKind::Local => 1,
        };
        let weak_kind = cx.entity().downgrade();
        let on_kind = std::rc::Rc::new(on_kind);

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text_muted))
                            .child("数据源类型"),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("插件数据源"),
                            SegmentOption::new("本地 SQLite"),
                        ])
                        .id("req-source-kind")
                        .compact()
                        .selected(selected_idx)
                        .theme(theme)
                        .on_change(move |idx, window, cx| {
                            let kind = if idx == 1 {
                                SourceKind::Local
                            } else {
                                SourceKind::Plugin
                            };
                            let cb = on_kind.clone();
                            let _ = weak_kind.update(cx, |this, cx| cb(this, kind, window, cx));
                        }),
                    ),
            )
            .child(field_row("数据源名称", self.name.clone(), tokens.text_muted));

        if self.kind == SourceKind::Plugin {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text_muted))
                            .child("插件目录（含 glint-plugin.json）"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(self.plugin_dir.clone()))
                            .child(
                                Button::new("加载配置项")
                                    .kind(ButtonKind::Glass)
                                    .size(ButtonSize::Small)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_inspect(this, window, cx);
                                    })),
                            ),
                    ),
            );

            if let Some(desc) = &self.descriptor {
                body = body.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(rgb(tokens.surface_muted))
                        .text_size(px(12.))
                        .text_color(rgb(tokens.text))
                        .child(format!(
                            "已识别插件：{} v{} ({})",
                            desc.name, desc.version, desc.id
                        )),
                );
            }

            if !self.setting_entries.is_empty() {
                let mut settings_box = div().flex().flex_col().gap_2p5();
                for entry in &self.setting_entries {
                    let mut col = div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(tokens.text_muted))
                                .child(entry.field.title.clone()),
                        )
                        .child(entry.input.clone());
                    if let Some(desc) = &entry.field.description {
                        col = col.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(tokens.text_muted))
                                .child(desc.clone()),
                        );
                    }
                    settings_box = settings_box.child(col);
                }
                body = body.child(settings_box);
            }
        }

        if let Some(err) = &self.error {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(tokens.danger))
                    .child(err.clone()),
            );
        }

        let on_cancel = std::rc::Rc::new(on_cancel);
        let on_cancel_btn = on_cancel.clone();
        let on_cancel_close = on_cancel.clone();
        let weak_close = cx.entity().downgrade();

        let mut footer = div().flex().items_center().justify_between().w_full();
        if let Some(on_delete) = on_delete {
            footer = footer.child(
                Button::new("删除数据源")
                    .kind(ButtonKind::Danger)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_delete(this, window, cx);
                    })),
            );
        } else {
            footer = footer.child(div());
        }
        footer = footer.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_cancel_btn(this, window, cx);
                        })),
                )
                .child(
                    Button::new("保存")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_save(this, window, cx);
                        })),
                ),
        );

        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child(title),
            )
            .child(body)
            .child(footer);

        Dialog::new("req-source-dialog", content)
            .width(560.)
            .theme(theme)
            .on_close(move |_, window, cx| {
                let cb = on_cancel_close.clone();
                let _ = weak_close.update(cx, |this, cx| cb(this, window, cx));
            })
            .render()
    }
}

fn field_row(label: &str, input: Entity<TextEntry>, muted_color: u32) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(muted_color))
                .child(label.to_owned()),
        )
        .child(input)
}
