//! API-workbench adapter. All HTTP/environment policy stays outside glint-plugin.
use gpui_glint::plugins::{HostRegistry, Limits, Plugin, PluginError, PluginRuntime};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const HOOK: &str = "request.before-send";
pub const EVENT_DECODE: &str = "websocket.message.decode";
pub const OAUTH_PRESET: &str = "oauth.preset";
/// Response header right-click actions: a declarative match for the menu, one isolated hook per click.
pub const HEADER_ACTION: &str = "response.header.action";
pub const HEADER_READ: &str = "response.read";
/// Declarative two-step presigned file upload: local file metadata + host-managed PUT/POST upload.
pub const PRESIGNED_UPLOAD: &str = "request.presigned-upload";
/// Sandboxed collection importer plugin (e.g. Postman v2.x -> Glint collection).
pub const COLLECTION_IMPORT: &str = "collection.import";

pub use glint_plugin_host::{
    AGENT_TOOL, REQUIREMENTS_ENRICHER, REQUIREMENTS_PROVIDER, WEB_TWEAK, resolved_plugin_settings,
};
#[cfg(test)]
pub use glint_plugin_host::{
    LanguageServerSpec, SyntaxLanguageSpec, plugin_setting_configs,
};

mod header_actions;
#[cfg(test)]
mod tests;
mod worker;

pub use header_actions::*;
pub use worker::*;

#[cfg(test)]
pub const BUNDLED_PLUGIN_IDS: [&str; 7] = [
    "com.wps.kso1",
    "com.wps.wps2",
    "com.wps.oauth",
    "com.feishu.oauth",
    "com.wps.event-decrypt",
    "com.glint.response-headers",
    "com.glint.postman-import",
];

#[cfg(test)]
pub fn bundled_plugin_ids() -> Vec<String> {
    BUNDLED_PLUGIN_IDS.iter().map(|id| (*id).to_owned()).collect()
}

pub fn bundled_plugins() -> Vec<Plugin> {
    vec![
        Plugin::from_source(
            include_str!("../../plugins/wps-kso1/glint-plugin.json"),
            include_str!("../../plugins/wps-kso1/main.js"),
        )
        .expect("valid bundled plugin"),
        Plugin::from_source(
            include_str!("../../plugins/wps-oauth/glint-plugin.json"),
            include_str!("../../plugins/wps-oauth/main.js"),
        )
        .expect("valid bundled OAuth plugin"),
        Plugin::from_source(
            include_str!("../../plugins/feishu-oauth/glint-plugin.json"),
            include_str!("../../plugins/feishu-oauth/main.js"),
        )
        .expect("valid bundled Feishu OAuth plugin"),
        Plugin::from_source(
            include_str!("../../plugins/wps-event-decrypt/glint-plugin.json"),
            include_str!("../../plugins/wps-event-decrypt/main.js"),
        )
        .expect("valid bundled event decoder"),
        Plugin::from_source(
            include_str!("../../plugins/wps2/glint-plugin.json"),
            include_str!("../../plugins/wps2/main.js"),
        )
        .expect("valid bundled WPS-2 plugin"),
        Plugin::from_source(
            include_str!("../../plugins/response-headers/glint-plugin.json"),
            include_str!("../../plugins/response-headers/main.js"),
        )
        .expect("valid bundled response header actions"),
        Plugin::from_source(
            include_str!("../../plugins/postman-import/glint-plugin.json"),
            include_str!("../../plugins/postman-import/main.js"),
        )
        .expect("valid bundled Postman importer"),
    ]
}

pub fn registry_store() -> Result<glint_plugin_registry::PluginStore, String> {
    glint_plugin_host::registry_store()
}

#[cfg(test)]
pub fn catalog() -> (Vec<Plugin>, Vec<String>) {
    glint_plugin_host::load_catalog(&bundled_plugins(), &validate_manifest)
}

fn validate(plugin: &Plugin) -> Result<(), PluginError> {
    validate_manifest(&plugin.manifest)
}

pub fn validate_manifest(manifest: &gpui_glint::plugins::Manifest) -> Result<(), PluginError> {
    manifest.validate()?;
    let actions =
        manifest.contributions.iter().any(|c| c.kind == HOOK) || manifest.contributions.is_empty();
    let events = manifest
        .contributions
        .iter()
        .any(|c| c.kind == EVENT_DECODE);
    let agent_tools = manifest.contributions.iter().any(|c| c.kind == AGENT_TOOL);
    let header_actions = manifest
        .contributions
        .iter()
        .any(|c| c.kind == HEADER_ACTION);
    let collection_imports = manifest
        .contributions
        .iter()
        .any(|c| c.kind == COLLECTION_IMPORT);
    let req_providers = manifest
        .contributions
        .iter()
        .any(|c| c.kind == REQUIREMENTS_PROVIDER);
    let req_enrichers = manifest
        .contributions
        .iter()
        .any(|c| c.kind == REQUIREMENTS_ENRICHER);
    let web_tweaks = manifest.contributions.iter().any(|c| c.kind == WEB_TWEAK);
    if (events && !manifest.capabilities.contains("event.read"))
        || (actions && !manifest.capabilities.contains("request.read"))
        || (header_actions && !manifest.capabilities.contains(HEADER_READ))
        || (collection_imports && !manifest.capabilities.contains(COLLECTION_IMPORT))
        || (manifest.contributions.is_empty() && manifest.hooks != BTreeSet::from([HOOK.into()]))
        || (!actions
            && !events
            && !header_actions
            && !collection_imports
            && !req_providers
            && !req_enrichers
            && !web_tweaks
            && ((!agent_tools && !manifest.hooks.is_empty()) || !manifest.capabilities.is_empty()))
    {
        return Err(PluginError("Unsupported API plugin extension".into()));
    }
    for contribution in &manifest.contributions {
        if let Some(res) = glint_plugin_host::validate_universal_contribution(manifest, contribution)
        {
            res?;
            continue;
        }
        match contribution.kind.as_str() {
            HOOK | EVENT_DECODE if !contribution.hook.is_empty() && contribution.data.is_none() => {
            }
            HEADER_ACTION => {
                HeaderMatch::parse(contribution)?;
            }
            OAUTH_PRESET if contribution.hook.is_empty() => {
                let preset: OAuthPreset = serde_json::from_value(
                    contribution
                        .data
                        .clone()
                        .ok_or_else(|| PluginError("Missing OAuth preset configuration".into()))?,
                )
                .map_err(|_| PluginError("Invalid OAuth preset configuration".into()))?;
                preset
                    .config()
                    .map_err(|_| PluginError("Invalid OAuth preset configuration".into()))?;
            }
            PRESIGNED_UPLOAD => {
                super::presigned_upload::PresignedUploadSpec::parse(contribution)?;
            }
            COLLECTION_IMPORT => {
                super::collection_import::CollectionImportSpec::parse(contribution)?;
            }
            _ => return Err(PluginError("Unsupported API plugin contribution".into())),
        }
    }
    for c in &manifest.capabilities {
        if glint_plugin_host::is_universal_capability(c)
            || matches!(
                c.as_str(),
                "request.read" | "event.read" | HEADER_READ | COLLECTION_IMPORT
            )
        {
            continue;
        }
        if let Some(name) = c.strip_prefix("request.header.") {
            if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
                && name == name.to_ascii_lowercase()
                && !matches!(
                    name,
                    "host" | "content-length" | "transfer-encoding" | "connection"
                )
            {
                continue;
            }
        }
        return Err(PluginError("Unsupported plugin permission".into()));
    }
    Ok(())
}

fn action_hook<'a>(plugin: &'a Plugin, action_id: &str) -> Result<&'a str, String> {
    if action_id.is_empty() && plugin.manifest.hooks.contains(HOOK) {
        return Ok(HOOK);
    }
    plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == action_id && c.kind == HOOK)
        .map(|c| c.hook.as_str())
        .ok_or("前置动作不可用".into())
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OAuthPreset {
    pub authorization_url: String,
    pub token_url: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default = "pkce_default")]
    pub pkce: bool,
    #[serde(default)]
    pub basic_auth: bool,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub manual_callback: bool,
    #[serde(default)]
    pub rolling_refresh_expiry: bool,
}
fn pkce_default() -> bool {
    true
}
impl OAuthPreset {
    pub fn config(&self) -> Result<super::oauth::Config, String> {
        let mut config = super::oauth::Config {
            authorization_url: self.authorization_url.clone(),
            token_url: self.token_url.clone(),
            scope: self.scope.clone(),
            pkce: self.pkce,
            basic_auth: self.basic_auth,
            manual_callback: self.manual_callback,
            rolling_refresh_expiry: self.rolling_refresh_expiry,
            ..Default::default()
        };
        if let Some(redirect) = &self.redirect_uri {
            config.redirect_uri = redirect.clone();
        }
        config.client_id = "preset-validation".into();
        config.validate()?;
        config.client_id.clear();
        Ok(config)
    }
}

#[derive(Clone, PartialEq)]
pub struct PresetEntry {
    pub key: String,
    pub title: String,
    pub preset: OAuthPreset,
}

pub fn oauth_presets(catalog: &[Plugin]) -> Vec<PresetEntry> {
    let mut result = vec![];
    for plugin in catalog {
        if catalog.iter().any(|other| {
            other.family_identity() == plugin.family_identity()
                && semver::Version::parse(&other.manifest.version).ok()
                    > semver::Version::parse(&plugin.manifest.version).ok()
        }) {
            continue;
        }
        if validate(plugin).is_err() {
            continue;
        }
        for contribution in plugin
            .manifest
            .contributions
            .iter()
            .filter(|c| c.kind == OAUTH_PRESET)
        {
            if let Some(preset) = contribution
                .data
                .clone()
                .and_then(|data| serde_json::from_value(data).ok())
            {
                result.push(PresetEntry {
                    key: format!("{}::{}", plugin.identity(), contribution.id),
                    title: contribution.title.clone(),
                    preset,
                });
            }
        }
    }
    result
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresignedUploadEntry {
    pub key: String,
    pub title: String,
    pub spec: super::presigned_upload::PresignedUploadSpec,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresignedUploadConfig {
    pub identity: String,
    pub action_id: String,
    pub title: String,
    pub spec: super::presigned_upload::PresignedUploadSpec,
}

pub fn presigned_upload_configs(plugin: &Plugin) -> Vec<PresignedUploadConfig> {
    let identity = plugin.identity();
    plugin
        .manifest
        .contributions
        .iter()
        .filter(|c| c.kind == PRESIGNED_UPLOAD)
        .filter_map(|c| {
            let spec = super::presigned_upload::PresignedUploadSpec::parse(c).ok()?;
            Some(PresignedUploadConfig {
                identity: identity.clone(),
                action_id: c.id.clone(),
                title: c.title.clone(),
                spec,
            })
        })
        .collect()
}

pub fn presigned_uploads(
    catalog: &[Plugin],
    disabled: &std::collections::HashSet<String>,
    settings: &BTreeMap<String, String>,
) -> Vec<PresignedUploadEntry> {
    let mut result = vec![];
    let is_disabled = |plugin: &Plugin| {
        disabled.contains(&plugin.identity()) || disabled.contains(&plugin.family_identity())
    };
    for plugin in catalog {
        if is_disabled(plugin) {
            continue;
        }
        if catalog.iter().any(|other| {
            !is_disabled(other)
                && other.family_identity() == plugin.family_identity()
                && semver::Version::parse(&other.manifest.version).ok()
                    > semver::Version::parse(&plugin.manifest.version).ok()
        }) {
            continue;
        }
        if validate(plugin).is_err() {
            continue;
        }
        let identity = plugin.identity();
        for contribution in plugin
            .manifest
            .contributions
            .iter()
            .filter(|c| c.kind == PRESIGNED_UPLOAD)
        {
            if let Ok(spec) = super::presigned_upload::PresignedUploadSpec::parse(contribution) {
                let effective = spec.with_settings(&identity, &contribution.id, settings);
                result.push(PresignedUploadEntry {
                    key: format!("{identity}::{}", contribution.id),
                    title: contribution.title.clone(),
                    spec: effective,
                });
            }
        }
    }
    result
}

#[derive(Clone, Debug)]
pub struct CollectionImportEntry {
    pub key: String,
    pub action_id: String,
    pub title: String,
    pub plugin: Plugin,
    pub spec: super::collection_import::CollectionImportSpec,
}

pub fn collection_importers(
    catalog: &[Plugin],
    disabled: &std::collections::HashSet<String>,
) -> Vec<CollectionImportEntry> {
    let mut result = vec![];
    let is_disabled = |plugin: &Plugin| {
        disabled.contains(&plugin.identity()) || disabled.contains(&plugin.family_identity())
    };
    for plugin in catalog {
        if is_disabled(plugin) {
            continue;
        }
        if catalog.iter().any(|other| {
            !is_disabled(other)
                && other.family_identity() == plugin.family_identity()
                && semver::Version::parse(&other.manifest.version).ok()
                    > semver::Version::parse(&plugin.manifest.version).ok()
        }) {
            continue;
        }
        if validate(plugin).is_err() {
            continue;
        }
        let identity = plugin.identity();
        for contribution in plugin
            .manifest
            .contributions
            .iter()
            .filter(|c| c.kind == COLLECTION_IMPORT)
        {
            if let Ok(spec) = super::collection_import::CollectionImportSpec::parse(contribution) {
                result.push(CollectionImportEntry {
                    key: format!("{identity}::{}", contribution.id),
                    action_id: contribution.id.clone(),
                    title: contribution.title.clone(),
                    plugin: plugin.clone(),
                    spec,
                });
            }
        }
    }
    result
}

pub fn run_collection_import(
    entry: &CollectionImportEntry,
    file_name: &str,
    content: &str,
    plugin_settings: &BTreeMap<String, String>,
) -> Result<super::collection_import::ImportedCollection, String> {
    let mut variables = BTreeMap::new();
    for (setting_id, value) in resolved_plugin_settings(&entry.plugin, plugin_settings) {
        variables.insert(format!("{SETTING_IPC_PREFIX}{setting_id}"), value);
    }
    let job = Job {
        plugin: entry.plugin.clone(),
        action_id: entry.action_id.clone(),
        request: json!({
            "fileName": file_name,
            "content": content,
        }),
        variables,
    };
    let output =
        isolated(&job).map_err(|error| format!("集合导入插件「{}」失败：{error}", entry.title))?;
    super::collection_import::ImportedCollection::parse_output(output)
}

#[cfg(test)]
pub fn is_bundled(plugin: &Plugin) -> bool {
    plugin.origin.is_none() && BUNDLED_PLUGIN_IDS.contains(&plugin.manifest.id.as_str())
}

#[cfg(test)]
pub(crate) fn install_local_plugin_into(
    source: &std::path::Path,
    target_root: &std::path::Path,
) -> Result<Plugin, String> {
    glint_plugin_host::install_local_plugin_into(
        source,
        target_root,
        &bundled_plugin_ids(),
        &validate_manifest,
    )
}

#[cfg(test)]
pub(crate) fn uninstall_local_plugin_from(
    plugin_id: &str,
    target_root: &std::path::Path,
) -> Result<(), String> {
    glint_plugin_host::uninstall_local_plugin_from(plugin_id, target_root)
}

#[cfg(test)]
pub fn test_oauth_config() -> super::oauth::Config {
    let plugin = Plugin::from_source(
        include_str!("../../plugins/wps-oauth/glint-plugin.json"),
        include_str!("../../plugins/wps-oauth/main.js"),
    )
    .unwrap();
    oauth_presets(&[plugin])[0].preset.config().unwrap()
}
