use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxySettings {
    #[serde(default)]
    pub listener: ProxyListenerSettings,
    pub enabled: bool,
    #[serde(default)]
    pub built_in: bool,
    #[serde(default)]
    pub mappings: Vec<HostMapping>,
    pub url: String,
    pub skip_tls_verification: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyListenerSettings {
    // Zero lets the OS choose and reserve a free port at bind time.
    pub port: u16,
    pub allow_lan: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProxyProfile {
    pub id: String,
    pub name: String,
    pub settings: ProxySettings,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostMapping {
    pub domain: String,
    pub ip: String,
}
impl HostMapping {
    /// Parse hosts syntax atomically. Later entries for the same domain win.
    pub fn parse_hosts(text: &str) -> Result<Vec<Self>, String> {
        let mut mappings: Vec<Self> = Vec::new();
        let mut indices = std::collections::HashMap::new();
        for (line_index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut fields = line.split_whitespace();
            let ip = fields.next().unwrap();
            let domains: Vec<_> = fields.collect();
            if domains.is_empty() {
                return Err(format!("第 {} 行：IP 后缺少域名", line_index + 1));
            }
            for domain in domains {
                let mapping = Self {
                    domain: domain.into(),
                    ip: ip.into(),
                };
                let (domain, address) = mapping
                    .address()
                    .map_err(|error| format!("第 {} 行：{error}", line_index + 1))?;
                let mapping = Self {
                    domain: domain.clone(),
                    ip: address.ip().to_string(),
                };
                if let Some(&index) = indices.get(&domain) {
                    mappings[index] = mapping;
                } else {
                    indices.insert(domain, mappings.len());
                    mappings.push(mapping);
                }
            }
        }
        if mappings.is_empty() {
            return Err("未找到映射，请复制 IP 域名 格式的 Hosts 文本".into());
        }
        Ok(mappings)
    }

    pub(super) fn format_hosts(mappings: impl IntoIterator<Item = Self>) -> Result<String, String> {
        let newline = if cfg!(windows) { "\r\n" } else { "\n" };
        let mut text = String::new();
        let mut domains = std::collections::HashSet::new();
        for (index, mapping) in mappings.into_iter().enumerate() {
            if mapping.domain.trim().is_empty() && mapping.ip.trim().is_empty() {
                continue;
            }
            let (domain, address) = mapping
                .address()
                .map_err(|error| format!("第 {} 条映射：{error}", index + 1))?;
            if domains.contains(&domain) {
                return Err(format!("映射表中存在重复域名：{domain}"));
            }
            text.push_str(&format!("{}\t{domain}{newline}", address.ip()));
            domains.insert(domain);
        }
        if text.is_empty() {
            return Err("没有可导出的 Hosts 映射".into());
        }
        Ok(text)
    }

    pub(crate) fn address(&self) -> Result<(String, std::net::SocketAddr), String> {
        let domain = self
            .domain
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if domain.is_empty()
            || domain.len() > 253
            || domain.parse::<std::net::IpAddr>().is_ok()
            || domain.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
            })
        {
            return Err("映射域名无效，请填写纯域名，不包含协议、端口或路径".into());
        }
        let ip = self
            .ip
            .trim()
            .parse::<std::net::IpAddr>()
            .map_err(|_| "映射 IP 无效，请填写 IPv4 或 IPv6 地址")?;
        Ok((domain, std::net::SocketAddr::new(ip, 0)))
    }
}
impl ProxySettings {
    pub(super) fn is_unconfigured(&self) -> bool {
        // Older workspaces serialized 8899 even for empty environment proxies.
        matches!(self.listener.port, 0 | 8899)
            && !self.listener.allow_lan
            && !self.enabled
            && !self.built_in
            && self.mappings.is_empty()
            && self.url.is_empty()
            && !self.skip_tls_verification
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.built_in {
            let mut domains = std::collections::HashSet::new();
            for mapping in &self.mappings {
                let (domain, _) = mapping.address()?;
                if !domains.insert(domain) {
                    return Err("映射表中存在重复域名".into());
                }
            }
            return Ok(());
        }
        let url = reqwest::Url::parse(self.url.trim())
            .map_err(|_| "请输入完整的代理地址，例如 http://127.0.0.1:7890")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/" && !url.path().is_empty()
        {
            return Err("代理地址须为 HTTP / HTTPS 地址，不包含路径、查询参数或片段".into());
        }
        Ok(())
    }
    pub fn apply(
        &self,
        mut builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::ClientBuilder, String> {
        self.validate()?;
        if self.enabled {
            if self.built_in {
                for mapping in &self.mappings {
                    let (domain, address) = mapping.address()?;
                    builder = builder.resolve(&domain, address);
                }
            } else {
                builder = builder
                    .proxy(reqwest::Proxy::all(self.url.trim()).map_err(|_| "代理地址无效")?);
            }
        }
        Ok(builder)
    }
    pub fn to_http_proxy(&self) -> Result<Option<glint_http::ProxyConfig>, String> {
        self.validate()?;
        if !self.enabled {
            return Ok(None);
        }
        if self.built_in {
            let mut mappings = Vec::with_capacity(self.mappings.len());
            for mapping in &self.mappings {
                let (domain, address) = mapping.address()?;
                mappings.push(glint_http::ProxyMapping { domain, address });
            }
            Ok(Some(glint_http::ProxyConfig {
                url: String::new(),
                built_in_mappings: mappings,
                skip_tls_verification: false,
            }))
        } else {
            Ok(Some(glint_http::ProxyConfig {
                url: self.url.trim().to_owned(),
                built_in_mappings: Vec::new(),
                skip_tls_verification: false,
            }))
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variable {
    pub id: u64,
    pub name: String,
    pub value: String,
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentVariables {
    pub variables: Vec<Variable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default)]
    pub proxy_id: Option<String>,
    #[serde(default)]
    pub proxy: ProxySettings,
    next_id: u64,
}
impl EnvironmentVariables {
    pub fn validate(&self) -> Result<(), String> {
        self.proxy.validate()?;
        let rows = self
            .variables
            .iter()
            .map(|v| (v.name.clone(), v.value.clone(), v.secret))
            .collect::<Vec<_>>();
        Self::default().replace(&rows)?;
        let mut ids = std::collections::HashSet::new();
        if self
            .variables
            .iter()
            .any(|v| v.id >= self.next_id || !ids.insert(v.id))
        {
            return Err("环境变量 ID 无效或重复".into());
        }
        Ok(())
    }

    /// Validate the complete table before replacing saved values, including renames.
    pub fn replace(&mut self, rows: &[(String, String, bool)]) -> Result<(), String> {
        let mut replacement = Self {
            variables: vec![],
            parent: self.parent.clone(),
            proxy: self.proxy.clone(),
            proxy_id: self.proxy_id.clone(),
            next_id: 0,
        };
        for (name, value, secret) in rows {
            let id = replacement.save(None, name, value, *secret)?;
            // Keep expiration when an unrelated editor save leaves this value unchanged.
            replacement
                .variables
                .iter_mut()
                .find(|v| v.id == id)
                .unwrap()
                .expires_at = self
                .variables
                .iter()
                .find(|v| v.name == name.trim() && v.value == *value)
                .and_then(|v| v.expires_at);
        }
        *self = replacement;
        Ok(())
    }
    #[cfg(test)]
    pub fn new(base_url: &str) -> Self {
        let mut environment = Self {
            variables: vec![],
            parent: None,
            proxy: ProxySettings::default(),
            proxy_id: None,
            next_id: 0,
        };
        for (name, value, secret) in [
            ("base_url", base_url, false),
            ("workspace_id", "ws_personal", false),
            ("api_token", "", true),
        ] {
            environment.save(None, name, value, secret).unwrap();
        }
        environment
    }
    pub fn save(
        &mut self,
        id: Option<u64>,
        name: &str,
        value: &str,
        secret: bool,
    ) -> Result<u64, String> {
        let name = name.trim();
        let mut chars = name.chars();
        if !chars
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
            || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return Err("变量名须以字母或下划线开头，仅含字母、数字和下划线".into());
        }
        if self
            .variables
            .iter()
            .any(|variable| variable.name == name && Some(variable.id) != id)
        {
            return Err("当前环境中已存在同名变量".into());
        }
        if let Some(id) = id {
            let variable = self
                .variables
                .iter_mut()
                .find(|variable| variable.id == id)
                .ok_or("变量不存在")?;
            variable.name = name.into();
            if variable.value != value {
                variable.expires_at = None;
            }
            variable.value = value.into();
            variable.secret = secret;
            return Ok(id);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.variables.push(Variable {
            id,
            name: name.into(),
            value: value.into(),
            secret,
            expires_at: None,
        });
        Ok(id)
    }
    #[cfg(test)]
    pub fn remove(&mut self, id: u64) -> Option<Variable> {
        let index = self
            .variables
            .iter()
            .position(|variable| variable.id == id)?;
        Some(self.variables.remove(index))
    }
    pub fn values(&self) -> EnvironmentValues {
        EnvironmentValues::new(
            self.variables
                .iter()
                .map(|variable| (variable.name.clone(), variable.value.clone()))
                .collect(),
        )
    }
}
#[derive(Clone)]
pub struct EnvironmentValues(
    pub BTreeMap<String, String>,
    pub BTreeMap<String, super::model::FileVariable>,
    FileSnapshots,
);

type FileSnapshots =
    std::sync::Arc<std::sync::Mutex<BTreeMap<String, Result<super::model::BinaryBody, String>>>>;
impl EnvironmentValues {
    pub fn new(values: BTreeMap<String, String>) -> Self {
        Self(values, BTreeMap::new(), Default::default())
    }

    pub(super) fn file(&self, name: &str) -> Result<super::model::BinaryBody, String> {
        let file = self
            .1
            .get(name)
            .ok_or_else(|| format!("未定义集合文件变量：{name}"))?;
        self.2
            .lock()
            .map_err(|_| "无法读取文件变量")?
            .entry(name.into())
            .or_insert_with(|| file.snapshot())
            .clone()
    }

    pub(super) fn share_files_from(&mut self, source: &Self) {
        self.1 = source.1.clone();
        self.2 = source.2.clone();
    }

    #[cfg(test)]
    pub fn resolve(&self, input: &str) -> Result<String, String> {
        super::template::TemplateResolver::new(self).resolve(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_crud_validates_names_preserves_ids_and_isolates_environments() {
        let mut a = EnvironmentVariables::new("http://localhost");
        let b = EnvironmentVariables::new("https://example.com");
        let id = a.save(None, " customer_id ", "customer_1", false).unwrap();
        assert_eq!(a.values().resolve("{{customer_id}}").unwrap(), "customer_1");
        assert!(b.values().resolve("{{customer_id}}").is_err());
        assert!(a.save(None, "customer_id", "duplicate", false).is_err());
        for name in ["", "bad name", "1bad", "{{bad}}", "坏名字"] {
            assert!(a.save(None, name, "", false).is_err());
        }
        assert_eq!(
            a.save(Some(id), "account_id", "account_2", true).unwrap(),
            id
        );
        assert!(a.values().resolve("{{customer_id}}").is_err());
        assert_eq!(a.values().resolve("{{account_id}}").unwrap(), "account_2");
        assert!(
            a.variables
                .iter()
                .find(|variable| variable.id == id)
                .unwrap()
                .secret
        );
        assert!(a.save(Some(id), "base_url", "bad", false).is_err());
        let removed = a.remove(id).unwrap();
        assert_eq!(removed.name, "account_id");
        assert!(a.values().resolve("{{account_id}}").is_err());
        assert!(a.remove(id).is_none());
        assert!(a.save(Some(id), "missing", "", false).is_err());
        let base = a
            .variables
            .iter()
            .find(|variable| variable.name == "base_url")
            .unwrap()
            .id;
        a.remove(base).unwrap();
        assert!(a.values().resolve("{{base_url}}").is_err());
    }
    #[test]
    fn table_save_is_atomic_supports_name_swaps_and_removes_deleted_rows() {
        let mut env = EnvironmentVariables::new("https://example.com");
        let before = env.variables.clone();
        assert!(
            env.replace(&[
                ("valid".into(), "one".into(), false),
                ("valid".into(), "two".into(), false)
            ])
            .is_err()
        );
        assert_eq!(env.variables, before);
        env.replace(&[
            ("workspace_id".into(), "https://example.com".into(), false),
            ("base_url".into(), "ws_personal".into(), true),
        ])
        .unwrap();
        assert_eq!(env.values().resolve("{{base_url}}").unwrap(), "ws_personal");
        assert!(
            env.variables
                .iter()
                .find(|v| v.name == "base_url")
                .unwrap()
                .secret
        );
        assert!(env.values().resolve("{{api_token}}").is_err());
        env.replace(&[]).unwrap();
        assert!(env.variables.is_empty());
    }
    #[test]
    fn nested_variables_detect_cycles_empty_values_and_missing_references() {
        let mut a = EnvironmentVariables::new("http://localhost");
        a.save(None, "host", "example.com", false).unwrap();
        let base = a.variables[0].id;
        a.save(Some(base), "base_url", "https://{{host}}", false)
            .unwrap();
        assert_eq!(
            a.values().resolve("{{base_url}}/{{host}}").unwrap(),
            "https://example.com/example.com"
        );
        let host = a
            .variables
            .iter()
            .find(|variable| variable.name == "host")
            .unwrap()
            .id;
        a.save(Some(host), "host", "{{base_url}}", false).unwrap();
        assert!(
            a.values()
                .resolve("{{base_url}}")
                .err()
                .unwrap()
                .contains("循环")
        );
        assert!(a.values().resolve("{{missing}}").is_err());
        assert!(a.values().resolve("{{host").is_err());
        assert!(a.values().resolve("{{api_token}}").is_err());
    }
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    #[test]
    fn built_in_proxy_validates_domains_ipv4_ipv6_and_legacy_defaults() {
        let mut settings = ProxySettings {
            enabled: true,
            built_in: true,
            mappings: vec![
                HostMapping {
                    domain: "API.Example.test".into(),
                    ip: "127.0.0.1".into(),
                },
                HostMapping {
                    domain: "ipv6.test".into(),
                    ip: "::1".into(),
                },
            ],
            ..Default::default()
        };
        assert!(settings.validate().is_ok());
        settings.mappings.push(HostMapping {
            domain: "api.example.test.".into(),
            ip: "10.0.0.1".into(),
        });
        assert!(settings.validate().is_err());
        settings.mappings.pop();
        for domain in [
            "https://api.test",
            "api.test:80",
            "*.test",
            "bad/path",
            "a..test",
            "-bad.test",
            "127.0.0.1",
        ] {
            settings.mappings[0].domain = domain.into();
            assert!(settings.validate().is_err(), "{domain}");
        }
        settings.mappings[0].domain = "api.test".into();
        settings.mappings[0].ip = "127.0.0.1:8080".into();
        assert!(settings.validate().is_err());
        let legacy: ProxySettings = serde_json::from_str(
            r#"{"enabled":true,"url":"http://127.0.0.1:7890","skip_tls_verification":false}"#,
        )
        .unwrap();
        assert!(!legacy.built_in && legacy.mappings.is_empty());
        assert!(legacy.validate().is_ok());
    }
    #[test]
    fn hosts_import_expands_aliases_comments_ipv6_and_last_entry_wins() {
        let mappings = HostMapping::parse_hosts("\u{feff}# hosts\r\n10.0.0.1 host-a.test host-b.test example.test # aliases\r\n\r\n::1\tLOCAL.test. ipv6.test\n10.0.0.9 host-b.test\n").unwrap();
        assert_eq!(mappings.len(), 5);
        assert_eq!(
            mappings[0],
            HostMapping {
                domain: "host-a.test".into(),
                ip: "10.0.0.1".into()
            }
        );
        assert_eq!(mappings[1].ip, "10.0.0.9");
        assert_eq!(
            mappings[3],
            HostMapping {
                domain: "local.test".into(),
                ip: "::1".into()
            }
        );
    }
    #[test]
    fn hosts_import_rejects_bad_rows_with_line_numbers_and_empty_input() {
        for line in [
            "bad-ip api.test",
            "127.0.0.1",
            "127.0.0.1 https://api.test",
            "127.0.0.1 *.test",
        ] {
            let error =
                HostMapping::parse_hosts(&format!("# comment\n127.0.0.1 valid.test\n{line}"))
                    .unwrap_err();
            assert!(error.contains("第 3 行"), "{error}");
        }
        assert!(HostMapping::parse_hosts("# only comments\n\n").is_err());
    }
}
