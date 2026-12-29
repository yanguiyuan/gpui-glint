//! Thin L1 coordinator bridging `Workbench` and `BeforeActionsView`.

use super::*;

impl Workbench {
    pub(crate) fn plugin_enabled(&self, plugin: &gpui_glint::plugins::Plugin, cx: &App) -> bool {
        self.plugin_host.read(cx).plugin_enabled(plugin)
    }

    pub(crate) fn enabled_plugin_catalog(&self, cx: &App) -> Vec<gpui_glint::plugins::Plugin> {
        self.plugin_host.read(cx).enabled_catalog()
    }

    pub(crate) fn plugin_identity_disabled(&self, identity: &str, cx: &App) -> bool {
        self.plugin_host
            .read(cx)
            .plugin_identity_disabled(identity)
    }

    /// Keep bindings in drafts so re-enabling restores them; skip disabled providers at execution.
    pub(crate) fn enabled_before_actions(
        &self,
        actions: &[model::BeforeAction],
        cx: &App,
    ) -> Vec<model::BeforeAction> {
        let host = self.plugin_host.read(cx);
        actions
            .iter()
            .filter(|binding| !host.plugin_identity_disabled(&binding.id))
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn set_plugin_enabled(
        &mut self,
        identity: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let name = self
            .plugin_host
            .read(cx)
            .catalog()
            .iter()
            .find(|p| p.identity() == identity)
            .map(|p| p.manifest.name.clone())
            .ok_or("插件不存在，请刷新列表")?;
        self.plugin_host
            .update(cx, |host, cx| host.set_plugin_enabled(identity, enabled, cx))?;
        self.ws_refresh_decoder_select(cx);
        self.ws_invalidate_titles(cx);
        self.ws_select_sync(cx);
        self.notice = format!("{name}已{}", if enabled { "启用" } else { "禁用" });
        cx.notify();
        Ok(())
    }

    pub(super) fn before_action_bindings(&self, cx: &App) -> Vec<model::BeforeAction> {
        let host = self.plugin_host.read(cx);
        let catalog = host.catalog();
        let mut actions = self
            .workspace
            .request(self.active)
            .map(|r| r.draft.plugins.clone())
            .unwrap_or_default();
        for plugin in catalog.iter().filter(|p| host.plugin_enabled(p)) {
            let family = plugin.family_identity();
            let chosen = actions.iter().find(|a| {
                catalog
                    .iter()
                    .any(|p| p.identity() == a.id && p.family_identity() == family)
            });
            if chosen.is_some_and(|a| a.id != plugin.identity()) {
                continue;
            }
            if chosen.is_none()
                && catalog.iter().any(|p| {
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

    pub(crate) fn before_actions_host_context(&self, cx: &App) -> BeforeActionsHostContext {
        let active_request_id = self
            .workspace
            .request(self.active)
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let valid_request_ids = self
            .workspace
            .requests_iter()
            .map(|r| r.id.clone())
            .collect();
        let selected = self
            .workspace
            .request(self.active)
            .map(|r| r.draft.plugins.clone())
            .unwrap_or_default();
        let host = self.plugin_host.read(cx);
        let catalog = host
            .catalog()
            .iter()
            .map(|p| (p.clone(), host.plugin_enabled(p)))
            .collect();
        BeforeActionsHostContext {
            active_request_id,
            valid_request_ids,
            selected,
            catalog,
        }
    }

    pub(crate) fn handle_before_actions_event(
        &mut self,
        event: &BeforeActionsEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            BeforeActionsEvent::ToggleAction {
                id,
                action_id,
                action_index,
                approval,
                enabled,
            } => {
                let bindings = self.before_action_bindings(cx);
                if let Some(request) = self.workspace.request_mut(self.active) {
                    request.draft.plugins = bindings;
                    if let Some(binding) = request.draft.plugins.iter_mut().find(|a| {
                        a.id == *id
                            && (a.action_id == *action_id
                                || (*action_index == 0 && a.action_id.is_empty()))
                    }) {
                        binding.enabled = *enabled;
                        binding.action_id = action_id.clone();
                        if *enabled {
                            binding.approval = approval.clone();
                        }
                    } else if *enabled {
                        request.draft.plugins.push(model::BeforeAction {
                            environment_bindings: Default::default(),
                            approval: approval.clone(),
                            action_id: action_id.clone(),
                            enabled: true,
                        });
                    }
                    self.workspace.storage_dirty = true;
                    cx.notify();
                }
            }
            BeforeActionsEvent::ReorderAction {
                from_id,
                from_action_id,
                to_id,
                to_action_id,
                after,
            } => {
                if (from_id, from_action_id) == (to_id, to_action_id) {
                    return;
                }
                let mut actions = self.before_action_bindings(cx);
                let Some(from) = actions
                    .iter()
                    .position(|a| a.id == *from_id && a.action_id == *from_action_id)
                else {
                    return;
                };
                if !actions
                    .iter()
                    .any(|a| a.id == *to_id && a.action_id == *to_action_id)
                {
                    return;
                }
                let action = actions.remove(from);
                let to = actions
                    .iter()
                    .position(|a| a.id == *to_id && a.action_id == *to_action_id)
                    .unwrap();
                actions.insert(to + usize::from(*after), action);
                let Some(request) = self.workspace.request_mut(self.active) else {
                    return;
                };
                request.draft.plugins = actions;
                self.workspace.storage_dirty = true;
                self.persist(cx);
                cx.notify();
            }
            BeforeActionsEvent::UpdateEnvironmentBinding {
                request_id,
                id,
                action_id,
                first_action,
                approval,
                name,
                value,
            } => {
                let Some(record) = self.workspace.record_by_id_mut(request_id) else {
                    return;
                };
                let request = &mut record.request;
                let position = request.draft.plugins.iter().position(|a| {
                    a.id == *id
                        && (a.action_id == *action_id
                            || (*first_action && a.action_id.is_empty()))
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
                    .get(name)
                    .map(String::as_str)
                    .unwrap_or("")
                    == value
                {
                    return;
                }
                if value.is_empty() {
                    action.environment_bindings.remove(name);
                } else {
                    action
                        .environment_bindings
                        .insert(name.clone(), value.clone());
                }
                self.workspace.storage_dirty = true;
                cx.notify();
            }
            BeforeActionsEvent::RemoveUnavailableAction { id, action_id } => {
                if let Some(r) = self.workspace.request_mut(self.active) {
                    r.draft
                        .plugins
                        .retain(|a| a.id != *id || a.action_id != *action_id);
                    self.workspace.storage_dirty = true;
                    cx.notify();
                }
            }
        }
    }
}
