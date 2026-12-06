//! Validated host contract for `collection.import` plugins (e.g. Postman Collection v2.x).

use super::model::{BodyFormat, Draft, Pair};
use base64::Engine;
use gpui_glint::plugins::{Contribution, PluginError};
use serde::Deserialize;
use serde_json::Value;

const MAX_IMPORT_REQUESTS: usize = 2000;
const MAX_IMPORT_FOLDERS: usize = 500;
const MAX_IMPORT_VARIABLES: usize = 500;
const MAX_NAME_LEN: usize = 256;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CollectionImportSpec {
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl CollectionImportSpec {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid collection import configuration".into());
        if contribution.hook.is_empty() {
            return Err(invalid());
        }
        let Some(data) = &contribution.data else {
            return Ok(Self::default());
        };
        let spec: Self = serde_json::from_value(data.clone()).map_err(|_| invalid())?;
        if spec.extensions.len() > 16
            || spec.extensions.iter().any(|ext| {
                let t = ext.trim();
                t.is_empty() || t.len() > 16 || !t.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            || spec.description.as_deref().is_some_and(|d| d.len() > 512)
        {
            return Err(invalid());
        }
        Ok(spec)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedCollection {
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub variables: Vec<ImportedVariable>,
    #[serde(default)]
    pub requests: Vec<ImportedRequest>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub converted_expressions: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedVariable {
    pub key: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedPair {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub note: String,
}

fn default_enabled() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ImportedAuth {
    Bearer {
        token: String,
    },
    Basic {
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedRequest {
    pub name: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub params: Vec<ImportedPair>,
    #[serde(default)]
    pub headers: Vec<ImportedPair>,
    #[serde(default)]
    pub cookies: Vec<ImportedPair>,
    #[serde(default)]
    pub body_format: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub form: Vec<ImportedPair>,
    #[serde(default)]
    pub extractors: Vec<ImportedPair>,
    #[serde(default)]
    pub auth: Option<ImportedAuth>,
}

fn default_method() -> String {
    "GET".into()
}

impl ImportedCollection {
    pub fn parse_output(value: Value) -> Result<Self, String> {
        let mut parsed: Self = serde_json::from_value(value)
            .map_err(|e| format!("导入插件返回的数据格式无效：{e}"))?;
        parsed.name = parsed.name.trim().chars().take(MAX_NAME_LEN).collect();
        if parsed.name.is_empty() {
            parsed.name = "导入的集合".into();
        }
        if parsed.requests.len() > MAX_IMPORT_REQUESTS {
            return Err(format!("单次最多导入 {MAX_IMPORT_REQUESTS} 个请求"));
        }
        if parsed.folders.len() > MAX_IMPORT_FOLDERS {
            return Err(format!("单次最多导入 {MAX_IMPORT_FOLDERS} 个目录"));
        }
        if parsed.variables.len() > MAX_IMPORT_VARIABLES {
            return Err(format!("单次最多导入 {MAX_IMPORT_VARIABLES} 个集合变量"));
        }
        Ok(parsed)
    }

    pub fn unique_collection_name(&self, existing: &[super::model::RequestGroups]) -> String {
        let base = self.name.trim();
        let base = if base.is_empty() {
            "导入的集合"
        } else {
            base
        };
        if !existing.iter().any(|c| c.collection == base) {
            return base.to_owned();
        }
        for n in 2..=999 {
            let candidate = format!("{base} ({n})");
            if !existing.iter().any(|c| c.collection == candidate) {
                return candidate;
            }
        }
        format!("{base} ({})", super::model::new_id())
    }
}

pub fn normalize_folder_path(raw: &str) -> String {
    raw.split('/')
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn ensure_folder_path(group: &mut super::model::RequestGroups, folder: &str) -> String {
    let normalized = normalize_folder_path(folder);
    if normalized.is_empty() {
        return String::new();
    }
    let mut current = String::new();
    for segment in normalized.split('/') {
        let next = if current.is_empty() {
            segment.to_owned()
        } else {
            format!("{current}/{segment}")
        };
        if !group.contains(&next) {
            let _ = group.add_child(&current, segment);
        }
        current = next;
    }
    current
}

fn to_pairs(items: &[ImportedPair]) -> Vec<Pair> {
    items
        .iter()
        .filter(|item| !item.key.trim().is_empty() || !item.value.is_empty())
        .map(|item| Pair {
            enabled: item.enabled,
            key: item.key.clone(),
            value: item.value.clone(),
            note: item.note.clone(),
            expires_in: String::new(),
        })
        .collect()
}

impl ImportedRequest {
    pub fn into_draft(&self) -> Draft {
        let method = match self.method.trim().to_ascii_uppercase().as_str() {
            m @ ("GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" | "WS") => {
                m.to_owned()
            }
            _ => "GET".to_owned(),
        };
        let mut headers = to_pairs(&self.headers);
        let (auth, token) = match &self.auth {
            Some(ImportedAuth::Bearer { token }) if !token.trim().is_empty() => {
                (true, token.clone())
            }
            Some(ImportedAuth::Basic { username, password }) => {
                let encoded = base64::engine::general_purpose::STANDARD
                    .encode(format!("{username}:{password}"));
                headers.push(Pair::new(
                    "Authorization",
                    &format!("Basic {encoded}"),
                    "Basic Auth",
                ));
                (false, String::new())
            }
            _ => (false, String::new()),
        };
        let body_format = if self.body_format.eq_ignore_ascii_case("urlencoded") {
            BodyFormat::UrlEncoded
        } else {
            BodyFormat::Raw
        };
        Draft {
            method,
            url: self.url.clone(),
            params: to_pairs(&self.params),
            headers,
            cookies: to_pairs(&self.cookies),
            extractors: to_pairs(&self.extractors),
            body_format,
            body: self.body.clone(),
            form: to_pairs(&self.form),
            auth,
            token,
            ..Draft::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bundled_postman() -> gpui_glint::plugins::Plugin {
        gpui_glint::plugins::Plugin::from_source(
            include_str!("../plugins/postman-import/glint-plugin.json"),
            include_str!("../plugins/postman-import/main.js"),
        )
        .unwrap()
    }

    #[test]
    fn bundled_postman_plugin_imports_nested_folders_headers_params_auth_and_vars() {
        let plugin = bundled_postman();
        crate::plugins::validate_manifest(&plugin.manifest).unwrap();

        let sample = json!({
            "info": {
                "name": "iam/risk",
                "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
            },
            "variable": [
                { "key": "host", "value": "https://api.example.com" }
            ],
            "item": [
                {
                    "name": "规则管理",
                    "item": [
                        {
                            "name": "查询规则",
                            "request": {
                                "method": "GET",
                                "header": [
                                    { "key": "X-Disabled", "value": "1", "disabled": true },
                                    { "key": "X-Kso-Token", "value": "{{token}}" }
                                ],
                                "auth": {
                                    "type": "bearer",
                                    "bearer": [{ "key": "token", "value": "secret-jwt" }]
                                },
                                "url": {
                                    "raw": "{{host}}/v7/policy?with_info=true&skip=1",
                                    "query": [
                                        { "key": "with_info", "value": "true" },
                                        { "key": "skip", "value": "1", "disabled": true }
                                    ]
                                },
                                "body": {
                                    "mode": "raw",
                                    "raw": "{\"ok\":true}"
                                }
                            }
                        }
                    ]
                }
            ]
        });

        let output = crate::plugins::run_job(crate::plugins::Job {
            plugin,
            action_id: "postman-v2".into(),
            request: json!({
                "fileName": "iam-risk.postman_collection.json",
                "content": sample.to_string()
            }),
            variables: Default::default(),
        })
        .unwrap();

        let imported = ImportedCollection::parse_output(output).unwrap();
        assert_eq!(imported.name, "iam/risk");
        assert_eq!(imported.folders, vec!["规则管理"]);
        assert_eq!(imported.variables.len(), 1);
        assert_eq!(imported.variables[0].key, "host");
        assert_eq!(imported.requests.len(), 1);

        let req = &imported.requests[0];
        assert_eq!(req.folder, "规则管理");
        assert_eq!(req.url, "{{host}}/v7/policy");
        let draft = req.into_draft();
        assert_eq!(draft.method, "GET");
        assert!(draft.auth);
        assert_eq!(draft.token, "secret-jwt");
        assert_eq!(draft.params.len(), 2);
        assert!(draft.params[0].enabled);
        assert!(!draft.params[1].enabled);
        assert_eq!(draft.headers.len(), 2);
        assert!(!draft.headers[0].enabled);
        assert!(draft.headers[1].enabled);
        assert_eq!(draft.body, "{\"ok\":true}");
    }

    #[test]
    fn bundled_postman_plugin_imports_real_iam_risk_collection_if_present() {
        let path = std::path::Path::new(r"C:\Users\WPS\Downloads\iam-risk.postman_collection.json");
        let Ok(content) = std::fs::read_to_string(path) else {
            return;
        };
        let plugin = bundled_postman();
        let output = crate::plugins::run_job(crate::plugins::Job {
            plugin,
            action_id: "postman-v2".into(),
            request: json!({
                "fileName": "iam-risk.postman_collection.json",
                "content": content
            }),
            variables: Default::default(),
        })
        .unwrap();
        let imported = ImportedCollection::parse_output(output).unwrap();
        assert_eq!(imported.name, "iam/risk");
        assert!(!imported.requests.is_empty());
        // Generic prerequest expression conversion should convert `pm.variables.set(..., Math.floor(Date.now() / 1000))`
        // into `{{timestamp()}}`, and report remaining custom signing scripts via warnings.
        assert!(imported.converted_expressions > 0);
        assert!(
            imported
                .requests
                .iter()
                .any(|req| req.body.contains("{{timestamp()}}"))
        );
        assert!(!imported.warnings.is_empty());
        let mut group =
            crate::model::RequestGroups::create_collection(&imported.name, &[]).unwrap();
        for folder in &imported.folders {
            ensure_folder_path(&mut group, folder);
        }
        for req in &imported.requests {
            let folder = ensure_folder_path(&mut group, &req.folder);
            assert!(group.contains(&folder));
            let draft = req.into_draft();
            assert!(!draft.method.is_empty());
        }
    }

    #[test]
    fn postman_importer_generically_converts_dynamic_vars_prerequest_and_test_extractors() {
        let plugin = bundled_postman();
        let sample = json!({
            "info": { "name": "Generic Scripts" },
            "item": [
                {
                    "name": "Create Session",
                    "event": [
                        {
                            "listen": "prerequest",
                            "script": {
                                "exec": [
                                    "// comment: pm.variables.set('ignored', Date.now());",
                                    "pm.variables.set('ts_sec', Math.floor(Date.now() / 1000));",
                                    "pm.environment.set('ts_ms', Date.now());",
                                    "pm.variables.set('req_id', crypto.randomUUID());"
                                ]
                            }
                        },
                        {
                            "listen": "test",
                            "script": {
                                "exec": [
                                    "const res = pm.response.json();",
                                    "pm.environment.set('access_token', res.data.auth.token);"
                                ]
                            }
                        }
                    ],
                    "request": {
                        "method": "POST",
                        "header": [
                            { "key": "X-Request-Id", "value": "{{req_id}}" },
                            { "key": "X-Trace", "value": "{{$guid}}" }
                        ],
                        "url": {
                            "raw": "{{host}}/sessions?t={{ts_sec}}&ms={{ts_ms}}"
                        },
                        "body": {
                            "mode": "raw",
                            "raw": "{\"at\": {{$timestamp}}, \"iso\": \"{{$isoTimestamp}}\", \"sec\": {{ts_sec}}}"
                        }
                    }
                }
            ]
        });
        let output = crate::plugins::run_job(crate::plugins::Job {
            plugin,
            action_id: "postman-v2".into(),
            request: json!({
                "fileName": "generic.json",
                "content": sample.to_string()
            }),
            variables: Default::default(),
        })
        .unwrap();
        let imported = ImportedCollection::parse_output(output).unwrap();
        assert!(
            imported.warnings.is_empty(),
            "warnings: {:?}",
            imported.warnings
        );
        let draft = imported.requests[0].into_draft();
        assert_eq!(
            draft.url,
            "{{host}}/sessions?t={{timestamp()}}&ms={{timestamp_ms()}}"
        );
        assert_eq!(draft.headers[0].value, "{{uuid()}}");
        assert_eq!(draft.headers[1].value, "{{uuid()}}");
        assert_eq!(
            draft.body,
            "{\"at\": {{timestamp()}}, \"iso\": \"{{now()}}\", \"sec\": {{timestamp()}}}"
        );
        assert_eq!(draft.extractors.len(), 1);
        assert_eq!(draft.extractors[0].key, "access_token");
        assert_eq!(draft.extractors[0].value, "$.data.auth.token");
    }
}
