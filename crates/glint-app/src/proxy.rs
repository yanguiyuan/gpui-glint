//! Resolve once per operation. Only package-manager children receive these overrides.
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Proxy {
    pub vars: BTreeMap<String, String>,
    pub status: String,
}

#[derive(Default)]
struct Settings {
    proxies: Vec<(&'static str, String)>,
    bypass: Vec<String>,
    auto: bool,
}

#[cfg(any(target_os = "macos", test))]
fn mac_settings(settings: &str) -> Settings {
    let mut bypass = Vec::new();
    if let Some((_, array)) = settings.split_once("ExceptionsList : <array> {") {
        for line in array.lines().take_while(|l| l.trim() != "}") {
            if let Some((_, host)) = line.trim().split_once(" : ") {
                bypass.push(host.to_string());
            }
        }
    }
    Settings {
        proxies: glint_runtime::proxy::system_proxy_env(settings),
        bypass,
        auto: settings.contains("ProxyAutoConfigEnable : 1")
            || settings.contains("ProxyAutoDiscoveryEnable : 1"),
    }
}

#[cfg(any(windows, test))]
fn windows_settings(server: &str, bypass: &str, auto: bool) -> Settings {
    let mut proxies = Vec::new();
    for item in server.split([';', ' ']).filter(|s| !s.is_empty()) {
        let (protocol, address) = item.split_once('=').unwrap_or(("", item));
        let protocol = protocol.to_ascii_lowercase();
        let scheme = if protocol == "socks" {
            "socks5h"
        } else {
            "http"
        };
        let address = if address.contains("://") {
            address.to_string()
        } else {
            format!("{scheme}://{address}")
        };
        if !valid_proxy(&address) {
            continue;
        }
        match protocol.as_str() {
            "" => {
                proxies.push(("HTTP_PROXY", address.clone()));
                proxies.push(("HTTPS_PROXY", address));
            }
            "http" => proxies.push(("HTTP_PROXY", address)),
            "https" => proxies.push(("HTTPS_PROXY", address)),
            "socks" => proxies.push(("ALL_PROXY", address)),
            _ => {}
        }
    }
    Settings {
        proxies,
        bypass: bypass.split(';').map(|s| s.trim().to_string()).collect(),
        auto,
    }
}

fn valid_proxy(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    address.contains("://")
        && !address.contains('@')
        && !address.chars().any(char::is_whitespace)
        && matches!(url.scheme(), "http" | "https" | "socks5h" | "socks5")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "" | "/")
        && url.query().is_none()
        && url.fragment().is_none()
        && url.port() != Some(0)
}

#[cfg(windows)]
fn read_windows_settings() -> Option<Settings> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        Globalization::lstrlenW,
        Networking::WinHttp::{
            WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WinHttpGetIEProxyConfigForCurrentUser,
        },
    };
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // WinHTTP returns three independently allocated, nullable, NUL-terminated
    // strings. Copy before freeing each with GlobalFree, including the PAC URL.
    unsafe {
        if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
            return None;
        }
        let copy = |p: *mut u16| {
            if p.is_null() {
                String::new()
            } else {
                String::from_utf16_lossy(std::slice::from_raw_parts(p, lstrlenW(p) as usize))
            }
        };
        let settings = windows_settings(
            &copy(config.lpszProxy),
            &copy(config.lpszProxyBypass),
            config.fAutoDetect != 0 || !config.lpszAutoConfigUrl.is_null(),
        );
        for p in [
            config.lpszProxy,
            config.lpszProxyBypass,
            config.lpszAutoConfigUrl,
        ] {
            if !p.is_null() {
                GlobalFree(p.cast());
            }
        }
        Some(settings)
    }
}

impl Proxy {
    // Never expose proxy credentials in process arguments.
    pub fn winget_proxy(&self) -> Option<&str> {
        ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"]
            .iter()
            .find_map(|key| self.vars.get(*key))
            .map(String::as_str)
            .filter(|v| v.starts_with("http://") && valid_proxy(v))
    }

    pub fn detect() -> Self {
        #[cfg(target_os = "macos")]
        let settings = std::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| mac_settings(&s));
        #[cfg(windows)]
        let settings = read_windows_settings();
        #[cfg(not(any(target_os = "macos", windows)))]
        let settings = Some(Settings::default());
        Self::resolve(settings, |k| std::env::var(k).ok())
    }

    fn resolve(settings: Option<Settings>, env: impl Fn(&str) -> Option<String>) -> Self {
        let mut proxy = Self::default();
        // curl accepts only lower-case http_proxy. Fill missing aliases without
        // overwriting explicit values, including an intentional empty override.
        let mut explicit = Vec::new();
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
            let lower = key.to_ascii_lowercase();
            let pair = (env(key), env(&lower));
            if key != "NO_PROXY" && (pair.0.is_some() || pair.1.is_some()) {
                explicit.push(key);
            }
            match pair {
                (Some(value), None) => {
                    proxy.vars.insert(key.into(), value.clone());
                    proxy.vars.insert(lower, value);
                }
                (None, Some(value)) => {
                    proxy.vars.insert(key.into(), value);
                }
                (Some(value), Some(_)) => {
                    proxy.vars.insert(key.into(), value);
                }
                _ => {}
            }
        }
        if !explicit.is_empty() {
            proxy.status = format!("代理配置 · 环境变量 {}", explicit.join(" / "));
            return proxy;
        }
        let Some(settings) = settings else {
            proxy.status = "无法读取系统代理 · 未设置代理变量".into();
            return proxy;
        };
        let mut details = Vec::new();
        for (key, value) in settings.proxies {
            let protocol = match key {
                "HTTP_PROXY" => "HTTP",
                "HTTPS_PROXY" => "HTTPS",
                _ => "SOCKS",
            };
            let host = value.split_once("://").unwrap().1;
            details.push(format!("{protocol} {host}"));
            proxy.vars.insert(key.to_owned(), value.clone());
            proxy.vars.insert(key.to_ascii_lowercase(), value);
        }
        if details.is_empty() {
            proxy.status = if settings.auto {
                "未设置代理变量 · 暂不解析自动代理脚本".into()
            } else {
                "代理配置 · 未设置代理变量".into()
            };
            return proxy;
        }
        if env("NO_PROXY").is_none() && env("no_proxy").is_none() {
            let mut exclusions = vec!["localhost", "127.0.0.1", "::1"];
            for host in &settings.bypass {
                let host = host.strip_prefix("*.").unwrap_or(host);
                if !host.is_empty()
                    && !host.contains(['*', '<', ','])
                    && !exclusions.contains(&host)
                {
                    exclusions.push(host);
                }
            }
            let list = exclusions.join(",");
            proxy.vars.insert("NO_PROXY".into(), list.clone());
            proxy.vars.insert("no_proxy".into(), list);
        }
        proxy.status = format!("系统代理 · {}", details.join("  ·  "));
        proxy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SETTINGS: &str = "HTTPEnable : 1\nHTTPProxy : localhost\nHTTPPort : 7897\nHTTPSEnable : 1\nHTTPSProxy : 127.0.0.1\nHTTPSPort : 7897\nSOCKSEnable : 1\nSOCKSProxy : ::1\nSOCKSPort : 1080\nExceptionsList : <array> {\n0 : *.local\n1 : 10.0.0.0/8\n}";

    #[test]
    fn fills_curl_and_mise_variables_with_bypass_list() {
        let proxy = Proxy::resolve(Some(mac_settings(SETTINGS)), |_| None);
        for (key, expected) in [
            ("HTTP_PROXY", "http://localhost:7897"),
            ("HTTPS_PROXY", "http://127.0.0.1:7897"),
            ("ALL_PROXY", "socks5h://[::1]:1080"),
        ] {
            assert_eq!(proxy.vars[key], expected);
            assert_eq!(proxy.vars[&key.to_ascii_lowercase()], expected);
        }
        assert_eq!(
            proxy.vars["no_proxy"],
            "localhost,127.0.0.1,::1,local,10.0.0.0/8"
        );
        assert!(proxy.status.contains("127.0.0.1:7897"));
    }

    #[test]
    fn windows_static_and_per_protocol() {
        let proxy = Proxy::resolve(
            Some(windows_settings(
                "http=localhost:7890;https=127.0.0.1:8080;socks=[::1]:1080",
                "*.local;<local>",
                false,
            )),
            |_| None,
        );
        assert_eq!(proxy.winget_proxy(), Some("http://127.0.0.1:8080"));
        assert_eq!(proxy.vars["ALL_PROXY"], "socks5h://[::1]:1080");
        assert_eq!(proxy.vars["NO_PROXY"], "localhost,127.0.0.1,::1,local");
        assert_eq!(
            windows_settings("localhost:7890", "", false).proxies.len(),
            2
        );
        assert!(
            windows_settings("user:secret@localhost:7890", "", false)
                .proxies
                .is_empty()
        );
    }

    #[test]
    fn respects_shell_and_never_logs_proxy_credentials() {
        let proxy = Proxy::resolve(Some(mac_settings(SETTINGS)), |k| match k {
            "HTTPS_PROXY" => Some("http://user:secret@localhost:3128".into()),
            "no_proxy" => Some("internal".into()),
            _ => None,
        });
        assert!(!proxy.status.contains("secret"));
        assert!(proxy.winget_proxy().is_none());
        assert_eq!(proxy.vars["NO_PROXY"], "internal");
        assert!(proxy.vars["https_proxy"].ends_with(":3128"));
        assert!(!proxy.vars.contains_key("ALL_PROXY"));
        let disabled = Proxy::resolve(Some(mac_settings("HTTPEnable : 0")), |_| None);
        assert!(disabled.vars.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires an active local HTTP proxy and reaches the Homebrew registry"]
    fn registry_connection_uses_system_proxy() {
        let proxy = Proxy::detect();
        let url = &proxy.vars["https_proxy"];
        let port = url.rsplit_once(':').unwrap().1;
        let result = std::process::Command::new("/usr/bin/curl")
            .envs(&proxy.vars)
            .args([
                "-q",
                "-sS",
                "--max-time",
                "10",
                "-o",
                "/dev/null",
                "-w",
                "%{remote_port} %{http_connect}",
                "https://ghcr.io/v2/",
            ])
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            format!("{port} 200")
        );
    }
}
