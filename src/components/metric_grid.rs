use std::time::Duration;

use super::{CodeCard, Icon, IconButton, SegmentOption, SegmentedControl};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    ParentElement, PathBuilder, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    canvas, div, point, px, rgb, rgba,
};
use serde::Deserialize;

/// Semantic trend direction for a metric card delta and sparkline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricTrend {
    Positive,
    Negative,
    #[default]
    Neutral,
}

impl MetricTrend {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("positive" | "up" | "good" | "success" | "ok") => Self::Positive,
            Some("negative" | "down" | "bad" | "error" | "danger" | "warn" | "warning") => {
                Self::Negative
            }
            _ => Self::Neutral,
        }
    }

    fn colors(self, theme: ThemePreset) -> (u32, u32) {
        let t = theme.tokens();
        match self {
            Self::Positive => (t.success, t.success_tint),
            Self::Negative => (t.danger, t.danger_tint),
            Self::Neutral => (t.text_muted, t.surface_subtle),
        }
    }

    fn sparkline_color(self, theme: ThemePreset) -> u32 {
        let t = theme.tokens();
        match self {
            Self::Positive => t.success,
            Self::Negative => t.danger,
            Self::Neutral => t.accent,
        }
    }
}

/// A single KPI metric item parsed from a `metric` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetricItem {
    pub label: String,
    pub value: String,
    pub delta: Option<String>,
    pub trend: MetricTrend,
    pub note: Option<String>,
    pub sparkline: Vec<f32>,
}

#[derive(Deserialize)]
struct JsonMetricItem {
    #[serde(default)]
    label: String,
    #[serde(default)]
    value: serde_json::Value,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    trend: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    sparkline: Vec<f32>,
}

#[derive(Deserialize)]
struct JsonMetricEnvelope {
    items: Vec<JsonMetricItem>,
}

impl From<JsonMetricItem> for MetricItem {
    fn from(raw: JsonMetricItem) -> Self {
        let value = match raw.value {
            serde_json::Value::String(s) => s,
            serde_json::Value::Null => String::new(),
            other => other.to_string(),
        };
        Self {
            label: raw.label,
            value,
            delta: raw.delta,
            trend: raw
                .trend
                .as_deref()
                .map(MetricTrend::from_str)
                .unwrap_or_default(),
            note: raw.note,
            sparkline: raw
                .sparkline
                .into_iter()
                .filter(|v| v.is_finite())
                .collect(),
        }
    }
}

/// Streaming-safe parser for `metric` / `metrics` fenced blocks.
///
/// Accepts either a lightweight YAML-style list or JSON (`[...]` / `{ "items": [...] }`).
/// Incomplete trailing lines during streaming are ignored cleanly.
pub fn parse_metrics(source: &str) -> Vec<MetricItem> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[')
        && let Ok(items) = serde_json::from_str::<Vec<JsonMetricItem>>(trimmed)
    {
        return items
            .into_iter()
            .map(MetricItem::from)
            .filter(|item| !item.label.is_empty() || !item.value.is_empty())
            .collect();
    }
    if trimmed.starts_with('{')
        && let Ok(envelope) = serde_json::from_str::<JsonMetricEnvelope>(trimmed)
    {
        return envelope
            .items
            .into_iter()
            .map(MetricItem::from)
            .filter(|item| !item.label.is_empty() || !item.value.is_empty())
            .collect();
    }

    let mut items = Vec::new();
    let mut current: Option<MetricItem> = None;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("items:") {
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            if let Some(item) = current.take()
                && (!item.label.is_empty() || !item.value.is_empty())
            {
                items.push(item);
            }
            let mut item = MetricItem::default();
            apply_metric_kv(&mut item, after_dash);
            current = Some(item);
        } else if let Some(item) = current.as_mut() {
            apply_metric_kv(item, line);
        }
    }

    if let Some(item) = current
        && (!item.label.is_empty() || !item.value.is_empty())
    {
        items.push(item);
    }
    items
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

fn apply_metric_kv(item: &mut MetricItem, line: &str) {
    let Some((key, value)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = value.trim();
    match crate::ascii::lower_stack(key.trim(), &mut key_buf) {
        Some("label" | "name" | "title") => item.label = unquote(val),
        Some("value" | "val") => item.value = unquote(val),
        Some("delta" | "change") => {
            let v = unquote(val);
            if !v.is_empty() {
                item.delta = Some(v);
            }
        }
        Some("trend" | "status") => item.trend = MetricTrend::from_str(&unquote(val)),
        Some("note" | "desc" | "subtitle") => {
            let v = unquote(val);
            if !v.is_empty() {
                item.note = Some(v);
            }
        }
        Some("sparkline" | "spark" | "series") => {
            item.sparkline = parse_number_list(val);
        }
        _ => {}
    }
}

fn parse_number_list(raw: &str) -> Vec<f32> {
    let inner = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .collect()
}

fn rgb_with_alpha(hex: u32, alpha: u8) -> u32 {
    (hex << 8) | alpha as u32
}

/// Events emitted by [`MetricGrid`].
#[derive(Clone, Debug)]
pub enum MetricEvent {
    InsertMarkdown(SharedString),
}

/// Native GPUI KPI strip component with optional sparklines and source toggle.
pub struct MetricGrid {
    source: String,
    items: Vec<MetricItem>,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    show_source: bool,
    copied: bool,
    hovered: bool,
    cols: usize,
}

fn metric_cols_for_width(width: f32) -> usize {
    (((width + 12.) / 167.).floor() as usize).clamp(1, 6)
}

impl EventEmitter<MetricEvent> for MetricGrid {}

impl MetricGrid {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let items = parse_metrics(&source);
        Self {
            source,
            items,
            theme: None,
            source_editor: None,
            show_source: false,
            copied: false,
            hovered: false,
            cols: 3,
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
            self.items = parse_metrics(&self.source);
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

    pub fn items(&self) -> &[MetricItem] {
        &self.items
    }

    fn render_sparkline(&self, data: &[f32], color: u32) -> impl IntoElement {
        let points = data.to_vec();
        div().w_full().h(px(28.)).mt_2().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    if points.len() < 2 {
                        return;
                    }
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 2. || h <= 2. {
                        return;
                    }
                    let mut min_v = f32::INFINITY;
                    let mut max_v = f32::NEG_INFINITY;
                    for &v in &points {
                        min_v = min_v.min(v);
                        max_v = max_v.max(v);
                    }
                    let span = (max_v - min_v).max(1e-6);
                    let pad_y = 3.0_f32;
                    let usable_h = (h - pad_y * 2.).max(1.);
                    let step_x = w / (points.len() - 1) as f32;

                    let coords: Vec<_> = points
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            let x = bounds.origin.x + px(i as f32 * step_x);
                            let ratio = if (max_v - min_v).abs() < 1e-6 {
                                0.5
                            } else {
                                (v - min_v) / span
                            };
                            let y = bounds.origin.y + px(pad_y + (1. - ratio) * usable_h);
                            point(x, y)
                        })
                        .collect();

                    let mut fill = PathBuilder::fill();
                    let base_y = bounds.origin.y + px(h);
                    fill.move_to(point(coords[0].x, base_y));
                    for &pt in &coords {
                        fill.line_to(pt);
                    }
                    if let Some(last) = coords.last() {
                        fill.line_to(point(last.x, base_y));
                    }
                    fill.close();
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, rgba(rgb_with_alpha(color, 0x24)));
                    }

                    let mut stroke = PathBuilder::stroke(px(1.75));
                    stroke.move_to(coords[0]);
                    for &pt in &coords[1..] {
                        stroke.line_to(pt);
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, rgb(color));
                    }
                },
            )
            .size_full(),
        )
    }

    fn render_card(&self, index: usize, item: &MetricItem, theme: ThemePreset) -> impl IntoElement {
        let t = theme.tokens();
        let p = theme.palette();
        let (delta_fg, delta_bg) = item.trend.colors(theme);
        let spark_color = item.trend.sparkline_color(theme);

        div()
            .id(("metric-card", index))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .p_3()
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .bg(rgb(p.surface))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(t.text_muted))
                            .child(item.label.clone()),
                    )
                    .when_some(item.delta.as_ref(), |el, delta| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .max_w(px(160.))
                                .min_w_0()
                                .overflow_hidden()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(10.))
                                .bg(rgb(delta_bg))
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(delta_fg))
                                .child(delta.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .mt_1()
                    .text_size(px(22.))
                    .line_height(px(28.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(t.text))
                    .child(if item.value.is_empty() {
                        "—".to_owned()
                    } else {
                        item.value.clone()
                    }),
            )
            .when(item.sparkline.len() >= 2, |el| {
                el.child(self.render_sparkline(&item.sparkline, spark_color))
            })
            .when_some(item.note.as_ref(), |el, note| {
                el.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .mt_1p5()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(rgb(t.text_muted))
                        .child(note.clone()),
                )
            })
    }
}

impl Render for MetricGrid {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let show_chrome = self.hovered || self.show_source;

        let mut root = div()
            .id("glass-metric-grid")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .when(has_editor, |el| {
                el.rounded(px(9.))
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
            })
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.hovered != *hovered {
                    this.hovered = *hovered;
                    cx.notify();
                }
            }));

        if has_editor {
            let entity = cx.entity();
            let switch = SegmentedControl::new([
                SegmentOption::new("指标"),
                SegmentOption::new("源码"),
            ])
            .id("metric-mode-switch")
            .theme(theme)
            .selected(usize::from(self.show_source))
            .on_change(move |index, _, cx| {
                entity.update(cx, |this, cx| {
                    this.show_source = index == 1;
                    cx.notify();
                });
            })
            .render();

            let copy_btn = IconButton::new(
                if self.copied { Icon::Check } else { Icon::Copy },
                "复制指标源码",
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
            }));

            root = root.child(
                div()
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
                    .when(!show_chrome, |el| el.opacity(0.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::Pulse.render(14.).text_color(rgb(t.text_muted)))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(t.text))
                                    .child("指标"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("metric-insert-doc")
                                    .h(px(22.))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.accent))
                                    .bg(rgb(t.accent_tint))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        let md = format!("```metric\n{}\n```", this.source.trim());
                                        cx.emit(MetricEvent::InsertMarkdown(md.into()));
                                    }))
                                    .child("插入文档"),
                            )
                            .child(switch)
                            .child(copy_btn),
                    ),
            );
        }

        if self.show_source
            && let Some(editor) = &self.source_editor
        {
            return root.child(editor.clone());
        }

        if self.items.is_empty() {
            return root.child(
                div()
                    .w_full()
                    .p_3()
                    .when(!has_editor, |el| {
                        el.rounded(px(9.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(p.surface))
                    })
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无指标数据".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let cards: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| self.render_card(index, item, theme))
            .collect();
        let max_cols = self.cols.max(1);
        let rows = cards.len().div_ceil(max_cols).max(1);
        let per_row = cards.len().div_ceil(rows).max(1);
        let weak = cx.entity().downgrade();
        let mut grid = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_3()
            .when(has_editor, |el| el.p_3())
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(first) = bounds.first() {
                    let w = f32::from(first.size.width);
                    let next_cols = metric_cols_for_width(w);
                    if w > 0. {
                        let _ = weak.update(cx, |this, cx| {
                            if this.cols != next_cols {
                                this.cols = next_cols;
                                cx.notify();
                            }
                        });
                    }
                }
            });
        let mut iter = cards.into_iter();
        loop {
            let mut row = div().w_full().min_w_0().flex().flex_shrink_0().gap_3();
            let mut count = 0usize;
            for _ in 0..per_row {
                if let Some(card) = iter.next() {
                    row = row.child(card);
                    count += 1;
                }
            }
            if count == 0 {
                break;
            }
            grid = grid.child(row);
        }
        root.child(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_metrics_with_sparklines() {
        let source = r#"
- label: P99 延迟
  value: 42ms
  delta: -18%
  trend: positive
  sparkline: [68, 61, 55, 49, 44, 42]
- label: 错误率
  value: 0.12%
  delta: +0.04%
  trend: negative
  note: 高于基线
- label: 吞吐量
  value: 14.2k req/s
"#;
        let items = parse_metrics(source);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].label, "P99 延迟");
        assert_eq!(items[0].value, "42ms");
        assert_eq!(items[0].delta.as_deref(), Some("-18%"));
        assert_eq!(items[0].trend, MetricTrend::Positive);
        assert_eq!(items[0].sparkline, vec![68., 61., 55., 49., 44., 42.]);
        assert_eq!(items[1].trend, MetricTrend::Negative);
        assert_eq!(items[1].note.as_deref(), Some("高于基线"));
        assert_eq!(items[2].trend, MetricTrend::Neutral);
    }

    #[test]
    fn parses_streaming_partial_metrics_without_error() {
        let partial = "- label: P99\n  value: 42ms\n- label: 吞吐\n  sparkline: [10, 20, ";
        let items = parse_metrics(partial);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].value, "42ms");
        assert_eq!(items[1].label, "吞吐");
        assert_eq!(items[1].sparkline, vec![10., 20.]);
    }

    #[test]
    fn parses_json_array_and_object_envelope() {
        let arr = r#"[{"label":"CPU","value":63,"delta":"+4%","trend":"up","sparkline":[50,60,63]}]"#;
        let items = parse_metrics(arr);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "CPU");
        assert_eq!(items[0].value, "63");
        assert_eq!(items[0].trend, MetricTrend::Positive);

        let obj = r#"{"items":[{"label":"Mem","value":"1.2GB"}]}"#;
        let items = parse_metrics(obj);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].value, "1.2GB");
    }
}
