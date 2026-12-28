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

/// A single option column in [`CompareCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompareOption {
    pub name: String,
    pub recommended: bool,
    pub score: Option<String>,
    pub summary: Option<String>,
    pub pros: Vec<String>,
    pub cons: Vec<String>,
}

/// Parsed specification of a `compare` / `decision` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompareSpec {
    pub title: Option<String>,
    pub options: Vec<CompareOption>,
}

#[derive(Deserialize)]
struct JsonCompareOption {
    #[serde(default)]
    name: String,
    #[serde(default)]
    recommended: bool,
    #[serde(default)]
    score: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    pros: Vec<String>,
    #[serde(default)]
    cons: Vec<String>,
}

#[derive(Deserialize)]
struct JsonCompareSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    options: Vec<JsonCompareOption>,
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

fn parse_inline_list(raw: &str) -> Vec<String> {
    let inner = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split([',', '，'])
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Streaming-safe parser for `compare` / `decision` fenced blocks.
pub fn parse_compare(source: &str) -> CompareSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return CompareSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonCompareSpec>(trimmed)
    {
        return CompareSpec {
            title: raw.title,
            options: raw
                .options
                .into_iter()
                .map(|o| CompareOption {
                    name: o.name,
                    recommended: o.recommended,
                    score: o.score,
                    summary: o.summary,
                    pros: o.pros,
                    cons: o.cons,
                })
                .filter(|o| !o.name.is_empty())
                .collect(),
        };
    }

    let mut spec = CompareSpec::default();
    let mut current: Option<CompareOption> = None;
    let mut active_list: Option<&'static str> = None;
    let mut in_options = false;

    for raw_line in source.lines() {
        let indent = raw_line.len() - raw_line.trim_start().len();
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("options:") || line.eq_ignore_ascii_case("items:") {
            in_options = true;
            active_list = None;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            if let Some(list_kind) = active_list
                && indent >= 4
                && !after_dash.starts_with("name:")
                && let Some(opt) = current.as_mut()
            {
                let item = unquote(after_dash);
                if !item.is_empty() {
                    if list_kind == "pros" {
                        opt.pros.push(item);
                    } else {
                        opt.cons.push(item);
                    }
                }
                continue;
            }
            in_options = true;
            active_list = None;
            flush_option(&mut spec, &mut current);
            let mut opt = CompareOption::default();
            if let Some(next_list) = apply_option_kv(&mut opt, after_dash) {
                active_list = Some(next_list);
            }
            current = Some(opt);
            continue;
        }
        if in_options
            && let Some(opt) = current.as_mut()
        {
            active_list = apply_option_kv(opt, line);
            continue;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("title")
        {
            let t = unquote(v);
            if !t.is_empty() {
                spec.title = Some(t);
            }
        }
    }

    flush_option(&mut spec, &mut current);
    spec
}

fn flush_option(spec: &mut CompareSpec, current: &mut Option<CompareOption>) {
    if let Some(opt) = current.take()
        && !opt.name.is_empty()
    {
        spec.options.push(opt);
    }
}

fn apply_option_kv(opt: &mut CompareOption, line: &str) -> Option<&'static str> {
    let (k, v) = line.split_once(':')?;
    let mut key_buf = [0u8; 32];
    let val = v.trim();
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("name" | "title" | "label") => opt.name = unquote(val),
        Some("recommended" | "best" | "pick") => {
            let mut bool_buf = [0u8; 8];
            let raw = unquote(val);
            opt.recommended = matches!(
                crate::ascii::lower_stack(&raw, &mut bool_buf),
                Some("true" | "1" | "yes")
            );
        }
        Some("score" | "rating") => {
            let s = unquote(val);
            if !s.is_empty() {
                opt.score = Some(s);
            }
        }
        Some("summary" | "desc" | "note") => {
            let s = unquote(val);
            if !s.is_empty() {
                opt.summary = Some(s);
            }
        }
        Some("pros") => {
            if val.is_empty() {
                return Some("pros");
            }
            opt.pros.extend(parse_inline_list(val));
        }
        Some("cons") => {
            if val.is_empty() {
                return Some("cons");
            }
            opt.cons.extend(parse_inline_list(val));
        }
        _ => {}
    }
    None
}

/// Events emitted by [`CompareCard`].
#[derive(Clone, Debug)]
pub enum CompareEvent {
    Adopt(SharedString),
}

/// Side-by-side option comparison and decision matrix card.
pub struct CompareCard {
    source: String,
    spec: CompareSpec,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<CompareEvent> for CompareCard {}

impl CompareCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_compare(&source);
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
            self.spec = parse_compare(&self.source);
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

    pub fn spec(&self) -> &CompareSpec {
        &self.spec
    }
}

impl Render for CompareCard {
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
            let toggle_label = if self.show_source { "对比" } else { "源码" };
            controls = controls.child(
                div()
                    .id("compare-card-source-toggle")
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
                "复制对比源码",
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
                    .child(Icon::Shuffle.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "方案对比".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-compare-card")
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

        if self.spec.options.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无对比方案".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let mut grid = div().w_full().min_w_0().flex().flex_wrap().flex_shrink_0().gap_3().p_3();
        for (idx, opt) in self.spec.options.iter().enumerate() {
            let rec_border = if opt.recommended {
                rgb(t.accent)
            } else {
                rgb(t.border_subtle)
            };
            let rec_bg = if opt.recommended {
                rgba((t.accent << 8) | if theme.is_dark() { 0x16 } else { 0x09 })
            } else {
                rgba((p.surface << 8) | 0xff)
            };
            let mut card = div()
                .id(("compare-option", idx))
                .flex_grow(1.)
                .flex_shrink_0()
                .flex_basis(px(210.))
                .min_w(px(210.))
                .p_3p5()
                .rounded(px(9.))
                .border_1()
                .border_color(rec_border)
                .bg(rec_bg)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(t.text))
                                .child(opt.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .when(opt.recommended, |el| {
                                    el.child(
                                        div()
                                            .px_2()
                                            .py(px(1.))
                                            .rounded(px(999.))
                                            .bg(rgb(t.accent_tint))
                                            .text_size(px(10.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(t.accent))
                                            .child("推荐"),
                                    )
                                })
                                .when_some(opt.score.as_ref(), |el, score| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(5.))
                                            .bg(rgb(t.surface_subtle))
                                            .font_family(crate::code_font::family())
                                            .text_size(px(11.))
                                            .text_color(rgb(t.text_secondary))
                                            .child(score.clone()),
                                    )
                                }),
                        ),
                );

            if let Some(summary) = &opt.summary {
                card = card.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(rgb(t.text_secondary))
                        .child(summary.clone()),
                );
            }

            if !opt.pros.is_empty() {
                let mut pros = div().flex().flex_col().gap_1();
                for pro in &opt.pros {
                    pros = pros.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_1p5()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(t.success))
                                    .child("+"),
                            )
                            .child(div().min_w_0().text_color(rgb(t.text)).child(pro.clone())),
                    );
                }
                card = card.child(pros);
            }

            if !opt.cons.is_empty() {
                let mut cons = div().flex().flex_col().gap_1();
                for con in &opt.cons {
                    cons = cons.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_1p5()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(t.danger))
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_color(rgb(t.text_secondary))
                                    .child(con.clone()),
                            ),
                    );
                }
                card = card.child(cons);
            }

            let adopt_name: SharedString = opt.name.clone().into();
            card = card.child(
                div().pt_1().mt_auto().child(
                    div()
                        .id(("compare-adopt", idx))
                        .h(px(26.))
                        .px_2p5()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .border_1()
                        .border_color(rgb(if opt.recommended {
                            t.accent
                        } else {
                            t.border_subtle
                        }))
                        .bg(rgb(if opt.recommended {
                            t.accent_tint
                        } else {
                            t.surface_subtle
                        }))
                        .text_color(rgb(if opt.recommended {
                            t.accent
                        } else {
                            t.text_secondary
                        }))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(CompareEvent::Adopt(adopt_name.clone()));
                        }))
                        .child("采纳此方案"),
                ),
            );

            grid = grid.child(card);
        }

        frame.child(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_compare_with_pros_and_cons() {
        let source = r#"
title: 绘图方案选型
options:
  - name: 原生 GPUI Path
    recommended: true
    score: 9.2
    summary: 零 WebView 开销
    pros: [冷启动快, 自动跟随主题]
    cons: [复杂图表需手绘]
  - name: WebView + ECharts
    score: 7.5
    pros:
      - 图表生态丰富
    cons:
      - 内存开销高
"#;
        let spec = parse_compare(source);
        assert_eq!(spec.title.as_deref(), Some("绘图方案选型"));
        assert_eq!(spec.options.len(), 2);
        assert!(spec.options[0].recommended);
        assert_eq!(spec.options[0].pros, vec!["冷启动快", "自动跟随主题"]);
        assert_eq!(spec.options[1].cons, vec!["内存开销高"]);
    }

    #[test]
    fn parses_json_compare() {
        let json = r#"{"title":"DB","options":[{"name":"SQLite","recommended":true,"pros":["Embedded"]}]}"#;
        let spec = parse_compare(json);
        assert_eq!(spec.options[0].name, "SQLite");
        assert!(spec.options[0].recommended);
    }
}
