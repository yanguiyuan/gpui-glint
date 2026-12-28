use super::*;
use gpui_glint::components::{
    TagBadge, TagBadgeKind, plugin_section_title, plugin_setting_card,
};

pub(super) struct State {
    pub(super) environment_settings: EnvironmentSettingsCache,
    pub(super) setting_entries: PluginSettingCache,
}

impl Default for State {
    fn default() -> Self {
        Self {
            environment_settings: Default::default(),
            setting_entries: Default::default(),
        }
    }
}

pub(super) type EnvironmentSettingsCache =
    std::cell::RefCell<HashMap<(String, String, String), EnvironmentSettings>>;

pub(super) struct PluginSettingEntry {
    pub(super) entry: Entity<TextEntry>,
    pub(super) _subscriptions: Vec<Subscription>,
}

pub(super) type PluginSettingCache = std::cell::RefCell<HashMap<String, PluginSettingEntry>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HeaderSettingKind {
    CopyTemplate,
    UrlTemplate,
    Headers,
}

impl HeaderSettingKind {
    fn label(self) -> &'static str {
        match self {
            Self::CopyTemplate => "复制模板",
            Self::UrlTemplate => "打开 URL 模板",
            Self::Headers => "匹配响应头",
        }
    }

    pub(super) fn validate(self, text: &str) -> Result<(), String> {
        match self {
            Self::CopyTemplate => plugins::validate_header_copy_template(text),
            Self::UrlTemplate => plugins::validate_header_url_template(text),
            Self::Headers if text.is_empty() => Ok(()),
            Self::Headers => plugins::HeaderNames::parse_setting(text).map(|_| ()),
        }
    }
}

pub(super) struct SettingField<'a> {
    pub(super) field: &'static str,
    pub(super) label: &'a str,
    pub(super) entry: Entity<TextEntry>,
    pub(super) customized: bool,
    pub(super) error: Option<String>,
    pub(super) extra: Option<gpui::AnyElement>,
    pub(super) theme: ThemePreset,
}

impl SettingField<'_> {
    pub(super) fn render(self, action_id: &str) -> gpui::Div {
        let p = self.theme.palette();
        let status_action = action_id.to_owned();
        let status_field = self.field;
        let status = if let Some(error) = &self.error {
            div()
                .text_size(px(11.))
                .text_color(rgb(self.theme.color(0xd03b3b)))
                .child(error.clone())
        } else if self.customized {
            div()
                .text_size(px(11.))
                .text_color(rgb(self.theme.color(0x258545)))
                .child("已自动保存")
        } else {
            div()
                .text_size(px(11.))
                .text_color(rgb(p.text_muted))
                .child("使用默认值")
        }
        .debug_selector(move || format!("header-{status_field}-status-{status_action}"));
        let border = if self.error.is_some() {
            self.theme.color(0xd03b3b)
        } else {
            p.border
        };
        let debug_field = self.field;
        let debug_action = action_id.to_owned();
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .child(self.label.to_owned()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(debug_field),
                            ),
                    )
                    .child(status),
            )
            .child(
                div()
                    .h(px(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(border))
                    .bg(rgb(p.surface))
                    .debug_selector(move || {
                        format!("header-{debug_field}-{debug_action}")
                    })
                    .child(self.entry),
            )
            .when_some(self.extra, |field, extra| field.child(extra))
    }
}

pub(super) struct EnvironmentSettings {
    pub(super) panel: Entity<gpui_glint::components::CollapsePanel>,
    pub(super) fields: Vec<(String, Entity<TextEntry>)>,
    pub(super) saved: std::collections::BTreeMap<String, String>,
    pub(super) _subscriptions: Vec<Subscription>,
}

pub(crate) fn environment_settings_panel<V: 'static>(
    fields: Vec<(String, Entity<TextEntry>)>,
    theme: ThemePreset,
    cx: &mut Context<V>,
) -> Entity<gpui_glint::components::CollapsePanel> {
    cx.new(|_| {
        gpui_glint::components::CollapsePanel::new("更多设置")
            .compact()
            .guard_line(true)
            .theme(theme)
            .content(move |_, _| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .child("填写优先读取的环境变量名；留空或名称不存在时回退到默认变量。"),
                    )
                    .children(fields.iter().map(|(name, entry)| {
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_size(px(11.)).child(format!("{name} · 优先读取")))
                            .child(entry.clone())
                    }))
                    .into_any_element()
            })
    })
}

pub(super) fn metadata_badge(label: impl Into<gpui::SharedString>, theme: ThemePreset) -> gpui::Div {
    TagBadge::new(label)
        .kind(TagBadgeKind::Metadata)
        .theme(theme)
        .render()
}

pub(super) fn action_badge(label: &'static str, enabled: bool, theme: ThemePreset) -> gpui::Div {
    if enabled {
        TagBadge::new(label)
            .kind(TagBadgeKind::RealData)
            .compact()
            .theme(theme)
            .render()
    } else {
        metadata_badge(label, theme)
    }
}

#[derive(Clone)]
pub(super) struct ActionDrag {
    pub(super) owner: gpui::EntityId,
    pub(super) request: usize,
    pub(super) id: String,
    pub(super) action_id: String,
    pub(super) title: String,
    pub(super) theme: ThemePreset,
}
impl gpui::Render for ActionDrag {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(self.theme.palette().panel))
            .shadow_md()
            .child(self.title.clone())
    }
}

mod detail_extensions;
mod request_config;
#[cfg(test)]
mod tests;

pub(crate) use detail_extensions::build_api_plugin_extensions;
