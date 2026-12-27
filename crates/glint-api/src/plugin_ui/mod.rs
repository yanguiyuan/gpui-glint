use super::*;
use gpui_glint::components::{
    TagBadge, TagBadgeKind, plugin_card_details, plugin_details_back, plugin_group,
    plugin_meta_item, plugin_row, plugin_section_title, plugin_setting_card, plugin_summary,
};

pub(super) struct State {
    pub(super) catalog: Vec<gpui_glint::plugins::Plugin>,
    pub(super) environment_settings: EnvironmentSettingsCache,
    /// Header action overrides keyed by `identity::action`, plus their cached detail-page editors.
    pub(super) action_settings: plugins::HeaderActionSettings,
    pub(super) sessions: std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>>,
    pub(super) setting_entries: PluginSettingCache,
    pub(super) disabled: HashSet<String>,
    pub(super) approved_agent: HashSet<String>,
    pub(super) errors: Vec<String>,
    pub(super) manager_tab: usize,
    pub(super) selected_detail: Option<String>,
    pub(super) host_detail: bool,
}

pub(super) struct PreloadedPlugins {
    catalog: Vec<gpui_glint::plugins::Plugin>,
    action_settings: plugins::HeaderActionSettings,
    sessions: std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>>,
    disabled: HashSet<String>,
    approved_agent: HashSet<String>,
    errors: Vec<String>,
}

impl PreloadedPlugins {
    pub(super) fn load(storage: &storage::Store) -> Result<Self, String> {
        let (catalog, errors) = plugins::catalog();
        let action_settings = storage.plugin_settings()?;
        let sessions = storage.plugin_sessions()?;
        let disabled = storage.disabled_plugins()?;
        let approved_agent = storage.approved_agent_plugins()?;
        Ok(Self {
            catalog,
            action_settings,
            sessions,
            disabled,
            approved_agent,
            errors,
        })
    }
}

impl State {
    pub(super) fn from_preloaded(preloaded: PreloadedPlugins) -> Self {
        Self {
            catalog: preloaded.catalog,
            environment_settings: Default::default(),
            action_settings: preloaded.action_settings,
            sessions: preloaded.sessions,
            setting_entries: Default::default(),
            disabled: preloaded.disabled,
            approved_agent: preloaded.approved_agent,
            errors: preloaded.errors,
            manager_tab: 0,
            selected_detail: None,
            host_detail: false,
        }
    }

    pub(super) fn load(storage: &storage::Store) -> Self {
        Self::from_preloaded(
            PreloadedPlugins::load(storage).expect("无法读取插件配置与授权状态"),
        )
    }
}

pub(super) type EnvironmentSettingsCache =
    std::cell::RefCell<HashMap<(String, String, String), EnvironmentSettings>>;

pub(super) struct PluginSettingEntry {
    entry: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
}

/// Detail-page editors for installation-level plugin settings, keyed by setting key.
pub(super) type PluginSettingCache = std::cell::RefCell<HashMap<String, PluginSettingEntry>>;

/// Which validator and result wording one installation-level setting uses.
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

    fn validate(self, text: &str) -> Result<(), String> {
        match self {
            Self::CopyTemplate => plugins::validate_header_copy_template(text),
            Self::UrlTemplate => plugins::validate_header_url_template(text),
            Self::Headers => plugins::validate_header_names_setting(text),
        }
    }
}

/// One labelled setting below an action card: editor, hint, and why it is unusable.
struct SettingField<'a> {
    /// Selector suffix, so the two fields of one action stay distinguishable in tests.
    field: &'a str,
    label: &'static str,
    entry: Entity<TextEntry>,
    customized: bool,
    error: Option<String>,
    /// Placeholder chips or a hint line, already built by the caller.
    extra: Option<gpui::AnyElement>,
    theme: ThemePreset,
}

impl SettingField<'_> {
    fn render(self, action_id: &str) -> gpui::Div {
        let p = self.theme.palette();
        let status = if self.error.is_some() {
            div()
                .text_size(px(11.))
                .text_color(rgb(self.theme.color(0xd9342b)))
                .child("配置无效")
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
        };
        let input_selector = format!("header-{}-{action_id}", self.field);
        let status_selector = format!("header-{}-status-{action_id}", self.field);
        let border = if self.error.is_some() {
            self.theme.color(0xd9342b)
        } else {
            p.border
        };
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
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(self.label),
                    )
                    .child(
                        div()
                            .debug_selector(move || status_selector.clone())
                            .child(status),
                    ),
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
                    .hover(|style| style.border_color(rgb(p.accent)))
                    .debug_selector(move || input_selector.clone())
                    .child(self.entry),
            )
            .when_some(self.extra, |field, extra| field.child(extra))
            .when_some(self.error, |field, error| {
                field.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(self.theme.color(0xd9342b)))
                        .child(error),
                )
            })
    }
}

pub(super) struct EnvironmentSettings {
    panel: Entity<gpui_glint::components::CollapsePanel>,
    fields: Vec<(String, Entity<TextEntry>)>,
    saved: std::collections::BTreeMap<String, String>,
    _subscriptions: Vec<Subscription>,
}

pub(super) fn environment_settings_panel<V: 'static>(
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

fn metadata_badge(label: impl Into<gpui::SharedString>, theme: ThemePreset) -> gpui::Div {
    TagBadge::new(label)
        .kind(TagBadgeKind::Metadata)
        .theme(theme)
        .render()
}

fn origin_label(plugin: &gpui_glint::plugins::Plugin) -> &'static str {
    if plugin.origin.is_some() {
        "远程"
    } else if plugins::is_bundled(plugin) {
        "内置"
    } else {
        "本地"
    }
}

fn action_badge(label: &'static str, enabled: bool, theme: ThemePreset) -> gpui::Div {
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
struct ActionDrag {
    owner: gpui::EntityId,
    request: usize,
    id: String,
    action_id: String,
    title: String,
    theme: ThemePreset,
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


mod manager;
mod request_config;
#[cfg(test)]
mod tests;
