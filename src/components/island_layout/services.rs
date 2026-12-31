//! Generic service trait layer and dependency-injection registry for [`super::IslandLayout`].
//!
//! Feature views depend on abstract traits (such as [`NetworkService`], [`DatabaseService`],
//! [`KeyValueService`], or custom `dyn Trait` services) retrieved from [`ServiceRegistry`],
//! keeping views decoupled from concrete I/O implementations.

use serde::{Serialize, de::DeserializeOwned};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

/// Boxed `Send` future returned by async service traits.
pub type ServiceFuture<T> = Pin<Box<dyn Future<Output = Result<T, ServiceError>> + Send + 'static>>;

/// Unified error type returned by service trait calls and registry lookups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    NotFound(String),
    Network(String),
    Database(String),
    Serialization(String),
    Cancelled,
    PermissionDenied(String),
    Other(String),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::Database(msg) => write!(f, "database error: {msg}"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
            Self::Cancelled => write!(f, "operation cancelled"),
            Self::PermissionDenied(msg) => write!(f, "permission denied: {msg}"),
            Self::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ServiceError {}

/// HTTP verb for [`NetworkFetch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
        }
    }
}

/// Outbound HTTP fetch specification passed to [`NetworkService::fetch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFetch {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub timeout_ms: Option<u64>,
}

impl NetworkFetch {
    pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout_ms: None,
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new(HttpMethod::Get, url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new(HttpMethod::Post, url)
    }

    pub fn put(url: impl Into<String>) -> Self {
        Self::new(HttpMethod::Put, url)
    }

    pub fn delete(url: impl Into<String>) -> Self {
        Self::new(HttpMethod::Delete, url)
    }

    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn body(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.body = Some(bytes.into());
        self
    }

    pub fn json_body<T: Serialize>(mut self, value: &T) -> Result<Self, ServiceError> {
        let bytes = serde_json::to_vec(value)
            .map_err(|err| ServiceError::Serialization(err.to_string()))?;
        self.body = Some(bytes);
        if !self
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            self.headers
                .push(("content-type".to_owned(), "application/json".to_owned()));
        }
        Ok(self)
    }

    pub fn timeout_ms(mut self, ms: u64) -> Self {
        self.timeout_ms = Some(ms);
        self
    }
}

/// Response returned by [`NetworkService::fetch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl NetworkResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ServiceError> {
        serde_json::from_slice(&self.body)
            .map_err(|err| ServiceError::Serialization(err.to_string()))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Abstract network transport service injected into views.
pub trait NetworkService: Send + Sync + 'static {
    fn fetch(&self, call: NetworkFetch) -> ServiceFuture<NetworkResponse>;
}

/// Dynamically typed SQL parameter or cell value for [`DatabaseService`].
#[derive(Clone, Debug, PartialEq)]
pub enum DbValue {
    Null,
    Bool(bool),
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// Single row returned by [`DatabaseService::query`].
#[derive(Clone, Debug, PartialEq)]
pub struct DbRow {
    pub columns: Vec<String>,
    pub values: Vec<DbValue>,
}

impl DbRow {
    pub fn new(columns: Vec<String>, values: Vec<DbValue>) -> Self {
        Self { columns, values }
    }

    pub fn get(&self, column: &str) -> Option<&DbValue> {
        self.columns
            .iter()
            .position(|c| c == column)
            .and_then(|idx| self.values.get(idx))
    }

    pub fn get_str(&self, column: &str) -> Option<&str> {
        match self.get(column)? {
            DbValue::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn get_i64(&self, column: &str) -> Option<i64> {
        match self.get(column)? {
            DbValue::Integer(n) => Some(*n),
            _ => None,
        }
    }

    pub fn get_bool(&self, column: &str) -> Option<bool> {
        match self.get(column)? {
            DbValue::Bool(b) => Some(*b),
            DbValue::Integer(n) => Some(*n != 0),
            _ => None,
        }
    }
}

/// Result set returned by [`DatabaseService::query`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DbQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<DbRow>,
    pub affected_rows: u64,
}

/// Abstract database service injected into views.
pub trait DatabaseService: Send + Sync + 'static {
    fn query(&self, sql: String, params: Vec<DbValue>) -> ServiceFuture<DbQueryResult>;
    fn execute(&self, sql: String, params: Vec<DbValue>) -> ServiceFuture<u64>;
}

/// Abstract key-value storage service injected into views.
pub trait KeyValueService: Send + Sync + 'static {
    fn get(&self, key: &str) -> ServiceFuture<Option<String>>;
    fn set(&self, key: String, value: String) -> ServiceFuture<()>;
    fn delete(&self, key: &str) -> ServiceFuture<()>;
}

/// Type-indexed dependency-injection container shared across views in an [`super::IslandLayout`].
///
/// Supports both built-in service traits ([`NetworkService`], [`DatabaseService`],
/// [`KeyValueService`]) and arbitrary custom `dyn Trait` or concrete `Send + Sync + 'static` services.
#[derive(Clone, Default)]
pub struct ServiceRegistry {
    services: Arc<RwLock<HashMap<TypeId, Box<dyn Any + Send + Sync>>>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces a service keyed by `TypeId::of::<S>()`.
    ///
    /// For trait objects, pass `Arc<dyn MyService>` explicitly (or use
    /// `register::<dyn MyService>(impl_arc)`).
    pub fn register<S: ?Sized + Send + Sync + 'static>(&self, service: Arc<S>) {
        if let Ok(mut map) = self.services.write() {
            map.insert(TypeId::of::<S>(), Box::new(service));
        }
    }

    /// Retrieves a previously registered service by type.
    pub fn get<S: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<S>> {
        let map = self.services.read().ok()?;
        let entry = map.get(&TypeId::of::<S>())?;
        entry.downcast_ref::<Arc<S>>().cloned()
    }

    /// Retrieves a registered service or returns [`ServiceError::NotFound`].
    pub fn require<S: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<S>, ServiceError> {
        self.get::<S>()
            .ok_or_else(|| ServiceError::NotFound(std::any::type_name::<S>().to_owned()))
    }

    /// Returns whether a service of type `S` is registered.
    pub fn contains<S: ?Sized + Send + Sync + 'static>(&self) -> bool {
        self.services
            .read()
            .is_ok_and(|map| map.contains_key(&TypeId::of::<S>()))
    }

    pub fn register_network(&self, service: Arc<dyn NetworkService>) {
        self.register::<dyn NetworkService>(service);
    }

    pub fn network(&self) -> Option<Arc<dyn NetworkService>> {
        self.get::<dyn NetworkService>()
    }

    pub fn require_network(&self) -> Result<Arc<dyn NetworkService>, ServiceError> {
        self.require::<dyn NetworkService>()
    }

    pub fn register_database(&self, service: Arc<dyn DatabaseService>) {
        self.register::<dyn DatabaseService>(service);
    }

    pub fn database(&self) -> Option<Arc<dyn DatabaseService>> {
        self.get::<dyn DatabaseService>()
    }

    pub fn require_database(&self) -> Result<Arc<dyn DatabaseService>, ServiceError> {
        self.require::<dyn DatabaseService>()
    }

    pub fn register_kv(&self, service: Arc<dyn KeyValueService>) {
        self.register::<dyn KeyValueService>(service);
    }

    pub fn kv(&self) -> Option<Arc<dyn KeyValueService>> {
        self.get::<dyn KeyValueService>()
    }

    pub fn require_kv(&self) -> Result<Arc<dyn KeyValueService>, ServiceError> {
        self.require::<dyn KeyValueService>()
    }
}
