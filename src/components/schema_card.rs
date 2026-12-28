use std::collections::HashSet;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};

/// A single field node in [`SchemaCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaField {
    pub name: String,
    pub field_type: String,
    pub required: bool,
    pub nullable: bool,
    pub desc: Option<String>,
    pub path: String,
    pub children: Vec<SchemaField>,
}

/// Parsed specification of a `schema` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaSpec {
    pub title: Option<String>,
    pub fields: Vec<SchemaField>,
}

/// Streaming-safe parser for `schema` fenced blocks (JSON Schema or lightweight indented lines).
pub fn parse_schema(source: &str) -> SchemaSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return SchemaSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let fields = parse_json_schema_props(&val, "$");
        return SchemaSpec { title, fields };
    }

    let mut title = None;
    let mut flat: Vec<(usize, SchemaField)> = Vec::new();
    for raw_line in source.lines() {
        let indent = raw_line.len() - raw_line.trim_start().len();
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if flat.is_empty()
            && title.is_none()
            && let Some(rest) = line.strip_prefix("title:")
        {
            let t = rest.trim().trim_matches('"').trim_matches('\'');
            if !t.is_empty() {
                title = Some(t.to_owned());
                continue;
            }
        }
        let clean = line.strip_prefix("- ").unwrap_or(line);
        let (left, desc) = match clean.split_once('#') {
            Some((l, r)) => (l.trim(), (!r.trim().is_empty()).then(|| r.trim().to_owned())),
            None => (clean, None),
        };
        let (raw_name, raw_type) = match left.split_once(':') {
            Some((n, ty)) => (n.trim(), ty.trim()),
            None => (left, "any"),
        };
        if raw_name.is_empty() {
            continue;
        }
        let required = raw_name.ends_with('!');
        let optional = raw_name.ends_with('?');
        let name = raw_name.trim_end_matches(['!', '?']).to_owned();
        let nullable = raw_type.ends_with('?') || optional;
        let field_type = raw_type.trim_end_matches('?').to_owned();
        flat.push((
            indent / 2,
            SchemaField {
                name,
                field_type: if field_type.is_empty() {
                    "object".to_owned()
                } else {
                    field_type
                },
                required,
                nullable,
                desc,
                path: String::new(),
                children: Vec::new(),
            },
        ));
    }

    let fields = nest_schema(flat);
    SchemaSpec { title, fields }
}

fn parse_json_schema_props(obj: &serde_json::Value, prefix: &str) -> Vec<SchemaField> {
    let required_set: HashSet<String> = obj
        .get("required")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let Some(props) = obj.get("properties").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    props
        .iter()
        .map(|(name, spec)| {
            let path = format!("{prefix}.{name}");
            let (field_type, nullable) = match spec.get("type") {
                Some(serde_json::Value::String(s)) => (s.clone(), false),
                Some(serde_json::Value::Array(arr)) => {
                    let has_null = arr.iter().any(|v| v.as_str() == Some("null"));
                    let first = arr
                        .iter()
                        .filter_map(|v| v.as_str())
                        .find(|s| *s != "null")
                        .unwrap_or("any")
                        .to_owned();
                    (first, has_null)
                }
                _ => ("any".to_owned(), false),
            };
            let desc = spec
                .get("description")
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let children = parse_json_schema_props(spec, &path);
            SchemaField {
                name: name.clone(),
                field_type,
                required: required_set.contains(name),
                nullable,
                desc,
                path,
                children,
            }
        })
        .collect()
}

fn nest_schema(flat: Vec<(usize, SchemaField)>) -> Vec<SchemaField> {
    let mut roots: Vec<SchemaField> = Vec::new();
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
    for (depth, mut field) in flat {
        while stack.last().is_some_and(|(d, _)| *d >= depth) {
            stack.pop();
        }
        let parent_path = stack
            .last()
            .map(|(_, idx)| get_mut(&mut roots, idx).path.clone())
            .unwrap_or_else(|| "$".to_owned());
        field.path = format!("{parent_path}.{}", field.name);
        let next = if let Some((_, indices)) = stack.last() {
            let parent = get_mut(&mut roots, indices);
            let i = parent.children.len();
            parent.children.push(field);
            let mut n = indices.clone();
            n.push(i);
            n
        } else {
            let i = roots.len();
            roots.push(field);
            vec![i]
        };
        stack.push((depth, next));
    }
    roots
}

fn get_mut<'a>(roots: &'a mut [SchemaField], indices: &[usize]) -> &'a mut SchemaField {
    let mut cur = &mut roots[indices[0]];
    for &i in &indices[1..] {
        cur = &mut cur.children[i];
    }
    cur
}

/// Collapsible JSON Schema / data contract browser with JSONPath copy.
pub struct SchemaCard {
    source: String,
    spec: SchemaSpec,
    collapsed: HashSet<String>,
    copied_path: Option<String>,
    copied_all: bool,
    show_all: bool,
    show_source: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl SchemaCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_schema(&source);
        Self {
            source,
            spec,
            collapsed: HashSet::new(),
            copied_path: None,
            copied_all: false,
            show_all: false,
            show_source: false,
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
            self.spec = parse_schema(&self.source);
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

    fn render_fields(
        &self,
        fields: &[SchemaField],
        depth: usize,
        out: &mut Vec<gpui::Stateful<gpui::Div>>,
        cx: &mut Context<Self>,
    ) {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        for field in fields {
            let has_children = !field.children.is_empty();
            let is_collapsed = has_children && self.collapsed.contains(&field.path);
            let path_key = field.path.clone();
            let copy_path = field.path.clone();
            let is_copied = self.copied_path.as_deref() == Some(field.path.as_str());

            let mut row = div()
                .id(SharedString::from(format!("schema-row-{}", field.path)))
                .min_h(px(28.))
                .pl(px(10. + depth as f32 * 16.))
                .pr_2()
                .py_1()
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .hover(|s| s.bg(rgb(t.surface_hover)))
                .when(has_children, |el| {
                    el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(&path_key) {
                            this.collapsed.insert(path_key.clone());
                        }
                        cx.notify();
                    }))
                });

            let mut left = div().min_w_0().flex_1().flex().items_center().gap_1p5();
            if has_children {
                let chev = if is_collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                left = left.child(chev.render(12.).text_color(rgb(t.text_muted)));
            } else {
                left = left.child(div().w(px(12.)).flex_shrink_0());
            }
            left = left
                .child(
                    div()
                        .font_family(crate::code_font::family())
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(t.text))
                        .child(field.name.clone()),
                )
                .when(field.required, |el| {
                    el.child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(t.danger))
                            .child("*"),
                    )
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py(px(0.5))
                        .rounded(px(4.))
                        .bg(rgb(t.accent_tint))
                        .font_family(crate::code_font::family())
                        .text_size(px(10.))
                        .text_color(rgb(t.accent))
                        .child(field.field_type.clone()),
                )
                .when(field.nullable, |el| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .px_1()
                            .rounded(px(4.))
                            .bg(rgb(t.surface_subtle))
                            .text_size(px(10.))
                            .text_color(rgb(t.text_muted))
                            .child("nullable"),
                    )
                })
                .when_some(field.desc.as_ref(), |el, desc| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .ml_1()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(desc.clone()),
                    )
                });

            row = row.child(left).child(
                IconButton::new(
                    if is_copied { Icon::Check } else { Icon::Copy },
                    "复制 JSONPath",
                )
                .render()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                    this.copied_path = Some(copy_path.clone());
                    cx.notify();
                    let target = copy_path.clone();
                    cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1200))
                            .await;
                        let _ = view.update(cx, |this, cx| {
                            if this.copied_path.as_deref() == Some(target.as_str()) {
                                this.copied_path = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                })),
            );
            out.push(row);

            if has_children && !is_collapsed {
                self.render_fields(&field.children, depth + 1, out, cx);
            }
        }
    }
}

impl Render for SchemaCard {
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
            let toggle_label = if self.show_source { "结构" } else { "源码" };
            controls = controls.child(
                div()
                    .id("schema-source-toggle")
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
                "复制 Schema",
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
                    .child(Icon::Database.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "数据 Schema".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-schema-card")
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

        const MAX_VISIBLE_ROWS: usize = 80;
        let mut rows = Vec::new();
        self.render_fields(&self.spec.fields, 0, &mut rows, cx);
        let total = rows.len();
        let mut body = div().w_full().flex().flex_col().gap(px(1.)).p_2();
        let limit = if self.show_all {
            total
        } else {
            total.min(MAX_VISIBLE_ROWS)
        };
        for row in rows.into_iter().take(limit) {
            body = body.child(row);
        }
        if !self.show_all && total > MAX_VISIBLE_ROWS {
            let remaining = total - MAX_VISIBLE_ROWS;
            body = body.child(
                div()
                    .id("schema-expand-all")
                    .mt_1()
                    .h(px(26.))
                    .rounded(px(6.))
                    .bg(rgb(t.surface_subtle))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_all = true;
                        cx.notify();
                    }))
                    .child(format!("展开剩余 {remaining} 项")),
            );
        }
        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_indented_and_json_schema() {
        let yaml = "title: User\nid!: u64 # 主键\nprofile: object\n  nickname?: string # 昵称\n";
        let spec = parse_schema(yaml);
        assert_eq!(spec.title.as_deref(), Some("User"));
        assert!(spec.fields[0].required);
        assert_eq!(spec.fields[1].children[0].path, "$.profile.nickname");
        assert!(spec.fields[1].children[0].nullable);

        let json = r#"{"title":"Order","required":["id"],"properties":{"id":{"type":"string"},"note":{"type":["string","null"]}}}"#;
        let spec = parse_schema(json);
        assert_eq!(spec.title.as_deref(), Some("Order"));
        assert!(spec.fields.iter().any(|f| f.name == "id" && f.required));
        assert!(spec.fields.iter().any(|f| f.name == "note" && f.nullable));
    }
}
