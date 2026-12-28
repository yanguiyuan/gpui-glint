use std::collections::HashMap;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton, TextEntry};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px, rgb, rgba,
};
use serde::Deserialize;

/// Field control kind in [`FormCard`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    Select(Vec<String>),
    Toggle,
}

/// A single field definition in [`FormCard`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormField {
    pub name: String,
    pub label: String,
    pub kind: FormFieldKind,
    pub default: String,
}

/// Parsed specification of a `form` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormSpec {
    pub title: Option<String>,
    pub submit_label: String,
    pub fields: Vec<FormField>,
}

/// Events emitted by [`FormCard`].
#[derive(Clone, Debug)]
pub enum FormEvent {
    Submit(SharedString),
}

#[derive(Deserialize)]
struct JsonFormField {
    name: String,
    #[serde(default)]
    label: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    default: String,
}

#[derive(Deserialize)]
struct JsonFormSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    submit: Option<String>,
    #[serde(default)]
    fields: Vec<JsonFormField>,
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

fn parse_list(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split([',', '，'])
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Streaming-safe parser for `form` fenced blocks.
pub fn parse_form(source: &str) -> FormSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return FormSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonFormSpec>(trimmed)
    {
        return FormSpec {
            title: raw.title,
            submit_label: raw.submit.unwrap_or_else(|| "提交给 Agent".to_owned()),
            fields: raw
                .fields
                .into_iter()
                .map(|f| {
                    let mut kind_buf = [0u8; 16];
                    let kind = match crate::ascii::lower_stack(&f.kind, &mut kind_buf) {
                        Some("select" | "enum") => FormFieldKind::Select(f.options),
                        Some("toggle" | "bool" | "boolean") => FormFieldKind::Toggle,
                        _ => FormFieldKind::Text,
                    };
                    FormField {
                        label: if f.label.is_empty() {
                            f.name.clone()
                        } else {
                            f.label
                        },
                        name: f.name,
                        kind,
                        default: f.default,
                    }
                })
                .collect(),
        };
    }

    let mut spec = FormSpec {
        title: None,
        submit_label: "提交给 Agent".to_owned(),
        fields: Vec::new(),
    };
    let mut current: Option<FormField> = None;
    let mut in_fields = false;

    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("fields:") {
            in_fields = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_fields = true;
            flush_form_field(&mut spec, &mut current);
            let mut field = FormField {
                name: String::new(),
                label: String::new(),
                kind: FormFieldKind::Text,
                default: String::new(),
            };
            apply_form_kv(&mut field, after_dash);
            current = Some(field);
            continue;
        }
        if in_fields
            && let Some(field) = current.as_mut()
        {
            apply_form_kv(field, line);
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("title") => {
                    let t = unquote(v);
                    if !t.is_empty() {
                        spec.title = Some(t);
                    }
                }
                Some("submit" | "submit_label") => {
                    let s = unquote(v);
                    if !s.is_empty() {
                        spec.submit_label = s;
                    }
                }
                _ => {}
            }
        }
    }
    flush_form_field(&mut spec, &mut current);
    spec
}

fn flush_form_field(spec: &mut FormSpec, current: &mut Option<FormField>) {
    if let Some(mut f) = current.take()
        && !f.name.is_empty()
    {
        if f.label.is_empty() {
            f.label = f.name.clone();
        }
        spec.fields.push(f);
    }
}

fn apply_form_kv(field: &mut FormField, line: &str) {
    let Some((k, v)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("name" | "id" | "key") => field.name = val,
        Some("label") => field.label = val,
        Some("type" | "kind") => {
            let mut kind_buf = [0u8; 16];
            field.kind = match crate::ascii::lower_stack(&val, &mut kind_buf) {
                Some("select" | "enum") => FormFieldKind::Select(Vec::new()),
                Some("toggle" | "bool" | "boolean") => FormFieldKind::Toggle,
                _ => FormFieldKind::Text,
            };
        }
        Some("options") => field.kind = FormFieldKind::Select(parse_list(v)),
        Some("default" | "value") => field.default = val,
        _ => {}
    }
}

/// Interactive parameter-collection form card that submits structured Markdown back to the host.
pub struct FormCard {
    source: String,
    spec: FormSpec,
    text_entries: HashMap<usize, Entity<TextEntry>>,
    selected: HashMap<usize, String>,
    toggles: HashMap<usize, bool>,
    submitted: bool,
    show_source: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<FormEvent> for FormCard {}

impl FormCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_form(&source);
        let mut selected = HashMap::new();
        let mut toggles = HashMap::new();
        for (idx, f) in spec.fields.iter().enumerate() {
            match &f.kind {
                FormFieldKind::Select(opts) => {
                    let init = if !f.default.is_empty() {
                        f.default.clone()
                    } else {
                        opts.first().cloned().unwrap_or_default()
                    };
                    selected.insert(idx, init);
                }
                FormFieldKind::Toggle => {
                    let mut buf = [0u8; 8];
                    let on = matches!(
                        crate::ascii::lower_stack(&f.default, &mut buf),
                        Some("true" | "1" | "yes" | "on")
                    );
                    toggles.insert(idx, on);
                }
                FormFieldKind::Text => {}
            }
        }
        Self {
            source,
            spec,
            text_entries: HashMap::new(),
            selected,
            toggles,
            submitted: false,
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
            self.spec = parse_form(&self.source);
            let field_count = self.spec.fields.len();
            self.text_entries.retain(|&idx, _| {
                self.spec
                    .fields
                    .get(idx)
                    .is_some_and(|f| matches!(f.kind, FormFieldKind::Text))
            });
            self.selected.retain(|&idx, _| idx < field_count);
            self.toggles.retain(|&idx, _| idx < field_count);
            for (idx, f) in self.spec.fields.iter().enumerate() {
                match &f.kind {
                    FormFieldKind::Select(opts) => {
                        self.selected.entry(idx).or_insert_with(|| {
                            if !f.default.is_empty() {
                                f.default.clone()
                            } else {
                                opts.first().cloned().unwrap_or_default()
                            }
                        });
                    }
                    FormFieldKind::Toggle => {
                        self.toggles.entry(idx).or_insert_with(|| {
                            let mut buf = [0u8; 8];
                            matches!(
                                crate::ascii::lower_stack(&f.default, &mut buf),
                                Some("true" | "1" | "yes" | "on")
                            )
                        });
                    }
                    FormFieldKind::Text => {}
                }
            }
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            for entry in self.text_entries.values() {
                entry.update(cx, |e, cx| e.set_theme(theme, cx));
            }
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            for entry in self.text_entries.values() {
                entry.update(cx, |e, cx| e.clear_theme(cx));
            }
            cx.notify();
        }
    }

    fn format_submission(&self, cx: &Context<Self>) -> String {
        let title = self
            .spec
            .title
            .clone()
            .unwrap_or_else(|| "参数确认".to_owned());
        let mut lines = vec![format!("### {title}")];
        for (idx, f) in self.spec.fields.iter().enumerate() {
            let value = match &f.kind {
                FormFieldKind::Text => self
                    .text_entries
                    .get(&idx)
                    .map(|e| e.read(cx).value().to_string())
                    .unwrap_or_else(|| f.default.clone()),
                FormFieldKind::Select(_) => self.selected.get(&idx).cloned().unwrap_or_default(),
                FormFieldKind::Toggle => {
                    if self.toggles.get(&idx).copied().unwrap_or(false) {
                        "是".to_owned()
                    } else {
                        "否".to_owned()
                    }
                }
            };
            lines.push(format!("- **{}**: {}", f.label, value));
        }
        lines.join("\n")
    }
}

impl Render for FormCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let override_theme = self.theme;
        let theme = crate::theme::resolve_theme(override_theme, cx);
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
            let toggle_label = if self.show_source { "表单" } else { "源码" };
            controls = controls.child(
                div()
                    .id("form-source-toggle")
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
                    .child(Icon::Pencil.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "参数确认".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-form-card")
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

        let mut body = div().w_full().flex().flex_col().gap_2p5().p_3p5();
        for idx in 0..self.spec.fields.len() {
            let field = self.spec.fields[idx].clone();
            let control = match &field.kind {
                FormFieldKind::Text => {
                    let default = field.default.clone();
                    let entry = self
                        .text_entries
                        .entry(idx)
                        .or_insert_with(|| {
                            cx.new(|cx| {
                                let entry = TextEntry::new(cx, field.label.clone(), default);
                                if let Some(theme) = override_theme {
                                    entry.theme(theme)
                                } else {
                                    entry
                                }
                            })
                        })
                        .clone();
                    div()
                        .flex_1()
                        .min_w(px(160.))
                        .h(px(30.))
                        .px_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .bg(rgb(p.surface))
                        .flex()
                        .items_center()
                        .child(entry)
                        .into_any_element()
                }
                FormFieldKind::Select(opts) => {
                    let current = self.selected.get(&idx).cloned().unwrap_or_default();
                    let mut pills = div().flex().flex_wrap().flex_shrink_0().gap_1p5();
                    for opt in opts {
                        let active = *opt == current;
                        let opt_val = opt.clone();
                        pills = pills.child(
                            div()
                                .id(SharedString::from(format!("form-opt-{idx}-{opt}")))
                                .h(px(26.))
                                .px_2p5()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(if active {
                                    t.accent
                                } else {
                                    t.border_subtle
                                }))
                                .bg(rgb(if active {
                                    t.accent_tint
                                } else {
                                    t.surface_subtle
                                }))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(rgb(if active { t.accent } else { t.text_secondary }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.selected.insert(idx, opt_val.clone());
                                    cx.notify();
                                }))
                                .child(opt.clone()),
                        );
                    }
                    pills.into_any_element()
                }
                FormFieldKind::Toggle => {
                    let on = self.toggles.get(&idx).copied().unwrap_or(false);
                    div()
                        .id(("form-toggle", idx))
                        .w(px(36.))
                        .h(px(20.))
                        .p(px(2.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(rgb(if on { t.accent } else { t.border_strong }))
                        .flex()
                        .items_center()
                        .when(on, |el| el.justify_end())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggles.insert(idx, !on);
                            cx.notify();
                        }))
                        .child(div().size(px(16.)).rounded_full().bg(rgb(0xffffff)))
                        .into_any_element()
                }
            };

            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .text_color(rgb(t.text_secondary))
                            .child(field.label),
                    )
                    .child(control),
            );
        }

        let _ = IconButton::new(Icon::Copy, "");
        body = body.child(
            div().flex().justify_end().pt_1().child(
                div()
                    .id("form-submit-btn")
                    .h(px(30.))
                    .px_3p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .bg(rgb(t.accent))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(t.text_on_accent))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let md = this.format_submission(cx);
                        cx.write_to_clipboard(ClipboardItem::new_string(md.clone()));
                        cx.emit(FormEvent::Submit(md.into()));
                        this.submitted = true;
                        cx.notify();
                        cx.spawn(async move |view, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1200))
                                .await;
                            let _ = view.update(cx, |this, cx| {
                                this.submitted = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    }))
                    .child(if self.submitted {
                        "已提交".to_owned()
                    } else {
                        self.spec.submit_label.clone()
                    }),
            ),
        );

        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_and_json_form() {
        let yaml = "title: 发布配置\nfields:\n  - name: env\n    label: 环境\n    options: [staging, prod]\n    default: staging\n  - name: dry_run\n    label: 仅预演\n    type: toggle\n    default: true\n";
        let spec = parse_form(yaml);
        assert_eq!(spec.fields.len(), 2);
        assert!(matches!(spec.fields[0].kind, FormFieldKind::Select(_)));
        assert_eq!(spec.fields[1].kind, FormFieldKind::Toggle);

        let json = r#"{"title":"Init","fields":[{"name":"pkg","type":"text","default":"demo"}]}"#;
        let spec = parse_form(json);
        assert_eq!(spec.fields[0].default, "demo");
    }
}
