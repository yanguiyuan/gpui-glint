use crate::tools::ToolRecord;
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

const MAX_LIST_ITEMS: usize = 60;
const MAX_RENDERED_LINES: usize = 240;

/// Renders a structured preview for `skill_list` and `skill_read` tool outputs,
/// returning `None` when the output should fall back to the standard text viewer.
pub(super) fn render_skill_tool_preview(
    record: &ToolRecord,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let value: Value = serde_json::from_str(record.result.trim()).ok()?;
    let content = match record.call.name.as_str() {
        "skill_list" => render_skill_list(record, &value, scroll, scrollbar, theme)?,
        "skill_read" => render_skill_read(record, &value, scroll, scrollbar, theme)?,
        _ => return None,
    };

    Some(
        div()
            .debug_selector(|| "skill-tool-preview".into())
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
                .debug_selector(|| "skill-tool-scrollbar".into())
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .bottom(px(4.))
                .child(Scrollbar::vertical(scroll, scrollbar).theme(theme).render()),
        )
        .into_any_element()
}

fn source_label(source: &str) -> (&'static str, bool) {
    match source {
        "project" | "workspace" => ("项目", true),
        "user" | "global" => ("用户", false),
        "builtin" | "system" => ("内置", false),
        _ => ("本地", false),
    }
}

fn render_skill_list(
    record: &ToolRecord,
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let skills = value.get("skills")?.as_array()?;
    let next_offset = value.get("next_offset").and_then(Value::as_u64);
    let warnings: Vec<&str> = value
        .get("warnings")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();

    let query = record
        .call
        .arguments
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let title = if query.is_empty() {
        "可用技能目录".to_owned()
    } else {
        format!("技能搜索 · \"{query}\"")
    };

    let mut badges = Vec::new();
    if next_offset.is_some() {
        badges.push(accent_badge(
            format!("已显示 {} 项 · 还有更多", skills.len()),
            theme,
        ));
    } else {
        badges.push(subtle_badge(format!("共 {} 项", skills.len()), theme));
    }
    if !warnings.is_empty() {
        badges.push(warning_badge(format!("{} 条提示", warnings.len()), theme));
    }

    let p = theme.palette();
    let t = theme.tokens();
    let header = meta_header(Icon::Workflow, title, badges, theme);

    let mut root = div()
        .debug_selector(|| "skill-list-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(header);

    if !warnings.is_empty() {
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
        for warning in warnings {
            warn_box = warn_box.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(t.warning))
                    .child(warning.to_owned()),
            );
        }
        root = root.child(warn_box);
    }

    if skills.is_empty() {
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
                    .child("未匹配到启用中的技能"),
            )
            .into_any_element(),
        );
    }

    let hidden = skills.len().saturating_sub(MAX_LIST_ITEMS);
    let list = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(skills.iter().take(MAX_LIST_ITEMS).map(|item| {
            let name = item["name"].as_str().unwrap_or("未命名技能").to_owned();
            let description = item["description"].as_str().unwrap_or("").trim().to_owned();
            let compatibility = item["compatibility"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let source = item["source"].as_str().unwrap_or("");
            let (src_text, is_accent) = source_label(source);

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
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child(name),
                        )
                        .child(if is_accent {
                            accent_badge(src_text, theme)
                        } else {
                            subtle_badge(src_text, theme)
                        })
                        .when_some(compatibility, |row, compat| {
                            row.child(subtle_badge(compat, theme))
                        }),
                )
                .when(!description.is_empty(), |card| {
                    card.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(p.text_muted))
                            .child(description),
                    )
                })
        }))
        .when(hidden > 0, |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("另有 {hidden} 项未展开")),
            )
        });

    Some(
        root.child(scrollable_container(
            "skill-list-scroll",
            300.,
            scroll,
            scrollbar,
            theme,
            list,
        ))
        .into_any_element(),
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct FrontmatterMeta {
    description: Option<String>,
    compatibility: Option<String>,
    allowed_tools: Option<String>,
}

/// Parses `"123: line text"` lines returned by `skill_read`, returning
/// `(line_number, text)` pairs and overall `(start_line, end_line)`.
fn parse_numbered_lines(raw: &str) -> (Vec<(Option<usize>, String)>, Option<(usize, usize)>) {
    let mut lines = Vec::new();
    let mut first_no = None;
    let mut last_no = None;
    for raw_line in raw.lines() {
        if let Some((num_part, rest)) = raw_line.split_once(": ")
            && !num_part.is_empty()
            && num_part.bytes().all(|b| b.is_ascii_digit())
            && let Ok(num) = num_part.parse::<usize>()
        {
            first_no.get_or_insert(num);
            last_no = Some(num);
            lines.push((Some(num), rest.to_owned()));
            continue;
        }
        lines.push((None, raw_line.to_owned()));
    }
    let range = first_no.zip(last_no);
    (lines, range)
}

/// Extracts YAML frontmatter metadata from the beginning of a markdown file and
/// returns `(metadata, body_start_index)`.
fn extract_frontmatter(lines: &[(Option<usize>, String)]) -> (FrontmatterMeta, usize) {
    let Some((_, first)) = lines.first() else {
        return (FrontmatterMeta::default(), 0);
    };
    if first.trim_start_matches('\u{feff}').trim() != "---" {
        return (FrontmatterMeta::default(), 0);
    }
    let mut end_idx = None;
    for (idx, (_, line)) in lines.iter().enumerate().skip(1) {
        if line.trim() == "---" {
            end_idx = Some(idx);
            break;
        }
    }
    let Some(end_idx) = end_idx else {
        return (FrontmatterMeta::default(), 0);
    };
    let mut meta = FrontmatterMeta::default();
    for (_, line) in &lines[1..end_idx] {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once(':') else {
            continue;
        };
        let val = val
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .trim()
            .to_owned();
        if val.is_empty() || val == "|" || val == ">" {
            continue;
        }
        match key.trim() {
            "description" => meta.description = Some(val),
            "compatibility" => meta.compatibility = Some(val),
            "allowed-tools" => meta.allowed_tools = Some(val),
            _ => {}
        }
    }
    let mut body_start = end_idx + 1;
    while body_start < lines.len() && lines[body_start].1.trim().is_empty() {
        body_start += 1;
    }
    (meta, body_start)
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn render_skill_read(
    record: &ToolRecord,
    value: &Value,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
) -> Option<AnyElement> {
    let content = value.get("content")?.as_str()?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| record.call.arguments.get("name").and_then(Value::as_str))
        .unwrap_or("技能说明")
        .to_owned();
    let path = value
        .get("path")
        .and_then(Value::as_str)
        .or_else(|| record.call.arguments.get("path").and_then(Value::as_str))
        .unwrap_or("SKILL.md")
        .to_owned();
    let skill_root = value
        .get("skill_root")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let total_lines = value
        .get("total_lines")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let next_line = value
        .get("next_line")
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let (parsed_lines, range) = parse_numbered_lines(content);
    let is_md = is_markdown_path(&path);
    let (meta, body_start) = if is_md {
        extract_frontmatter(&parsed_lines)
    } else {
        (FrontmatterMeta::default(), 0)
    };

    let mut badges = vec![accent_badge(path.clone(), theme)];
    if let Some((start, end)) = range {
        let range_label = match total_lines {
            Some(total) if start == 1 && end >= total => format!("共 {total} 行"),
            Some(total) => format!("L{start}–{end} / {total}"),
            None => format!("L{start}–{end}"),
        };
        badges.push(subtle_badge(range_label, theme));
    } else if let Some(total) = total_lines {
        badges.push(subtle_badge(format!("共 {total} 行"), theme));
    }

    if let Some(next) = next_line {
        badges.push(warning_badge(format!("分页 · 后续自 L{next}"), theme));
    } else if range.is_some_and(|(s, _)| s == 1) {
        badges.push(success_badge("已读完整", theme));
    }
    if let Some(compat) = &meta.compatibility {
        badges.push(subtle_badge(compat.clone(), theme));
    }

    let p = theme.palette();
    let header = meta_header(Icon::Workflow, name, badges, theme);

    let mut root = div()
        .debug_selector(|| "skill-read-preview".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(header);

    if let Some(desc) = &meta.description {
        root = root.child(
            div()
                .w_full()
                .min_w_0()
                .px_3()
                .py(px(6.))
                .rounded(px(6.))
                .bg(rgb(p.surface_subtle))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(rgb(p.text_muted))
                .child(desc.clone()),
        );
    }

    if let Some(root_path) = skill_root {
        let full = Path::new(root_path).join(&path);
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
                .child(div().min_w_0().truncate().child(display_path(&full))),
        );
    }

    let body_slice = &parsed_lines[body_start..];
    let body_view = if is_md {
        render_markdown_body(body_slice, theme)
    } else {
        render_code_body(body_slice, theme)
    };

    let card = div()
        .w_full()
        .min_w_0()
        .rounded(px(7.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .px_3()
        .py(px(10.))
        .child(body_view);

    Some(
        root.child(scrollable_container(
            "skill-read-scroll",
            300.,
            scroll,
            scrollbar,
            theme,
            card,
        ))
        .into_any_element(),
    )
}

fn clean_inline_markdown(line: &str) -> String {
    // Keep inline code readable and strip raw `**` markers for clean scannable prose.
    line.replace("**", "")
}

fn render_markdown_body(lines: &[(Option<usize>, String)], theme: ThemePreset) -> gpui::Div {
    let p = theme.palette();
    let code_colors = theme.code_colors();
    let mut container = div().w_full().min_w_0().flex().flex_col().gap(px(5.));

    let limit = lines.len().min(MAX_RENDERED_LINES);
    let mut idx = 0;
    while idx < limit {
        let raw = lines[idx].1.as_str();
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        // Fenced code block
        if let Some(lang_rest) = trimmed.strip_prefix("```") {
            let lang = lang_rest.trim().to_owned();
            idx += 1;
            let mut code_lines = Vec::new();
            while idx < limit {
                if lines[idx].1.trim().starts_with("```") {
                    idx += 1;
                    break;
                }
                code_lines.push(lines[idx].1.as_str());
                idx += 1;
            }
            let code_text = code_lines.join("\n");
            let mut block = div()
                .w_full()
                .min_w_0()
                .rounded(px(6.))
                .bg(rgb(code_colors.surface))
                .border_1()
                .border_color(rgb(code_colors.border))
                .overflow_hidden()
                .flex()
                .flex_col();
            if !lang.is_empty() {
                block = block.child(
                    div()
                        .px(px(8.))
                        .py(px(3.))
                        .bg(rgb(code_colors.head))
                        .border_b_1()
                        .border_color(rgb(code_colors.border))
                        .text_size(px(10.5))
                        .font_family("monospace")
                        .text_color(rgb(code_colors.comment))
                        .child(lang),
                );
            }
            block = block.child(
                div()
                    .px(px(9.))
                    .py(px(7.))
                    .font_family("monospace")
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(code_colors.text))
                    .child(code_text),
            );
            container = container.child(block);
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            container = container.child(div().w_full().h(px(1.)).my(px(4.)).bg(rgb(p.border)));
            idx += 1;
            continue;
        }

        // Headings
        if let Some(heading) = trimmed.strip_prefix("### ") {
            container = container.child(
                div()
                    .pt(px(4.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(clean_inline_markdown(heading)),
            );
            idx += 1;
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            container = container.child(
                div()
                    .pt(px(6.))
                    .pb(px(2.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.accent))
                    .child(clean_inline_markdown(heading)),
            );
            idx += 1;
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("# ") {
            container = container.child(
                div()
                    .pt(px(4.))
                    .pb(px(2.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(p.text))
                    .child(clean_inline_markdown(heading)),
            );
            idx += 1;
            continue;
        }

        // Blockquote
        if let Some(quote) = trimmed.strip_prefix("> ") {
            container = container.child(
                div()
                    .pl(px(10.))
                    .py(px(2.))
                    .border_l_2()
                    .border_color(rgb(p.accent))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.text_muted))
                    .child(clean_inline_markdown(quote)),
            );
            idx += 1;
            continue;
        }

        // Unordered list item
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = raw.len().saturating_sub(raw.trim_start().len());
            let extra_pl = ((indent / 2) as f32 * 12.).min(36.);
            container = container.child(
                div()
                    .pl(px(4. + extra_pl))
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.accent))
                            .child("•"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(p.text))
                            .child(clean_inline_markdown(item)),
                    ),
            );
            idx += 1;
            continue;
        }

        // Ordered list item (e.g. "1. ...")
        if let Some((num_part, item)) = trimmed.split_once(". ")
            && !num_part.is_empty()
            && num_part.len() <= 3
            && num_part.bytes().all(|b| b.is_ascii_digit())
        {
            container = container.child(
                div()
                    .pl(px(2.))
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family("monospace")
                            .text_size(px(11.5))
                            .text_color(rgb(p.accent))
                            .child(format!("{num_part}.")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(p.text))
                            .child(clean_inline_markdown(item)),
                    ),
            );
            idx += 1;
            continue;
        }

        // Plain paragraph line
        container = container.child(
            div()
                .text_size(px(12.))
                .line_height(px(19.))
                .text_color(rgb(p.text))
                .child(clean_inline_markdown(trimmed)),
        );
        idx += 1;
    }

    if lines.len() > MAX_RENDERED_LINES {
        let remaining = lines.len() - MAX_RENDERED_LINES;
        container = container.child(
            div()
                .pt_2()
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .child(format!("其余 {remaining} 行已折叠")),
        );
    }

    container
}

fn render_code_body(lines: &[(Option<usize>, String)], theme: ThemePreset) -> gpui::Div {
    let code_colors = theme.code_colors();
    let p = theme.palette();
    let mut container = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .font_family("monospace")
        .text_size(px(11.5))
        .line_height(px(18.));

    for (idx, (line_no, text)) in lines.iter().take(MAX_RENDERED_LINES).enumerate() {
        let display_no = line_no.unwrap_or(idx + 1);
        container = container.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(32.))
                        .flex_shrink_0()
                        .text_right()
                        .text_color(rgb(code_colors.comment))
                        .child(display_no.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(code_colors.text))
                        .child(if text.is_empty() {
                            " ".to_owned()
                        } else {
                            text.clone()
                        }),
                ),
        );
    }

    if lines.len() > MAX_RENDERED_LINES {
        let remaining = lines.len() - MAX_RENDERED_LINES;
        container = container.child(
            div()
                .pt_2()
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .child(format!("其余 {remaining} 行已折叠")),
        );
    }

    container
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ToolCall, ToolRecord};

    fn sample_record(name: &str, args: Value, result: Value) -> ToolRecord {
        let mut record = crate::tools::rejected(
            ToolCall {
                id: "call-skill-1".into(),
                name: name.into(),
                arguments: args,
            },
            result.to_string(),
        );
        record.success = true;
        record
    }

    #[test]
    fn parses_numbered_lines_and_frontmatter() {
        let raw = "1: ---\n2: name: kdev\n3: description: 线上排查工具\n4: compatibility: macOS/Windows\n5: ---\n6: \n7: # 指南\n8: - 第一步\n";
        let (lines, range) = parse_numbered_lines(raw);
        assert_eq!(range, Some((1, 8)));
        assert_eq!(lines.len(), 8);
        let (meta, body_start) = extract_frontmatter(&lines);
        assert_eq!(meta.description.as_deref(), Some("线上排查工具"));
        assert_eq!(meta.compatibility.as_deref(), Some("macOS/Windows"));
        assert_eq!(body_start, 6);
        assert_eq!(lines[body_start].1, "# 指南");
    }

    #[test]
    fn renders_skill_read_and_skill_list_and_falls_back_on_invalid_json() {
        let scroll = ScrollHandle::new();
        let scrollbar = ScrollbarState::default();

        let read_rec = sample_record(
            "skill_read",
            serde_json::json!({"name": "kdev-troubleshoot"}),
            serde_json::json!({
                "name": "kdev-troubleshoot",
                "path": "SKILL.md",
                "skill_root": "/tmp/skills/kdev-troubleshoot",
                "content": "1: ---\n2: description: 排查手册\n3: ---\n4: ## 一、快速开始\n5: ```bash\n6: kdev status\n7: ```\n",
                "total_lines": 7,
                "next_line": null
            }),
        );
        assert!(
            render_skill_tool_preview(&read_rec, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_some()
        );

        let list_rec = sample_record(
            "skill_list",
            serde_json::json!({"query": "kdev"}),
            serde_json::json!({
                "skills": [
                    {"name": "kdev", "description": "基础命令", "compatibility": null, "source": "user"}
                ],
                "next_offset": null,
                "warnings": []
            }),
        );
        assert!(
            render_skill_tool_preview(&list_rec, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_some()
        );

        let mut broken = read_rec;
        broken.result = "not json".into();
        assert!(
            render_skill_tool_preview(&broken, &scroll, &scrollbar, ThemePreset::DarkAmber)
                .is_none()
        );
    }
}
