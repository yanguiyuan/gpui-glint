//! Open-source app store catalogs: Homebrew JSON API cache, curated apps, and custom JSON feeds.
use crate::proxy::Proxy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BREW_CASK_API: &str = "https://formulae.brew.sh/api/cask.json";
const BREW_FORMULA_API: &str = "https://formulae.brew.sh/api/formula.json";
const BREW_ANALYTICS_CASK_API: &str =
    "https://formulae.brew.sh/api/analytics/cask-install/30d.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum StoreCategory {
    Popular,
    DevTools,
    Browsers,
    Productivity,
    Media,
    Communication,
    Utilities,
    AllCasks,
    AllFormulae,
    CustomFeeds,
}

impl StoreCategory {
    pub const ALL: &'static [StoreCategory] = &[
        Self::Popular,
        Self::DevTools,
        Self::Browsers,
        Self::Productivity,
        Self::Media,
        Self::Communication,
        Self::Utilities,
        Self::AllCasks,
        Self::AllFormulae,
        Self::CustomFeeds,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Popular => "热门排行",
            Self::DevTools => "开发工具",
            Self::Browsers => "浏览器",
            Self::Productivity => "效率工具",
            Self::Media => "媒体与创作",
            Self::Communication => "通讯协作",
            Self::Utilities => "系统与网络",
            Self::AllCasks => "全部 Cask",
            Self::AllFormulae => "全部 Formula",
            Self::CustomFeeds => "自定义源",
        }
    }

    fn from_tag(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "popular" | "hot" => Self::Popular,
            "dev" | "devtools" | "development" | "developer" => Self::DevTools,
            "browser" | "browsers" => Self::Browsers,
            "productivity" | "office" | "notes" => Self::Productivity,
            "media" | "design" | "video" | "audio" => Self::Media,
            "communication" | "chat" | "social" => Self::Communication,
            "utilities" | "utility" | "system" | "network" => Self::Utilities,
            "cask" | "casks" => Self::AllCasks,
            "formula" | "formulae" | "cli" => Self::AllFormulae,
            _ => Self::CustomFeeds,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoreEntry {
    pub id: String,
    pub name: String,
    pub token: String,
    pub description: String,
    pub homepage: Option<String>,
    pub version: Option<String>,
    pub category: StoreCategory,
    pub rank: Option<u32>,
    pub install_count: Option<u64>,
    pub source_label: String,
    pub cask: Option<String>,
    pub formula: Option<String>,
    pub winget: Option<String>,
    pub scoop: Option<String>,
    pub flatpak: Option<String>,
    pub mise: Option<String>,
    pub mas_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct StoreCatalog {
    #[serde(default)]
    pub casks: Vec<StoreEntry>,
    #[serde(default)]
    pub formulae: Vec<StoreEntry>,
    #[serde(default)]
    pub updated_at: Option<u64>,
}

impl StoreCatalog {
    pub fn total_count(&self) -> usize {
        self.casks.len() + self.formulae.len()
    }

    pub fn is_empty(&self) -> bool {
        self.casks.is_empty() && self.formulae.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CustomFeed {
    pub id: String,
    pub name: String,
    pub url: String,
    pub description: Option<String>,
    #[serde(default)]
    pub entries: Vec<StoreEntry>,
    pub updated_at: Option<u64>,
    pub last_error: Option<String>,
}

pub(crate) const CUSTOM_FEED_TEMPLATE: &str = r#"{
  "name": "我的开源软件清单",
  "description": "团队或个人常用应用订阅源",
  "apps": [
    {
      "id": "zed",
      "name": "Zed",
      "description": "高性能多人协作代码编辑器",
      "category": "devtools",
      "homepage": "https://zed.dev",
      "cask": "zed",
      "winget": "ZedIndustries.Zed",
      "flatpak": "dev.zed.Zed"
    }
  ]
}"#;

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn format_timestamp(ts: Option<u64>) -> String {
    let Some(ts) = ts else {
        return "尚未同步".into();
    };
    let now = now_unix_secs();
    let diff = now.saturating_sub(ts);
    if diff < 60 {
        "刚刚".into()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{} 小时前", diff / 3600)
    } else {
        format!("{} 天前", diff / 86400)
    }
}

fn cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(local).join("glint/app-store"));
    }
    gpui_glint::paths::home_dir().map(|h| h.join(".cache/glint/app-store"))
}

fn catalog_cache_path() -> Option<PathBuf> {
    cache_dir().map(|d| d.join("homebrew-index.json"))
}

fn feeds_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("glint/app-feeds.json"));
    }
    gpui_glint::paths::home_dir().map(|h| h.join(".config/glint/app-feeds.json"))
}

pub(crate) fn load_cached_catalog() -> Option<StoreCatalog> {
    let path = catalog_cache_path()?;
    let content = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<StoreCatalog>(&content).ok()
}

pub(crate) fn save_cached_catalog(catalog: &StoreCatalog) -> Result<(), String> {
    let path = catalog_cache_path().ok_or("无法定位缓存目录")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(catalog).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

pub(crate) fn clear_cached_catalog() -> Result<(), String> {
    let Some(path) = catalog_cache_path() else {
        return Ok(());
    };
    if path.exists() {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn load_custom_feeds() -> Vec<CustomFeed> {
    let Some(path) = feeds_config_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CustomFeed>>(&content).unwrap_or_default()
}

pub(crate) fn save_custom_feeds(feeds: &[CustomFeed]) -> Result<(), String> {
    let path = feeds_config_path().ok_or("无法定位配置目录")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(feeds).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn build_http_client(proxy: &Proxy) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent("glint-app/0.1");
    if let Some(url) = proxy.vars.get("HTTP_PROXY").filter(|s| !s.is_empty())
        && let Ok(p) = reqwest::Proxy::http(url)
    {
        builder = builder.proxy(p);
    }
    if let Some(url) = proxy.vars.get("HTTPS_PROXY").filter(|s| !s.is_empty())
        && let Ok(p) = reqwest::Proxy::https(url)
    {
        builder = builder.proxy(p);
    }
    if let Some(url) = proxy.vars.get("ALL_PROXY").filter(|s| !s.is_empty())
        && let Ok(p) = reqwest::Proxy::all(url)
    {
        builder = builder.proxy(p);
    }
    builder.build().map_err(|e| e.to_string())
}

pub(crate) fn parse_homebrew_analytics_json(json: &str) -> HashMap<String, (u32, u64)> {
    #[derive(Deserialize)]
    struct Analytics {
        #[serde(default)]
        items: Vec<AnalyticsItem>,
    }
    #[derive(Deserialize)]
    struct AnalyticsItem {
        number: u32,
        cask: String,
        count: String,
    }
    let mut map = HashMap::new();
    let Ok(parsed) = serde_json::from_str::<Analytics>(json) else {
        return map;
    };
    for item in parsed.items {
        let count = item.count.replace(',', "").parse::<u64>().unwrap_or(0);
        map.insert(item.cask, (item.number, count));
    }
    map
}

pub(crate) fn parse_homebrew_casks_json(
    json: &str,
    ranks: &HashMap<String, (u32, u64)>,
) -> Result<Vec<StoreEntry>, String> {
    #[derive(Deserialize)]
    struct BrewCaskApi {
        token: String,
        #[serde(default)]
        name: Vec<String>,
        desc: Option<String>,
        homepage: Option<String>,
        version: Option<String>,
        #[serde(default)]
        deprecated: bool,
        #[serde(default)]
        disabled: bool,
    }
    let items: Vec<BrewCaskApi> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut entries: Vec<StoreEntry> = items
        .into_iter()
        .filter(|c| !c.disabled && !c.deprecated)
        .map(|c| {
            let display = c
                .name
                .into_iter()
                .find(|n| !n.is_empty())
                .unwrap_or_else(|| c.token.clone());
            let (rank, install_count) = ranks
                .get(&c.token)
                .copied()
                .map(|(r, cnt)| (Some(r), Some(cnt)))
                .unwrap_or((None, None));
            StoreEntry {
                id: format!("brew-cask:{}", c.token),
                name: display,
                token: c.token.clone(),
                description: c.desc.unwrap_or_default(),
                homepage: c.homepage,
                version: c.version.filter(|v| !v.is_empty()),
                category: StoreCategory::AllCasks,
                rank,
                install_count,
                source_label: "Homebrew Cask".into(),
                cask: Some(c.token),
                formula: None,
                winget: None,
                scoop: None,
                flatpak: None,
                mise: None,
                mas_id: None,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        a.rank
            .unwrap_or(u32::MAX)
            .cmp(&b.rank.unwrap_or(u32::MAX))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    Ok(entries)
}

pub(crate) fn parse_homebrew_formulae_json(json: &str) -> Result<Vec<StoreEntry>, String> {
    #[derive(Deserialize)]
    struct BrewFormulaApi {
        name: String,
        desc: Option<String>,
        homepage: Option<String>,
        versions: Option<FormulaVersions>,
        #[serde(default)]
        deprecated: bool,
        #[serde(default)]
        disabled: bool,
    }
    #[derive(Deserialize)]
    struct FormulaVersions {
        stable: Option<String>,
    }
    let items: Vec<BrewFormulaApi> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(items
        .into_iter()
        .filter(|f| !f.disabled && !f.deprecated)
        .map(|f| StoreEntry {
            id: format!("brew-formula:{}", f.name),
            name: f.name.clone(),
            token: f.name.clone(),
            description: f.desc.unwrap_or_default(),
            homepage: f.homepage,
            version: f.versions.and_then(|v| v.stable),
            category: StoreCategory::AllFormulae,
            rank: None,
            install_count: None,
            source_label: "Homebrew Formula".into(),
            cask: None,
            formula: Some(f.name),
            winget: None,
            scoop: None,
            flatpak: None,
            mise: None,
            mas_id: None,
        })
        .collect())
}

pub(crate) fn sync_homebrew_catalog(proxy: &Proxy) -> Result<StoreCatalog, String> {
    let client = build_http_client(proxy)?;
    let (casks_res, formulae_res, analytics_res) = std::thread::scope(|s| {
        let c = s.spawn(|| {
            client
                .get(BREW_CASK_API)
                .send()
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .text()
                .map_err(|e| e.to_string())
        });
        let f = s.spawn(|| {
            client
                .get(BREW_FORMULA_API)
                .send()
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .text()
                .map_err(|e| e.to_string())
        });
        let a = s.spawn(|| {
            client
                .get(BREW_ANALYTICS_CASK_API)
                .send()
                .ok()
                .and_then(|r| r.error_for_status().ok())
                .and_then(|r| r.text().ok())
        });
        (
            c.join().map_err(|_| "Cask 同步线程异常".to_string()),
            f.join().map_err(|_| "Formula 同步线程异常".to_string()),
            a.join().ok().flatten(),
        )
    });
    let ranks = analytics_res
        .as_deref()
        .map(parse_homebrew_analytics_json)
        .unwrap_or_default();
    let casks = parse_homebrew_casks_json(&casks_res??, &ranks)?;
    let formulae = parse_homebrew_formulae_json(&formulae_res??)?;
    let catalog = StoreCatalog {
        casks,
        formulae,
        updated_at: Some(now_unix_secs()),
    };
    let _ = save_cached_catalog(&catalog);
    Ok(catalog)
}

pub(crate) fn parse_custom_feed_json(json: &str, url: &str) -> Result<CustomFeed, String> {
    let val: serde_json::Value = serde_json::from_str(json.trim()).map_err(|e| e.to_string())?;
    let (name, description, items) = if let Some(arr) = val.as_array() {
        let fallback_name = url
            .rsplit_once('/')
            .map(|(_, s)| s.trim_end_matches(".json"))
            .filter(|s| !s.is_empty())
            .unwrap_or("自定义订阅源")
            .to_string();
        (fallback_name, None, arr.as_slice())
    } else if let Some(obj) = val.as_object() {
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("自定义订阅源")
            .to_string();
        let desc = obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(String::from);
        let arr = obj
            .get("apps")
            .or_else(|| obj.get("entries"))
            .or_else(|| obj.get("items"))
            .and_then(|v| v.as_array())
            .ok_or("JSON 订阅源缺少 apps / entries / items 数组")?;
        (name, desc, arr.as_slice())
    } else {
        return Err("无效的 JSON 订阅源格式".into());
    };

    let mut entries = Vec::new();
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let get_str = |k: &str| {
            obj.get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let token = get_str("token")
            .or_else(|| get_str("id"))
            .or_else(|| get_str("cask"))
            .or_else(|| get_str("formula"))
            .or_else(|| get_str("name"));
        let Some(token) = token else {
            continue;
        };
        let display = match obj.get("name") {
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(serde_json::Value::Array(arr)) => arr
                .iter()
                .find_map(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| token.clone()),
            _ => token.clone(),
        };
        let id = get_str("id").unwrap_or_else(|| format!("feed:{token}"));
        let desc = get_str("description")
            .or_else(|| get_str("desc"))
            .unwrap_or_default();
        let cat = get_str("category")
            .map(|c| StoreCategory::from_tag(&c))
            .unwrap_or(StoreCategory::CustomFeeds);
        let cask = get_str("cask").or_else(|| {
            // Support Homebrew-style array entries that only carry `token`
            (obj.contains_key("token")
                && !obj.contains_key("formula")
                && !obj.contains_key("winget")
                && !obj.contains_key("flatpak"))
            .then(|| token.clone())
        });
        entries.push(StoreEntry {
            id,
            name: display,
            token,
            description: desc,
            homepage: get_str("homepage"),
            version: get_str("version"),
            category: cat,
            rank: None,
            install_count: None,
            source_label: name.clone(),
            cask,
            formula: get_str("formula"),
            winget: get_str("winget"),
            scoop: get_str("scoop"),
            flatpak: get_str("flatpak"),
            mise: get_str("mise"),
            mas_id: get_str("mas_id"),
        });
    }

    Ok(CustomFeed {
        id: url.to_string(),
        name,
        url: url.to_string(),
        description,
        entries,
        updated_at: Some(now_unix_secs()),
        last_error: None,
    })
}

pub(crate) fn fetch_custom_feed(url: &str, proxy: &Proxy) -> Result<CustomFeed, String> {
    let url = url.trim();
    if let Some(file_path) = gpui_glint::paths::strip_file_uri(url) {
        let content = std::fs::read_to_string(file_path.as_ref()).map_err(|e| e.to_string())?;
        return parse_custom_feed_json(&content, url);
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("仅支持 https://、http:// 或 file:// 订阅源地址".into());
    }
    let client = build_http_client(proxy)?;
    let text = client
        .get(url)
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .text()
        .map_err(|e| e.to_string())?;
    parse_custom_feed_json(&text, url)
}

#[allow(clippy::too_many_arguments)]
fn curated(
    id: &str,
    name: &str,
    desc: &str,
    cat: StoreCategory,
    homepage: &str,
    cask: &str,
    winget: &str,
    scoop: &str,
    flatpak: &str,
) -> StoreEntry {
    StoreEntry {
        id: format!("curated:{id}"),
        name: name.into(),
        token: id.into(),
        description: desc.into(),
        homepage: Some(homepage.into()),
        version: None,
        category: cat,
        rank: None,
        install_count: None,
        source_label: "精选开源".into(),
        cask: (!cask.is_empty()).then(|| cask.into()),
        formula: None,
        winget: (!winget.is_empty()).then(|| winget.into()),
        scoop: (!scoop.is_empty()).then(|| scoop.into()),
        flatpak: (!flatpak.is_empty()).then(|| flatpak.into()),
        mise: None,
        mas_id: None,
    }
}

pub(crate) fn curated_entries() -> Vec<StoreEntry> {
    vec![
        // DevTools
        curated("visual-studio-code", "Visual Studio Code", "开源可扩展的轻量级代码编辑器", StoreCategory::DevTools, "https://code.visualstudio.com", "visual-studio-code", "Microsoft.VisualStudioCode", "vscode", "com.visualstudio.code"),
        curated("zed", "Zed", "Rust 编写的高性能协作代码编辑器", StoreCategory::DevTools, "https://zed.dev", "zed", "ZedIndustries.Zed", "", "dev.zed.Zed"),
        curated("ghostty", "Ghostty", "原生 GPU 加速的现代终端模拟器", StoreCategory::DevTools, "https://ghostty.org", "ghostty", "", "", ""),
        curated("wezterm", "WezTerm", "跨平台 GPU 加速与 Lua 可配置终端", StoreCategory::DevTools, "https://wezfurlong.org/wezterm", "wezterm", "wez.wezterm", "wezterm", "org.wezfurlong.wezterm"),
        curated("alacritty", "Alacritty", "极简极速的跨平台 OpenGL 终端", StoreCategory::DevTools, "https://alacritty.org", "alacritty", "Alacritty.Alacritty", "alacritty", ""),
        curated("orbstack", "OrbStack", "macOS 上轻量高速的 Docker 与 Linux 容器运行环境", StoreCategory::DevTools, "https://orbstack.dev", "orbstack", "", "", ""),
        curated("podman-desktop", "Podman Desktop", "开源容器与 Kubernetes 桌面管理台", StoreCategory::DevTools, "https://podman-desktop.io", "podman-desktop", "RedHat.Podman-Desktop", "podman-desktop", "io.podman_desktop.PodmanDesktop"),
        curated("bruno", "Bruno", "离线优先、Git 友好的开源 API 调试工具", StoreCategory::DevTools, "https://www.usebruno.com", "bruno", "Bruno.Bruno", "bruno", "com.usebruno.Bruno"),
        curated("dbeaver-community", "DBeaver Community", "支持几乎所有数据库的开源桌面客户端", StoreCategory::DevTools, "https://dbeaver.io", "dbeaver-community", "dbeaver.dbeaver", "dbeaver", "io.dbeaver.DBeaverCommunity"),
        curated("devtoys", "DevToys", "离线开发者瑞士军刀（编解码/格式化/正则）", StoreCategory::DevTools, "https://devtoys.app", "devtoys", "veler.DevToys", "devtoys", ""),
        // Browsers
        curated("firefox", "Firefox", "Mozilla 开源注重隐私的跨平台浏览器", StoreCategory::Browsers, "https://www.mozilla.org/firefox", "firefox", "Mozilla.Firefox", "firefox", "org.mozilla.firefox"),
        curated("zen", "Zen Browser", "基于 Firefox 的现代垂直标签页开源浏览器", StoreCategory::Browsers, "https://zen-browser.app", "zen", "Zen-Team.Zen-Browser", "zen-browser", "app.zen_browser.zen"),
        curated("brave-browser", "Brave", "内置广告拦截的开源隐私浏览器", StoreCategory::Browsers, "https://brave.com", "brave-browser", "Brave.Brave", "brave", "com.brave.Browser"),
        curated("chromium", "Chromium", "Chrome 上游开源浏览器核心", StoreCategory::Browsers, "https://www.chromium.org", "chromium", "Hibbiki.Chromium", "chromium", "org.chromium.Chromium"),
        curated("tor-browser", "Tor Browser", "支持洋葱路由匿名的安全浏览器", StoreCategory::Browsers, "https://www.torproject.org", "tor-browser", "TorProject.TorBrowser", "tor-browser", "org.torproject.torbrowser-launcher"),
        // Productivity
        curated("obsidian", "Obsidian", "本地 Markdown 双向链接知识库", StoreCategory::Productivity, "https://obsidian.md", "obsidian", "Obsidian.Obsidian", "obsidian", "md.obsidian.Obsidian"),
        curated("logseq", "Logseq", "隐私优先的开源大纲与双链笔记", StoreCategory::Productivity, "https://logseq.com", "logseq", "Logseq.Logseq", "logseq", "com.logseq.Logseq"),
        curated("localsend", "LocalSend", "跨平台局域网点对点无损传文件工具", StoreCategory::Productivity, "https://localsend.org", "localsend", "LocalSend.LocalSend", "localsend", "org.localsend.localsend_app"),
        curated("raycast", "Raycast", "高效可扩展的 macOS 启动器与工作流工具", StoreCategory::Productivity, "https://www.raycast.com", "raycast", "", "", ""),
        curated("rectangle", "Rectangle", "macOS 开源快捷键窗口分屏工具", StoreCategory::Productivity, "https://rectangleapp.com", "rectangle", "", "", ""),
        curated("alt-tab", "AltTab", "将 Windows 风格 Alt-Tab 窗口切换带到 macOS", StoreCategory::Productivity, "https://alt-tab-macos.netlify.app", "alt-tab", "", "", ""),
        curated("maccy", "Maccy", "轻量开源的 macOS 剪贴板历史管理器", StoreCategory::Productivity, "https://maccy.app", "maccy", "", "", ""),
        curated("aerospace", "AeroSpace", "macOS 平铺式窗口管理器（类 i3）", StoreCategory::Productivity, "https://github.com/nikitabobko/AeroSpace", "aerospace", "", "", ""),
        curated("bitwarden", "Bitwarden", "开源跨平台端到端加密密码管理器", StoreCategory::Productivity, "https://bitwarden.com", "bitwarden", "Bitwarden.Bitwarden", "bitwarden", "com.bitwarden.desktop"),
        curated("keepassxc", "KeePassXC", "完全本地离线的开源密码库", StoreCategory::Productivity, "https://keepassxc.org", "keepassxc", "KeePassXCTeam.KeePassXC", "keepassxc", "org.keepassxc.KeePassXC"),
        curated("stats", "Stats", "开源 macOS 菜单栏系统资源监控工具", StoreCategory::Productivity, "https://github.com/exelban/stats", "stats", "", "", ""),
        // Media
        curated("vlc", "VLC", "万能开源跨平台音视频播放器", StoreCategory::Media, "https://www.videolan.org/vlc", "vlc", "VideoLAN.VLC", "vlc", "org.videolan.VLC"),
        curated("iina", "IINA", "基于 mpv 的现代开源 macOS 媒体播放器", StoreCategory::Media, "https://iina.io", "iina", "", "", ""),
        curated("obs", "OBS Studio", "开源录屏与实时推流直播工具", StoreCategory::Media, "https://obsproject.com", "obs", "OBSProject.OBSStudio", "obs-studio", "com.obsproject.Studio"),
        curated("blender", "Blender", "开源专业 3D 建模、动画与渲染套件", StoreCategory::Media, "https://www.blender.org", "blender", "BlenderFoundation.Blender", "blender", "org.blender.Blender"),
        curated("gimp", "GIMP", "开源位图图像编辑与修图工具", StoreCategory::Media, "https://www.gimp.org", "gimp", "GIMP.GIMP.3", "gimp", "org.gimp.GIMP"),
        curated("inkscape", "Inkscape", "开源专业 SVG 矢量图形编辑器", StoreCategory::Media, "https://inkscape.org", "inkscape", "Inkscape.Inkscape", "inkscape", "org.inkscape.Inkscape"),
        curated("handbrake", "HandBrake", "开源跨平台视频转码压缩工具", StoreCategory::Media, "https://handbrake.fr", "handbrake", "HandBrake.HandBrake", "handbrake", "fr.handbrake.ghb"),
        curated("audacity", "Audacity", "开源多轨音频录制与编辑软件", StoreCategory::Media, "https://www.audacityteam.org", "audacity", "Audacity.Audacity", "audacity", "org.audacityteam.Audacity"),
        // Communication
        curated("telegram", "Telegram", "高速跨平台云端即时通讯客户端", StoreCategory::Communication, "https://desktop.telegram.org", "telegram", "Telegram.TelegramDesktop", "telegram", "org.telegram.desktop"),
        curated("discord", "Discord", "语音、社区与开发团队协作平台", StoreCategory::Communication, "https://discord.com", "discord", "Discord.Discord", "discord", "com.discordapp.Discord"),
        curated("signal", "Signal", "端到端加密的开源安全通讯工具", StoreCategory::Communication, "https://signal.org", "signal", "OpenWhisperSystems.Signal", "signal", "org.signal.Signal"),
        curated("element", "Element", "基于 Matrix 协议的去中心化协作客户端", StoreCategory::Communication, "https://element.io", "element", "Element.Element", "element", "im.riot.Riot"),
        curated("thunderbird", "Thunderbird", "Mozilla 开源跨平台邮件与日历客户端", StoreCategory::Communication, "https://www.thunderbird.net", "thunderbird", "Mozilla.Thunderbird", "thunderbird", "org.mozilla.Thunderbird"),
        // Utilities
        curated("tailscale", "Tailscale", "零配置 WireGuard 组网与内网穿透客户端", StoreCategory::Utilities, "https://tailscale.com", "tailscale", "tailscale.tailscale", "tailscale", ""),
        curated("wireshark", "Wireshark", "开源网络协议抓包与流量分析器", StoreCategory::Utilities, "https://www.wireshark.org", "wireshark", "WiresharkFoundation.Wireshark", "wireshark", "org.wireshark.Wireshark"),
        curated("netnewswire", "NetNewsWire", "免费开源的 macOS 原生 RSS 阅读器", StoreCategory::Utilities, "https://netnewswire.com", "netnewswire", "", "", ""),
        curated("keka", "Keka", "好用的开源 macOS 解压缩工具", StoreCategory::Utilities, "https://www.keka.io", "keka", "", "", ""),
        curated("pearcleaner", "Pearcleaner", "轻量开源的 macOS 应用卸载与残留清理工具", StoreCategory::Utilities, "https://github.com/alienator88/Pearcleaner", "pearcleaner", "", "", ""),
        curated("latest", "Latest", "开源 macOS 应用更新检查工具", StoreCategory::Utilities, "https://max.codes/latest", "latest", "", "", ""),
        curated("monitorcontrol", "MonitorControl", "通过菜单栏控制外接显示器亮度与音量", StoreCategory::Utilities, "https://github.com/MonitorControl/MonitorControl", "monitorcontrol", "", "", ""),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_homebrew_analytics_casks_and_formulae() {
        let analytics = r#"{"items":[
            {"number":1,"cask":"visual-studio-code","count":"95,432"},
            {"number":2,"cask":"iterm2","count":"70,100"}
        ]}"#;
        let ranks = parse_homebrew_analytics_json(analytics);
        assert_eq!(ranks.get("visual-studio-code"), Some(&(1, 95432)));

        let casks_json = r#"[
            {"token":"iterm2","name":["iTerm2"],"desc":"Terminal emulator","homepage":"https://iterm2.com","version":"3.5.10","deprecated":false,"disabled":false},
            {"token":"visual-studio-code","name":["VS Code"],"desc":"Code editor","version":"1.96.0"},
            {"token":"old-app","name":["Old"],"disabled":true}
        ]"#;
        let casks = parse_homebrew_casks_json(casks_json, &ranks).unwrap();
        assert_eq!(casks.len(), 2);
        // Sorted by analytics rank!
        assert_eq!(casks[0].token, "visual-studio-code");
        assert_eq!(casks[0].rank, Some(1));
        assert_eq!(casks[0].install_count, Some(95432));
        assert_eq!(casks[1].token, "iterm2");

        let formulae_json = r#"[
            {"name":"ripgrep","desc":"Search tool","homepage":"https://github.com/BurntSushi/ripgrep","versions":{"stable":"14.1.1"}},
            {"name":"dead-formula","deprecated":true}
        ]"#;
        let formulae = parse_homebrew_formulae_json(formulae_json).unwrap();
        assert_eq!(formulae.len(), 1);
        assert_eq!(formulae[0].version.as_deref(), Some("14.1.1"));
        assert_eq!(formulae[0].formula.as_deref(), Some("ripgrep"));
    }

    #[test]
    fn parses_custom_feed_schemas() {
        let native = parse_custom_feed_json(CUSTOM_FEED_TEMPLATE, "https://example.com/feed.json").unwrap();
        assert_eq!(native.name, "我的开源软件清单");
        assert_eq!(native.entries.len(), 1);
        assert_eq!(native.entries[0].category, StoreCategory::DevTools);
        assert_eq!(native.entries[0].cask.as_deref(), Some("zed"));

        let bare = parse_custom_feed_json(
            r#"[{"token":"ghostty","name":["Ghostty"],"desc":"Terminal","version":"1.1.0"}]"#,
            "https://example.com/apps.json",
        )
        .unwrap();
        assert_eq!(bare.name, "apps");
        assert_eq!(bare.entries.len(), 1);
        assert_eq!(bare.entries[0].cask.as_deref(), Some("ghostty"));
        assert_eq!(bare.entries[0].name, "Ghostty");
    }
}
