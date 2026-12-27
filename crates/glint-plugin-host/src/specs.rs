use crate::{
    AGENT_TOOL, Contribution, LANGUAGE_SERVER, MANAGED_APP, ManagedAppSpec, Manifest,
    PLUGIN_SETTING, Plugin, PluginError, REQUIREMENTS_ENRICHER, REQUIREMENTS_PROVIDER,
    SYNTAX_LANGUAGE, TEXT_TRANSFORM, WEB_TWEAK,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Upper bound for declarative plugin setting values.
pub const MAX_SETTING_VALUE: usize = 2048;

fn valid_syntax_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._+-".contains(&b))
}

fn valid_language_extension(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-".contains(&b))
}

fn valid_relative_subpath(path: &str) -> bool {
    let p = std::path::Path::new(path);
    !path.is_empty()
        && !path.contains('\0')
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

fn validate_command_template(command: &[String], allow_empty: bool) -> bool {
    if command.is_empty() {
        return allow_empty;
    }
    if command.iter().any(|arg| arg.contains('\0')) {
        return false;
    }
    let program = &command[0];
    if program.trim().is_empty() {
        return false;
    }
    if let Some(subpath) = program.strip_prefix("${plugin_dir}/") {
        if !valid_relative_subpath(subpath) {
            return false;
        }
    } else if !std::path::Path::new(program).is_absolute() && program.contains(['/', '\\']) {
        return false;
    }
    for arg in &command[1..] {
        if let Some(subpath) = arg.strip_prefix("${plugin_dir}/") {
            if !valid_relative_subpath(subpath) {
                return false;
            }
        }
    }
    true
}

fn resolve_command_template(
    command: &[String],
    plugin_dir: Option<&std::path::Path>,
) -> Option<Vec<String>> {
    let mut resolved = Vec::with_capacity(command.len());
    for arg in command {
        if arg == "${plugin_dir}" {
            let dir = plugin_dir?.canonicalize().ok()?;
            resolved.push(gpui_glint::paths::display_path(&dir));
        } else if let Some(subpath) = arg.strip_prefix("${plugin_dir}/") {
            if !valid_relative_subpath(subpath) {
                return None;
            }
            let dir = plugin_dir?.canonicalize().ok()?;
            let target = dir.join(subpath).canonicalize().ok()?;
            if !target.starts_with(&dir) {
                return None;
            }
            resolved.push(gpui_glint::paths::display_path(&target));
        } else {
            resolved.push(arg.clone());
        }
    }
    Some(resolved)
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SyntaxLanguageSpec {
    pub language: String,
    pub grammar: Value,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub filenames: Vec<String>,
}

impl SyntaxLanguageSpec {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid syntax language configuration".into());
        if !contribution.hook.is_empty() {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if !valid_syntax_identifier(&spec.language) {
            return Err(invalid());
        }
        match &spec.grammar {
            Value::String(relative) if valid_relative_subpath(relative) => {}
            Value::Object(map)
                if map
                    .get("scopeName")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty()) => {}
            _ => return Err(invalid()),
        }
        if spec
            .aliases
            .iter()
            .chain(spec.extensions.iter())
            .any(|v| !valid_syntax_identifier(&v.to_ascii_lowercase()))
        {
            return Err(invalid());
        }
        if spec
            .filenames
            .iter()
            .any(|f| f.is_empty() || f.len() > 256 || f.contains(['/', '\\']))
        {
            return Err(invalid());
        }
        Ok(spec)
    }

    pub fn into_plugin_syntax_spec(
        self,
        plugin_dir: Option<&std::path::Path>,
    ) -> Option<gpui_glint::syntax::PluginSyntaxSpec> {
        let grammar = match self.grammar {
            Value::String(relative_path) => gpui_glint::syntax::GrammarSource::File {
                base_dir: plugin_dir?.to_path_buf(),
                relative_path,
            },
            Value::Object(map) => {
                let bytes = serde_json::to_vec(&Value::Object(map)).ok()?;
                gpui_glint::syntax::GrammarSource::InlineJson(bytes)
            }
            _ => return None,
        };
        Some(gpui_glint::syntax::PluginSyntaxSpec {
            language: self.language,
            grammar,
            aliases: self.aliases,
            extensions: self.extensions,
            filenames: self.filenames,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LanguageServerSpec {
    pub language: String,
    pub extensions: Vec<String>,
    pub command: Vec<String>,
    #[serde(default)]
    pub formatter: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedLanguageServer {
    pub language: String,
    pub extensions: Vec<String>,
    pub command: Vec<String>,
    pub formatter: Option<Vec<String>>,
}

impl LanguageServerSpec {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid language server configuration".into());
        if !contribution.hook.is_empty() {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if !valid_syntax_identifier(&spec.language)
            || spec.extensions.is_empty()
            || spec
                .extensions
                .iter()
                .any(|ext| !valid_language_extension(&ext.to_ascii_lowercase()))
        {
            return Err(invalid());
        }
        if !validate_command_template(&spec.command, false) {
            return Err(invalid());
        }
        if let Some(formatter) = &spec.formatter {
            if !validate_command_template(formatter, true) {
                return Err(invalid());
            }
        }
        Ok(spec)
    }

    pub fn resolve(&self, plugin_dir: Option<&std::path::Path>) -> Option<ResolvedLanguageServer> {
        let command = resolve_command_template(&self.command, plugin_dir)?;
        let formatter = match &self.formatter {
            Some(fmt) => Some(resolve_command_template(fmt, plugin_dir)?),
            None => None,
        };
        Some(ResolvedLanguageServer {
            language: self.language.clone(),
            extensions: self
                .extensions
                .iter()
                .map(|ext| ext.to_ascii_lowercase())
                .collect(),
            command,
            formatter,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TextTransformContribution {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub replacement: Option<String>,
    #[serde(default)]
    pub rules: Vec<gpui_glint::text_transform::TextTransformRule>,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub trim: bool,
    #[serde(default)]
    pub match_pattern: Option<String>,
}

impl TextTransformContribution {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid text transform configuration".into());
        if !contribution.hook.is_empty()
            || contribution.id.trim().is_empty()
            || contribution.title.trim().is_empty()
        {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if !spec.command.is_empty() && !validate_command_template(&spec.command, false) {
            return Err(invalid());
        }
        let probe = gpui_glint::text_transform::TextTransformSpec {
            id: contribution.id.clone(),
            title: contribution.title.clone(),
            description: spec.description.clone(),
            pattern: spec.pattern.clone(),
            replacement: spec.replacement.clone(),
            rules: spec.rules.clone(),
            command: spec.command.clone(),
            trim: spec.trim,
            match_pattern: spec.match_pattern.clone(),
        };
        gpui_glint::text_transform::validate(&probe).map_err(|_| invalid())?;
        Ok(spec)
    }

    pub fn resolve(
        self,
        plugin_id: &str,
        contribution: &Contribution,
        plugin_dir: Option<&std::path::Path>,
    ) -> Option<gpui_glint::text_transform::TextTransformSpec> {
        let command = if self.command.is_empty() {
            Vec::new()
        } else {
            resolve_command_template(&self.command, plugin_dir)?
        };
        Some(gpui_glint::text_transform::TextTransformSpec {
            id: format!("{plugin_id}:{}", contribution.id),
            title: contribution.title.clone(),
            description: self.description,
            pattern: self.pattern,
            replacement: self.replacement,
            rules: self.rules,
            command,
            trim: self.trim,
            match_pattern: self.match_pattern,
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingSpec {
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

impl PluginSettingSpec {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid plugin setting configuration".into());
        if !contribution.hook.is_empty() {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if spec.default.len() > MAX_SETTING_VALUE
            || spec.description.as_deref().is_some_and(|d| d.len() > 512)
            || spec.placeholder.as_deref().is_some_and(|p| p.len() > 256)
        {
            return Err(invalid());
        }
        Ok(spec)
    }
}

pub fn plugin_setting_key(identity: &str, setting_id: &str) -> String {
    format!("plugin-setting::{identity}::{setting_id}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSettingConfig {
    pub key: String,
    pub setting_id: String,
    pub title: String,
    pub default: String,
    pub description: Option<String>,
    pub placeholder: Option<String>,
}

pub fn plugin_setting_configs(plugin: &Plugin) -> Vec<PluginSettingConfig> {
    let identity = plugin.identity();
    plugin
        .manifest
        .contributions
        .iter()
        .filter(|c| c.kind == PLUGIN_SETTING)
        .filter_map(|c| {
            let spec = PluginSettingSpec::parse(c).ok()?;
            Some(PluginSettingConfig {
                key: plugin_setting_key(&identity, &c.id),
                setting_id: c.id.clone(),
                title: c.title.clone(),
                default: spec.default,
                description: spec.description,
                placeholder: spec.placeholder,
            })
        })
        .collect()
}

pub fn resolved_plugin_settings(
    plugin: &Plugin,
    overrides: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    plugin_setting_configs(plugin)
        .into_iter()
        .map(|cfg| {
            let value = overrides
                .get(&cfg.key)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(cfg.default);
            (cfg.setting_id, value)
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTool {
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

impl AgentTool {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid Agent tool configuration".into());
        let tool: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if contribution.hook.is_empty()
            || tool.description.trim().is_empty()
            || tool.description.len() > 1024
            || tool.input_schema.get("type").and_then(Value::as_str) != Some("object")
            || tool
                .input_schema
                .get("properties")
                .is_some_and(|value| !value.is_object())
        {
            return Err(invalid());
        }
        Ok(tool)
    }

    pub fn name(id: &str, fingerprint: &str) -> String {
        use sha2::{Digest, Sha256};
        let hash = format!(
            "{:x}",
            Sha256::new()
                .chain_update(fingerprint)
                .chain_update(id)
                .finalize()
        );
        let label: String = id
            .chars()
            .take(24)
            .map(|ch| if ch == '.' { '_' } else { ch })
            .collect();
        format!("plugin_{label}_{}", &hash[..24])
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WebTweakMatchSpec {
    #[serde(default)]
    pub app_ids: Vec<String>,
    #[serde(default)]
    pub url_patterns: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WebTweakToolbarActionSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WebTweakContribution {
    #[serde(rename = "match")]
    pub target: WebTweakMatchSpec,
    #[serde(default)]
    pub hide_selectors: Vec<String>,
    #[serde(default)]
    pub css: String,
    #[serde(default)]
    pub css_file: Option<String>,
    #[serde(default)]
    pub js: Option<String>,
    #[serde(default)]
    pub js_file: Option<String>,
    #[serde(default)]
    pub toolbar_actions: Vec<WebTweakToolbarActionSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedWebTweakToolbarAction {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedWebTweak {
    pub plugin_id: String,
    pub contribution_id: String,
    pub title: String,
    pub app_ids: Vec<String>,
    pub url_patterns: Vec<String>,
    pub hide_selectors: Vec<String>,
    pub css: String,
    pub js: Option<String>,
    pub allowed_script_hosts: Vec<String>,
    pub settings: BTreeMap<String, String>,
    pub toolbar_actions: Vec<ResolvedWebTweakToolbarAction>,
}

impl WebTweakContribution {
    pub fn has_script(&self) -> bool {
        self.js.as_ref().is_some_and(|s| !s.trim().is_empty())
            || self.js_file.as_ref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid web.tweak configuration".into());
        if !contribution.hook.is_empty()
            || contribution.id.trim().is_empty()
            || contribution.title.trim().is_empty()
        {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if spec.target.app_ids.is_empty() && spec.target.url_patterns.is_empty() {
            return Err(invalid());
        }
        if spec.hide_selectors.is_empty()
            && spec.css.trim().is_empty()
            && spec.css_file.is_none()
            && !spec.has_script()
            && spec.toolbar_actions.is_empty()
        {
            return Err(invalid());
        }
        for rel in [spec.css_file.as_deref(), spec.js_file.as_deref()]
            .into_iter()
            .flatten()
        {
            if rel.is_empty()
                || rel.contains('\\')
                || !std::path::Path::new(rel)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err(invalid());
            }
        }
        for action in &spec.toolbar_actions {
            if action.id.trim().is_empty() || action.title.trim().is_empty() {
                return Err(invalid());
            }
        }
        Ok(spec)
    }

    pub fn resolve(
        self,
        plugin_id: &str,
        contribution: &Contribution,
        plugin_dir: Option<&std::path::Path>,
        settings: BTreeMap<String, String>,
        allowed_script_hosts: Vec<String>,
    ) -> Option<ResolvedWebTweak> {
        let mut css = self.css;
        if let Some(css_file) = self.css_file.as_deref() {
            let file_css = read_plugin_asset(plugin_dir?, css_file, 256 * 1024)?;
            if !css.is_empty() {
                css.push('\n');
            }
            css.push_str(&file_css);
        }
        let js = if let Some(js_file) = self.js_file.as_deref() {
            Some(read_plugin_asset(plugin_dir?, js_file, 256 * 1024)?)
        } else {
            self.js.filter(|s| !s.trim().is_empty())
        };
        Some(ResolvedWebTweak {
            plugin_id: plugin_id.to_owned(),
            contribution_id: contribution.id.clone(),
            title: contribution.title.clone(),
            app_ids: self.target.app_ids,
            url_patterns: self.target.url_patterns,
            hide_selectors: self.hide_selectors,
            css,
            js,
            allowed_script_hosts,
            settings,
            toolbar_actions: self
                .toolbar_actions
                .into_iter()
                .map(|a| ResolvedWebTweakToolbarAction {
                    id: a.id,
                    title: a.title,
                    icon: a.icon,
                })
                .collect(),
        })
    }
}

fn read_plugin_asset(plugin_dir: &std::path::Path, rel: &str, max_bytes: u64) -> Option<String> {
    use std::io::Read;
    let root = plugin_dir.canonicalize().ok()?;
    let target = root.join(rel).canonicalize().ok()?;
    if !target.starts_with(&root) {
        return None;
    }
    let file = std::fs::File::open(&target).ok()?;
    let mut out = String::new();
    file.take(max_bytes + 1).read_to_string(&mut out).ok()?;
    if out.len() as u64 > max_bytes {
        return None;
    }
    Some(out)
}

/// Validates a contribution if it belongs to the universal host surface.
/// Returns `None` for domain-specific contributions (e.g., API hooks).
pub fn validate_universal_contribution(
    manifest: &Manifest,
    contribution: &Contribution,
) -> Option<Result<(), PluginError>> {
    match contribution.kind.as_str() {
        AGENT_TOOL => Some(AgentTool::parse(contribution).map(|_| ())),
        PLUGIN_SETTING => Some(PluginSettingSpec::parse(contribution).map(|_| ())),
        SYNTAX_LANGUAGE => Some(SyntaxLanguageSpec::parse(contribution).map(|_| ())),
        LANGUAGE_SERVER => Some(LanguageServerSpec::parse(contribution).map(|_| ())),
        TEXT_TRANSFORM => Some(TextTransformContribution::parse(contribution).map(|_| ())),
        MANAGED_APP => Some(ManagedAppSpec::parse(contribution).map(|_| ())),
        WEB_TWEAK => Some((|| {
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
            Ok(())
        })()),
        REQUIREMENTS_PROVIDER | REQUIREMENTS_ENRICHER if !contribution.hook.is_empty() => {
            Some(Ok(()))
        }
        REQUIREMENTS_PROVIDER | REQUIREMENTS_ENRICHER => {
            Some(Err(PluginError("Invalid requirements contribution".into())))
        }
        _ => None,
    }
}

pub fn is_universal_capability(cap: &str) -> bool {
    if matches!(
        cap,
        "crypto" | "http.request" | "session.cache" | "web.tweak.style" | "web.tweak.script"
    ) {
        return true;
    }
    if let Some(host) = cap
        .strip_prefix("web.tweak.style:")
        .or_else(|| cap.strip_prefix("web.tweak.script:"))
    {
        return !host.is_empty() && host.len() <= 200 && !host.contains(char::is_whitespace);
    }
    if let Some(name) = cap.strip_prefix("environment.read.") {
        return !name.is_empty() && name.len() <= 128;
    }
    false
}

/// Validates a manifest using only universal host contributions and capabilities.
pub fn validate_universal_manifest(manifest: &Manifest) -> Result<(), PluginError> {
    manifest.validate()?;
    for contribution in &manifest.contributions {
        match validate_universal_contribution(manifest, contribution) {
            Some(result) => result?,
            None => return Err(PluginError("Unsupported plugin contribution".into())),
        }
    }
    for cap in &manifest.capabilities {
        if !is_universal_capability(cap) {
            return Err(PluginError("Unsupported plugin permission".into()));
        }
    }
    Ok(())
}
