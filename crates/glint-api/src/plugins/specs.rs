use super::*;

pub(super) fn valid_syntax_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._+-".contains(&b))
}

pub(super) fn valid_language_extension(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-".contains(&b))
}

pub(super) fn valid_relative_subpath(path: &str) -> bool {
    let p = std::path::Path::new(path);
    !path.is_empty()
        && !path.contains('\0')
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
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
    pub fn parse(contribution: &gpui_glint::plugins::Contribution) -> Result<Self, PluginError> {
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

pub(super) fn validate_command_template(command: &[String], allow_empty: bool) -> bool {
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

pub(super) fn resolve_command_template(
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
    pub fn parse(contribution: &gpui_glint::plugins::Contribution) -> Result<Self, PluginError> {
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
        contribution: &gpui_glint::plugins::Contribution,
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

impl LanguageServerSpec {
    pub fn parse(contribution: &gpui_glint::plugins::Contribution) -> Result<Self, PluginError> {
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
    pub fn parse(contribution: &gpui_glint::plugins::Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid plugin setting configuration".into());
        if !contribution.hook.is_empty() {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if spec.default.len() > MAX_HEADER_TEMPLATE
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
pub(crate) struct AgentTool {
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

impl AgentTool {
    pub(crate) fn parse(
        contribution: &gpui_glint::plugins::Contribution,
    ) -> Result<Self, PluginError> {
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

    pub(crate) fn name(id: &str, fingerprint: &str) -> String {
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
