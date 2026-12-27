use super::*;

impl Workbench {
    /// Generic installation-level setting editor (used by presigned upload & `plugin.setting`).
    pub(super) fn custom_setting_entry(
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
    pub(super) fn header_setting_entry(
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
    pub(super) fn setting_state(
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

    pub(super) fn action_environment_settings(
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

    pub(crate) fn plugin_enabled(&self, plugin: &gpui_glint::plugins::Plugin) -> bool {
        !self.plugins.disabled.contains(&plugin.family_identity())
    }
    pub(crate) fn enabled_plugin_catalog(&self) -> Vec<gpui_glint::plugins::Plugin> {
        self.plugins
            .catalog
            .iter()
            .filter(|p| self.plugin_enabled(p))
            .cloned()
            .collect()
    }
    pub(crate) fn plugin_identity_disabled(&self, identity: &str) -> bool {
        self.plugins.disabled.contains(identity)
            || identity
                .rsplit_once("::")
                .is_some_and(|(family, _)| self.plugins.disabled.contains(family))
    }
    /// Keep bindings in drafts so re-enabling restores them; skip disabled providers at execution.
    pub(crate) fn enabled_before_actions(
        &self,
        actions: &[model::BeforeAction],
    ) -> Vec<model::BeforeAction> {
        actions
            .iter()
            .filter(|binding| !self.plugin_identity_disabled(&binding.id))
            .cloned()
            .collect()
    }
    pub(crate) fn set_plugin_enabled(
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

    pub(super) fn before_action_bindings(&self) -> Vec<model::BeforeAction> {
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
    pub(super) fn reorder_before_action(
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
    pub(crate) fn plugin_configuration(&self, cx: &mut Context<Self>) -> gpui::Div {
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
