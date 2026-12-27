use crate::{
    Workbench,
    plugins::{self, AGENT_TOOL, AgentTool},
};
use gpui::Context;
use gpui_glint::plugins::{Approval, Contribution, Plugin};
use serde_json::{Value, json};

impl Workbench {
    fn approved_agent_tools(&self) -> impl Iterator<Item = (&Plugin, &Contribution, String)> {
        self.plugins
            .catalog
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
                            && self.plugins.approved_agent.contains(&fingerprint))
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

    /// Returns a lightweight, allocation-free fingerprint covering plugin catalog,
    /// enabled/disabled state, approved agent tool fingerprints, and plugin settings.
    pub fn plugin_sync_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.plugins.catalog.len().hash(&mut hasher);
        for plugin in &self.plugins.catalog {
            plugin.identity().hash(&mut hasher);
            plugin.manifest.version.hash(&mut hasher);
            plugin.source.len().hash(&mut hasher);
            plugin.manifest.contributions.len().hash(&mut hasher);
            for c in plugin.manifest.contributions.iter().filter(|c| c.kind == plugins::MANAGED_APP) {
                c.title.hash(&mut hasher);
                c.data.hash(&mut hasher);
            }
        }
        let fold_set = |set: &std::collections::HashSet<String>, hasher: &mut std::collections::hash_map::DefaultHasher| {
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
        fold_set(&self.plugins.disabled, &mut hasher);
        fold_set(&self.plugins.approved_agent, &mut hasher);
        self.plugins.action_settings.len().hash(&mut hasher);
        for (k, v) in &self.plugins.action_settings {
            k.hash(&mut hasher);
            v.hash(&mut hasher);
        }
        hasher.finish()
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

    /// Returns enabled plugins declaring `requirements.provider` with their resolved `plugin.setting` values.
    pub fn requirements_provider_plugins(
        &self,
    ) -> Vec<(Plugin, std::collections::BTreeMap<String, String>)> {
        self.plugins
            .catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .filter(|plugin| {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .any(|c| c.kind == plugins::REQUIREMENTS_PROVIDER)
            })
            .map(|plugin| {
                let settings =
                    plugins::resolved_plugin_settings(plugin, &self.plugins.action_settings);
                (plugin.clone(), settings)
            })
            .collect()
    }

    /// Returns enabled plugins declaring `requirements.enricher` with their resolved `plugin.setting` values and hook name.
    pub fn requirements_enricher_plugins(
        &self,
    ) -> Vec<(Plugin, std::collections::BTreeMap<String, String>, String)> {
        self.plugins
            .catalog
            .iter()
            .filter(|plugin| self.plugin_enabled(plugin))
            .filter_map(|plugin| {
                let contrib = plugin
                    .manifest
                    .contributions
                    .iter()
                    .find(|c| c.kind == plugins::REQUIREMENTS_ENRICHER)?;
                let settings =
                    plugins::resolved_plugin_settings(plugin, &self.plugins.action_settings);
                Some((plugin.clone(), settings, contrib.hook.clone()))
            })
            .collect()
    }

    /// Returns syntax highlighting language specs from all enabled plugins.
    pub fn syntax_language_plugins(&self) -> Vec<gpui_glint::syntax::PluginSyntaxSpec> {
        let mut specs = Vec::new();
        for plugin in &self.plugins.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            let has_syntax = plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == plugins::SYNTAX_LANGUAGE);
            if !has_syntax {
                continue;
            }
            let plugin_dir = plugins::local_plugin_directory(plugin);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != plugins::SYNTAX_LANGUAGE {
                    continue;
                }
                if let Ok(parsed) = plugins::SyntaxLanguageSpec::parse(contribution)
                    && let Some(spec) = parsed.into_plugin_syntax_spec(plugin_dir.as_deref())
                {
                    specs.push(spec);
                }
            }
        }
        specs
    }

    /// Returns resolved language server / formatter entries from all enabled plugins.
    pub fn language_server_plugins(&self) -> Vec<plugins::ResolvedLanguageServer> {
        let mut servers = Vec::new();
        for plugin in &self.plugins.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            let has_lsp = plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == plugins::LANGUAGE_SERVER);
            if !has_lsp {
                continue;
            }
            let plugin_dir = plugins::local_plugin_directory(plugin);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != plugins::LANGUAGE_SERVER {
                    continue;
                }
                if let Ok(parsed) = plugins::LanguageServerSpec::parse(contribution)
                    && let Some(resolved) = parsed.resolve(plugin_dir.as_deref())
                {
                    servers.push(resolved);
                }
            }
        }
        servers
    }

    /// Returns resolved text transform (map) entries from all enabled plugins.
    pub fn text_transform_plugins(&self) -> Vec<gpui_glint::text_transform::TextTransformSpec> {
        let mut transforms = Vec::new();
        for plugin in &self.plugins.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            let has_transform = plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == plugins::TEXT_TRANSFORM);
            if !has_transform {
                continue;
            }
            let plugin_dir = plugins::local_plugin_directory(plugin);
            for contribution in &plugin.manifest.contributions {
                if contribution.kind != plugins::TEXT_TRANSFORM {
                    continue;
                }
                if let Ok(parsed) = plugins::TextTransformContribution::parse(contribution)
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

    pub fn managed_app_plugins(&self) -> Vec<plugins::ManagedApp> {
        let mut apps = Vec::new();
        for plugin in self.plugins.catalog.iter().filter(|p| self.plugin_enabled(p)) {
            for c in &plugin.manifest.contributions {
                if c.kind == plugins::MANAGED_APP && let Ok(spec) = plugins::ManagedAppSpec::parse(c) {
                    apps.push(plugins::ManagedApp {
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

    /// Returns resolved `web.tweak` entries from all enabled plugins.
    pub fn web_tweak_plugins(&self) -> Vec<plugins::ResolvedWebTweak> {
        let mut tweaks = Vec::new();
        for plugin in &self.plugins.catalog {
            if !self.plugin_enabled(plugin) {
                continue;
            }
            let has_tweak = plugin
                .manifest
                .contributions
                .iter()
                .any(|c| c.kind == plugins::WEB_TWEAK);
            if !has_tweak {
                continue;
            }
            let plugin_dir = plugins::local_plugin_directory(plugin);
            let settings = plugins::resolved_plugin_settings(plugin, &self.plugins.action_settings);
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
                if contribution.kind != plugins::WEB_TWEAK {
                    continue;
                }
                if let Ok(parsed) = plugins::WebTweakContribution::parse(contribution)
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

    /// Resolve against current permissions on the UI thread, then run the owned job off-thread.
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
        let job = plugins::Job {
            plugin: plugin.clone(),
            action_id: contribution.id.clone(),
            request: arguments,
            variables: Default::default(),
        };
        Ok(move || plugins::isolated(&job))
    }

    pub(crate) fn set_agent_tool_approval(
        &mut self,
        fingerprint: String,
        approved: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.workspace
            .storage
            .set_agent_plugin_approved(&fingerprint, approved)?;
        if approved {
            self.plugins.approved_agent.insert(fingerprint);
        } else {
            self.plugins.approved_agent.remove(&fingerprint);
        }
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    #[gpui::test]
    fn agent_tool_approval_is_pinned_and_revocable(cx: &mut gpui::TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        let plugin = Plugin::from_source(
            r#"{
                "id": "org.test.agent", "name": "Example", "version": "1.0.0",
                "api_version": 1, "entry": "main.js", "hooks": ["agent.echo"],
                "contributions": [{
                    "kind": "agent.tool", "id": "echo", "title": "Echo", "hook": "agent.echo",
                    "data": {"description": "Echo the argument", "inputSchema": {"type": "object"}}
                }]
            }"#,
            "glint.on('agent.echo', args => ({ echo: args.text }));",
        )
        .unwrap();
        let fingerprint = Approval::for_plugin(&plugin).fingerprint;
        let host = cx.new(|cx| {
            let store =
                crate::storage::Store::open(&data.path().join("workspace.sqlite3")).unwrap();
            Workbench::with_store(store, cx)
        });
        host.update(cx, |host, cx| {
            host.plugins.catalog = vec![plugin.clone()];
            assert!(host.agent_plugin_tool_catalog().is_empty());
            host.set_agent_tool_approval(fingerprint.clone(), true, cx)
                .unwrap();

            let tools = host.agent_plugin_tool_catalog();
            let name = tools[0]["name"].as_str().unwrap();
            assert!(
                host.prepare_agent_plugin_tool(name, json!({"text": "hello"}))
                    .is_ok()
            );
            assert!(
                host.prepare_agent_plugin_tool(name, json!(["hello"]))
                    .is_err()
            );
            assert_eq!(
                plugins::run_job(plugins::Job {
                    plugin: plugin.clone(),
                    action_id: "echo".into(),
                    request: json!({"text": "hello"}),
                    variables: Default::default(),
                })
                .unwrap(),
                json!({"echo": "hello"})
            );

            host.plugins.catalog[0].source.push_str("\n// changed");
            assert!(host.agent_plugin_tool_catalog().is_empty());
            assert!(host.prepare_agent_plugin_tool(name, json!({})).is_err());
            host.plugins.catalog[0] = plugin;
            host.set_agent_tool_approval(fingerprint, false, cx)
                .unwrap();
            assert!(host.agent_plugin_tool_catalog().is_empty());
        });
    }

    #[gpui::test]
    fn plugin_sync_fingerprint_tracks_mutations_and_restores(cx: &mut gpui::TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| {
            let store =
                crate::storage::Store::open(&data.path().join("workspace.sqlite3")).unwrap();
            Workbench::with_store(store, cx)
        });
        host.update(cx, |host, _| {
            let initial = host.plugin_sync_fingerprint();
            assert_eq!(initial, host.plugin_sync_fingerprint());

            host.plugins.disabled.insert("org.test.disabled".into());
            let with_disabled = host.plugin_sync_fingerprint();
            assert_ne!(initial, with_disabled);
            host.plugins.disabled.remove("org.test.disabled");
            assert_eq!(initial, host.plugin_sync_fingerprint());

            host.plugins.approved_agent.insert("fp-123".into());
            let with_approved = host.plugin_sync_fingerprint();
            assert_ne!(initial, with_approved);
            host.plugins.approved_agent.remove("fp-123");
            assert_eq!(initial, host.plugin_sync_fingerprint());

            host.plugins
                .action_settings
                .insert("org.test::key".into(), "value".into());
            let with_setting = host.plugin_sync_fingerprint();
            assert_ne!(initial, with_setting);
            host.plugins.action_settings.remove("org.test::key");
            assert_eq!(initial, host.plugin_sync_fingerprint());
        });
    }
}
