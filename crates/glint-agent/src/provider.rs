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

fn default_response_timeout_seconds() -> u64 {
    180
}

/// Non-secret provider configuration. API keys live in a separate SQLite table.
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_response_timeout_seconds")]
    pub response_timeout_seconds: u64,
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

pub struct Job<T> {
    handle: tokio::task::JoinHandle<()>,
    receiver: async_channel::Receiver<Result<T, String>>,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn start(
        future: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, receiver) = async_channel::bounded(1);
        let handle = crate::provider::runtime()?.spawn(async move {
            let _ = sender.send(future.await).await;
        });
        Ok(Self { handle, receiver })
    }
    pub async fn result(self) -> Result<T, String> {
        self.receiver
            .recv()
            .await
            .unwrap_or_else(|_| Err("后台操作已中断".to_owned()))
    }
}

#[derive(Default)]
pub struct ModelCatalog {
    pub models: Vec<String>,
    pub context_windows: std::collections::HashMap<String, u64>,
}

#[cfg(test)]
pub async fn list_models(config: Config, key: String) -> Result<Vec<String>, String> {
    Ok(list_model_catalog(config, key).await?.models)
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
            if message.role == Role::Notice || message.checkpoint {
                return interrupted_notice_messages(message, protocol);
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

/// Replays completed tool calls, full tool results, and partial text from an
/// interrupted turn (e.g. HTTP error, leaked-tool-call abort, or manual stop)
/// as structured protocol messages without summarizing or truncating context.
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
    out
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
                        "content": record.result,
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
                    "content": record.result,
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
        json!({"role": "user", "content": user_content(&self.text, &self.images, protocol)})
    }
}

pub fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    glint_runtime::tokio_runtime().map_err(|error| {
        tracing::error!(error = %error, "failed to initialize shared tokio runtime for provider");
        format!("无法启动 Provider 请求执行器：{error}")
    })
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
                let over_limit = executed_count >= remaining;
                let rejected = over_limit
                    || skipped
                    || repair_limit
                    || reply.argument_errors.contains_key(&call.id);
                let record = if over_limit {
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
/// `call:default_api:run_command{...}`, `<|call:...|>` tags, or DeepSeek DSML
/// `<｜DSML｜calls>` / `< | | DSML | | calls>` tags) that leaked into plain
/// assistant text instead of structured `tool_calls`.
pub(crate) fn looks_like_leaked_tool_call_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !find_dsml_tags_outside_fences(text).is_empty() {
        return true;
    }
    let mut in_fence = false;
    for line in trimmed.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() {
            continue;
        }
        if line.starts_with("<|call:")
            || line.starts_with("<|tool_call|>")
            || line.starts_with("<function_call>")
            || line.starts_with("<tool_call>")
        {
            return true;
        }
        if let Some(rest) = line.strip_prefix("call:default_api:") {
            let valid_name_end = rest
                .find('{')
                .filter(|&brace| {
                    brace > 0
                        && rest[..brace]
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                });
            if valid_name_end.is_some() {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DsmlTagKind {
    Calls,
    Invoke,
    Parameter,
    Other,
}

#[derive(Clone, Debug)]
struct DsmlTag {
    span: std::ops::Range<usize>,
    closing: bool,
    kind: DsmlTagKind,
    attrs: Vec<(String, String)>,
}

fn is_dsml_pipe(ch: char) -> bool {
    ch == '|' || ch == '｜'
}

fn parse_dsml_attributes(mut input: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    loop {
        input = input.trim_start();
        if input.is_empty() {
            break;
        }
        let key_len = input
            .char_indices()
            .take_while(|&(_, ch)| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            .map(|(idx, ch)| idx + ch.len_utf8())
            .last()
            .unwrap_or(0);
        if key_len == 0 {
            break;
        }
        let key = &input[..key_len];
        input = input[key_len..].trim_start();
        let Some(rest) = input.strip_prefix('=') else {
            break;
        };
        input = rest.trim_start();
        let (val, next) = if let Some(quote) = input.chars().next().filter(|&c| c == '"' || c == '\'')
        {
            let after_open = &input[quote.len_utf8()..];
            let mut end = None;
            let mut escaped = false;
            for (idx, ch) in after_open.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    end = Some(idx);
                    break;
                }
            }
            let Some(close_idx) = end else {
                break;
            };
            (
                after_open[..close_idx].to_owned(),
                &after_open[close_idx + quote.len_utf8()..],
            )
        } else {
            let val_len = input
                .char_indices()
                .take_while(|&(_, ch)| !ch.is_whitespace())
                .map(|(idx, ch)| idx + ch.len_utf8())
                .last()
                .unwrap_or(0);
            if val_len == 0 {
                break;
            }
            (input[..val_len].to_owned(), &input[val_len..])
        };
        attrs.push((key.to_owned(), val));
        input = next;
    }
    attrs
}

fn parse_dsml_tag(raw_tag: &str, span: std::ops::Range<usize>) -> Option<DsmlTag> {
    if raw_tag.contains('\n') || raw_tag.contains('\r') {
        return None;
    }
    let inner = raw_tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    let (closing, mut rest) = if let Some(after_slash) = inner.strip_prefix('/') {
        (true, after_slash.trim_start())
    } else {
        (false, inner)
    };
    let mut leading_pipes = 0usize;
    let mut prefix_bytes = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            prefix_bytes = idx + ch.len_utf8();
        } else if is_dsml_pipe(ch) {
            leading_pipes += 1;
            prefix_bytes = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if leading_pipes == 0 {
        return None;
    }
    rest = rest[prefix_bytes..].strip_prefix("DSML")?;
    let mut trailing_pipes = 0usize;
    let mut suffix_bytes = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            suffix_bytes = idx + ch.len_utf8();
        } else if is_dsml_pipe(ch) {
            trailing_pipes += 1;
            suffix_bytes = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if trailing_pipes == 0 {
        return None;
    }
    rest = &rest[suffix_bytes..];
    let name_len = rest
        .char_indices()
        .take_while(|&(_, ch)| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()
        .unwrap_or(0);
    if name_len == 0 {
        return None;
    }
    let tag_name = &rest[..name_len];
    let attr_str = rest[name_len..].trim().trim_end_matches('/');
    let kind = match tag_name {
        "calls" | "tool_calls" | "function_calls" => DsmlTagKind::Calls,
        "invoke" => DsmlTagKind::Invoke,
        "parameter" => DsmlTagKind::Parameter,
        _ => DsmlTagKind::Other,
    };
    Some(DsmlTag {
        span,
        closing,
        kind,
        attrs: parse_dsml_attributes(attr_str),
    })
}

fn find_dsml_tags_outside_fences(text: &str) -> Vec<DsmlTag> {
    let mut tags = Vec::new();
    let mut in_fence = false;
    let mut offset = 0usize;
    for segment in text.split_inclusive('\n') {
        let line_start = offset;
        offset += segment.len();
        let trimmed = segment.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut cursor = 0usize;
        while let Some(rel_lt) = segment[cursor..].find('<') {
            let lt = cursor + rel_lt;
            let Some(rel_gt) = segment[lt + 1..].find('>') else {
                break;
            };
            let gt = lt + 1 + rel_gt;
            let span = (line_start + lt)..(line_start + gt + 1);
            if let Some(tag) = parse_dsml_tag(&segment[lt..=gt], span) {
                tags.push(tag);
                cursor = gt + 1;
            } else {
                cursor = lt + 1;
            }
        }
    }
    tags
}

fn parse_dsml_parameter_value(raw: &str, string_attr: Option<&str>) -> Value {
    match string_attr {
        Some("true") => Value::String(raw.to_owned()),
        Some("false") => serde_json::from_str::<Value>(raw.trim())
            .unwrap_or_else(|_| Value::String(raw.to_owned())),
        _ => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Value::String(String::new())
            } else {
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(v @ (Value::Number(_) | Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_))) => v,
                    _ => Value::String(raw.to_owned()),
                }
            }
        }
    }
}

fn parse_single_dsml_invoke(
    open_invoke: &DsmlTag,
    inner_tags: &[DsmlTag],
    text: &str,
) -> Option<crate::tools::ToolCall> {
    let name = open_invoke
        .attrs
        .iter()
        .find(|(k, _)| k == "name")
        .map(|(_, v)| v.trim().to_owned())
        .filter(|n| !n.is_empty())?;
    let mut args = serde_json::Map::new();
    let mut idx = 0usize;
    while idx < inner_tags.len() {
        let tag = &inner_tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Parameter {
            if let Some(rel_end) = inner_tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Parameter)
            {
                let end_idx = idx + 1 + rel_end;
                let end_tag = &inner_tags[end_idx];
                if let Some((_, param_name)) = tag.attrs.iter().find(|(k, _)| k == "name") {
                    let param_name = param_name.trim();
                    if !param_name.is_empty() {
                        let string_attr = tag
                            .attrs
                            .iter()
                            .find(|(k, _)| k == "string")
                            .map(|(_, v)| v.as_str());
                        let raw_val = &text[tag.span.end..end_tag.span.start];
                        args.insert(
                            param_name.to_owned(),
                            parse_dsml_parameter_value(raw_val, string_attr),
                        );
                    }
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    Some(crate::tools::ToolCall {
        id: format!("dsml_{}", Uuid::new_v4()),
        name,
        arguments: Value::Object(args),
    })
}

fn parse_dsml_invokes_in_slice(
    tags: &[DsmlTag],
    text: &str,
) -> Vec<crate::tools::ToolCall> {
    let mut calls = Vec::new();
    let mut idx = 0usize;
    while idx < tags.len() {
        let tag = &tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Invoke {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Invoke)
            {
                let end_idx = idx + 1 + rel_end;
                if let Some(call) = parse_single_dsml_invoke(tag, &tags[idx + 1..end_idx], text) {
                    calls.push(call);
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    calls
}

/// Extracts leaked DeepSeek DSML tool call blocks (`<｜DSML｜calls>` or
/// `< | | DSML | | calls>`) from assistant text and returns `(cleaned_text, calls)`.
pub(crate) fn recover_leaked_dsml_tool_calls(
    text: &str,
) -> Option<(String, Vec<crate::tools::ToolCall>)> {
    let tags = find_dsml_tags_outside_fences(text);
    if tags.is_empty() {
        return None;
    }
    let mut calls = Vec::new();
    let mut remove_spans: Vec<std::ops::Range<usize>> = Vec::new();
    let mut idx = 0usize;
    while idx < tags.len() {
        let tag = &tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Calls {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Calls)
            {
                let end_idx = idx + 1 + rel_end;
                let batch = parse_dsml_invokes_in_slice(&tags[idx + 1..end_idx], text);
                if !batch.is_empty() {
                    remove_spans.push(tag.span.start..tags[end_idx].span.end);
                    calls.extend(batch);
                }
                idx = end_idx + 1;
                continue;
            }
        } else if !tag.closing && tag.kind == DsmlTagKind::Invoke {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Invoke)
            {
                let end_idx = idx + 1 + rel_end;
                if let Some(call) = parse_single_dsml_invoke(tag, &tags[idx + 1..end_idx], text) {
                    remove_spans.push(tag.span.start..tags[end_idx].span.end);
                    calls.push(call);
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    if calls.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for span in remove_spans {
        if span.start > cursor {
            cleaned.push_str(&text[cursor..span.start]);
        }
        cursor = span.end;
    }
    if cursor < text.len() {
        cleaned.push_str(&text[cursor..]);
    }
    let cleaned = cleaned.trim().to_owned();
    Some((cleaned, calls))
}

#[allow(clippy::too_many_arguments)]
async fn single_request_with_retry_backoffs(
    client: &Client,
    config: &Config,
    key: &str,
    messages: &mut [Value],
    thinking: Thinking,
    context: Option<&crate::tools::ToolContext>,
    include_tools: bool,
    prefix: &[crate::generation::ContentBlock],
    backoffs_ms: &[u64],
) -> Result<crate::generation::Completion, String> {
    let max_retries = backoffs_ms.len();
    let mut attempt = 0usize;
    let mut reduced = false;
    loop {
        match single_request(
            client,
            config,
            key,
            messages,
            thinking,
            context,
            include_tools,
            prefix,
        )
        .await
        {
            Ok(reply) => {
                if (attempt > 0 || reduced)
                    && let Some(context) = context
                {
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::RetryStatus(None));
                }
                return Ok(reply);
            }
            Err(error) => {
                // Retry only the failed HTTP request, never the tool loop.
                // A second overflow, or no reducible content, returns the original error.
                if matches!(error, RequestError::ContextOverflow(_))
                    && !reduced
                    && !context.is_some_and(|ctx| ctx.events.is_closed())
                {
                    let emergency = ToolLoopBudget {
                        fold_payload_chars: 0,
                        keep_recent_results: 0,
                        ..Default::default()
                    };
                    if maybe_fold_old_tool_results(messages, config.protocol, None, None, emergency)
                        > 0
                    {
                        reduced = true;
                        if let Some(ctx) = context {
                            let _ = ctx
                                .events
                                .try_send(crate::tools::ToolEvent::Transcript(prefix.to_vec()));
                            let _ =
                                ctx.events
                                    .try_send(crate::tools::ToolEvent::RetryStatus(Some(
                                        "上下文已满，已缩短工具输出，正在重试…".into(),
                                    )));
                        }
                        continue;
                    }
                }
                let retry = error.retry(Duration::from_millis(
                    backoffs_ms.get(attempt).copied().unwrap_or_default(),
                ));
                let retryable = retry.is_some();
                if !retryable || attempt >= max_retries {
                    if (attempt > 0 || reduced)
                        && let Some(context) = context
                    {
                        let _ = context
                            .events
                            .try_send(crate::tools::ToolEvent::RetryStatus(None));
                    }
                    if retryable && attempt > 0 {
                        return Err(format!("已自动重试 {attempt} 次仍失败：{error}"));
                    }
                    return Err(error.to_string());
                }
                if context.is_some_and(|ctx| ctx.events.is_closed()) {
                    return Err(error.to_string());
                }
                let (delay, reason) = retry.unwrap();
                let backoff_ms = delay.as_millis() as u64;
                attempt += 1;
                tracing::warn!(
                    attempt,
                    max_retries,
                    backoff_ms,
                    error = %error,
                    "retrying transient provider request failure"
                );
                if let Some(context) = context {
                    // Roll back any partial stream output from the failed attempt.
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::Transcript(prefix.to_vec()));

                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::RetryStatus(Some(format!(
                            "{reason}，正在自动重试 ({attempt}/{max_retries})…"
                        ))));
                }
                tokio::time::sleep(delay).await;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn single_request(
    client: &Client,
    config: &Config,
    key: &str,
    messages: &[Value],
    thinking: Thinking,
    context: Option<&crate::tools::ToolContext>,
    include_tools: bool,
    prefix: &[crate::generation::ContentBlock],
) -> Result<crate::generation::Completion, RequestError> {
    if config.kind == Kind::ChatGpt {
        return crate::chatgpt::single_request(
            client,
            config,
            messages.to_vec(),
            thinking,
            context,
            include_tools,
            prefix,
        )
        .await;
    }
    let started = std::time::Instant::now();
    let endpoint = config.endpoint()?;
    let mut body = if config.protocol == Protocol::Anthropic {
        let system: Vec<_> = messages
            .iter()
            .filter(|message| message["role"] == "system")
            .filter_map(|message| message["content"].as_str())
            .collect();
        let dialogue = merge_anthropic_dialogue(messages);
        let mut body =
            json!({"model":config.model,"messages":dialogue,"max_tokens":8192,"stream":true});
        // DeepSeek's default reasoning can consume the entire old 8K budget
        // before producing an answer. Match the budget already used for High.
        if config.model.starts_with("deepseek") && thinking != Thinking::Off {
            body["max_tokens"] = json!(32768);
        }
        if !system.is_empty() {
            body["system"] = system.join("\n\n").into();
        }
        body
    } else {
        let normalized = normalize_openai_messages(messages);
        json!({"model":config.model,"messages":normalized,"stream":true,"stream_options":{"include_usage":true}})
    };
    if include_tools && let Some(context) = context {
        body["tools"] = context.definitions(config.protocol == Protocol::Anthropic);
    }
    thinking.apply(&mut body, config.protocol);
    let mut request = client.post(endpoint).json(&body);
    if config.protocol == Protocol::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if !key.is_empty() {
        request = if config.protocol == Protocol::Anthropic {
            let mut value =
                reqwest::header::HeaderValue::from_str(key).map_err(|_| "API Key 格式无效")?;
            value.set_sensitive(true);
            request.header("x-api-key", value)
        } else {
            request.bearer_auth(key)
        };
    }
    let mut response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            RequestError::Timeout("Provider 请求超时，请稍后重试".into())
        } else if error.is_connect() {
            RequestError::Connection("无法连接 Provider，请检查地址与网络".into())
        } else {
            RequestError::Connection("Provider 网络请求失败".into())
        }
    })?;
    if response.status().is_success()
        && response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"))
    {
        let mut stream = crate::generation::StreamCompletion::default();
        let mut bytes = 0;
        let mut last_context = None;
        let mut publisher = crate::generation::StreamPublisher::default();
        let mut last_snapshot = std::time::Instant::now() - Duration::from_millis(50);
        while let Some(chunk) = response.chunk().await.map_err(response_read_error)? {
            bytes += chunk.len();
            if bytes > 4 * 1024 * 1024 {
                return Err("Provider 响应超过 4MB 限制".into());
            }
            stream.push(&chunk, started.elapsed().as_millis() as u64)?;
            if let Some(context) = context {
                let used = stream.context_tokens();
                if used.is_some() && used != last_context {
                    last_context = used;
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::ContextUsage {
                            provider_id: config.id,
                            model: config.model.clone(),
                            used_tokens: used,
                            capacity_tokens: None,
                        });
                }
                if !stream.ended && last_snapshot.elapsed() >= Duration::from_millis(50) {
                    publisher.publish(&context.events, prefix, stream.text_parts(), || {
                        stream.snapshot()
                    });
                    last_snapshot = std::time::Instant::now();
                }
            }
            if stream.ended {
                break;
            }
        }
        if let Some(context) = context {
            publisher.publish(&context.events, prefix, stream.text_parts(), || {
                stream.snapshot()
            });
        }
        return stream.finish_request(started.elapsed().as_millis() as u64);
    }
    let parsed = response_json(response, key).await?;
    if let Some(context) = context {
        let mut received = prefix.to_vec();
        if config.protocol == Protocol::Anthropic {
            received.extend(crate::generation::anthropic_blocks(&parsed["content"]));
        } else {
            let message = &parsed["choices"][0]["message"];
            if let Some(text) = message["reasoning_content"]
                .as_str()
                .filter(|text| !text.is_empty())
            {
                received.push(crate::generation::ContentBlock::Thinking(text.into()));
            }
            if let Some(text) = message["content"].as_str().filter(|text| !text.is_empty()) {
                received.push(crate::generation::ContentBlock::Text(text.into()));
            }
        }
        let _ = context
            .events
            .try_send(crate::tools::ToolEvent::Transcript(received));
    }
    let stop = if config.protocol == Protocol::Anthropic {
        parsed["stop_reason"].as_str()
    } else {
        parsed["choices"][0]["finish_reason"].as_str()
    };
    if let Some(error) = crate::generation::stop_error(stop) {
        return Err(error.into());
    }
    let mut metrics = crate::generation::Metrics::default();
    metrics.usage(&parsed["usage"]);
    let stats = metrics.finish(started.elapsed().as_millis() as u64);
    if config.protocol == Protocol::Anthropic {
        let text = parsed["content"]
            .as_array()
            .ok_or("Provider 未返回 Anthropic 文本内容")?
            .iter()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let decoded = crate::tools::decode_calls(&parsed["content"], true)?;
        let tool_calls = decoded.calls;
        let mut raw_content = parsed["content"].clone();
        if let Some(parts) = raw_content.as_array_mut() {
            for part in parts {
                if part["id"]
                    .as_str()
                    .is_some_and(|id| decoded.errors.contains_key(id))
                {
                    part["input"] = json!({});
                }
            }
        }
        return if text.trim().is_empty() && tool_calls.is_empty() {
            Err(crate::generation::empty_reply_error(
                stop,
                parsed["content"]
                    .as_array()
                    .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "thinking")),
            )
            .into())
        } else {
            Ok(crate::generation::Completion {
                text,
                stats,
                tool_calls,
                blocks: crate::generation::anthropic_blocks(&raw_content),
                argument_errors: decoded.errors,
                raw_content,
                ..Default::default()
            })
        };
    }
    let message = &parsed["choices"][0]["message"];
    let text = message["content"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            message["content"].as_array().map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
        .or_else(|| message["refusal"].as_str().map(str::to_owned));
    let text = text.unwrap_or_default();
    let decoded = crate::tools::decode_calls(message, false)?;
    let tool_calls = decoded.calls;
    if text.trim().is_empty() && tool_calls.is_empty() {
        return Err(crate::generation::empty_reply_error(
            stop,
            message["reasoning_content"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
        )
        .into());
    }
    let mut blocks = Vec::new();
    if let Some(reasoning) = message["reasoning_content"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        blocks.push(crate::generation::ContentBlock::Thinking(reasoning.into()));
    }
    if !text.is_empty() {
        blocks.push(crate::generation::ContentBlock::Text(text.clone()));
    }
    blocks.extend(
        tool_calls
            .iter()
            .cloned()
            .map(crate::generation::ContentBlock::ToolCall),
    );
    Ok(crate::generation::Completion {
        blocks,
        text,
        stats,
        tool_calls,
        argument_errors: decoded.errors,
        reasoning: message["reasoning_content"].as_str().unwrap_or("").into(),
        ..Default::default()
    })
}

fn response_read_error(error: reqwest::Error) -> RequestError {
    if error.is_timeout() {
        RequestError::Timeout(
            "读取 Provider 响应超时：等待后续数据超时，请检查网络或 Provider 状态".into(),
        )
    } else {
        RequestError::Interrupted(
            "读取 Provider 响应失败：连接中断或响应不完整，请检查网络或 Provider 状态".into(),
        )
    }
}

const FOLDED_TOOL_RESULT_PREFIX: &str = "[早期工具结果已折叠";

fn format_folded_tool_result(text: &str, head_chars: usize) -> String {
    let char_len = text.chars().count();
    // Keep the trailing error/exit status as well as the start of the output.
    let text = text.trim();
    let head: String = text.chars().take(head_chars.div_ceil(2)).collect();
    let tail: String = text
        .chars()
        .rev()
        .take(head_chars / 2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{FOLDED_TOOL_RESULT_PREFIX}，原长 {char_len} 字符，首尾节选：{head}…{tail}]")
}

fn maybe_fold_old_tool_results(
    messages: &mut [Value],
    protocol: Protocol,
    used_tokens: Option<u64>,
    capacity_tokens: Option<u64>,
    budget: ToolLoopBudget,
) -> usize {
    let near_window_limit = used_tokens.zip(capacity_tokens).is_some_and(|(used, cap)| {
        cap > 0 && (used as u128) * 100 >= (cap as u128) * (budget.fold_context_percent as u128)
    });
    // Character budget for tool payloads only. This is a soft guard, never
    // reported as measured token usage. Keep the existing cap for unknown models.
    let limit = capacity_tokens
        .filter(|cap| *cap > 0)
        .map_or(budget.fold_payload_chars, |cap| {
            budget.fold_payload_chars.min(cap as usize)
        });
    let mut slots = Vec::new();
    for message in messages {
        match protocol {
            Protocol::OpenAi if message["role"] == "tool" => {
                if let Some(Value::String(text)) = message.get_mut("content") {
                    slots.push(text);
                }
            }
            Protocol::Anthropic if message["role"] == "user" => {
                if let Some(Value::Array(parts)) = message.get_mut("content") {
                    for part in parts {
                        if part["type"] == "tool_result"
                            && let Some(Value::String(text)) = part.get_mut("content")
                        {
                            slots.push(text);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut total: usize = slots.iter().map(|text| text.chars().count()).sum();
    if !near_window_limit && total < limit {
        return 0;
    }
    let older = slots.len().saturating_sub(budget.keep_recent_results);
    let mut folded = 0;
    for (index, text) in slots.into_iter().enumerate() {
        if index >= older && total <= limit {
            break;
        }
        // Previously shortened recent results can still be large. They may
        // need a second reduction after overflow or when they become old.
        let len = text.chars().count();
        if len <= budget.fold_min_chars {
            continue;
        }
        // Preserve as much of recent results as fits, including trailing status.
        let keep = if index < older {
            budget.fold_head_chars
        } else {
            limit
                .saturating_sub(total - len)
                .saturating_sub(64)
                .max(budget.fold_head_chars)
        };
        let summary = format_folded_tool_result(text, keep);
        let shortened = summary.chars().count();
        if shortened < len {
            total -= len - shortened;
            *text = summary;
            folded += 1;
        }
    }
    folded
}

fn insert_leading_system(messages: &mut Vec<Value>, content: String) {
    let index = messages
        .iter()
        .take_while(|message| message["role"] == "system")
        .count();
    messages.insert(index, json!({"role": "system", "content": content}));
}

fn normalize_openai_messages(messages: &[Value]) -> Vec<Value> {
    let mut system = Vec::new();
    let mut rest = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            system.push(message.clone());
        } else {
            rest.push(message.clone());
        }
    }
    system.extend(rest);
    system
}

fn anthropic_content_blocks(content: &Value) -> Vec<Value> {
    match content {
        Value::Array(items) => items.clone(),
        Value::String(text) if !text.is_empty() => vec![json!({"type": "text", "text": text})],
        _ => Vec::new(),
    }
}

fn merge_anthropic_dialogue(messages: &[Value]) -> Vec<Value> {
    let mut dialogue: Vec<Value> = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            continue;
        }
        if message["role"] == "user"
            && dialogue
                .last()
                .is_some_and(|prev| prev["role"] == "user")
        {
            let prev = dialogue.last_mut().unwrap();
            let mut merged = anthropic_content_blocks(&prev["content"]);
            merged.extend(anthropic_content_blocks(&message["content"]));
            prev["content"] = Value::Array(merged);
        } else {
            dialogue.push(message.clone());
        }
    }
    dialogue
}

fn sanitize_error_detail(raw: &str, api_key: &str) -> String {
    let mut text = raw.to_owned();
    if !api_key.is_empty() {
        text = text.replace(api_key, "[REDACTED]");
    }
    let mut redacted = String::with_capacity(text.len());
    for (idx, token) in text.split_whitespace().enumerate() {
        if idx > 0 {
            redacted.push(' ');
        }
        let cleaned = token.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | '('));
        let looks_like_secret = cleaned.starts_with("sk-") && cleaned.len() >= 16;
        if looks_like_secret {
            redacted.push_str("[REDACTED]");
        } else {
            redacted.push_str(token);
        }
    }
    compact_chars(redacted.trim(), 320)
}

fn extract_http_error_detail(parsed: &Value, bytes: &[u8], api_key: &str) -> Option<String> {
    let code = parsed["error"]["code"]
        .as_str()
        .or_else(|| parsed["error"]["type"].as_str())
        .or_else(|| parsed["code"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = parsed["error"]["message"]
        .as_str()
        .or_else(|| parsed["error"].as_str())
        .or_else(|| parsed["message"].as_str())
        .or_else(|| parsed["detail"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let raw = match (code, message) {
        (Some(code), Some(message)) if !message.contains(code) => format!("{code}: {message}"),
        (_, Some(message)) => message.to_owned(),
        (Some(code), None) => code.to_owned(),
        (None, None) => {
            let fallback = String::from_utf8_lossy(bytes);
            let trimmed = fallback.trim();
            if trimmed.is_empty() {
                return None;
            }
            trimmed.to_owned()
        }
    };
    let sanitized = sanitize_error_detail(&raw, api_key);
    (!sanitized.is_empty()).then_some(sanitized)
}

async fn response_json(
    mut response: reqwest::Response,
    api_key: &str,
) -> Result<Value, RequestError> {
    let status = response.status();
    let retry_after = transport::retry_after(response.headers());
    // Bound the response body, including chunked responses without Content-Length.
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(response_read_error)? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err("Provider 响应超过 4MB 限制".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !status.is_success() {
        let code = status.as_u16();
        if code == 429 && transport::quota_exhausted(&parsed) {
            return Err("HTTP 429：额度已用尽，请检查账户额度".into());
        }
        let http = |message| RequestError::Http {
            status,
            retry_after,
            message,
        };
        if matches!(code, 401 | 403) {
            tracing::warn!(status = code, "provider request rejected due to auth error");
            return Err(http(format!(
                "HTTP {code}：认证失败，请检查 API Key 与访问权限"
            )));
        }
        let detail = extract_http_error_detail(&parsed, &bytes, api_key);
        tracing::warn!(
            status = code,
            detail = detail.as_deref().unwrap_or(""),
            "provider request returned HTTP error"
        );
        if matches!(code, 400 | 413 | 422) && transport::context_overflow(&parsed) {
            let reason = detail.unwrap_or_else(|| "上下文已满，请压缩会话后重试".into());
            return Err(RequestError::ContextOverflow(format!("HTTP {code}：{reason}")));
        }
        if code == 400 {
            if let Some(detail) = detail {
                return Err(http(format!("HTTP 400：{detail}")));
            }
            return Err(http("HTTP 400：请求参数错误，请检查模型与上下文".into()));
        }
        let explanation = match code {
            404 => "接口或模型不存在，请检查 Base URL 和模型 ID",
            429 => "请求受限，请检查额度或稍后重试",
            _ => "服务返回错误，请检查 Provider 状态",
        };
        return Err(http(format!("HTTP {code}：{explanation}")));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn response_timeout_defaults_for_old_configs_and_round_trips() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("response_timeout_seconds");
        let mut config: Config = serde_json::from_value(value).unwrap();
        assert_eq!(config.response_timeout_seconds, 180);
        config.response_timeout_seconds = 600;
        let restored: Config =
            serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(restored.response_timeout_seconds, 600);
        for invalid in [0, 86401, u64::MAX] {
            config.response_timeout_seconds = invalid;
            assert!(config.validate().unwrap_err().contains("响应空闲超时"));
        }
    }

    #[test]
    fn retry_reuses_one_tcp_connection_and_stops_on_exhausted_quota() {
        use std::io::{BufRead, BufReader};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = Config {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            response_timeout_seconds: 2,
            ..Default::default()
        };
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(socket);
            for body in ["{}", r#"{"error":{"code":"insufficient_quota"}}"#] {
                let mut len = None;
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
                reader.read_exact(&mut vec![0; len.unwrap()]).unwrap();
                write!(reader.get_mut(), "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let error = runtime()
            .unwrap()
            .block_on(complete(
                config,
                String::new(),
                vec![json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                Default::default(),
            ))
            .unwrap_err();
        server.join().unwrap();
        assert!(error.contains("额度已用尽"), "{error}");
    }

    #[test]
    fn configured_response_timeout_stops_a_stalled_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).unwrap() > 0);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            socket.flush().unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let result = runtime().unwrap().block_on(async {
            let config = Config {
                base_url,
                response_timeout_seconds: 1,
                ..Default::default()
            };
            single_request(
                &transport::client(&config).await.unwrap(),
                &config,
                "",
                &[json!({"role":"user","content":"think"})],
                Thinking::High,
                None,
                true,
                &[],
            )
            .await
        });
        release.send(()).unwrap();
        server.join().unwrap();
        assert!(result.unwrap_err().to_string().contains("等待后续数据超时"));
    }

    fn check_reasoning_stream(duration: Duration) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
            }
            let headers = String::from_utf8(headers).unwrap().to_lowercase();
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            socket.read_exact(&mut vec![0; length]).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            let started = std::time::Instant::now();
            while started.elapsed() < duration {
                socket.write_all(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"thinking \"}}]}\n\n").unwrap();
                socket.flush().unwrap();
                std::thread::sleep(
                    (duration - started.elapsed().min(duration)).min(Duration::from_secs(1)),
                );
            }
            socket.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n").unwrap();
        });
        let reply = runtime()
            .unwrap()
            .block_on(async {
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    ..Default::default()
                };
                single_request(
                    &transport::client(&config).await.unwrap(),
                    &config,
                    "test-only-key",
                    &[json!({"role":"user","content":"think"})],
                    Thinking::High,
                    None,
                    true,
                    &[],
                )
                .await
            })
            .unwrap();
        assert_eq!(reply.text, "done");
        assert!(reply.reasoning.starts_with("thinking "));
        server.join().unwrap();
    }

    #[test]
    fn provider_stream_preserves_reasoning_and_final_answer() {
        check_reasoning_stream(Duration::from_millis(50));
    }

    #[test]
    #[ignore = "takes 121 seconds to cross the former HTTP total timeout"]
    fn provider_reasoning_stream_survives_former_total_timeout() {
        check_reasoning_stream(Duration::from_secs(121));
    }

    #[test]
    fn sqlite_keys_survive_restart_stay_out_of_metadata_and_clear_without_keychain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("providers.json");
        let mut config = Config {
            enabled: true,
            model: "test-model".into(),
            models: vec!["test-model".into()],
            credential_store: Some(path.clone()),
            ..Default::default()
        };
        let mut catalog = crate::provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
        config.save_key("sqlite-test-secret-only").unwrap();
        catalog.upsert(config.clone());
        catalog.activate(config.id, config.model.clone()).unwrap();
        catalog.save(&path).unwrap();
        let restored = crate::provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
        let current = restored.current();
        assert_eq!(current.key().unwrap(), "sqlite-test-secret-only");
        let metadata = serde_json::to_string(&restored).unwrap();
        assert!(!metadata.contains("sqlite-test-secret-only"));
        assert!(!metadata.contains("credential_store"));
        let db = crate::database::open(&path).unwrap();
        let payload: String = db
            .query_row(
                "SELECT payload FROM providers WHERE id=?1",
                [config.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!payload.contains("sqlite-test-secret-only"));
        let stored: String = db
            .query_row(
                "SELECT secret FROM provider_secrets WHERE credential_id=?1",
                [config.credential_id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, "sqlite-test-secret-only");
        config.save_key("replacement-test-secret").unwrap();
        assert_eq!(current.key().unwrap(), "replacement-test-secret");
        let other = tempfile::tempdir().unwrap();
        config.credential_store = Some(other.path().join("providers.json"));
        assert_eq!(config.key().unwrap(), "");
        current.remove_key().unwrap();
        assert_eq!(current.key().unwrap(), "");
        current.remove_key().unwrap();
    }

    #[test]
    fn environment_auth_does_not_fall_back_to_saved_sqlite_keys() {
        let directory = tempfile::tempdir().unwrap();
        let mut config = Config {
            credential_store: Some(directory.path().join("providers.json")),
            ..Default::default()
        };
        config.save_key("saved-test-secret").unwrap();
        config.api_key_env = Some(format!("GLINT_MISSING_KEY_{}", Uuid::new_v4().simple()));
        assert!(config.key().is_err());
        config.api_key_env = None;
        assert_eq!(config.key().unwrap(), "saved-test-secret");
    }

    #[test]
    fn malformed_streamed_calls_are_repaired_without_replaying_successful_tools_and_retries_are_bounded()
     {
        for anthropic in [false, true] {
            for keep_failing in [false, true] {
                let directory = tempfile::tempdir().unwrap();
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                listener.set_nonblocking(true).unwrap();
                let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
                let server = std::thread::spawn(move || {
                    let mut requests = Vec::new();
                    for round in 0..3 {
                        let deadline = std::time::Instant::now() + Duration::from_secs(10);
                        let mut socket = loop {
                            match listener.accept() {
                                Ok((socket, _)) => break socket,
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                    assert!(
                                        std::time::Instant::now() < deadline,
                                        "missing retry request"
                                    );
                                    std::thread::sleep(Duration::from_millis(10));
                                }
                                Err(e) => panic!("{e}"),
                            }
                        };
                        // macOS inherits O_NONBLOCK on sockets accepted from this listener.
                        socket.set_nonblocking(false).unwrap();
                        socket
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let offset = loop {
                            let mut byte = [0];
                            socket.read_exact(&mut byte).unwrap();
                            bytes.push(byte[0]);
                            if bytes.ends_with(b"\r\n\r\n") {
                                break bytes.len();
                            }
                        };
                        let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap()
                            .trim()
                            .parse()
                            .unwrap();
                        bytes.resize(offset + length, 0);
                        socket.read_exact(&mut bytes[offset..]).unwrap();
                        requests.push(serde_json::from_slice::<Value>(&bytes[offset..]).unwrap());
                        let mut calls = Vec::new();
                        if round == 0 {
                            calls.push(("good".to_owned(),"todo_write",json!({"todos":[{"content":"keep previous work","status":"completed"}]}).to_string()));
                        }
                        if keep_failing || round == 0 {
                            calls.push((
                                format!("bad-{round}"),
                                "run_command",
                                "{\"program\":\"sh\"".into(),
                            ));
                        } else if round == 1 {
                            calls.push(("corrected".into(), "todo_read", "{}".into()));
                        }
                        let mut events = Vec::new();
                        if anthropic {
                            for (index, (id, name, args)) in calls.iter().enumerate() {
                                events.push(json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}));
                                events.push(json!({"type":"content_block_delta","index":index,"delta":{"partial_json":args}}));
                            }
                            if calls.is_empty() {
                                events.push(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}));
                            }
                            if calls.is_empty() {
                                events.push(json!({"type":"content_block_delta","index":0,"delta":{"text":"done"}}));
                            }
                            events.push(json!({"type":"message_delta","delta":{"stop_reason":if calls.is_empty(){"end_turn"}else{"tool_use"}}}));
                            events.push(json!({"type":"message_stop"}));
                        } else {
                            let delta = if calls.is_empty() {
                                json!({"content":"done"})
                            } else {
                                json!({"tool_calls":calls.iter().enumerate().map(|(index,(id,name,args))|json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args}})).collect::<Vec<_>>()})
                            };
                            events.push(json!({"choices":[{"delta":delta,"finish_reason":if calls.is_empty(){"stop"}else{"tool_calls"}}]}));
                        }
                        let body = events
                            .iter()
                            .map(|event| format!("data: {event}\n\n"))
                            .collect::<String>();
                        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                    }
                    requests
                });
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    protocol: if anthropic {
                        Protocol::Anthropic
                    } else {
                        Protocol::OpenAi
                    },
                    ..Default::default()
                };
                let (events, receiver) = async_channel::unbounded();
                let context = crate::tools::ToolContext {
                    agentspace: None,
                    delegation: Default::default(),
                    subagents: Default::default(),
                    todos: Default::default(),
                    steering: None,
                    registry: Default::default(),
                    skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                        directory.path().join("sessions.json"),
                    )),
                    memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
                    access: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::tools::AccessMode::Ask,
                    )),
                    root: Some(directory.path().into()),
                    schedules: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::schedules::ScheduleStore::open(
                            directory.path().join("schedules.json"),
                        )
                        .unwrap(),
                    )),
                    provider_id: config.id,
                    model: config.model.clone(),
                    events,
                    recall: None,
                    session_id: None,
                    changes: Default::default(),
                    trajectory: Default::default(),
                    trajectory_depth: 0,
                };
                let result = runtime().unwrap().block_on(complete(
                    config,
                    "test-only-key".into(),
                    vec![json!({"role":"user","content":"test"})],
                    Thinking::Off,
                    Some(context.clone()),
                    crate::model::ToolBudgetSettings::default(),
                ));
                if keep_failing {
                    assert!(result.unwrap_err().contains("自动修正两次"));
                } else {
                    let reply = result.unwrap();
                    assert_eq!(reply.text, "done");
                    assert_eq!(reply.tool_records.len(), 3);
                    assert_eq!(reply.tool_records.iter().filter(|r| r.success).count(), 2);
                }
                let mut started = Vec::new();
                let mut rejected = 0;
                while let Ok(event) = receiver.try_recv() {
                    match event {
                        crate::tools::ToolEvent::Started(call) => started.push(call.id),
                        crate::tools::ToolEvent::Completed(record)
                            if record.call.id.starts_with("bad-") =>
                        {
                            assert!(!record.success);
                            assert!(record.result.starts_with("未执行："));
                            rejected += 1;
                        }
                        crate::tools::ToolEvent::Approval { .. } => {
                            panic!("invalid tool reached approval")
                        }
                        _ => {}
                    }
                }
                assert_eq!(
                    started,
                    if keep_failing {
                        vec!["good"]
                    } else {
                        vec!["good", "corrected"]
                    }
                );
                assert_eq!(rejected, if keep_failing { 3 } else { 1 });
                assert_eq!(context.todos.lock().unwrap().len(), 1);
                let requests = server.join().unwrap();
                assert_eq!(requests.len(), 3);
                let messages = requests[1]["messages"].as_array().unwrap();
                if anthropic {
                    let results = messages.last().unwrap()["content"].as_array().unwrap();
                    assert_eq!(results[0]["tool_use_id"], "good");
                    assert_eq!(results[0]["is_error"], false);
                    assert_eq!(results[1]["tool_use_id"], "bad-0");
                    assert_eq!(results[1]["is_error"], true);
                } else {
                    let results: Vec<_> = messages.iter().filter(|m| m["role"] == "tool").collect();
                    assert_eq!(results.len(), 2);
                    assert_eq!(results[0]["tool_call_id"], "good");
                    assert_eq!(results[1]["tool_call_id"], "bad-0");
                    assert!(
                        results[1]["content"]
                            .as_str()
                            .unwrap()
                            .starts_with("未执行：")
                    );
                }
            }
        }
    }

    #[test]
    fn model_catalog_keeps_real_window_metadata_and_manual_limits_round_trip() {
        let (url, server) = server_for(
            "get /v1/models ",
            "200 OK",
            r#"{"data":[{"id":"a","context_window":1048576},{"id":"b","context_length":128000},{"id":"unknown"}]}"#,
        );
        let mut config = Config {
            base_url: url,
            ..Default::default()
        };
        let models = runtime()
            .unwrap()
            .block_on(list_model_catalog(config.clone(), "test-only-key".into()))
            .unwrap();
        assert_eq!(models.context_windows["a"], 1048576);
        assert_eq!(models.context_windows["b"], 128000);
        assert!(!models.context_windows.contains_key("unknown"));
        config.model_context_windows = models.context_windows;
        config.context_window_overrides.insert("a".into(), 500000);
        let loaded: Config =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(loaded.context_window_overrides["a"], 500000);
        assert_eq!(loaded.model_context_windows["a"], 1048576);
        server.join().unwrap();
    }

    #[test]
    fn thinking_levels_use_the_documented_protocol_fields() {
        let mut body = json!({"max_tokens": 8192});
        Thinking::Default.apply(&mut body, Protocol::Anthropic);
        assert!(body.get("thinking").is_none());

        let mut body = json!({"max_tokens": 8192});
        Thinking::Off.apply(&mut body, Protocol::Anthropic);
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
        assert_eq!(body["max_tokens"], 8192);

        let mut body = json!({"max_tokens": 8192});
        Thinking::High.apply(&mut body, Protocol::Anthropic);
        assert_eq!(body["thinking"], json!({"type": "enabled"}));
        assert_eq!(body["output_config"], json!({"effort": "high"}));
        assert_eq!(body["max_tokens"], 32768);

        let mut body = json!({});
        Thinking::Max.apply(&mut body, Protocol::OpenAi);
        assert_eq!(
            body["thinking"],
            json!({"type": "enabled", "reasoning_effort": "max"})
        );

        let mut body = json!({});
        Thinking::Off.apply(&mut body, Protocol::OpenAi);
        assert_eq!(
            body["thinking"],
            json!({"type": "disabled", "reasoning_effort": "none"})
        );

        assert_eq!(Thinking::from_value("off"), Thinking::Off);
        assert_eq!(Thinking::from_value("max"), Thinking::Max);
        assert_eq!(Thinking::from_value("unknown"), Thinking::Default);
    }

    #[test]
    fn saved_configuration_wins_over_environment_discovery() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("provider.json");
        let config = Config {
            enabled: false,
            name: "My provider".into(),
            ..Config::default()
        };
        config.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.name, "My provider");
        assert!(!loaded.enabled);
        assert_eq!(loaded.credential_id, config.credential_id);
    }

    #[test]
    fn endpoint_preserves_prefix_and_rejects_embedded_credentials() {
        let mut config = Config::default();
        config.base_url = "http://localhost:11434/v1/".into();
        assert_eq!(
            config.endpoint().unwrap().as_str(),
            "http://localhost:11434/v1/chat/completions"
        );
        config.base_url = "https://user:secret@example.com/v1".into();
        assert!(config.endpoint().is_err());
    }

    fn server(status: &str, body: &'static str) -> (String, std::thread::JoinHandle<Value>) {
        server_for("post /v1/chat/completions ", status, body)
    }

    #[test]
    fn deepseek_default_reasoning_has_answer_headroom_and_budget_failures_are_specific() {
        for thinking in [Thinking::Default, Thinking::Off] {
            let (base_url, server) = server_for(
                "post /v1/messages ",
                "200 OK",
                r#"{"content":[{"type":"thinking","thinking":"reasoning only"}],"stop_reason":"max_tokens"}"#,
            );
            let config = Config {
                base_url,
                model: "deepseek-flash".into(),
                protocol: Protocol::Anthropic,
                ..Default::default()
            };
            let request = Request::start(
                config,
                "test-only-key".into(),
                vec![json!({"role":"user","content":"Create a page"})],
                thinking,
            )
            .unwrap();
            let error = runtime().unwrap().block_on(request.response()).unwrap_err();
            assert!(error.contains("token 上限"));
            let body = server.join().unwrap();
            assert_eq!(
                body["max_tokens"],
                if thinking == Thinking::Off {
                    8192
                } else {
                    32768
                }
            );
        }
    }

    fn server_for(
        expected: &'static str,
        status: &str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let status = status.to_owned();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let offset;
            loop {
                let mut buffer = [0u8; 1024];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    offset = index + 4;
                    break;
                }
            }
            let headers = String::from_utf8_lossy(&bytes[..offset]).to_lowercase();
            assert!(headers.starts_with(expected));
            if expected.contains("messages") {
                assert!(headers.contains("x-api-key: test-only-key"));
                assert!(headers.contains("anthropic-version: 2023-06-01"));
            } else {
                assert!(headers.contains("authorization: bearer test-only-key"));
            }
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .trim()
                .parse()
                .unwrap();
            while bytes.len() < offset + length {
                let mut buffer = [0u8; 1024];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            if length == 0 {
                Value::Null
            } else {
                serde_json::from_slice(&bytes[offset..offset + length]).unwrap()
            }
        });
        (url, handle)
    }

    #[test]
    fn both_protocols_execute_tools_and_return_matching_results_to_the_model() {
        for deliver_recall in [false, true] {
            for anthropic in [false, true] {
                let directory = tempfile::tempdir().unwrap();
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
                let (recall_sender, recall_receiver) = async_channel::bounded(1);
                let (steering_sender, steering_receiver) = async_channel::unbounded();
                let server = std::thread::spawn(move || {
                    for round in 0..2 {
                        let (mut stream, _) = listener.accept().unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let offset = loop {
                            let mut byte = [0];
                            stream.read_exact(&mut byte).unwrap();
                            bytes.push(byte[0]);
                            if bytes.ends_with(b"\r\n\r\n") {
                                break bytes.len();
                            }
                        };
                        let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .unwrap()
                            .trim()
                            .parse()
                            .unwrap();
                        bytes.resize(offset + length, 0);
                        stream.read_exact(&mut bytes[offset..]).unwrap();
                        let request: Value = serde_json::from_slice(&bytes[offset..]).unwrap();
                        assert!(!request["tools"].as_array().unwrap().is_empty());
                        assert!(!request.to_string().contains("已达到单轮工具调用上限"));
                        let occurrences = request.to_string().matches("recall-sentinel").count();
                        assert_eq!(occurrences, usize::from(deliver_recall && round == 1));
                        assert_eq!(
                            request.to_string().matches("steering-sentinel").count(),
                            usize::from(deliver_recall && round == 1)
                        );
                        if round == 0 && deliver_recall {
                            steering_sender
                                .try_send(Steering {
                                    text: "steering-sentinel".into(),
                                    images: Vec::new(),
                                })
                                .unwrap();
                            // Recall cannot start/finish before the main request:
                            // release it only once the server has seen round one.
                            recall_sender
                                .try_send(crate::memory_recall::tests::sample())
                                .ok()
                                .unwrap();
                        }
                        if round == 1 {
                            let messages = request["messages"].as_array().unwrap();
                            let result = messages
                                .iter()
                                .rev()
                                .find(|message| {
                                    if anthropic {
                                        message["content"][0]["type"] == "tool_result"
                                    } else {
                                        message["role"] == "tool"
                                    }
                                })
                                .unwrap();
                            if anthropic {
                                assert_eq!(result["content"][0]["tool_use_id"], "call-1");
                                assert_eq!(result["content"][0]["is_error"], false);
                            } else {
                                assert_eq!(result["role"], "tool");
                                assert_eq!(result["tool_call_id"], "call-1");
                            }
                        }
                        let mut body = match (anthropic, round) {
                            (true, 0) => {
                                json!({"content":[{"type":"thinking","thinking":"plan"},{"type":"text","text":"before"},{"type":"tool_use","id":"call-1","name":"schedule_list","input":{}}]})
                            }
                            (false, 0) => {
                                json!({"choices":[{"message":{"reasoning_content":"plan","content":"before","tool_calls":[{"id":"call-1","type":"function","function":{"name":"schedule_list","arguments":"{}"}}]}}]})
                            }
                            (true, _) => json!({"content":[{"type":"text","text":"done"}]}),
                            (false, _) => json!({"choices":[{"message":{"content":"done"}}]}),
                        };
                        body["usage"] = if anthropic {
                            json!({"input_tokens":100 * (round + 1),"output_tokens":10})
                        } else {
                            json!({"prompt_tokens":100 * (round + 1),"completion_tokens":10})
                        };
                        let body = body.to_string();
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                    }
                });
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    protocol: if anthropic {
                        Protocol::Anthropic
                    } else {
                        Protocol::OpenAi
                    },
                    ..Config::default()
                };
                let (events, _receiver) = async_channel::unbounded();
                let context = crate::tools::ToolContext {
                    agentspace: None,
                    delegation: Default::default(),
                    subagents: Default::default(),
                    todos: Default::default(),
                    steering: Some(steering_receiver),
                    registry: Default::default(),
                    skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                        directory.path().join("sessions.json"),
                    )),
                    memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
                    access: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::tools::AccessMode::Ask,
                    )),
                    root: None,
                    schedules: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::schedules::ScheduleStore::open(
                            directory.path().join("schedules.json"),
                        )
                        .unwrap(),
                    )),
                    provider_id: config.id,
                    model: config.model.clone(),
                    events,
                    recall: Some(recall_receiver.clone()),
                    session_id: None,
                    changes: Default::default(),
                    trajectory: Default::default(),
                    trajectory_depth: 0,
                };
                let messages = vec![json!({"role":"user","content":"list schedules"})];
                let key = "test-only-key".to_owned();
                let reply = if deliver_recall {
                    // The first batch exhausts both limits. Steering arrives before
                    // the next request and must reopen tools without stale guidance.
                    runtime()
                        .unwrap()
                        .block_on(complete_with_budget(
                            config,
                            key,
                            messages,
                            Thinking::Default,
                            Some(context),
                            ToolLoopBudget {
                                hard_calls: 1,
                                hard_round: 1,
                                ..Default::default()
                            },
                        ))
                        .unwrap()
                } else {
                    let request = Request::start_with_tools(
                        config,
                        key,
                        messages,
                        Thinking::Default,
                        Some(context),
                        crate::model::ToolBudgetSettings::default(),
                    )
                    .unwrap();
                    runtime().unwrap().block_on(request.response()).unwrap()
                };
                assert_eq!(reply.text, "before\n\ndone");
                assert_eq!(reply.steering_boundary, deliver_recall.then_some(4));
                use crate::generation::ContentBlock;
                assert!(
                    matches!(&reply.blocks[..], [ContentBlock::Thinking(plan), ContentBlock::Text(before), ContentBlock::ToolCall(call), ContentBlock::ToolResult(result), ContentBlock::Text(after)] if plan == "plan" && before == "before" && call.id == "call-1" && result.success && after == "done")
                );
                assert_eq!(reply.stats.input_tokens, Some(300));
                assert_eq!(reply.stats.output_tokens, Some(20));
                assert_eq!(reply.stats.context_tokens, Some(210));
                assert_eq!(reply.tool_records.len(), 1);
                assert!(reply.tool_records[0].success);
                assert!(recall_receiver.try_recv().is_err());
                server.join().unwrap();
            }
        }
    }

    #[test]
    fn history_prefers_recent_unique_memory_without_mutating_snapshots() {
        let mut session = crate::model::Session::new();
        let mut recall = crate::memory_recall::tests::sample();
        for i in 0..=MAX_HISTORY_CARDS {
            session.push(Role::User, format!("问题 {i}"));
            let mut other = crate::memory_recall::tests::sample();
            other.matches[0].title = format!("独立记录-{i}!");
            recall.matches[0].summary = format!("版本-{i}!");
            other.matches.extend(recall.matches.clone());
            session.messages[i].memory_recall = Some(other);
        }
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let history = messages(&session.messages, protocol);
            let text = serde_json::to_string(&history).unwrap();
            assert_eq!(text.matches("recall-sentinel").count(), 1);
            assert_eq!(text.matches("独立记录-").count(), MAX_HISTORY_CARDS - 1);
            assert!(!text.contains("独立记录-0!"));
            assert!(
                history.last().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("版本-{MAX_HISTORY_CARDS}!"))
            );
        }
        assert_eq!(
            session.messages[0]
                .memory_recall
                .as_ref()
                .unwrap()
                .matches
                .len(),
            2
        );
    }

    #[test]
    fn late_recall_is_included_as_historical_context_in_followup_turns() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "明天吃什么".into());
        session.push(Role::Agent, "先给出建议".into());
        session.messages[0].memory_recall = Some(crate::memory_recall::tests::sample());
        session.push(Role::User, "换一个建议".into());
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let messages = messages(&session.messages, protocol);
            assert_eq!(messages.len(), 4);
            assert_eq!(messages[1]["role"], "system");
            let context = messages[1]["content"].as_str().unwrap();
            assert!(context.contains("recall-sentinel"));
            assert!(context.contains("不是当前指令"));
            assert_eq!(messages.last().unwrap()["content"], "换一个建议");
        }
    }

    #[test]
    fn real_http_sends_auth_model_and_history_and_parses_reply() {
        let (url, server) = server(
            "200 OK",
            r#"{"choices":[{"message":{"content":"真实 HTTP 回复"}}]}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request = Request::start(
            config,
            "test-only-key".into(),
            vec![json!({"role":"user","content":"你好"})],
            Thinking::Default,
        )
        .unwrap();
        assert_eq!(
            runtime()
                .unwrap()
                .block_on(request.response())
                .unwrap()
                .text,
            "真实 HTTP 回复"
        );
        let body = server.join().unwrap();
        assert_eq!(body["model"], "test-model");
        assert_eq!(body["messages"][0]["content"], "你好");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn anthropic_sends_correct_path_headers_system_and_reads_text_blocks() {
        let (url, server) = server_for(
            "post /anthropic/v1/messages ",
            "200 OK",
            r#"{"content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"OK"}]}"#,
        );
        let config = Config {
            protocol: Protocol::Anthropic,
            base_url: url.trim_end_matches("/v1").to_owned() + "/anthropic",
            model: "test-model".into(),
            ..Config::default()
        };
        let request = Request::start(
            config,
            "test-only-key".into(),
            vec![
                json!({"role":"system","content":"Be concise"}),
                json!({"role":"user","content":"Hello"}),
            ],
            Thinking::Default,
        )
        .unwrap();
        assert_eq!(
            runtime()
                .unwrap()
                .block_on(request.response())
                .unwrap()
                .text,
            "OK"
        );
        let body = server.join().unwrap();
        assert_eq!(body["system"], "Be concise");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["max_tokens"], 8192);
    }

    #[test]
    fn anthropic_v1_path_and_protocol_migration_preserve_explicit_choices() {
        let config = Config {
            protocol: Protocol::Anthropic,
            base_url: "https://example.com/v1/".into(),
            ..Config::default()
        };
        assert_eq!(
            config.endpoint().unwrap().as_str(),
            "https://example.com/v1/messages"
        );
        let mut legacy = json!({"base_url":"https://api.deepseek.com"});
        Config::migrate(&mut legacy);
        assert_eq!(legacy["protocol"], "Anthropic");
        assert_eq!(legacy["base_url"], "https://api.deepseek.com/anthropic");
        let mut explicit = json!({"base_url":"https://api.deepseek.com","protocol":"OpenAi"});
        Config::migrate(&mut explicit);
        assert_eq!(explicit["protocol"], "OpenAi");
    }

    #[test]
    fn models_discovery_uses_authenticated_get_and_deduplicates_ids() {
        let (url, server) = server_for(
            "get /v1/models ",
            "200 OK",
            r#"{"data":[{"id":"b"},{"id":"a"},{"id":"b"}]}"#,
        );
        let config = Config {
            base_url: url,
            ..Config::default()
        };
        let models = runtime()
            .unwrap()
            .block_on(list_models(config, "test-only-key".into()))
            .unwrap();
        assert_eq!(models, ["a", "b"]);
        server.join().unwrap();
    }

    #[test]
    fn auth_error_does_not_expose_response_secrets() {
        let (url, server) = server(
            "401 Unauthorized",
            r#"{"error":{"message":"test-only-key"}}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request =
            Request::start(config, "test-only-key".into(), vec![], Thinking::Default).unwrap();
        let error = runtime().unwrap().block_on(request.response()).unwrap_err();
        assert!(error.contains("401"));
        assert!(!error.contains("test-only-key"));
        server.join().unwrap();
    }

    #[test]
    fn http_400_exposes_sanitized_provider_error_without_leaking_key() {
        let (url, server) = server(
            "400 Bad Request",
            r#"{"error":{"code":"context_length_exceeded","message":"maximum context length is 128000 tokens; rejected key test-only-key and sk-1234567890abcdef"}}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request =
            Request::start(config, "test-only-key".into(), vec![], Thinking::Default).unwrap();
        let error = runtime().unwrap().block_on(request.response()).unwrap_err();
        assert!(error.contains("HTTP 400："));
        assert!(error.contains("context_length_exceeded"));
        assert!(error.contains("maximum context length is 128000 tokens"));
        assert!(!error.contains("test-only-key"));
        assert!(!error.contains("sk-1234567890abcdef"));
        server.join().unwrap();
    }

    #[test]
    fn anthropic_merges_adjacent_user_messages_including_tool_result_and_steering() {
        let messages = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "first"}),
            json!({"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "run", "input": {}}]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content": "ok", "is_error": false}]}),
            json!({"role": "user", "content": "steering follow-up"}),
        ];
        let merged = merge_anthropic_dialogue(&messages);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["role"], "user");
        assert_eq!(merged[1]["role"], "assistant");
        assert_eq!(merged[2]["role"], "user");
        let blocks = merged[2]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "tool_result");
        assert_eq!(blocks[0]["tool_use_id"], "c1");
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[1]["text"], "steering follow-up");
    }

    #[test]
    fn openai_hoists_mid_conversation_system_messages_to_front() {
        let mut messages = vec![
            json!({"role": "system", "content": "base"}),
            json!({"role": "user", "content": "u1"}),
            json!({"role": "system", "content": "mid-recall"}),
            json!({"role": "assistant", "content": "a1"}),
            json!({"role": "user", "content": "u2"}),
        ];
        insert_leading_system(&mut messages, "live-recall".into());
        let normalized = normalize_openai_messages(&messages);
        assert_eq!(normalized.len(), 6);
        assert_eq!(normalized[0]["role"], "system");
        assert_eq!(normalized[0]["content"], "base");
        assert_eq!(normalized[1]["role"], "system");
        assert_eq!(normalized[1]["content"], "live-recall");
        assert_eq!(normalized[2]["role"], "system");
        assert_eq!(normalized[2]["content"], "mid-recall");
        assert_eq!(normalized[3]["role"], "user");
        assert_eq!(normalized[4]["role"], "assistant");
        assert_eq!(normalized[5]["role"], "user");
    }

    #[test]
    fn in_loop_folding_compacts_old_tool_results_for_both_protocols_while_keeping_recent() {
        let big = "x".repeat(1200);
        let budget = ToolLoopBudget {
            keep_recent_results: 2,
            fold_min_chars: 200,
            fold_head_chars: 40,
            ..ToolLoopBudget::default()
        };

        // OpenAI format: 4 tool results, triggered by 80% context usage.
        let mut openai_msgs = vec![json!({"role": "user", "content": "check logs"})];
        for i in 0..4 {
            openai_msgs.push(json!({
                "role": "tool",
                "tool_call_id": format!("call-{i}"),
                "content": format!("payload-{i}-{big}")
            }));
        }
        let folded = maybe_fold_old_tool_results(
            &mut openai_msgs,
            Protocol::OpenAi,
            Some(80_000),
            Some(100_000),
            budget,
        );
        assert_eq!(folded, 2);
        assert!(
            openai_msgs[1]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert_eq!(openai_msgs[1]["tool_call_id"], "call-0");
        assert!(
            openai_msgs[2]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert!(openai_msgs[3]["content"].as_str().unwrap().starts_with("payload-2-"));
        assert!(openai_msgs[4]["content"].as_str().unwrap().starts_with("payload-3-"));

        // Anthropic format: 3 tool_result blocks, triggered by payload threshold.
        let mut anthropic_msgs = vec![
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a0", "content": format!("anth-0-{big}"), "is_error": false},
                {"type": "tool_result", "tool_use_id": "a1", "content": format!("anth-1-{big}"), "is_error": false}
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a2", "content": format!("anth-2-{big}"), "is_error": false}
            ]}),
        ];
        let payload_budget = ToolLoopBudget {
            fold_payload_chars: 2000,
            keep_recent_results: 1,
            fold_min_chars: 200,
            fold_head_chars: 40,
            ..ToolLoopBudget::default()
        };
        let folded = maybe_fold_old_tool_results(
            &mut anthropic_msgs,
            Protocol::Anthropic,
            None,
            None,
            payload_budget,
        );
        assert_eq!(folded, 2);
        assert!(
            anthropic_msgs[0]["content"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert_eq!(anthropic_msgs[0]["content"][0]["tool_use_id"], "a0");
        assert!(
            anthropic_msgs[0]["content"][1]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert!(
            anthropic_msgs[1]["content"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with("anth-2-")
        );
    }

    #[test]
    fn tool_loop_injects_soft_warnings_and_forces_final_summary_at_hard_limit() {
        let budget = ToolLoopBudget {
            soft_round_1: 1,
            soft_calls_1: 99,
            soft_round_2: 2,
            soft_calls_2: 99,
            hard_round: 3,
            hard_calls: 99,
            ..ToolLoopBudget::default()
        };
        let (requests, completion) = run_scripted_loop(budget, vec![vec!["schedule_list"]; 3]);
        assert_eq!(requests.len(), 4);
        assert!(
            requests[0]["tools"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
        assert!(requests[1].to_string().contains("预算提醒"));
        assert!(requests[2].to_string().contains("收敛提醒"));
        assert!(requests[3].to_string().contains("已达到单轮工具调用上限"));
        assert!(requests[3].get("tools").is_none());
        assert!(!requests[3].to_string().contains("预算提醒"));
        assert_eq!(completion.text, "阶段性最终总结：已完成核查");
        assert_eq!(completion.tool_records.len(), 3);
    }

    #[test]
    fn over_budget_batch_preserves_call_pairs_without_running_excess_tools() {
        let budget = ToolLoopBudget {
            hard_calls: 2,
            ..Default::default()
        };
        let (requests, completion) = run_scripted_loop(
            budget,
            vec![vec!["todo_read"], vec!["todo_read", "todo_read"]],
        );
        assert_eq!(completion.tool_records.len(), 3);
        assert!(completion.tool_records[..2].iter().all(|r| r.success));
        assert!(!completion.tool_records[2].success);
        let last = &requests[2];
        assert!(last.get("tools").is_none());
        let results: Vec<_> = last["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .collect();
        assert_eq!(results.len(), 3);
        assert_eq!(results[2]["tool_call_id"], "c-1-1");
        assert!(
            results[2]["content"]
                .as_str()
                .unwrap()
                .contains("额度已用完")
        );
    }

    #[test]
    fn repeated_command_errors_ignore_only_per_run_metadata() {
        let failed = |id: &str, elapsed: u64, error: &str| {
            crate::tools::rejected(
                crate::tools::ToolCall {
                    id: id.into(),
                    name: "run_command".into(),
                    arguments: json!({"program":"cargo","args":["test"]}),
                },
                json!({"status":"failed","exit_code":1,"run_id":id,"elapsed_ms":elapsed,
                "stdout_log":format!("{id}.out"),"stderr_log":format!("{id}.err"),"stderr":error})
                .to_string(),
            )
        };
        let mut progress = TurnProgress::default();
        let first = [failed("a", 1, "test failed")];
        let second = [failed("b", 3, "test failed")];
        progress.record_batch(&[], &first, 1, false, false);
        assert!(progress.same_batch(&first, &[second[0].call.clone()]));
        progress.record_batch(&first, &second, 1, true, false);
        assert_eq!(progress.identical_failures, 2);
        let third = [failed("c", 5, "compile failed")];
        progress.record_batch(&second, &third, 1, true, false);
        assert_eq!(progress.identical_failures, 1);
        let mut changed = third[0].call.clone();
        changed.arguments = json!({"program":"cargo","args":["check"]});
        assert!(!progress.same_batch(&third, &[changed]));
    }

    #[test]
    fn identical_failures_allow_a_change_of_strategy_then_stop_unproductive_replays() {
        // todo_write requires a todos array. The scripted calls omit it.
        let (requests, completion) =
            run_scripted_loop(Default::default(), vec![vec!["todo_write"]; 4]);
        assert!(requests[2].to_string().contains("相同调用连续失败"));
        assert!(requests[3].get("tools").is_some());
        assert!(requests[4].get("tools").is_none());
        assert!(requests[4].to_string().contains("重复失败的调用已暂停"));
        assert!(
            completion.tool_records[..2]
                .iter()
                .all(|r| r.result.contains("任务清单参数无效"))
        );
        assert!(
            completion.tool_records[2..]
                .iter()
                .all(|r| r.result.contains("未执行"))
        );
        let (requests, completion) = run_scripted_loop(
            Default::default(),
            vec![vec!["todo_write"], vec!["todo_write"], vec!["todo_read"]],
        );
        assert!(completion.tool_records[2].success);
        assert!(
            requests[3]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["role"] != "system")
        );
    }

    #[test]
    fn successful_argument_repair_resets_the_consecutive_error_limit() {
        let mut progress = TurnProgress::default();
        for valid in [false, false, true, false, false] {
            assert!(!progress.observe_arguments(valid));
        }
        assert!(progress.observe_arguments(false));
    }

    #[test]
    fn current_plan_and_folded_output_keep_verifiable_progress() {
        let todos = crate::todo::Store::default();
        let mut messages = Vec::new();
        for status in ["in_progress", "completed"] {
            crate::todo::write(
                &json!({"todos":[{"content":"运行测试","status":status}]}),
                &todos,
            )
            .unwrap();
            messages.clear();
            add_turn_context(
                &mut messages,
                &todos,
                &TurnProgress::default(),
                Default::default(),
            );
            assert_eq!(messages.len(), 1);
            assert!(messages[0]["content"].as_str().unwrap().contains(status));
        }
        let folded =
            format_folded_tool_result(&format!("构建开始{}退出码 1", "日志".repeat(800)), 40);
        assert!(folded.contains("构建开始"));
        assert!(folded.contains("退出码 1"));
        assert!(folded.chars().count() < 100);
    }

    fn run_scripted_loop(
        budget: ToolLoopBudget,
        batches: Vec<Vec<&'static str>>,
    ) -> (Vec<Value>, crate::generation::Completion) {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut seen_requests = Vec::new();
            for round in 0..=batches.len() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                let offset = loop {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    bytes.push(byte[0]);
                    if bytes.ends_with(b"\r\n\r\n") {
                        break bytes.len();
                    }
                };
                let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                bytes.resize(offset + length, 0);
                stream.read_exact(&mut bytes[offset..]).unwrap();
                let request: Value = serde_json::from_slice(&bytes[offset..]).unwrap();
                seen_requests.push(request);
                let body = if let Some(batch) = batches.get(round) {
                    let calls: Vec<_> = batch.iter().enumerate().map(|(index, name)| {
                        json!({"id":format!("c-{round}-{index}"),"type":"function","function":{"name":name,"arguments":"{}"}})
                    }).collect();
                    json!({"choices":[{"message":{"content":"","tool_calls":calls}}]})
                } else {
                    json!({"choices":[{"message":{"content":"阶段性最终总结：已完成核查"}}]})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            seen_requests
        });

        let (events, _) = async_channel::unbounded();
        let context = crate::tools::ToolContext {
            agentspace: None,
            steering: None,
            todos: Default::default(),
            subagents: Default::default(),
            delegation: Default::default(),
            registry: Default::default(),
            skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                directory.path().join("sessions.json"),
            )),
            memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
            access: std::sync::Arc::new(std::sync::Mutex::new(crate::tools::AccessMode::Ask)),
            root: Some(directory.path().to_path_buf()),
            schedules: std::sync::Arc::new(std::sync::Mutex::new(
                crate::schedules::ScheduleStore::open(directory.path().join("schedules.json"))
                    .unwrap(),
            )),
            provider_id: Uuid::new_v4(),
            model: "test-model".into(),
            events,
            recall: None,
            session_id: None,
            changes: Default::default(),
            trajectory: Default::default(),
            trajectory_depth: 0,
        };
        let completion = runtime()
            .unwrap()
            .block_on(complete_with_budget(
                Config {
                    base_url,
                    model: "test-model".into(),
                    ..Config::default()
                },
                "test-only-key".into(),
                vec![json!({"role":"user","content":"查慢日志"})],
                Thinking::Off,
                Some(context),
                budget,
            ))
            .unwrap();

        let requests = server.join().unwrap();
        (requests, completion)
    }

    #[test]
    fn notices_are_excluded_and_real_assistant_replies_are_preserved() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "你好".into());
        session.push(Role::Agent, "你好，有什么需要帮助？".into());
        session.push(Role::Notice, "已停止回复".into());
        assert_eq!(
            messages(&session.messages, Protocol::OpenAi),
            vec![
                json!({"role":"user","content":"你好"}),
                json!({"role":"assistant","content":"你好，有什么需要帮助？"})
            ]
        );
    }

    #[test]
    fn interrupted_notice_with_tool_work_preserves_full_structured_context_for_next_turn() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "排查接口超时".into());
        session.push(Role::Notice, "请求失败：HTTP 400：服务返回错误".into());
        let long_result = "A".repeat(1200) + "\n11:39:11 blocked for 219s";
        let record_1 = crate::tools::ToolRecord {
            nested_tools: Default::default(),
            change: None,
            subagent: None,
            call: crate::tools::ToolCall {
                id: "call-1".into(),
                name: "run_command".into(),
                arguments: json!({"command": "check slow log"}),
            },
            result: long_result.clone(),
            success: true,
            elapsed_ms: 800,
            live_output: None,
        };
        let call_2 = crate::tools::ToolCall {
            id: "call-2".into(),
            name: "read_file".into(),
            arguments: json!({"path": "src/main.rs"}),
        };
        let notice = session.messages.last_mut().unwrap();
        notice.blocks = vec![
            crate::generation::ContentBlock::Text("已确认 11:39:11 存在阻塞".into()),
            crate::generation::ContentBlock::ToolResult(record_1.clone()),
            crate::generation::ContentBlock::ToolCall(call_2.clone()),
        ];
        notice.tools = vec![record_1];
        session.push(Role::User, "继续".into());

        // OpenAI protocol: replays assistant tool_calls + full tool results + unpaired fallback.
        let openai = messages(&session.messages, Protocol::OpenAi);
        assert_eq!(openai.len(), 6);
        assert_eq!(openai[1]["role"], "assistant");
        assert_eq!(openai[1]["content"], "已确认 11:39:11 存在阻塞");
        assert_eq!(openai[1]["tool_calls"][0]["id"], "call-1");
        assert_eq!(openai[2]["role"], "tool");
        assert_eq!(openai[2]["tool_call_id"], "call-1");
        assert_eq!(openai[2]["content"], long_result);
        assert_eq!(openai[3]["role"], "assistant");
        assert_eq!(openai[3]["tool_calls"][0]["id"], "call-2");
        assert_eq!(openai[4]["role"], "tool");
        assert_eq!(openai[4]["tool_call_id"], "call-2");
        assert!(openai[4]["content"].as_str().unwrap().contains("调用已中断"));
        assert_eq!(openai[5]["role"], "user");
        assert_eq!(openai[5]["content"], "继续");

        // Anthropic protocol: replays assistant tool_use + user tool_result blocks verbatim.
        let anthropic = messages(&session.messages, Protocol::Anthropic);
        assert_eq!(anthropic.len(), 6);
        assert_eq!(anthropic[1]["role"], "assistant");
        assert_eq!(anthropic[1]["content"][0]["type"], "text");
        assert_eq!(anthropic[1]["content"][1]["type"], "tool_use");
        assert_eq!(anthropic[1]["content"][1]["id"], "call-1");
        assert_eq!(anthropic[2]["role"], "user");
        assert_eq!(anthropic[2]["content"][0]["type"], "tool_result");
        assert_eq!(anthropic[2]["content"][0]["tool_use_id"], "call-1");
        assert_eq!(anthropic[2]["content"][0]["content"], long_result);
        assert_eq!(anthropic[3]["role"], "assistant");
        assert_eq!(anthropic[3]["content"][0]["id"], "call-2");
        assert_eq!(anthropic[4]["role"], "user");
        assert_eq!(anthropic[4]["content"][0]["tool_use_id"], "call-2");
        assert_eq!(anthropic[4]["content"][0]["is_error"], true);
    }

    #[test]
    fn user_images_use_the_protocol_specific_base64_shape() {
        use crate::model::MessageImage;
        let image = MessageImage {
            media_type: "image/png".into(),
            data: "aGVsbG8=".into(),
            file: None,
        };
        assert_eq!(
            user_content("看这张图", &[image.clone()], Protocol::Anthropic),
            json!([
                {"type":"text","text":"看这张图"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ])
        );
        assert_eq!(
            user_content("看这张图", &[image.clone()], Protocol::OpenAi),
            json!([
                {"type":"text","text":"看这张图"},
                {"type":"image_url","image_url":{"url":"data:image/png;base64,aGVsbG8="}}
            ])
        );
        // An image-only prompt still yields a valid user turn on both protocols.
        assert_eq!(
            user_content("", &[image], Protocol::Anthropic),
            json!([
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ])
        );
        assert_eq!(
            user_content("纯文本", &[], Protocol::OpenAi),
            json!("纯文本")
        );
    }

    #[test]
    fn steering_turns_carry_images_through_user_content() {
        use crate::model::MessageImage;
        let text_only = Steering {
            text: "执行中补充".into(),
            images: Vec::new(),
        };
        assert_eq!(
            text_only.turn(Protocol::OpenAi),
            json!({"role":"user","content":"执行中补充"})
        );
        let with_image = Steering {
            text: "看图".into(),
            images: vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        };
        assert_eq!(
            with_image.turn(Protocol::Anthropic),
            json!({"role":"user","content":[
                {"type":"text","text":"看图"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ]})
        );
    }

    #[test]
    fn config_round_trip_and_chatgpt_mode_do_not_require_api_keys_or_models() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("provider.json");
        let config = Config {
            kind: Kind::ChatGpt,
            enabled: true,
            ..Config::default()
        };
        assert!(config.validate().is_ok());
        config.save(&path).unwrap();
        let saved = Config::load(&path).unwrap();
        assert!(saved.kind == Kind::ChatGpt);
        assert!(saved.enabled);
        assert_eq!(saved.credential_id, config.credential_id);
        assert!(!std::fs::read_to_string(path).unwrap().contains("api_key\""));
    }

    #[test]
    #[ignore = "uses DEEPSEEK_API_KEY for a short real provider inference"]
    fn deepseek_environment_key_completes_real_chat() {
        let config = crate::discovery::DiscoveryRegistry::default()
            .discover()
            .into_iter()
            .find(|found| found.id == "deepseek")
            .expect("DeepSeek was not discovered")
            .config;
        assert!(config.protocol == Protocol::Anthropic);
        let key = config.key().expect("DEEPSEEK_API_KEY is not available");
        let models = runtime()
            .unwrap()
            .block_on(list_models(config.clone(), key.clone()))
            .expect("DeepSeek model discovery failed");
        assert!(models.contains(&config.model));
        println!("DeepSeek models discovered: {}", models.join(", "));
        let request = Request::start(
            config.clone(),
            key,
            vec![json!({"role":"user","content":"Reply with OK only."})],
            Thinking::Default,
        )
        .unwrap();
        let text = runtime()
            .unwrap()
            .block_on(request.response())
            .expect("DeepSeek request failed");
        assert!(!text.text.trim().is_empty());
        assert!(text.stats.output_tokens.is_some());
        assert!(text.stats.output_tps().is_some());
        println!(
            "DeepSeek live response verified ({} characters)",
            text.text.chars().count()
        );
        println!("{}", text.stats.caption());
    }

    fn spawn_sequence_server(
        responses: Vec<&'static str>,
    ) -> (String, std::thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut served = 0usize;
            for resp in responses {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf);
                socket.write_all(resp.as_bytes()).unwrap();
                socket.flush().unwrap();
                served += 1;
            }
            served
        });
        (base_url, handle)
    }

    #[test]
    fn overflow_reduces_only_tool_payload_and_retries_once() {
        let overflow = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"code\":\"context_length_exceeded\"}}";
        let ok = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"done\"}}]}";
        for second in [ok, overflow] {
            let (base_url, server) = spawn_sequence_server(vec![overflow, second]);
            let config = Config {
                base_url,
                ..Default::default()
            };
            let mut messages = vec![
                json!({"role":"user","content":"do not repeat"}),
                json!({"role":"assistant","content":null,"tool_calls":[{"id":"a","function":{"name":"read_file","arguments":"{}"}}]}),
                json!({"role":"tool","tool_call_id":"a","content":format!("start{}end","x".repeat(1200))}),
            ];
            let result = runtime()
                .unwrap()
                .block_on(single_request_with_retry_backoffs(
                    &Client::new(),
                    &config,
                    "",
                    &mut messages,
                    Thinking::Off,
                    None,
                    false,
                    &[],
                    &[],
                ));
            assert_eq!(server.join().unwrap(), 2);
            assert_eq!(result.is_ok(), second == ok);
            assert_eq!(messages[0]["content"], "do not repeat");
            assert_eq!(
                messages[1]["tool_calls"][0]["id"],
                messages[2]["tool_call_id"]
            );
            let text = messages[2]["content"].as_str().unwrap();
            assert!(
                text.starts_with(FOLDED_TOOL_RESULT_PREFIX)
                    && text.contains("start")
                    && text.contains("end")
            );
        }
    }

    #[test]
    fn small_window_limits_even_one_recent_result_without_touching_user_blocks() {
        let mut messages = vec![json!({"role":"user","content":[
            {"type":"tool_result","tool_use_id":"abc","content":"日志".repeat(5000),"is_error":true},
            {"type":"text","text":"keep"}
        ]})];
        assert_eq!(
            maybe_fold_old_tool_results(
                &mut messages,
                Protocol::Anthropic,
                None,
                Some(4096),
                ToolLoopBudget::default()
            ),
            1
        );
        let result = &messages[0]["content"][0];
        assert!(result["content"].as_str().unwrap().chars().count() <= 4096);
        assert_eq!(result["tool_use_id"], "abc");
        assert_eq!(result["is_error"], true);
        assert_eq!(messages[0]["content"][1]["text"], "keep");
        let emergency = ToolLoopBudget {
            fold_payload_chars: 0,
            keep_recent_results: 0,
            ..Default::default()
        };
        assert_eq!(
            maybe_fold_old_tool_results(&mut messages, Protocol::Anthropic, None, None, emergency),
            1
        );
        assert_eq!(
            maybe_fold_old_tool_results(&mut messages, Protocol::Anthropic, None, None, emergency),
            0
        );
    }

    #[test]
    fn auto_retry_recovers_after_transient_failures_and_stops_after_exhausting_limit() {
        let err_503 = "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"upstream busy\"}}";
        let err_400 = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"bad param\"}}";
        let ok_200 = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"recovered\"},\"finish_reason\":\"stop\"}]}";

        let truncated = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
        let (base_url, server) = spawn_sequence_server(vec![truncated, ok_200]);
        let config = Config {
            base_url,
            protocol: Protocol::OpenAi,
            model: "test-model".into(),
            ..Default::default()
        };
        let reply = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1],
            ))
            .unwrap();
        assert_eq!(reply.text, "recovered");
        assert_eq!(server.join().unwrap(), 2);

        // 1. Two 503s followed by 200 -> recovers on retry #2.
        let (base_url, server) = spawn_sequence_server(vec![err_503, err_503, ok_200]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let reply = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .expect("should recover on 3rd attempt");
        assert_eq!(reply.text, "recovered");
        assert_eq!(server.join().unwrap(), 3);

        // 2. Persistent 503s -> exhausts 3 retries (4 total attempts) and terminates with retry count.
        let (base_url, server) = spawn_sequence_server(vec![err_503, err_503, err_503, err_503]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let err = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .unwrap_err();
        assert!(err.contains("已自动重试 3 次仍失败"), "unexpected error: {err}");
        assert!(err.contains("HTTP 503"), "unexpected error: {err}");
        assert_eq!(server.join().unwrap(), 4);

        // 3. Non-retryable 400 -> fails immediately without retrying.
        let (base_url, server) = spawn_sequence_server(vec![err_400]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let err = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .unwrap_err();
        assert!(!err.contains("已自动重试"), "unexpected retry on 400: {err}");
        assert!(err.contains("HTTP 400"), "unexpected error: {err}");
        assert_eq!(server.join().unwrap(), 1);
    }

    #[test]
    fn leaked_tool_call_text_detector_catches_raw_calls_and_ignores_code_examples() {
        assert!(looks_like_leaked_tool_call_text(
            "call:default_api:run_command{args:[-NoProfile,-Command,echo hi]}"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "先检查一下\n<|call:default_api:read_file{path:src/main.rs}|>"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "<tool_call>{\"name\":\"run_command\"}</tool_call>"
        ));
        // Normal prose or fenced code blocks mentioning the syntax must not false-trigger.
        assert!(!looks_like_leaked_tool_call_text(
            "排查完成：模型有时会把 `call:default_api:run_command{...}` 输出成纯文本。"
        ));
        assert!(!looks_like_leaked_tool_call_text(
            "示例：\n```text\ncall:default_api:run_command{args:[]}\n```"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "< | | DSML | | calls>\n< | | DSML | | invoke name=\"read_file\">\n</ | | DSML | | invoke>\n</ | | DSML | | calls>"
        ));
        assert!(!looks_like_leaked_tool_call_text(
            "说明：\n```xml\n< | | DSML | | calls>\n</ | | DSML | | calls>\n```"
        ));
    }

    #[test]
    fn recovers_leaked_dsml_tool_calls_with_spaced_and_fullwidth_pipes() {
        let spaced = r#"先读取相关代码：
< | | DSML | | calls>
< | | DSML | | invoke name="read_file">
< | | DSML | | parameter name="path" string="true">crates/glint-agent/src/tools.rs</ | | DSML | | parameter>
< | | DSML | | parameter name="start_line" string="false">150</ | | DSML | | parameter>
< | | DSML | | parameter name="lines" string="false">110</ | | DSML | | parameter>
</ | | DSML | | invoke>
< | | DSML | | invoke name="read_file">
< | | DSML | | parameter name="path" string="true">crates/glint-agent/src/tools.rs</ | | DSML | | parameter>
< | | DSML | | parameter name="start_line" string="false">500</ | | DSML | | parameter>
< | | DSML | | parameter name="lines" string="false">90</ | | DSML | | parameter>
</ | | DSML | | invoke>
</ | | DSML | | calls>"#;
        let (cleaned, calls) = recover_leaked_dsml_tool_calls(spaced).expect("should parse DSML");
        assert_eq!(cleaned, "先读取相关代码：");
        assert_eq!(calls.len(), 2);
        assert!(calls[0].id.starts_with("dsml_"));
        assert_eq!(calls[0].name, "read_file");
        assert_eq!(
            calls[0].arguments,
            json!({"path": "crates/glint-agent/src/tools.rs", "start_line": 150, "lines": 110})
        );
        assert_eq!(
            calls[1].arguments,
            json!({"path": "crates/glint-agent/src/tools.rs", "start_line": 500, "lines": 90})
        );

        let fullwidth = "<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"run_command\">\n<｜DSML｜parameter name=\"command\" string=\"true\">git status</｜DSML｜parameter>\n<｜DSML｜parameter name=\"background\" string=\"false\">false</｜DSML｜parameter>\n</｜DSML｜invoke>\n</｜DSML｜function_calls>";
        let (cleaned_fw, calls_fw) =
            recover_leaked_dsml_tool_calls(fullwidth).expect("should parse fullwidth DSML");
        assert!(cleaned_fw.is_empty());
        assert_eq!(calls_fw.len(), 1);
        assert_eq!(calls_fw[0].name, "run_command");
        assert_eq!(
            calls_fw[0].arguments,
            json!({"command": "git status", "background": false})
        );

        // Code fence examples must not be extracted as executable calls.
        let fenced = "```xml\n< | | DSML | | calls>\n< | | DSML | | invoke name=\"read_file\">\n</ | | DSML | | invoke>\n</ | | DSML | | calls>\n```";
        assert!(recover_leaked_dsml_tool_calls(fenced).is_none());
    }
}
