use super::{Config, Kind};
use reqwest::{Client, StatusCode, header};
use std::time::{Duration, SystemTime};

/// A tool loop owns its connection pool. A new turn picks up changed proxy and timeout settings.
pub(super) async fn client(config: &Config) -> Result<Client, String> {
    if config.kind == Kind::ChatGpt {
        return crate::chatgpt::response_http_client(config.response_timeout_seconds).await;
    }
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(config.response_timeout_seconds))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化 Provider 客户端".into())
}

#[derive(Debug)]
pub(crate) enum RequestError {
    Timeout(String),
    Connection(String),
    Interrupted(String),
    Http {
        status: StatusCode,
        retry_after: Option<Duration>,
        message: String,
    },
    ContextOverflow(String),
    Permanent(String),
}

impl From<String> for RequestError {
    fn from(message: String) -> Self {
        Self::Permanent(message)
    }
}
impl From<&str> for RequestError {
    fn from(message: &str) -> Self {
        Self::Permanent(message.into())
    }
}
impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Timeout(s)
            | Self::Connection(s)
            | Self::Interrupted(s)
            | Self::ContextOverflow(s)
            | Self::Permanent(s)
            | Self::Http { message: s, .. } => s,
        })
    }
}

pub(crate) fn retry_after(headers: &header::HeaderMap) -> Option<Duration> {
    let value = headers.get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    Some(
        httpdate::parse_http_date(value)
            .ok()?
            .duration_since(SystemTime::now())
            .unwrap_or_default(),
    )
}

impl RequestError {
    pub(super) fn retry(&self, fallback: Duration) -> Option<(Duration, &'static str)> {
        let mut delay = fallback;
        let label = match self {
            Self::Timeout(_) => "Provider 请求超时",
            Self::Connection(_) => "无法连接 Provider",
            Self::Interrupted(_) => "Provider 响应中断",
            Self::Http {
                status,
                retry_after,
                ..
            } => {
                delay = retry_after.unwrap_or(fallback);
                // Don't keep a session waiting indefinitely or retry before the server allows.
                if delay > Duration::from_secs(60) {
                    return None;
                }
                match status.as_u16() {
                    408 => "Provider 请求超时",
                    429 => "Provider 请求受限",
                    500..=599 => "Provider 服务暂时不可用",
                    _ => return None,
                }
            }
            Self::ContextOverflow(_) | Self::Permanent(_) => return None,
        };
        Some((delay, label))
    }
}

pub(crate) fn quota_exhausted(body: &serde_json::Value) -> bool {
    ["code", "type"].iter().any(|key| {
        matches!(
            body["error"][*key].as_str(),
            Some(
                "insufficient_quota"
                    | "billing_hard_limit_reached"
                    | "subscription_sharing_usage_limit_exceeded"
            )
        )
    })
}

pub(crate) fn context_overflow(body: &serde_json::Value) -> bool {
    let error = &body["error"];
    matches!(
        error["code"].as_str(),
        Some("context_length_exceeded" | "context_window_exceeded")
    ) || error["type"] == "context_length_exceeded"
        || (error["type"] == "invalid_request_error"
            && error["message"]
                .as_str()
                .is_some_and(|m| m.starts_with("prompt is too long:")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_policy_uses_status_and_server_delay() {
        let mut headers = header::HeaderMap::new();
        headers.insert(header::RETRY_AFTER, "7".parse().unwrap());
        let http = |code| RequestError::Http {
            status: StatusCode::from_u16(code).unwrap(),
            retry_after: retry_after(&headers),
            message: "Provider 网络请求失败".into(),
        };
        for code in [408, 429, 502, 503, 504] {
            assert_eq!(
                http(code).retry(Duration::ZERO).unwrap().0,
                Duration::from_secs(7)
            );
        }
        for code in [400, 401, 403, 404] {
            assert!(http(code).retry(Duration::ZERO).is_none());
        }
        headers.insert(
            header::RETRY_AFTER,
            "Wed, 21 Oct 2015 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after(&headers), Some(Duration::ZERO));
        headers.insert(header::RETRY_AFTER, "invalid".parse().unwrap());
        assert_eq!(retry_after(&headers), None);
    }
}
