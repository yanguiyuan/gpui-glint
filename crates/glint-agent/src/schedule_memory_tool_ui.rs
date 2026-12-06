use crate::tools::ToolRecord;
use chrono::{DateTime, Local};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use gpui_glint::components::{Icon, Scrollbar, ScrollbarState};
use gpui_glint::theme::ThemePreset;
use serde_json::Value;
use std::path::Path;

const MAX_LIST_ITEMS: usize = 50;

/// Renders a structured preview for `schedule_*` and `memory_*` tool outputs,
/// returning `None` when the output should fall back to the standard text viewer.
pub(super) fn render_schedule_memory_preview(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let name = record.call.name.as_str();
    let content = match name {
        "schedule_list" => {
            let value: Value = serde_json::from_str(record.result.trim()).ok()?;
            render_schedule_list(&value, scroll, scrollbar, theme)?
        }
        "schedule_create" | "schedule_update" => {
            let value: Value = serde_json::from_str(record.result.trim()).ok()?;
            render_schedule_single(name, &value, theme)?
        }
        "schedule_delete" => render_schedule_delete(record, theme),
        "memory_search" => {
            let value: Value = serde_json::from_str(record.result.trim()).ok()?;
            render_memory_search(record, &value, scroll, scrollbar, theme)?
        }
        "memory_read" => {
            let value: Value = serde_json::from_str(record.result.trim()).ok()?;
            render_memory_read(&value, scroll, scrollbar, theme)?
        }
        "memory_save" => render_memory_save(record, scroll, scrollbar, theme),
        "memory_delete" => render_memory_delete(record, theme),
        _ => return None,
    };

    Some(
        div()
            .debug_selector(|| "schedule-memory-tool-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(content)
            .into_any_element(),
    )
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

fn meta_header(
    icon: Icon,
    title: impl Into<SharedString>,
    badges: Vec<gpui::Div>,
    theme: ThemePreset,
) -> gpui::Div {
    let p = theme.palette();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(icon.render(13.).text_color(rgb(p.text_muted)))
                .child(title.into()),
        )
        .children(badges)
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
                .debug_selector(|| "schedule-memory-scrollbar".into())
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .bottom(px(4.))
                .child(Scrollbar::vertical(scroll, scrollbar).theme(theme).render()),
        )
        .into_any_element()
}

fn empty_state(text: &'static str, theme: ThemePreset) -> AnyElement {
    let p = theme.palette();
    div()
        .w_full()
        .py_2()
        .px_3()
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .text_size(px(12.))
        .text_color(rgb(p.text_muted))
        .child(text)
        .into_any_element()
}

fn format_local_time(raw: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        let local = dt.with_timezone(&Local);
        return local.format("%Y-%m-%d %H:%M").to_string();
    }
    raw.to_owned()
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn repeat_label(repeat: &str) -> &'static str {
    match repeat {
        "daily" => "每天",
        "weekly" => "每周",
        "once" => "单次",
        _ => "单次",
    }
}

fn wake_mode_label(mode: &str) -> Option<&'static str> {
    match mode {
        "reflect" => Some("反思"),
        "work" => None,
        _ => None,
    }
}

fn schedule_card(item: &Value, show_full_prompt: bool, theme: ThemePreset) -> AnyElement {
    let p = theme.palette();
    let t = theme.tokens();

    let title = item["title"].as_str().unwrap_or("未命名日程").to_owned();
    let prompt = item["prompt"].as_str().unwrap_or("").trim().to_owned();
    let run_at = item["run_at"].as_str().map(format_local_time).unwrap_or_default();
    let repeat = item["repeat"].as_str().unwrap_or("once");
    let enabled = item["enabled"].as_bool().unwrap_or(true);
    let running = item["running"].as_bool().unwrap_or(false);
    let wake_mode = item["wake_mode"].as_str().unwrap_or("work");
    let self_wake = item["self_wake"].as_bool().unwrap_or(false);
    let model = item["model"].as_str().unwrap_or("").to_owned();
    let last_run = item["last_run"].as_str().map(format_local_time);
    let last_error = item["last_error"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let id = item["id"].as_str().unwrap_or("").to_owned();

    let dot_color = if last_error.is_some() {
        t.danger
    } else if running {
        p.accent
    } else if enabled {
        t.success
    } else {
        p.text_muted
    };

    let mut badges = Vec::new();
    badges.push(subtle_badge(repeat_label(repeat), theme));
    if let Some(mode_label) = wake_mode_label(wake_mode) {
        badges.push(accent_badge(mode_label, theme));
    }
    if self_wake {
        badges.push(accent_badge("自主唤醒", theme));
    }
    if running {
        badges.push(accent_badge("执行中", theme));
    } else if !enabled {
        badges.push(subtle_badge("已暂停", theme));
    }

    let mut meta_parts = Vec::new();
    if !run_at.is_empty() {
        meta_parts.push(run_at);
    }
    if !model.is_empty() {
        meta_parts.push(model);
    }
    if let Some(last) = last_run {
        meta_parts.push(format!("上次执行 {last}"));
    }
    if show_full_prompt && !id.is_empty() {
        meta_parts.push(format!("ID {}", short_id(&id)));
    }
    let meta_line = meta_parts.join(" · ");

    div()
        .w_full()
        .min_w_0()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(if running { p.accent } else { p.border }))
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(7.))
                                .rounded(px(99.))
                                .bg(rgb(dot_color))
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if enabled { p.text } else { p.text_muted }))
                                .child(title),
                        ),
                )
                .child(div().flex().flex_wrap().items_center().gap_1().children(badges)),
        )
        .when(!meta_line.is_empty(), |card| {
            card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Clock.render(11.5).text_color(rgb(p.text_muted)))
                    .child(div().min_w_0().child(meta_line)),
            )
        })
        .when(!prompt.is_empty(), |card| {
            card.child(if show_full_prompt {
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(5.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.text))
                    .child(prompt)
            } else {
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.text_muted))
                    .child(prompt)
            })
        })
        .when_some(last_error, |card, err| {
            card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .bg(rgb(t.danger_tint))
                    .text_size(px(11.5))
                    .text_color(rgb(t.danger))
                    .child(format!("上次执行失败：{err}")),
            )
        })
        .into_any_element()
}

fn render_schedule_list(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let items = value.as_array()?;
    let total = items.len();
    let enabled_count = items
        .iter()
        .filter(|item| item["enabled"].as_bool().unwrap_or(true))
        .count();

    let mut badges = vec![subtle_badge(format!("{total} 条日程"), theme)];
    if total > 0 && enabled_count != total {
        badges.push(success_badge(format!("已启用 {enabled_count}"), theme));
    }

    let header = meta_header(Icon::Calendar, "日程列表", badges, theme);
    if items.is_empty() {
        return Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(empty_state("暂无已安排的日程", theme))
                .into_any_element(),
        );
    }

    let p = theme.palette();
    let shown = items.iter().take(MAX_LIST_ITEMS);
    let hidden = total.saturating_sub(MAX_LIST_ITEMS);

    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(shown.map(|item| schedule_card(item, false, theme)))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 条日程未展开")),
            )
        });

    Some(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "schedule-list-scroll",
                300.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
    )
}

fn render_schedule_single(name: &str, value: &Value, theme: ThemePreset) -> Option<AnyElement> {
    if !value.is_object() {
        return None;
    }
    let heading = if name == "schedule_create" {
        "已创建日程"
    } else {
        "已更新日程"
    };
    let enabled = value["enabled"].as_bool().unwrap_or(true);
    let status_badge = if enabled {
        success_badge("已启用", theme)
    } else {
        subtle_badge("已暂停", theme)
    };
    let header = meta_header(Icon::Calendar, heading, vec![status_badge], theme);

    Some(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(schedule_card(value, true, theme))
            .into_any_element(),
    )
}

fn render_schedule_delete(record: &ToolRecord, theme: ThemePreset) -> AnyElement {
    let id = record.call.arguments["id"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let mut badges = Vec::new();
    if !id.is_empty() {
        badges.push(subtle_badge(format!("ID {}", short_id(&id)), theme));
    }
    let header = meta_header(Icon::Trash, "日程已删除", badges, theme);
    let p = theme.palette();

    div()
        .w_full()
        .min_w_0()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .child(header)
        .into_any_element()
}

fn memory_scope_badge(project: Option<&str>, theme: ThemePreset) -> gpui::Div {
    match project.filter(|s| !s.is_empty()) {
        Some(path) => {
            let folder = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(path);
            subtle_badge(folder.to_owned(), theme)
        }
        None => success_badge("全局", theme),
    }
}

fn memory_card_item(card: &Value, theme: ThemePreset) -> AnyElement {
    let p = theme.palette();
    let title = card["title"].as_str().unwrap_or("未命名记忆").to_owned();
    let summary = card["summary"].as_str().unwrap_or("").trim().to_owned();
    let category = card["category"].as_str().unwrap_or("").trim().to_owned();
    let project = card["project"].as_str();
    let updated_at = card["updated_at"]
        .as_str()
        .map(format_local_time)
        .unwrap_or_default();
    let reason = card["reason"].as_str().unwrap_or("").trim().to_owned();
    let id = card["id"].as_str().unwrap_or("").to_owned();

    let mut badges = Vec::new();
    if !category.is_empty() {
        badges.push(accent_badge(category, theme));
    }
    badges.push(memory_scope_badge(project, theme));

    let mut footer_parts = Vec::new();
    if !updated_at.is_empty() {
        footer_parts.push(updated_at);
    }
    if !id.is_empty() {
        footer_parts.push(format!("ID {}", short_id(&id)));
    }
    let footer = footer_parts.join(" · ");

    div()
        .w_full()
        .min_w_0()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(title),
                )
                .child(div().flex().flex_wrap().items_center().gap_1().children(badges)),
        )
        .when(!summary.is_empty(), |item| {
            item.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.text_muted))
                    .child(summary),
            )
        })
        .when(!reason.is_empty(), |item| {
            item.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(11.5))
                    .text_color(rgb(p.accent))
                    .child(format!("匹配原因：{reason}")),
            )
        })
        .when(!footer.is_empty(), |item| {
            item.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(footer),
            )
        })
        .into_any_element()
}

fn render_memory_search(
    record: &ToolRecord,
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let items = value.as_array()?;
    let query = record.call.arguments["query"].as_str().unwrap_or("").trim();
    let total = items.len();

    let mut badges = Vec::new();
    if !query.is_empty() {
        badges.push(accent_badge(format!("关键词：{query}"), theme));
    }
    badges.push(subtle_badge(format!("{total} 条匹配"), theme));

    let header = meta_header(Icon::Search, "记忆检索", badges, theme);
    if items.is_empty() {
        return Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(empty_state("未找到匹配的记忆", theme))
                .into_any_element(),
        );
    }

    let p = theme.palette();
    let shown = items.iter().take(MAX_LIST_ITEMS);
    let hidden = total.saturating_sub(MAX_LIST_ITEMS);

    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(shown.map(|item| memory_card_item(item, theme)))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 条匹配未展开")),
            )
        });

    Some(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(scrollable_container(
                "memory-search-scroll",
                300.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
    )
}

fn format_memory_source(source: &Value) -> Option<String> {
    let session_id = source["session_id"].as_str().filter(|s| !s.is_empty());
    if let Some(sid) = session_id {
        let mut text = format!("来源会话 {}", short_id(sid));
        if let Some(evidence) = source["evidence"].as_u64() {
            text.push_str(&format!(" · 消息 #{evidence}"));
        }
        return Some(text);
    }
    match source["type"].as_str() {
        Some("explicit_tool") => Some("来源：对话中显式保存".to_owned()),
        Some(other) if !other.is_empty() => Some(format!("来源：{other}")),
        _ => None,
    }
}

fn render_memory_read(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let card = value.get("card")?.as_object()?;
    let p = theme.palette();

    let title = card
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("记忆详情")
        .to_owned();
    let summary = card
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let category = card
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let project = card.get("project").and_then(Value::as_str);
    let updated_at = card
        .get("updated_at")
        .and_then(Value::as_str)
        .map(format_local_time)
        .unwrap_or_default();
    let content = value["content"].as_str().unwrap_or("").trim().to_owned();
    let keywords: Vec<String> = value["keywords"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let source_text = format_memory_source(&value["source"]);

    let mut badges = Vec::new();
    if !category.is_empty() {
        badges.push(accent_badge(category, theme));
    }
    badges.push(memory_scope_badge(project, theme));
    if !updated_at.is_empty() {
        badges.push(subtle_badge(updated_at, theme));
    }

    let header = meta_header(Icon::Text, title, badges, theme);

    Some(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(!summary.is_empty() && summary != content, |box_div| {
                        box_div.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("摘要：{summary}")),
                        )
                    })
                    .when(!content.is_empty(), |box_div| {
                        box_div.child(scrollable_container(
                            "memory-read-content",
                            240.,
                            scroll,
                            scrollbar,
                            theme,
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(12.))
                                .line_height(px(19.))
                                .text_color(rgb(p.text))
                                .child(content),
                        ))
                    })
                    .when(!keywords.is_empty(), |box_div| {
                        box_div.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .children(
                                    keywords
                                        .into_iter()
                                        .map(|kw| subtle_badge(format!("#{kw}"), theme)),
                                ),
                        )
                    })
                    .when_some(source_text, |box_div, src| {
                        box_div.child(
                            div()
                                .w_full()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(src),
                        )
                    }),
            )
            .into_any_element(),
    )
}

fn render_memory_save(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> AnyElement {
    let args = &record.call.arguments;
    let p = theme.palette();

    let title = args["title"].as_str().unwrap_or("已保存记忆").to_owned();
    let category = args["category"].as_str().unwrap_or("").trim().to_owned();
    let summary = args["summary"].as_str().unwrap_or("").trim().to_owned();
    let content = args["content"].as_str().unwrap_or("").trim().to_owned();
    let global = args["global"].as_bool().unwrap_or(false);
    let keywords: Vec<String> = args["keywords"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let saved_id = record
        .result
        .trim()
        .strip_prefix("记忆已保存：")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut badges = Vec::new();
    if !category.is_empty() {
        badges.push(accent_badge(category, theme));
    }
    badges.push(if global {
        success_badge("全局", theme)
    } else {
        subtle_badge("当前项目", theme)
    });
    if let Some(id) = saved_id {
        badges.push(subtle_badge(format!("ID {}", short_id(&id)), theme));
    }

    let header = meta_header(Icon::Save, title, badges, theme);

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(header)
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap(px(5.))
                .when(!summary.is_empty(), |box_div| {
                    box_div.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child(summary.clone()),
                    )
                })
                .when(!content.is_empty() && content != summary, |box_div| {
                    box_div.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(5.))
                            .bg(rgb(p.panel))
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(scrollable_container(
                                "memory-save-content",
                                200.,
                                scroll,
                                scrollbar,
                                theme,
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(rgb(p.text))
                                    .child(content),
                            )),
                    )
                })
                .when(!keywords.is_empty(), |box_div| {
                    box_div.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(
                                keywords
                                    .into_iter()
                                    .map(|kw| subtle_badge(format!("#{kw}"), theme)),
                            ),
                    )
                }),
        )
        .into_any_element()
}

fn render_memory_delete(record: &ToolRecord, theme: ThemePreset) -> AnyElement {
    let id = record.call.arguments["id"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let mut badges = Vec::new();
    if !id.is_empty() {
        badges.push(subtle_badge(format!("ID {}", short_id(&id)), theme));
    }
    let header = meta_header(Icon::Trash, "记忆已删除", badges, theme);
    let p = theme.palette();

    div()
        .w_full()
        .min_w_0()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .child(header)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolCall;
    use serde_json::json;

    fn make_record(name: &str, arguments: Value, result: &str) -> ToolRecord {
        ToolRecord {
            call: ToolCall {
                id: "call-1".into(),
                name: name.into(),
                arguments,
            },
            result: result.into(),
            success: true,
            live_output: None,
            elapsed_ms: 0,
            change: None,
            subagent: None,
            nested_tools: Vec::new().into(),
        }
    }

    fn preview(record: &ToolRecord, theme: ThemePreset) -> Option<AnyElement> {
        let scroll = ScrollHandle::new();
        let scrollbar = ScrollbarState::default();
        render_schedule_memory_preview(record, &scroll, &scrollbar, theme)
    }

    #[test]
    fn renders_schedule_list_and_single_previews() {
        let list_record = make_record(
            "schedule_list",
            json!({}),
            r#"[{"id":"226c3044-5c4f-4494-9e1b-ebafa5678927","title":"换第12副牙套","prompt":"今天该更换第 12 副牙套了。","run_at":"2026-12-31T22:00:00+08:00","repeat":"once","enabled":true,"wake_mode":"work","self_wake":false,"model":"deepseek-flash","running":false,"last_run":null,"last_error":null}]"#,
        );
        assert!(preview(&list_record, ThemePreset::FogWhite).is_some());

        let empty_list = make_record("schedule_list", json!({}), "[]");
        assert!(preview(&empty_list, ThemePreset::DarkObsidian).is_some());

        let create_record = make_record(
            "schedule_create",
            json!({"title":"早会提醒"}),
            r#"{"id":"226c3044-5c4f-4494-9e1b-ebafa5678927","title":"早会提醒","prompt":"提醒参加早会","run_at":"2026-12-31T09:00:00+08:00","repeat":"daily","enabled":true,"wake_mode":"work","self_wake":false,"running":false}"#,
        );
        assert!(preview(&create_record, ThemePreset::FogWhite).is_some());

        let delete_record = make_record(
            "schedule_delete",
            json!({"id":"226c3044-5c4f-4494-9e1b-ebafa5678927"}),
            "日程已删除",
        );
        assert!(preview(&delete_record, ThemePreset::FogWhite).is_some());
    }

    #[test]
    fn renders_memory_tool_previews() {
        let search_record = make_record(
            "memory_search",
            json!({"query":"牙套"}),
            r#"[{"id":"a1b2c3d4-0000-0000-0000-000000000000","title":"牙套更换计划","summary":"每10天更换一副","category":"生活提醒","project":null,"updated_at":"2026-12-07T02:00:00+08:00","reason":"标题匹配"}]"#,
        );
        assert!(preview(&search_record, ThemePreset::FogWhite).is_some());

        let read_record = make_record(
            "memory_read",
            json!({"id":"a1b2c3d4-0000-0000-0000-000000000000"}),
            r#"{"card":{"id":"a1b2c3d4-0000-0000-0000-000000000000","title":"牙套更换计划","summary":"每10天更换一副","category":"生活提醒","project":"/Users/ygy/Workspace/gpui-glint","updated_at":"2026-12-07T02:00:00+08:00"},"content":"第12副于12月31日更换。","keywords":["牙套","日程"],"source":{"type":"explicit_tool"}}"#,
        );
        assert!(preview(&read_record, ThemePreset::DarkObsidian).is_some());

        let save_record = make_record(
            "memory_save",
            json!({"title":"饮食偏好","summary":"不吃香菜","content":"点餐时避免香菜","category":"饮食偏好","keywords":["香菜"],"global":true}),
            "记忆已保存：a1b2c3d4-0000-0000-0000-000000000000",
        );
        assert!(preview(&save_record, ThemePreset::FogWhite).is_some());
    }

    #[test]
    fn returns_none_for_invalid_json_or_unrelated_tools() {
        let bad_json = make_record("schedule_list", json!({}), "not json");
        assert!(preview(&bad_json, ThemePreset::FogWhite).is_none());

        let other = make_record("read_file", json!({}), "{}");
        assert!(preview(&other, ThemePreset::FogWhite).is_none());
    }
}
