use crate::{
    AGENT_TOOL, AgentTool, Approval, Contribution, EDITOR_ACTION, EditorActionContribution,
    LANGUAGE_SERVER, LanguageServerSpec, MANAGED_APP, ManagedApp, ManagedAppSpec,
    ManifestValidator, Plugin, PluginStateStore, REQUIREMENTS_ENRICHER, REQUIREMENTS_PROVIDER,
    ResolvedEditorAction, ResolvedLanguageServer, ResolvedWebSidebar, ResolvedWebTweak,
    SYNTAX_LANGUAGE, SyntaxLanguageSpec, TEXT_TRANSFORM, TextTransformContribution, WEB_SIDEBAR,
    WEB_TWEAK, WebSidebarContribution, WebTweakContribution,
    install_local_plugin as install_local_plugin_fs, load_catalog, local_plugin_directory,
    resolved_plugin_settings, uninstall_local_plugin as uninstall_local_fs, worker,
};
use gpui::Context;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    hash::{Hash, Hasher},
    path::Path,
};

pub struct PreloadedPluginHost {
    store: PluginStateStore,
    bundled: Vec<Plugin>,
    validator: ManifestValidator,
    catalog: Vec<Plugin>,
    settings: BTreeMap<String, String>,
    sessions: BTreeMap<String, BTreeMap<String, Value>>,
    disabled: HashSet<String>,
    approved_agent: HashSet<String>,
    errors: Vec<String>,
}

/// Opens the standalone plugin state SQLite store and scans plugins off the UI thread.
pub fn preload(
    bundled: Vec<Plugin>,
    validator: ManifestValidator,
) -> Result<PreloadedPluginHost, String> {
    let store = PluginStateStore::open_default()?;
    preload_with_store(store, bundled, validator)
}

pub fn preload_with_store(
    store: PluginStateStore,
    bundled: Vec<Plugin>,
    validator: ManifestValidator,
) -> Result<PreloadedPluginHost, String> {
    let (catalog, errors) = load_catalog(&bundled, validator.as_ref());
    let settings = store.plugin_settings()?;
    let sessions = store.plugin_sessions()?;
    let disabled = store.disabled_plugins()?;
    let approved_agent = store.approved_agent_plugins()?;
    Ok(PreloadedPluginHost {
        store,
        bundled,
        validator,
        catalog,
        settings,
        sessions,
        disabled,
        approved_agent,
        errors,
    })
}

/// Reactive owner of the installed plugin catalog, enable/disable flags, settings,
/// sessions, and pinned Agent tool approvals.
pub struct PluginHost {
    store: PluginStateStore,
    bundled: Vec<Plugin>,
    bundled_ids: Vec<String>,
    validator: ManifestValidator,
    catalog: Vec<Plugin>,
    settings: BTreeMap<String, String>,
    sessions: BTreeMap<String, BTreeMap<String, Value>>,
    disabled: HashSet<String>,
    approved_agent: HashSet<String>,
    errors: Vec<String>,
}

impl PluginHost {
    pub fn from_preloaded(preloaded: PreloadedPluginHost) -> Self {
        let bundled_ids = preloaded
            .bundled
            .iter()
            .map(|p| p.manifest.id.clone())
            .collect();
        Self {
            store: preloaded.store,
            bundled: preloaded.bundled,
            bundled_ids,
            validator: preloaded.validator,
            catalog: preloaded.catalog,
            settings: preloaded.settings,
            sessions: preloaded.sessions,
            disabled: preloaded.disabled,
            approved_agent: preloaded.approved_agent,
            errors: preloaded.errors,
        }
    }

    pub fn with_store(
        store: PluginStateStore,
        bundled: Vec<Plugin>,
        validator: ManifestValidator,
    ) -> Result<Self, String> {
        Ok(Self::from_preloaded(preload_with_store(
            store, bundled, validator,
        )?))
    }

    pub fn catalog(&self) -> &[Plugin] {
        &self.catalog
    }

    pub fn catalog_mut(&mut self) -> &mut Vec<Plugin> {
        &mut self.catalog
    }

    pub fn settings(&self) -> &BTreeMap<String, String> {
        &self.settings
    }

    pub fn sessions(&self) -> &BTreeMap<String, BTreeMap<String, Value>> {
        &self.sessions
    }

    pub fn disabled(&self) -> &HashSet<String> {
        &self.disabled
    }

    pub fn approved_agent(&self) -> &HashSet<String> {
        &self.approved_agent
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    pub fn bundled_ids(&self) -> &[String] {
        &self.bundled_ids
    }

    pub fn validator(&self) -> &ManifestValidator {
        &self.validator
    }

    pub fn is_bundled(&self, plugin: &Plugin) -> bool {
        plugin.origin.is_none()
            && self.bundled_ids.iter().any(|id| id == &plugin.manifest.id)
    }

    pub fn plugin_enabled(&self, plugin: &Plugin) -> bool {
        !self.disabled.contains(&plugin.family_identity())
    }

    pub fn enabled_catalog(&self) -> Vec<Plugin> {
        self.catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .cloned()
            .collect()
    }

    pub fn plugin_identity_disabled(&self, identity: &str) -> bool {
        self.disabled.contains(identity)
            || identity
                .rsplit_once("::")
                .is_some_and(|(family, _)| self.disabled.contains(family))
    }

    pub fn reload_catalog(&mut self, cx: &mut Context<Self>) {
        (self.catalog, self.errors) = load_catalog(&self.bundled, self.validator.as_ref());
        cx.notify();
    }

    pub fn push_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.errors.push(error);
        cx.notify();
    }

    pub fn set_plugin_enabled(
        &mut self,
        identity: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let family = self
            .catalog
            .iter()
            .find(|plugin| plugin.identity() == identity)
            .map(|plugin| plugin.family_identity())
            .ok_or("找不到插件")?;
        self.store.set_plugin_enabled(&family, enabled)?;
        if enabled {
            self.disabled.remove(&family);
        } else {
            self.disabled.insert(family);
        }
        cx.notify();
        Ok(())
    }

    pub fn set_plugin_setting(
        &mut self,
        key: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.store.set_plugin_setting(key, value)?;
        if value.trim().is_empty() {
            self.settings.remove(key);
        } else {
            self.settings.insert(key.to_owned(), value.to_owned());
        }
        cx.notify();
        Ok(())
    }

    pub fn set_plugin_session(
        &mut self,
        plugin_id: &str,
        cache_key: &str,
        value: Option<&Value>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.store.set_plugin_session(plugin_id, cache_key, value)?;
        let entry = self.sessions.entry(plugin_id.to_owned()).or_default();
        match value {
            Some(val) => {
                entry.insert(cache_key.to_owned(), val.clone());
            }
            None => {
                entry.remove(cache_key);
            }
        }
        cx.notify();
        Ok(())
    }

    pub fn set_agent_tool_approval(
        &mut self,
        fingerprint: String,
        approved: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.store
            .set_agent_plugin_approved(&fingerprint, approved)?;
        if approved {
            self.approved_agent.insert(fingerprint);
        } else {
            self.approved_agent.remove(&fingerprint);
        }
        cx.notify();
        Ok(())
    }

    pub fn install_local_plugin(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Result<Plugin, String> {
        let plugin = install_local_plugin_fs(path, &self.bundled_ids, self.validator.as_ref())?;
        self.reload_catalog(cx);
        Ok(plugin)
    }

    pub fn uninstall_local_plugin(
        &mut self,
        plugin_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        uninstall_local_fs(plugin_id)?;
        self.reload_catalog(cx);
        Ok(())
    }

    /// Lightweight fingerprint covering catalog, disabled set, approved agent tools, and settings.
    pub fn plugin_sync_fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.catalog.len().hash(&mut hasher);
        for plugin in &self.catalog {
            plugin.identity().hash(&mut hasher);
            plugin.manifest.version.hash(&mut hasher);
            plugin.source.len().hash(&mut hasher);
            plugin.manifest.contributions.len().hash(&mut hasher);
            for c in plugin
                .manifest
                .contributions
                .iter()
                .filter(|c| c.kind == MANAGED_APP)
            {
                c.title.hash(&mut hasher);
                c.data.hash(&mut hasher);
            }
        }
        let fold_set =
            |set: &HashSet<String>, hasher: &mut std::collections::hash_map::DefaultHasher| {
                let mut xor = 0u64;
                let mut sum = 0u64;
                for item in set {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    item.hash(&mut h);
                    let v = h.finish();
                    xor ^= v;
                    sum = sum.wrapping_add(v);
                }
                set.len().hash(hasher);
                xor.hash(hasher);
                sum.hash(hasher);
            };
        fold_set(&self.disabled, &mut hasher);
        fold_set(&self.approved_agent, &mut hasher);
        self.settings.len().hash(&mut hasher);
        for (k, v) in &self.settings {
            k.hash(&mut hasher);
            v.hash(&mut hasher);
        }
        hasher.finish()
    }

    fn approved_agent_tools(&self) -> impl Iterator<Item = (&Plugin, &Contribution, String)> {
        self.catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .filter(|plugin| {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .any(|c| c.kind == AGENT_TOOL)
            })
            .flat_map(move |plugin| {
                let fingerprint = Approval::for_plugin(plugin).fingerprint;
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .filter_map(move |contribution| {
                        (contribution.kind == AGENT_TOOL
                            && self.approved_agent.contains(&fingerprint))
                        .then(|| {
                            (
                                plugin,
                                contribution,
                                AgentTool::name(&contribution.id, &fingerprint),
                            )
                        })
                    })
            })
    }

    pub fn agent_plugin_tool_catalog(&self) -> Vec<Value> {
        self.approved_agent_tools()
            .filter_map(|(_, contribution, name)| {
                let tool = AgentTool::parse(contribution).ok()?;
                Some(json!({
                    "name": name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                    "annotations": {"readOnlyHint": true}
                }))
            })
            .collect()
    }

    pub fn prepare_agent_plugin_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<impl FnOnce() -> Result<Value, String> + Send + use<>, String> {
        let (plugin, contribution, _) = self
            .approved_agent_tools()
            .find(|(_, _, tool)| tool == name)
            .ok_or("Agent 插件工具已停用、撤销授权或更换版本")?;
        if !arguments.is_object() {
            return Err("Agent 插件工具参数必须为 JSON 对象".into());
        }
        let job = worker::Job {
            plugin: plugin.clone(),
            action_id: contribution.id.clone(),
            request: arguments,
            variables: Default::default(),
        };
        Ok(move || worker::isolated(&job, worker::MAX_OUTPUT))
    }

    pub fn requirements_provider_plugins(&self) -> Vec<(Plugin, BTreeMap<String, String>)> {
        self.catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .filter(|plugin| {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .any(|c| c.kind == REQUIREMENTS_PROVIDER)
            })
            .map(|plugin| {
                let settings = resolved_plugin_settings(plugin, &self.settings);
                (plugin.clone(), settings)
            })
            .collect()
    }

    pub fn requirements_enricher_plugins(
        &self,
    ) -> Vec<(Plugin, BTreeMap<String, String>, String)> {
        self.catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .filter_map(|plugin| {
                let contrib = plugin
                    .manifest
                    .contributions
                    .iter()
                    .find(|c| c.kind == REQUIREMENTS_ENRICHER)?;
                let settings = resolved_plugin_settings(plugin, &self.settings);
                Some((plugin.clone(), settings, contrib.hook.clone()))
            })
            .collect()
    }

    pub fn syntax_language_plugins(&self) -> Vec<gpui_glint::syntax::PluginSyntaxSpec> {
        let mut specs = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            if !plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == SYNTAX_LANGUAGE)
            {
                continue;
            }
            let plugin_dir = local_plugin_directory(plugin, &self.bundled_ids);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != SYNTAX_LANGUAGE {
                    continue;
                }
                if let Ok(parsed) = SyntaxLanguageSpec::parse(contribution)
                    && let Some(spec) = parsed.into_plugin_syntax_spec(plugin_dir.as_deref())
                {
                    specs.push(spec);
                }
            }
        }
        specs
    }

    pub fn language_server_plugins(&self) -> Vec<ResolvedLanguageServer> {
        let mut servers = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            if !plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == LANGUAGE_SERVER)
            {
                continue;
            }
            let plugin_dir = local_plugin_directory(plugin, &self.bundled_ids);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != LANGUAGE_SERVER {
                    continue;
                }
                if let Ok(parsed) = LanguageServerSpec::parse(contribution)
                    && let Some(resolved) = parsed.resolve(plugin_dir.as_deref())
                {
                    servers.push(resolved);
                }
            }
        }
        servers
    }

    pub fn text_transform_plugins(&self) -> Vec<gpui_glint::text_transform::TextTransformSpec> {
        let mut transforms = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            if !plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == TEXT_TRANSFORM)
            {
                continue;
            }
            let plugin_dir = local_plugin_directory(plugin, &self.bundled_ids);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != TEXT_TRANSFORM {
                    continue;
                }
                if let Ok(parsed) = TextTransformContribution::parse(contribution)
                    && let Some(resolved) = parsed.resolve(
                        &plugin.manifest.id,
                        contribution,
                        plugin_dir.as_deref(),
                    )
                {
                    transforms.push(resolved);
                }
            }
        }
        transforms
    }

    pub fn managed_app_plugins(&self) -> Vec<ManagedApp> {
        let mut apps = Vec::new();
        for plugin in self.catalog.iter().filter(|p| self.plugin_enabled(p)) {
            for c in &plugin.manifest.contributions {
                if c.kind == MANAGED_APP
                    && let Ok(spec) = ManagedAppSpec::parse(c)
                {
                    apps.push(ManagedApp {
                        winget: spec.winget,
                        title: c.title.clone(),
                        tool: spec.tool,
                        plugin_id: plugin.manifest.id.clone(),
                    });
                }
            }
        }
        apps
    }

    pub fn web_tweak_plugins(&self) -> Vec<ResolvedWebTweak> {
        let mut tweaks = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            if !plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == WEB_TWEAK)
            {
                continue;
            }
            let plugin_dir = local_plugin_directory(plugin, &self.bundled_ids);
            let settings = resolved_plugin_settings(plugin, &self.settings);
            let allowed_script_hosts: Vec<String> = plugin
                .manifest
                .capabilities
                .iter()
                .filter_map(|cap| {
                    if cap == "web.tweak.script" {
                        Some("*".to_owned())
                    } else {
                        cap.strip_prefix("web.tweak.script:").map(str::to_owned)
                    }
                })
                .collect();
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != WEB_TWEAK {
                    continue;
                }
                if let Ok(parsed) = WebTweakContribution::parse(contribution)
                    && let Some(resolved) = parsed.resolve(
                        &plugin.manifest.id,
                        contribution,
                        plugin_dir.as_deref(),
                        settings.clone(),
                        allowed_script_hosts.clone(),
                    )
                {
                    tweaks.push(resolved);
                }
            }
        }
        tweaks
    }

    /// Returns resolved `editor.action` entries from all enabled plugins.
    pub fn editor_action_plugins(&self) -> Vec<ResolvedEditorAction> {
        let mut actions = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != EDITOR_ACTION {
                    continue;
                }
                if let Ok(parsed) = EditorActionContribution::parse(contribution) {
                    actions.push(parsed.resolve(&plugin.manifest.id, contribution));
                }
            }
        }
        actions
    }

    /// Returns resolved `web.sidebar` panels from all enabled plugins.
    pub fn web_sidebar_plugins(&self) -> Vec<ResolvedWebSidebar> {
        let mut sidebars = Vec::new();
        for plugin in &self.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != WEB_SIDEBAR {
                    continue;
                }
                if let Ok(parsed) = WebSidebarContribution::parse(contribution) {
                    sidebars.push(parsed.resolve(&plugin.manifest.id, contribution));
                }
            }
        }
        sidebars
    }
}
