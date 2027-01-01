use crate::{
    discovery::DiscoveredProvider,
    provider::{Config, Kind},
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub struct ProviderCatalog {
    pub providers: Vec<Config>,
    pub active: Option<Uuid>,
    pub active_model: String,
    #[serde(default)]
    pub terminal_provider: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_external_agent: Option<String>,
    #[serde(default)]
    pub terminal_model: String,
}

fn discovered_config(found: &DiscoveredProvider) -> Config {
    let mut config = found.config.clone();
    config.discovery_id = Some(found.id.to_owned());
    config
}

pub(crate) fn external_selection(agent: &str, model: &str) -> String {
    format!("external:{}", serde_json::json!([agent, model]))
}

pub(crate) enum TextModel {
    Builtin(Config),
    External(String, crate::external_agent::ExternalAgentConfig, Option<String>),
}

impl TextModel {
    pub(crate) fn external(
        agents: &crate::external_agent::ExternalAgentCatalog,
        id: String,
        model: Option<String>,
        explicit: bool,
    ) -> Result<Self, String> {
        let config = agents.get_enabled(&id)
            .ok_or_else(|| format!("外部代理 {id} 不可用，请重新选择模型"))?;
        let model = model.filter(|m| !m.is_empty());
        if explicit && let Some(selected) = &model
            && !config.models.iter().any(|m| &m.id == selected)
        {
            return Err(format!("{id} 的模型 {selected} 已不可用，请重新选择"));
        }
        Ok(Self::External(id, config.clone(), model.or_else(|| config.default_model.clone())))
    }
}

impl ProviderCatalog {
    pub(crate) fn select_terminal(
        &mut self,
        value: &str,
        agents: &crate::external_agent::ExternalAgentCatalog,
    ) -> Result<(), String> {
        if value.is_empty() {
            return self.set_terminal_model(None, String::new());
        }
        if let Some(data) = value.strip_prefix("external:") {
            let (agent, model): (String, String) =
                serde_json::from_str(data).map_err(|_| "无效的外部模型")?;
            let config = agents.get_enabled(&agent).ok_or("外部代理不可用")?;
            if !model.is_empty() && !config.models.iter().any(|m| m.id == model) {
                return Err("外部模型不可用".into());
            }
            self.terminal_provider = None;
            self.terminal_external_agent = Some(agent);
            self.terminal_model = model;
            return Ok(());
        }
        let (id, model) = value.split_once(':').ok_or("无效的模型配置")?;
        self.set_terminal_model(
            Some(Uuid::parse_str(id).map_err(|_| "无效的供应商标识")?),
            model.to_owned(),
        )
    }

    pub fn load(path: &Path, discovered: &[DiscoveredProvider]) -> Result<Self, String> {
        let stored = crate::database::load_catalog(path)?;
        let importing = stored.is_none();
        let mut catalog = if let Some(value) = stored {
            serde_json::from_value(value).map_err(|error| format!("供应商数据库损坏：{error}"))?
        } else if path.exists() {
            let mut value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(path).map_err(|_| "无法读取供应商列表")?)
                    .map_err(|_| "供应商列表损坏，请检查 providers.json")?;
            if let Some(providers) = value["providers"].as_array_mut() {
                for provider in providers {
                    Config::migrate(provider);
                }
            }
            serde_json::from_value(value).map_err(|_| "供应商列表损坏，请检查 providers.json")?
        } else if path.with_file_name("provider.json").exists() {
            let provider = Config::load(&path.with_file_name("provider.json"))?;
            Self {
                active: provider.enabled.then_some(provider.id),
                active_model: provider.model.clone(),
                providers: vec![provider],
                terminal_external_agent: None,
                terminal_provider: None,
                terminal_model: String::new(),
            }
        } else {
            let providers: Vec<_> = discovered.iter().map(discovered_config).collect();
            let active = providers.first().map(|provider| provider.id);
            let active_model = providers
                .first()
                .map(|provider| provider.model.clone())
                .unwrap_or_default();
            Self {
                providers,
                terminal_external_agent: None,
                active,
                active_model,
                terminal_provider: None,
                terminal_model: String::new(),
            }
        };
        for found in discovered {
            if !catalog.providers.iter().any(|provider| {
                provider.discovery_id.as_deref() == Some(found.id)
                    || (provider.kind == found.config.kind
                        && provider.base_url == found.config.base_url)
            }) {
                catalog.providers.push(discovered_config(found));
            }
        }
        for provider in &mut catalog.providers {
            provider.credential_store = Some(path.to_path_buf());
            normalize_models(provider);
        }
        if catalog
            .active
            .is_some_and(|id| !catalog.providers.iter().any(|provider| provider.id == id))
        {
            catalog.active = None;
        }
        if let Some(active) = catalog.active {
            let provider = catalog
                .providers
                .iter()
                .find(|provider| provider.id == active)
                .unwrap();
            if !provider.models.contains(&catalog.active_model) {
                catalog.active_model = provider.model.clone();
            }
        }
        if catalog
            .terminal_provider
            .is_some_and(|id| !catalog.providers.iter().any(|provider| provider.id == id))
        {
            catalog.terminal_provider = None;
            catalog.terminal_model.clear();
        }
        if let Some(terminal_id) = catalog.terminal_provider {
            let provider = catalog
                .providers
                .iter()
                .find(|provider| provider.id == terminal_id)
                .unwrap();
            if !provider.models.contains(&catalog.terminal_model)
                && !(provider.kind == Kind::ChatGpt && catalog.terminal_model.is_empty())
            {
                catalog.terminal_model = provider.model.clone();
            }
        }
        if importing {
            catalog.save(path)?;
        }
        Ok(catalog)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::database::save_catalog(path, self)
    }

    pub fn current(&self) -> Config {
        if let Some(mut provider) = self
            .providers
            .iter()
            .find(|provider| Some(provider.id) == self.active)
            .cloned()
        {
            provider.model = self.active_model.clone();
            provider
        } else {
            Config::default()
        }
    }

    /// Provider/model used by terminal AI command translation.
    /// Falls back to the active chat built-in provider when not explicitly set.
    pub fn terminal_current(&self) -> Config {
        if let Some(id) = self.terminal_provider {
            if let Some(mut provider) = self
                .providers
                .iter()
                .find(|provider| provider.id == id && provider.enabled)
                .cloned()
            {
                provider.model = self.terminal_model.clone();
                return provider;
            }
        }
        self.current()
    }

    pub fn terminal_selection_value(&self) -> String {
        if let Some(agent) = &self.terminal_external_agent {
            return external_selection(agent, &self.terminal_model);
        }
        if let Some(id) = self.terminal_provider {
            if self
                .providers
                .iter()
                .any(|provider| provider.id == id && provider.enabled)
            {
                return format!("{id}:{}", self.terminal_model);
            }
        }
        String::new()
    }

    pub fn set_terminal_model(&mut self, id: Option<Uuid>, model: String) -> Result<(), String> {
        let Some(id) = id else {
            self.terminal_provider = None;
            self.terminal_external_agent = None;
            self.terminal_model.clear();
            return Ok(());
        };
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.id == id)
            .ok_or("供应商不存在")?;
        if !provider.enabled {
            return Err("请先启用该供应商".into());
        }
        if !provider.models.contains(&model)
            && !(provider.kind == Kind::ChatGpt && model.is_empty())
        {
            return Err("请先在供应商中添加该模型".into());
        }
        let mut selected = provider.clone();
        selected.model = model.clone();
        selected.validate()?;
        self.terminal_external_agent = None;
        self.terminal_provider = Some(id);
        self.terminal_model = model;
        Ok(())
    }

    pub fn upsert(&mut self, mut config: Config) {
        normalize_models(&mut config);
        if let Some(existing) = self
            .providers
            .iter_mut()
            .find(|provider| provider.id == config.id)
        {
            *existing = config;
        } else {
            self.providers.push(config);
        }
    }

    /// 移除供应商。删掉的是当前使用的，就换到另一个启用中的供应商。
    pub fn remove(&mut self, id: Uuid) -> Option<Config> {
        let index = self
            .providers
            .iter()
            .position(|provider| provider.id == id)?;
        let removed = self.providers.remove(index);
        if self.terminal_provider == Some(id) {
            self.terminal_provider = None;
            self.terminal_model.clear();
        }
        if self.active == Some(id) {
            match self
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| (provider.id, provider.model.clone()))
            {
                Some((id, model)) => {
                    self.active = Some(id);
                    self.active_model = model;
                }
                None => {
                    self.active = None;
                    self.active_model.clear();
                }
            }
        }
        Some(removed)
    }

    pub fn activate(&mut self, id: Uuid, model: String) -> Result<(), String> {
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.id == id)
            .ok_or("供应商不存在")?;
        if !provider.enabled {
            return Err("请先保存供应商配置".into());
        }
        if !provider.models.contains(&model)
            && !(provider.kind == Kind::ChatGpt && model.is_empty())
        {
            return Err("请先在供应商中添加该模型".into());
        }
        let mut selected = provider.clone();
        selected.model = model.clone();
        selected.validate()?;
        self.active = Some(id);
        self.active_model = model;
        Ok(())
    }
}

pub fn normalize_models(provider: &mut Config) {
    let mut unique = Vec::new();
    for model in &provider.models {
        let model = model.trim();
        if !model.is_empty() && !unique.iter().any(|item| item == model) {
            unique.push(model.to_owned());
        }
    }
    if !provider.model.trim().is_empty() && !unique.contains(&provider.model) {
        unique.insert(0, provider.model.clone());
    }
    if provider.model.is_empty() && !unique.is_empty() {
        provider.model = unique[0].clone();
    }
    provider.models = unique;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::DiscoveryRegistry;

    #[test]
    fn several_providers_and_models_survive_restart_with_selection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("providers.json");
        let mut catalog = ProviderCatalog::load(&path, &[]).unwrap();
        let a = Config {
            enabled: true,
            name: "A".into(),
            model: "small".into(),
            models: vec!["small".into(), "large".into()],
            ..Config::default()
        };
        let b = Config {
            enabled: true,
            name: "B".into(),
            model: "other".into(),
            models: vec!["other".into()],
            ..Config::default()
        };
        let a_id = a.id;
        catalog.upsert(a);
        catalog.upsert(b);
        catalog.activate(a_id, "large".into()).unwrap();
        catalog.save(&path).unwrap();
        let loaded = ProviderCatalog::load(&path, &[]).unwrap();
        assert_eq!(loaded.providers.len(), 2);
        assert_eq!(loaded.current().model, "large");
        assert_eq!(loaded.providers[0].model, "small");
        assert!(loaded.clone().activate(a_id, "unknown".into()).is_err());
    }

    #[test]
    fn legacy_config_migrates_and_detection_does_not_duplicate_or_reactivate() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("providers.json");
        let found = DiscoveryRegistry::default().discover_with(&|_: &str| true);
        let mut legacy = found[0].config.clone();
        legacy.enabled = false;
        legacy.save(&path.with_file_name("provider.json")).unwrap();
        let catalog = ProviderCatalog::load(&path, &found).unwrap();
        assert_eq!(catalog.providers.len(), 1);
        assert!(catalog.active.is_none());
        assert_eq!(catalog.providers[0].models, [legacy.model]);
    }
}
