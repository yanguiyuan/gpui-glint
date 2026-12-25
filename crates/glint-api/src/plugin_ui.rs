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

impl Workbench {
    /// Generic installation-level setting editor (used by presigned upload & `plugin.setting`).
    fn custom_setting_entry(
        &self,
        key: &str,
        default: &str,
        placeholder: &str,
        label: String,
        validate: impl Fn(&str) -> Result<(), String> + 'static,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        let mut cache = self.plugins.setting_entries.borrow_mut();
        if let Some(cached) = cache.get(key) {
            return cached.entry.clone();
        }
        let current = self
            .plugins
            .action_settings
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_owned());
        let entry = Self::entry(&current, placeholder, cx);
        let key = key.to_owned();
        let watched = key.clone();
        let fallback = default.to_owned();
        let subscriptions = vec![cx.observe(&entry, move |this, entry, cx| {
            let typed = entry.read(cx).value().trim().to_owned();
            let value = if typed.is_empty() || typed == fallback {
                String::new()
            } else {
                typed
            };
            let previous = this
                .plugins
                .action_settings
                .get(&watched)
                .cloned()
                .unwrap_or_default();
            if previous == value {
                return;
            }
            if value.is_empty() {
                this.plugins.action_settings.remove(&watched);
            } else {
                this.plugins
                    .action_settings
                    .insert(watched.clone(), value.clone());
            }
            match this.workspace.storage.set_plugin_setting(&watched, &value) {
                Err(error) => this.notice = error,
                Ok(()) => {
                    if let Err(error) = validate(&value) {
                        this.notice = format!("{label}不可用：{error}");
                    }
                }
            }
            cx.notify();
        })];
        let entry_clone = entry.clone();
        cache.insert(
            key,
            PluginSettingEntry {
                entry,
                _subscriptions: subscriptions,
            },
        );
        entry_clone
    }

    /// One editor per installation-level setting. The entity outlives re-renders, so typing keeps
    /// focus and every keystroke is persisted after validation.
    fn header_setting_entry(
        &self,
        key: &str,
        default: &str,
        kind: HeaderSettingKind,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        let mut cache = self.plugins.setting_entries.borrow_mut();
        if let Some(cached) = cache.get(key) {
            return cached.entry.clone();
        }
        let current = self
            .plugins
            .action_settings
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_owned());
        let entry = Self::entry(&current, default, cx);
        let key = key.to_owned();
        // The observer owns its own copy so the cache key stays usable below.
        let watched = key.clone();
        let fallback = default.to_owned();
        let subscriptions = vec![cx.observe(&entry, move |this, entry, cx| {
            let typed = entry.read(cx).value().trim().to_owned();
            // Storing the default as an empty value keeps the plugin's own setting authoritative.
            let value = if typed.is_empty() || typed == fallback {
                String::new()
            } else if kind == HeaderSettingKind::Headers {
                // Store the canonical lowercase list; unusable text is kept so the card can say why.
                match plugins::HeaderNames::parse_setting(&typed) {
                    Ok(names) => names.setting_text(),
                    Err(_) => typed,
                }
            } else {
                typed
            };
            let previous = this
                .plugins
                .action_settings
                .get(&watched)
                .cloned()
                .unwrap_or_default();
            if previous == value {
                return;
            }
            if value.is_empty() {
                this.plugins.action_settings.remove(&watched);
            } else {
                this.plugins
                    .action_settings
                    .insert(watched.clone(), value.clone());
            }
            match this.workspace.storage.set_plugin_setting(&watched, &value) {
                Err(error) => this.notice = error,
                // An unusable setting hides the menu row, so report why while it is typed.
                Ok(()) => {
                    if let Err(error) = kind.validate(&value) {
                        this.notice = format!("{}不可用：{error}", kind.label());
                    }
                }
            }
            cx.notify();
        })];
        let entry_clone = entry.clone();
        cache.insert(
            key,
            PluginSettingEntry {
                entry: entry_clone,
                _subscriptions: subscriptions,
            },
        );
        entry
    }

    /// Whether a field overrides the plugin default, and why the typed value is unusable.
    fn setting_state(
        entry: &Entity<TextEntry>,
        default: &str,
        kind: HeaderSettingKind,
        cx: &Context<Self>,
    ) -> (bool, Option<String>) {
        let typed = entry.read(cx).value().trim().to_owned();
        let customized = !typed.is_empty() && typed != default;
        let error = if customized {
            kind.validate(&typed).err()
        } else {
            None
        };
        (customized, error)
    }

    fn action_environment_settings(
        &self,
        plugin: &gpui_glint::plugins::Plugin,
        binding: &model::BeforeAction,
        first_action: bool,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::CollapsePanel> {
        let request_id = self.workspace.entries[self.active].request.id.clone();
        let key = (
            request_id.clone(),
            plugin.identity(),
            binding.action_id.clone(),
        );
        let mut cache = self.plugins.environment_settings.borrow_mut();
        // Remove panels for deleted requests while keeping independent state per request/action.
        cache.retain(|(request, _, _), _| self.workspace.entries.contains_key(request));
        let settings = cache.entry(key).or_insert_with(|| {
            let mut subscriptions = Vec::new();
            let fields: Vec<_> = plugin
                .manifest
                .capabilities
                .iter()
                .filter_map(|capability| capability.strip_prefix("environment.read."))
                .map(|name| {
                    let entry = Self::entry(
                        binding
                            .environment_bindings
                            .get(name)
                            .map(String::as_str)
                            .unwrap_or(""),
                        name,
                        cx,
                    );
                    let request_id = request_id.clone();
                    let id = plugin.identity();
                    let approval = gpui_glint::plugins::Approval::for_plugin(plugin);
                    let action_id = binding.action_id.clone();
                    let name_owned = name.to_owned();
                    subscriptions.push(cx.observe(&entry, move |this, entry, cx| {
                        let value = entry.read(cx).value().trim().to_owned();
                        let Some(record) = this.workspace.record_by_id_mut(&request_id) else {
                            return;
                        };
                        let request = &mut record.request;
                        let position = request.draft.plugins.iter().position(|a| {
                            a.id == id
                                && (a.action_id == action_id
                                    || (first_action && a.action_id.is_empty()))
                        });
                        let action = if let Some(position) = position {
                            &mut request.draft.plugins[position]
                        } else {
                            if value.is_empty() {
                                return;
                            }
                            request.draft.plugins.push(model::BeforeAction {
                                approval: approval.clone(),
                                action_id: action_id.clone(),
                                enabled: false,
                                ..Default::default()
                            });
                            request.draft.plugins.last_mut().unwrap()
                        };
                        if action
                            .environment_bindings
                            .get(&name_owned)
                            .map(String::as_str)
                            .unwrap_or("")
                            == value
                        {
                            return;
                        }
                        if value.is_empty() {
                            action.environment_bindings.remove(&name_owned);
                        } else {
                            action
                                .environment_bindings
                                .insert(name_owned.clone(), value);
                        }
                        this.workspace.storage_dirty = true;
                        cx.notify();
                    }));
                    (name.to_owned(), entry)
                })
                .collect();
            let content_fields = fields.clone();
            EnvironmentSettings {
                panel: environment_settings_panel(content_fields, self.theme, cx),
                fields,
                saved: binding.environment_bindings.clone(),
                _subscriptions: subscriptions,
            }
        });
        // Restore versions/drafts into existing editors without rebuilding focus or collapse state.
        let changed = settings.saved != binding.environment_bindings;
        for (name, entry) in &settings.fields {
            entry.update(cx, |entry, cx| {
                entry.set_theme(self.theme, cx);
                let value = binding
                    .environment_bindings
                    .get(name)
                    .map(String::as_str)
                    .unwrap_or("");
                if changed && entry.value().trim() != value {
                    entry.set_value(value, cx);
                }
            });
        }
        settings.saved = binding.environment_bindings.clone();
        settings
            .panel
            .update(cx, |panel, cx| panel.set_theme(self.theme, cx));
        settings.panel.clone()
    }

    pub(super) fn plugin_enabled(&self, plugin: &gpui_glint::plugins::Plugin) -> bool {
        !self.plugins.disabled.contains(&plugin.family_identity())
    }
    pub(super) fn enabled_plugin_catalog(&self) -> Vec<gpui_glint::plugins::Plugin> {
        self.plugins
            .catalog
            .iter()
            .filter(|p| self.plugin_enabled(p))
            .cloned()
            .collect()
    }
    pub(super) fn plugin_identity_disabled(&self, identity: &str) -> bool {
        self.plugins.disabled.contains(identity)
            || identity
                .rsplit_once("::")
                .is_some_and(|(family, _)| self.plugins.disabled.contains(family))
    }
    /// Keep bindings in drafts so re-enabling restores them; skip disabled providers at execution.
    pub(super) fn enabled_before_actions(
        &self,
        actions: &[model::BeforeAction],
    ) -> Vec<model::BeforeAction> {
        actions
            .iter()
            .filter(|binding| !self.plugin_identity_disabled(&binding.id))
            .cloned()
            .collect()
    }
    pub(super) fn set_plugin_enabled(
        &mut self,
        identity: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plugin = self
            .plugins
            .catalog
            .iter()
            .find(|p| p.identity() == identity)
            .ok_or("插件不存在，请刷新列表")?;
        let family = plugin.family_identity();
        let name = plugin.manifest.name.clone();
        self.workspace
            .storage
            .set_plugin_enabled(&family, enabled)?;
        if enabled {
            self.plugins.disabled.remove(&family);
        } else {
            self.plugins.disabled.insert(family);
        }
        self.ws_refresh_decoder_select(cx);
        self.ws_invalidate_titles();
        self.ws_select_sync(cx);
        self.notice = format!("{name}已{}", if enabled { "启用" } else { "禁用" });
        cx.notify();
        Ok(())
    }

    fn before_action_bindings(&self) -> Vec<model::BeforeAction> {
        let mut actions = self
            .workspace
            .request(self.active)
            .map(|r| r.draft.plugins.clone())
            .unwrap_or_default();
        for plugin in self
            .plugins
            .catalog
            .iter()
            .filter(|p| self.plugin_enabled(p))
        {
            let family = plugin.family_identity();
            let chosen = actions.iter().find(|a| {
                self.plugins
                    .catalog
                    .iter()
                    .any(|p| p.identity() == a.id && p.family_identity() == family)
            });
            if chosen.is_some_and(|a| a.id != plugin.identity()) {
                continue;
            }
            if chosen.is_none()
                && self.plugins.catalog.iter().any(|p| {
                    p.family_identity() == family
                        && semver::Version::parse(&p.manifest.version).ok()
                            > semver::Version::parse(&plugin.manifest.version).ok()
                })
            {
                continue;
            }
            let ids: Vec<_> = if plugin.manifest.contributions.is_empty() {
                vec![String::new()]
            } else {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .filter(|c| c.kind == plugins::HOOK)
                    .map(|c| c.id.clone())
                    .collect()
            };
            for (index, action_id) in ids.into_iter().enumerate() {
                if let Some(binding) = actions.iter_mut().find(|a| {
                    a.id == plugin.identity()
                        && (a.action_id == action_id || (index == 0 && a.action_id.is_empty()))
                }) {
                    binding.action_id = action_id;
                } else {
                    actions.push(model::BeforeAction {
                        environment_bindings: Default::default(),
                        approval: gpui_glint::plugins::Approval::for_plugin(plugin),
                        action_id,
                        enabled: false,
                    });
                }
            }
        }
        actions
    }
    fn reorder_before_action(
        &mut self,
        drag: &ActionDrag,
        target: &(String, String),
        after: bool,
        cx: &mut Context<Self>,
    ) {
        if drag.request != self.active
            || drag.owner != cx.entity_id()
            || (&drag.id, &drag.action_id) == (&target.0, &target.1)
        {
            return;
        }
        let mut actions = self.before_action_bindings();
        let Some(from) = actions
            .iter()
            .position(|a| a.id == drag.id && a.action_id == drag.action_id)
        else {
            return;
        };
        if !actions
            .iter()
            .any(|a| a.id == target.0 && a.action_id == target.1)
        {
            return;
        }
        let action = actions.remove(from);
        let to = actions
            .iter()
            .position(|a| a.id == target.0 && a.action_id == target.1)
            .unwrap();
        actions.insert(to + usize::from(after), action);
        let Some(request) = self.workspace.request_mut(self.active) else {
            return;
        };
        request.draft.plugins = actions;
        self.workspace.storage_dirty = true;
        self.persist(cx);
        cx.notify();
    }
    pub(super) fn plugin_configuration(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let selected = self
            .workspace
            .request(self.active)
            .map(|r| r.draft.plugins.as_slice())
            .unwrap_or(&[]);
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(px(12.)).child("规则触发器"))
            .child(div().text_size(px(11.)).text_color(rgb(p.text_muted)).child("条件与动作独立配置，按行顺序执行。变量缺失、为空或过期时触发；动作失败停止发送。目标支持普通 HTTP 请求。"))
            .child(self.triggers_table.clone())
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("发送前动作"),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("按启用顺序执行；全局禁用的插件不执行，动作失败或超时会停止发送。"),
            );
        let mut cards = Vec::new();
        for plugin in self
            .plugins
            .catalog
            .iter()
            .filter(|p| self.plugin_enabled(p))
        {
            let id = plugin.identity();
            let family = plugin.family_identity();
            // A request selects one installed version per provider, without showing version controls here.
            let chosen = selected.iter().find(|a| {
                self.plugins
                    .catalog
                    .iter()
                    .any(|p| p.identity() == a.id && p.family_identity() == family)
            });
            if chosen.is_some_and(|a| a.id != id) {
                continue;
            }
            if chosen.is_none()
                && self.plugins.catalog.iter().any(|p| {
                    p.family_identity() == family
                        && semver::Version::parse(&p.manifest.version).ok()
                            > semver::Version::parse(&plugin.manifest.version).ok()
                })
            {
                continue;
            }
            let actions: Vec<_> = if plugin.manifest.contributions.is_empty() {
                vec![(String::new(), plugin.manifest.name.clone())]
            } else {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .filter(|c| c.kind == plugins::HOOK)
                    .map(|c| (c.id.clone(), c.title.clone()))
                    .collect()
            };
            for (action_index, (action_id, title)) in actions.into_iter().enumerate() {
                let binding = selected.iter().find(|a| {
                    a.id == id
                        && (a.action_id == action_id
                            || (action_index == 0 && a.action_id.is_empty()))
                });
                let changed = binding.is_some_and(|a| !a.matches(plugin));
                let enabled = binding.is_some_and(|a| a.enabled) && !changed;
                let approval = gpui_glint::plugins::Approval::for_plugin(plugin);
                let id = id.clone();
                let action_id = action_id.clone();
                let drag = ActionDrag {
                    owner: cx.entity_id(),
                    request: self.active,
                    id: id.clone(),
                    action_id: action_id.clone(),
                    title: title.clone(),
                    theme: self.theme,
                };
                let target = (id.clone(), action_id.clone());
                let drop_owner = cx.entity().downgrade();
                let scope = cx.entity_id();
                let request_index = self.active;
                let bounds =
                    std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
                let drop_bounds = bounds.clone();
                let owner = cx.entity().downgrade();
                let environment_names = plugin
                    .manifest
                    .capabilities
                    .iter()
                    .filter_map(|c| c.strip_prefix("environment.read."))
                    .collect::<Vec<_>>()
                    .join("、");
                let environment_settings = if environment_names.is_empty() {
                    None
                } else {
                    let mut settings_binding =
                        binding.cloned().unwrap_or_else(|| model::BeforeAction {
                            approval: approval.clone(),
                            enabled: false,
                            ..Default::default()
                        });
                    settings_binding.action_id = action_id.clone();
                    Some(self.action_environment_settings(
                        plugin,
                        &settings_binding,
                        action_index == 0,
                        cx,
                    ))
                };
                let selector = if action_index == 0 {
                    format!("plugin-toggle-{}", plugin.identity())
                } else {
                    format!("action-toggle-{}-{action_id}", plugin.identity())
                };
                let sort_action_id = action_id.clone();
                let card_id = format!("before-action-{}-{action_id}", plugin.identity());
                let switch = Switch::new("")
                    .theme(self.theme)
                    .checked(enabled)
                    .on_change(move |checked, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            let bindings = this.before_action_bindings();
                            if let Some(request) = this.workspace.request_mut(this.active) {
                                request.draft.plugins = bindings;
                                if let Some(binding) = request.draft.plugins.iter_mut().find(|a| {
                                    a.id == id
                                        && (a.action_id == action_id
                                            || (action_index == 0 && a.action_id.is_empty()))
                                }) {
                                    binding.enabled = checked;
                                    binding.action_id = action_id.clone();
                                    if checked {
                                        binding.approval = approval.clone();
                                    }
                                } else if checked {
                                    request.draft.plugins.push(model::BeforeAction {
                                        environment_bindings: Default::default(),
                                        approval: approval.clone(),
                                        action_id: action_id.clone(),
                                        enabled: true,
                                    });
                                }
                                this.workspace.storage_dirty = true;
                                cx.notify();
                            }
                        });
                    })
                    .render()
                    .debug_selector(|| selector);
                let handle = div()
                    .id(gpui::SharedString::from(format!(
                        "action-grip-{}-{}",
                        plugin.identity(),
                        drag.action_id
                    )))
                    .debug_selector(|| {
                        format!("action-grip-{}-{}", plugin.identity(), drag.action_id)
                    })
                    .cursor(gpui::CursorStyle::OpenHand)
                    .text_color(rgb(p.text_muted))
                    .p_1()
                    .child(Icon::Grip.render(16.))
                    .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()));
                let mut card = div()
                    .id(gpui::SharedString::from(card_id.clone()))
                    .relative()
                    .debug_selector(|| card_id.clone())
                    .drag_over::<ActionDrag>(move |style, drag, _, _| {
                        if drag.owner == scope && drag.request == request_index {
                            style.bg(rgb(p.accent_tint))
                        } else {
                            style
                        }
                    })
                    .child(
                        gpui::canvas(
                            move |rect, _, _| {
                                bounds.set(rect);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .on_drop(move |drag: &ActionDrag, window, cx| {
                        if drag.owner == scope && drag.request == request_index {
                            let after = window.mouse_position().y > drop_bounds.get().center().y;
                            let _ = drop_owner.update(cx, |this, cx| {
                                this.reorder_before_action(drag, &target, after, cx)
                            });
                        }
                    })
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(handle)
                            .child(div().flex_1().min_w_0().child(title))
                            .child(action_badge(
                                if changed {
                                    "需重新启用"
                                } else if enabled {
                                    "已启用"
                                } else {
                                    "未启用"
                                },
                                enabled,
                                self.theme,
                            ))
                            .child(switch),
                    );
                if !environment_names.is_empty() {
                    card = card.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("所需环境变量：{environment_names}")),
                    );
                }
                if let Some(settings) = environment_settings {
                    card = card.child(settings);
                }
                let order = selected
                    .iter()
                    .position(|a| {
                        a.id == plugin.identity()
                            && (a.action_id == sort_action_id
                                || (action_index == 0 && a.action_id.is_empty()))
                    })
                    .unwrap_or(usize::MAX);
                cards.push((order, card));
            }
        }
        cards.sort_by_key(|(order, _)| *order);
        panel = panel.children(cards.into_iter().map(|(_, card)| card));
        for binding in selected
            .iter()
            .filter(|a| !self.plugins.catalog.iter().any(|p| p.identity() == a.id))
        {
            let id = binding.id.clone();
            let action_id = binding.action_id.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child("动作不可用"))
                    .child(metadata_badge("不可用", self.theme))
                    .child(
                        Button::new("移除")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(r) = this.workspace.request_mut(this.active) {
                                    r.draft
                                        .plugins
                                        .retain(|a| a.id != id || a.action_id != action_id);
                                    this.workspace.storage_dirty = true;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn environment_settings_start_collapsed_and_persist_with_the_request(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.config = 5;
            host.plugins.catalog.truncate(1);
            host
        });
        let (panel, field) = host.read_with(window, |host, cx| {
            let settings = host.plugins.environment_settings.borrow();
            let settings = settings.values().next().unwrap();
            assert!(!settings.panel.read(cx).is_expanded());
            (
                settings.panel.clone(),
                settings
                    .fields
                    .iter()
                    .find(|(name, _)| name == "wps_app_id")
                    .unwrap()
                    .1
                    .clone(),
            )
        });
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        field.update(window, |field, cx| field.set_value("wps_app_id1", cx));
        window.run_until_parked();
        host.read_with(window, |host, _| {
            let action = &host.workspace.entries[host.active].request.draft.plugins[0];
            assert_eq!(action.environment_bindings["wps_app_id"], "wps_app_id1");
            assert!(!action.enabled);
        });
        let bounds = window.debug_bounds("plugin-toggle-com.wps.kso1").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(
                host.snapshot(cx).plugins[0].environment_bindings["wps_app_id"],
                "wps_app_id1"
            );
            host.save(cx);
            host.add_request(cx);
            assert!(host.snapshot(cx).plugins.is_empty());
            host.choose(0, cx);
            host.persist(cx);
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.read_with(window, |host, cx| {
            assert_eq!(
                host.snapshot(cx).plugins[0].environment_bindings["wps_app_id"],
                "wps_app_id1"
            );
        });
    }

    #[gpui::test]
    fn enabled_plugins_persist_per_request_and_restore_from_versions(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.config = 5;
            host.plugins.catalog.truncate(1);
            host
        });
        let bounds = window.debug_bounds("plugin-toggle-com.wps.kso1").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(
                host.snapshot(cx)
                    .plugins
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["com.wps.kso1"]
            );
            host.save(cx);
            host.add_request(cx);
            assert!(host.snapshot(cx).plugins.is_empty());
            host.choose(0, cx);
            assert_eq!(
                host.snapshot(cx)
                    .plugins
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["com.wps.kso1"]
            );
            let baseline = Draft::default();
            host.load(&baseline, cx);
            assert!(host.snapshot(cx).plugins.is_empty());
            let saved = host.workspace.entries[0].request.versions[0].draft.clone();
            host.load(&saved, cx);
            host.persist(cx);
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            assert_eq!(
                host.snapshot(cx)
                    .plugins
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["com.wps.kso1"]
            )
        });
        let mut legacy = serde_json::to_value(Draft::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("plugins");
        assert!(
            serde_json::from_value::<Draft>(legacy)
                .unwrap()
                .plugins
                .is_empty()
        );
    }
}

#[cfg(test)]
mod action_tests {
    use super::*;
    #[gpui::test]
    fn registered_actions_have_independent_switches_and_retain_disabled_bindings(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.config = 5;
            let mut plugin = plugins::catalog().0.remove(0);
            plugin.manifest.capabilities.clear();
            plugin
                .manifest
                .contributions
                .push(gpui_glint::plugins::Contribution {
                    id: "second".into(),
                    kind: plugins::HOOK.into(),
                    title: "第二个动作".into(),
                    hook: plugins::HOOK.into(),
                    data: None,
                });
            host.plugins.catalog = vec![plugin];
            host
        });
        for selector in [
            "plugin-toggle-com.wps.kso1",
            "action-toggle-com.wps.kso1-second",
            "plugin-toggle-com.wps.kso1",
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
        }
        let source = window
            .debug_bounds("action-grip-com.wps.kso1-second")
            .unwrap()
            .center();
        let target = window
            .debug_bounds("before-action-com.wps.kso1-sign-request")
            .unwrap();
        let destination = gpui::point(target.center().x, target.top() + px(3.));
        window.simulate_event(gpui::MouseDownEvent {
            position: source,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        for _ in 0..2 {
            window.simulate_event(gpui::MouseMoveEvent {
                position: destination,
                pressed_button: Some(gpui::MouseButton::Left),
                ..Default::default()
            });
        }
        window.simulate_event(gpui::MouseUpEvent {
            position: destination,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        assert!(
            window
                .debug_bounds("before-action-com.wps.kso1-second")
                .unwrap()
                .top()
                < window
                    .debug_bounds("before-action-com.wps.kso1-sign-request")
                    .unwrap()
                    .top()
        );
        host.update(window, |host, cx| {
            let actions = host.snapshot(cx).plugins;
            assert_eq!(actions.len(), 2);
            assert!(actions[0].enabled);
            assert!(!actions[1].enabled);
            assert_eq!(actions[0].action_id, "second");
            host.persist(cx);
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            let actions = host.snapshot(cx).plugins;
            assert_eq!(actions.len(), 2);
            assert!(actions[0].enabled);
            assert!(!actions[1].enabled);
        });
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    #[gpui::test]
    fn remote_actions_choose_latest_and_preserve_source_binding(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.config = 5;
            let mut first = plugins::catalog().0.remove(0);
            first.origin = Some(gpui_glint::plugins::Origin {
                source_id: "a".repeat(64),
                package_sha256: "b".repeat(64),
            });
            let mut next = first.clone();
            next.manifest.version = "1.1.0".into();
            next.origin.as_mut().unwrap().package_sha256 = "c".repeat(64);
            let mut other = first.clone();
            other.origin.as_mut().unwrap().source_id = "d".repeat(64);
            host.plugins.catalog = vec![first, next, other];
            host
        });
        for (source, version) in [("a", "1.1.0"), ("d", "1.0.0")] {
            let selector = format!(
                "plugin-toggle-{}::com.wps.kso1::{version}",
                source.repeat(64)
            );
            let identity = format!("{}::com.wps.kso1::{version}", source.repeat(64));
            host.update(window, |host, cx| {
                host.plugins
                    .catalog
                    .sort_by_key(|p| p.identity() != identity);
                cx.notify();
            });
            // The native test selector API requires a process-lifetime string.
            let selector: &'static str = Box::leak(selector.into_boxed_str());
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
        }
        host.update(window, |host, cx| {
            let approvals = host.snapshot(cx).plugins;
            assert_eq!(approvals.len(), 2);
            assert!(approvals.iter().any(|a| a.id.starts_with(&"d".repeat(64))));
            assert!(approvals.iter().any(|a| a.id.ends_with("::1.1.0")));
        });
    }
}

impl Workbench {
    pub(super) fn open_plugin_manager(&mut self, cx: &mut Context<Self>) {
        self.page = crate::Page::Plugins;
        self.show_collection_menu = false;
        self.tree_menu = None;
        (self.plugins.catalog, self.plugins.errors) = plugins::catalog();
        cx.notify();
    }
    pub(super) fn install_local_plugin(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择本地插件目录（包含 glint-plugin.json）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = async {
                let paths = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move { plugins::install_local_plugin(&path) })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(plugin)) => {
                    let message = format!(
                        "已安装本地插件：{} v{}",
                        plugin.manifest.name, plugin.manifest.version
                    );
                    (this.plugins.catalog, this.plugins.errors) = plugins::catalog();
                    this.notice = message.clone();
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("本地插件安装成功")
                                .kind(ToastKind::Success)
                                .description(message)
                                .duration(Some(std::time::Duration::from_secs(6))),
                            cx,
                        );
                    });
                    cx.notify();
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = format!("安装本地插件失败：{error}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("安装本地插件失败")
                                .kind(ToastKind::Error)
                                .description(error)
                                .duration(Some(std::time::Duration::from_secs(8))),
                            cx,
                        );
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn plugin_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let owner = cx.entity().downgrade();
        let p = self.theme.palette();
        let mut body = div().w_full().flex().flex_col().gap_3();
        let selected = self.plugins.selected_detail.as_deref().filter(|id| {
            self.plugins
                .catalog
                .iter()
                .any(|plugin| plugin.identity() == *id)
        });
        let showing_detail =
            self.plugins.manager_tab == 0 && (selected.is_some() || self.plugins.host_detail);
        if showing_detail {
            body = body
                .max_w(px(960.))
                .mx_auto()
                .gap_4()
                .debug_selector(|| "plugin-detail-layout".into());
        }
        if self.plugins.manager_tab == 1 {
            body = body.child(self.registry_configuration(cx));
        } else if self.plugins.host_detail {
            body = body.children(self.host_plugin_panel.clone());
        } else {
            if selected.is_none() {
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(format!("已安装 · {} 个版本", self.plugins.catalog.len()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("安装本地插件")
                                            .icon(Icon::FolderOpen)
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "plugin-install-local".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_local_plugin(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("刷新已安装插件")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                (this.plugins.catalog, this.plugins.errors) =
                                                    plugins::catalog();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("插件开关对所有工作区生效。禁用后保留绑定配置。"),
                    );
            } else {
                body = body.child(
                    div().flex().child(
                        plugin_details_back(self.theme)
                            .debug_selector(|| "plugin-detail-back".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plugins.selected_detail = None;
                                cx.notify();
                            })),
                    ),
                );
            }
            for (kind, label) in [
                ("内置", "内置插件"),
                ("本地", "本地插件"),
                ("远程", "远程插件"),
            ] {
                let mut group = plugin_group(label);
                let mut has_rows = false;
                for plugin in self
                    .plugins
                    .catalog
                    .iter()
                    .filter(|plugin| origin_label(plugin) == kind)
                {
                    let id = plugin.identity();
                    if selected.is_some_and(|selected| selected != id) {
                        continue;
                    }
                    let enabled = self.plugin_enabled(plugin);
                    let details_id = id.clone();
                    let toggle_id = id.clone();
                    let toggle_owner = cx.entity().downgrade();
                    let uses = self
                        .workspace
                        .requests_iter()
                        .filter(|r| {
                            r.draft.plugins.iter().any(|a| a.id == id)
                                || r.draft.event_decoder.as_ref().is_some_and(|a| a.id == id)
                        })
                        .count();
                    let mut badges = vec![
                        gpui::SharedString::from(format!("v{}", plugin.manifest.version)),
                        origin_label(plugin).into(),
                    ];
                    let has_kind = |kind| {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|item| item.kind == kind)
                    };
                    if plugin.manifest.contributions.is_empty()
                        || has_kind(plugins::HOOK)
                        || has_kind(plugins::EVENT_DECODE)
                    {
                        badges.push(format!("绑定 {uses} 个请求").into());
                    }
                    if has_kind(plugins::EVENT_DECODE) {
                        badges.push("事件解密".into());
                    }
                    if has_kind(plugins::HEADER_ACTION) && selected.is_none() {
                        badges.push("响应头动作".into());
                    }
                    if has_kind(plugins::OAUTH_PRESET) {
                        badges.push("授权预设".into());
                    }
                    if has_kind(plugins::PRESIGNED_UPLOAD) {
                        badges.push("快速上传".into());
                    }
                    if has_kind(plugins::COLLECTION_IMPORT) {
                        badges.push("集合导入".into());
                    }
                    if has_kind(plugins::SYNTAX_LANGUAGE) {
                        badges.push("语法高亮".into());
                    }
                    if has_kind(plugins::LANGUAGE_SERVER) {
                        badges.push("语言服务".into());
                    }
                    if has_kind(plugins::TEXT_TRANSFORM) {
                        badges.push("文本格式化".into());
                    }
                    if has_kind(plugins::WEB_TWEAK) {
                        badges.push("网页微调".into());
                    }
                    if has_kind(plugins::WEB_SIDEBAR) {
                        badges.push("网页侧栏".into());
                    }
                    if has_kind(plugins::EDITOR_ACTION) {
                        badges.push("编辑器右键".into());
                    }
                    let toggle = Switch::new("")
                        .checked(enabled)
                        .theme(self.theme)
                        .on_change(move |enabled, _, cx| {
                            let _ = toggle_owner.update(cx, |this, cx| {
                                if let Err(error) = this.set_plugin_enabled(&toggle_id, enabled, cx)
                                {
                                    this.notice = error.clone();
                                    this.plugins.errors.push(error);
                                    cx.notify();
                                }
                            });
                        })
                        .render()
                        .id(format!("plugin-enabled-{id}"))
                        .debug_selector({
                            let id = id.clone();
                            move || format!("plugin-enabled-{id}")
                        });
                    let description = if has_kind(plugins::OAUTH_PRESET) {
                        "在 OAuth 2.0 中选择授权预设"
                    } else if has_kind(plugins::EVENT_DECODE) {
                        "解密 WebSocket 事件消息"
                    } else if has_kind(plugins::AGENT_TOOL) {
                        "向 Agent 提供可调用工具"
                    } else if has_kind(plugins::HEADER_ACTION) {
                        "在响应头右键菜单执行动作"
                    } else if has_kind(plugins::PRESIGNED_UPLOAD) {
                        "选择本地文件并自动完成预签名上传"
                    } else if has_kind(plugins::COLLECTION_IMPORT) {
                        "从外部格式导入请求集合"
                    } else if has_kind(plugins::SYNTAX_LANGUAGE)
                        && has_kind(plugins::LANGUAGE_SERVER)
                    {
                        "提供代码语法高亮与语言服务符号跳转"
                    } else if has_kind(plugins::SYNTAX_LANGUAGE) {
                        "为文件预览、代码块与 Diff 提供语言语法高亮"
                    } else if has_kind(plugins::LANGUAGE_SERVER) {
                        "为项目文件提供语言服务符号跳转与引用查找"
                    } else if has_kind(plugins::TEXT_TRANSFORM) {
                        "在输入框与编辑器选中文本右键菜单中提供文本格式化转换"
                    } else if has_kind(plugins::WEB_TWEAK) {
                        "对挂载的 Web 应用注入自定义样式、DOM 增强脚本与工具栏动作"
                    } else if has_kind(plugins::WEB_SIDEBAR) {
                        "在挂载的 Web 应用右侧展示原生扩展侧栏"
                    } else if has_kind(plugins::EDITOR_ACTION) {
                        "在项目代码编辑器右键菜单中添加自定义快捷动作"
                    } else {
                        "在请求发送前执行动作"
                    };
                    let summary = plugin_summary(
                        plugin.manifest.name.clone(),
                        badges,
                        description,
                        self.theme,
                    );
                    if selected.is_none() {
                        has_rows = true;
                        group = group.child(plugin_row(
                            summary
                                .id(format!("installed-{id}"))
                                .debug_selector(move || format!("plugin-row-{details_id}"))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(p.panel)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.plugins.selected_detail = Some(id.clone());
                                    cx.notify();
                                })),
                            toggle,
                        ));
                        continue;
                    }
                    let extensions = if plugin.manifest.contributions.is_empty() {
                        plugin.manifest.hooks.iter().cloned().collect::<Vec<_>>()
                    } else {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .map(|c| c.kind.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect()
                    }
                    .join(" · ");
                    let capabilities = if plugin.manifest.capabilities.is_empty() {
                        "无".to_owned()
                    } else {
                        plugin
                            .manifest
                            .capabilities
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" · ")
                    };
                    let metadata = plugin_card_details(self.theme)
                        .bg(rgb(p.surface_subtle))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("插件信息"),
                        )
                        .child(
                            plugin_meta_item("插件 ID", plugin.manifest.id.clone(), self.theme)
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("plugin-details-body-{id}")
                                }),
                        )
                        .child(plugin_meta_item("扩展点", extensions, self.theme))
                        .child(plugin_meta_item("权限", capabilities, self.theme));
                    let mut details = div().flex().flex_col().gap_5().child(metadata);
                    // Presigned upload actions: defaults come from manifest, overrides persist to SQLite.
                    let upload_configs = plugins::presigned_upload_configs(plugin);
                    if !upload_configs.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "上传动作配置",
                                "插件清单提供默认值；修改自动保存并对所有工作区生效，留空即恢复默认值。",
                                self.theme,
                            ));
                        for config in &upload_configs {
                            let items = config.spec.setting_items();
                            let mut fields = Vec::with_capacity(items.len());
                            let mut any_customized = false;
                            let mut reset_targets = Vec::with_capacity(items.len());
                            for item in items {
                                let setting_key = presigned_upload::setting_key(
                                    &config.identity,
                                    &config.action_id,
                                    item.field,
                                );
                                let field_name = item.field;
                                let placeholder = if item.default.is_empty() {
                                    item.hint
                                } else {
                                    item.default.as_str()
                                };
                                let entry = self.custom_setting_entry(
                                    &setting_key,
                                    &item.default,
                                    placeholder,
                                    item.label.to_owned(),
                                    move |value| {
                                        presigned_upload::validate_setting(field_name, value)
                                    },
                                    cx,
                                );
                                let typed = entry.read(cx).value().trim().to_owned();
                                let customized = !typed.is_empty() && typed != item.default;
                                any_customized |= customized;
                                let error =
                                    presigned_upload::validate_setting(field_name, &typed).err();
                                reset_targets.push((entry.clone(), item.default.clone()));
                                let hint_el = div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(item.hint)
                                    .into_any_element();
                                fields.push(
                                    SettingField {
                                        field: item.field,
                                        label: item.label,
                                        entry,
                                        customized,
                                        error,
                                        extra: Some(hint_el),
                                        theme: self.theme,
                                    }
                                    .render(&config.action_id),
                                );
                            }
                            let badge = if any_customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            };
                            let mut head = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .pb_3()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .bg(rgb(p.accent_tint))
                                        .text_color(rgb(p.accent))
                                        .child(Icon::Upload.render(15.)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(13.))
                                                .text_color(rgb(p.text))
                                                .child(config.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(config.action_id.clone()),
                                        ),
                                )
                                .child(badge);
                            if any_customized {
                                head = head.child(
                                    Button::new("恢复默认")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            for (entry, default) in &reset_targets {
                                                entry.update(cx, |entry, cx| {
                                                    entry.set_value(default.clone(), cx)
                                                });
                                            }
                                        })),
                                );
                            }
                            let mut card = plugin_setting_card(self.theme)
                                .p_4()
                                .gap_4()
                                .min_w_0()
                                .child(head);
                            for field in fields {
                                card = card.child(field);
                            }
                            section = section.child(card);
                        }
                        details = details.child(section);
                    }

                    // Generic `plugin.setting` contributions declared by any plugin.
                    let generic_settings = plugins::plugin_setting_configs(plugin);
                    if !generic_settings.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "插件配置",
                                "插件清单提供默认值；修改自动保存，脚本可通过 setting.get 读取最新值。",
                                self.theme,
                            ));
                        let mut any_customized = false;
                        let mut reset_targets = Vec::with_capacity(generic_settings.len());
                        let mut rows = Vec::with_capacity(generic_settings.len());
                        for cfg in &generic_settings {
                            let placeholder = cfg
                                .placeholder
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(cfg.default.as_str());
                            let entry = self.custom_setting_entry(
                                &cfg.key,
                                &cfg.default,
                                placeholder,
                                cfg.title.clone(),
                                |value| {
                                    if value.len() > plugins::MAX_HEADER_TEMPLATE {
                                        Err(format!(
                                            "配置值不能超过 {} 个字符",
                                            plugins::MAX_HEADER_TEMPLATE
                                        ))
                                    } else {
                                        Ok(())
                                    }
                                },
                                cx,
                            );
                            let typed = entry.read(cx).value().trim().to_owned();
                            let customized = !typed.is_empty() && typed != cfg.default;
                            any_customized |= customized;
                            reset_targets.push((entry.clone(), cfg.default.clone()));
                            let status = if customized {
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
                            let mut field = div()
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
                                                        .child(cfg.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child(cfg.setting_id.clone()),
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
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface))
                                        .child(entry),
                                );
                            if let Some(description) = &cfg.description {
                                field = field.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(description.clone()),
                                );
                            }
                            rows.push(field);
                        }
                        let mut head = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(if any_customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            });
                        if any_customized {
                            head = head.child(
                                Button::new("恢复默认")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        for (entry, default) in &reset_targets {
                                            entry.update(cx, |entry, cx| {
                                                entry.set_value(default.clone(), cx)
                                            });
                                        }
                                    })),
                            );
                        }
                        let mut card = plugin_setting_card(self.theme)
                            .p_4()
                            .gap_4()
                            .min_w_0()
                            .child(head);
                        for row in rows {
                            card = card.child(row);
                        }
                        section = section.child(card);
                        details = details.child(section);
                    }

                    // Declarative actions are configured per installation, here.
                    let configs = plugins::header_action_configs(plugin);
                    if !configs.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "动作配置",
                                "修改自动保存，对所有工作区生效。留空使用插件默认值。",
                                self.theme,
                            ));
                        let placeholder_color = p.text;
                        for config in &configs {
                            let template_kind = match config.action {
                                plugins::BuiltinAction::Copy => HeaderSettingKind::CopyTemplate,
                                plugins::BuiltinAction::OpenUrl => HeaderSettingKind::UrlTemplate,
                            };
                            let headers_entry = self.header_setting_entry(
                                &config.headers_key,
                                &config.default_headers,
                                HeaderSettingKind::Headers,
                                cx,
                            );
                            let template_entry = self.header_setting_entry(
                                &config.template_key,
                                &config.default_template,
                                template_kind,
                                cx,
                            );
                            let (headers_customized, headers_error) = Self::setting_state(
                                &headers_entry,
                                &config.default_headers,
                                HeaderSettingKind::Headers,
                                cx,
                            );
                            let (template_customized, template_error) = Self::setting_state(
                                &template_entry,
                                &config.default_template,
                                template_kind,
                                cx,
                            );
                            let customized = headers_customized || template_customized;
                            let badge = if customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            };
                            let action_icon = match config.action {
                                plugins::BuiltinAction::Copy => Icon::Copy,
                                plugins::BuiltinAction::OpenUrl => Icon::Globe,
                            };
                            let mut head = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .pb_3()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .bg(rgb(p.accent_tint))
                                        .text_color(rgb(p.accent))
                                        .child(action_icon.render(15.)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(13.))
                                                .text_color(rgb(p.text))
                                                .child(config.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(config.action_id.clone()),
                                        ),
                                )
                                .child(badge);
                            if customized {
                                let reset_headers = headers_entry.clone();
                                let reset_headers_default = config.default_headers.clone();
                                let reset_template = template_entry.clone();
                                let reset_template_default = config.default_template.clone();
                                head = head.child(
                                    Button::new("恢复默认")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(move || {
                                            format!("header-reset-{}", config.action_id)
                                        })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            reset_headers.update(cx, |entry, cx| {
                                                entry.set_value(reset_headers_default.clone(), cx)
                                            });
                                            reset_template.update(cx, |entry, cx| {
                                                entry.set_value(reset_template_default.clone(), cx)
                                            });
                                        })),
                                );
                            }
                            let mut chips = div().flex().flex_wrap().items_center().gap_1().child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("插入变量"),
                            );
                            for (index, placeholder) in [
                                plugins::HEADER_NAME_PLACEHOLDER,
                                plugins::HEADER_VALUE_PLACEHOLDER,
                                plugins::HEADER_STATUS_PLACEHOLDER,
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let insert_into = template_entry.clone();
                                let chip_debug = config.action_id.clone();
                                chips = chips.child(
                                    div()
                                        .id(format!(
                                            "header-placeholder-{}-{index}",
                                            config.action_id
                                        ))
                                        .h(px(20.))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .cursor_pointer()
                                        .hover(move |style| {
                                            style.text_color(rgb(placeholder_color))
                                        })
                                        .debug_selector(move || {
                                            format!(
                                                "header-template-placeholder-{chip_debug}-{index}"
                                            )
                                        })
                                        .child(match index {
                                            0 => "响应头名称",
                                            1 => "响应头值",
                                            _ => "状态码",
                                        })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            insert_into.update(cx, |entry, cx| {
                                                entry.insert_text(placeholder, cx)
                                            });
                                        })),
                                );
                            }
                            let headers_hint = div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(
                                    "* 表示全部；多个名称用逗号分隔，如 location, content-location",
                                )
                                .into_any_element();
                            let headers_field = SettingField {
                                field: "headers",
                                label: "匹配响应头",
                                entry: headers_entry,
                                customized: headers_customized,
                                error: headers_error,
                                extra: Some(headers_hint),
                                theme: self.theme,
                            }
                            .render(&config.action_id);
                            let template_field = SettingField {
                                field: "template",
                                label: config.template_label(),
                                entry: template_entry,
                                customized: template_customized,
                                error: template_error,
                                extra: Some(chips.into_any_element()),
                                theme: self.theme,
                            }
                            .render(&config.action_id);
                            let card_id = config.action_id.clone();
                            section = section.child(
                                plugin_setting_card(self.theme)
                                    .p_4()
                                    .gap_4()
                                    .min_w_0()
                                    .debug_selector(move || format!("header-action-{card_id}"))
                                    .child(head)
                                    .children(config.value_filter.as_ref().map(|filter| {
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!("值谓词 {filter}"))
                                    }))
                                    .child(headers_field)
                                    .child(template_field),
                            );
                        }
                        details = details.child(section);
                    }

                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(plugin_row(
                            summary,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if enabled { "已启用" } else { "已停用" }),
                                )
                                .child(toggle),
                        ))
                        .child(details);
                    let mut actions = div().flex().flex_wrap().items_center().gap_2();
                    let agent_tool = self.host_shell.is_some()
                        && plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|c| c.kind == plugins::AGENT_TOOL);
                    if agent_tool {
                        let fingerprint =
                            gpui_glint::plugins::Approval::for_plugin(plugin).fingerprint;
                        let approved = self.plugins.approved_agent.contains(&fingerprint);
                        actions = actions.child(
                            Button::new(if approved {
                                "撤销 Agent 工具授权"
                            } else {
                                "授权 Agent 调用此版本的工具"
                            })
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Err(error) = this.set_agent_tool_approval(
                                        fingerprint.clone(),
                                        !approved,
                                        cx,
                                    ) {
                                        this.plugins.errors.push(error);
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                    if let Some(origin) = &plugin.origin {
                        let origin = origin.clone();
                        let plugin_id = plugin.manifest.id.clone();
                        let version = plugin.manifest.version.clone();
                        actions = actions.child(
                            Button::new("卸载此版本")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let origin = origin.clone();
                                    let plugin_id = plugin_id.clone();
                                    let version = version.clone();
                                    this.registry_operation(
                                        move || {
                                            let store = plugins::registry_store()?;
                                            let record = store
                                                .installed()?
                                                .into_iter()
                                                .find(|r| {
                                                    r.source.id().ok().as_ref()
                                                        == Some(&origin.source_id)
                                                        && r.release.sha256 == origin.package_sha256
                                                })
                                                .ok_or("找不到已安装版本")?;
                                            store.uninstall(
                                                &record.source.name,
                                                &plugin_id,
                                                &version,
                                            )?;
                                            Ok(vec![])
                                        },
                                        true,
                                        cx,
                                    );
                                })),
                        );
                    }
                    let local_plugin = origin_label(plugin) == "本地";
                    if local_plugin {
                        let plugin_id = plugin.manifest.id.clone();
                        let plugin_name = plugin.manifest.name.clone();
                        actions = actions.child(
                            Button::new("卸载本地插件")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    match plugins::uninstall_local_plugin(&plugin_id) {
                                        Ok(()) => {
                                            this.plugins.selected_detail = None;
                                            (this.plugins.catalog, this.plugins.errors) =
                                                plugins::catalog();
                                            let message = format!("已卸载本地插件：{plugin_name}");
                                            this.notice = message.clone();
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("已卸载本地插件")
                                                        .kind(ToastKind::Success)
                                                        .description(message)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(5),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                        Err(error) => {
                                            this.notice = format!("卸载本地插件失败：{error}");
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("卸载本地插件失败")
                                                        .kind(ToastKind::Error)
                                                        .description(error)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(8),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    if agent_tool || plugin.origin.is_some() || local_plugin {
                        card = card.child(actions);
                    }
                    body = body.child(card);
                }
                if has_rows {
                    body = body.child(group);
                }
            }
            if selected.is_none()
                && let Some(panel) = self.host_plugin_panel.clone()
            {
                body = body.child(plugin_group("桌面适配").child(panel));
            }
            if selected.is_none()
                && let Ok(path) = plugins::directory()
            {
                body = body.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "本地开发目录：{}",
                            gpui_glint::paths::display_path(path)
                        )),
                );
            }
            for error in &self.plugins.errors {
                body = body.child(error.clone());
            }
            if let Some(message) = &self.registry.message {
                body = body.child(div().text_size(px(11.)).child(message.clone()));
            }
        }
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(!showing_detail, |page| {
                page.child(
                    div()
                        .h(px(52.))
                        .flex_shrink_0()
                        .px_5()
                        .flex()
                        .items_center()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex_shrink_0()
                                .mr_4()
                                .font_weight(FontWeight::MEDIUM)
                                .child("插件管理"),
                        )
                        .child(
                            SegmentedControl::new([
                                SegmentOption::new("已安装插件"),
                                SegmentOption::new("插件源"),
                            ])
                            .id("plugin-manager-sections")
                            .selected(self.plugins.manager_tab)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.plugins.manager_tab = index;
                                    this.plugins.selected_detail = None;
                                    cx.notify();
                                });
                            })
                            .render()
                            .debug_selector(|| "plugin-manager-sections".into()),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("返回请求")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "close-plugin-manager".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.page == crate::Page::Plugins {
                                        this.page = crate::Page::Requests;
                                    }
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id((
                        "plugin-manager-scroll",
                        if showing_detail {
                            2
                        } else {
                            self.plugins.manager_tab
                        },
                    ))
                    .debug_selector(|| "plugin-manager-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_5()
                    .child(body),
            )
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    #[gpui::test]
    fn plugin_management_is_global_and_does_not_require_a_request(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&path).unwrap(), cx)
        });
        assert!(host.read_with(window, |host, _| host.workspace.is_empty()));
        let button = window.debug_bounds("open-plugin-manager").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        host.update(window, |host, _| {
            assert!(host.page == crate::Page::Plugins && host.page != crate::Page::Environments)
        });
        assert!(window.debug_bounds("plugin-manager-scroll").is_some());
        assert!(window.debug_bounds("sidebar-resize-handle").is_none());
        let toggle = window.debug_bounds("plugin-enabled-com.wps.kso1").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        host.update(window, |host, _| {
            assert!(host.plugins.selected_detail.is_none())
        });
        let details = "plugin-details-body-com.wps.kso1";
        let row = window.debug_bounds("plugin-row-com.wps.kso1").unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds(details).is_some());
        assert!(window.debug_bounds("plugin-row-com.wps.oauth").is_none());
        let back = window.debug_bounds("plugin-detail-back").unwrap();
        window.simulate_click(back.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds(details).is_none());
        let sections = window.debug_bounds("plugin-manager-sections").unwrap();
        window.simulate_click(
            gpui::point(sections.right() - px(16.), sections.center().y),
            gpui::Modifiers::default(),
        );
        host.update(window, |host, cx| {
            assert_eq!(host.plugins.manager_tab, 1);
            assert!(host.snapshot(cx).plugins.is_empty());
        });
        window.simulate_click(
            gpui::point(sections.left() + px(16.), sections.center().y),
            gpui::Modifiers::default(),
        );
        host.update(window, |host, _| assert_eq!(host.plugins.manager_tab, 0));
        let back = window.debug_bounds("close-plugin-manager").unwrap();
        window.simulate_click(back.center(), gpui::Modifiers::default());
        host.update(window, |host, _| assert!(host.page != crate::Page::Plugins));
    }
}

#[cfg(test)]
mod enable_tests {
    use super::*;
    #[gpui::test]
    fn builtin_plugin_switch_persists_and_skips_bound_actions_until_enabled(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enabled.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name.update(cx, |e, cx| e.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            let plugin = host
                .plugins
                .catalog
                .iter()
                .find(|p| p.manifest.id == "com.wps.kso1")
                .unwrap();
            host.workspace.entries[0].request.draft.plugins = vec![model::BeforeAction {
                environment_bindings: Default::default(),
                approval: gpui_glint::plugins::Approval::for_plugin(plugin),
                action_id: "sign-request".into(),
                enabled: true,
            }];
            host.workspace.storage_dirty = true;
            host.persist(cx);
            host.open_plugin_manager(cx);
            host
        });
        let bounds = window.debug_bounds("plugin-enabled-com.wps.kso1").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let actions = host.enabled_before_actions(&host.snapshot(cx).plugins);
            assert!(actions.is_empty());
            assert_eq!(host.workspace.entries[0].request.draft.plugins.len(), 1);
            assert!(
                plugins::validate_variables(
                    &actions,
                    &host.plugins.catalog,
                    &environment::EnvironmentValues::new(Default::default())
                )
                .is_ok()
            );
            let prepared = PreparedRequest::new(
                &Draft {
                    url: "https://example.test".into(),
                    ..Default::default()
                },
                &environment::EnvironmentValues::new(Default::default()),
            )
            .unwrap();
            assert!(
                plugins::apply(
                    prepared,
                    &actions,
                    &host.plugins.catalog,
                    &environment::EnvironmentValues::new(Default::default())
                )
                .is_ok()
            );
            host.open_plugin_manager(cx);
            assert!(host.plugins.disabled.contains("com.wps.kso1"));
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, cx| {
            assert!(host.plugins.disabled.contains("com.wps.kso1"));
            assert_eq!(host.workspace.entries[0].request.draft.plugins.len(), 1);
            host.set_plugin_enabled("com.wps.kso1", true, cx).unwrap();
            assert_eq!(
                host.enabled_before_actions(&host.snapshot(cx).plugins)
                    .len(),
                1
            );
            assert!(
                !host
                    .workspace
                    .storage
                    .disabled_plugins()
                    .unwrap()
                    .contains("com.wps.kso1")
            );
        });
    }
    #[gpui::test]
    fn disabled_presets_and_decoder_are_unavailable_and_save_failure_is_atomic(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("plugins.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(window,|host,cx| {
            let preset_count=plugins::oauth_presets(&host.enabled_plugin_catalog()).len();
            host.set_plugin_enabled("com.wps.oauth",false,cx).unwrap();
            assert_eq!(plugins::oauth_presets(&host.enabled_plugin_catalog()).len(),preset_count-1);
            assert!(plugins::oauth_presets(&host.enabled_plugin_catalog()).iter().all(|p|!p.title.contains("WPS")));
            host.group_edit=Some(GroupEdit::CreateCollection);
            host.group_name.update(cx,|e,cx|e.set_value("WS",cx));
            host.save_group(cx);host.add_request(cx);
            let decoder=host.plugins.catalog.iter().find(|p|p.manifest.id=="com.wps.event-decrypt").unwrap();
            host.workspace.entries[0].request.draft.event_decoder=Some(model::BeforeAction { environment_bindings: Default::default(),approval:gpui_glint::plugins::Approval::for_plugin(decoder),action_id:"decrypt-event".into(),enabled:true});
            host.ws.detail_tab=1;
            host.set_plugin_enabled("com.wps.event-decrypt",false,cx).unwrap();
            assert!(host.ws.decrypted.as_ref().unwrap().as_ref().unwrap_err().contains("已禁用"));
            assert!(host.workspace.entries[0].request.draft.event_decoder.is_some());
            assert!(websocket_ui::decoder_bindings(&host.enabled_plugin_catalog()).is_empty());
            assert_eq!(host.plugins.catalog.len(),plugins::catalog().0.len());
            host.workspace.storage.connection.execute_batch("CREATE TRIGGER reject_enable BEFORE DELETE ON disabled_plugins BEGIN SELECT RAISE(FAIL,'test failure'); END;").unwrap();
            assert!(host.set_plugin_enabled("com.wps.event-decrypt",true,cx).is_err());
            assert!(host.plugins.disabled.contains("com.wps.event-decrypt"));
        });
    }
    #[gpui::test]
    fn disabling_provider_covers_versions_but_preserves_other_sources(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("families.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(window, |host, cx| {
            let mut first = host.plugins.catalog[0].clone();
            first.origin = Some(gpui_glint::plugins::Origin {
                source_id: "a".repeat(64),
                package_sha256: "b".repeat(64),
            });
            let mut next = first.clone();
            next.manifest.version = "2.0.0".into();
            let mut other = first.clone();
            other.origin.as_mut().unwrap().source_id = "c".repeat(64);
            host.plugins
                .catalog
                .extend([first.clone(), next.clone(), other.clone()]);
            host.set_plugin_enabled(&first.identity(), false, cx)
                .unwrap();
            assert!(!host.plugin_enabled(&first));
            assert!(!host.plugin_enabled(&next));
            assert!(host.plugin_enabled(&other));
            host.plugins
                .catalog
                .retain(|p| p.identity() != first.identity());
            let old_binding = model::BeforeAction {
                environment_bindings: Default::default(),
                approval: gpui_glint::plugins::Approval::for_plugin(&first),
                action_id: "sign-request".into(),
                enabled: true,
            };
            assert!(host.enabled_before_actions(&[old_binding]).is_empty());
            assert!(host.plugin_enabled(&host.plugins.catalog[0]));
            let id = host.workspace.storage.create_workspace("Other").unwrap();
            let (store, _) = host.workspace.storage.prepare_workspace(&id).unwrap();
            assert!(
                store
                    .disabled_plugins()
                    .unwrap()
                    .contains(&first.family_identity())
            );
        });
    }

    #[gpui::test]
    fn plugin_detail_saves_the_header_url_template(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-template.sqlite3");
        let key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugins.selected_detail = Some("com.glint.response-headers".into());
            host
        });
        window.update(|window, _| window.refresh());
        // Both declarative actions expose a header list and a template in their details card.
        assert!(window.debug_bounds("header-action-open-url").is_some());
        assert!(window.debug_bounds("header-headers-open-url").is_some());
        assert!(window.debug_bounds("header-template-open-url").is_some());
        assert!(window.debug_bounds("header-action-copy-value").is_some());
        assert!(window.debug_bounds("header-headers-copy-value").is_some());
        assert!(window.debug_bounds("header-template-copy-value").is_some());
        host.update(window, |host, cx| {
            let entry = host
                .plugins
                .setting_entries
                .borrow()
                .get(&key)
                .expect("cached template editor")
                .entry
                .clone();
            entry.update(cx, |entry, cx| {
                entry.set_value("https://example.test/r?next={{header.value}}&t=1", cx)
            });
        });
        host.update(window, |host, _| {
            assert_eq!(
                host.plugins.action_settings.get(&key).map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
            // A relative header value becomes openable only because of this template.
            assert!(
                plugins::header_menu(
                    &host.plugins.catalog,
                    &host.plugins.action_settings,
                    "Location",
                    "/callback",
                    Some(302),
                )
                .iter()
                .any(|entry| entry.action_id == "open-url")
            );
            assert_eq!(
                host.workspace
                    .storage
                    .plugin_settings()
                    .unwrap()
                    .get(&key)
                    .map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
        });
        let reopened =
            window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reopened.update(window, |host, _| {
            assert_eq!(
                host.plugins.action_settings.get(&key).map(String::as_str),
                Some("https://example.test/r?next={{header.value}}&t=1")
            );
        });
    }

    #[gpui::test]
    fn header_template_detail_shows_state_and_resets_through_the_ui(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-template-ui.sqlite3");
        let key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugins.selected_detail = Some("com.glint.response-headers".into());
            host
        });
        // Each field is its own editable block, and the default state offers no reset.
        assert!(window.debug_bounds("header-template-open-url").is_some());
        assert!(
            window
                .debug_bounds("header-template-status-open-url")
                .is_some()
        );
        assert!(window.debug_bounds("header-reset-open-url").is_none());

        // A placeholder chip inserts into the same cached editor the card renders.
        let chip = window
            .debug_bounds("header-template-placeholder-open-url-2")
            .unwrap();
        window.simulate_click(chip.center(), gpui::Modifiers::default());
        let inserted = format!(
            "{}{}",
            plugins::HEADER_VALUE_PLACEHOLDER,
            plugins::HEADER_STATUS_PLACEHOLDER
        );
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&key].entry.clone();
            assert_eq!(entry.read(cx).value(), inserted);
            assert_eq!(
                host.plugins.action_settings.get(&key).map(String::as_str),
                Some(inserted.as_str())
            );
        });
        window.update(|window, _| window.refresh());
        assert!(window.debug_bounds("header-reset-open-url").is_some());

        // Resetting clears the overrides and restores the plugin's own settings.
        let reset = window.debug_bounds("header-reset-open-url").unwrap();
        window.simulate_click(reset.center(), gpui::Modifiers::default());
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&key].entry.clone();
            assert_eq!(entry.read(cx).value(), plugins::DEFAULT_HEADER_TEMPLATE);
            assert!(host.plugins.action_settings.get(&key).is_none());
            assert!(
                host.workspace
                    .storage
                    .plugin_settings()
                    .unwrap()
                    .get(&key)
                    .is_none()
            );
        });
        assert!(window.debug_bounds("header-reset-open-url").is_none());
    }

    #[gpui::test]
    fn header_names_field_narrows_the_menu_per_header(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("header-names.sqlite3");
        let headers_key =
            plugins::header_names_setting_key("com.glint.response-headers", "open-url");
        let template_key = plugins::header_setting_key("com.glint.response-headers", "open-url");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.open_plugin_manager(cx);
            host.plugins.selected_detail = Some("com.glint.response-headers".into());
            host
        });
        window.update(|window, _| window.refresh());
        // The default list is the plugin's own wildcard.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            assert_eq!(entry.read(cx).value(), "*");
        });

        // Narrowing the list to one header hides the row everywhere else, without a restart.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            entry.update(cx, |entry, cx| entry.set_value("Location", cx));
        });
        window.update(|window, _| window.refresh());
        host.update(window, |host, _| {
            assert_eq!(
                host.plugins
                    .action_settings
                    .get(&headers_key)
                    .map(String::as_str),
                Some("location"),
                "typed names are normalised before they are stored"
            );
            let actions = |name: &str| {
                plugins::header_menu(
                    &host.plugins.catalog,
                    &host.plugins.action_settings,
                    name,
                    "https://example.test/cb",
                    Some(302),
                )
                .into_iter()
                .map(|entry| entry.action_id)
                .collect::<Vec<_>>()
            };
            // Matching stays case-insensitive, and the other action keeps its own wildcard.
            assert_eq!(actions("location"), ["copy-value", "open-url"]);
            assert_eq!(actions("Content-Type"), ["copy-value"]);
        });
        assert!(
            window
                .debug_bounds("header-headers-status-open-url")
                .is_some()
        );
        assert!(window.debug_bounds("header-reset-open-url").is_some());

        // An unusable list is reported in place and hides the row instead of matching anything.
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            entry.update(cx, |entry, cx| entry.set_value("bad/header", cx));
        });
        window.update(|window, _| window.refresh());
        host.update(window, |host, _| {
            assert_eq!(
                host.plugins
                    .action_settings
                    .get(&headers_key)
                    .map(String::as_str),
                Some("bad/header")
            );
            assert!(
                plugins::header_menu(
                    &host.plugins.catalog,
                    &host.plugins.action_settings,
                    "location",
                    "https://example.test/cb",
                    Some(302),
                )
                .iter()
                .all(|entry| entry.action_id != "open-url")
            );
            assert!(
                host.workspace
                    .storage
                    .plugin_settings()
                    .unwrap()
                    .contains_key(&headers_key)
            );
        });

        // Resetting the card clears both fields, so the wildcard applies again.
        let reset = window.debug_bounds("header-reset-open-url").unwrap();
        window.simulate_click(reset.center(), gpui::Modifiers::default());
        window.update(|window, _| window.refresh());
        host.update(window, |host, cx| {
            let entry = host.plugins.setting_entries.borrow()[&headers_key]
                .entry
                .clone();
            assert_eq!(entry.read(cx).value(), "*");
            assert!(host.plugins.action_settings.get(&headers_key).is_none());
            assert!(host.plugins.action_settings.get(&template_key).is_none());
            assert!(
                plugins::header_menu(
                    &host.plugins.catalog,
                    &host.plugins.action_settings,
                    "X-Anything",
                    "https://example.test/cb",
                    Some(200),
                )
                .iter()
                .any(|entry| entry.action_id == "open-url")
            );
            assert!(
                host.workspace
                    .storage
                    .plugin_settings()
                    .unwrap()
                    .get(&headers_key)
                    .is_none()
            );
        });
    }
}
