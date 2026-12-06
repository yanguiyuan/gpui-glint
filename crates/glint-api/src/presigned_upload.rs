//! Declarative two-step presigned file upload: local metadata/hash + host-managed streaming PUT/POST.

use gpui_glint::plugins::{Contribution, PluginError};
use reqwest::{
    Method, Url,
    header::{HeaderName, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use serde_json_path::JsonPath;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::PathBuf};

const MAX_FIELD_LEN: usize = 128;
const MAX_PATH_LEN: usize = 512;
const MAX_LABEL_LEN: usize = 64;
const MAX_MATCH_RULES: usize = 16;
const HASH_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RequestMatch {
    /// Allowed HTTP methods (e.g. `["POST"]`); empty matches any method.
    #[serde(default)]
    pub methods: Vec<String>,
    /// Case-insensitive substrings matched against the request URL.
    #[serde(default)]
    pub url_contains: Vec<String>,
    /// Case-insensitive suffixes matched against the request URL path (before `?`).
    #[serde(default)]
    pub url_suffix: Vec<String>,
}

impl RequestMatch {
    fn validate(&self) -> Result<(), ()> {
        if self.methods.len() > MAX_MATCH_RULES
            || self.url_contains.len() > MAX_MATCH_RULES
            || self.url_suffix.len() > MAX_MATCH_RULES
        {
            return Err(());
        }
        if self.methods.is_empty() && self.url_contains.is_empty() && self.url_suffix.is_empty() {
            return Err(());
        }
        for method in &self.methods {
            let trimmed = method.trim();
            if trimmed.is_empty()
                || trimmed.len() > 16
                || !trimmed.bytes().all(|b| b.is_ascii_alphabetic())
            {
                return Err(());
            }
        }
        for pattern in self.url_contains.iter().chain(self.url_suffix.iter()) {
            let trimmed = pattern.trim();
            if trimmed.is_empty() || trimmed.len() > MAX_PATH_LEN {
                return Err(());
            }
        }
        Ok(())
    }

    pub fn matches(&self, method: &str, url: &str) -> bool {
        if !self.methods.is_empty()
            && !self
                .methods
                .iter()
                .any(|m| m.trim().eq_ignore_ascii_case(method.trim()))
        {
            return false;
        }
        let lower_url = url.trim().to_ascii_lowercase();
        let path_part = lower_url
            .split(['?', '#'])
            .next()
            .unwrap_or(&lower_url)
            .trim_end_matches('/');
        let has_url_rules = !self.url_contains.is_empty() || !self.url_suffix.is_empty();
        if !has_url_rules {
            return true;
        }
        let contains_match = self
            .url_contains
            .iter()
            .any(|pat| lower_url.contains(&pat.trim().to_ascii_lowercase()));
        let suffix_match = self.url_suffix.iter().any(|pat| {
            let p = pat.trim().trim_end_matches('/').to_ascii_lowercase();
            !p.is_empty() && path_part.ends_with(&p)
        });
        contains_match || suffix_match
    }

    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.methods.is_empty() {
            parts.push(
                self.methods
                    .iter()
                    .map(|m| m.trim().to_ascii_uppercase())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
        let url_rules: Vec<&str> = self
            .url_contains
            .iter()
            .chain(self.url_suffix.iter())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !url_rules.is_empty() {
            parts.push(url_rules.join(" 或 "));
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChecksumAlgorithm {
    #[default]
    Sha256,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PresignedRequestFields {
    #[serde(default = "default_file_name_field")]
    pub file_name: Option<String>,
    #[serde(default = "default_file_size_field")]
    pub file_size: Option<String>,
    #[serde(default = "default_checksum_field")]
    pub checksum: Option<String>,
}

impl Default for PresignedRequestFields {
    fn default() -> Self {
        Self {
            file_name: default_file_name_field(),
            file_size: default_file_size_field(),
            checksum: default_checksum_field(),
        }
    }
}

fn default_file_name_field() -> Option<String> {
    Some("file_name".into())
}

fn default_file_size_field() -> Option<String> {
    Some("file_size".into())
}

fn default_checksum_field() -> Option<String> {
    Some("checksum".into())
}

fn default_upload_method() -> String {
    "PUT".into()
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PresignedResponseSpec {
    /// JSONPath resolving to the presigned upload URL string.
    pub url: String,
    /// Optional JSONPath resolving to the HTTP method (`PUT` / `POST`).
    #[serde(default)]
    pub method: Option<String>,
    /// Fallback HTTP method when `method` is absent or empty.
    #[serde(default = "default_upload_method")]
    pub default_method: String,
    /// Optional JSONPath resolving to a JSON object of upload request headers.
    #[serde(default)]
    pub headers: Option<String>,
    /// Optional JSONPath resolving to a JSON object of query parameters.
    #[serde(default)]
    pub params: Option<String>,
    /// Optional JSONPath resolving to the uploaded file identifier (e.g. `storage_key`).
    #[serde(default)]
    pub result: Option<String>,
    /// Display label for `result` (e.g. `storage_key`).
    #[serde(default)]
    pub result_label: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PresignedUploadSpec {
    #[serde(default)]
    pub request_match: Option<RequestMatch>,
    #[serde(default)]
    pub request_fields: PresignedRequestFields,
    #[serde(default)]
    pub checksum_algorithm: ChecksumAlgorithm,
    pub response: PresignedResponseSpec,
}

impl PresignedUploadSpec {
    pub fn parse(contribution: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("Invalid presigned upload configuration".into());
        if !contribution.hook.is_empty() {
            return Err(invalid());
        }
        let spec: Self = serde_json::from_value(contribution.data.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        spec.validate().map_err(|_| invalid())?;
        Ok(spec)
    }

    fn validate(&self) -> Result<(), ()> {
        if let Some(matcher) = &self.request_match {
            matcher.validate()?;
        }
        validate_optional_field(self.request_fields.file_name.as_deref())?;
        validate_optional_field(self.request_fields.file_size.as_deref())?;
        validate_optional_field(self.request_fields.checksum.as_deref())?;
        validate_json_path(&self.response.url)?;
        if let Some(method) = &self.response.method {
            validate_json_path(method)?;
        }
        parse_upload_method(&self.response.default_method).map_err(|_| ())?;
        if let Some(headers) = &self.response.headers {
            validate_json_path(headers)?;
        }
        if let Some(params) = &self.response.params {
            validate_json_path(params)?;
        }
        if let Some(result) = &self.response.result {
            validate_json_path(result)?;
        }
        if let Some(label) = &self.response.result_label {
            if label.trim().is_empty() || label.len() > MAX_LABEL_LEN {
                return Err(());
            }
        }
        Ok(())
    }

    pub fn result_label(&self) -> &str {
        self.response
            .result_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("文件标识")
    }

    pub fn matches_request(&self, method: &str, url: &str) -> bool {
        self.request_match
            .as_ref()
            .is_some_and(|matcher| matcher.matches(method, url))
    }

    pub fn match_description(&self) -> Option<String> {
        self.request_match.as_ref().map(RequestMatch::describe)
    }

    pub fn setting_items(&self) -> Vec<PresignedSettingItem> {
        let methods = self
            .request_match
            .as_ref()
            .map(|m| m.methods.join(", "))
            .unwrap_or_default();
        let url_contains = self
            .request_match
            .as_ref()
            .map(|m| m.url_contains.join(", "))
            .unwrap_or_default();
        let url_suffix = self
            .request_match
            .as_ref()
            .map(|m| m.url_suffix.join(", "))
            .unwrap_or_default();
        vec![
            PresignedSettingItem {
                field: "match_methods",
                label: "匹配请求方法",
                hint: "多个方法用逗号分隔，如 POST；留空使用插件默认值",
                default: methods,
            },
            PresignedSettingItem {
                field: "match_url_contains",
                label: "匹配 URL 关键字",
                hint: "多个关键字用逗号分隔，如 /resources/upload, /files/upload",
                default: url_contains,
            },
            PresignedSettingItem {
                field: "match_url_suffix",
                label: "匹配 URL 路径后缀",
                hint: "可选，匹配查询参数之前的路径后缀，如 /upload",
                default: url_suffix,
            },
            PresignedSettingItem {
                field: "field_file_name",
                label: "请求体文件名字段",
                hint: "自动写入第一步 JSON 请求体的文件名键名",
                default: self.request_fields.file_name.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "field_file_size",
                label: "请求体文件大小字段",
                hint: "自动写入第一步 JSON 请求体的字节数键名",
                default: self.request_fields.file_size.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "field_checksum",
                label: "请求体校验和字段",
                hint: "自动写入第一步 JSON 请求体的 SHA-256 键名",
                default: self.request_fields.checksum.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "response_url",
                label: "上传地址 JSONPath",
                hint: "从第一步响应中提取预签名上传 URL，如 $.data.upload_entry.url",
                default: self.response.url.clone(),
            },
            PresignedSettingItem {
                field: "response_method",
                label: "上传方法 JSONPath",
                hint: "可选，提取 PUT/POST 方法，如 $.data.upload_entry.method",
                default: self.response.method.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "response_headers",
                label: "上传请求头 JSONPath",
                hint: "可选，提取上传请求头对象，如 $.data.upload_entry.headers",
                default: self.response.headers.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "response_params",
                label: "上传查询参数 JSONPath",
                hint: "可选，提取附加查询参数对象，如 $.data.upload_entry.params",
                default: self.response.params.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "response_result",
                label: "结果标识 JSONPath",
                hint: "可选，上传完成后自动复制的字段，如 $.data.storage_key",
                default: self.response.result.clone().unwrap_or_default(),
            },
            PresignedSettingItem {
                field: "response_result_label",
                label: "结果标识名称",
                hint: "界面展示与复制提示使用的名称，如 storage_key",
                default: self.response.result_label.clone().unwrap_or_default(),
            },
        ]
    }

    /// Merge persisted installation-level overrides on top of manifest defaults.
    pub fn with_settings(
        &self,
        identity: &str,
        action_id: &str,
        settings: &std::collections::BTreeMap<String, String>,
    ) -> Self {
        let mut effective = self.clone();
        let get = |field: &str| {
            settings
                .get(&setting_key(identity, action_id, field))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        };
        if let Some(val) = get("match_methods") {
            let list = split_list(val);
            if !list.is_empty() && validate_setting("match_methods", val).is_ok() {
                effective
                    .request_match
                    .get_or_insert_with(Default::default)
                    .methods = list;
            }
        }
        if let Some(val) = get("match_url_contains") {
            let list = split_list(val);
            if !list.is_empty() && validate_setting("match_url_contains", val).is_ok() {
                effective
                    .request_match
                    .get_or_insert_with(Default::default)
                    .url_contains = list;
            }
        }
        if let Some(val) = get("match_url_suffix") {
            let list = split_list(val);
            if !list.is_empty() && validate_setting("match_url_suffix", val).is_ok() {
                effective
                    .request_match
                    .get_or_insert_with(Default::default)
                    .url_suffix = list;
            }
        }
        if let Some(val) = get("field_file_name") {
            if validate_setting("field_file_name", val).is_ok() {
                effective.request_fields.file_name = Some(val.to_owned());
            }
        }
        if let Some(val) = get("field_file_size") {
            if validate_setting("field_file_size", val).is_ok() {
                effective.request_fields.file_size = Some(val.to_owned());
            }
        }
        if let Some(val) = get("field_checksum") {
            if validate_setting("field_checksum", val).is_ok() {
                effective.request_fields.checksum = Some(val.to_owned());
            }
        }
        if let Some(val) = get("response_url") {
            if validate_setting("response_url", val).is_ok() {
                effective.response.url = val.to_owned();
            }
        }
        if let Some(val) = get("response_method") {
            if validate_setting("response_method", val).is_ok() {
                effective.response.method = Some(val.to_owned());
            }
        }
        if let Some(val) = get("response_headers") {
            if validate_setting("response_headers", val).is_ok() {
                effective.response.headers = Some(val.to_owned());
            }
        }
        if let Some(val) = get("response_params") {
            if validate_setting("response_params", val).is_ok() {
                effective.response.params = Some(val.to_owned());
            }
        }
        if let Some(val) = get("response_result") {
            if validate_setting("response_result", val).is_ok() {
                effective.response.result = Some(val.to_owned());
            }
        }
        if let Some(val) = get("response_result_label") {
            if validate_setting("response_result_label", val).is_ok() {
                effective.response.result_label = Some(val.to_owned());
            }
        }
        effective
    }
}

#[derive(Clone, Debug)]
pub struct PresignedSettingItem {
    pub field: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub default: String,
}

pub fn setting_key(identity: &str, action_id: &str, field: &str) -> String {
    format!("presigned-upload::{identity}::{action_id}::{field}")
}

fn split_list(text: &str) -> Vec<String> {
    text.split([',', '，', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Validate a single installation-level override for a presigned upload field.
/// Empty text restores the plugin manifest default and is always valid.
pub fn validate_setting(field: &str, value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    match field {
        "match_methods" => {
            let list = split_list(trimmed);
            if list.len() > MAX_MATCH_RULES {
                return Err(format!("最多填写 {MAX_MATCH_RULES} 个请求方法"));
            }
            for method in &list {
                if method.len() > 16 || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return Err(format!("无效的请求方法：{method}"));
                }
            }
            Ok(())
        }
        "match_url_contains" | "match_url_suffix" => {
            let list = split_list(trimmed);
            if list.len() > MAX_MATCH_RULES {
                return Err(format!("最多填写 {MAX_MATCH_RULES} 条匹配规则"));
            }
            for pat in &list {
                if pat.len() > MAX_PATH_LEN {
                    return Err(format!("单条匹配规则不能超过 {MAX_PATH_LEN} 个字符"));
                }
            }
            Ok(())
        }
        "field_file_name" | "field_file_size" | "field_checksum" => {
            if trimmed.len() > MAX_FIELD_LEN {
                return Err(format!("字段名不能超过 {MAX_FIELD_LEN} 个字符"));
            }
            Ok(())
        }
        "response_url" | "response_method" | "response_headers" | "response_params"
        | "response_result" => {
            if trimmed.len() > MAX_PATH_LEN {
                return Err(format!("JSONPath 不能超过 {MAX_PATH_LEN} 个字符"));
            }
            JsonPath::parse(trimmed)
                .map(|_| ())
                .map_err(|_| "请输入有效的 JSONPath，例如 $.data.upload_entry.url".to_owned())
        }
        "response_result_label" => {
            if trimmed.len() > MAX_LABEL_LEN {
                return Err(format!("名称不能超过 {MAX_LABEL_LEN} 个字符"));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_optional_field(field: Option<&str>) -> Result<(), ()> {
    let Some(field) = field else {
        return Ok(());
    };
    let trimmed = field.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_FIELD_LEN {
        return Err(());
    }
    Ok(())
}

fn validate_json_path(path: &str) -> Result<(), ()> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_LEN {
        return Err(());
    }
    JsonPath::parse(trimmed).map(|_| ()).map_err(|_| ())
}

fn parse_upload_method(method: &str) -> Result<Method, String> {
    match method.trim().to_ascii_uppercase().as_str() {
        "PUT" => Ok(Method::PUT),
        "POST" => Ok(Method::POST),
        other => Err(format!("预签名上传仅支持 PUT 或 POST，收到：{other}")),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalFileMeta {
    pub path: PathBuf,
    pub file_name: String,
    pub file_size: u64,
    pub checksum: String,
}

/// Stream a local file to compute its byte size and checksum without loading it into memory.
pub fn inspect_file(path: PathBuf, algorithm: ChecksumAlgorithm) -> Result<LocalFileMeta, String> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or("无法读取文件名")?
        .to_owned();
    let mut file = File::open(&path).map_err(|e| format!("无法打开文件：{e}"))?;
    let mut hasher = match algorithm {
        ChecksumAlgorithm::Sha256 => Sha256::new(),
    };
    let mut buf = [0u8; HASH_CHUNK_BYTES];
    let mut file_size = 0u64;
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|e| format!("读取文件失败：{e}"))?;
        if read == 0 {
            break;
        }
        file_size = file_size
            .checked_add(read as u64)
            .ok_or("文件大小超出范围")?;
        hasher.update(&buf[..read]);
    }
    let checksum = format!("{:x}", hasher.finalize());
    Ok(LocalFileMeta {
        path,
        file_name,
        file_size,
        checksum,
    })
}

/// Merge file metadata into the existing JSON object body, preserving unrelated fields.
pub fn merge_request_body(
    existing_body: &str,
    fields: &PresignedRequestFields,
    meta: &LocalFileMeta,
) -> Result<String, String> {
    let trimmed = existing_body.trim();
    let mut object = if trimmed.is_empty() {
        Map::new()
    } else {
        match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    };
    if let Some(key) = fields
        .file_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        object.insert(key.to_owned(), Value::String(meta.file_name.clone()));
    }
    if let Some(key) = fields
        .file_size
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        object.insert(key.to_owned(), Value::Number(meta.file_size.into()));
    }
    if let Some(key) = fields
        .checksum
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        object.insert(key.to_owned(), Value::String(meta.checksum.clone()));
    }
    serde_json::to_string_pretty(&Value::Object(object))
        .map_err(|e| format!("序列化上传请求体失败：{e}"))
}

#[derive(Clone, Debug)]
pub struct UploadTarget {
    pub method: Method,
    pub url: Url,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub result_value: Option<String>,
}

fn query_one<'a>(json: &'a Value, path: &str, field: &str) -> Result<Option<&'a Value>, String> {
    let parsed =
        JsonPath::parse(path.trim()).map_err(|_| format!("预签名插件配置了无效的 {field} 路径"))?;
    let nodes = parsed.query(json).all();
    match nodes.as_slice() {
        [] => Ok(None),
        [value] => Ok(Some(*value)),
        _ => Err(format!("响应中的 {field} 匹配到多个值")),
    }
}

fn value_as_scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Parse the step-1 response JSON into a validated step-2 upload target.
pub fn parse_upload_target(
    response_json: &Value,
    spec: &PresignedResponseSpec,
) -> Result<UploadTarget, String> {
    let url_str = query_one(response_json, &spec.url, "上传地址")?
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("响应中未找到有效的预签名上传地址")?;
    let mut url = Url::parse(url_str).map_err(|_| "预签名上传地址不是有效的 URL")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("预签名上传地址仅支持 http 或 https".into());
    }

    let method = match &spec.method {
        Some(path) => match query_one(response_json, path, "上传方法")?
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(method) => parse_upload_method(method)?,
            None => parse_upload_method(&spec.default_method)?,
        },
        None => parse_upload_method(&spec.default_method)?,
    };

    let mut headers = Vec::new();
    if let Some(path) = &spec.headers {
        if let Some(value) = query_one(response_json, path, "上传请求头")? {
            let map = value
                .as_object()
                .ok_or("响应中的上传请求头必须是 JSON 对象")?;
            for (name, val) in map {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "host" | "content-length" | "transfer-encoding" | "connection"
                ) {
                    continue;
                }
                let header_name = HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| format!("上传请求头名称无效：{name}"))?;
                let header_str = value_as_scalar_string(val)
                    .ok_or_else(|| format!("上传请求头 {name} 的值必须是文本"))?;
                let header_value = HeaderValue::from_str(&header_str)
                    .map_err(|_| format!("上传请求头 {name} 的值包含非法字符"))?;
                headers.push((header_name, header_value));
            }
        }
    }

    if let Some(path) = &spec.params {
        if let Some(value) = query_one(response_json, path, "上传查询参数")? {
            let map = value
                .as_object()
                .ok_or("响应中的上传查询参数必须是 JSON 对象")?;
            if !map.is_empty() {
                let mut pairs = url.query_pairs_mut();
                for (key, val) in map {
                    if let Some(val_str) = value_as_scalar_string(val) {
                        pairs.append_pair(key, &val_str);
                    }
                }
            }
        }
    }

    let result_value = match &spec.result {
        Some(path) => query_one(response_json, path, "上传结果标识")?
            .and_then(value_as_scalar_string)
            .filter(|s| !s.is_empty()),
        None => None,
    };

    Ok(UploadTarget {
        method,
        url,
        headers,
        result_value,
    })
}

#[derive(Clone, Debug)]
pub struct PendingUpload {
    pub title: String,
    pub spec: PresignedUploadSpec,
    pub file: LocalFileMeta,
}

#[derive(Clone, Debug)]
pub struct UploadStatus {
    pub request_id: String,
    pub title: String,
    pub file_name: String,
    pub file_size: u64,
    pub state: UploadPhase,
}

#[derive(Clone, Debug)]
pub enum UploadPhase {
    Uploading,
    Succeeded {
        status: u16,
        result_label: String,
        result_value: Option<String>,
    },
    Failed(String),
}

pub fn format_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WPS_UPLOAD_MANIFEST: &str = r#"{
  "id": "com.wps.presigned-upload",
  "name": "WPS 快速上传",
  "version": "1.0.0",
  "api_version": 1,
  "entry": "main.js",
  "capabilities": [],
  "hooks": [],
  "contributions": [
    {
      "id": "chat-resource-upload",
      "kind": "request.presigned-upload",
      "title": "WPS 预签名上传",
      "data": {
        "request_match": {
          "methods": ["POST"],
          "url_contains": ["/resources/upload"]
        },
        "request_fields": {
          "file_name": "file_name",
          "file_size": "file_size",
          "checksum": "checksum"
        },
        "checksum_algorithm": "sha256",
        "response": {
          "url": "$.data.upload_entry.url",
          "method": "$.data.upload_entry.method",
          "default_method": "PUT",
          "headers": "$.data.upload_entry.headers",
          "params": "$.data.upload_entry.params",
          "result": "$.data.storage_key",
          "result_label": "storage_key"
        }
      }
    }
  ]
}"#;

    fn wps_plugin() -> gpui_glint::plugins::Plugin {
        gpui_glint::plugins::Plugin::from_source(WPS_UPLOAD_MANIFEST, "// declarative").unwrap()
    }

    fn wps_spec() -> PresignedUploadSpec {
        let plugin = wps_plugin();
        PresignedUploadSpec::parse(&plugin.manifest.contributions[0]).unwrap()
    }

    #[test]
    fn inspect_file_computes_size_and_sha256_streaming() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("glint-upload-test.txt");
        std::fs::write(&file_path, b"hello glint presigned!\n").unwrap();
        let meta = inspect_file(file_path.clone(), ChecksumAlgorithm::Sha256).unwrap();
        assert_eq!(meta.file_name, "glint-upload-test.txt");
        assert_eq!(meta.file_size, 23);
        let expected = format!("{:x}", Sha256::digest(b"hello glint presigned!\n"));
        assert_eq!(meta.checksum, expected);
    }

    #[test]
    fn merge_request_body_preserves_extra_fields() {
        let spec = wps_spec();
        let meta = LocalFileMeta {
            path: PathBuf::from("demo.txt"),
            file_name: "demo.txt".into(),
            file_size: 42,
            checksum: "abc123".into(),
        };
        let merged = merge_request_body(
            r#"{"chat_id":"c_1","file_name":"old.txt"}"#,
            &spec.request_fields,
            &meta,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(parsed["chat_id"], "c_1");
        assert_eq!(parsed["file_name"], "demo.txt");
        assert_eq!(parsed["file_size"], 42);
        assert_eq!(parsed["checksum"], "abc123");
    }

    #[test]
    fn parse_upload_target_extracts_wps_minio_entry() {
        let spec = wps_spec();
        let response = json!({
            "code": 0,
            "data": {
                "storage_key": "DD1AFB29M2Vm",
                "upload_entry": {
                    "headers": {
                        "X-Amz-Content-Sha256": "d0bd88a4e51ae2d8ce89806a47e781bb7ec6ce020375b01f2db4fabd7c474f83"
                    },
                    "method": "put",
                    "params": { "part": "1" },
                    "url": "https://10.13.54.251/minio/private/abc?X-Amz-Algorithm=AWS4-HMAC-SHA256"
                }
            },
            "msg": "success"
        });
        let target = parse_upload_target(&response, &spec.response).unwrap();
        assert_eq!(target.method, Method::PUT);
        assert_eq!(
            target.url.as_str(),
            "https://10.13.54.251/minio/private/abc?X-Amz-Algorithm=AWS4-HMAC-SHA256&part=1"
        );
        assert_eq!(target.headers.len(), 1);
        assert_eq!(target.headers[0].0.as_str(), "x-amz-content-sha256");
        assert_eq!(
            target.headers[0].1.to_str().unwrap(),
            "d0bd88a4e51ae2d8ce89806a47e781bb7ec6ce020375b01f2db4fabd7c474f83"
        );
        assert_eq!(target.result_value.as_deref(), Some("DD1AFB29M2Vm"));
    }

    #[test]
    fn parse_upload_target_rejects_non_http_and_invalid_method() {
        let spec = wps_spec();
        let bad_scheme = json!({
            "data": { "upload_entry": { "url": "file:///etc/passwd", "method": "put" } }
        });
        assert!(parse_upload_target(&bad_scheme, &spec.response).is_err());

        let bad_method = json!({
            "data": { "upload_entry": { "url": "https://example.com/u", "method": "DELETE" } }
        });
        assert!(parse_upload_target(&bad_method, &spec.response).is_err());
    }

    #[test]
    fn request_match_recognizes_wps_upload_and_ignores_unrelated_requests() {
        let spec = wps_spec();
        assert!(spec.matches_request(
            "POST",
            "https://10.13.54.251/path3/path4/openapi/v7/chats/resources/upload"
        ));
        assert!(spec.matches_request("post", "{{base_url}}/v7/chats/resources/upload?foo=1"));
        assert!(!spec.matches_request(
            "GET",
            "https://10.13.54.251/path3/path4/openapi/v7/chats/resources/upload"
        ));
        assert!(!spec.matches_request(
            "POST",
            "https://10.13.54.251/path3/path4/openapi/v7/chats/messages"
        ));
    }

    #[test]
    fn local_plugin_install_discovery_disabled_and_uninstall_roundtrip() {
        let src = tempfile::tempdir().unwrap();
        let plugin_dir = src.path().join("wps-presigned-upload");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(plugin_dir.join("glint-plugin.json"), WPS_UPLOAD_MANIFEST).unwrap();
        std::fs::write(plugin_dir.join("main.js"), "// declarative").unwrap();

        let target_root = tempfile::tempdir().unwrap();
        let installed =
            crate::plugins::install_local_plugin_into(&plugin_dir, target_root.path()).unwrap();
        assert_eq!(installed.manifest.id, "com.wps.presigned-upload");
        assert!(!crate::plugins::is_bundled(&installed));

        let catalog = vec![installed.clone()];
        let disabled = std::collections::HashSet::new();
        let empty_settings = std::collections::BTreeMap::new();
        let entries = crate::plugins::presigned_uploads(&catalog, &disabled, &empty_settings);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "WPS 预签名上传");
        assert_eq!(entries[0].spec.result_label(), "storage_key");

        // Verify installation-level setting overrides take effect over manifest defaults.
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert(
            setting_key(
                &installed.identity(),
                "chat-resource-upload",
                "match_url_contains",
            ),
            "/custom/upload, /v8/upload".into(),
        );
        overrides.insert(
            setting_key(
                &installed.identity(),
                "chat-resource-upload",
                "response_result",
            ),
            "$.data.file_id".into(),
        );
        overrides.insert(
            setting_key(
                &installed.identity(),
                "chat-resource-upload",
                "response_result_label",
            ),
            "file_id".into(),
        );
        let customized = crate::plugins::presigned_uploads(&catalog, &disabled, &overrides);
        assert!(
            customized[0]
                .spec
                .matches_request("POST", "https://host/v8/upload")
        );
        assert!(
            !customized[0]
                .spec
                .matches_request("POST", "https://host/resources/upload")
        );
        assert_eq!(
            customized[0].spec.response.result.as_deref(),
            Some("$.data.file_id")
        );
        assert_eq!(customized[0].spec.result_label(), "file_id");

        let disabled_by_family = std::collections::HashSet::from([installed.family_identity()]);
        assert!(
            crate::plugins::presigned_uploads(&catalog, &disabled_by_family, &empty_settings)
                .is_empty()
        );

        crate::plugins::uninstall_local_plugin_from("com.wps.presigned-upload", target_root.path())
            .unwrap();
        assert!(
            crate::plugins::uninstall_local_plugin_from(
                "com.wps.presigned-upload",
                target_root.path()
            )
            .is_err()
        );
    }

    #[test]
    fn plugin_setting_defaults_and_overrides_are_readable_via_host_setting_get() {
        let manifest = r#"{
            "id": "com.test.configurable",
            "name": "Configurable Plugin",
            "version": "1.0.0",
            "api_version": 1,
            "entry": "main.js",
            "capabilities": ["request.read", "request.header.x-prefix"],
            "hooks": ["request.before-send"],
            "contributions": [
                {
                    "id": "apply-prefix",
                    "kind": "request.before-send",
                    "title": "Apply Prefix",
                    "hook": "request.before-send"
                },
                {
                    "id": "gateway-prefix",
                    "kind": "plugin.setting",
                    "title": "网关前缀",
                    "data": {
                        "default": "/default-gw",
                        "description": "默认前缀"
                    }
                }
            ]
        }"#;
        let script = r#"
            glint.on("request.before-send", () => ({
                setHeaders: {
                    "x-prefix": glint.host.call("setting.get", "gateway-prefix") || ""
                }
            }));
        "#;
        let plugin = gpui_glint::plugins::Plugin::from_source(manifest, script).unwrap();
        crate::plugins::validate_manifest(&plugin.manifest).unwrap();

        let configs = crate::plugins::plugin_setting_configs(&plugin);
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].default, "/default-gw");

        // Default value is returned when no override is present.
        let out_default = crate::plugins::run_job(crate::plugins::Job {
            plugin: plugin.clone(),
            action_id: "apply-prefix".into(),
            request: json!({}),
            variables: Default::default(),
        })
        .unwrap();
        assert_eq!(out_default["setHeaders"]["x-prefix"], "/default-gw");

        // Override takes precedence via resolved_plugin_settings.
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert(configs[0].key.clone(), "/custom-gw".into());
        let resolved = crate::plugins::resolved_plugin_settings(&plugin, &overrides);
        assert_eq!(
            resolved.get("gateway-prefix").map(String::as_str),
            Some("/custom-gw")
        );
    }

    #[tokio::test]
    async fn execute_file_upload_streams_bytes_and_headers_to_presigned_endpoint() {
        use http_body_util::{BodyExt, Full};
        use hyper::{Response, server::conn::http1, service::service_fn};
        use hyper_util::rt::TokioIo;
        use std::sync::{Arc, Mutex};
        use tokio::net::TcpListener;

        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("glint-upload-test.txt");
        let payload = b"glint presigned upload payload!";
        std::fs::write(&file_path, payload).unwrap();
        let meta = inspect_file(file_path.clone(), ChecksumAlgorithm::Sha256).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(None::<(String, String, String, Vec<u8>)>));
        let captured_srv = captured.clone();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let io = TokioIo::new(stream);
            let service = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                let captured_srv = captured_srv.clone();
                async move {
                    let method = req.method().to_string();
                    let sha = req
                        .headers()
                        .get("x-amz-content-sha256")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    let content_length = req
                        .headers()
                        .get("content-length")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    let body = req.into_body().collect().await.unwrap().to_bytes().to_vec();
                    *captured_srv.lock().unwrap() = Some((method, sha, content_length, body));
                    Ok::<_, std::convert::Infallible>(
                        Response::builder()
                            .header("connection", "close")
                            .body(Full::new(bytes::Bytes::from("ok")))
                            .unwrap(),
                    )
                }
            });
            let _ = http1::Builder::new().serve_connection(io, service).await;
        });

        let spec = wps_spec();
        let step1_response = json!({
            "code": 0,
            "data": {
                "storage_key": "STORAGE_KEY_123",
                "upload_entry": {
                    "headers": {
                        "X-Amz-Content-Sha256": meta.checksum
                    },
                    "method": "put",
                    "params": {},
                    "url": format!("http://{addr}/minio/bucket/object")
                }
            },
            "msg": "success"
        });
        let target = parse_upload_target(&step1_response, &spec.response).unwrap();
        assert_eq!(target.result_value.as_deref(), Some("STORAGE_KEY_123"));

        let response = crate::http::execute_file_upload(
            target.method,
            target.url,
            target.headers,
            meta.path,
            meta.file_size,
            false,
            None,
        )
        .await
        .unwrap();
        server.await.unwrap();

        assert_eq!(response.status, 200);
        let (method, sha, content_length, body) = captured.lock().unwrap().clone().unwrap();
        assert_eq!(method, "PUT");
        assert_eq!(sha, meta.checksum);
        assert_eq!(content_length, payload.len().to_string());
        assert_eq!(body, payload);
    }
}
