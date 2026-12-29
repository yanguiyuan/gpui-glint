//! Standalone view for request-level before-action plugins and their environment bindings.

use super::*;
use gpui::EventEmitter;

#[derive(Clone, Default)]
pub(crate) struct BeforeActionsHostContext {
    pub(crate) active_request_id: String,
    pub(crate) valid_request_ids: HashSet<String>,
    pub(crate) selected: Vec<model::BeforeAction>,
    /// `(plugin, enabled)` for all plugins in the catalog.
    pub(crate) catalog: Vec<(gpui_glint::plugins::Plugin, bool)>,
}

pub(crate) enum BeforeActionsEvent {
    ToggleAction {
        id: String,
        action_id: String,
        action_index: usize,
        approval: gpui_glint::plugins::Approval,
        enabled: bool,
    },
    ReorderAction {
        from_id: String,
        from_action_id: String,
        to_id: String,
        to_action_id: String,
        after: bool,
    },
    UpdateEnvironmentBinding {
        request_id: String,
        id: String,
        action_id: String,
        first_action: bool,
        approval: gpui_glint::plugins::Approval,
        name: String,
        value: String,
    },
    RemoveUnavailableAction {
        id: String,
        action_id: String,
    },
}

pub(crate) struct BeforeActionsView {
    pub(crate) environment_settings: HashMap<(String, String, String), EnvironmentSettings>,
    pub(super) host: BeforeActionsHostContext,
}

impl EventEmitter<BeforeActionsEvent> for BeforeActionsView {}

impl BeforeActionsView {
    pub(crate) fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            environment_settings: HashMap::new(),
            host: BeforeActionsHostContext::default(),
        }
    }

    pub(crate) fn sync_host_context(&mut self, host: BeforeActionsHostContext) {
        self.host = host;
    }

    fn ensure_environment_settings(
        &mut self,
        request_id: &str,
        plugin: &gpui_glint::plugins::Plugin,
        binding: &model::BeforeAction,
        first_action: bool,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::CollapsePanel> {
        let valid_ids = &self.host.valid_request_ids;
        // Remove panels for deleted requests while keeping independent state per request/action.
        self.environment_settings
            .retain(|(request, _, _), _| valid_ids.contains(request));
        let key = (
            request_id.to_owned(),
            plugin.identity(),
            binding.action_id.clone(),
        );
        let settings = self.environment_settings.entry(key).or_insert_with(|| {
            let mut subscriptions = Vec::new();
            let fields: Vec<_> = plugin
                .manifest
                .capabilities
                .iter()
                .filter_map(|capability| capability.strip_prefix("environment.read."))
                .map(|name| {
                    let initial = binding
                        .environment_bindings
                        .get(name)
                        .map(String::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let placeholder = name.to_owned();
                    let entry = cx.new(|cx| TextEntry::new(cx, placeholder, initial).font_size(12.));
                    let request_id = request_id.to_owned();
                    let id = plugin.identity();
                    let approval = gpui_glint::plugins::Approval::for_plugin(plugin);
                    let action_id = binding.action_id.clone();
                    let name_owned = name.to_owned();
                    subscriptions.push(cx.observe(&entry, move |_, entry, cx| {
                        let value = entry.read(cx).value().trim().to_owned();
                        cx.emit(BeforeActionsEvent::UpdateEnvironmentBinding {
                            request_id: request_id.clone(),
                            id: id.clone(),
                            action_id: action_id.clone(),
                            first_action,
                            approval: approval.clone(),
                            name: name_owned.clone(),
                            value,
                        });
                    }));
                    (name.to_owned(), entry)
                })
                .collect();
            let content_fields = fields.clone();
            EnvironmentSettings {
                panel: environment_settings_panel(content_fields, cx),
                fields,
                saved: binding.environment_bindings.clone(),
                _subscriptions: subscriptions,
            }
        });
        // Restore versions/drafts into existing editors without rebuilding focus or collapse state.
        let changed = settings.saved != binding.environment_bindings;
        for (name, entry) in &settings.fields {
            entry.update(cx, |entry, cx| {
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
        settings.panel.clone()
    }
}

impl Render for BeforeActionsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let request_id = self.host.active_request_id.clone();
        let selected = self.host.selected.clone();
        let catalog = self.host.catalog.clone();
        let scope = cx.entity_id();

        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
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
        for (plugin, plugin_enabled) in &catalog {
            if !*plugin_enabled {
                continue;
            }
            let id = plugin.identity();
            let family = plugin.family_identity();
            // A request selects one installed version per provider, without showing version controls here.
            let chosen = selected.iter().find(|a| {
                catalog
                    .iter()
                    .any(|(p, _)| p.identity() == a.id && p.family_identity() == family)
            });
            if chosen.is_some_and(|a| a.id != id) {
                continue;
            }
            if chosen.is_none()
                && catalog.iter().any(|(p, _)| {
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
                    owner: scope,
                    request_id: request_id.clone(),
                    id: id.clone(),
                    action_id: action_id.clone(),
                    title: title.clone(),
                    theme,
                };
                let target = (id.clone(), action_id.clone());
                let drop_owner = cx.entity().downgrade();
                let drop_request_id = request_id.clone();
                let bounds =
                    std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
                let drop_bounds = bounds.clone();
                let toggle_owner = cx.entity().downgrade();
                let toggle_id = id.clone();
                let toggle_action_id = action_id.clone();
                let toggle_approval = approval.clone();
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
                    Some(self.ensure_environment_settings(
                        &request_id,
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
                    .theme(theme)
                    .checked(enabled)
                    .on_change(move |checked, _, cx| {
                        let _ = toggle_owner.update(cx, |_, cx| {
                            cx.emit(BeforeActionsEvent::ToggleAction {
                                id: toggle_id.clone(),
                                action_id: toggle_action_id.clone(),
                                action_index,
                                approval: toggle_approval.clone(),
                                enabled: checked,
                            });
                        });
                    })
                    .render()
                    .debug_selector(|| selector);
                let grip_request_id = request_id.clone();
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
                        if drag.owner == scope && drag.request_id == grip_request_id {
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
                        if drag.owner == scope && drag.request_id == drop_request_id {
                            let after = window.mouse_position().y > drop_bounds.get().center().y;
                            let _ = drop_owner.update(cx, |_, cx| {
                                cx.emit(BeforeActionsEvent::ReorderAction {
                                    from_id: drag.id.clone(),
                                    from_action_id: drag.action_id.clone(),
                                    to_id: target.0.clone(),
                                    to_action_id: target.1.clone(),
                                    after,
                                });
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
                                theme,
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
            .filter(|a| !catalog.iter().any(|(p, _)| p.identity() == a.id))
        {
            let id = binding.id.clone();
            let action_id = binding.action_id.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child("动作不可用"))
                    .child(metadata_badge("不可用", theme))
                    .child(
                        Button::new("移除")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(BeforeActionsEvent::RemoveUnavailableAction {
                                    id: id.clone(),
                                    action_id: action_id.clone(),
                                });
                            })),
                    ),
            );
        }
        panel
    }
}
