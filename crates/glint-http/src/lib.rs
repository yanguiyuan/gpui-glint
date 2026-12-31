//! Headless HTTP execution engine shared by GUI, CLI, and MCP entry points.
//! Pure domain/runtime crate with zero GPUI or UI toolkit dependencies.

pub mod sse;

use reqwest::{
    Client, Method, Url,
    header::{HeaderName, HeaderValue, LOCATION},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const REDACTED: &str = "[REDACTED]";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestBody {
    #[default]
    None,
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Assertion {
    StatusEquals(u16),
    HeaderPresent(String),
    BodyContains(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionResult {
    pub assertion: Assertion,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestSpec {
    pub method: String,
    pub url: String,
    /// Ordered list preserving duplicate headers.
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: RequestBody,
    /// Optional credential reference ID resolved through `CredentialProvider`.
    #[serde(default)]
    pub credential_ref: Option<String>,
    #[serde(default)]
    pub skip_tls_verification: bool,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_redirects")]
    pub max_redirects: u8,
    #[serde(default)]
    pub assertions: Vec<Assertion>,
}

fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT.as_millis() as u64
}

fn default_max_redirects() -> u8 {
    5
}

impl Default for RequestSpec {
    fn default() -> Self {
        Self {
            method: "GET".into(),
            url: String::new(),
            headers: Vec::new(),
            body: RequestBody::None,
            credential_ref: None,
            skip_tls_verification: false,
            timeout_ms: default_timeout_ms(),
            max_redirects: default_max_redirects(),
            assertions: Vec::new(),
        }
    }
}

/// Narrow variable lookup interface injected by the workspace or CLI caller.
pub trait VariableResolver: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
}

#[derive(Clone, Debug, Default)]
pub struct MapVariableResolver(pub BTreeMap<String, String>);

impl VariableResolver for MapVariableResolver {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }
}

/// Narrow credential injection interface; secret values are never stored in specs or traces.
pub trait CredentialProvider: Send + Sync {
    fn resolve_header(&self, credential_ref: &str) -> Result<Option<(String, String)>, String>;
}

#[derive(Clone, Debug, Default)]
pub struct NoopCredentialProvider;

impl CredentialProvider for NoopCredentialProvider {
    fn resolve_header(&self, _credential_ref: &str) -> Result<Option<(String, String)>, String> {
        Ok(None)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyMapping {
    pub domain: String,
    pub address: std::net::SocketAddr,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub url: String,
    #[serde(default)]
    pub built_in_mappings: Vec<ProxyMapping>,
    #[serde(default)]
    pub skip_tls_verification: bool,
}

/// Cooperative cancellation token respected across DNS/connect, redirects, and body reads.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::SeqCst) {
            self.notify.notify_waiters();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

#[derive(Clone)]
pub struct ExecutionContext {
    pub workspace_id: Option<String>,
    pub variables: Arc<dyn VariableResolver>,
    pub credentials: Arc<dyn CredentialProvider>,
    pub proxy: Option<ProxyConfig>,
    pub cancel: CancelToken,
}

impl Default for ExecutionContext {
    fn default() -> Self {
        Self {
            workspace_id: None,
            variables: Arc::new(MapVariableResolver::default()),
            credentials: Arc::new(NoopCredentialProvider),
            proxy: None,
            cancel: CancelToken::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceStage {
    Prepare,
    Request,
    Redirect,
    Response,
    Assertions,
    Cancelled,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEntry {
    pub stage: TraceStage,
    pub elapsed_ms: u64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HttpResponseData {
    pub status: u16,
    /// Ordered list preserving duplicate response headers (e.g. multiple `set-cookie`).
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub bytes: usize,
    pub json: Option<serde_json::Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpErrorKind {
    Timeout,
    Connect,
    BodyDecode,
    ResponseTooLarge,
    Cancelled,
    InvalidRequest,
    Network,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub response: Option<HttpResponseData>,
    pub traces: Vec<TraceEntry>,
    pub assertions: Vec<AssertionResult>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub error_kind: Option<HttpErrorKind>,
    pub redacted_request_preview: String,
}

impl ExecutionResult {
    pub fn is_ok(&self) -> bool {
        self.error.is_none() && self.response.is_some()
    }
}

pub fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "x-auth-token"
            | "x-kso-authorization"
    )
}

pub fn resolve_template(input: &str, vars: &dyn VariableResolver) -> Result<String, String> {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("unclosed variable template in {input:?}"));
        };
        let key = after[..end].trim();
        let value = vars
            .get(key)
            .ok_or_else(|| format!("unresolved variable {{{{{key}}}}}",))?;
        out.push_str(&value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn redact_headers_preview(method: &Method, url: &Url, headers: &[(String, String)]) -> String {
    let mut preview = format!("{method} {url}");
    for (name, value) in headers {
        let shown = if is_sensitive_header(name) {
            REDACTED
        } else {
            value.as_str()
        };
        preview.push_str(&format!("\n{name}: {shown}"));
    }
    preview
}

fn evaluate_assertions(
    assertions: &[Assertion],
    response: &HttpResponseData,
) -> Vec<AssertionResult> {
    assertions
        .iter()
        .map(|assertion| match assertion {
            Assertion::StatusEquals(expected) => {
                let passed = response.status == *expected;
                AssertionResult {
                    assertion: assertion.clone(),
                    passed,
                    detail: format!("expected status {expected}, got {}", response.status),
                }
            }
            Assertion::HeaderPresent(name) => {
                let passed = response
                    .headers
                    .iter()
                    .any(|(h, _)| h.eq_ignore_ascii_case(name));
                AssertionResult {
                    assertion: assertion.clone(),
                    passed,
                    detail: if passed {
                        format!("header {name} present")
                    } else {
                        format!("header {name} missing")
                    },
                }
            }
            Assertion::BodyContains(needle) => {
                let passed = response.body.contains(needle.as_str());
                AssertionResult {
                    assertion: assertion.clone(),
                    passed,
                    detail: if passed {
                        format!("body contains {needle:?}")
                    } else {
                        format!("body does not contain {needle:?}")
                    },
                }
            }
        })
        .collect()
}

pub struct HttpEngine;

impl HttpResponseData {
    pub fn is_event_stream(&self) -> bool {
        headers_are_event_stream(&self.headers)
    }
}

fn headers_are_event_stream(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type")
            && value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
    })
}

impl HttpEngine {
    /// Executes a `RequestSpec` end-to-end without any UI dependency.
    /// Always returns an `ExecutionResult` containing any partial trace collected before failure or cancellation.
    pub async fn execute(spec: RequestSpec, ctx: &ExecutionContext) -> ExecutionResult {
        Self::execute_inner(None, spec, ctx, None).await
    }

    /// Synchronously execute `spec` on an isolated single-threaded Tokio runtime.
    /// Safe to invoke from both plain OS threads and inside an existing Tokio runtime,
    /// enabling headless CLI entrypoints and synchronous credential exchanges (such as OAuth)
    /// to share the exact same `glint-http` execution path.
    pub fn execute_blocking(spec: RequestSpec, ctx: &ExecutionContext) -> ExecutionResult {
        let run_isolated = |spec: RequestSpec, ctx: ExecutionContext| {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(Self::execute(spec, &ctx)),
                Err(err) => ExecutionResult {
                    response: None,
                    traces: vec![TraceEntry {
                        stage: TraceStage::Error,
                        elapsed_ms: 0,
                        message: format!("failed to create async runtime: {err}"),
                    }],
                    assertions: Vec::new(),
                    redacted_request_preview: String::new(),
                    elapsed_ms: 0,
                    error: Some(format!("failed to create async runtime: {err}")),
                    error_kind: Some(HttpErrorKind::Network),
                },
            }
        };

        let ctx_owned = ctx.clone();
        if tokio::runtime::Handle::try_current().is_ok() {
            match std::thread::spawn(move || run_isolated(spec, ctx_owned)).join() {
                Ok(result) => result,
                Err(_) => ExecutionResult {
                    response: None,
                    traces: vec![TraceEntry {
                        stage: TraceStage::Error,
                        elapsed_ms: 0,
                        message: "blocking HTTP worker thread panicked".to_owned(),
                    }],
                    assertions: Vec::new(),
                    redacted_request_preview: String::new(),
                    elapsed_ms: 0,
                    error: Some("blocking HTTP worker thread panicked".to_owned()),
                    error_kind: Some(HttpErrorKind::Network),
                },
            }
        } else {
            run_isolated(spec, ctx_owned)
        }
    }

    /// Executes using a caller-supplied pooled `reqwest::Client` when no per-request proxy is active.
    pub async fn execute_with_client(
        client: Client,
        spec: RequestSpec,
        ctx: &ExecutionContext,
    ) -> ExecutionResult {
        Self::execute_inner(Some(client), spec, ctx, None).await
    }

    /// Executes a request with incremental SSE streaming snapshots delivered via `progress`.
    pub async fn execute_stream(
        spec: RequestSpec,
        ctx: &ExecutionContext,
        progress: Option<tokio::sync::mpsc::Sender<HttpResponseData>>,
    ) -> ExecutionResult {
        Self::execute_inner(None, spec, ctx, progress).await
    }

    /// Executes a streaming request using a caller-supplied pooled `reqwest::Client`.
    pub async fn execute_stream_with_client(
        client: Client,
        spec: RequestSpec,
        ctx: &ExecutionContext,
        progress: Option<tokio::sync::mpsc::Sender<HttpResponseData>>,
    ) -> ExecutionResult {
        Self::execute_inner(Some(client), spec, ctx, progress).await
    }

    async fn execute_inner(
        shared_client: Option<Client>,
        spec: RequestSpec,
        ctx: &ExecutionContext,
        progress: Option<tokio::sync::mpsc::Sender<HttpResponseData>>,
    ) -> ExecutionResult {
        let started = Instant::now();
        let mut traces = Vec::new();
        let push_trace = |traces: &mut Vec<TraceEntry>, stage: TraceStage, message: String| {
            traces.push(TraceEntry {
                stage,
                elapsed_ms: started.elapsed().as_millis() as u64,
                message,
            });
        };

        let finish_err = |traces: Vec<TraceEntry>,
                          preview: String,
                          kind: HttpErrorKind,
                          error: String|
         -> ExecutionResult {
            ExecutionResult {
                response: None,
                traces,
                assertions: Vec::new(),
                elapsed_ms: started.elapsed().as_millis() as u64,
                error: Some(error),
                error_kind: Some(kind),
                redacted_request_preview: preview,
            }
        };

        if ctx.cancel.is_cancelled() {
            push_trace(
                &mut traces,
                TraceStage::Cancelled,
                "cancelled before start".into(),
            );
            return finish_err(
                traces,
                String::new(),
                HttpErrorKind::Cancelled,
                "request cancelled".into(),
            );
        }

        let method = match Method::from_bytes(spec.method.trim().as_bytes()) {
            Ok(m) => m,
            Err(_) => {
                let err = format!("invalid HTTP method {:?}", spec.method);
                push_trace(&mut traces, TraceStage::Error, err.clone());
                return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
            }
        };

        let resolved_url_str = match resolve_template(&spec.url, ctx.variables.as_ref()) {
            Ok(u) => u,
            Err(err) => {
                push_trace(&mut traces, TraceStage::Error, err.clone());
                return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
            }
        };
        let mut current_url = match Url::parse(&resolved_url_str) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => u,
            _ => {
                let err = format!("invalid HTTP/HTTPS URL {resolved_url_str:?}");
                push_trace(&mut traces, TraceStage::Error, err.clone());
                return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
            }
        };

        let mut resolved_headers = Vec::with_capacity(spec.headers.len() + 1);
        for (name, value) in &spec.headers {
            let k = match resolve_template(name, ctx.variables.as_ref()) {
                Ok(v) => v,
                Err(err) => {
                    push_trace(&mut traces, TraceStage::Error, err.clone());
                    return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
                }
            };
            let v = match resolve_template(value, ctx.variables.as_ref()) {
                Ok(v) => v,
                Err(err) => {
                    push_trace(&mut traces, TraceStage::Error, err.clone());
                    return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
                }
            };
            resolved_headers.push((k, v));
        }

        if let Some(cred_ref) = &spec.credential_ref {
            match ctx.credentials.resolve_header(cred_ref) {
                Ok(Some((name, value))) => {
                    resolved_headers.retain(|(k, _)| !k.eq_ignore_ascii_case(&name));
                    resolved_headers.push((name, value));
                }
                Ok(None) => {}
                Err(err) => {
                    push_trace(&mut traces, TraceStage::Error, err.clone());
                    return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
                }
            }
        }

        let resolved_body = match &spec.body {
            RequestBody::None => RequestBody::None,
            RequestBody::Text(text) => match resolve_template(text, ctx.variables.as_ref()) {
                Ok(resolved) => RequestBody::Text(resolved),
                Err(err) => {
                    push_trace(&mut traces, TraceStage::Error, err.clone());
                    return finish_err(traces, String::new(), HttpErrorKind::InvalidRequest, err);
                }
            },
            RequestBody::Bytes(bytes) => RequestBody::Bytes(bytes.clone()),
        };

        let preview = redact_headers_preview(&method, &current_url, &resolved_headers);
        push_trace(
            &mut traces,
            TraceStage::Prepare,
            format!("prepared {method} {current_url}"),
        );

        let client = if let Some(client) = shared_client.filter(|_| ctx.proxy.is_none()) {
            client
        } else {
            let skip_tls = spec.skip_tls_verification
                || ctx.proxy.as_ref().is_some_and(|p| p.skip_tls_verification);
            let mut builder = Client::builder()
                .no_proxy()
                .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .danger_accept_invalid_certs(skip_tls);
            if let Some(proxy) = &ctx.proxy {
                if !proxy.built_in_mappings.is_empty() {
                    for mapping in &proxy.built_in_mappings {
                        builder = builder.resolve(&mapping.domain, mapping.address);
                    }
                } else if !proxy.url.trim().is_empty() {
                    match reqwest::Proxy::all(proxy.url.trim()) {
                        Ok(p) => builder = builder.proxy(p),
                        Err(err) => {
                            let msg = format!("invalid proxy URL: {err}");
                            push_trace(&mut traces, TraceStage::Error, msg.clone());
                            return finish_err(traces, preview, HttpErrorKind::InvalidRequest, msg);
                        }
                    }
                }
            }
            match builder.build() {
                Ok(c) => c,
                Err(err) => {
                    let msg = format!("failed to build HTTP client: {err}");
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, HttpErrorKind::Network, msg);
                }
            }
        };

        let timeout = Duration::from_millis(spec.timeout_ms.max(1));
        let deadline = tokio::time::Instant::now() + timeout;
        let mut current_method = method;
        let mut current_body = resolved_body;
        let mut redirects_followed: u8 = 0;

        loop {
            if ctx.cancel.is_cancelled() {
                push_trace(
                    &mut traces,
                    TraceStage::Cancelled,
                    "request cancelled".into(),
                );
                return finish_err(
                    traces,
                    preview,
                    HttpErrorKind::Cancelled,
                    "request cancelled".into(),
                );
            }

            push_trace(
                &mut traces,
                TraceStage::Request,
                format!("sending {current_method} {current_url}"),
            );

            let mut req_builder = client.request(current_method.clone(), current_url.clone());
            for (name, value) in &resolved_headers {
                let Ok(header_name) = HeaderName::from_bytes(name.trim().as_bytes()) else {
                    let msg = format!("invalid header name {name:?}");
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, HttpErrorKind::InvalidRequest, msg);
                };
                let Ok(mut header_value) = HeaderValue::from_str(value) else {
                    let msg = format!("invalid header value for {name:?}");
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, HttpErrorKind::InvalidRequest, msg);
                };
                if is_sensitive_header(name) {
                    header_value.set_sensitive(true);
                }
                req_builder = req_builder.header(header_name, header_value);
            }
            match &current_body {
                RequestBody::None => {}
                RequestBody::Text(s) if !s.is_empty() => {
                    req_builder = req_builder.body(s.clone());
                }
                RequestBody::Text(_) => {}
                RequestBody::Bytes(b) => {
                    req_builder = req_builder.body(b.clone());
                }
            }

            let response_res = tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    push_trace(&mut traces, TraceStage::Cancelled, "cancelled while awaiting response".into());
                    return finish_err(traces, preview, HttpErrorKind::Cancelled, "request cancelled".into());
                }
                res = tokio::time::timeout_at(deadline, req_builder.send()) => res,
            };

            let mut response = match response_res {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => {
                    let kind = if err.is_timeout() {
                        HttpErrorKind::Timeout
                    } else if err.is_connect() {
                        HttpErrorKind::Connect
                    } else if err.is_body() || err.is_decode() {
                        HttpErrorKind::BodyDecode
                    } else {
                        HttpErrorKind::Network
                    };
                    let msg = format!("network error: {err}");
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, kind, msg);
                }
                Err(_) => {
                    let msg = format!("request timed out after {} ms", spec.timeout_ms);
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, HttpErrorKind::Timeout, msg);
                }
            };

            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308)
                && spec.max_redirects > 0
                && let Some(loc) = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
            {
                if redirects_followed >= spec.max_redirects {
                    let msg = format!("exceeded max redirects ({})", spec.max_redirects);
                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                    return finish_err(traces, preview, HttpErrorKind::Network, msg);
                }
                let next_url = match current_url.join(loc) {
                    Ok(u) => u,
                    Err(err) => {
                        let msg = format!("invalid redirect location {loc:?}: {err}");
                        push_trace(&mut traces, TraceStage::Error, msg.clone());
                        return finish_err(traces, preview, HttpErrorKind::Network, msg);
                    }
                };
                redirects_followed += 1;
                push_trace(
                    &mut traces,
                    TraceStage::Redirect,
                    format!("redirect {status} -> {next_url}"),
                );
                // Strip sensitive auth headers when crossing origins on redirect.
                if next_url.origin() != current_url.origin() {
                    resolved_headers.retain(|(k, _)| !is_sensitive_header(k));
                }
                if status == 303
                    || ((status == 301 || status == 302) && current_method == Method::POST)
                {
                    current_method = Method::GET;
                    current_body = RequestBody::None;
                }
                current_url = next_url;
                continue;
            }

            let encoding = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.split(';').skip(1).find_map(|part| {
                        let (name, value) = part.trim().split_once('=')?;
                        name.eq_ignore_ascii_case("charset")
                            .then(|| value.trim().trim_matches('"'))
                    })
                })
                .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
                .unwrap_or(encoding_rs::UTF_8);

            let headers: Vec<(String, String)> = response
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        k.as_str().to_owned(),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect();

            if headers_are_event_stream(&headers) {
                let mut snapshot = HttpResponseData {
                    status,
                    headers,
                    body: String::new(),
                    bytes: 0,
                    json: None,
                };
                let mut buffer = sse::SseBuffer::new();
                if let Some(sender) = &progress
                    && sender.send(snapshot.clone()).await.is_err()
                {
                    push_trace(
                        &mut traces,
                        TraceStage::Cancelled,
                        "SSE consumer closed before stream start".into(),
                    );
                    return finish_err(
                        traces,
                        preview,
                        HttpErrorKind::Cancelled,
                        "SSE stream cancelled".into(),
                    );
                }

                let mut ticker = tokio::time::interval(Duration::from_millis(50));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut dirty = false;
                loop {
                    tokio::select! {
                        _ = ctx.cancel.cancelled() => {
                            push_trace(
                                &mut traces,
                                TraceStage::Cancelled,
                                "cancelled while reading SSE stream".into(),
                            );
                            return finish_err(
                                traces,
                                preview,
                                HttpErrorKind::Cancelled,
                                "SSE stream cancelled".into(),
                            );
                        }
                        chunk = response.chunk() => {
                            match chunk {
                                Ok(Some(chunk)) => {
                                    buffer.push(&chunk, false);
                                    dirty = true;
                                }
                                Ok(None) => break,
                                Err(err) => {
                                    snapshot.body = buffer.text();
                                    snapshot.bytes = buffer.bytes;
                                    if let Some(sender) = &progress {
                                        let _ = sender.send(snapshot.clone()).await;
                                    }
                                    let kind = if err.is_timeout() {
                                        HttpErrorKind::Timeout
                                    } else if err.is_connect() {
                                        HttpErrorKind::Connect
                                    } else if err.is_body() || err.is_decode() {
                                        HttpErrorKind::BodyDecode
                                    } else {
                                        HttpErrorKind::Network
                                    };
                                    let msg = format!("SSE stream error: {err}");
                                    push_trace(&mut traces, TraceStage::Error, msg.clone());
                                    return ExecutionResult {
                                        response: Some(snapshot),
                                        traces,
                                        assertions: Vec::new(),
                                        elapsed_ms: started.elapsed().as_millis() as u64,
                                        error: Some(msg),
                                        error_kind: Some(kind),
                                        redacted_request_preview: preview,
                                    };
                                }
                            }
                        }
                        _ = ticker.tick(), if dirty && progress.is_some() => {
                            snapshot.body = buffer.text();
                            snapshot.bytes = buffer.bytes;
                            if let Some(sender) = &progress
                                && sender.send(snapshot.clone()).await.is_err()
                            {
                                push_trace(
                                    &mut traces,
                                    TraceStage::Cancelled,
                                    "SSE consumer dropped mid-stream".into(),
                                );
                                return finish_err(
                                    traces,
                                    preview,
                                    HttpErrorKind::Cancelled,
                                    "SSE stream cancelled".into(),
                                );
                            }
                            dirty = false;
                        }
                    }
                }

                buffer.push(&[], true);
                snapshot.body = buffer.text();
                snapshot.bytes = buffer.bytes;
                if let Some(sender) = &progress {
                    let _ = sender.send(snapshot.clone()).await;
                }
                push_trace(
                    &mut traces,
                    TraceStage::Response,
                    format!("received SSE {status} ({} bytes)", snapshot.bytes),
                );
                let assertions = evaluate_assertions(&spec.assertions, &snapshot);
                if !assertions.is_empty() {
                    let passed = assertions.iter().filter(|a| a.passed).count();
                    push_trace(
                        &mut traces,
                        TraceStage::Assertions,
                        format!("{passed}/{} assertions passed", assertions.len()),
                    );
                }
                return ExecutionResult {
                    response: Some(snapshot),
                    traces,
                    assertions,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    error: None,
                    error_kind: None,
                    redacted_request_preview: preview,
                };
            }

            let mut bytes = Vec::new();
            loop {
                let chunk_res = tokio::select! {
                    _ = ctx.cancel.cancelled() => {
                        push_trace(&mut traces, TraceStage::Cancelled, "cancelled while reading body".into());
                        return finish_err(traces, preview, HttpErrorKind::Cancelled, "request cancelled".into());
                    }
                    res = tokio::time::timeout_at(deadline, response.chunk()) => res,
                };
                match chunk_res {
                    Ok(Ok(Some(chunk))) => {
                        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
                            let msg = "response exceeded 16 MiB limit".to_owned();
                            push_trace(&mut traces, TraceStage::Error, msg.clone());
                            return finish_err(
                                traces,
                                preview,
                                HttpErrorKind::ResponseTooLarge,
                                msg,
                            );
                        }
                        bytes.extend_from_slice(&chunk);
                    }
                    Ok(Ok(None)) => break,
                    Ok(Err(err)) => {
                        let msg = format!("failed reading response body: {err}");
                        push_trace(&mut traces, TraceStage::Error, msg.clone());
                        return finish_err(traces, preview, HttpErrorKind::BodyDecode, msg);
                    }
                    Err(_) => {
                        let msg = format!("body read timed out after {} ms", spec.timeout_ms);
                        push_trace(&mut traces, TraceStage::Error, msg.clone());
                        return finish_err(traces, preview, HttpErrorKind::Timeout, msg);
                    }
                }
            }

            let (decoded, _, _) = encoding.decode(&bytes);
            let body = decoded.into_owned();
            let json = serde_json::from_str::<serde_json::Value>(&body).ok();
            let resp_data = HttpResponseData {
                status,
                headers,
                body,
                bytes: bytes.len(),
                json,
            };
            push_trace(
                &mut traces,
                TraceStage::Response,
                format!("received {status} ({} bytes)", resp_data.bytes),
            );
            let assertions = evaluate_assertions(&spec.assertions, &resp_data);
            if !assertions.is_empty() {
                let passed = assertions.iter().filter(|a| a.passed).count();
                push_trace(
                    &mut traces,
                    TraceStage::Assertions,
                    format!("{passed}/{} assertions passed", assertions.len()),
                );
            }
            return ExecutionResult {
                response: Some(resp_data),
                traces,
                assertions,
                elapsed_ms: started.elapsed().as_millis() as u64,
                error: None,
                error_kind: None,
                redacted_request_preview: preview,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct StaticCredential(String, String);
    impl CredentialProvider for StaticCredential {
        fn resolve_header(&self, credential_ref: &str) -> Result<Option<(String, String)>, String> {
            if credential_ref == "api-secret" {
                Ok(Some((self.0.clone(), self.1.clone())))
            } else {
                Ok(None)
            }
        }
    }

    async fn spawn_mock_server<F>(handler: F) -> String
    where
        F: Fn(String) -> Vec<u8> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    if let Ok(n) = stream.read(&mut buf).await {
                        let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                        let resp = handler(req);
                        let _ = stream.write_all(&resp).await;
                        let _ = stream.shutdown().await;
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn executes_post_preserves_duplicate_headers_redacts_secrets_and_runs_assertions() {
        let base = spawn_mock_server(|req| {
            assert!(req.starts_with("POST /items HTTP/1.1"));
            assert!(req.contains("authorization: Bearer super-secret-token")
                || req.contains("Authorization: Bearer super-secret-token"));
            assert!(req.contains(r#"{"name":"glint"}"#));
            b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{\"created\":true}"
                .to_vec()
        })
        .await;

        let mut vars = BTreeMap::new();
        vars.insert("base".into(), base);
        vars.insert("item".into(), "glint".into());
        let ctx = ExecutionContext {
            workspace_id: Some("demo".into()),
            variables: Arc::new(MapVariableResolver(vars)),
            credentials: Arc::new(StaticCredential(
                "Authorization".into(),
                "Bearer super-secret-token".into(),
            )),
            proxy: None,
            cancel: CancelToken::new(),
        };
        let spec = RequestSpec {
            method: "POST".into(),
            url: "{{base}}/items".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: RequestBody::Text(r#"{"name":"{{item}}"}"#.into()),
            credential_ref: Some("api-secret".into()),
            assertions: vec![
                Assertion::StatusEquals(201),
                Assertion::HeaderPresent("set-cookie".into()),
                Assertion::BodyContains("created".into()),
            ],
            ..Default::default()
        };

        let result = HttpEngine::execute(spec, &ctx).await;
        assert!(result.is_ok(), "unexpected error: {:?}", result.error);
        // Secret must NEVER appear in preview or traces.
        assert!(
            !result
                .redacted_request_preview
                .contains("super-secret-token")
        );
        assert!(result.redacted_request_preview.contains(REDACTED));
        for entry in &result.traces {
            assert!(!entry.message.contains("super-secret-token"));
        }
        let resp = result.response.unwrap();
        assert_eq!(resp.status, 201);
        let cookies: Vec<&str> = resp
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(cookies, ["a=1", "b=2"]);
        assert!(result.assertions.iter().all(|a| a.passed));
    }

    #[tokio::test]
    async fn follows_redirects_and_records_hops_in_trace() {
        let base = spawn_mock_server(|req| {
            if req.starts_with("GET /old ") {
                b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec()
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndone"
                    .to_vec()
            }
        })
        .await;

        let spec = RequestSpec {
            url: format!("{base}/old"),
            ..Default::default()
        };
        let result = HttpEngine::execute(spec, &ExecutionContext::default()).await;
        assert!(result.is_ok());
        assert_eq!(result.response.unwrap().body, "done");
        assert!(
            result
                .traces
                .iter()
                .any(|t| t.stage == TraceStage::Redirect && t.message.contains("/final"))
        );
    }

    #[tokio::test]
    async fn cancellation_and_timeout_preserve_partial_trace() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf).await;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                });
            }
        });

        // 1. Cancellation mid-flight
        let cancel = CancelToken::new();
        let cancel_trigger = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            cancel_trigger.cancel();
        });
        let ctx = ExecutionContext {
            cancel,
            ..Default::default()
        };
        let cancelled = HttpEngine::execute(
            RequestSpec {
                url: format!("http://{addr}/slow"),
                timeout_ms: 5000,
                ..Default::default()
            },
            &ctx,
        )
        .await;
        assert!(!cancelled.is_ok());
        assert!(
            cancelled
                .traces
                .iter()
                .any(|t| t.stage == TraceStage::Cancelled)
        );

        // 2. Timeout enforcement
        let timed_out = HttpEngine::execute(
            RequestSpec {
                url: format!("http://{addr}/slow"),
                timeout_ms: 100,
                ..Default::default()
            },
            &ExecutionContext::default(),
        )
        .await;
        assert!(!timed_out.is_ok());
        assert!(timed_out.error.unwrap().contains("timed out"));
        assert!(
            timed_out
                .traces
                .iter()
                .any(|t| t.stage == TraceStage::Error)
        );
    }

    #[test]
    fn execute_blocking_runs_headless_request_and_respects_zero_redirects() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = rt.block_on(spawn_mock_server(|req| {
            if req.starts_with("POST /token ") {
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 14\r\nConnection: close\r\n\r\n{\"ok\":\"token\"}"
                    .to_vec()
            } else {
                b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec()
            }
        }));

        let ok = HttpEngine::execute_blocking(
            RequestSpec {
                method: "POST".into(),
                url: format!("{base}/token"),
                headers: vec![(
                    "content-type".into(),
                    "application/x-www-form-urlencoded".into(),
                )],
                body: RequestBody::Bytes(b"grant_type=client_credentials".to_vec()),
                max_redirects: 0,
                ..Default::default()
            },
            &ExecutionContext::default(),
        );
        assert!(ok.is_ok());
        assert_eq!(ok.response.as_ref().map(|r| r.status), Some(200));
        assert_eq!(
            ok.response.as_ref().map(|r| r.body.as_str()),
            Some(r#"{"ok":"token"}"#)
        );

        let redirect = HttpEngine::execute_blocking(
            RequestSpec {
                method: "POST".into(),
                url: format!("{base}/redirect"),
                max_redirects: 0,
                ..Default::default()
            },
            &ExecutionContext::default(),
        );
        assert!(redirect.is_ok());
        assert_eq!(redirect.response.as_ref().map(|r| r.status), Some(302));
    }
}
