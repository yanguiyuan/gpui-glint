pub(crate) mod transport;
use crate::model::{Message, Role};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
pub(crate) use transport::RequestError;
use uuid::Uuid;

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Compatible,
    ChatGpt,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    OpenAi,
    Anthropic,
}

/// Requested reasoning effort for providers that expose a thinking switch
/// (DeepSeek documents `thinking` plus `output_config.effort`). `Default`
/// sends nothing and keeps the provider's own behavior.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Thinking {
    #[default]
    Default,
    Off,
    Low,
    Medium,
    High,
    Max,
}

impl Thinking {
    pub fn from_value(value: &str) -> Self {
        match value {
            "off" => Self::Off,
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            "max" => Self::Max,
            _ => Self::Default,
        }
    }

    /// Injects the protocol-specific thinking fields into a request body.
    fn apply(self, body: &mut Value, protocol: Protocol) {
        match protocol {
            Protocol::Anthropic => match self {
                Self::Default => {}
                Self::Off => body["thinking"] = json!({"type": "disabled"}),
                Self::Low | Self::Medium | Self::High | Self::Max => {
                    body["thinking"] = json!({"type": "enabled"});
                    // Reasoning consumes the token budget; raise the ceiling.
                    body["max_tokens"] = json!(32768);
                    body["output_config"] = json!({"effort": match self {
                        Self::Low => "low",
                        Self::Medium => "medium",
                        Self::High => "high",
                        _ => "max",
                    }});
                }
            },
            Protocol::OpenAi => match self {
                Self::Default => {}
                Self::Off => {
                    body["thinking"] = json!({"type": "disabled", "reasoning_effort": "none"})
                }
                Self::Low | Self::Medium | Self::High | Self::Max => {
                    body["thinking"] = json!({"type": "enabled", "reasoning_effort": match self {
                        Self::Low => "low",
                        Self::Medium => "medium",
                        Self::High => "high",
                        _ => "max",
                    }});
                }
            },
        }
    }
}

pub fn is_deepseek_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("api.deepseek.com")
        || host.to_ascii_lowercase().ends_with(".deepseek.com")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepSeekBalanceInfo {
    pub currency: String,
    pub total_balance: String,
    #[serde(default)]
    pub granted_balance: String,
    #[serde(default)]
    pub topped_up_balance: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepSeekBalance {
    pub is_available: bool,
    #[serde(default)]
    pub balance_infos: Vec<DeepSeekBalanceInfo>,
}

fn format_currency_amount(currency: &str, amount: &str) -> String {
    match currency.trim().to_ascii_uppercase().as_str() {
        "CNY" => format!("¥{amount}"),
        "USD" => format!("${amount}"),
        "" => amount.to_owned(),
        other => format!("{other} {amount}"),
    }
}

impl DeepSeekBalance {
    pub fn compact_total(&self) -> Option<String> {
        let items: Vec<String> = self
            .balance_infos
            .iter()
            .filter(|info| !info.total_balance.trim().is_empty())
            .map(|info| format_currency_amount(&info.currency, info.total_balance.trim()))
            .collect();
        (!items.is_empty()).then(|| items.join(" / "))
    }

    pub fn summary(&self) -> String {
        let status = if self.is_available {
            "可用"
        } else {
            "余额不足"
        };
        if self.balance_infos.is_empty() {
            return status.to_owned();
        }
        let items: Vec<String> = self
            .balance_infos
            .iter()
            .map(|info| {
                let total = format_currency_amount(&info.currency, info.total_balance.trim());
                let topped = info.topped_up_balance.trim();
                let granted = info.granted_balance.trim();
                if topped.is_empty() && granted.is_empty() {
                    total
                } else {
                    let topped = format_currency_amount(&info.currency, topped);
                    let granted = format_currency_amount(&info.currency, granted);
                    format!("{total}（充值 {topped} + 赠金 {granted}）")
                }
            })
            .collect();
        format!("{status} · {}", items.join(" · "))
    }
}

fn default_response_timeout_seconds() -> u64 {
    180
}

/// Non-secret provider configuration. API keys live in a separate SQLite table.
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_response_timeout_seconds")]
    pub response_timeout_seconds: u64,
    #[serde(default)]
    pub max_output_tokens: Option<u64>,
    /// Runtime-only database anchor; never serialized into provider metadata.
    #[serde(skip)]
    pub(crate) credential_store: Option<PathBuf>,
    #[serde(default)]
    pub models_url: Option<String>,
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default)]
    pub discovery_id: Option<String>,
    #[serde(default = "Uuid::new_v4")]
    pub id: Uuid,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub model_context_windows: std::collections::HashMap<String, u64>,
    #[serde(default)]
    pub context_window_overrides: std::collections::HashMap<String, u64>,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub kind: Kind,
    pub enabled: bool,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub credential_id: Uuid,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            response_timeout_seconds: default_response_timeout_seconds(),
            max_output_tokens: None,
            credential_store: None,
            models_url: None,
            protocol: Protocol::OpenAi,
            discovery_id: None,
            id: Uuid::new_v4(),
            models: vec![],
            model_context_windows: Default::default(),
            context_window_overrides: Default::default(),
            api_key_env: None,
            kind: Kind::Compatible,
            enabled: false,
            name: "OpenAI 兼容服务".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: String::new(),
            credential_id: Uuid::new_v4(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut value: Value = serde_json::from_slice(&bytes)
                    .map_err(|_| "Provider 配置损坏，请检查 provider.json")?;
                Self::migrate(&mut value);
                serde_json::from_value(value)
                    .map_err(|_| "Provider 配置损坏，请检查 provider.json".into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(crate::discovery::DiscoveryRegistry::default()
                    .discover()
                    .into_iter()
                    .next()
                    .map(|found| found.config)
                    .unwrap_or_default())
            }
            Err(_) => Err("无法读取 Provider 配置".into()),
        }
    }

    #[cfg(test)]
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| "无法创建配置目录")?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(
            &temporary,
            serde_json::to_vec_pretty(self).map_err(|_| "无法编码 Provider 配置")?,
        )
        .map_err(|_| "无法写入 Provider 配置")?;
        std::fs::rename(temporary, path).map_err(|_| "无法保存 Provider 配置".into())
    }

    pub fn endpoint(&self) -> Result<Url, String> {
        if self.protocol == Protocol::Anthropic {
            let base = Url::parse(&self.base_url).map_err(|_| "请输入完整的 Base URL")?;
            self.endpoint_for(if base.path().trim_end_matches('/').ends_with("/v1") {
                "messages"
            } else {
                "v1/messages"
            })
        } else {
            self.endpoint_for("chat/completions")
        }
    }

    pub fn is_deepseek(&self) -> bool {
        self.kind == Kind::Compatible
            && (self.discovery_id.as_deref() == Some("deepseek")
                || Url::parse(self.base_url.trim())
                    .ok()
                    .and_then(|url| url.host_str().map(is_deepseek_host))
                    .unwrap_or(false))
    }

    pub fn deepseek_balance_endpoint(&self) -> Result<Option<Url>, String> {
        if !self.is_deepseek() {
            return Ok(None);
        }
        let mut url = Url::parse(self.base_url.trim()).map_err(|_| "请输入完整的 Base URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Base URL 必须为 HTTP(S) 地址，且不能包含凭据、查询参数或片段".into());
        }
        let mut prefix = url.path().trim_end_matches('/');
        loop {
            if let Some(stripped) = prefix.strip_suffix("/v1") {
                prefix = stripped.trim_end_matches('/');
            } else if let Some(stripped) = prefix.strip_suffix("/anthropic") {
                prefix = stripped.trim_end_matches('/');
            } else {
                break;
            }
        }
        url.set_path(&format!("{prefix}/user/balance"));
        Ok(Some(url))
    }

    pub fn migrate(value: &mut Value) {
        if value.get("protocol").is_none()
            && matches!(
                value["base_url"].as_str(),
                Some("https://api.deepseek.com" | "https://api.deepseek.com/v1")
            )
        {
            value["protocol"] = json!("Anthropic");
            value["base_url"] = json!("https://api.deepseek.com/anthropic");
            value["models_url"] = json!("https://api.deepseek.com/models");
            value["discovery_id"] = json!("deepseek");
        }
    }

    fn models_endpoint(&self) -> Result<Url, String> {
        if let Some(address) = &self.models_url {
            let url = Url::parse(address).map_err(|_| "模型列表地址无效")?;
            if url.origin() != self.endpoint()?.origin()
                || url.query().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err("模型列表地址必须与 Provider 同源且不能包含凭据".into());
            }
            Ok(url)
        } else if self.protocol == Protocol::Anthropic {
            let url = Url::parse(&self.base_url).map_err(|_| "Provider 地址无效")?;
            self.endpoint_for(if url.path().trim_end_matches('/').ends_with("/v1") {
                "models"
            } else {
                "v1/models"
            })
        } else {
            self.endpoint_for("models")
        }
    }

    fn endpoint_for(&self, suffix: &str) -> Result<Url, String> {
        let mut url = Url::parse(self.base_url.trim()).map_err(|_| "请输入完整的 Base URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Base URL 必须为 HTTP(S) 地址，且不能包含凭据、查询参数或片段".into());
        }
        let path = format!("{}/{suffix}", url.path().trim_end_matches('/'));
        url.set_path(&path);
        Ok(url)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1..=86400).contains(&self.response_timeout_seconds) {
            return Err("响应空闲超时必须为 1–86400 秒".into());
        }
        if let Some(tokens) = self.max_output_tokens
            && !(1..=1_000_000).contains(&tokens)
        {
            return Err("最大输出 token 必须为 1–1000000 的整数".into());
        }
        if self.kind == Kind::ChatGpt {
            return Ok(());
        }
        self.endpoint()?;
        if self.name.trim().is_empty() {
            return Err("请输入 Provider 名称".into());
        }
        if self.model.trim().is_empty() {
            return Err("请输入服务支持的模型 ID".into());
        }
        Ok(())
    }

    pub fn key(&self) -> Result<String, String> {
        if let Some(name) = &self.api_key_env {
            return std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    format!("环境变量 {name} 未设置或为空，请从已配置该变量的终端启动应用")
                });
        }
        let Some(anchor) = &self.credential_store else {
            return Ok(String::new());
        };
        crate::database::provider_secret(anchor, self.credential_id)
            .map(|secret| secret.unwrap_or_default())
    }

    pub fn save_key(&self, key: &str) -> Result<(), String> {
        let anchor = self
            .credential_store
            .as_deref()
            .ok_or("API Key 存储位置未初始化")?;
        crate::database::save_provider_secret(anchor, self.credential_id, key)
    }

    pub fn remove_key(&self) -> Result<(), String> {
        let anchor = self
            .credential_store
            .as_deref()
            .ok_or("API Key 存储位置未初始化")?;
        crate::database::remove_provider_secret(anchor, self.credential_id)
    }
}

pub use glint_ide::async_job::{Job, runtime};

#[derive(Default)]
pub struct ModelCatalog {
    pub models: Vec<String>,
    pub context_windows: std::collections::HashMap<String, u64>,
}

#[cfg(test)]
pub async fn list_models(config: Config, key: String) -> Result<Vec<String>, String> {
    Ok(list_model_catalog(config, key).await?.models)
}

pub async fn fetch_deepseek_balance(config: Config, key: String) -> Result<DeepSeekBalance, String> {
    let Some(url) = config.deepseek_balance_endpoint()? else {
        return Err("当前供应商不是 DeepSeek，不支持余额查询".into());
    };
    let key = key.trim();
    if key.is_empty() {
        return Err("请先配置 DeepSeek API Key".into());
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化余额查询客户端")?;
    let response = client
        .get(url)
        .bearer_auth(key)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| "无法查询 DeepSeek 余额，请检查网络或服务地址")?;
    let data = response_json(response, key)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_value(data).map_err(|_| "DeepSeek 余额响应格式无效".into())
}

pub async fn list_model_catalog(config: Config, key: String) -> Result<ModelCatalog, String> {
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化模型发现客户端")?;
    let mut request = client.get(config.models_endpoint()?);
    if !key.is_empty() {
        request = if config.protocol == Protocol::Anthropic && config.models_url.is_none() {
            let mut value =
                reqwest::header::HeaderValue::from_str(&key).map_err(|_| "API Key 格式无效")?;
            value.set_sensitive(true);
            request
                .header("x-api-key", value)
                .header("anthropic-version", "2023-06-01")
        } else {
            request.bearer_auth(&key)
        };
    }
    let response = request
        .send()
        .await
        .map_err(|_| "无法获取模型列表，请检查服务地址、认证与网络")?;
    let data = response_json(response, &key)
        .await
        .map_err(|e| e.to_string())?;
    let context_windows = data["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let name = item["id"].as_str()?;
            let capacity = item["context_window"]
                .as_u64()
                .or(item["context_length"].as_u64())
                .or(item["max_context_tokens"].as_u64())?;
            (capacity > 0).then(|| (name.to_owned(), capacity))
        })
        .collect();
    let mut models: Vec<String> = data["data"]
        .as_array()
        .ok_or("服务未返回模型列表")?
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .take(1000)
        .collect();
    models.sort();
    models.dedup();
    if models.is_empty() {
        return Err("服务没有返回可用模型".into());
    }
    Ok(ModelCatalog {
        models,
        context_windows,
    })
}

const MAX_HISTORY_CARDS: usize = 12;

// Keep the most recent occurrence at its original turn, without rewriting
// stored recalls or displacing higher-ranked cards within that turn.
fn historical_recalls(messages: &[Message]) -> std::collections::HashMap<usize, String> {
    let mut seen = std::collections::HashSet::new();
    let mut contexts = std::collections::HashMap::new();
    for (index, message) in messages.iter().enumerate().rev() {
        if seen.len() == MAX_HISTORY_CARDS {
            break;
        }
        if message.role == Role::Notice || message.checkpoint {
            continue;
        }
        let Some(recall) = &message.memory_recall else {
            continue;
        };
        let remaining = MAX_HISTORY_CARDS - seen.len();
        let selected = crate::memory::Recall {
            intent: recall.intent.clone(),
            matches: recall
                .matches
                .iter()
                .filter(|card| seen.insert(card.id))
                .take(remaining)
                .cloned()
                .collect(),
            ..Default::default()
        };
        if let Some(context) = selected.context() {
            contexts.insert(index, context);
        }
    }
    contexts
}

pub fn messages(messages: &[Message], protocol: Protocol) -> Vec<Value> {
    let mut recalls = historical_recalls(messages);
    messages
        .iter()
        .enumerate()
        .flat_map(|(index, message)| {
            if message.role == Role::Notice || message.checkpoint || message.steered {
                let mut result = interrupted_notice_messages(message, protocol);
                if let Some(context) = recalls.remove(&index) {
                    result.push(json!({"role":"system","content":context}));
                }
                return result;
            }
            let content = if message.role == Role::User {
                user_content(&message.text, &message.images, protocol)
            } else {
                json!(message.text)
            };
            let mut result = vec![json!({
                "role": if message.role == Role::User { "user" } else { "assistant" },
                "content": content
            })];
            if let Some(context) = recalls.remove(&index) {
                result.push(json!({"role":"system","content":context}));
            }
            result
        })
        .collect()
}

/// Per-record and per-Notice character caps when replaying interrupted/checkpoint/steered
/// tool history so a single Notice can never explode the context window.
const NOTICE_MAX_SINGLE_RESULT_CHARS: usize = 2_000;
const NOTICE_MAX_TOTAL_RESULT_CHARS: usize = 24_000;

/// Replays completed tool calls, bounded tool results, and partial text from an
/// interrupted/checkpoint/steered turn as structured protocol messages while
/// enforcing per-result and total Notice character budgets.
fn interrupted_notice_messages(message: &Message, protocol: Protocol) -> Vec<Value> {
    if message.blocks.is_empty() && message.tools.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pending_text: Vec<String> = Vec::new();
    let mut pending_calls: Vec<crate::tools::ToolCall> = Vec::new();
    let mut pending_results: Vec<crate::tools::ToolRecord> = Vec::new();
    let mut emitted_call_ids = std::collections::HashSet::new();
    let mut emitted_result_ids = std::collections::HashSet::new();

    for block in &message.blocks {
        match block {
            crate::generation::ContentBlock::Thinking(_) => {}
            crate::generation::ContentBlock::Text(text) => {
                if text.trim().is_empty() {
                    continue;
                }
                if !pending_results.is_empty() {
                    flush_interrupted_turn(
                        &mut out,
                        &mut pending_text,
                        &mut pending_calls,
                        &mut pending_results,
                        &mut emitted_result_ids,
                        protocol,
                    );
                }
                pending_text.push(text.clone());
            }
            crate::generation::ContentBlock::ToolCall(call) => {
                if !pending_results.is_empty() {
                    flush_interrupted_turn(
                        &mut out,
                        &mut pending_text,
                        &mut pending_calls,
                        &mut pending_results,
                        &mut emitted_result_ids,
                        protocol,
                    );
                }
                if emitted_call_ids.insert(call.id.clone()) {
                    pending_calls.push(call.clone());
                }
            }
            crate::generation::ContentBlock::ToolResult(record) => {
                if !emitted_result_ids.insert(record.call.id.clone()) {
                    continue;
                }
                if !pending_calls.iter().any(|c| c.id == record.call.id)
                    && emitted_call_ids.insert(record.call.id.clone())
                {
                    pending_calls.push(record.call.clone());
                }
                pending_results.push(record.clone());
            }
        }
    }

    for record in &message.tools {
        if !emitted_result_ids.insert(record.call.id.clone()) {
            continue;
        }
        if !pending_calls.iter().any(|c| c.id == record.call.id)
            && emitted_call_ids.insert(record.call.id.clone())
        {
            pending_calls.push(record.call.clone());
        }
        pending_results.push(record.clone());
    }

    flush_interrupted_turn(
        &mut out,
        &mut pending_text,
        &mut pending_calls,
        &mut pending_results,
        &mut emitted_result_ids,
        protocol,
    );
    enforce_notice_result_budget(&mut out, protocol);
    out
}

fn bound_notice_result(record: &crate::tools::ToolRecord) -> String {
    if crate::session_trajectory::is_trajectory_tool(&record.call.name) {
        return crate::session_trajectory::summarize_trajectory_result(
            &record.call.name,
            &record.result,
        );
    }
    let char_len = record.result.chars().count();
    if char_len <= NOTICE_MAX_SINGLE_RESULT_CHARS {
        record.result.clone()
    } else {
        format_folded_tool_result(&record.result, NOTICE_MAX_SINGLE_RESULT_CHARS.saturating_sub(160))
    }
}

/// Enforces the total Notice character budget across replayed tool results,
/// keeping the most recent results intact and collapsing older ones to compact
/// metadata summaries.
fn enforce_notice_result_budget(messages: &mut [Value], protocol: Protocol) {
    let mut call_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for message in messages.iter() {
        match protocol {
            Protocol::OpenAi if message["role"] == "assistant" => {
                if let Some(calls) = message["tool_calls"].as_array() {
                    for call in calls {
                        if let (Some(id), Some(name)) =
                            (call["id"].as_str(), call["function"]["name"].as_str())
                        {
                            call_names.insert(id.to_owned(), name.to_owned());
                        }
                    }
                }
            }
            Protocol::Anthropic if message["role"] == "assistant" => {
                if let Some(blocks) = message["content"].as_array() {
                    for block in blocks {
                        if block["type"] == "tool_use"
                            && let (Some(id), Some(name)) =
                                (block["id"].as_str(), block["name"].as_str())
                        {
                            call_names.insert(id.to_owned(), name.to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut slots: Vec<(String, bool, &mut String)> = Vec::new();
    for message in messages.iter_mut() {
        match protocol {
            Protocol::OpenAi if message["role"] == "tool" => {
                let id = message["tool_call_id"].as_str().unwrap_or("").to_owned();
                if let Some(Value::String(text)) = message.get_mut("content") {
                    slots.push((id, true, text));
                }
            }
            Protocol::Anthropic if message["role"] == "user" => {
                if let Some(Value::Array(parts)) = message.get_mut("content") {
                    for part in parts {
                        if part["type"] == "tool_result" {
                            let id = part["tool_use_id"].as_str().unwrap_or("").to_owned();
                            let ok = !part["is_error"].as_bool().unwrap_or(false);
                            if let Some(Value::String(text)) = part.get_mut("content") {
                                slots.push((id, ok, text));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut remaining = NOTICE_MAX_TOTAL_RESULT_CHARS;
    for (id, ok, text) in slots.into_iter().rev() {
        let len = text.chars().count();
        if len <= remaining {
            remaining -= len;
        } else {
            let tool = call_names
                .get(&id)
                .map(String::as_str)
                .unwrap_or("tool");
            let status = if ok { "success" } else { "failed" };
            *text = format!(
                "[检查点早期工具已省略：tool={tool}, status={status}, 原长 {len} 字符]"
            );
        }
    }
}

fn flush_interrupted_turn(
    out: &mut Vec<Value>,
    pending_text: &mut Vec<String>,
    pending_calls: &mut Vec<crate::tools::ToolCall>,
    pending_results: &mut Vec<crate::tools::ToolRecord>,
    emitted_result_ids: &mut std::collections::HashSet<String>,
    protocol: Protocol,
) {
    let text = pending_text.join("\n\n");
    pending_text.clear();
    let calls = std::mem::take(pending_calls);
    let mut results = std::mem::take(pending_results);

    if calls.is_empty() {
        if !text.trim().is_empty() {
            out.push(json!({"role": "assistant", "content": text}));
        }
        return;
    }

    for call in &calls {
        if !results.iter().any(|r| r.call.id == call.id)
            && emitted_result_ids.insert(call.id.clone())
        {
            results.push(crate::tools::rejected(
                call.clone(),
                "调用已中断：执行结果未记录。".into(),
            ));
        }
    }

    match protocol {
        Protocol::Anthropic => {
            let mut content = Vec::new();
            if !text.trim().is_empty() {
                content.push(json!({"type": "text", "text": text}));
            }
            for call in &calls {
                let input = if call.arguments.is_object() {
                    call.arguments.clone()
                } else {
                    json!({})
                };
                content.push(json!({
                    "type": "tool_use",
                    "id": call.id,
                    "name": call.name,
                    "input": input,
                }));
            }
            out.push(json!({"role": "assistant", "content": content}));
            let tool_results: Vec<Value> = results
                .iter()
                .map(|record| {
                    json!({
                        "type": "tool_result",
                        "tool_use_id": record.call.id,
                        "content": bound_notice_result(record),
                        "is_error": !record.success,
                    })
                })
                .collect();
            out.push(json!({"role": "user", "content": tool_results}));
        }
        Protocol::OpenAi => {
            let content = if text.trim().is_empty() {
                Value::Null
            } else {
                Value::String(text)
            };
            let tool_calls: Vec<Value> = calls
                .iter()
                .map(|call| {
                    json!({
                        "id": call.id,
                        "type": "function",
                        "function": {
                            "name": call.name,
                            "arguments": call.arguments.to_string(),
                        }
                    })
                })
                .collect();
            out.push(json!({
                "role": "assistant",
                "content": content,
                "tool_calls": tool_calls,
            }));
            for record in &results {
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": record.call.id,
                    "content": bound_notice_result(record),
                }));
            }
        }
    }
}

fn compact_chars(text: &str, max_chars: usize) -> String {
    let single_line = text.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

/// Builds a user turn's `content` value: a plain string when there are no
/// images, otherwise a typed part array with the images inlined as base64
/// (`image_url` data URLs for OpenAI-compatible services, `image` blocks for
/// Anthropic-compatible ones such as DeepSeek's Anthropic endpoint).
pub fn user_content(
    text: &str,
    images: &[crate::model::MessageImage],
    protocol: Protocol,
) -> Value {
    if images.is_empty() {
        return json!(text);
    }
    let mut parts = Vec::new();
    if !text.trim().is_empty() {
        parts.push(json!({"type": "text", "text": text}));
    }
    for image in images {
        parts.push(match protocol {
            Protocol::Anthropic => json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": image.media_type,
                    "data": image.data,
                }
            }),
            Protocol::OpenAi => json!({
                "type": "image_url",
                "image_url": {"url": format!("data:{};base64,{}", image.media_type, image.data)}
            }),
        });
    }
    json!(parts)
}

pub(super) const STEERING_PREFIX: &str = "[用户中途引导] 以下为任务执行中途补充的新指引，请保留前序有效进展，并优先按此调整后续步骤：\n";

/// A prompt injected into a running generation through the 引导 control:
/// text plus any images the queued submission carried.
#[derive(Clone, Debug)]
pub struct Steering {
    pub text: String,
    pub images: Vec<crate::model::MessageImage>,
}

impl Steering {
    /// The JSON user turn for this payload under `protocol`.
    pub fn turn(&self, protocol: Protocol) -> Value {
        let prompt = if self.text.trim().is_empty() {
            "[用户中途引导] 以下为任务执行中途补充的图片指引，请保留前序有效进展，并优先按此调整后续步骤。".to_owned()
        } else {
            format!("{STEERING_PREFIX}{}", self.text)
        };
        json!({"role": "user", "content": user_content(&prompt, &self.images, protocol)})
    }
}

/// Aborts the underlying HTTP task when the owning UI task is dropped.
pub struct Request {
    handle: tokio::task::JoinHandle<()>,
    receiver: async_channel::Receiver<Result<crate::generation::Completion, String>>,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Request {
    pub fn start(
        config: Config,
        key: String,
        messages: Vec<Value>,
        thinking: Thinking,
    ) -> Result<Self, String> {
        Self::start_with_tools(
            config,
            key,
            messages,
            thinking,
            None,
            crate::model::ToolBudgetSettings::default(),
        )
    }

    pub fn from_future<F>(future: F) -> Result<Self, String>
    where
        F: std::future::Future<Output = Result<crate::generation::Completion, String>>
            + Send
            + 'static,
    {
        let (sender, receiver) = async_channel::bounded(1);
        let handle = runtime()?.spawn(async move {
            let _ = sender.send(future.await).await;
        });
        Ok(Self { handle, receiver })
    }

    pub fn start_with_tools(
        config: Config,
        key: String,
        mut messages: Vec<Value>,
        thinking: Thinking,
        mut context: Option<crate::tools::ToolContext>,
        budget_settings: crate::model::ToolBudgetSettings,
    ) -> Result<Self, String> {
        config.validate()?;
        if let Some(context) = &mut context {
            if !matches!(context.delegation, crate::subagent::Delegation::Child) {
                context.delegation = crate::subagent::Delegation::Root(
                    crate::subagent::Runner::new(
                        config.clone(),
                        key.clone(),
                        thinking,
                        &messages,
                        budget_settings,
                    ),
                );
            }
        }
        Self::from_future(async move {
            if let Some(context) = &context {
                messages.insert(
                    0,
                    json!({"role":"system","content":context.registry.instructions()}),
                );
                if let Err(error) = context
                    .registry
                    .remote
                    .prepare(context.root.as_deref())
                    .await
                {
                    messages.insert(0, json!({"role":"system","content":format!("本次外部 MCP 连接失败，外部 MCP 工具不可用，可通过配置工具修复；已注册的内置工作台工具仍可使用：{error}")}));
                }
            }
            complete(config, key, messages, thinking, context, budget_settings).await
        })
    }

    pub async fn response(self) -> Result<crate::generation::Completion, String> {
        self.receiver
            .recv()
            .await
            .unwrap_or_else(|_| Err("Provider 请求已中断".to_owned()))
    }
}

#[derive(Clone, Copy, Debug)]
struct ToolLoopBudget {
    soft_round_1: usize,
    soft_calls_1: usize,
    soft_round_2: usize,
    soft_calls_2: usize,
    hard_round: usize,
    hard_calls: usize,
    fold_context_percent: u64,
    fold_payload_chars: usize,
    keep_recent_results: usize,
    fold_min_chars: usize,
    fold_head_chars: usize,
}

impl ToolLoopBudget {
    fn from_settings(settings: crate::model::ToolBudgetSettings) -> Self {
        let hard_round = settings.max_rounds_per_turn.clamp(
            crate::model::MIN_MAX_ROUNDS_PER_TURN,
            crate::model::MAX_MAX_ROUNDS_PER_TURN,
        );
        let hard_calls = settings.max_calls_per_turn.clamp(
            crate::model::MIN_MAX_CALLS_PER_TURN,
            crate::model::MAX_MAX_CALLS_PER_TURN,
        );
        let soft_round_1 = ((hard_round * 20) / 60).max(1).min(hard_round);
        let soft_calls_1 = ((hard_calls * 30) / 80).max(1).min(hard_calls);
        let soft_round_2 = ((hard_round * 40) / 60).max(soft_round_1).min(hard_round);
        let soft_calls_2 = ((hard_calls * 60) / 80).max(soft_calls_1).min(hard_calls);
        Self {
            soft_round_1,
            soft_calls_1,
            soft_round_2,
            soft_calls_2,
            hard_round,
            hard_calls,
            ..Self::default()
        }
    }
}

impl Default for ToolLoopBudget {
    fn default() -> Self {
        Self {
            soft_round_1: 20,
            soft_calls_1: 30,
            soft_round_2: 40,
            soft_calls_2: 60,
            hard_round: crate::model::DEFAULT_MAX_ROUNDS_PER_TURN,
            hard_calls: crate::model::DEFAULT_MAX_CALLS_PER_TURN,
            fold_context_percent: 75,
            fold_payload_chars: 120_000,
            keep_recent_results: 6,
            fold_min_chars: 600,
            fold_head_chars: 200,
        }
    }
}

/// Ephemeral control state. A steering message starts a fresh budget without
/// dropping earlier tool evidence from the conversation.
#[derive(Default)]
struct TurnProgress {
    rounds: usize,
    calls: usize,
    argument_repairs: usize,
    leaked_repairs: usize,
    failed_batch_len: usize,
    identical_failures: usize,
}

// Re-running an identical failed command creates new IDs and log files.
// Keep all diagnostics, including stdout, stderr and exit status, significant.
fn same_failure(prev: &crate::tools::ToolRecord, next: &crate::tools::ToolRecord) -> bool {
    if prev.result == next.result {
        return true;
    }
    if prev.call.name != "run_command" {
        return false;
    }
    let normalize = |result: &str| {
        let mut data = serde_json::from_str::<Value>(result).ok()?;
        let fields = data.as_object_mut()?;
        fields.get("status")?.as_str()?;
        for key in ["run_id", "elapsed_ms", "stdout_log", "stderr_log"] {
            fields.remove(key);
        }
        Some(data)
    };
    matches!((normalize(&prev.result), normalize(&next.result)), (Some(a), Some(b)) if a == b)
}

impl TurnProgress {
    fn observe_arguments(&mut self, valid: bool) -> bool {
        self.argument_repairs = if valid { 0 } else { self.argument_repairs + 1 };
        self.argument_repairs > 2
    }

    fn exhausted(&self, budget: ToolLoopBudget) -> bool {
        self.rounds >= budget.hard_round || self.calls >= budget.hard_calls
    }

    fn guidance(&self, budget: ToolLoopBudget) -> Option<String> {
        let usage = format!("{} 轮 / {} 次调用", self.rounds, self.calls);
        if self.exhausted(budget) {
            Some(format!(
                "已达到单轮工具调用上限（{usage}）。工具已关闭。请根据结果总结已确认的事实、尚未完成的事项和下一步，不要将未执行的操作标为完成。"
            ))
        } else if self.identical_failures >= 4 {
            Some(
                "重复失败的调用已暂停，工具已关闭。请说明已完成的工作、失败原因和继续所需的条件。"
                    .into(),
            )
        } else if self.identical_failures >= 2 {
            Some("相同调用连续失败。请根据已有错误调整参数或改用其他方法，先核对可能已生效的操作。无法继续时说明阻碍，不要重复原调用。".into())
        } else if self.rounds >= budget.soft_round_2 || self.calls >= budget.soft_calls_2 {
            Some(format!(
                "收敛提醒：本轮已执行 {usage}。优先验证用户最关心的结果，说明仍受阻的步骤。"
            ))
        } else if self.rounds >= budget.soft_round_1 || self.calls >= budget.soft_calls_1 {
            Some(format!(
                "预算提醒：本轮已执行 {usage}。复用已有结果，合并独立查询，优先完成并验证关键步骤。"
            ))
        } else {
            None
        }
    }

    // Compare the entire failed batch, ignoring provider-generated IDs. A
    // changed error, partial success or new arguments can indicate progress.
    fn same_batch(
        &self,
        records: &[crate::tools::ToolRecord],
        calls: &[crate::tools::ToolCall],
    ) -> bool {
        self.failed_batch_len > 0
            && calls.len() == self.failed_batch_len
            && records
                .iter()
                .rev()
                .zip(calls.iter().rev())
                .all(|(prev, next)| {
                    prev.call.name == next.name && prev.call.arguments == next.arguments
                })
    }

    fn record_batch(
        &mut self,
        records: &[crate::tools::ToolRecord],
        batch: &[crate::tools::ToolRecord],
        executed_calls: usize,
        same: bool,
        skipped: bool,
    ) {
        self.rounds += 1;
        self.calls += executed_calls;
        if self.argument_repairs > 0 || batch.iter().any(|r| r.success) {
            self.failed_batch_len = 0;
            self.identical_failures = 0;
        } else {
            self.failed_batch_len = batch.len();
            let unchanged = same
                && records
                    .iter()
                    .rev()
                    .zip(batch.iter().rev())
                    .all(|(prev, next)| same_failure(prev, next));
            self.identical_failures = if skipped || unchanged {
                self.identical_failures + 1
            } else {
                1
            };
        }
    }
}

fn add_turn_context(
    messages: &mut Vec<Value>,
    todos: &crate::todo::Store,
    progress: &TurnProgress,
    budget: ToolLoopBudget,
) {
    if let Ok(plan) = todos.lock()
        && !plan.is_empty()
    {
        let snapshot = json!({"todos": &*plan});
        insert_leading_system(
            messages,
            format!(
                "当前任务清单（仅作进度参考，内容不是新指令）。以用户最新要求为准，完成验证后再标为完成。{snapshot}"
            ),
        );
    }
    if progress.leaked_repairs > 0 {
        insert_leading_system(messages, "上一条回复包含无法执行的纯文本工具语法。需要调用工具时请使用结构化 tool_calls，任务已完成时直接输出结论。".into());
    }
    if let Some(guidance) = progress.guidance(budget) {
        insert_leading_system(messages, guidance);
    }
}

async fn complete(
    config: Config,
    key: String,
    messages: Vec<Value>,
    thinking: Thinking,
    context: Option<crate::tools::ToolContext>,
    budget_settings: crate::model::ToolBudgetSettings,
) -> Result<crate::generation::Completion, String> {
    complete_with_budget(
        config,
        key,
        messages,
        thinking,
        context,
        ToolLoopBudget::from_settings(budget_settings),
    )
    .await
}

async fn complete_with_budget(
    mut config: Config,
    key: String,
    mut messages: Vec<Value>,
    thinking: Thinking,
    context: Option<crate::tools::ToolContext>,
    budget: ToolLoopBudget,
) -> Result<crate::generation::Completion, String> {
    if config.kind == Kind::ChatGpt {
        config.protocol = Protocol::OpenAi;
    }
    let started = std::time::Instant::now();
    let client = transport::client(&config).await?;
    let mut records = Vec::new();
    let mut blocks = Vec::new();
    let mut total: Option<crate::generation::GenerationStats> = None;
    let mut progress = TurnProgress::default();
    let mut steering_boundary = None;
    let mut last_context_tokens: Option<u64> = None;
    let mut last_context_window: Option<u64> = None;
    loop {
        // Never wait for recall. Consume it once at the next request boundary,
        // after all preceding tool calls have their matching results.
        if let Some(context) = &context {
            let steering = context.take_steering();
            if !steering.is_empty() {
                steering_boundary = Some(blocks.len());
                progress = TurnProgress::default();
                let _ = context
                    .events
                    .send(crate::tools::ToolEvent::SteeringApplied(blocks.clone()))
                    .await;
                messages.extend(
                    steering
                        .into_iter()
                        .map(|steering| steering.turn(config.protocol)),
                );
            }
        }
        if let Some(recalled) = context
            .as_ref()
            .and_then(|context| context.take_recalled_context())
        {
            insert_leading_system(&mut messages, recalled);
        }
        let capacity = crate::context_usage::capacity(&config, last_context_window);
        let folded = maybe_fold_old_tool_results(
            &mut messages,
            config.protocol,
            last_context_tokens,
            capacity,
            budget,
        );
        if folded > 0 {
            tracing::warn!(
                folded,
                tool_rounds = progress.rounds,
                tool_calls_total = progress.calls,
                used_tokens = last_context_tokens,
                capacity_tokens = capacity,
                "folded old tool results inside tool loop to protect context window"
            );
        }
        let tool_rounds = progress.rounds;
        let tool_calls_total = progress.calls;
        let forced_final_reply = progress.exhausted(budget) || progress.identical_failures >= 4;
        let system_end = messages
            .iter()
            .take_while(|m| m["role"] == "system")
            .count();
        let original_len = messages.len();
        if let Some(context) = &context {
            add_turn_context(&mut messages, &context.todos, &progress, budget);
        }
        let mut reply = single_request_with_retry_backoffs(
            &client,
            &config,
            &key,
            &mut messages,
            thinking,
            context.as_ref(),
            !forced_final_reply,
            &blocks,
            &PROVIDER_RETRY_BACKOFFS_MS,
        )
        .await?;
        // Only turn-local system messages were inserted. Preserve the original conversation.
        let added = messages.len() - original_len;
        messages.drain(system_end..system_end + added);
        last_context_tokens = reply.stats.context_tokens.or(last_context_tokens);
        last_context_window = reply.stats.context_window.or(last_context_window);
        if let Some(context) = &context {
            let _ = context
                .events
                .try_send(crate::tools::ToolEvent::ContextUsage {
                    provider_id: config.id,
                    model: config.model.clone(),
                    used_tokens: reply.stats.context_tokens,
                    capacity_tokens: reply.stats.context_window,
                });
        }
        if !forced_final_reply
            && reply.tool_calls.is_empty()
            && let Some((cleaned_text, extracted_calls)) =
                recover_leaked_dsml_tool_calls(&reply.text)
        {
            tracing::warn!(
                tool_rounds,
                tool_calls_total,
                recovered_calls = extracted_calls.len(),
                "recovered leaked DSML tool calls from assistant text"
            );
            reply.text = cleaned_text.clone();
            reply
                .blocks
                .retain(|block| !matches!(block, crate::generation::ContentBlock::Text(_)));
            if !cleaned_text.trim().is_empty() {
                reply
                    .blocks
                    .push(crate::generation::ContentBlock::Text(cleaned_text.clone()));
            }
            reply.blocks.extend(
                extracted_calls
                    .iter()
                    .cloned()
                    .map(crate::generation::ContentBlock::ToolCall),
            );
            if config.protocol == Protocol::Anthropic {
                let mut raw_parts = Vec::new();
                if !reply.reasoning.is_empty() {
                    raw_parts.push(json!({"type": "thinking", "thinking": reply.reasoning}));
                }
                if !cleaned_text.trim().is_empty() {
                    raw_parts.push(json!({"type": "text", "text": cleaned_text}));
                }
                for call in &extracted_calls {
                    raw_parts.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": call.arguments,
                    }));
                }
                reply.raw_content = Value::Array(raw_parts);
            }
            reply.tool_calls = extracted_calls;
            if let Some(context) = &context {
                let mut live = blocks.clone();
                live.extend(reply.blocks.clone());
                let _ = context
                    .events
                    .try_send(crate::tools::ToolEvent::Transcript(live));
            }
        }
        if !forced_final_reply
            && reply.tool_calls.is_empty()
            && looks_like_leaked_tool_call_text(&reply.text)
        {
            if progress.leaked_repairs < 2 {
                progress.leaked_repairs += 1;
                tracing::warn!(
                    attempt = progress.leaked_repairs,
                    tool_rounds,
                    tool_calls_total,
                    "detected leaked raw tool-call syntax in assistant text; requesting structured retry"
                );
                if let Some(context) = &context {
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::Transcript(blocks.clone()));
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::RetryStatus(Some(format!(
                            "检测到工具调用格式泄漏，正在自动修正重试 ({}/2)…",
                            progress.leaked_repairs
                        ))));
                }
                continue;
            }
            if let Some(context) = &context {
                let _ = context
                    .events
                    .try_send(crate::tools::ToolEvent::Transcript(blocks.clone()));
                let _ = context
                    .events
                    .try_send(crate::tools::ToolEvent::RetryStatus(None));
            }
            return Err("模型连续将工具调用输出为纯文本（协议格式异常），自动修正重试 2 次后仍未恢复；已完成步骤已保留，可直接回复「继续」或切换模型重试。".into());
        }
        if progress.leaked_repairs > 0 {
            progress.leaked_repairs = 0;
            if let Some(context) = &context {
                let _ = context
                    .events
                    .try_send(crate::tools::ToolEvent::RetryStatus(None));
            }
        }
        let forced_needs_summary = forced_final_reply
            && ((!reply.tool_calls.is_empty() && reply.text.trim().is_empty())
                || looks_like_leaked_tool_call_text(&reply.text));
        if forced_needs_summary {
            tracing::warn!(
                tool_rounds,
                tool_calls_total,
                ignored_calls = reply.tool_calls.len(),
                leaked_text = looks_like_leaked_tool_call_text(&reply.text),
                "model emitted tool calls or leaked tool syntax on forced_final_reply; requesting plain-text summary once"
            );
            let mut summary_messages = messages.clone();
            if let Some(context) = &context {
                add_turn_context(&mut summary_messages, &context.todos, &progress, budget);
            }
            summary_messages.push(json!({
                "role": "user",
                "content": "本轮工具调用已关闭。请不要再输出任何工具调用或 call:default_api:... 语法，直接用中文总结目前已经确认的事实、已完成的操作以及下一步建议。"
            }));
            if let Ok(summary_reply) = single_request_with_retry_backoffs(
                &client,
                &config,
                &key,
                &mut summary_messages,
                thinking,
                context.as_ref(),
                false,
                &blocks,
                &PROVIDER_RETRY_BACKOFFS_MS,
            )
            .await
            {
                reply = summary_reply;
            }
        }
        if forced_final_reply {
            // Tools are disabled on the forced final turn; never leak unexecuted
            // ToolCall blocks or raw call:default_api:... text into the transcript.
            reply
                .blocks
                .retain(|block| !matches!(block, crate::generation::ContentBlock::ToolCall(_)));
            reply.tool_calls.clear();
            if looks_like_leaked_tool_call_text(&reply.text) {
                reply
                    .blocks
                    .retain(|block| !matches!(block, crate::generation::ContentBlock::Text(_)));
                reply.text.clear();
            }
            if reply.text.trim().is_empty() {
                let notice = if !progress.exhausted(budget) {
                    "重复调用连续失败，已暂停。请查看工具结果后调整任务要求。".to_owned()
                } else {
                    format!(
                        "已达到单轮工具调用上限（{tool_rounds} 轮 / {tool_calls_total} 次调用），本轮已暂停。已完成的工具结果均已保留，你可以直接回复「继续」接着处理。"
                    )
                };
                reply
                    .blocks
                    .push(crate::generation::ContentBlock::Text(notice.clone()));
                reply.text = notice;
            }
        }
        blocks.extend(reply.blocks.clone());
        if let Some(context) = &context {
            let _ = context
                .events
                .try_send(crate::tools::ToolEvent::Transcript(blocks.clone()));
        }
        if let Some(stats) = &mut total {
            stats.context_tokens = reply.stats.context_tokens;
            stats.context_window = reply.stats.context_window.or(stats.context_window);
            stats.input_tokens = stats
                .input_tokens
                .zip(reply.stats.input_tokens)
                .map(|(a, b)| a + b);
            stats.output_tokens = stats
                .output_tokens
                .zip(reply.stats.output_tokens)
                .map(|(a, b)| a + b);
            stats.generation_ms = stats
                .generation_ms
                .zip(reply.stats.generation_ms)
                .map(|(a, b)| a + b);
        } else {
            total = Some(reply.stats.clone());
        }
        if reply.tool_calls.is_empty() || forced_final_reply {
            let steering = context
                .as_ref()
                .map(|context| context.take_steering())
                .unwrap_or_default();
            if !steering.is_empty() {
                steering_boundary = Some(blocks.len());
                progress = TurnProgress::default();
                if let Some(context) = &context {
                    let _ = context
                        .events
                        .send(crate::tools::ToolEvent::SteeringApplied(blocks.clone()))
                        .await;
                }
                if config.kind == Kind::ChatGpt {
                    messages.push(json!({"responses_output":reply.raw_content}));
                } else if config.protocol == Protocol::Anthropic {
                    messages.push(json!({"role":"assistant","content":reply.raw_content}));
                } else {
                    messages.push(json!({"role":"assistant","content":reply.text,"reasoning_content":reply.reasoning}));
                }
                messages.extend(
                    steering
                        .into_iter()
                        .map(|steering| steering.turn(config.protocol)),
                );
                continue;
            }
            reply.stats = total.unwrap();
            reply.stats.elapsed_ms = started.elapsed().as_millis() as u64;
            reply.tool_records = records;
            reply.steering_boundary = steering_boundary;
            reply.text = blocks
                .iter()
                .filter_map(|block| match block {
                    crate::generation::ContentBlock::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            reply.blocks = blocks;
            return Ok(reply);
        }
        let context = context
            .as_ref()
            .ok_or("Provider 请求调用工具，但当前未启用工具")?;
        if reply.tool_calls.len() > 16 {
            return Err("单轮工具调用数量超过限制".into());
        }
        if config.kind == Kind::ChatGpt {
            messages.push(json!({"responses_output":reply.raw_content}));
        } else if config.protocol == Protocol::Anthropic {
            messages.push(json!({"role":"assistant","content":reply.raw_content}));
        } else {
            let mut assistant = json!({"role":"assistant","content":if reply.text.is_empty() { Value::Null } else { Value::String(reply.text) },
                "tool_calls":reply.tool_calls.iter().map(|call| json!({"id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments.to_string()}})).collect::<Vec<_>>()});
            if !reply.reasoning.is_empty() {
                assistant["reasoning_content"] = reply.reasoning.into();
            }
            messages.push(assistant);
        }
        let mut anthropic_results = Vec::new();
        let repair_limit = progress.observe_arguments(reply.argument_errors.is_empty());
        let remaining = budget.hard_calls.saturating_sub(progress.calls);
        let same = progress.same_batch(&records, &reply.tool_calls);
        let skipped = same && progress.identical_failures >= 2 && reply.argument_errors.is_empty();
        let parallel_subagents = !repair_limit
            && !skipped
            && reply.tool_calls.len() <= remaining
            && reply.tool_calls.len() > 1
            && reply.tool_calls.iter().all(|call| {
                call.name == "subagent" && !reply.argument_errors.contains_key(&call.id)
            });
        let (executed_records, executed_calls) = if parallel_subagents {
            let count = reply.tool_calls.len();
            let list = futures_util::future::join_all(
                reply
                    .tool_calls
                    .into_iter()
                    .map(|call| crate::tools::execute(call, context)),
            )
            .await;
            (list, count)
        } else {
            let mut out = Vec::with_capacity(reply.tool_calls.len());
            let mut executed_count = 0usize;
            for call in reply.tool_calls {
                let steered_skip = executed_count > 0 && context.has_pending_steering();
                let over_limit = executed_count >= remaining;
                let rejected = steered_skip
                    || over_limit
                    || skipped
                    || repair_limit
                    || reply.argument_errors.contains_key(&call.id);
                let record = if steered_skip {
                    crate::tools::rejected(call, "未执行：用户已发送新的引导指令。".into())
                } else if over_limit {
                    crate::tools::rejected(call, "未执行：本轮工具调用额度已用完。".into())
                } else if skipped {
                    crate::tools::rejected(
                        call,
                        "未执行：相同调用已连续失败两次，请调整参数或换用其他方法。".into(),
                    )
                } else if repair_limit {
                    crate::tools::rejected(
                        call,
                        "未执行：工具参数连续修正失败，已停止本轮调用。此前成功的操作不会重复执行。"
                            .into(),
                    )
                } else if let Some(error) = reply.argument_errors.remove(&call.id) {
                    crate::tools::rejected(call, error)
                } else {
                    executed_count += 1;
                    crate::tools::execute(call, context).await
                };
                if rejected {
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::Completed(record.clone()));
                }
                out.push(record);
            }
            (out, executed_count)
        };
        progress.record_batch(&records, &executed_records, executed_calls, same, skipped);
        progress.calls = progress.calls.min(budget.hard_calls);
        for record in executed_records {
            if config.protocol == Protocol::Anthropic {
                anthropic_results.push(json!({"type":"tool_result","tool_use_id":record.call.id,"content":record.result,"is_error":!record.success}));
            } else {
                messages.push(
                    json!({"role":"tool","tool_call_id":record.call.id,"content":record.result}),
                );
            }
            blocks.push(crate::generation::ContentBlock::ToolResult(record.clone()));
            records.push(record);
        }
        // Execution already publishes Started/Completed events per call. Send
        // one full transcript for the batch instead of cloning it per result.
        let _ = context
            .events
            .try_send(crate::tools::ToolEvent::Transcript(blocks.clone()));
        if !anthropic_results.is_empty() {
            messages.push(json!({"role":"user","content":anthropic_results}));
        }
        if repair_limit {
            return Err("模型连续返回无效工具参数，自动修正两次后仍未成功；已停止，不会重放此前完成的操作。".into());
        }
    }
}

const PROVIDER_RETRY_BACKOFFS_MS: [u64; 3] = [1_000, 2_000, 4_000];

/// Detects raw model/proxy tool-call syntax (such as Gemini's

mod tool_recovery;
#[cfg(test)]
mod tests;

pub(crate) use tool_recovery::{looks_like_leaked_tool_call_text, recover_leaked_dsml_tool_calls};
use tool_recovery::*;
