//! Structured preview UI for `web_search` tool results with cached website favicons
//! rendered via `gpui_glint::components::Avatar` / `AvatarGroup`.

use crate::AgentWorkspace;
use crate::tool_ui_shared::{scrollable_container, subtle_badge, success_badge, warning_badge};
use crate::tools::ToolRecord;
use futures_util::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity, div, px, rgb,
};
use gpui_glint::components::{
    Avatar, AvatarGroup, AvatarShape, CollapsePanel, Icon, ScrollbarState,
};
use gpui_glint::theme::ThemePreset;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const MAX_FAVICON_CACHE_ENTRIES: usize = 256;
const MAX_HOST_ICON_ENTRIES: usize = 512;
const MAX_SEEDED_CALL_IDS: usize = 512;
const MAX_FAVICON_BYTES: usize = 512 * 1024;
const MAX_FAVICON_DIMENSION: u32 = 4096;

#[derive(Clone, Debug)]
pub(crate) struct WebSearchItem {
    pub title: String,
    pub url: String,
    pub site_name: String,
    pub site_icon: Option<String>,
    pub date: String,
    pub snippet: String,
    pub authority: Option<i64>,
}

impl WebSearchItem {
    pub(crate) fn site_label(&self) -> String {
        let site = self.site_name.trim();
        if !site.is_empty() {
            return site.to_owned();
        }
        url_host(&self.url).unwrap_or_else(|| "Web".into())
    }

    pub(crate) fn dedup_key(&self) -> String {
        if let Some(icon) = self.site_icon.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return format!("icon:{}", icon.to_ascii_lowercase());
        }
        if let Some(host) = url_host(&self.url) {
            return format!("host:{}", host.to_ascii_lowercase());
        }
        format!("site:{}", self.site_name.trim().to_ascii_lowercase())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedWebSearch {
    pub search_type: String,
    pub query: String,
    pub total: usize,
    pub truncated: bool,
    pub items: Vec<WebSearchItem>,
}

fn url_host(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    Some(
        host.strip_prefix("www.")
            .unwrap_or(host)
            .to_owned(),
    )
}

fn is_http_url(raw: &str) -> bool {
    reqwest::Url::parse(raw.trim())
        .ok()
        .is_some_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn origin_favicon_url(page_url: &str) -> Option<String> {
    let url = reqwest::Url::parse(page_url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none_or(|h| h.trim().is_empty())
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let scheme = url.scheme();
    Some(match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}/favicon.ico"),
        None => format!("{scheme}://{host}/favicon.ico"),
    })
}

fn resolve_site_icon(raw_icon: Option<&str>, page_url: &str) -> Option<String> {
    if let Some(raw) = raw_icon.map(str::trim).filter(|s| !s.is_empty()) {
        if is_http_url(raw) {
            return Some(raw.to_owned());
        }
        if let Ok(base) = reqwest::Url::parse(page_url.trim())
            && let Ok(joined) = base.join(raw)
            && matches!(joined.scheme(), "http" | "https")
            && joined.host_str().is_some()
        {
            return Some(joined.to_string());
        }
    }
    origin_favicon_url(page_url)
}

fn host_icon_map() -> &'static Mutex<HashMap<String, String>> {
    static MAP: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn parent_host(host: &str) -> Option<&str> {
    let (_, rest) = host.split_once('.')?;
    rest.contains('.').then_some(rest)
}

fn record_host_icon(page_url: &str, icon_url: &str) {
    let Some(host) = url_host(page_url) else {
        return;
    };
    if !is_http_url(icon_url) {
        return;
    }
    let key = host.to_ascii_lowercase();
    if let Ok(mut map) = host_icon_map().lock() {
        if map.len() >= MAX_HOST_ICON_ENTRIES {
            map.clear();
        }
        map.insert(key.clone(), icon_url.to_owned());
        if let Some(parent) = parent_host(&key) {
            map.entry(parent.to_owned())
                .or_insert_with(|| icon_url.to_owned());
        }
    }
}

fn icon_url_for_page(page_url: &str) -> Option<String> {
    if let Some(host) = url_host(page_url) {
        let key = host.to_ascii_lowercase();
        if let Ok(map) = host_icon_map().lock() {
            if let Some(icon) = map.get(&key) {
                return Some(icon.clone());
            }
            if let Some(parent) = parent_host(&key)
                && let Some(icon) = map.get(parent)
            {
                return Some(icon.clone());
            }
        }
    }
    origin_favicon_url(page_url)
}

fn seeded_call_ids() -> &'static Mutex<HashSet<String>> {
    static IDS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    IDS.get_or_init(Default::default)
}

pub(crate) fn seed_host_icons_from_tools(tools: &[ToolRecord]) {
    for record in tools {
        if record.call.name == "web_search" && record.success {
            let should_parse = if record.call.id.is_empty() {
                true
            } else if let Ok(mut seen) = seeded_call_ids().lock() {
                if seen.contains(&record.call.id) {
                    false
                } else {
                    if seen.len() >= MAX_SEEDED_CALL_IDS {
                        seen.clear();
                    }
                    seen.insert(record.call.id.clone())
                }
            } else {
                true
            };
            if should_parse {
                let _ = parse_web_search(record);
            }
        }
        if !record.nested_tools.is_empty() {
            seed_host_icons_from_tools(&record.nested_tools);
        }
    }
}

fn single_char_fallback(label: &str) -> String {
    label
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_default()
}

fn truncate_line(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn parse_web_search(record: &ToolRecord) -> Option<ParsedWebSearch> {
    let value: Value = serde_json::from_str(record.result.trim()).ok()?;
    let raw_results = value.get("results")?.as_array()?;
    let search_type = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("text")
        .to_owned();
    let query = value
        .get("query")
        .and_then(Value::as_str)
        .or_else(|| record.call.arguments.get("query").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_owned();
    let total = value
        .get("total")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(raw_results.len());
    let truncated = value
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let items = raw_results
        .iter()
        .map(|item| {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let site_name = item
                .get("site_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let raw_site_icon = item.get("site_icon").and_then(Value::as_str);
            let site_icon = resolve_site_icon(raw_site_icon, &url);
            if raw_site_icon.is_some_and(|s| !s.trim().is_empty())
                && let Some(resolved) = site_icon.as_deref()
            {
                record_host_icon(&url, resolved);
            }
            let date = item
                .get("date")
                .and_then(Value::as_str)
                .map(|d| d.split('T').next().unwrap_or(d).trim().to_owned())
                .unwrap_or_default();
            let snippet = item
                .get("snippet")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let authority = item.get("authority").and_then(Value::as_i64);
            WebSearchItem {
                title,
                url,
                site_name,
                site_icon,
                date,
                snippet,
                authority,
            }
        })
        .collect();

    Some(ParsedWebSearch {
        search_type,
        query,
        total,
        truncated,
        items,
    })
}

pub(crate) fn favicon_urls(parsed: &ParsedWebSearch) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in &parsed.items {
        if let Some(url) = &item.site_icon
            && is_http_url(url)
            && seen.insert(url.clone())
        {
            out.push(url.clone());
        }
    }
    out
}

#[derive(Clone)]
struct DecodedFavicon {
    image: Arc<gpui::Image>,
    render_image: Option<Arc<gpui::RenderImage>>,
}

#[derive(Clone)]
enum FaviconWaiter {
    Panel(WeakEntity<CollapsePanel>),
    Card(WeakEntity<gpui_glint::components::CodeCard>),
}

impl FaviconWaiter {
    fn same_entity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Panel(a), Self::Panel(b)) => a.entity_id() == b.entity_id(),
            (Self::Card(a), Self::Card(b)) => a.entity_id() == b.entity_id(),
            _ => false,
        }
    }

    fn notify(&self, cx: &mut gpui::AsyncApp) {
        match self {
            Self::Panel(panel) => {
                let _ = panel.update(cx, |_, cx| cx.notify());
            }
            Self::Card(card) => {
                let _ = card.update(cx, |_, cx| cx.notify());
            }
        }
    }
}

enum FaviconEntry {
    Loading(Vec<FaviconWaiter>),
    Ready(DecodedFavicon),
    Failed,
}

#[derive(Default)]
struct FaviconCache {
    entries: VecDeque<(String, FaviconEntry)>,
}

impl FaviconCache {
    fn get_ready(&mut self, url: &str) -> Option<DecodedFavicon> {
        let index = self.entries.iter().position(|(key, _)| key == url)?;
        let entry = self.entries.remove(index)?;
        let decoded = match &entry.1 {
            FaviconEntry::Ready(img) => Some(img.clone()),
            FaviconEntry::Loading(_) | FaviconEntry::Failed => None,
        };
        self.entries.push_back(entry);
        decoded
    }

    fn insert(&mut self, url: String, state: FaviconEntry) {
        if let Some(index) = self.entries.iter().position(|(key, _)| key == &url) {
            self.entries.remove(index);
        }
        while self.entries.len() >= MAX_FAVICON_CACHE_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back((url, state));
    }

    fn register_or_wait(&mut self, url: String, waiter: &FaviconWaiter) -> bool {
        if let Some(index) = self.entries.iter().position(|(key, _)| key == &url) {
            if let FaviconEntry::Loading(waiters) = &mut self.entries[index].1 {
                if !waiters.iter().any(|w| w.same_entity(waiter)) {
                    waiters.push(waiter.clone());
                }
            }
            return false;
        }
        self.insert(url, FaviconEntry::Loading(vec![waiter.clone()]));
        true
    }

    fn finish(
        &mut self,
        url: String,
        decoded: Option<DecodedFavicon>,
    ) -> (bool, Vec<FaviconWaiter>) {
        let waiters = if let Some(index) = self.entries.iter().position(|(key, _)| key == &url) {
            let removed = self.entries.remove(index).unwrap();
            match removed.1 {
                FaviconEntry::Loading(waiters) => waiters,
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let has_image = decoded.is_some();
        let state = match decoded {
            Some(img) => FaviconEntry::Ready(img),
            None => FaviconEntry::Failed,
        };
        self.insert(url, state);
        (has_image, waiters)
    }
}

fn favicon_cache() -> &'static Mutex<FaviconCache> {
    static CACHE: OnceLock<Mutex<FaviconCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(crate) fn cached_favicon(url: &str) -> Option<Arc<gpui::Image>> {
    favicon_cache().lock().ok()?.get_ready(url).map(|d| d.image)
}

#[cfg(test)]
pub(crate) fn cache_favicon_for_test(url: String, image: Arc<gpui::Image>) {
    if let Ok(mut cache) = favicon_cache().lock() {
        cache.insert(
            url,
            FaviconEntry::Ready(DecodedFavicon {
                image,
                render_image: None,
            }),
        );
    }
}

fn find_embedded_png(bytes: &[u8]) -> Option<&[u8]> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    bytes
        .windows(PNG_SIG.len())
        .position(|w| w == PNG_SIG)
        .map(|pos| &bytes[pos..])
}

fn decode_favicon_full(bytes: &[u8]) -> Option<DecodedFavicon> {
    if bytes.is_empty() || bytes.len() > MAX_FAVICON_BYTES {
        return None;
    }
    let trimmed = {
        let mut slice = bytes;
        while let Some(&first) = slice.first() {
            if first.is_ascii_whitespace() {
                slice = &slice[1..];
            } else {
                break;
            }
        }
        slice
    };
    let looks_svg = trimmed
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"<svg"))
        || (trimmed
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"<?xml"))
            && std::str::from_utf8(trimmed)
                .ok()
                .is_some_and(|s| s.to_ascii_lowercase().contains("<svg")));
    if looks_svg {
        return Some(DecodedFavicon {
            image: Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Svg,
                bytes.to_vec(),
            )),
            render_image: None,
        });
    }

    let decoded = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.decode().ok())
        .or_else(|| {
            let is_ico = bytes.starts_with(&[0x00, 0x00, 0x01, 0x00])
                || bytes.starts_with(&[0x00, 0x00, 0x02, 0x00]);
            if !is_ico {
                return None;
            }
            image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
                .ok()
                .or_else(|| {
                    let png_slice = find_embedded_png(bytes)?;
                    image::load_from_memory_with_format(png_slice, image::ImageFormat::Png).ok()
                })
        })?;
    let (w, h) = (decoded.width(), decoded.height());
    if w == 0 || h == 0 || w > MAX_FAVICON_DIMENSION || h > MAX_FAVICON_DIMENSION {
        return None;
    }
    let rgba = decoded.to_rgba8();
    let render_on_canvas = |max_dim: u32| -> image::RgbaImage {
        let scale = max_dim as f32 / (w.max(h) as f32);
        let target_w = ((w as f32 * scale).round() as u32).clamp(1, max_dim);
        let target_h = ((h as f32 * scale).round() as u32).clamp(1, max_dim);
        let resized = image::imageops::resize(
            &rgba,
            target_w,
            target_h,
            image::imageops::FilterType::CatmullRom,
        );
        let mut canvas = image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 255, 255, 255]));
        let offset_x = ((32 - target_w) / 2) as i64;
        let offset_y = ((32 - target_h) / 2) as i64;
        image::imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
        canvas
    };
    let avatar_canvas = render_on_canvas(24);
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(avatar_canvas)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    // Inline rounded-square web-link icons fill more of the 32x32 canvas;
    // GPUI RenderImage expects BGRA pixel order.
    let mut bgra = render_on_canvas(30);
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let render_image = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(bgra)]));
    Some(DecodedFavicon {
        image: Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)),
        render_image: Some(render_image),
    })
}

#[cfg(test)]
pub(crate) fn decode_favicon_image(bytes: &[u8]) -> Option<Arc<gpui::Image>> {
    decode_favicon_full(bytes).map(|d| d.image)
}

async fn fetch_one_favicon(
    client: &reqwest::Client,
    url: String,
) -> (String, Option<DecodedFavicon>) {
    let result = async {
        let mut response = client
            .get(&url)
            .header(
                reqwest::header::ACCEPT,
                "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
            )
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > MAX_FAVICON_BYTES {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
        decode_favicon_full(&bytes)
    }
    .await;
    (url, result)
}

fn favicon_http_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(6))
                .redirect(reqwest::redirect::Policy::limited(3))
                .build()
                .ok()
        })
        .as_ref()
}

async fn fetch_favicon_stream(
    urls: Vec<String>,
    tx: async_channel::Sender<(String, Option<DecodedFavicon>)>,
) {
    let Some(client) = favicon_http_client() else {
        for url in urls {
            let _ = tx.send((url, None)).await;
        }
        return;
    };
    let mut stream = futures_util::stream::iter(urls)
        .map(|url| fetch_one_favicon(client, url))
        .buffer_unordered(6);
    while let Some(item) = stream.next().await {
        if tx.send(item).await.is_err() {
            break;
        }
    }
}

fn queue_favicon_urls(urls: Vec<String>, waiter: &FaviconWaiter) -> Vec<String> {
    let mut pending = Vec::new();
    if let Ok(mut cache) = favicon_cache().lock() {
        for url in urls {
            if !is_http_url(&url) {
                continue;
            }
            if cache.register_or_wait(url.clone(), waiter) {
                pending.push(url);
            }
        }
    }
    pending
}

fn start_favicon_stream(
    pending: Vec<String>,
) -> Option<(
    crate::provider::Job<()>,
    async_channel::Receiver<(String, Option<DecodedFavicon>)>,
)> {
    if pending.is_empty() {
        return None;
    }
    let (tx, rx) = async_channel::unbounded();
    let pending_cleanup = pending.clone();
    match crate::provider::Job::start(async move {
        fetch_favicon_stream(pending, tx).await;
        Ok(())
    }) {
        Ok(job) => Some((job, rx)),
        Err(_) => {
            if let Ok(mut cache) = favicon_cache().lock() {
                for url in pending_cleanup {
                    cache.finish(url, None);
                }
            }
            None
        }
    }
}

pub(crate) fn ensure_favicons_loaded(
    urls: Vec<String>,
    panel: WeakEntity<CollapsePanel>,
    cx: &mut Context<AgentWorkspace>,
) {
    let pending = queue_favicon_urls(urls, &FaviconWaiter::Panel(panel));
    let Some((job, rx)) = start_favicon_stream(pending) else {
        return;
    };
    cx.spawn(async move |_, cx| {
        // Keep the abort-on-drop Job handle alive until all icons finish streaming.
        let _job = job;
        while let Ok((url, decoded)) = rx.recv().await {
            let outcome = favicon_cache()
                .lock()
                .ok()
                .map(|mut cache| cache.finish(url, decoded));
            if let Some((has_image, waiters)) = outcome
                && has_image
            {
                for waiter in waiters {
                    waiter.notify(cx);
                }
            }
        }
    })
    .detach();
}

pub(crate) fn install_web_link_icon_resolver() {
    gpui_glint::components::set_web_link_icon_resolver(Arc::new(
        |page_url, card, cx: &mut gpui::App| {
            let icon_url = icon_url_for_page(page_url)?;
            if let Some(decoded) = favicon_cache().lock().ok().and_then(|mut c| c.get_ready(&icon_url))
            {
                return decoded.render_image;
            }
            let pending = queue_favicon_urls(vec![icon_url], &FaviconWaiter::Card(card));
            if let Some((job, rx)) = start_favicon_stream(pending) {
                cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                    let _job = job;
                    while let Ok((url, decoded)) = rx.recv().await {
                        let outcome = favicon_cache()
                            .lock()
                            .ok()
                            .map(|mut cache| cache.finish(url, decoded));
                        if let Some((has_image, waiters)) = outcome
                            && has_image
                        {
                            for waiter in waiters {
                                waiter.notify(cx);
                            }
                        }
                    }
                })
                .detach();
            }
            None
        },
    ));
}

pub(crate) fn build_site_avatar(item: &WebSearchItem, size: f32, theme: ThemePreset) -> Avatar {
    let p = theme.palette();
    let label = item.site_label();
    let fallback = single_char_fallback(&label);
    let mut avatar = Avatar::new(label)
        .text(fallback)
        .size(size)
        .shape(AvatarShape::Circle)
        .theme(theme)
        .colors(p.surface_subtle, p.text_muted);
    if let Some(image) = item.site_icon.as_deref().and_then(cached_favicon) {
        avatar = avatar.image(image);
    }
    avatar
}

pub(crate) fn render_site_avatar_group(
    items: &[WebSearchItem],
    size: f32,
    max_visible: usize,
    ring_color: u32,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let mut seen = HashSet::new();
    let mut avatars = Vec::new();
    for item in items {
        if seen.insert(item.dedup_key()) {
            avatars.push(build_site_avatar(item, size, theme));
        }
    }
    if avatars.is_empty() {
        return None;
    }
    let overlap = (size * 0.28).round();
    let group = AvatarGroup::new(avatars)
        .size(size)
        .overlap(overlap)
        .max_visible(max_visible)
        .ring_color(ring_color)
        .theme(theme);
    Some(
        div()
            .debug_selector(|| "web-search-avatar-group".into())
            .flex_shrink_0()
            .child(group)
            .into_any_element(),
    )
}

pub(super) fn render_web_search_tool_preview(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let parsed = parse_web_search(record)?;
    let p = theme.palette();
    let image_mode = matches!(parsed.search_type.as_str(), "text_to_image" | "image_to_image");
    let heading = if image_mode {
        "联网搜图"
    } else {
        "联网搜索"
    };
    let title = if parsed.query.is_empty() {
        heading.to_owned()
    } else {
        format!("{heading} · \"{}\"", truncate_line(&parsed.query, 48))
    };

    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .min_w_0()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(Icon::Globe.render(13.).text_color(rgb(p.text_muted)))
                .child(div().min_w_0().truncate().child(title)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .when_some(
                    render_site_avatar_group(&parsed.items, 20., 8, p.surface, theme),
                    |row, group| row.child(group),
                )
                .child(subtle_badge(format!("共 {} 条", parsed.total), theme))
                .when(parsed.truncated, |row| {
                    row.child(warning_badge("正文已截断", theme))
                }),
        );

    if parsed.items.is_empty() {
        return Some(
            div()
                .debug_selector(|| "web-search-tool-preview".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(
                    div()
                        .py_2()
                        .px_3()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("未找到匹配的搜索结果。"),
                )
                .into_any_element(),
        );
    }

    let mut list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .py(px(2.));
    for (idx, item) in parsed.items.iter().enumerate() {
        let open_url = item.url.clone();
        let display_title = if item.title.is_empty() {
            item.url.clone()
        } else {
            item.title.clone()
        };
        let site_label = item.site_label();
        let snippet = (!item.snippet.is_empty()).then(|| truncate_line(&item.snippet, 220));
        let display_url = (!item.url.is_empty()).then(|| truncate_line(&item.url, 120));
        let is_authoritative = item.authority.is_some_and(|score| score >= 3);
        let row_bg_hover = p.surface_subtle;

        list = list.child(
            div()
                .id(SharedString::from(format!("web-search-item-{idx}")))
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .px_2p5()
                .py_2()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(row_bg_hover)))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if !open_url.is_empty() {
                        cx.open_url(&open_url);
                    }
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(build_site_avatar(item, 18., theme))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(site_label),
                        )
                        .when(!item.date.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(item.date.clone()),
                            )
                        })
                        .when(is_authoritative, |row| {
                            row.child(success_badge("权威", theme))
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("#{}", idx + 1)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(19.))
                        .text_color(rgb(p.text))
                        .child(display_title),
                )
                .when_some(snippet, |col, text| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(p.text_muted))
                            .child(text),
                    )
                })
                .when_some(display_url, |col, text| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(text),
                    )
                }),
        );
    }

    // Put subtle header spacing cleanly above the scrollable list.
    header = header.pb_1();

    Some(
        div()
            .debug_selector(|| "web-search-tool-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(header)
            .child(scrollable_container(
                "web-search-results",
                "web-search-scrollbar",
                340.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolCall;
    use gpui::{Render, Window, size};

    fn sample_record() -> ToolRecord {
        ToolRecord {
            call: ToolCall {
                id: "ws-ui-1".into(),
                name: "web_search".into(),
                arguments: serde_json::json!({"query": "top world news"}),
            },
            result: serde_json::json!({
                "type": "text",
                "query": "top world news",
                "total": 3,
                "truncated": false,
                "results": [
                    {
                        "title": "Story 1",
                        "url": "https://a.example.com/1",
                        "site_name": "Example A",
                        "site_icon": "https://a.example.com/favicon.ico",
                        "date": "2026-12-30T08:00:00+08:00",
                        "authority": 3,
                        "snippet": "Summary one"
                    },
                    {
                        "title": "Story 2",
                        "url": "https://a.example.com/2",
                        "site_name": "Example A",
                        "site_icon": "https://a.example.com/favicon.ico",
                        "snippet": "Summary two"
                    },
                    {
                        "title": "Story 3",
                        "url": "https://www.b.example.org/3",
                        "snippet": "Summary three"
                    }
                ]
            })
            .to_string(),
            success: true,
            elapsed_ms: 120,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        }
    }

    #[test]
    fn parse_and_favicon_urls_deduplicate_icons_and_hosts() {
        let parsed = parse_web_search(&sample_record()).unwrap();
        assert_eq!(parsed.query, "top world news");
        assert_eq!(parsed.total, 3);
        assert_eq!(parsed.items.len(), 3);
        assert_eq!(parsed.items[2].site_label(), "b.example.org");
        assert_eq!(
            favicon_urls(&parsed),
            vec![
                "https://a.example.com/favicon.ico".to_owned(),
                "https://www.b.example.org/favicon.ico".to_owned(),
            ]
        );
        assert_eq!(
            resolve_site_icon(Some("/assets/icon.png"), "https://doc.example.com/a/b"),
            Some("https://doc.example.com/assets/icon.png".to_owned())
        );
        assert_eq!(single_char_fallback("光明网"), "光");
        assert_eq!(single_char_fallback("xinhua"), "X");
    }

    #[test]
    fn decode_favicon_supports_png_ico_svg_and_rejects_invalid_or_oversized() {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x20, 0x80, 0xff, 0xff]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let decoded_png = decode_favicon_image(&png).unwrap();
        assert_eq!(decoded_png.format(), gpui::ImageFormat::Png);
        let badge = image::load_from_memory(&decoded_png.bytes).unwrap();
        assert_eq!((badge.width(), badge.height()), (32, 32));

        let mut ico = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut ico), image::ImageFormat::Ico)
            .unwrap();
        let decoded_ico = decode_favicon_image(&ico).unwrap();
        assert_eq!(decoded_ico.format(), gpui::ImageFormat::Png);

        // Synthetic ICO container with an embedded PNG payload (common on modern sites).
        let mut embedded_ico = vec![0x00, 0x00, 0x01, 0x00, 0x01, 0x00];
        embedded_ico.extend_from_slice(&png);
        let decoded_embedded = decode_favicon_image(&embedded_ico).unwrap();
        assert_eq!(decoded_embedded.format(), gpui::ImageFormat::Png);

        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"></svg>"#;
        let decoded_svg = decode_favicon_image(svg).unwrap();
        assert_eq!(decoded_svg.format(), gpui::ImageFormat::Svg);

        assert!(decode_favicon_image(b"not an image").is_none());
        assert!(decode_favicon_image(&vec![0u8; MAX_FAVICON_BYTES + 1]).is_none());
    }

    #[gpui::test]
    fn preview_renders_avatar_group_before_and_after_favicon_cache_fill(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview {
            record: ToolRecord,
            scroll: ScrollHandle,
            scrollbar: ScrollbarState,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(640.)).h(px(480.)).child(
                    render_web_search_tool_preview(
                        &self.record,
                        &self.scroll,
                        &self.scrollbar,
                        ThemePreset::Moonstone,
                    )
                    .unwrap(),
                )
            }
        }
        let record = sample_record();
        let (view, window) = cx.add_window_view(|_, _| Preview {
            record,
            scroll: ScrollHandle::new(),
            scrollbar: ScrollbarState::default(),
        });
        window.simulate_resize(size(px(800.), px(600.)));
        window.run_until_parked();
        assert!(window.debug_bounds("web-search-tool-preview").is_some());
        assert!(window.debug_bounds("web-search-avatar-group").is_some());

        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0xff, 0x00, 0x00, 0xff]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        cache_favicon_for_test(
            "https://a.example.com/favicon.ico".into(),
            Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)),
        );
        view.update(window, |_, cx| cx.notify());
        window.run_until_parked();
        assert!(window.debug_bounds("web-search-tool-preview").is_some());
        assert!(window.debug_bounds("web-search-avatar-group").is_some());
    }

    #[tokio::test]
    async fn favicon_stream_via_job_loads_octet_stream_png_and_ico_without_abort() {
        use std::io::Write;
        use std::net::TcpListener;

        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x10, 0x90, 0xef, 0xff]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut ico = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut ico), image::ImageFormat::Ico)
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let png_clone = png.clone();
        let ico_clone = ico.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut buf = [0u8; 2048];
                let n = std::io::Read::read(&mut socket, &mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("GET /ico ") {
                    &ico_clone[..]
                } else {
                    &png_clone[..]
                };
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: binary/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                socket.write_all(body).unwrap();
            }
        });

        let urls = vec![
            format!("http://{addr}/png"),
            format!("http://{addr}/ico"),
        ];
        let (tx, rx) = async_channel::unbounded();
        let job = crate::provider::Job::start(async move {
            fetch_favicon_stream(urls, tx).await;
            Ok(())
        })
        .unwrap();

        let mut received = Vec::new();
        {
            let _job = job;
            while let Ok((url, image)) = rx.recv().await {
                assert!(image.is_some(), "failed to decode {url}");
                received.push(url);
            }
        }
        assert_eq!(received.len(), 2);
        server.join().unwrap();
    }

    #[test]
    fn seed_host_icons_skips_already_seeded_call_id() {
        let make_record = |id: &str, icon: &str| ToolRecord {
            call: ToolCall {
                id: id.into(),
                name: "web_search".into(),
                arguments: serde_json::json!({"query": "dedup"}),
            },
            result: serde_json::json!({
                "type": "text",
                "results": [{
                    "title": "Dedup",
                    "url": "https://dedup-test.example/page",
                    "site_icon": icon,
                }]
            })
            .to_string(),
            success: true,
            elapsed_ms: 10,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };

        seed_host_icons_from_tools(&[make_record(
            "ws-dedup-test",
            "https://dedup-test.example/icon1.png",
        )]);
        assert_eq!(
            icon_url_for_page("https://dedup-test.example/page"),
            Some("https://dedup-test.example/icon1.png".to_owned())
        );

        // Same call ID should be skipped rather than re-parsed.
        seed_host_icons_from_tools(&[make_record(
            "ws-dedup-test",
            "https://dedup-test.example/icon2.png",
        )]);
        assert_eq!(
            icon_url_for_page("https://dedup-test.example/page"),
            Some("https://dedup-test.example/icon1.png".to_owned())
        );

        // A new call ID should still be parsed and update the mapping.
        seed_host_icons_from_tools(&[make_record(
            "ws-dedup-test-2",
            "https://dedup-test.example/icon2.png",
        )]);
        assert_eq!(
            icon_url_for_page("https://dedup-test.example/page"),
            Some("https://dedup-test.example/icon2.png".to_owned())
        );
    }
}
