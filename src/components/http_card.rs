use std::collections::HashSet;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
    rgba,
};
use serde::Deserialize;

/// Parsed specification of an `http` / `api` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpSpec {
    pub title: Option<String>,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub duration: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub response: Option<String>,
}

#[derive(Deserialize)]
struct JsonHttpSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    headers: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    body: Option<serde_json::Value>,
    #[serde(default)]
    response: Option<serde_json::Value>,
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

fn method_colors(method: &str, theme: ThemePreset) -> (u32, u32) {
    let t = theme.tokens();
    match method.trim().to_ascii_uppercase().as_str() {
        "GET" | "HEAD" => (t.success, t.success_tint),
        "POST" => (t.accent, t.accent_tint),
        "PUT" | "PATCH" => (t.warning, t.warning_tint),
        "DELETE" => (t.danger, t.danger_tint),
        _ => (t.text_secondary, t.surface_subtle),
    }
}

fn status_colors(status: u16, theme: ThemePreset) -> (u32, u32) {
    let t = theme.tokens();
    match status {
        200..=299 => (t.success, t.success_tint),
        300..=399 => (t.accent, t.accent_tint),
        400..=499 => (t.warning, t.warning_tint),
        500..=599 => (t.danger, t.danger_tint),
        _ => (t.text_secondary, t.surface_subtle),
    }
}

fn json_value_to_string(value: serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s,
        other => serde_json::to_string_pretty(&other).unwrap_or_else(|_| other.to_string()),
    }
}

/// Streaming-safe parser for `http` / `api` fenced blocks.
///
/// Accepts YAML-subset fields, a raw HTTP request line (`POST https://...`), or JSON.
pub fn parse_http(source: &str) -> HttpSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return HttpSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonHttpSpec>(trimmed)
    {
        return HttpSpec {
            title: raw.title,
            method: if raw.method.is_empty() {
                "GET".to_owned()
            } else {
                raw.method.to_ascii_uppercase()
            },
            url: raw.url,
            status: raw.status,
            duration: raw.duration,
            headers: raw
                .headers
                .into_iter()
                .map(|(k, v)| (k, json_value_to_string(v)))
                .collect(),
            body: raw.body.map(json_value_to_string),
            response: raw.response.map(json_value_to_string),
        };
    }

    let mut spec = HttpSpec::default();
    let mut section: Option<&'static str> = None;
    let mut section_indent = 0usize;

    for raw_line in source.lines() {
        let indent = raw_line.len() - raw_line.trim_start().len();
        let line = raw_line.trim();

        if let Some(sec) = section {
            if line.is_empty() {
                if sec == "body"
                    && let Some(b) = spec.body.as_mut()
                {
                    b.push('\n');
                } else if sec == "response"
                    && let Some(r) = spec.response.as_mut()
                {
                    r.push('\n');
                }
                continue;
            }
            if indent > section_indent {
                let slice_start = (section_indent + 2).min(raw_line.len());
                let text = &raw_line[slice_start..];
                match sec {
                    "headers" => {
                        if let Some((hk, hv)) = line.split_once(':') {
                            spec.headers.push((hk.trim().to_owned(), unquote(hv)));
                        }
                    }
                    "body" => {
                        let buf = spec.body.get_or_insert_with(String::new);
                        if !buf.is_empty() {
                            buf.push('\n');
                        }
                        buf.push_str(text);
                    }
                    "response" => {
                        let buf = spec.response.get_or_insert_with(String::new);
                        if !buf.is_empty() {
                            buf.push('\n');
                        }
                        buf.push_str(text);
                    }
                    _ => {}
                }
                continue;
            }
            section = None;
        }

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // Raw HTTP request line shorthand: `POST https://api.example.com/users`
        if spec.method.is_empty()
            && let Some((first, rest)) = line.split_once(' ')
            && matches!(
                first.to_ascii_uppercase().as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
            )
            && !rest.trim().starts_with(':')
        {
            spec.method = first.to_ascii_uppercase();
            spec.url = rest.trim().to_owned();
            continue;
        }

        if let Some((k, v)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            let val = v.trim();
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("title") => {
                    let t = unquote(val);
                    if !t.is_empty() {
                        spec.title = Some(t);
                    }
                }
                Some("method") => spec.method = unquote(val).to_ascii_uppercase(),
                Some("url" | "path" | "endpoint") => spec.url = unquote(val),
                Some("status" | "code") => {
                    spec.status = unquote(val)
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u16>().ok());
                }
                Some("duration" | "latency" | "time") => {
                    let d = unquote(val);
                    if !d.is_empty() {
                        spec.duration = Some(d);
                    }
                }
                Some("headers") => {
                    section = Some("headers");
                    section_indent = indent;
                }
                Some("body" | "request") => {
                    if val.is_empty() || val == "|" || val == "|-" {
                        spec.body = Some(String::new());
                        section = Some("body");
                        section_indent = indent;
                    } else {
                        spec.body = Some(unquote(val));
                    }
                }
                Some("response" | "res") => {
                    if val.is_empty() || val == "|" || val == "|-" {
                        spec.response = Some(String::new());
                        section = Some("response");
                        section_indent = indent;
                    } else {
                        spec.response = Some(unquote(val));
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(b) = spec.body.as_mut() {
        *b = b.trim_end_matches('\n').to_owned();
    }
    if let Some(r) = spec.response.as_mut() {
        *r = r.trim_end_matches('\n').to_owned();
    }
    if spec.method.is_empty() && !spec.url.is_empty() {
        spec.method = "GET".to_owned();
    }
    spec
}

/// Events emitted by [`HttpCard`].
#[derive(Clone, Debug)]
pub enum HttpEvent {
    OpenWorkbench {
        method: SharedString,
        url: SharedString,
        body: Option<SharedString>,
    },
}

/// Compact HTTP request/response summary card with collapsible sections.
pub struct HttpCard {
    source: String,
    spec: HttpSpec,
    collapsed: HashSet<&'static str>,
    show_source: bool,
    copied_url: bool,
    copied_all: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<HttpEvent> for HttpCard {}

impl HttpCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_http(&source);
        let mut collapsed = HashSet::new();
        collapsed.insert("headers");
        Self {
            source,
            spec,
            collapsed,
            show_source: false,
            copied_url: false,
            copied_all: false,
            theme: None,
            source_editor: None,
            hovered: false,
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn source_editor(mut self, editor: Entity<CodeCard>) -> Self {
        self.source_editor = Some(editor);
        self
    }

    pub fn set_source(&mut self, source: impl AsRef<str>, cx: &mut Context<Self>) {
        let source = source.as_ref();
        if self.source != source {
            self.source = source.to_owned();
            self.spec = parse_http(&self.source);
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    pub fn spec(&self) -> &HttpSpec {
        &self.spec
    }

    fn render_section(
        &self,
        key: &'static str,
        label: &'static str,
        content: gpui::AnyElement,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let is_collapsed = self.collapsed.contains(key);
        let chevron = if is_collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        let mut sec = div()
            .w_full()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(t.border_subtle))
            .child(
                div()
                    .id(SharedString::from(format!("http-sec-{key}")))
                    .h(px(28.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(key) {
                            this.collapsed.insert(key);
                        }
                        cx.notify();
                    }))
                    .child(chevron.render(12.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text_secondary))
                            .child(label),
                    ),
            );
        if !is_collapsed {
            sec = sec.child(content);
        }
        sec
    }
}

impl Render for HttpCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if !self.spec.url.is_empty() {
            let method: SharedString = self.spec.method.clone().into();
            let url: SharedString = self.spec.url.clone().into();
            let body: Option<SharedString> = self.spec.body.clone().map(Into::into);
            controls = controls.child(
                div()
                    .id("http-open-workbench")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .bg(rgb(t.accent_tint))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(HttpEvent::OpenWorkbench {
                            method: method.clone(),
                            url: url.clone(),
                            body: body.clone(),
                        });
                    }))
                    .child("工作台打开"),
            );
        }
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "视图" } else { "源码" };
            controls = controls.child(
                div()
                    .id("http-card-source-toggle")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_secondary))
                    .bg(rgb(if self.show_source {
                        t.accent_tint
                    } else {
                        t.surface_hover
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle_entity.update(cx, |this, cx| {
                            this.show_source = !this.show_source;
                            cx.notify();
                        });
                    })
                    .child(toggle_label),
            );
        }
        controls = controls.child(
            IconButton::new(
                if self.copied_all {
                    Icon::Check
                } else {
                    Icon::Copy
                },
                "复制接口源码",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(this.source.clone()));
                this.copied_all = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied_all = false;
                        cx.notify();
                    });
                })
                .detach();
            })),
        );

        let header = div()
            .h(px(35.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(if show_chrome {
                rgb(t.surface_subtle)
            } else {
                rgba(0x00000000)
            })
            .border_b_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!show_chrome && !has_custom_title, |el| el.opacity(0.))
                    .child(Icon::Globe.render(14.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child(
                                self.spec
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| "HTTP 接口".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let mut frame = div()
            .id("glass-http-card")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded(px(9.))
            .border_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .bg(if show_chrome {
                rgb(p.surface)
            } else {
                rgba(0x00000000)
            })
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.hovered != *hovered {
                    this.hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(header);

        if self.show_source
            && let Some(editor) = &self.source_editor
        {
            return frame.child(editor.clone());
        }

        if self.spec.url.is_empty() && self.spec.method.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无接口信息".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let (m_fg, m_bg) = method_colors(&self.spec.method, theme);
        let url_for_copy = self.spec.url.clone();
        let mut req_line = div()
            .px_3()
            .py_2p5()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py(px(2.))
                    .rounded(px(5.))
                    .bg(rgb(m_bg))
                    .font_family(crate::code_font::family())
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(m_fg))
                    .child(self.spec.method.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text))
                    .child(self.spec.url.clone()),
            )
            .child(
                IconButton::new(
                    if self.copied_url {
                        Icon::Check
                    } else {
                        Icon::Copy
                    },
                    "复制地址",
                )
                .render()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(url_for_copy.clone()));
                    this.copied_url = true;
                    cx.notify();
                    cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1200))
                            .await;
                        let _ = view.update(cx, |this, cx| {
                            this.copied_url = false;
                            cx.notify();
                        });
                    })
                    .detach();
                })),
            );

        if let Some(status) = self.spec.status {
            let (s_fg, s_bg) = status_colors(status, theme);
            req_line = req_line.child(
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py(px(1.))
                    .rounded(px(999.))
                    .bg(rgb(s_bg))
                    .font_family(crate::code_font::family())
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(s_fg))
                    .child(format!("{status}")),
            );
        }
        if let Some(dur) = &self.spec.duration {
            req_line = req_line.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(5.))
                    .bg(rgb(t.surface_subtle))
                    .font_family(crate::code_font::family())
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(dur.clone()),
            );
        }
        frame = frame.child(req_line);

        if !self.spec.headers.is_empty() {
            let mut list = div().px_3().pb_2p5().flex().flex_col().gap_1();
            for (k, v) in &self.spec.headers {
                list = list.child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_2()
                        .font_family(crate::code_font::family())
                        .text_size(px(11.))
                        .child(div().text_color(rgb(t.text_muted)).child(format!("{k}:")))
                        .child(div().min_w_0().text_color(rgb(t.text)).child(v.clone())),
                );
            }
            frame = frame.child(self.render_section("headers", "Headers", list.into_any_element(), cx));
        }

        if let Some(body) = self.spec.body.clone()
            && !body.is_empty()
        {
            let el = div()
                .mx_3()
                .mb_2p5()
                .p_2p5()
                .rounded(px(6.))
                .bg(rgb(t.surface_subtle))
                .font_family(crate::code_font::family())
                .text_size(px(11.))
                .line_height(px(18.))
                .text_color(rgb(t.text))
                .child(body);
            frame = frame.child(self.render_section("body", "Request Body", el.into_any_element(), cx));
        }

        if let Some(response) = self.spec.response.clone()
            && !response.is_empty()
        {
            let el = div()
                .mx_3()
                .mb_2p5()
                .p_2p5()
                .rounded(px(6.))
                .bg(rgb(t.surface_subtle))
                .font_family(crate::code_font::family())
                .text_size(px(11.))
                .line_height(px(18.))
                .text_color(rgb(t.text))
                .child(response);
            frame = frame.child(self.render_section("response", "Response", el.into_any_element(), cx));
        }

        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_http_spec() {
        let source = r#"
title: 创建用户
method: post
url: https://api.example.com/v1/users
status: 201
duration: 48ms
headers:
  Content-Type: application/json
body: |
  {"name": "Ada"}
response: |
  {"id": 42}
"#;
        let spec = parse_http(source);
        assert_eq!(spec.title.as_deref(), Some("创建用户"));
        assert_eq!(spec.method, "POST");
        assert_eq!(spec.status, Some(201));
        assert_eq!(spec.duration.as_deref(), Some("48ms"));
        assert_eq!(spec.headers.len(), 1);
        assert_eq!(spec.body.as_deref(), Some(r#"{"name": "Ada"}"#));
        assert_eq!(spec.response.as_deref(), Some(r#"{"id": 42}"#));
    }

    #[test]
    fn parses_raw_http_line_and_json() {
        let raw = "GET /api/health\nstatus: 200\nduration: 12ms\n";
        let spec = parse_http(raw);
        assert_eq!(spec.method, "GET");
        assert_eq!(spec.url, "/api/health");
        assert_eq!(spec.status, Some(200));

        let json = r#"{"method":"delete","url":"/v1/items/1","status":204}"#;
        let spec = parse_http(json);
        assert_eq!(spec.method, "DELETE");
        assert_eq!(spec.status, Some(204));
    }
}
