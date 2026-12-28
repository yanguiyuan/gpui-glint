use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// A task item inside a [`KanbanColumn`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KanbanItem {
    pub title: String,
    pub tag: Option<String>,
    pub owner: Option<String>,
    pub priority: Option<String>,
}

/// A column swimlane in [`KanbanCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KanbanColumn {
    pub name: String,
    pub items: Vec<KanbanItem>,
}

/// Parsed specification of a `kanban` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KanbanSpec {
    pub title: Option<String>,
    pub columns: Vec<KanbanColumn>,
}

#[derive(Deserialize)]
struct JsonKanbanItem {
    title: String,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    priority: Option<String>,
}

#[derive(Deserialize)]
struct JsonKanbanColumn {
    name: String,
    #[serde(default)]
    items: Vec<JsonKanbanItem>,
}

#[derive(Deserialize)]
struct JsonKanbanSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    columns: Vec<JsonKanbanColumn>,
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

/// Streaming-safe parser for `kanban` fenced blocks.
pub fn parse_kanban(source: &str) -> KanbanSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return KanbanSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonKanbanSpec>(trimmed)
    {
        return KanbanSpec {
            title: raw.title,
            columns: raw
                .columns
                .into_iter()
                .map(|c| KanbanColumn {
                    name: c.name,
                    items: c
                        .items
                        .into_iter()
                        .map(|i| KanbanItem {
                            title: i.title,
                            tag: i.tag,
                            owner: i.owner,
                            priority: i.priority,
                        })
                        .collect(),
                })
                .collect(),
        };
    }

    let mut spec = KanbanSpec::default();
    let mut current_col: Option<KanbanColumn> = None;

    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("title:")
            && spec.columns.is_empty()
            && current_col.is_none()
        {
            let t = unquote(rest);
            if !t.is_empty() {
                spec.title = Some(t);
            }
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            if let Some(col) = current_col.as_mut() {
                // Support shorthand `- title [tag] @owner`
                let mut item = KanbanItem::default();
                let mut parts = Vec::new();
                for tok in after_dash.split_whitespace() {
                    if let Some(owner) = tok.strip_prefix('@') {
                        item.owner = Some(owner.to_owned());
                    } else if tok.starts_with('[') && tok.ends_with(']') && tok.len() > 2 {
                        let inner = &tok[1..tok.len() - 1];
                        if matches!(inner.to_ascii_uppercase().as_str(), "P0" | "P1" | "P2") {
                            item.priority = Some(inner.to_ascii_uppercase());
                        } else {
                            item.tag = Some(inner.to_owned());
                        }
                    } else {
                        parts.push(tok);
                    }
                }
                item.title = parts.join(" ");
                if !item.title.is_empty() {
                    col.items.push(item);
                }
            }
            continue;
        }
        if let Some(col_name) = line.strip_suffix(':') {
            if let Some(col) = current_col.take() {
                spec.columns.push(col);
            }
            current_col = Some(KanbanColumn {
                name: unquote(col_name),
                items: Vec::new(),
            });
        }
    }

    if let Some(col) = current_col {
        spec.columns.push(col);
    }
    spec
}

/// Lightweight horizontal swimlane board card.
pub struct KanbanCard {
    source: String,
    spec: KanbanSpec,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl KanbanCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_kanban(&source);
        Self {
            source,
            spec,
            show_source: false,
            copied: false,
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
            self.spec = parse_kanban(&self.source);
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
}

impl Render for KanbanCard {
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
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "看板" } else { "源码" };
            controls = controls.child(
                div()
                    .id("kanban-source-toggle")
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
                if self.copied { Icon::Check } else { Icon::Copy },
                "复制看板源码",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(this.source.clone()));
                this.copied = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied = false;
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
                    .child(Icon::Box.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "任务看板".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-kanban-card")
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

        let mut board = div().w_full().flex().flex_wrap().flex_shrink_0().gap_3().p_3();
        for col in &self.spec.columns {
            let mut lane = div()
                .flex_grow(1.)
                .flex_shrink_0()
                .flex_basis(px(165.))
                .min_w(px(165.))
                .p_2p5()
                .rounded(px(8.))
                .bg(rgb(t.surface_subtle))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child(col.name.clone()),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .rounded(px(999.))
                                .bg(rgb(p.surface))
                                .font_family(crate::code_font::family())
                                .text_size(px(10.))
                                .text_color(rgb(t.text_muted))
                                .child(format!("{}", col.items.len())),
                        ),
                );

            for item in &col.items {
                let prio_color = item.priority.as_deref().map(|p| match p {
                    "P0" => (t.danger, t.danger_tint),
                    "P1" => (t.warning, t.warning_tint),
                    _ => (t.accent, t.accent_tint),
                });
                lane = lane.child(
                    div()
                        .p_2p5()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .bg(rgb(p.surface))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(t.text))
                                .child(item.title.clone()),
                        )
                        .when(
                            prio_color.is_some() || item.tag.is_some() || item.owner.is_some(),
                            |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .when_some(
                                            item.priority.as_ref().zip(prio_color),
                                            |r, (p_str, (fg, bg))| {
                                                r.child(
                                                    div()
                                                        .px_1p5()
                                                        .rounded(px(4.))
                                                        .bg(rgb(bg))
                                                        .font_family(crate::code_font::family())
                                                        .text_size(px(10.))
                                                        .text_color(rgb(fg))
                                                        .child(p_str.clone()),
                                                )
                                            },
                                        )
                                        .when_some(item.tag.as_ref(), |r, tag| {
                                            r.child(
                                                div()
                                                    .px_1p5()
                                                    .rounded(px(4.))
                                                    .bg(rgb(t.surface_subtle))
                                                    .text_size(px(10.))
                                                    .text_color(rgb(t.text_secondary))
                                                    .child(tag.clone()),
                                            )
                                        })
                                        .when_some(item.owner.as_ref(), |r, owner| {
                                            r.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(rgb(t.text_muted))
                                                    .child(format!("@{owner}")),
                                            )
                                        }),
                                )
                            },
                        ),
                );
            }
            board = board.child(lane);
        }

        frame.child(board)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_and_json_kanban() {
        let src = "title: 迭代看板\nTodo:\n  - 补齐热力图 [P1] [UI] @alice\nDone:\n  - 完成 Callout [P0]\n";
        let spec = parse_kanban(src);
        assert_eq!(spec.columns.len(), 2);
        assert_eq!(spec.columns[0].items[0].priority.as_deref(), Some("P1"));
        assert_eq!(spec.columns[0].items[0].tag.as_deref(), Some("UI"));
        assert_eq!(spec.columns[0].items[0].owner.as_deref(), Some("alice"));

        let json = r#"{"columns":[{"name":"Doing","items":[{"title":"Task A"}]}]}"#;
        let spec = parse_kanban(json);
        assert_eq!(spec.columns[0].items[0].title, "Task A");
    }
}
