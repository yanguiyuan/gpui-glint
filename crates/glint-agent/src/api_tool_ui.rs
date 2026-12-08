use crate::tools::ToolRecord;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use gpui_glint::components::{Icon, Scrollbar, ScrollbarState};
use gpui_glint::theme::ThemePreset;
use serde_json::Value;

const MAX_LIST_ITEMS: usize = 50;
const MAX_BODY_CHARS: usize = 2000;

/// Renders a structured preview for `glint_*` API tools (excluding `glint_db_*`),
/// returning `None` when the output should fall back to the standard text viewer.
pub(super) fn render_api_tool_preview(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let name = record.call.name.as_str();
    if !name.starts_with("glint_") || name.starts_with("glint_db_") {
        return None;
    }
    let value: Value = serde_json::from_str(record.result.trim()).ok()?;
    let content = match name {
        "glint_request_get"
        | "glint_request_create"
        | "glint_request_update"
        | "glint_request_select" => render_request_detail(&value, scroll, scrollbar, theme),
        "glint_response_read" => render_response_read(&value, scroll, scrollbar, theme),
        "glint_request_send" | "glint_request_status" | "glint_request_cancel" => {
            render_request_status(&value, theme)
        }
        "glint_workspace_get" => render_workspace_get(&value, scroll, scrollbar, theme),
        "glint_environment_get" => render_environment_get(&value, scroll, scrollbar, theme),
        "glint_request_preview" | "glint_curl_export" => {
            render_preview_or_curl(&value, scroll, scrollbar, theme)
        }
        "glint_traces_read" => render_traces(&value, scroll, scrollbar, theme),
        _ => None,
    }
    .or_else(|| render_generic_api_json(name, &value, scroll, scrollbar, theme))?;

    Some(
        div()
            .debug_selector(|| "api-tool-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(content)
            .into_any_element(),
    )
}

fn short_id(id: &str) -> String {
    id.trim().chars().take(8).collect()
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, usize) {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    let omitted = chars.count();
    (taken, omitted)
}

fn pretty_if_json(raw: &str) -> String {
    let trimmed = raw.trim();
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
            && let Ok(pretty) = serde_json::to_string_pretty(&parsed)
        {
            return pretty;
        }
    }
    raw.to_owned()
}

fn badge(label: impl Into<SharedString>, bg_color: u32, text_color: u32) -> gpui::Div {
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(bg_color))
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(text_color))
        .flex_shrink_0()
        .child(label.into())
}

fn subtle_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    let p = theme.palette();
    badge(label, p.surface_subtle, p.text_muted)
}

fn accent_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    let p = theme.palette();
    badge(label, p.accent_tint, p.accent)
}

fn success_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    badge(label, t.success_tint, t.success)
}

fn warning_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    badge(label, t.warning_tint, t.warning)
}

fn danger_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    badge(label, t.danger_tint, t.danger)
}

fn method_badge(method: &str, theme: ThemePreset) -> gpui::Div {
    let upper = method.trim().to_ascii_uppercase();
    let label = if upper.is_empty() {
        "REQ".to_owned()
    } else {
        upper.clone()
    };
    let div_badge = match upper.as_str() {
        "GET" | "HEAD" => success_badge(label, theme),
        "POST" | "WS" => accent_badge(label, theme),
        "PUT" | "PATCH" => warning_badge(label, theme),
        "DELETE" => danger_badge(label, theme),
        _ => subtle_badge(label, theme),
    };
    div_badge.font_family("monospace").font_weight(FontWeight::SEMIBOLD)
}

fn status_badge(status: u64, theme: ThemePreset) -> gpui::Div {
    let label = status.to_string();
    let b = if (200..300).contains(&status) {
        success_badge(label, theme)
    } else if (300..400).contains(&status) {
        warning_badge(label, theme)
    } else if status >= 400 {
        danger_badge(label, theme)
    } else {
        subtle_badge(label, theme)
    };
    b.font_family("monospace").font_weight(FontWeight::SEMIBOLD)
}

fn scrollable_container(
    id: &'static str,
    max_height: f32,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
    inner: gpui::Div,
) -> AnyElement {
    div()
        .relative()
        .w_full()
        .min_w_0()
        .child(
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .max_h(px(max_height))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .pr(px(14.))
                .child(inner)
                .child(crate::command_output::scroll_guard(scroll, 20.)),
        )
        .child(
            div()
                .debug_selector(|| "api-tool-scrollbar".into())
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .bottom(px(4.))
                .child(Scrollbar::vertical(scroll, scrollbar).theme(theme).render()),
        )
        .into_any_element()
}

fn code_box(title: impl Into<SharedString>, text: &str, theme: ThemePreset) -> gpui::Div {
    let code_colors = theme.code_colors();
    let t = theme.tokens();
    let (snippet, omitted) = truncate_chars(text, MAX_BODY_CHARS);
    let mut box_div = div()
        .w_full()
        .min_w_0()
        .rounded(px(6.))
        .bg(rgb(code_colors.surface))
        .border_1()
        .border_color(rgb(code_colors.border))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px_2p5()
                .py(px(4.))
                .bg(rgb(code_colors.head))
                .border_b_1()
                .border_color(rgb(code_colors.border))
                .text_size(px(11.))
                .text_color(rgb(code_colors.comment))
                .child(title.into()),
        )
        .child(
            div()
                .px_2p5()
                .py_2()
                .font_family("monospace")
                .text_size(px(11.5))
                .line_height(px(17.5))
                .text_color(rgb(code_colors.text))
                .child(snippet),
        );
    if omitted > 0 {
        box_div = box_div.child(
            div()
                .px_2p5()
                .pb_2()
                .text_size(px(11.))
                .text_color(rgb(t.text_muted))
                .child(format!("… 其余 {omitted} 个字符已折叠")),
        );
    }
    box_div
}

fn kv_section(title: &'static str, pairs: &[(&str, &str)], theme: ThemePreset) -> gpui::Div {
    let p = theme.palette();
    let mut box_div = div()
        .w_full()
        .min_w_0()
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .px_2p5()
        .py(px(6.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_muted))
                .child(format!("{title} ({})", pairs.len())),
        );
    for (k, v) in pairs.iter().take(12) {
        box_div = box_div.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .gap_2()
                .text_size(px(11.5))
                .font_family("monospace")
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(p.accent))
                        .child((*k).to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(if *v == "[REDACTED]" {
                            p.text_muted
                        } else {
                            p.text
                        }))
                        .child((*v).to_owned()),
                ),
        );
    }
    if pairs.len() > 12 {
        box_div = box_div.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(p.text_muted))
                .child(format!("… 另有 {} 项", pairs.len() - 12)),
        );
    }
    box_div
}

fn collect_enabled_pairs(arr: Option<&Value>) -> Vec<(&str, &str)> {
    arr.and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item["enabled"].as_bool().unwrap_or(true))
                .filter_map(|item| {
                    let k = item["key"].as_str().filter(|s| !s.is_empty())?;
                    let v = item["value"].as_str().unwrap_or("");
                    Some((k, v))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn render_request_detail(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let draft = value.get("draft")?.as_object()?;
    let p = theme.palette();

    let name = value["name"].as_str().unwrap_or("未命名请求").to_owned();
    let method = draft
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET");
    let url = draft
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let collection = value["collection"].as_str().unwrap_or("");
    let path = value["path"].as_str().unwrap_or("");
    let id = value["id"].as_str().unwrap_or("");
    let versions = value
        .get("versions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let history = value
        .get("history")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(method_badge(method, theme))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(name),
        );
    if !collection.is_empty() {
        let loc = if path.is_empty() {
            collection.to_owned()
        } else {
            format!("{collection} / {path}")
        };
        header = header.child(subtle_badge(loc, theme));
    }
    if !id.is_empty() {
        header = header.child(subtle_badge(format!("#{}", short_id(id)), theme));
    }
    if !versions.is_empty() {
        header = header.child(subtle_badge(format!("{} 个版本", versions.len()), theme));
    }
    if !history.is_empty() {
        header = header.child(subtle_badge(format!("{} 条历史", history.len()), theme));
    }

    let mut content = div().w_full().min_w_0().flex().flex_col().gap_2();

    if !url.is_empty() {
        content = content.child(
            div()
                .w_full()
                .min_w_0()
                .px_2p5()
                .py(px(6.))
                .rounded(px(6.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .font_family("monospace")
                .text_size(px(11.5))
                .text_color(rgb(p.text))
                .child(url),
        );
    }

    let params = collect_enabled_pairs(draft.get("params"));
    if !params.is_empty() {
        content = content.child(kv_section("Query 参数", &params, theme));
    }
    let headers = collect_enabled_pairs(draft.get("headers"));
    if !headers.is_empty() {
        content = content.child(kv_section("请求头", &headers, theme));
    }

    if let Some(body) = draft
        .get("body")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let pretty = pretty_if_json(body);
        let format = draft
            .get("body_format")
            .and_then(Value::as_str)
            .unwrap_or("raw");
        content = content.child(code_box(format!("请求体 · {format}"), &pretty, theme));
    }

    if !history.is_empty() {
        let mut hist_box = div()
            .w_full()
            .min_w_0()
            .rounded(px(6.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .px_2p5()
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_muted))
                    .child(format!("最近执行历史（显示前 {} / {} 条）", history.len().min(5), history.len())),
            );
        for item in history.iter().take(5) {
            let label = item["label"].as_str().unwrap_or("");
            let detail = item["detail"].as_str().unwrap_or("");
            let time = item["time"].as_str().unwrap_or("");
            let is_ok = label.starts_with('2');
            let is_err = label.starts_with('4') || label.starts_with('5');
            let label_badge = if is_ok {
                success_badge(label.to_owned(), theme)
            } else if is_err {
                danger_badge(label.to_owned(), theme)
            } else {
                subtle_badge(label.to_owned(), theme)
            };
            hist_box = hist_box.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .child(label_badge)
                    .when(!detail.is_empty(), |r| {
                        r.child(div().text_color(rgb(p.text)).child(detail.to_owned()))
                    })
                    .when(!time.is_empty(), |r| {
                        r.child(div().text_color(rgb(p.text_muted)).child(time.to_owned()))
                    }),
            );
        }
        content = content.child(hist_box);
    }

    if !versions.is_empty() {
        let mut ver_box = div()
            .w_full()
            .min_w_0()
            .rounded(px(6.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .px_2p5()
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_muted))
                    .child(format!("版本快照（显示前 {} / {} 个）", versions.len().min(5), versions.len())),
            );
        for item in versions.iter().take(5) {
            let label = item["label"].as_str().unwrap_or("v?");
            let tag = item["tag"].as_str().unwrap_or("");
            let detail = item["detail"].as_str().unwrap_or("");
            let time = item["time"].as_str().unwrap_or("");
            ver_box = ver_box.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .child(accent_badge(label.to_owned(), theme))
                    .when(!tag.is_empty(), |r| {
                        r.child(subtle_badge(tag.to_owned(), theme))
                    })
                    .when(!detail.is_empty(), |r| {
                        r.child(div().text_color(rgb(p.text)).child(detail.to_owned()))
                    })
                    .when(!time.is_empty(), |r| {
                        r.child(div().text_color(rgb(p.text_muted)).child(time.to_owned()))
                    }),
            );
        }
        content = content.child(ver_box);
    }

    Some(
        div()
            .debug_selector(|| "api-request-detail-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "api-request-detail-scroll",
                320.,
                scroll,
                scrollbar,
                theme,
                content,
            ))
            .into_any_element(),
    )
}

fn render_response_read(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let text = value.get("text")?.as_str()?;
    let status = value["status"].as_u64();
    let bytes = value["bytes"].as_u64();
    let sse = value["sse"].as_bool().unwrap_or(false);
    let has_more = value["has_more"].as_bool().unwrap_or(false);
    let next_offset = value["next_offset"].as_u64().unwrap_or(0);

    let p = theme.palette();
    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(Icon::ApiDoc.render(13.).text_color(rgb(p.accent)))
                .child("HTTP 响应"),
        );
    if let Some(code) = status {
        header = header.child(status_badge(code, theme));
    }
    if let Some(b) = bytes {
        header = header.child(subtle_badge(format_bytes(b), theme));
    }
    if sse {
        header = header.child(accent_badge("SSE 流", theme));
    }
    if has_more {
        header = header.child(warning_badge(format!("分页 · 后续自 {next_offset}"), theme));
    }

    let mut content = div().w_full().min_w_0().flex().flex_col().gap_2();

    if let Some(headers) = value.get("headers").and_then(Value::as_array) {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .filter_map(|item| {
                let arr = item.as_array()?;
                Some((arr.first()?.as_str()?, arr.get(1)?.as_str()?))
            })
            .collect();
        if !pairs.is_empty() {
            content = content.child(kv_section("响应头", &pairs, theme));
        }
    }

    let pretty = pretty_if_json(text);
    content = content.child(code_box("响应正文", &pretty, theme));

    Some(
        div()
            .debug_selector(|| "api-response-read-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "api-response-read-scroll",
                320.,
                scroll,
                scrollbar,
                theme,
                content,
            ))
            .into_any_element(),
    )
}

fn render_request_status(value: &Value, theme: ThemePreset) -> Option<AnyElement> {
    let request_id = value.get("request_id")?.as_str()?;
    let running = value["running"].as_bool().unwrap_or(false);
    let ws_connected = value["websocket_connected"].as_bool().unwrap_or(false);
    let status = value["status"].as_u64();
    let bytes = value["bytes"].as_u64();
    let notice = value["notice"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let error = value["error"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let p = theme.palette();
    let t = theme.tokens();
    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(Icon::ApiDoc.render(13.).text_color(rgb(p.accent)))
                .child("请求执行状态"),
        )
        .child(subtle_badge(format!("#{}", short_id(request_id)), theme))
        .child(if running {
            warning_badge("执行中", theme)
        } else {
            success_badge("空闲 / 已完成", theme)
        });
    if ws_connected {
        header = header.child(accent_badge("WS 已连接", theme));
    }
    if let Some(code) = status {
        header = header.child(status_badge(code, theme));
    }
    if let Some(b) = bytes {
        header = header.child(subtle_badge(format_bytes(b), theme));
    }

    let mut root = div()
        .debug_selector(|| "api-request-status-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(header);

    if let Some(err) = error {
        root = root.child(
            div()
                .px_3()
                .py_2()
                .rounded(px(6.))
                .bg(rgb(t.danger_tint))
                .text_size(px(12.))
                .text_color(rgb(t.danger))
                .child(err.to_owned()),
        );
    }
    if let Some(msg) = notice {
        root = root.child(
            div()
                .px_3()
                .py_2()
                .rounded(px(6.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(msg.to_owned()),
        );
    }

    Some(root.into_any_element())
}

fn render_workspace_get(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let requests = value.get("requests")?.as_array()?;
    let p = theme.palette();
    let workspace_name = value["workspace_name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("API 工作区");
    let selected_env = value["selected_environment"]
        .as_str()
        .filter(|s| !s.is_empty());
    let active_id = value["active_request_id"].as_str();
    let env_count = value
        .get("environments")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let col_count = value
        .get("collections")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);

    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(Icon::ApiDoc.render(13.).text_color(rgb(p.accent)))
                .child(workspace_name.to_owned()),
        );
    if let Some(env) = selected_env {
        header = header.child(accent_badge(format!("环境：{env}"), theme));
    }
    header = header
        .child(subtle_badge(format!("{col_count} 个集合"), theme))
        .child(subtle_badge(format!("{} 个请求", requests.len()), theme))
        .child(subtle_badge(format!("{env_count} 个环境"), theme));

    let hidden = requests.len().saturating_sub(MAX_LIST_ITEMS);
    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .children(requests.iter().take(MAX_LIST_ITEMS).map(|req| {
            let id = req["id"].as_str().unwrap_or("");
            let is_active = active_id.is_some_and(|a| a == id);
            let method = req["method"].as_str().unwrap_or("GET");
            let name = req["name"].as_str().unwrap_or("未命名请求").to_owned();
            let collection = req["collection"].as_str().unwrap_or("");
            let url = req["url"].as_str().unwrap_or("").to_owned();

            div()
                .w_full()
                .min_w_0()
                .px_2p5()
                .py(px(6.))
                .rounded(px(6.))
                .bg(rgb(if is_active {
                    p.surface_subtle
                } else {
                    p.surface
                }))
                .border_1()
                .border_color(rgb(if is_active { p.accent } else { p.border }))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(method_badge(method, theme))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(name),
                        )
                        .when(!collection.is_empty(), |r| {
                            r.child(subtle_badge(collection.to_owned(), theme))
                        })
                        .when(is_active, |r| r.child(accent_badge("当前选中", theme))),
                )
                .when(!url.is_empty(), |card| {
                    card.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .font_family("monospace")
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(url),
                    )
                })
        }))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 个请求未展开")),
            )
        });

    Some(
        div()
            .debug_selector(|| "api-workspace-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "api-workspace-scroll",
                300.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
    )
}

fn render_environment_get(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let variables = value.get("variables")?.as_array()?;
    let p = theme.palette();
    let name = value["name"].as_str().unwrap_or("环境");
    let collection = value["collection"].as_str().filter(|s| !s.is_empty());

    let mut header = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(Icon::ApiDoc.render(13.).text_color(rgb(p.accent)))
                .child(format!("环境 · {name}")),
        )
        .child(subtle_badge(format!("{} 个变量", variables.len()), theme));
    if let Some(col) = collection {
        header = header.child(accent_badge(format!("集合：{col}"), theme));
    } else {
        header = header.child(subtle_badge("全局环境", theme));
    }

    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .children(variables.iter().take(MAX_LIST_ITEMS).map(|var| {
            let key = var["name"].as_str().unwrap_or("").to_owned();
            let val = var["value"].as_str().unwrap_or("").to_owned();
            let secret = var["secret"].as_bool().unwrap_or(false);
            let enabled = var["enabled"].as_bool().unwrap_or(true);
            div()
                .w_full()
                .min_w_0()
                .px_2p5()
                .py(px(5.))
                .rounded(px(6.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .when(!enabled, |row| row.opacity(0.55))
                .flex()
                .items_center()
                .gap_2()
                .font_family("monospace")
                .text_size(px(11.5))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(p.accent))
                        .child(key),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(if secret { p.text_muted } else { p.text }))
                        .child(val),
                )
                .when(secret, |row| row.child(warning_badge("密钥", theme)))
                .when(!enabled, |row| row.child(subtle_badge("已停用", theme)))
        }));

    Some(
        div()
            .debug_selector(|| "api-environment-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "api-environment-scroll",
                300.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
    )
}

fn render_preview_or_curl(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let preview = value["preview"].as_str().filter(|s| !s.is_empty());
    let curl = value["curl"].as_str().filter(|s| !s.is_empty());
    if preview.is_none() && curl.is_none() {
        return None;
    }
    let mut content = div().w_full().min_w_0().flex().flex_col().gap_2();
    if let Some(text) = preview {
        content = content.child(code_box("请求预览", text, theme));
    }
    if let Some(cmd) = curl {
        content = content.child(code_box("cURL 命令", cmd, theme));
    }
    Some(scrollable_container(
        "api-curl-scroll",
        300.,
        scroll,
        scrollbar,
        theme,
        content,
    ))
}

fn render_traces(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let traces = value.get("traces")?.as_array()?;
    let p = theme.palette();
    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(traces.iter().take(MAX_LIST_ITEMS).map(|entry| {
            let ms = entry["elapsed_ms"].as_u64().unwrap_or(0);
            let msg = entry["message"].as_str().unwrap_or("").to_owned();
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .gap_2()
                .text_size(px(11.5))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family("monospace")
                        .text_color(rgb(p.accent))
                        .child(format!("+{ms}ms")),
                )
                .child(div().flex_1().min_w_0().text_color(rgb(p.text)).child(msg))
        }));
    Some(scrollable_container(
        "api-traces-scroll",
        300.,
        scroll,
        scrollbar,
        theme,
        list,
    ))
}

fn render_generic_api_json(
    tool_name: &str,
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let pretty = serde_json::to_string_pretty(value).ok()?;
    let title = format!("{} 输出", tool_name.trim_start_matches("glint_"));
    Some(scrollable_container(
        "api-generic-scroll",
        300.,
        scroll,
        scrollbar,
        theme,
        code_box(title, &pretty, theme),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolCall;

    fn sample_record(name: &str, result: Value) -> ToolRecord {
        let mut record = crate::tools::rejected(
            ToolCall {
                id: "call-api-1".into(),
                name: name.into(),
                arguments: serde_json::json!({}),
            },
            result.to_string(),
        );
        record.success = true;
        record
    }

    #[test]
    fn renders_request_get_response_read_and_workspace_get() {
        let scroll = ScrollHandle::new();
        let scrollbar = ScrollbarState::default();

        let req = sample_record(
            "glint_request_get",
            serde_json::json!({
                "id": "d58614e3-2055-4271-a187-fc95ed4e104b",
                "name": "发送告警消息",
                "collection": "私网251",
                "path": "IM",
                "draft": {
                    "method": "POST",
                    "url": "https://example.test/api/v2/messages",
                    "body_format": "raw",
                    "body": "{\"text\":\"hello\"}",
                    "headers": [{"key": "Content-Type", "value": "application/json", "enabled": true}]
                },
                "versions": [{"label": "v1", "tag": "init", "detail": "初始版本", "time": "2026-12-08 10:00:00"}],
                "history": [{"label": "200 OK", "detail": "120 ms · 96 B", "time": "2026-12-08 10:01:00"}]
            }),
        );
        assert!(render_api_tool_preview(&req, &scroll, &scrollbar, ThemePreset::DarkAmber).is_some());

        let resp = sample_record(
            "glint_response_read",
            serde_json::json!({
                "status": 200,
                "bytes": 128,
                "sse": false,
                "headers": [["content-type", "application/json"]],
                "text": "{\"ok\":true}",
                "offset": 0,
                "next_offset": 11,
                "has_more": false
            }),
        );
        assert!(render_api_tool_preview(&resp, &scroll, &scrollbar, ThemePreset::DarkAmber).is_some());

        let ws = sample_record(
            "glint_workspace_get",
            serde_json::json!({
                "workspace_name": "默认工作区",
                "selected_environment": "私网251",
                "environments": ["不使用环境", "私网251"],
                "collections": [{"name": "IM"}],
                "requests": [{"id": "r1", "name": "查状态", "collection": "IM", "method": "GET", "url": "https://example.test/health"}]
            }),
        );
        assert!(render_api_tool_preview(&ws, &scroll, &scrollbar, ThemePreset::DarkAmber).is_some());

        // DB tools must not be intercepted by api_tool_ui.
        let db = sample_record("glint_db_query", serde_json::json!({"rows": []}));
        assert!(render_api_tool_preview(&db, &scroll, &scrollbar, ThemePreset::DarkAmber).is_none());
    }
}
