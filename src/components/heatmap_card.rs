use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// Parsed specification of a `heatmap` / `matrix` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeatmapSpec {
    pub title: Option<String>,
    pub unit: Option<String>,
    pub cols: Vec<String>,
    pub rows: Vec<(String, Vec<f64>)>,
}

#[derive(Deserialize)]
struct JsonHeatmapRow {
    label: String,
    values: Vec<f64>,
}

#[derive(Deserialize)]
struct JsonHeatmapSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    cols: Vec<String>,
    #[serde(default)]
    rows: Vec<JsonHeatmapRow>,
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

fn parse_str_list(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split([',', '，'])
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_num_list(raw: &str) -> Vec<f64> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split([',', ' '])
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect()
}

/// Streaming-safe parser for `heatmap` / `matrix` fenced blocks.
pub fn parse_heatmap(source: &str) -> HeatmapSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return HeatmapSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonHeatmapSpec>(trimmed)
    {
        return HeatmapSpec {
            title: raw.title,
            unit: raw.unit,
            cols: raw.cols,
            rows: raw
                .rows
                .into_iter()
                .map(|r| {
                    (
                        r.label,
                        r.values.into_iter().filter(|v| v.is_finite()).collect(),
                    )
                })
                .collect(),
        };
    }

    let mut spec = HeatmapSpec::default();
    let mut in_rows = false;
    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("rows:") {
            in_rows = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_rows = true;
            if let Some((label, vals)) = after_dash.split_once(':') {
                let nums = parse_num_list(vals);
                if !label.trim().is_empty() && !nums.is_empty() {
                    spec.rows.push((unquote(label), nums));
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            let val = v.trim();
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("title") if !in_rows => {
                    let t = unquote(val);
                    if !t.is_empty() {
                        spec.title = Some(t);
                    }
                }
                Some("unit") if !in_rows => {
                    let u = unquote(val);
                    if !u.is_empty() {
                        spec.unit = Some(u);
                    }
                }
                Some("cols" | "columns" | "x") if !in_rows => spec.cols = parse_str_list(val),
                _ if in_rows => {
                    let nums = parse_num_list(val);
                    if !nums.is_empty() {
                        spec.rows.push((unquote(k), nums));
                    }
                }
                _ => {}
            }
        }
    }
    spec
}

fn format_num(v: f64) -> String {
    if (v - v.round()).abs() < 0.01 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Native heatmap / intensity matrix card with zero-jitter hover readout.
pub struct HeatmapCard {
    source: String,
    spec: HeatmapSpec,
    min_v: f64,
    max_v: f64,
    col_count: usize,
    hovered_cell: Option<(usize, usize)>,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

fn compute_heatmap_bounds(spec: &HeatmapSpec) -> (f64, f64, usize) {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let mut col_count = spec.cols.len();
    for (_, vals) in &spec.rows {
        col_count = col_count.max(vals.len());
        for &v in vals {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if !min_v.is_finite() {
        min_v = 0.;
        max_v = 1.;
    }
    (min_v, max_v, col_count)
}

impl HeatmapCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_heatmap(&source);
        let (min_v, max_v, col_count) = compute_heatmap_bounds(&spec);
        Self {
            source,
            spec,
            min_v,
            max_v,
            col_count,
            hovered_cell: None,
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
            self.spec = parse_heatmap(&self.source);
            let (min_v, max_v, col_count) = compute_heatmap_bounds(&self.spec);
            self.min_v = min_v;
            self.max_v = max_v;
            self.col_count = col_count;
            self.hovered_cell = None;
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

impl Render for HeatmapCard {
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
            let toggle_label = if self.show_source { "矩阵" } else { "源码" };
            controls = controls.child(
                div()
                    .id("heatmap-source-toggle")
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
                "复制热力图源码",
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
                    .child(Icon::Pulse.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "热力图".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-heatmap-card")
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

        if self.spec.rows.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无热力图数据".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let (min_v, max_v, col_count) = (self.min_v, self.max_v, self.col_count);
        let span = (max_v - min_v).max(1e-6);
        let unit = self.spec.unit.clone().unwrap_or_default();

        let readout = if let Some((r, c)) = self.hovered_cell
            && let Some((row_label, vals)) = self.spec.rows.get(r)
            && let Some(&val) = vals.get(c)
        {
            let col_label = self
                .spec
                .cols
                .get(c)
                .cloned()
                .unwrap_or_else(|| format!("C{}", c + 1));
            format!("{row_label} · {col_label}: {}{unit}", format_num(val))
        } else {
            String::new()
        };

        let mut body = div().w_full().flex().flex_col().gap_2().p_3p5();
        // Fixed-height readout & legend bar (zero jitter)
        body = body.child(
            div()
                .h(px(20.))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .text_size(px(11.))
                .child(
                    div()
                        .font_family(crate::code_font::family())
                        .text_color(rgb(t.text_secondary))
                        .child(readout),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(t.text_muted))
                        .child(format_num(min_v))
                        .children([0x18u8, 0x40, 0x70, 0xa8, 0xe8].into_iter().map(|a| {
                            div()
                                .size(px(10.))
                                .rounded(px(2.))
                                .bg(rgba((t.accent << 8) | a as u32))
                        }))
                        .child(format_num(max_v)),
                ),
        );

        // Column headers
        if !self.spec.cols.is_empty() {
            let mut header_row = div().flex().items_center().gap_1().pl(px(88.));
            for c in 0..col_count {
                let label = self.spec.cols.get(c).cloned().unwrap_or_default();
                header_row = header_row.child(
                    div()
                        .flex_1()
                        .min_w(px(28.))
                        .truncate()
                        .text_center()
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(label),
                );
            }
            body = body.child(header_row);
        }

        for (r_idx, (row_label, vals)) in self.spec.rows.iter().enumerate() {
            let mut row = div().flex().items_center().gap_1().child(
                div()
                    .w(px(84.))
                    .flex_shrink_0()
                    .truncate()
                    .text_right()
                    .pr_1()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_secondary))
                    .child(row_label.clone()),
            );
            for c_idx in 0..col_count {
                let val = vals.get(c_idx).copied().unwrap_or(min_v);
                let ratio = ((val - min_v) / span).clamp(0., 1.);
                let alpha = (0x16 as f64 + ratio * (0xe6 - 0x16) as f64).round() as u32;
                let is_hovered = self.hovered_cell == Some((r_idx, c_idx));
                let fg = if ratio > 0.58 {
                    t.text_on_accent
                } else {
                    t.text
                };
                row = row.child(
                    div()
                        .id(("hm-cell", r_idx * 1000 + c_idx))
                        .flex_1()
                        .min_w(px(28.))
                        .h(px(26.))
                        .rounded(px(4.))
                        .bg(rgba((t.accent << 8) | alpha))
                        .border_1()
                        .border_color(if is_hovered {
                            rgb(t.text)
                        } else {
                            rgba(0x00000000)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(crate::code_font::family())
                        .text_size(px(10.))
                        .text_color(rgb(fg))
                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                            if *hovered {
                                if this.hovered_cell != Some((r_idx, c_idx)) {
                                    this.hovered_cell = Some((r_idx, c_idx));
                                    cx.notify();
                                }
                            } else if this.hovered_cell == Some((r_idx, c_idx)) {
                                this.hovered_cell = None;
                                cx.notify();
                            }
                        }))
                        .child(format_num(val)),
                );
            }
            body = body.child(row);
        }

        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_and_json_heatmap() {
        let yaml = "title: 错误分布\nunit: 次\ncols: [Mon, Tue, Wed]\nrows:\n  - API: [2, 8, 1]\n  - DB: [0, 3, 5]\n";
        let spec = parse_heatmap(yaml);
        assert_eq!(spec.title.as_deref(), Some("错误分布"));
        assert_eq!(spec.cols, vec!["Mon", "Tue", "Wed"]);
        assert_eq!(spec.rows.len(), 2);
        assert_eq!(spec.rows[0].1, vec![2., 8., 1.]);

        let json = r#"{"cols":["A","B"],"rows":[{"label":"R1","values":[1,4]}]}"#;
        let spec = parse_heatmap(json);
        assert_eq!(spec.rows[0].0, "R1");
    }
}
