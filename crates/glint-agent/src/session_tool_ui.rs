use crate::tools::ToolRecord;
use chrono::{DateTime, Local};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use gpui_glint::components::{Icon, Scrollbar, ScrollbarState};
use gpui_glint::paths::display_path;
use gpui_glint::theme::ThemePreset;
use serde_json::Value;
use std::path::Path;

const MAX_MESSAGES_SHOWN: usize = 40;
const MAX_ITEMS_SHOWN: usize = 60;
const MAX_MESSAGE_PREVIEW_CHARS: usize = 1600;
const MAX_SNAPSHOT_PREVIEW_CHARS: usize = 1800;

/// Renders a structured preview for session tool outputs,
/// returning `None` when the output should fall back to the standard text viewer.
pub(super) fn render_session_tool_preview(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let value: Value = serde_json::from_str(record.result.trim()).ok()?;
    let content = match record.call.name.as_str() {
        "session_search" => render_session_search(&value, scroll, scrollbar, theme)?,
        "session_read" => render_session_read(&value, scroll, scrollbar, theme)?,
        "session_changes" => render_session_changes(&value, scroll, scrollbar, theme)?,
        "session_trajectory" => render_session_trajectory(&value, scroll, scrollbar, theme)?,
        _ => return None,
    };

    Some(
        div()
            .debug_selector(|| "session-tool-preview".into())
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
    let trimmed = id.trim();
    let short: String = trimmed.chars().take(8).collect();
    if short.is_empty() {
        "会话".to_owned()
    } else {
        short
    }
}

fn format_local_time(raw: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return dt
            .with_timezone(&Local)
            .format("%m-%d %H:%M")
            .to_string();
    }
    raw.to_owned()
}

fn truncate_preview(text: &str, max_chars: usize) -> (String, usize) {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    let remaining = chars.count();
    (taken, remaining)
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
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(icon.render(13.).text_color(rgb(p.accent)))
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
                .debug_selector(|| "session-tool-scrollbar".into())
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .bottom(px(4.))
                .child(Scrollbar::vertical(scroll, scrollbar).theme(theme).render()),
        )
        .into_any_element()
}

fn render_session_search(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let hits = value["sessions"].as_array()?;
    let p = theme.palette();
    let mut badges = vec![accent_badge(format!("{} 个会话", hits.len()), theme)];
    if value["next"].is_object() {
        badges.push(subtle_badge("还有更多", theme));
    }
    let mut list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(meta_header(Icon::Search, "项目历史会话", badges, theme));
    if hits.is_empty() {
        list = list.child(
            div()
                .text_color(rgb(p.text_muted))
                .child("未找到匹配的历史会话"),
        );
    }
    for hit in hits.iter().take(15) {
        let time = format_local_time(hit["updated"].as_str().unwrap_or_default());
        let role = if hit["role"] == "User" {
            "用户"
        } else {
            "助手"
        };
        let title = hit["title"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or("未命名会话");
        list = list.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(format!("{time} · {role} #{}", hit["ordinal"])),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .child(hit["preview"].as_str().unwrap_or_default().to_owned()),
                ),
        );
    }
    Some(scrollable_container(
        "session-search-results",
        320.,
        scroll,
        scrollbar,
        theme,
        list,
    ))
}

fn trajectory_status_badge(status: &str, theme: ThemePreset) -> gpui::Div {
    match status {
        "success" => success_badge("成功", theme),
        "failed" => warning_badge("失败", theme),
        "running" => accent_badge("执行中", theme),
        _ => subtle_badge(status.to_owned(), theme),
    }
}

fn render_session_trajectory(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let entries = value.get("entries")?.as_array()?;
    let p = theme.palette();
    let session_id = value["session_id"].as_str().unwrap_or("");
    let title = value["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("会话 {}", short_id(session_id)));
    let filter = value["status"].as_str().unwrap_or("all");
    let total = value["total"].as_u64().unwrap_or(entries.len() as u64);
    let all_total = value["all_total"].as_u64().unwrap_or(total);
    let offset = value["offset"].as_u64().unwrap_or(0);

    let mut badges = vec![accent_badge(format!("{total} 条轨迹"), theme)];
    if filter != "all" {
        let label = if filter == "success" { "仅成功" } else { "仅失败" };
        badges.push(subtle_badge(label, theme));
    }
    if all_total != total {
        badges.push(subtle_badge(format!("全部 {all_total}"), theme));
    }
    if offset > 0 {
        badges.push(subtle_badge(format!("从 #{offset}"), theme));
    }
    if value["next"].is_object() {
        badges.push(subtle_badge("还有更多", theme));
    }

    let root = div()
        .debug_selector(|| "session-trajectory-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(meta_header(Icon::Search, format!("会话轨迹 · {title}"), badges, theme));

    if entries.is_empty() {
        return Some(
            root.child(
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
                    .child("没有匹配的轨迹记录"),
            )
            .into_any_element(),
        );
    }

    let hidden = entries.len().saturating_sub(MAX_ITEMS_SHOWN);
    let rows = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(entries.iter().take(MAX_ITEMS_SHOWN).map(|entry| {
            let index = entry["index"].as_u64().unwrap_or(0);
            let tool = entry["tool"].as_str().unwrap_or("工具").to_owned();
            let status = entry["status"].as_str().unwrap_or("");
            let live = entry["live"].as_bool().unwrap_or(false);
            let message = entry["message"].as_u64();
            let elapsed = entry["elapsed_ms"].as_u64().unwrap_or(0);
            let depth = entry["depth"].as_u64().unwrap_or(0);
            let call_id = entry["call_id"].as_str().unwrap_or("");
            let arguments = entry["arguments"].as_str().unwrap_or("");
            let result = entry["result"].as_str().unwrap_or("");
            let (arguments_preview, arguments_omitted) = truncate_preview(arguments, 400);
            let (result_preview, result_omitted) = truncate_preview(result, 600);

            let mut header_row = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(subtle_badge(format!("#{index}"), theme))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(tool),
                )
                .child(trajectory_status_badge(status, theme));
            if live {
                header_row = header_row.child(accent_badge("本轮实时", theme));
            }
            if let Some(message) = message {
                header_row = header_row.child(subtle_badge(format!("消息 #{message}"), theme));
            }
            if depth > 0 {
                header_row = header_row.child(subtle_badge(format!("层级 {depth}"), theme));
            }
            if elapsed > 0 {
                header_row = header_row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(format!("{elapsed} ms")),
                );
            }

            let mut card = div()
                .w_full()
                .min_w_0()
                .px_3()
                .py(px(8.))
                .rounded(px(7.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(header_row);
            if !call_id.is_empty() {
                card = card.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!("call_id · {call_id}")),
                );
            }
            if !arguments_preview.is_empty() && arguments_preview != "{}" {
                card = card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "参数：{}{}",
                            arguments_preview,
                            if arguments_omitted > 0 {
                                format!(" …(+{arguments_omitted} 字)")
                            } else {
                                String::new()
                            }
                        )),
                );
            }
            if !result_preview.is_empty() {
                card = card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(11.5))
                        .line_height(px(17.))
                        .text_color(rgb(p.text))
                        .child(format!(
                            "结果：{}{}",
                            result_preview,
                            if result_omitted > 0 {
                                format!(" …(+{result_omitted} 字)")
                            } else {
                                String::new()
                            }
                        )),
                );
            }
            card
        }));

    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(rows)
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 条轨迹未展开")),
            )
        });

    Some(
        root.child(scrollable_container(
            "session-trajectory-scroll",
            320.,
            scroll,
            scrollbar,
            theme,
            list,
        ))
        .into_any_element(),
    )
}

fn render_session_read(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let messages = value.get("messages")?.as_array()?;
    let session_id = value["session_id"].as_str().unwrap_or("");
    let title = value["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("会话 {}", short_id(session_id)));
    let project = value["project"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let total_messages = value["total_messages"].as_u64();
    let include_tools = value["include_tools"].as_bool().unwrap_or(false);
    let next = value.get("next").filter(|v| v.is_object());

    let mut badges = Vec::new();
    if !session_id.is_empty() {
        badges.push(subtle_badge(format!("#{}", short_id(session_id)), theme));
    }
    if let (Some(first), Some(last)) = (
        messages.first().and_then(|m| m["ordinal"].as_u64()),
        messages.last().and_then(|m| m["ordinal"].as_u64()),
    ) {
        let range = if first == last {
            format!("#{first}")
        } else {
            format!("#{first}–{last}")
        };
        let label = match total_messages {
            Some(total) => format!("消息 {range} / 共 {total} 条"),
            None => format!("消息 {range}"),
        };
        badges.push(accent_badge(label, theme));
    } else if let Some(total) = total_messages {
        badges.push(subtle_badge(format!("共 {total} 条消息"), theme));
    }
    if include_tools {
        badges.push(subtle_badge("含工具记录", theme));
    }
    if let Some(next_obj) = next {
        let next_msg = next_obj["start_message"].as_u64().unwrap_or(0);
        let next_off = next_obj["start_offset"].as_u64().unwrap_or(0);
        let label = if next_off > 0 {
            format!("分页 · #{next_msg} 续读")
        } else {
            format!("分页 · 后续自 #{next_msg}")
        };
        badges.push(warning_badge(label, theme));
    } else if !messages.is_empty() {
        badges.push(success_badge("已至末尾", theme));
    }

    let p = theme.palette();
    let mut root = div()
        .debug_selector(|| "session-read-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(meta_header(Icon::Text, title, badges, theme));

    if let Some(proj) = project {
        root = root.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(11.))
                .text_color(rgb(p.text_muted))
                .child(Icon::Folder.render(11.).flex_shrink_0())
                .child(div().min_w_0().truncate().child(display_path(Path::new(proj)))),
        );
    }

    if messages.is_empty() {
        return Some(
            root.child(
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
                    .child("该范围没有可展示的会话消息"),
            )
            .into_any_element(),
        );
    }

    let hidden = messages.len().saturating_sub(MAX_MESSAGES_SHOWN);
    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(messages.iter().take(MAX_MESSAGES_SHOWN).map(|msg| {
            let ordinal = msg["ordinal"].as_u64().unwrap_or(0);
            let role = msg["role"].as_str().unwrap_or("");
            let is_user = role.eq_ignore_ascii_case("user");
            let role_label = if is_user {
                "用户"
            } else if role.eq_ignore_ascii_case("agent") || role.eq_ignore_ascii_case("assistant") {
                "助手"
            } else if role.is_empty() {
                "消息"
            } else {
                role
            };
            let time = msg["time"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(format_local_time);
            let offset = msg["offset"].as_u64().unwrap_or(0);
            let end_offset = msg["end_offset"].as_u64().unwrap_or(0);
            let total_chars = msg["total_chars"].as_u64().unwrap_or(0);
            let image_count = msg["image_count"].as_u64().unwrap_or(0);
            let tool_count = msg["tool_count"].as_u64().unwrap_or(0);
            let raw_content = msg["content"].as_str().unwrap_or("");
            let (preview, omitted_chars) =
                truncate_preview(raw_content.trim(), MAX_MESSAGE_PREVIEW_CHARS);

            let is_sliced = offset > 0 || (total_chars > 0 && end_offset < total_chars);

            let mut header_row = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(subtle_badge(format!("#{ordinal}"), theme))
                .child(if is_user {
                    accent_badge(role_label.to_owned(), theme)
                } else {
                    subtle_badge(role_label.to_owned(), theme)
                });
            if let Some(ts) = time {
                header_row = header_row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(ts),
                );
            }
            if tool_count > 0 {
                header_row =
                    header_row.child(subtle_badge(format!("{tool_count} 次工具"), theme));
            }
            if image_count > 0 {
                header_row =
                    header_row.child(subtle_badge(format!("{image_count} 张图片"), theme));
            }
            if is_sliced {
                header_row = header_row.child(warning_badge(
                    format!("片段 {offset}–{end_offset} / {total_chars} 字"),
                    theme,
                ));
            }

            let body = if preview.is_empty() {
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(if tool_count > 0 {
                        "（本条消息主要包含工具调用记录）"
                    } else {
                        "（无文本内容）"
                    })
                    .into_any_element()
            } else {
                let mut col = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(18.5))
                            .text_color(rgb(p.text))
                            .child(preview),
                    );
                if omitted_chars > 0 {
                    col = col.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("… 卡片内已折叠其余 {omitted_chars} 个字符")),
                    );
                }
                col.into_any_element()
            };

            div()
                .w_full()
                .min_w_0()
                .px_3()
                .py(px(8.))
                .rounded(px(7.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(header_row)
                .child(body)
        }))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 条消息未展开")),
            )
        });

    Some(
        root.child(scrollable_container(
            "session-read-scroll",
            320.,
            scroll,
            scrollbar,
            theme,
            list,
        ))
        .into_any_element(),
    )
}

fn journal_status_badge(status: &str, reverted: bool, theme: ThemePreset) -> gpui::Div {
    if reverted {
        return subtle_badge("已撤销", theme);
    }
    match status {
        "live" => accent_badge("本轮实时", theme),
        "committed" => success_badge("已提交", theme),
        "prepared" => warning_badge("待核对", theme),
        "uncertain" => warning_badge("状态待确认", theme),
        "failed" => warning_badge("写入异常", theme),
        _ => subtle_badge(status.to_owned(), theme),
    }
}

fn render_session_changes(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    if value.get("change_id").and_then(Value::as_str).is_some() {
        return render_change_snapshot(value, scroll, scrollbar, theme);
    }
    let paths = value.get("paths")?.as_array()?;
    let p = theme.palette();
    let t = theme.tokens();

    let session_id = value["session_id"].as_str().unwrap_or("");
    let title = value["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("会话变更 · {}", short_id(session_id)));
    let total_changes = value["total_changes"].as_u64().unwrap_or(0);
    let active_changes = value["active_changes"].as_u64().unwrap_or(0);
    let alerts = value
        .get("alerts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let records = value.get("records").and_then(Value::as_array);

    let mut badges = vec![
        accent_badge(format!("共 {total_changes} 次写入"), theme),
        success_badge(format!("生效 {active_changes}"), theme),
    ];
    if !alerts.is_empty() {
        badges.push(warning_badge(format!("{} 条告警", alerts.len()), theme));
    }

    let mut root = div()
        .debug_selector(|| "session-changes-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(meta_header(Icon::Pencil, title, badges, theme));

    if !alerts.is_empty() {
        let mut warn_box = div()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(px(6.))
            .bg(rgb(t.warning_tint))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_1();
        for alert in alerts.iter().take(6) {
            let label = alert["label"]
                .as_str()
                .or_else(|| alert["path"].as_str())
                .unwrap_or("文件");
            let flag = alert["flag"].as_str().unwrap_or("写入内容存在异常变化");
            warn_box = warn_box.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(t.warning))
                    .child(format!("{label}：{flag}")),
            );
        }
        root = root.child(warn_box);
    }

    if let Some(records) = records {
        if records.is_empty() {
            return Some(
                root.child(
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
                        .child("没有匹配该路径的写入记录"),
                )
                .into_any_element(),
            );
        }
        let hidden = records.len().saturating_sub(MAX_ITEMS_SHOWN);
        let list = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(records.iter().take(MAX_ITEMS_SHOWN).map(|rec| {
                let label = rec["label"]
                    .as_str()
                    .or_else(|| rec["path"].as_str())
                    .unwrap_or("文件")
                    .to_owned();
                let tool = rec["tool"].as_str().unwrap_or("write").to_owned();
                let msg_no = rec["message"].as_u64();
                let added = rec["added"].as_u64().unwrap_or(0);
                let removed = rec["removed"].as_u64().unwrap_or(0);
                let reverted = rec["reverted"].as_bool().unwrap_or(false);
                let status = rec["journal_status"].as_str().unwrap_or("committed");
                let change_id = rec["change_id"].as_str().unwrap_or("");
                let flag = rec["flag"].as_str().map(str::to_owned);

                div()
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .rounded(px(7.))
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
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .child(label),
                            )
                            .child(subtle_badge(tool, theme))
                            .child(journal_status_badge(status, reverted, theme))
                            .when_some(msg_no, |row, n| row.child(subtle_badge(format!("#{n}"), theme)))
                            .when(!change_id.is_empty(), |row| {
                                row.child(subtle_badge(short_id(change_id), theme))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .font_family("monospace")
                                    .child(div().text_color(rgb(t.success)).child(format!("+{added}")))
                                    .child(div().text_color(rgb(t.danger)).child(format!("-{removed}"))),
                            ),
                    )
                    .when_some(flag, |card, text| {
                        card.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(t.warning))
                                .child(text),
                        )
                    })
            }))
            .when(hidden > 0, |list| {
                list.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!("另有 {hidden} 条写入记录未展开")),
                )
            });

        return Some(
            root.child(scrollable_container(
                "session-changes-records-scroll",
                300.,
                scroll,
                scrollbar,
                theme,
                list,
            ))
            .into_any_element(),
        );
    }

    if paths.is_empty() {
        return Some(
            root.child(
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
                    .child("本次会话尚无文件写入记录"),
            )
            .into_any_element(),
        );
    }

    let hidden = paths.len().saturating_sub(MAX_ITEMS_SHOWN);
    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(paths.iter().take(MAX_ITEMS_SHOWN).map(|item| {
            let label = item["label"]
                .as_str()
                .or_else(|| item["path"].as_str())
                .unwrap_or("文件")
                .to_owned();
            let count = item["records"].as_u64().unwrap_or(0);
            let reverted = item["reverted_records"].as_u64().unwrap_or(0);
            let delta = item["delta_chars"].as_i64().unwrap_or(0);
            let flagged = item["flagged"].as_u64().unwrap_or(0);
            let delta_text = if delta >= 0 {
                format!("+{delta} 字")
            } else {
                format!("{delta} 字")
            };

            div()
                .w_full()
                .min_w_0()
                .px_3()
                .py_2()
                .rounded(px(7.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(label),
                )
                .child(subtle_badge(format!("{count} 次写入"), theme))
                .when(reverted > 0, |row| {
                    row.child(subtle_badge(format!("撤销 {reverted}"), theme))
                })
                .when(flagged > 0, |row| {
                    row.child(warning_badge(format!("告警 {flagged}"), theme))
                })
                .child(
                    div()
                        .text_size(px(11.))
                        .font_family("monospace")
                        .text_color(rgb(if delta >= 0 { t.success } else { t.danger }))
                        .child(delta_text),
                )
        }))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 个文件未展开")),
            )
        });

    Some(
        root.child(scrollable_container(
            "session-changes-paths-scroll",
            300.,
            scroll,
            scrollbar,
            theme,
            list,
        ))
        .into_any_element(),
    )
}

fn render_change_snapshot(
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let p = theme.palette();
    let t = theme.tokens();
    let code_colors = theme.code_colors();

    let label = value["label"]
        .as_str()
        .or_else(|| value["path"].as_str())
        .unwrap_or("写入快照")
        .to_owned();
    let tool = value["tool"].as_str().unwrap_or("write").to_owned();
    let status = value["journal_status"].as_str().unwrap_or("committed");
    let reverted = value["reverted"].as_bool().unwrap_or(false);
    let added = value["added"].as_u64().unwrap_or(0);
    let removed = value["removed"].as_u64().unwrap_or(0);

    let badges = vec![
        subtle_badge(tool, theme),
        journal_status_badge(status, reverted, theme),
        badge(format!("+{added} / -{removed}"), p.surface_subtle, p.text_muted),
    ];

    let render_pane = |heading: &'static str, pane: Option<&Value>| -> gpui::Div {
        let mut box_div = div()
            .w_full()
            .min_w_0()
            .rounded(px(6.))
            .bg(rgb(code_colors.surface))
            .border_1()
            .border_color(rgb(code_colors.border))
            .overflow_hidden()
            .flex()
            .flex_col();
        let meta = match pane {
            Some(obj) => {
                let off = obj["offset"].as_u64().unwrap_or(0);
                let end = obj["end_offset"].as_u64().unwrap_or(0);
                let total = obj["chars"].as_u64().unwrap_or(0);
                format!("{heading} · {off}–{end} / {total} 字")
            }
            None => format!("{heading} · 新建文件（无原内容）"),
        };
        box_div = box_div.child(
            div()
                .px_2p5()
                .py(px(4.))
                .bg(rgb(code_colors.head))
                .border_b_1()
                .border_color(rgb(code_colors.border))
                .text_size(px(11.))
                .text_color(rgb(code_colors.comment))
                .child(meta),
        );
        if let Some(obj) = pane {
            let raw = obj["content"].as_str().unwrap_or("");
            let (snippet, omitted) = truncate_preview(raw, MAX_SNAPSHOT_PREVIEW_CHARS);
            box_div = box_div.child(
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
        }
        box_div
    };

    let content = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(render_pane("写入前 (before)", value.get("before").filter(|v| v.is_object())))
        .child(render_pane("写入后 (after)", value.get("after").filter(|v| v.is_object())));

    Some(
        div()
            .debug_selector(|| "session-change-snapshot-preview".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(meta_header(Icon::Pencil, label, badges, theme))
            .child(scrollable_container(
                "session-change-snapshot-scroll",
                320.,
                scroll,
                scrollbar,
                theme,
                content,
            ))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolCall;

    fn sample_record(name: &str, args: Value, result: Value) -> ToolRecord {
        let mut record = crate::tools::rejected(
            ToolCall {
                id: "call-session-1".into(),
                name: name.into(),
                arguments: args,
            },
            result.to_string(),
        );
        record.success = true;
        record
    }

    #[test]
    fn renders_session_read_and_session_changes_variants() {
        let scroll = ScrollHandle::new();
        let scrollbar = ScrollbarState::default();

        for sessions in [
            serde_json::json!([]),
            serde_json::json!([{"title":"测试","role":"User","ordinal":3,"preview":"核对报错"}]),
        ] {
            let found = sample_record(
                "session_search",
                serde_json::json!({}),
                serde_json::json!({"sessions":sessions}),
            );
            assert!(
                render_session_tool_preview(&found, &scroll, &scrollbar, ThemePreset::DarkAmber)
                    .is_some()
            );
        }
        let read_rec = sample_record(
            "session_read",
            serde_json::json!({"session_id": "b776857b-105c-4495-9e8c-e68b7d64756e"}),
            serde_json::json!({
                "session_id": "b776857b-105c-4495-9e8c-e68b7d64756e",
                "title": "核对今日报错起始时间",
                "project": "/workspace/kim",
                "total_messages": 12,
                "include_tools": true,
                "messages": [
                    {
                        "ordinal": 0,
                        "role": "User",
                        "time": "2026-12-08T12:30:00Z",
                        "content": "帮我排查一下 500 报错",
                        "offset": 0,
                        "end_offset": 13,
                        "total_chars": 13,
                        "image_count": 0,
                        "tool_count": 0
                    },
                    {
                        "ordinal": 1,
                        "role": "Agent",
                        "time": "2026-12-08T12:31:00Z",
                        "content": "已定位根因",
                        "offset": 0,
                        "end_offset": 5,
                        "total_chars": 5,
                        "image_count": 0,
                        "tool_count": 4
                    }
                ],
                "next": null
            }),
        );
        assert!(
            render_session_tool_preview(&read_rec, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_some()
        );

        let changes_rec = sample_record(
            "session_changes",
            serde_json::json!({}),
            serde_json::json!({
                "session_id": "b776857b-105c-4495-9e8c-e68b7d64756e",
                "title": "修复表格主题",
                "total_changes": 2,
                "active_changes": 2,
                "paths": [
                    {
                        "path": "src/components/table.rs",
                        "label": "src/components/table.rs",
                        "records": 2,
                        "reverted_records": 0,
                        "delta_chars": 120,
                        "flagged": 0
                    }
                ],
                "alerts": []
            }),
        );
        assert!(
            render_session_tool_preview(&changes_rec, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_some()
        );

        let trajectory_rec = sample_record(
            "session_trajectory",
            serde_json::json!({"status": "failed", "offset": 5, "limit": 2}),
            serde_json::json!({
                "session_id": "b776857b-105c-4495-9e8c-e68b7d64756e",
                "title": "核对今日报错起始时间",
                "status": "failed",
                "total": 2,
                "all_total": 9,
                "offset": 5,
                "limit": 2,
                "entries": [
                    {
                        "index": 5,
                        "message": 3,
                        "live": true,
                        "depth": 1,
                        "call_id": "call-7",
                        "tool": "run_command",
                        "status": "failed",
                        "success": false,
                        "elapsed_ms": 1234,
                        "arguments": "{\"program\":\"cargo\"}",
                        "arguments_chars": 19,
                        "arguments_truncated": false,
                        "result": "exit: 1\nboom",
                        "result_chars": 12,
                        "result_truncated": false
                    },
                    {
                        "index": 6,
                        "message": 4,
                        "live": false,
                        "depth": 0,
                        "call_id": "call-8",
                        "tool": "read_file",
                        "status": "failed",
                        "success": false,
                        "elapsed_ms": 12,
                        "arguments": "{}",
                        "arguments_chars": 2,
                        "arguments_truncated": false,
                        "result": "未执行：已取消",
                        "result_chars": 8,
                        "result_truncated": false
                    }
                ],
                "next": {"offset": 7, "limit": 2, "status": "failed"}
            }),
        );
        assert!(
            render_session_tool_preview(
                &trajectory_rec,
                &scroll,
                &scrollbar,
                ThemePreset::DarkAmber
            )
            .is_some()
        );

        let empty_trajectory = sample_record(
            "session_trajectory",
            serde_json::json!({"status": "success"}),
            serde_json::json!({
                "session_id": "b776857b-105c-4495-9e8c-e68b7d64756e",
                "title": "",
                "status": "success",
                "total": 0,
                "all_total": 3,
                "offset": 0,
                "limit": 20,
                "entries": [],
                "next": null
            }),
        );
        assert!(
            render_session_tool_preview(
                &empty_trajectory,
                &scroll,
                &scrollbar,
                ThemePreset::DarkAmber
            )
            .is_some()
        );

        let mut broken = read_rec;
        broken.result = "invalid".into();
        assert!(
            render_session_tool_preview(&broken, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_none()
        );
    }
}
