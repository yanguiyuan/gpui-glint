//! API-workbench adapter. All HTTP/environment policy stays outside glint-plugin.
use gpui_glint::plugins::{HostRegistry, Limits, Plugin, PluginError, PluginRuntime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub const HOOK: &str = "request.before-send";
pub const EVENT_DECODE: &str = "websocket.message.decode";
pub const OAUTH_PRESET: &str = "oauth.preset";
pub const AGENT_TOOL: &str = "agent.tool";
/// Response header right-click actions: a declarative match for the menu, one isolated hook per click.
pub const HEADER_ACTION: &str = "response.header.action";
pub const HEADER_READ: &str = "response.read";
/// Declarative two-step presigned file upload: local file metadata + host-managed PUT/POST upload.
pub const PRESIGNED_UPLOAD: &str = "request.presigned-upload";
/// Sandboxed collection importer plugin (e.g. Postman v2.x -> Glint collection).
pub const COLLECTION_IMPORT: &str = "collection.import";
/// Universal requirements management data source provider (consumed by glint-req).
pub const REQUIREMENTS_PROVIDER: &str = "requirements.provider";
/// Requirements item enricher plugin (appends external links / fields on item detail).
pub const REQUIREMENTS_ENRICHER: &str = "requirements.enricher";
/// Declarative TextMate JSON syntax highlighting language pack.
pub const SYNTAX_LANGUAGE: &str = "syntax.language";
/// Declarative LSP language server / formatter registration for project files.
pub const LANGUAGE_SERVER: &str = "language.server";
/// Declarative or command-backed text transform (map) action for selected text.
pub const TEXT_TRANSFORM: &str = "text.transform";
/// Declarative CSS/JS UI tweak contribution for mounted WebApps in glint-web.
pub const WEB_TWEAK: &str = "web.tweak";
/// Declarative native right-sidebar panel contributed to mounted WebApps in glint-web.
pub const WEB_SIDEBAR: &str = "web.sidebar";
/// Declarative context-menu action contributed to project code editors.
pub const EDITOR_ACTION: &str = "editor.action";
/// Declarative plugin-level setting: manifest supplies defaults, plugin detail page edits overrides.
pub const PLUGIN_SETTING: &str = "plugin.setting";
const SETTING_IPC_PREFIX: &str = "\0glint-setting::";
const SESSION_IPC_KEY: &str = "\0glint-session::cache";
const HTTP_CONFIG_IPC_KEY: &str = "\0glint-http::config";


mod header_actions;
mod specs;
mod worker;
#[cfg(test)]
mod tests;

pub use header_actions::*;
pub use specs::*;
pub use worker::*;

pub fn directory() -> Result<PathBuf, String> {
    let path = super::storage::Store::default_path()?;
    Ok(path.parent().ok_or("无法确定插件目录")?.join("plugins"))
}
pub fn registry_store() -> Result<glint_plugin_registry::PluginStore, String> {
    glint_plugin_registry::PluginStore::new(
        directory()?
            .parent()
            .ok_or("无法确定插件源目录")?
            .join("plugin-registry"),
    )
}
pub fn catalog() -> (Vec<Plugin>, Vec<String>) {
    let builtin = Plugin::from_source(
        include_str!("../../plugins/wps-kso1/glint-plugin.json"),
        include_str!("../../plugins/wps-kso1/main.js"),
    )
    .expect("valid bundled plugin");
    let oauth = Plugin::from_source(
        include_str!("../../plugins/wps-oauth/glint-plugin.json"),
        include_str!("../../plugins/wps-oauth/main.js"),
    )
    .expect("valid bundled OAuth plugin");
    let feishu = Plugin::from_source(
        include_str!("../../plugins/feishu-oauth/glint-plugin.json"),
        include_str!("../../plugins/feishu-oauth/main.js"),
    )
    .expect("valid bundled Feishu OAuth plugin");
    let decoder = Plugin::from_source(
        include_str!("../../plugins/wps-event-decrypt/glint-plugin.json"),
        include_str!("../../plugins/wps-event-decrypt/main.js"),
    )
    .expect("valid bundled event decoder");
    let wps2 = Plugin::from_source(
        include_str!("../../plugins/wps2/glint-plugin.json"),
        include_str!("../../plugins/wps2/main.js"),
    )
    .expect("valid bundled WPS-2 plugin");
    // Declarative response header actions: copy and open the header value without any script.
    let headers = Plugin::from_source(
        include_str!("../../plugins/response-headers/glint-plugin.json"),
        include_str!("../../plugins/response-headers/main.js"),
    )
    .expect("valid bundled response header actions");
    // Sandboxed Postman v2.0 / v2.1 collection importer.
    let postman = Plugin::from_source(
        include_str!("../../plugins/postman-import/glint-plugin.json"),
        include_str!("../../plugins/postman-import/main.js"),
    )
    .expect("valid bundled Postman importer");
    let mut plugins = vec![builtin, oauth, feishu, decoder, wps2, headers, postman];
    let mut errors = vec![];
    if let Ok(directory) = directory() {
        if let Ok(entries) = std::fs::read_dir(directory) {
            let mut entries: Vec<_> = entries
                .flatten()
                .filter(|e| {
                    e.file_type().is_ok_and(|t| t.is_dir())
                        && e.path().join("glint-plugin.json").is_file()
                })
                .collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries.into_iter().take(100) {
                match Plugin::load(&entry.path()).and_then(|p| {
                    validate(&p)?;
                    Ok(p)
                }) {
                    Ok(plugin) if !plugins.iter().any(|p| p.manifest.id == plugin.manifest.id) => {
                        plugins.push(plugin)
                    }
                    _ => errors.push("有插件清单无效、ID 重复或声明了不支持的权限".into()),
                }
            }
        }
    }
    if let Ok(store) = registry_store() {
        match store.installed() {
            Ok(records) => {
                for record in records {
                    match store.load(&record).and_then(|plugin| {
                        validate(&plugin).map_err(|e| e.to_string())?;
                        Ok(plugin)
                    }) {
                        Ok(plugin) => plugins.push(plugin),
                        Err(_) => errors.push("有远程插件损坏或与当前应用不兼容".into()),
                    }
                }
            }
            Err(_) => errors.push("无法读取已安装远程插件".into()),
        }
    }
    (plugins, errors)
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
        match contribution.kind.as_str() {
            HOOK | EVENT_DECODE if !contribution.hook.is_empty() && contribution.data.is_none() => {
            }
            AGENT_TOOL => {
                AgentTool::parse(contribution)?;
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
            PLUGIN_SETTING => {
                PluginSettingSpec::parse(contribution)?;
            }
            SYNTAX_LANGUAGE => {
                SyntaxLanguageSpec::parse(contribution)?;
            }
            LANGUAGE_SERVER => {
                LanguageServerSpec::parse(contribution)?;
            }
            TEXT_TRANSFORM => {
                TextTransformContribution::parse(contribution)?;
            }
            WEB_TWEAK => {
                let spec = WebTweakContribution::parse(contribution)?;
                if spec.has_script()
                    && !manifest
                        .capabilities
                        .iter()
                        .any(|c| c == "web.tweak.script" || c.starts_with("web.tweak.script:"))
                {
                    return Err(PluginError(
                        "Web tweak script requires web.tweak.script capability".into(),
                    ));
                }
            }
            WEB_SIDEBAR => {
                WebSidebarContribution::parse(contribution)?;
            }
            EDITOR_ACTION => {
                EditorActionContribution::parse(contribution)?;
            }
            REQUIREMENTS_PROVIDER | REQUIREMENTS_ENRICHER if !contribution.hook.is_empty() => {}
            _ => return Err(PluginError("Unsupported API plugin contribution".into())),
        }
    }
    for c in &manifest.capabilities {
        if c == "crypto"
            || c == "request.read"
            || c == "event.read"
            || c == HEADER_READ
            || c == COLLECTION_IMPORT
            || c == "http.request"
            || c == "session.cache"
            || c == "web.tweak.style"
            || c == "web.tweak.script"
        {
            continue;
        }
        if let Some(host) = c
            .strip_prefix("web.tweak.style:")
            .or_else(|| c.strip_prefix("web.tweak.script:"))
        {
            if !host.is_empty() && host.len() <= 200 && !host.contains(char::is_whitespace) {
                continue;
            }
        }
        if let Some(name) = c.strip_prefix("environment.read.") {
            if !name.is_empty() && name.len() <= 128 {
                continue;
            }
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

/// Latest enabled presigned-upload contributions across installed plugin families,
/// with installation-level setting overrides applied on top of manifest defaults.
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

/// Latest enabled `collection.import` contributions across installed plugin families.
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

const BUNDLED_PLUGIN_IDS: [&str; 7] = [
    "com.wps.kso1",
    "com.wps.wps2",
    "com.wps.oauth",
    "com.feishu.oauth",
    "com.wps.event-decrypt",
    "com.glint.response-headers",
    "com.glint.postman-import",
];

pub fn is_bundled(plugin: &Plugin) -> bool {
    plugin.origin.is_none() && BUNDLED_PLUGIN_IDS.contains(&plugin.manifest.id.as_str())
}

/// Resolve the on-disk directory for a locally installed plugin in [`directory`].
pub fn local_plugin_directory(plugin: &Plugin) -> Option<PathBuf> {
    if plugin.origin.is_some() || is_bundled(plugin) {
        return None;
    }
    let root = directory().ok()?;
    let candidate = root.join(sanitize_plugin_dir_name(&plugin.manifest.id));
    if Plugin::load(&candidate).is_ok_and(|loaded| loaded.manifest.id == plugin.manifest.id) {
        return Some(candidate);
    }
    let entries = std::fs::read_dir(&root).ok()?;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if Plugin::load(&path).is_ok_and(|loaded| loaded.manifest.id == plugin.manifest.id) {
            return Some(path);
        }
    }
    None
}

fn sanitize_plugin_dir_name(plugin_id: &str) -> String {
    let sanitized: String = plugin_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        "local-plugin".into()
    } else {
        sanitized
    }
}

fn copy_plugin_dir_recursive(
    source: &std::path::Path,
    dest: &std::path::Path,
    depth: usize,
) -> Result<(), String> {
    if depth > 8 {
        return Err("插件目录嵌套层级过深，已中止安装".into());
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("无法创建插件目录：{e}"))?;
    let entries = std::fs::read_dir(source).map_err(|e| format!("无法读取插件目录：{e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取插件文件失败：{e}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), ".git" | "node_modules" | "target") {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(|e| format!("无法读取文件类型：{e}"))?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dest.join(&name);
        if file_type.is_dir() {
            copy_plugin_dir_recursive(&src_path, &dst_path, depth + 1)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)
                .map_err(|e| format!("复制插件文件 {} 失败：{e}", name_str))?;
        }
    }
    Ok(())
}

/// Install a local plugin directory (or `glint-plugin.json` file) into `plugins::directory()`.
pub fn install_local_plugin(source: &std::path::Path) -> Result<Plugin, String> {
    let target_root = directory()?;
    install_local_plugin_into(source, &target_root)
}

pub(crate) fn install_local_plugin_into(
    source: &std::path::Path,
    target_root: &std::path::Path,
) -> Result<Plugin, String> {
    let source_dir = if source.is_file()
        && source
            .file_name()
            .is_some_and(|name| name == "glint-plugin.json")
    {
        source.parent().ok_or("无法确定插件所在目录")?.to_path_buf()
    } else if source.is_dir() {
        source.to_path_buf()
    } else {
        return Err("请选择包含 glint-plugin.json 的插件目录".into());
    };
    if !source_dir.join("glint-plugin.json").is_file() {
        return Err("所选目录中未找到 glint-plugin.json".into());
    }
    let plugin = Plugin::load(&source_dir)
        .and_then(|plugin| {
            validate(&plugin)?;
            Ok(plugin)
        })
        .map_err(|e| format!("插件清单或脚本校验失败：{e}"))?;
    if BUNDLED_PLUGIN_IDS.contains(&plugin.manifest.id.as_str()) {
        return Err(format!("插件 ID「{}」与内置插件冲突", plugin.manifest.id));
    }
    std::fs::create_dir_all(target_root).map_err(|e| format!("无法创建本地插件目录：{e}"))?;
    let dest_dir = target_root.join(sanitize_plugin_dir_name(&plugin.manifest.id));
    let same_dir = match (
        std::fs::canonicalize(&source_dir),
        std::fs::canonicalize(&dest_dir),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same_dir {
        // Remove any existing local folder hosting the same plugin ID before copying.
        if let Ok(entries) = std::fs::read_dir(target_root) {
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let path = entry.path();
                if path == dest_dir
                    || Plugin::load(&path)
                        .is_ok_and(|existing| existing.manifest.id == plugin.manifest.id)
                {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
        copy_plugin_dir_recursive(&source_dir, &dest_dir, 0)?;
    }
    Plugin::load(&dest_dir)
        .and_then(|loaded| {
            validate(&loaded)?;
            Ok(loaded)
        })
        .map_err(|e| format!("安装后校验插件失败：{e}"))
}

/// Remove a locally installed plugin by its manifest ID from `plugins::directory()`.
pub fn uninstall_local_plugin(plugin_id: &str) -> Result<(), String> {
    let target_root = directory()?;
    uninstall_local_plugin_from(plugin_id, &target_root)
}

pub(crate) fn uninstall_local_plugin_from(
    plugin_id: &str,
    target_root: &std::path::Path,
) -> Result<(), String> {
    let mut removed = false;
    if let Ok(entries) = std::fs::read_dir(target_root) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let path = entry.path();
            if Plugin::load(&path).is_ok_and(|plugin| plugin.manifest.id == plugin_id) {
                std::fs::remove_dir_all(&path).map_err(|e| format!("移除本地插件目录失败：{e}"))?;
                removed = true;
            }
        }
    }
    if removed {
        Ok(())
    } else {
        Err("未在本地插件目录中找到该插件".into())
    }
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
