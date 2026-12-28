use gpui_glint::components::Icon;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Profile isolation strategy for persistent WebView storage (cookies, localStorage, IndexedDB).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "name", rename_all = "snake_case")]
pub enum ProfileScope {
    /// Shares cookies/sessions across apps (convenient for Google/SSO login).
    Shared,
    /// Isolated data directory keyed by a sanitized profile name.
    Isolated(String),
}

impl Default for ProfileScope {
    fn default() -> Self {
        Self::Shared
    }
}

impl ProfileScope {
    pub fn dir_key(&self, app_id: &str) -> String {
        match self {
            Self::Shared => "default".to_owned(),
            Self::Isolated(name) => {
                let cleaned = sanitize_key(name);
                if cleaned.is_empty() {
                    format!("app_{}", sanitize_key(app_id))
                } else {
                    cleaned
                }
            }
        }
    }
}

/// Security policy controlling script/style injection for a mounted WebApp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TweakPolicy {
    /// Zero-injection pure mode: skips host runtime, IPC handler, and all plugin tweaks.
    Disabled,
    /// Safe default: allows CSS-only visual tweaks (no plugin JS execution).
    #[default]
    StyleOnly,
    /// Allows both CSS and plugin JS tweaks plus toolbar actions.
    Full,
}

impl TweakPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "纯净模式",
            Self::StyleOnly => "仅样式",
            Self::Full => "完整微调",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Disabled => Self::StyleOnly,
            Self::StyleOnly => Self::Full,
            Self::Full => Self::Disabled,
        }
    }

    pub fn allows_script(self) -> bool {
        matches!(self, Self::Full)
    }
}

/// Optional per-app proxy configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "url", rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Custom(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebAppIcon {
    Sparkles,
    MessageCircle,
    #[default]
    Globe,
    Compass,
    Wand,
    Link,
    Code,
}

impl WebAppIcon {
    pub fn to_icon(self) -> Icon {
        match self {
            Self::Sparkles => Icon::Sparkles,
            Self::MessageCircle => Icon::MessageCircle,
            Self::Globe => Icon::Globe,
            Self::Compass => Icon::Compass,
            Self::Wand => Icon::Wand,
            Self::Link => Icon::Link,
            Self::Code => Icon::Code,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "sparkles" | "gemini" | "ai" => Self::Sparkles,
            "message" | "message_circle" | "chat" | "chatgpt" => Self::MessageCircle,
            "compass" | "deepseek" => Self::Compass,
            "wand" => Self::Wand,
            "link" => Self::Link,
            "code" => Self::Code,
            _ => Self::Globe,
        }
    }
}

/// Declarative definition of a mounted Web application (builtin or user-defined).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebAppSpec {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub icon: WebAppIcon,
    #[serde(default)]
    pub profile: ProfileScope,
    /// Hostnames permitted to open OAuth/login popups inside the WebView instead of external browser.
    #[serde(default)]
    pub auth_domains: Vec<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub proxy: ProxyMode,
    #[serde(default)]
    pub tweak_policy: TweakPolicy,
    #[serde(default = "default_true")]
    pub keep_alive: bool,
    #[serde(default)]
    pub builtin: bool,
}

fn default_true() -> bool {
    true
}

impl WebAppSpec {
    pub fn builtin_presets() -> Vec<Self> {
        vec![
            Self {
                id: "gemini".to_owned(),
                name: "Gemini".to_owned(),
                url: "https://gemini.google.com/app".to_owned(),
                icon: WebAppIcon::Sparkles,
                profile: ProfileScope::Shared,
                auth_domains: vec![
                    "gemini.google.com".into(),
                    "accounts.google.com".into(),
                    "google.com".into(),
                    "g.co".into(),
                ],
                user_agent: None,
                proxy: ProxyMode::System,
                tweak_policy: TweakPolicy::StyleOnly,
                keep_alive: true,
                builtin: true,
            },
            Self {
                id: "chatgpt".to_owned(),
                name: "ChatGPT".to_owned(),
                url: "https://chatgpt.com".to_owned(),
                icon: WebAppIcon::MessageCircle,
                profile: ProfileScope::Shared,
                auth_domains: vec![
                    "chatgpt.com".into(),
                    "auth.openai.com".into(),
                    "auth0.openai.com".into(),
                    "challenges.cloudflare.com".into(),
                    "accounts.google.com".into(),
                    "appleid.apple.com".into(),
                    "login.microsoftonline.com".into(),
                ],
                user_agent: None,
                proxy: ProxyMode::System,
                tweak_policy: TweakPolicy::StyleOnly,
                keep_alive: true,
                builtin: true,
            },
            Self {
                id: "deepseek".to_owned(),
                name: "DeepSeek".to_owned(),
                url: "https://chat.deepseek.com".to_owned(),
                icon: WebAppIcon::Compass,
                profile: ProfileScope::Shared,
                auth_domains: vec![
                    "chat.deepseek.com".into(),
                    "deepseek.com".into(),
                    "accounts.google.com".into(),
                ],
                user_agent: None,
                proxy: ProxyMode::System,
                tweak_policy: TweakPolicy::StyleOnly,
                keep_alive: true,
                builtin: true,
            },
            Self::deepseek_harness(),
        ]
    }

    pub(crate) fn deepseek_harness() -> Self {
        Self {
            id: crate::harness::ID.into(),
            name: "DeepSeek Harness".into(),
            url: crate::harness::URL.into(),
            icon: WebAppIcon::Code,
            profile: ProfileScope::Isolated(crate::harness::ID.into()),
            auth_domains: Vec::new(),
            user_agent: None,
            proxy: ProxyMode::System,
            tweak_policy: TweakPolicy::Disabled,
            keep_alive: true,
            builtin: true,
        }
    }

    pub fn host(&self) -> Option<String> {
        extract_host(&self.url)
    }

    /// Returns true if a popup/new-window target URL belongs to this app or its auth domains.
    pub fn allows_in_app_popup(&self, target_url: &str) -> bool {
        let Some(host) = extract_host(target_url) else {
            return false;
        };
        if let Some(app_host) = self.host()
            && host_matches(&host, &app_host)
        {
            return true;
        }
        self.auth_domains
            .iter()
            .any(|allowed| host_matches(&host, allowed))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebTweakToolbarAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
}

/// Plugin-provided UI tweak targeting one or more mounted WebApps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebTweakSpec {
    pub plugin_id: String,
    pub contribution_id: String,
    pub title: String,
    #[serde(default)]
    pub app_ids: Vec<String>,
    #[serde(default)]
    pub url_patterns: Vec<String>,
    #[serde(default)]
    pub hide_selectors: Vec<String>,
    #[serde(default)]
    pub css: String,
    #[serde(default)]
    pub js: Option<String>,
    /// Hosts granted by `web.tweak.script[:<host>]` capabilities in the plugin manifest.
    #[serde(default)]
    pub allowed_script_hosts: Vec<String>,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default)]
    pub toolbar_actions: Vec<WebTweakToolbarAction>,
}

impl WebTweakSpec {
    /// Unique stable key for DOM style tags & plugin runtime registration.
    pub fn runtime_key(&self) -> String {
        format!("{}::{}", self.plugin_id, self.contribution_id)
    }

    /// Combined CSS from `hide_selectors` and `css`.
    pub fn combined_css(&self) -> String {
        let mut out = String::new();
        let selectors: Vec<&str> = self
            .hide_selectors
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !selectors.is_empty() {
            out.push_str(&selectors.join(", "));
            out.push_str(" { display: none !important; }\n");
        }
        if !self.css.trim().is_empty() {
            out.push_str(&self.css);
        }
        out
    }

    pub fn matches(&self, app_id: &str, url: &str) -> bool {
        matches_app_or_url(&self.app_ids, &self.url_patterns, app_id, url)
    }

    /// Runtime guard verifying the plugin's declared `web.tweak.script:<host>` capability
    /// permits injecting JS on the given page URL.
    pub fn allows_script_on(&self, url: &str) -> bool {
        let Some(host) = extract_host(url) else {
            return false;
        };
        self.allowed_script_hosts
            .iter()
            .any(|allowed| allowed == "*" || host_matches(&host, allowed))
    }
}

pub fn matches_app_or_url(
    app_ids: &[String],
    url_patterns: &[String],
    app_id: &str,
    url: &str,
) -> bool {
    if app_ids.is_empty() && url_patterns.is_empty() {
        return false;
    }
    let app_match = !app_ids.is_empty()
        && app_ids
            .iter()
            .any(|id| id == "*" || id.eq_ignore_ascii_case(app_id));
    let url_match = !url_patterns.is_empty()
        && url_patterns
            .iter()
            .any(|pattern| wildcard_match(pattern, url));
    app_match || url_match
}

pub fn sanitize_key(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(48)
        .collect()
}

pub fn extract_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = host_port.split(':').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

pub fn host_matches(host: &str, pattern: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let pattern = pattern.trim().to_ascii_lowercase();
    let pattern = pattern.strip_prefix("*.").unwrap_or(&pattern);
    host == pattern || host.ends_with(&format!(".{pattern}"))
}

/// Simple glob matcher supporting `*` wildcards (for URL patterns like `https://gemini.google.com/*`).
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweak_matching_supports_app_ids_and_url_wildcards() {
        let tweak = WebTweakSpec {
            plugin_id: "org.test.tweak".into(),
            contribution_id: "compact".into(),
            title: "Compact".into(),
            app_ids: vec!["gemini".into()],
            url_patterns: vec!["https://chatgpt.com/*".into()],
            hide_selectors: vec![".banner".into(), "footer".into()],
            css: "body { font-size: 14px; }".into(),
            js: None,
            allowed_script_hosts: vec!["gemini.google.com".into()],
            settings: BTreeMap::new(),
            toolbar_actions: vec![],
        };
        assert!(tweak.matches("gemini", "https://gemini.google.com/app"));
        assert!(tweak.matches("custom", "https://chatgpt.com/c/123"));
        assert!(!tweak.matches("deepseek", "https://chat.deepseek.com/"));
        assert!(tweak.allows_script_on("https://gemini.google.com/app"));
        assert!(!tweak.allows_script_on("https://chatgpt.com/c/123"));
        assert!(tweak.combined_css().contains(".banner, footer { display: none !important; }"));
    }

    #[test]
    fn popup_policy_allows_auth_domains_and_denies_external() {
        let gemini = &WebAppSpec::builtin_presets()[0];
        assert!(gemini.allows_in_app_popup("https://accounts.google.com/o/oauth2/v2/auth"));
        assert!(gemini.allows_in_app_popup("https://gemini.google.com/app/abc"));
        assert!(!gemini.allows_in_app_popup("https://github.com/yanguiyuan/gpui-glint"));
    }
}
