use super::*;

/// Placeholders a declarative copy / open-URL template may reference.
pub const HEADER_NAME_PLACEHOLDER: &str = "{{header.name}}";
pub const HEADER_VALUE_PLACEHOLDER: &str = "{{header.value}}";
pub const HEADER_STATUS_PLACEHOLDER: &str = "{{response.status}}";
/// The bare placeholder keys accepted inside `{{ }}`.
pub(super) const HEADER_PLACEHOLDER_KEYS: [&str; 3] = ["header.name", "header.value", "response.status"];
/// Default template for both declarative actions: the header value itself.
pub const DEFAULT_HEADER_TEMPLATE: &str = HEADER_VALUE_PLACEHOLDER;
/// Bounds a template before any substitution, so storage stays small.
pub const MAX_HEADER_TEMPLATE: usize = 2048;

/// The only actions the host performs itself, letting a plugin skip JavaScript entirely.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum BuiltinAction {
    Copy,
    OpenUrl,
}

/// Declarative match and action for one response header. The host evaluates it as-is, so opening
/// the context menu never executes plugin code.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HeaderMatch {
    /// One lowercase header name, a list of names, or `*` for every response header.
    pub header: HeaderNames,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<HeaderValueMatch>,
    /// Host-implemented action; a contribution with an action must not declare a hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<BuiltinAction>,
    /// Copy template; defaults to the header value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Open-URL template; the plugin detail page may override it for this installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// The response headers a contribution applies to: one exact name, a list of them, or `*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderNames(Vec<String>);

/// Accepts either `"location"` or `["location", "content-location"]`.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawHeaderNames {
    One(String),
    Many(Vec<String>),
}

impl<'de> Deserialize<'de> for HeaderNames {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(match RawHeaderNames::deserialize(deserializer)? {
            RawHeaderNames::One(name) => vec![name],
            RawHeaderNames::Many(names) => names,
        }))
    }
}

/// Bounds how many headers one contribution may list.
pub(super) const MAX_HEADER_NAMES: usize = 32;

impl HeaderNames {
    /// Editable form of the same list, so the detail page round-trips through its field.
    pub fn setting_text(&self) -> String {
        if self.0.iter().any(|name| name == "*") {
            "*".to_owned()
        } else {
            self.0.join(", ")
        }
    }

    /// Parsed from the detail-page field: `*`, or names separated by `,` / spaces / `·`.
    pub fn parse_setting(text: &str) -> Result<Self, String> {
        let mut names: Vec<String> = Vec::new();
        for name in text
            .split([',', '，', ';', ' ', '\t', '\n', '·'])
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            let name = name.to_ascii_lowercase();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if names.is_empty() {
            return Err("请填写 * 或至少一个响应头名".into());
        }
        if names.len() > MAX_HEADER_NAMES {
            return Err(format!("最多匹配 {MAX_HEADER_NAMES} 个响应头"));
        }
        let parsed = Self(names);
        if !parsed.is_valid() {
            return Err("响应头名称只能包含字母、数字和连字符，例如 location".into());
        }
        Ok(parsed)
    }

    /// Exact lowercase names only, without duplicates; `*` alone covers every response header.
    fn is_valid(&self) -> bool {
        !self.0.is_empty()
            && self.0.len() <= MAX_HEADER_NAMES
            && self.0.iter().all(|name| {
                name == "*"
                    || (name == &name.to_ascii_lowercase()
                        && reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_ok())
            })
            && self.0.iter().collect::<BTreeSet<_>>().len() == self.0.len()
    }

    fn matches(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|candidate| candidate == "*" || candidate.eq_ignore_ascii_case(name))
    }
}

/// Explicit substring predicates instead of regular expressions: linear time, no new dependency.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HeaderValueMatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<String>,
}

impl HeaderMatch {
    pub(crate) fn parse(
        contribution: &gpui_glint::plugins::Contribution,
    ) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid response header action".into());
        let matched: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        // Either the host performs the action, or the click must run a declared hook.
        let hooked = !contribution.hook.is_empty();
        if !matched.is_valid() || hooked == matched.action.is_some() {
            return Err(invalid());
        }
        Ok(matched)
    }

    fn is_valid(&self) -> bool {
        self.header.is_valid()
            && self.value.as_ref().is_none_or(HeaderValueMatch::is_valid)
            && match self.action {
                None => self.text.is_none() && self.url.is_none(),
                Some(BuiltinAction::Copy) => {
                    self.url.is_none() && self.text.as_deref().is_none_or(valid_template)
                }
                Some(BuiltinAction::OpenUrl) => {
                    self.text.is_none() && self.url.as_deref().is_none_or(valid_url_template)
                }
            }
    }

    /// `headers` is the effective list: the installation override when the user set one.
    pub(crate) fn matches_with(&self, headers: &HeaderNames, name: &str, value: &str) -> bool {
        headers.matches(name)
            && self
                .value
                .as_ref()
                .is_none_or(|matcher| matcher.matches(value))
    }

    /// The template the host uses before any installation-level override.
    fn template(&self) -> &str {
        match self.action {
            Some(BuiltinAction::Copy) => self.text.as_deref(),
            Some(BuiltinAction::OpenUrl) => self.url.as_deref(),
            None => None,
        }
        .unwrap_or(DEFAULT_HEADER_TEMPLATE)
    }
}

/// Accepted template shape: bounded, and only the documented placeholders.
pub(super) fn valid_template(template: &str) -> bool {
    if template.is_empty() || template.len() > MAX_HEADER_TEMPLATE {
        return false;
    }
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start + 2..].find("}}") else {
            return false;
        };
        if !HEADER_PLACEHOLDER_KEYS.contains(&&rest[start + 2..start + 2 + end]) {
            return false;
        }
        rest = &rest[start + 2 + end + 2..];
    }
    true
}

/// An open-URL template must already look like an absolute address, or be the header value.
pub(super) fn valid_url_template(template: &str) -> bool {
    if !valid_template(template) {
        return false;
    }
    let trimmed = template.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || trimmed == DEFAULT_HEADER_TEMPLATE
}

/// Reported by the plugin detail page while a template is typed; empty restores the default.
pub fn validate_header_url_template(template: &str) -> Result<(), String> {
    let trimmed = template.trim();
    if trimmed.len() > MAX_HEADER_TEMPLATE {
        return Err(format!("URL 模板不能超过 {MAX_HEADER_TEMPLATE} 个字符"));
    }
    if trimmed.is_empty() || valid_url_template(trimmed) {
        return Ok(());
    }
    Err(format!(
        "URL 模板需以 http:// 或 https:// 开头，且只能使用 {}、{}、{}",
        HEADER_NAME_PLACEHOLDER, HEADER_VALUE_PLACEHOLDER, HEADER_STATUS_PLACEHOLDER
    ))
}

/// Copy templates have no address requirement, only the documented placeholders.
pub fn validate_header_copy_template(template: &str) -> Result<(), String> {
    let trimmed = template.trim();
    if trimmed.len() > MAX_HEADER_TEMPLATE {
        return Err(format!("复制模板不能超过 {MAX_HEADER_TEMPLATE} 个字符"));
    }
    if trimmed.is_empty() || valid_template(trimmed) {
        return Ok(());
    }
    Err(format!(
        "复制模板只能使用 {}、{}、{}",
        HEADER_NAME_PLACEHOLDER, HEADER_VALUE_PLACEHOLDER, HEADER_STATUS_PLACEHOLDER
    ))
}

/// Reported by the plugin detail page while the header list is typed; empty restores the default.
#[cfg(test)]
pub fn validate_header_names_setting(text: &str) -> Result<(), String> {
    HeaderNames::parse_setting(text).map(|_| ())
}

/// Substitute the supported placeholders; unknown or unterminated ones fail instead of leaking text.
pub(super) fn expand_header_template(
    template: &str,
    name: &str,
    value: &str,
    status: Option<u16>,
) -> Result<String, String> {
    let status = status.map(|code| code.to_string()).unwrap_or_default();
    let mut expanded = String::with_capacity(template.len() + value.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        expanded.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        let end = tail.find("}}").ok_or("模板中的占位符未闭合")?;
        expanded.push_str(match &tail[..end] {
            "header.name" => name,
            "header.value" => value,
            "response.status" => status.as_str(),
            _ => return Err("模板包含不支持的占位符".into()),
        });
        rest = &tail[end + 2..];
    }
    expanded.push_str(rest);
    if expanded.len() > MAX_HEADER_COPY {
        return Err("模板展开结果过大".into());
    }
    Ok(expanded)
}

/// Only absolute http(s) addresses may reach the browser; shared by hooks and templates.
pub(super) fn header_url(text: &str) -> Result<String, String> {
    let text = text.trim();
    let parsed =
        reqwest::Url::parse(text).map_err(|_| "只允许在浏览器打开 http/https 地址".to_owned())?;
    if text.len() > MAX_HEADER_URL
        || !matches!(parsed.scheme(), "http" | "https")
        || parsed.host().is_none()
    {
        return Err("只允许在浏览器打开 http/https 地址".into());
    }
    Ok(text.to_owned())
}

/// Installation-level overrides, keyed by `identity::action` (template) and
/// `identity::action::headers` (header match).
pub type HeaderActionSettings = BTreeMap<String, String>;

/// Template override for one action.
pub fn header_setting_key(identity: &str, action_id: &str) -> String {
    format!("{identity}::{action_id}")
}

/// Header match override for one action: which response headers show the row.
pub fn header_names_setting_key(identity: &str, action_id: &str) -> String {
    format!("{identity}::{action_id}::headers")
}

/// One declarative action the plugin detail page can configure: the headers it appears on, and
/// the template it copies or opens.
pub struct HeaderActionConfig {
    pub action_id: String,
    pub title: String,
    pub action: BuiltinAction,
    pub default_template: String,
    pub template_key: String,
    /// Editable default header list, e.g. `*` or `location, content-location`.
    pub default_headers: String,
    pub headers_key: String,
    /// Optional value predicate summary, for the detail page.
    pub value_filter: Option<String>,
}

impl HeaderActionConfig {
    /// Label above the template editor.
    pub fn template_label(&self) -> &'static str {
        match self.action {
            BuiltinAction::Copy => "复制内容模板",
            BuiltinAction::OpenUrl => "打开 URL 模板",
        }
    }
}

/// Declarative actions this plugin exposes, with their effective defaults.
pub fn header_action_configs(plugin: &Plugin) -> Vec<HeaderActionConfig> {
    plugin
        .manifest
        .contributions
        .iter()
        .filter(|c| c.kind == HEADER_ACTION)
        .filter_map(|c| {
            let matched: HeaderMatch = serde_json::from_value(c.data.clone()?).ok()?;
            let action = matched.action?;
            Some(HeaderActionConfig {
                action_id: c.id.clone(),
                title: c.title.clone(),
                action,
                default_template: matched.template().to_owned(),
                template_key: header_setting_key(&plugin.identity(), &c.id),
                default_headers: matched.header.setting_text(),
                headers_key: header_names_setting_key(&plugin.identity(), &c.id),
                value_filter: matched.value.as_ref().and_then(HeaderValueMatch::describe),
            })
        })
        .collect()
}

/// The installation header list wins over the manifest one; empty falls back to the plugin.
pub(super) fn effective_headers(
    settings: &HeaderActionSettings,
    identity: &str,
    action_id: &str,
    matched: &HeaderMatch,
) -> Result<HeaderNames, String> {
    match settings.get(&header_names_setting_key(identity, action_id)) {
        Some(text) if !text.trim().is_empty() => HeaderNames::parse_setting(text),
        _ => Ok(matched.header.clone()),
    }
}

/// The installation template wins over the manifest one; empty falls back to the plugin.
pub(super) fn effective_template<'a>(
    settings: &'a HeaderActionSettings,
    identity: &str,
    action_id: &str,
    matched: &'a HeaderMatch,
) -> &'a str {
    settings
        .get(&header_setting_key(identity, action_id))
        .map(|template| template.trim())
        .filter(|template| !template.is_empty())
        .unwrap_or_else(|| matched.template())
}

impl HeaderValueMatch {
    fn is_valid(&self) -> bool {
        let predicates = [&self.prefix, &self.suffix, &self.contains, &self.equals];
        predicates.iter().any(|predicate| predicate.is_some())
            && predicates.iter().all(|predicate| {
                predicate
                    .as_ref()
                    .is_none_or(|text| !text.is_empty() && text.len() <= 256)
            })
    }

    /// One-line predicate summary, e.g. `前缀 https://`, for the detail page.
    fn describe(&self) -> Option<String> {
        let mut parts = Vec::new();
        for (label, text) in [
            ("前缀", &self.prefix),
            ("后缀", &self.suffix),
            ("包含", &self.contains),
            ("等于", &self.equals),
        ] {
            if let Some(text) = text {
                parts.push(format!("{label} {text}"));
            }
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn matches(&self, value: &str) -> bool {
        self.prefix
            .as_ref()
            .is_none_or(|text| value.starts_with(text.as_str()))
            && self
                .suffix
                .as_ref()
                .is_none_or(|text| value.ends_with(text.as_str()))
            && self
                .contains
                .as_ref()
                .is_none_or(|text| value.contains(text.as_str()))
            && self.equals.as_ref().is_none_or(|text| value == text)
    }
}

/// One host-rendered menu entry; the plugin and action are resolved again when it is clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderEntry {
    pub identity: String,
    pub action_id: String,
    pub title: String,
}

/// The only top-level results a header action may request from the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    Copy(String),
    OpenUrl(String),
}

pub(super) const MAX_HEADER_COPY: usize = 64 * 1024;
pub(super) const MAX_HEADER_URL: usize = 2048;


/// Menu entries for one response header. Matching and templating are declarative, so opening the
/// menu never starts a worker; a click may run a declarative action or an isolated hook.
pub fn header_menu(
    catalog: &[Plugin],
    settings: &HeaderActionSettings,
    name: &str,
    value: &str,
    status: Option<u16>,
) -> Vec<HeaderEntry> {
    let mut entries = vec![];
    for plugin in catalog {
        // Several installed versions may be listed; only the newest one contributes.
        if catalog.iter().any(|other| {
            other.family_identity() == plugin.family_identity()
                && semver::Version::parse(&other.manifest.version).ok()
                    > semver::Version::parse(&plugin.manifest.version).ok()
        }) || validate(plugin).is_err()
        {
            continue;
        }
        let identity = plugin.identity();
        for contribution in plugin
            .manifest
            .contributions
            .iter()
            .filter(|c| c.kind == HEADER_ACTION)
        {
            let Some(matched) = contribution
                .data
                .clone()
                .and_then(|data| serde_json::from_value::<HeaderMatch>(data).ok())
            else {
                continue;
            };
            // The detail page may narrow or widen the manifest header list; an unusable setting
            // hides the row instead of acting on a header the user did not choose.
            let Ok(headers) = effective_headers(settings, &identity, &contribution.id, &matched)
            else {
                continue;
            };
            if !matched.matches_with(&headers, name, value) {
                continue;
            }
            // A declarative row only appears when its effective template can produce the result.
            match matched.action {
                // An unusable copy template would only fail on click, so hide it up front.
                Some(BuiltinAction::Copy) => {
                    let template =
                        effective_template(settings, &identity, &contribution.id, &matched);
                    if expand_header_template(template, name, value, status).is_err() {
                        continue;
                    }
                }
                Some(BuiltinAction::OpenUrl) => {
                    let template =
                        effective_template(settings, &identity, &contribution.id, &matched);
                    if expand_header_template(template, name, value, status)
                        .and_then(|url| header_url(&url))
                        .is_err()
                    {
                        continue;
                    }
                }
                None => {}
            }
            entries.push(HeaderEntry {
                identity: identity.clone(),
                action_id: contribution.id.clone(),
                title: contribution.title.clone(),
            });
        }
    }
    entries
}

/// Runs a declarative action or the click hook in the supervised worker.
pub fn run_header_action(
    catalog: &[Plugin],
    settings: &HeaderActionSettings,
    entry: &HeaderEntry,
    name: &str,
    value: &str,
    status: Option<u16>,
    variables: &crate::environment::EnvironmentValues,
) -> Result<HeaderAction, String> {
    let plugin = catalog
        .iter()
        .find(|plugin| plugin.identity() == entry.identity)
        .ok_or("响应头动作所属插件已不可用")?;
    validate(plugin).map_err(|error| error.to_string())?;
    let contribution = plugin
        .manifest
        .contributions
        .iter()
        .find(|c| c.id == entry.action_id && c.kind == HEADER_ACTION)
        .ok_or("响应头动作已不可用")?;
    let matched: HeaderMatch = contribution
        .data
        .clone()
        .and_then(|data| serde_json::from_value(data).ok())
        .ok_or("响应头动作配置无效")?;
    // Re-check the effective matcher so a menu left open cannot act on a header the user excluded.
    let headers = effective_headers(settings, &entry.identity, &entry.action_id, &matched)
        .map_err(|error| format!("匹配响应头配置不可用：{error}"))?;
    if !matched.matches_with(&headers, name, value) {
        return Err("响应头动作与当前响应头不匹配".into());
    }
    // Declarative actions never start a worker and need no environment inputs.
    if let Some(action) = matched.action {
        let template = effective_template(settings, &entry.identity, &entry.action_id, &matched);
        return match action {
            BuiltinAction::Copy => {
                let text = expand_header_template(template, name, value, status)?;
                if text.is_empty() {
                    return Err("响应头内容为空，没有可复制的内容".into());
                }
                if text.len() > MAX_HEADER_COPY {
                    return Err("复制内容过大".into());
                }
                Ok(HeaderAction::Copy(text))
            }
            BuiltinAction::OpenUrl => {
                let url = expand_header_template(template, name, value, status)?;
                header_url(&url).map(HeaderAction::OpenUrl)
            }
        };
    }
    let mut inputs = BTreeMap::new();
    for key in plugin
        .manifest
        .capabilities
        .iter()
        .filter_map(|capability| capability.strip_prefix("environment.read."))
    {
        let input = variables
            .0
            .get(key)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("请在当前环境配置 {key}"))?;
        inputs.insert(key.to_owned(), input.clone());
    }
    let output = isolated(&Job {
        plugin: plugin.clone(),
        action_id: contribution.id.clone(),
        request: json!({
            "header": { "name": name, "value": value },
            "response": { "status": status },
        }),
        variables: inputs,
    })?;
    header_action_output(output)
}

pub(super) fn header_action_output(output: Value) -> Result<HeaderAction, String> {
    if let Some(error) = output.get("error").and_then(Value::as_str) {
        return Err(error.chars().take(300).collect());
    }
    match output.get("action").and_then(Value::as_str) {
        Some("copy") => {
            let text = output
                .get("text")
                .and_then(Value::as_str)
                .ok_or("插件没有返回要复制的文本")?;
            if text.is_empty() || text.len() > MAX_HEADER_COPY {
                return Err("插件返回的复制内容为空或过大".into());
            }
            Ok(HeaderAction::Copy(text.to_owned()))
        }
        Some("open-url") => {
            let url = output
                .get("url")
                .and_then(Value::as_str)
                .ok_or("插件没有返回要打开的地址")?;
            header_url(url).map(HeaderAction::OpenUrl)
        }
        _ => Err("插件返回了不支持的动作".into()),
    }
}
