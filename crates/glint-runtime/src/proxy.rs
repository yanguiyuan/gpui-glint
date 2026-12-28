//! Static macOS proxy settings from scutil --proxy.
pub fn system_proxy_env(settings: &str) -> Vec<(&'static str, String)> {
    let fields: std::collections::HashMap<_, _> = settings
        .lines()
        .filter_map(|line| line.trim().split_once(" : "))
        .collect();
    let mut proxies = Vec::new();
    for (prefix, key, scheme) in [
        ("HTTP", "HTTP_PROXY", "http"),
        ("HTTPS", "HTTPS_PROXY", "http"),
        ("SOCKS", "ALL_PROXY", "socks5h"),
    ] {
        if fields.get(format!("{prefix}Enable").as_str()) != Some(&"1") {
            continue;
        }
        let Some(host) = fields.get(format!("{prefix}Proxy").as_str()) else {
            continue;
        };
        let Some(port) = fields
            .get(format!("{prefix}Port").as_str())
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
        else {
            continue;
        };
        if host.is_empty()
            || host.contains(['@', '/', '\\', '?', '#'])
            || host.chars().any(char::is_whitespace)
        {
            continue;
        }
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        let candidate = format!("{scheme}://{host}:{port}");
        if let Ok(url) = url::Url::parse(&candidate)
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && matches!(url.path(), "" | "/")
            && url.query().is_none()
            && url.fragment().is_none()
        {
            proxies.push((key, candidate));
        }
    }
    proxies
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_proxy_parser_rejects_bad_ports_and_preserves_protocols() {
        assert_eq!(
            system_proxy_env(
                "HTTPEnable : 1\nHTTPProxy : proxy.example\nHTTPPort : 8080\nHTTPSEnable : 1\nHTTPSProxy : localhost\nHTTPSPort : 7890"
            ),
            vec![
                ("HTTP_PROXY", "http://proxy.example:8080".into()),
                ("HTTPS_PROXY", "http://localhost:7890".into())
            ]
        );
        assert!(system_proxy_env("HTTPEnable : 1\nHTTPProxy : localhost\nHTTPPort : 0").is_empty());
    }
}
