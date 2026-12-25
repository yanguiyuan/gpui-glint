//! Semantic result previewer for MCP / Agent tool call history.
//!
//! Converts raw JSON tool results into readable views (terminal output, syntax-highlighted
//! file content, diff cards, tables, and key-value summaries) while preserving one-click
//! fallback to raw JSON.

use super::*;
use gpui_glint::components::DiffCard;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BadgeTone {
    Muted,
    Accent,
    Success,
    Danger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ContextBanner {
    pub(super) icon: Icon,
    pub(super) label: String,
    pub(super) badges: Vec<(String, BadgeTone)>,
    pub(super) copy_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PresentedBody {
    Terminal {
        stdout: String,
        stderr: String,
    },
    Code {
        language: String,
        content: String,
    },
    Diff {
        language: String,
        title: String,
        old_text: String,
        new_text: String,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    KeyValue {
        headline: Option<String>,
        entries: Vec<(String, String)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PresentedResult {
    pub(super) banner: Option<ContextBanner>,
    pub(super) body: PresentedBody,
}

pub(super) enum PreviewBody {
    Terminal {
        stdout: Entity<CodeCard>,
        stderr: Option<Entity<CodeCard>>,
    },
    Code(Entity<CodeCard>),
    Diff(Entity<DiffCard>),
    Table(Entity<DataTable>),
    KeyValue {
        headline: Option<String>,
        entries: Vec<(String, String)>,
    },
}

pub(super) struct PreviewState {
    pub(super) banner: Option<ContextBanner>,
    pub(super) body: PreviewBody,
}

impl PreviewState {
    pub(super) fn from_record(
        record: &mcp_history::Record,
        theme: ThemePreset,
        cx: &mut App,
    ) -> Option<Self> {
        let presented = present_result(record)?;
        let body = match presented.body {
            PresentedBody::Terminal { stdout, stderr } => {
                let stdout_card = cx.new(|cx| {
                    CodeCard::new(cx, "text", stdout)
                        .theme(theme)
                        .read_only(true)
                        .show_header(false)
                        .soft_wrap(true)
                        .viewport()
                });
                let stderr_card = (!stderr.trim().is_empty()).then(|| {
                    cx.new(|cx| {
                        CodeCard::new(cx, "text", stderr)
                            .theme(theme)
                            .read_only(true)
                            .show_header(false)
                            .soft_wrap(true)
                            .viewport()
                    })
                });
                PreviewBody::Terminal {
                    stdout: stdout_card,
                    stderr: stderr_card,
                }
            }
            PresentedBody::Code { language, content } => {
                let card = cx.new(|cx| {
                    CodeCard::new(cx, language, content)
                        .theme(theme)
                        .read_only(true)
                        .show_header(false)
                        .soft_wrap(true)
                        .viewport()
                });
                PreviewBody::Code(card)
            }
            PresentedBody::Diff {
                language,
                title,
                old_text,
                new_text,
            } => {
                let card = cx.new(|cx| {
                    DiffCard::new(cx, language, old_text, new_text)
                        .name(title)
                        .theme(theme)
                        .fill_height(true)
                });
                PreviewBody::Diff(card)
            }
            PresentedBody::Table { columns, rows } => {
                let table_columns: Vec<TableColumn> = columns
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        let col = TableColumn::new(name.clone(), 140.);
                        if index + 1 == columns.len() {
                            col.flexible()
                        } else {
                            col
                        }
                    })
                    .collect();
                let table_rows: Vec<TableRow> = rows
                    .into_iter()
                    .enumerate()
                    .map(|(index, cells)| {
                        TableRow::new(
                            format!("mcp-preview-row-{index}"),
                            cells.into_iter().map(TableCell::text),
                        )
                    })
                    .collect();
                let table =
                    cx.new(|cx| DataTable::new(cx, table_columns, table_rows).theme(theme));
                PreviewBody::Table(table)
            }
            PresentedBody::KeyValue { headline, entries } => {
                PreviewBody::KeyValue { headline, entries }
            }
        };
        Some(Self {
            banner: presented.banner,
            body,
        })
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut App) {
        match &self.body {
            PreviewBody::Terminal { stdout, stderr } => {
                stdout.update(cx, |card, cx| card.set_theme(theme, cx));
                if let Some(stderr) = stderr {
                    stderr.update(cx, |card, cx| card.set_theme(theme, cx));
                }
            }
            PreviewBody::Code(card) => card.update(cx, |card, cx| card.set_theme(theme, cx)),
            PreviewBody::Diff(card) => card.update(cx, |card, cx| card.set_theme(theme, cx)),
            PreviewBody::Table(table) => table.update(cx, |table, cx| table.set_theme(theme, cx)),
            PreviewBody::KeyValue { .. } => {}
        }
    }

    pub(super) fn copy_text(&self) -> Option<&str> {
        self.banner
            .as_ref()
            .and_then(|banner| banner.copy_text.as_deref())
    }

    pub(super) fn render(&self, theme: ThemePreset, cx: &mut Context<Workbench>) -> gpui::Div {
        let weak = cx.entity().downgrade();
        self.render_with_copy(theme, move |value, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(value));
            let _ = weak.update(cx, |this, cx| {
                this.notice = "已复制字段值".into();
                cx.notify();
            });
        })
    }

    pub(super) fn render_embedded(&self, theme: ThemePreset) -> gpui::Div {
        self.render_with_copy(theme, |value, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(value));
        })
    }

    fn render_with_copy<F>(&self, theme: ThemePreset, on_copy: F) -> gpui::Div
    where
        F: Fn(String, &mut Window, &mut App) + Clone + 'static,
    {
        let p = theme.palette();
        let mut root = div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2p5()
            .debug_selector(|| "mcp-history-result-preview".into());

        if let Some(banner) = &self.banner {
            let mut bar = div()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface_subtle))
                .flex()
                .items_center()
                .gap_2()
                .debug_selector(|| "mcp-history-preview-banner".into())
                .child(banner.icon.render(14.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family("Menlo")
                        .text_size(px(11.5))
                        .text_color(rgb(p.text))
                        .child(banner.label.clone()),
                );
            for (text, tone) in &banner.badges {
                let (bg, fg) = match tone {
                    BadgeTone::Muted => (p.panel, p.text_muted),
                    BadgeTone::Accent => (p.accent_tint, p.accent),
                    BadgeTone::Success => (p.panel, theme.tokens().success),
                    BadgeTone::Danger => (p.panel, theme.tokens().danger),
                };
                bar = bar.child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py(px(2.))
                        .rounded(px(5.))
                        .bg(rgb(bg))
                        .text_size(px(10.))
                        .text_color(rgb(fg))
                        .child(text.clone()),
                );
            }
            root = root.child(bar);
        }

        let content = match &self.body {
            PreviewBody::Terminal { stdout, stderr } => {
                let mut col = div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex_1().min_h_0().min_w_0().child(stdout.clone()));
                if let Some(stderr) = stderr {
                    col = col.child(
                        div()
                            .h(px(140.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.tokens().danger))
                                    .child("stderr"),
                            )
                            .child(div().flex_1().min_h_0().min_w_0().child(stderr.clone())),
                    );
                }
                col.into_any_element()
            }
            PreviewBody::Code(card) => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(card.clone())
                .into_any_element(),
            PreviewBody::Diff(card) => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(card.clone())
                .into_any_element(),
            PreviewBody::Table(table) => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(table.clone())
                .into_any_element(),
            PreviewBody::KeyValue { headline, entries } => {
                let mut card = div()
                    .id("mcp-preview-kv-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3();
                if let Some(headline) = headline {
                    card = card.child(
                        div()
                            .px_4()
                            .py_3()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.panel))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(headline.clone()),
                    );
                }
                if !entries.is_empty() {
                    let mut list = div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.panel))
                        .overflow_hidden()
                        .flex()
                        .flex_col();
                    for (index, (key, value)) in entries.iter().enumerate() {
                        let copy_value = value.clone();
                        list = list.child(
                            div()
                                .id(("mcp-preview-kv", index))
                                .px_4()
                                .py_2p5()
                                .when(index > 0, |row| row.border_t_1().border_color(rgb(p.border)))
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(148.))
                                        .flex_shrink_0()
                                        .font_family("Menlo")
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(key.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_family("Menlo")
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.text))
                                        .child(value.clone()),
                                )
                                .child({
                                    let on_copy = on_copy.clone();
                                    IconButton::new(Icon::Copy, "复制字段值")
                                        .plain()
                                        .theme(theme)
                                        .render()
                                        .id(("mcp-preview-kv-copy", index))
                                        .size(px(24.))
                                        .on_click(move |_, window, cx| {
                                            on_copy(copy_value.clone(), window, cx);
                                        })
                                }),
                        );
                    }
                    card = card.child(list);
                }
                card.into_any_element()
            }
        };

        root.child(content)
    }
}

/// Extract a compact 1-line argument preview for the left call-history list.
pub(super) fn arg_preview_from_json(tool: &str, raw_json: &str) -> String {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() || trimmed == "{}" || trimmed == "null" {
        return String::new();
    }
    let normalized = normalized_tool_name(tool);
    let preferred_keys: &[&str] = match normalized {
        "bash" | "shell" | "run_command" | "execute_bash" => &["command", "cmd"],
        "read" | "read_file" | "view_file" | "edit" | "write" | "write_to_file"
        | "replace_in_file" => &["path", "file_path", "target_file", "AbsolutePath"],
        "open_workspace" => &["path"],
        "show_changes" => &["workspace_id"],
        _ => &[
            "command",
            "path",
            "file_path",
            "url",
            "query",
            "sql",
            "name",
            "title",
            "workspace_id",
        ],
    };

    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
        for key in preferred_keys {
            if let Some(text) = map.get(*key).and_then(Value::as_str) {
                let clean = collapse_whitespace(text);
                if !clean.is_empty() {
                    return truncate_chars(&clean, 64);
                }
            }
        }
        // Fall back to first non-empty string field.
        for (key, val) in &map {
            if key == "workspace_id" || key == "explanation" {
                continue;
            }
            if let Some(text) = val.as_str() {
                let clean = collapse_whitespace(text);
                if !clean.is_empty() {
                    return truncate_chars(&clean, 64);
                }
            }
        }
        return String::new();
    }

    // Fallback for arguments truncated at 512 bytes in SQLite list query.
    for key in preferred_keys {
        if let Some(extracted) = extract_json_string_field(trimmed, key) {
            let clean = collapse_whitespace(&extracted);
            if !clean.is_empty() {
                return truncate_chars(&clean, 64);
            }
        }
    }
    String::new()
}

pub(super) fn present_result(record: &mcp_history::Record) -> Option<PresentedResult> {
    let tool = normalized_tool_name(&record.summary.tool);
    let (unwrapped_text, structured) = unwrap_mcp_payload(&record.result);

    // L1: Tool-specific presenters.
    match tool {
        "bash" | "shell" | "run_command" | "execute_bash" => {
            return present_bash(record, unwrapped_text, structured);
        }
        "read" | "read_file" | "view_file" => {
            if let Some(presented) = present_read(record, unwrapped_text.as_deref()) {
                return Some(presented);
            }
        }
        "edit" | "replace_in_file" => {
            if let Some(presented) = present_edit(record, unwrapped_text.as_deref()) {
                return Some(presented);
            }
        }
        "write" | "write_to_file" => {
            if let Some(presented) = present_write(record, unwrapped_text.as_deref()) {
                return Some(presented);
            }
        }
        "show_changes" => {
            if let Some(presented) = present_show_changes(unwrapped_text.as_deref(), structured) {
                return Some(presented);
            }
        }
        _ => {}
    }

    // L2: Generic structural sniffers for any MCP tool.
    if let Some(text) = &unwrapped_text
        && looks_like_unified_diff(text)
    {
        return Some(PresentedResult {
            banner: Some(ContextBanner {
                icon: Icon::GitBranch,
                label: record.summary.tool.clone(),
                badges: vec![("Diff".into(), BadgeTone::Accent)],
                copy_text: Some(text.clone()),
            }),
            body: PresentedBody::Code {
                language: "diff".into(),
                content: text.clone(),
            },
        });
    }

    if let Some((columns, rows)) = structured
        .and_then(extract_table)
        .or_else(|| extract_table(&record.result))
    {
        let row_count = rows.len();
        return Some(PresentedResult {
            banner: Some(ContextBanner {
                icon: Icon::Database,
                label: record.summary.tool.clone(),
                badges: vec![(format!("{row_count} 行"), BadgeTone::Accent)],
                copy_text: unwrapped_text,
            }),
            body: PresentedBody::Table { columns, rows },
        });
    }

    if let Some(entries) = structured
        .and_then(extract_flat_kv)
        .filter(|entries| !entries.is_empty())
    {
        let headline = unwrapped_text
            .clone()
            .filter(|t| !t.trim().is_empty() && !t.contains('\n'));
        let filtered_entries: Vec<(String, String)> = entries
            .into_iter()
            .filter(|(k, v)| !(k == "result" && headline.as_deref() == Some(v.as_str())))
            .collect();
        if headline.is_some() || !filtered_entries.is_empty() {
            return Some(PresentedResult {
                banner: None,
                body: PresentedBody::KeyValue {
                    headline,
                    entries: filtered_entries,
                },
            });
        }
    }

    if let Some(text) = unwrapped_text
        && !text.trim().is_empty()
    {
        let (language, content) = detect_text_language(&text);
        let line_count = content.lines().count().max(1);
        return Some(PresentedResult {
            banner: Some(ContextBanner {
                icon: if language == "markdown" {
                    Icon::Markdown
                } else {
                    Icon::Text
                },
                label: record.summary.tool.clone(),
                badges: vec![
                    (language.clone(), BadgeTone::Muted),
                    (format!("{line_count} 行"), BadgeTone::Muted),
                ],
                copy_text: Some(content.clone()),
            }),
            body: PresentedBody::Code { language, content },
        });
    }

    None
}

fn present_bash(
    record: &mcp_history::Record,
    unwrapped_text: Option<String>,
    structured: Option<&Value>,
) -> Option<PresentedResult> {
    let command = record
        .arguments
        .get("command")
        .or_else(|| record.arguments.get("cmd"))
        .and_then(Value::as_str)
        .map(collapse_whitespace)
        .unwrap_or_else(|| record.summary.tool.clone());
    let cwd = record
        .arguments
        .get("working_directory")
        .or_else(|| record.arguments.get("Cwd"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());

    let exit_code = structured
        .and_then(|v| v.get("exit_code").or_else(|| v.get("exitCode")))
        .or_else(|| {
            record
                .result
                .get("exit_code")
                .or_else(|| record.result.get("exitCode"))
        })
        .and_then(Value::as_i64);

    let stdout = structured
        .and_then(|v| v.get("stdout"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            record
                .result
                .get("stdout")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .or(unwrapped_text)
        .unwrap_or_default();

    let stderr = structured
        .and_then(|v| v.get("stderr"))
        .and_then(Value::as_str)
        .or_else(|| record.result.get("stderr").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();

    if stdout.is_empty() && stderr.is_empty() && exit_code.is_none() {
        return None;
    }

    let mut badges = Vec::new();
    if let Some(cwd) = cwd {
        badges.push((cwd.to_owned(), BadgeTone::Muted));
    }
    if let Some(code) = exit_code {
        badges.push((
            format!("exit {code}"),
            if code == 0 {
                BadgeTone::Success
            } else {
                BadgeTone::Danger
            },
        ));
    }

    let copy_text = if stderr.trim().is_empty() {
        stdout.clone()
    } else if stdout.trim().is_empty() {
        stderr.clone()
    } else {
        format!("{stdout}\n--- stderr ---\n{stderr}")
    };

    Some(PresentedResult {
        banner: Some(ContextBanner {
            icon: Icon::Shell,
            label: format!("$ {command}"),
            badges,
            copy_text: Some(copy_text),
        }),
        body: PresentedBody::Terminal { stdout, stderr },
    })
}

fn present_read(
    record: &mcp_history::Record,
    unwrapped_text: Option<&str>,
) -> Option<PresentedResult> {
    let text = unwrapped_text?;
    let path = record
        .arguments
        .get("path")
        .or_else(|| record.arguments.get("file_path"))
        .or_else(|| record.arguments.get("AbsolutePath"))
        .and_then(Value::as_str)
        .unwrap_or("文件");
    let offset = record.arguments.get("offset").and_then(Value::as_u64);
    let limit = record.arguments.get("limit").and_then(Value::as_u64);

    let mut badges = Vec::new();
    if let Some(offset) = offset {
        let range = match limit {
            Some(limit) => format!("第 {offset}–{} 行", offset.saturating_add(limit).saturating_sub(1)),
            None => format!("第 {offset} 行起"),
        };
        badges.push((range, BadgeTone::Muted));
    }
    let language = language_for_path(path);
    if language != "text" {
        badges.push((language.clone(), BadgeTone::Accent));
    }

    Some(PresentedResult {
        banner: Some(ContextBanner {
            icon: Icon::for_file_name(path),
            label: path.to_owned(),
            badges,
            copy_text: Some(text.to_owned()),
        }),
        body: PresentedBody::Code {
            language,
            content: text.to_owned(),
        },
    })
}

fn present_edit(
    record: &mcp_history::Record,
    unwrapped_text: Option<&str>,
) -> Option<PresentedResult> {
    let path = record
        .arguments
        .get("path")
        .or_else(|| record.arguments.get("file_path"))
        .and_then(Value::as_str)
        .unwrap_or("diff");

    let mut old_parts = Vec::new();
    let mut new_parts = Vec::new();
    if let Some(edits) = record.arguments.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let (Some(old), Some(new)) = (
                edit.get("old_text").and_then(Value::as_str),
                edit.get("new_text").and_then(Value::as_str),
            ) {
                old_parts.push(old);
                new_parts.push(new);
            }
        }
    } else if let (Some(old), Some(new)) = (
        record.arguments.get("old_text").and_then(Value::as_str),
        record.arguments.get("new_text").and_then(Value::as_str),
    ) {
        old_parts.push(old);
        new_parts.push(new);
    }

    if old_parts.is_empty() {
        return None;
    }

    let old_text = old_parts.join("\n\n");
    let new_text = new_parts.join("\n\n");
    let language = language_for_path(path);
    let mut badges = Vec::new();
    if let Some(summary) = unwrapped_text.filter(|s| !s.trim().is_empty()) {
        badges.push((summary.trim().to_owned(), BadgeTone::Accent));
    }

    Some(PresentedResult {
        banner: Some(ContextBanner {
            icon: Icon::for_file_name(path),
            label: path.to_owned(),
            badges,
            copy_text: unwrapped_text.map(ToOwned::to_owned),
        }),
        body: PresentedBody::Diff {
            language,
            title: path.to_owned(),
            old_text,
            new_text,
        },
    })
}

fn present_write(
    record: &mcp_history::Record,
    unwrapped_text: Option<&str>,
) -> Option<PresentedResult> {
    let content = record.arguments.get("content").and_then(Value::as_str)?;
    let path = record
        .arguments
        .get("path")
        .or_else(|| record.arguments.get("file_path"))
        .and_then(Value::as_str)
        .unwrap_or("新文件");
    let language = language_for_path(path);
    let mut badges = Vec::new();
    if let Some(summary) = unwrapped_text.filter(|s| !s.trim().is_empty()) {
        badges.push((summary.trim().to_owned(), BadgeTone::Success));
    }
    Some(PresentedResult {
        banner: Some(ContextBanner {
            icon: Icon::for_file_name(path),
            label: path.to_owned(),
            badges,
            copy_text: Some(content.to_owned()),
        }),
        body: PresentedBody::Code {
            language,
            content: content.to_owned(),
        },
    })
}

fn present_show_changes(
    unwrapped_text: Option<&str>,
    structured: Option<&Value>,
) -> Option<PresentedResult> {
    let headline = unwrapped_text
        .map(ToOwned::to_owned)
        .or_else(|| {
            structured
                .and_then(|v| v.get("result"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .filter(|s| !s.trim().is_empty())?;
    let mut badges = Vec::new();
    if let Some((add, del)) = parse_diff_stat(&headline) {
        badges.push((format!("+{add}"), BadgeTone::Success));
        badges.push((format!("-{del}"), BadgeTone::Danger));
    }
    let entries: Vec<(String, String)> = structured
        .and_then(extract_flat_kv)
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, v)| !(k == "result" && v == &headline))
        .collect();
    Some(PresentedResult {
        banner: Some(ContextBanner {
            icon: Icon::GitBranch,
            label: headline.clone(),
            badges,
            copy_text: Some(headline.clone()),
        }),
        body: PresentedBody::KeyValue {
            headline: None,
            entries,
        },
    })
}

fn parse_diff_stat(text: &str) -> Option<(usize, usize)> {
    let start = text.find("(+")?;
    let rest = &text[start + 2..];
    let end = rest.find(')')?;
    let inside = &rest[..end];
    let (add_str, del_str) = inside.split_once(" -")?;
    Some((add_str.trim().parse().ok()?, del_str.trim().parse().ok()?))
}

fn normalized_tool_name(tool: &str) -> &str {
    let base = tool.rsplit(':').next().unwrap_or(tool);
    base.strip_prefix("glint_").unwrap_or(base)
}

fn unwrap_mcp_payload(value: &Value) -> (Option<String>, Option<&Value>) {
    match value {
        Value::String(text) => (Some(text.clone()), None),
        Value::Object(map) => {
            let text = map
                .get("text")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| {
                    map.get("content").and_then(Value::as_array).and_then(|arr| {
                        let parts: Vec<&str> = arr
                            .iter()
                            .filter_map(|item| {
                                if item.get("type").and_then(Value::as_str) == Some("text") {
                                    item.get("text").and_then(Value::as_str)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        (!parts.is_empty()).then(|| parts.join("\n"))
                    })
                })
                .or_else(|| {
                    map.get("result")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                });
            let structured = map.get("structuredContent").or_else(|| {
                if map.contains_key("text") || map.contains_key("content") {
                    None
                } else {
                    Some(value)
                }
            });
            (text, structured)
        }
        _ => (None, Some(value)),
    }
}

fn extract_table(value: &Value) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let array = match value {
        Value::Array(arr) => arr,
        Value::Object(map) => ["items", "rows", "results", "data", "entries", "files"]
            .iter()
            .find_map(|key| map.get(*key).and_then(Value::as_array))?,
        _ => return None,
    };
    if array.is_empty() || array.len() > 200 {
        return None;
    }
    if !array.iter().all(Value::is_object) {
        return None;
    }
    let mut columns = Vec::new();
    for item in array.iter().take(20) {
        if let Value::Object(map) = item {
            for key in map.keys() {
                if !columns.contains(key) && columns.len() < 8 {
                    columns.push(key.clone());
                }
            }
        }
    }
    if columns.is_empty() {
        return None;
    }
    let rows = array
        .iter()
        .map(|item| {
            columns
                .iter()
                .map(|col| {
                    item.get(col)
                        .map(format_compact_value)
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    Some((columns, rows))
}

fn extract_flat_kv(value: &Value) -> Option<Vec<(String, String)>> {
    let Value::Object(map) = value else {
        return None;
    };
    if map.is_empty() || map.len() > 20 {
        return None;
    }
    let mut entries = Vec::with_capacity(map.len());
    for (key, val) in map {
        if matches!(val, Value::Object(_) | Value::Array(_)) {
            return None;
        }
        let formatted = format_compact_value(val);
        if formatted.contains('\n') {
            return None;
        }
        entries.push((key.clone(), formatted));
    }
    Some(entries)
}

fn format_compact_value(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn looks_like_unified_diff(text: &str) -> bool {
    text.starts_with("diff --git ")
        || (text.contains("\n--- ") && text.contains("\n+++ ") && text.contains("\n@@ "))
}

fn detect_text_language(text: &str) -> (String, String) {
    let trimmed = text.trim();
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
            && let Ok(pretty) = serde_json::to_string_pretty(&parsed)
        {
            return ("json".into(), pretty);
        }
    }
    if trimmed.contains("```")
        || trimmed.lines().any(|line| {
            line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### ")
        })
    {
        return ("markdown".into(), text.to_owned());
    }
    ("text".into(), text.to_owned())
}

fn language_for_path(path: &str) -> String {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "go" => "go",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "sql" => "sql",
        "sh" | "bash" | "zsh" | "ps1" => "shell",
        "html" | "htm" => "html",
        "css" | "scss" => "css",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        _ => "text",
    }
    .into()
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn extract_json_string_field(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = raw[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push(' '),
                Some('r') => {}
                Some('t') => out.push(' '),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_record(tool: &str, arguments: Value, result: Value) -> mcp_history::Record {
        mcp_history::Record {
            summary: mcp_history::Summary {
                id: 1,
                started_at_ms: 1_700_000_000_000,
                client: "DevSpace · model".into(),
                rpc_id: "req-1".into(),
                tool: tool.into(),
                duration_ms: 120,
                success: true,
                source_id: "devspace".into(),
                external_id: String::new(),
                workspace: String::new(),
                session_id: String::new(),
                turn_id: String::new(),
                arg_preview: String::new(),
            },
            arguments,
            result,
            error: None,
            meta: None,
        }
    }

    #[test]
    fn show_changes_presents_stat_badges_and_kv_entries() {
        let record = sample_record(
            "show_changes",
            json!({"workspace_id": "ws_1"}),
            json!({
                "text": "Changed 3 files (+35 -27).",
                "structuredContent": {
                    "workspace_id": "ws_1",
                    "review_ref": "abc123",
                    "result": "Changed 3 files (+35 -27)."
                }
            }),
        );
        let presented = present_result(&record).unwrap();
        let banner = presented.banner.unwrap();
        assert_eq!(banner.label, "Changed 3 files (+35 -27).");
        assert_eq!(
            banner.badges,
            vec![
                ("+35".into(), BadgeTone::Success),
                ("-27".into(), BadgeTone::Danger),
            ]
        );
        assert_eq!(
            presented.body,
            PresentedBody::KeyValue {
                headline: None,
                entries: vec![
                    ("workspace_id".into(), "ws_1".into()),
                    ("review_ref".into(), "abc123".into()),
                ],
            }
        );
    }

    #[test]
    fn bash_presents_command_banner_and_unescaped_output() {
        let record = sample_record(
            "bash",
            json!({"command": "cargo test --lib git_graph"}),
            json!({
                "text": "running 1 test\ntest result: ok.",
                "structuredContent": {
                    "exit_code": 0,
                    "stdout": "running 1 test\ntest result: ok.",
                    "stderr": ""
                }
            }),
        );
        let presented = present_result(&record).unwrap();
        let banner = presented.banner.unwrap();
        assert_eq!(banner.label, "$ cargo test --lib git_graph");
        assert_eq!(banner.badges, vec![("exit 0".into(), BadgeTone::Success)]);
        assert_eq!(
            presented.body,
            PresentedBody::Terminal {
                stdout: "running 1 test\ntest result: ok.".into(),
                stderr: String::new(),
            }
        );
    }

    #[test]
    fn edit_presents_diff_body_from_edits_argument() {
        let record = sample_record(
            "edit",
            json!({
                "path": "src/components/icon.rs",
                "edits": [{"old_text": "Bell,\n}", "new_text": "Bell,\n    ClipboardCheck,\n}"}]
            }),
            json!({"text": "Edited src/components/icon.rs (+1 -0)."}),
        );
        let presented = present_result(&record).unwrap();
        assert_eq!(
            presented.body,
            PresentedBody::Diff {
                language: "rust".into(),
                title: "src/components/icon.rs".into(),
                old_text: "Bell,\n}".into(),
                new_text: "Bell,\n    ClipboardCheck,\n}".into(),
            }
        );
    }

    #[test]
    fn generic_object_array_presents_table() {
        let record = sample_record(
            "list_issues",
            json!({}),
            json!({
                "structuredContent": {
                    "items": [
                        {"id": 1, "title": "Fix copy", "status": "done"},
                        {"id": 2, "title": "Update icons", "status": "open"}
                    ]
                }
            }),
        );
        let presented = present_result(&record).unwrap();
        assert_eq!(
            presented.body,
            PresentedBody::Table {
                columns: vec!["id".into(), "title".into(), "status".into()],
                rows: vec![
                    vec!["1".into(), "Fix copy".into(), "done".into()],
                    vec!["2".into(), "Update icons".into(), "open".into()],
                ],
            }
        );
    }

    #[test]
    fn arg_preview_handles_full_and_truncated_json() {
        assert_eq!(
            arg_preview_from_json("bash", r#"{"command":"cargo test --lib\ngit_graph"}"#),
            "cargo test --lib git_graph"
        );
        assert_eq!(
            arg_preview_from_json("edit", r#"{"path":"src/components/icon.rs","edits":[{"old_text":"very long"#),
            "src/components/icon.rs"
        );
    }
}
