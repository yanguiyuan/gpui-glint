use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::{
    CodeCard, DataTable, Icon, IconButton, SegmentOption, SegmentedControl, TableCell,
    TableColumn, TableRow,
};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    MouseButton, ParentElement, PathBuilder, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, point, px, rgb, rgba,
};
use serde::Deserialize;

/// Supported native chart visualizations in [`ChartCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    #[default]
    Bar,
    HorizontalBar,
    Line,
    Area,
    Donut,
}

impl ChartKind {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("hbar" | "horizontal" | "horizontal_bar" | "rank") => Self::HorizontalBar,
            Some("line" | "trend") => Self::Line,
            Some("area") => Self::Area,
            Some("donut" | "pie" | "ring") => Self::Donut,
            _ => Self::Bar,
        }
    }
}

/// A single labeled numeric datum.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartPoint {
    pub label: String,
    pub value: f64,
}

/// A named series of data points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSeries {
    pub name: String,
    pub data: Vec<ChartPoint>,
}

/// Parsed specification of a `chart` / `charts` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSpec {
    pub kind: ChartKind,
    pub title: Option<String>,
    pub x_label: Option<String>,
    pub y_label: Option<String>,
    pub series: Vec<ChartSeries>,
}

#[derive(Deserialize)]
struct JsonChartPoint {
    label: String,
    value: f64,
}

#[derive(Deserialize)]
struct JsonChartSeries {
    #[serde(default)]
    name: String,
    #[serde(default)]
    data: Vec<JsonChartPoint>,
}

#[derive(Deserialize)]
struct JsonChartSpec {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    x: Option<String>,
    #[serde(default)]
    y: Option<String>,
    #[serde(default)]
    series: Vec<JsonChartSeries>,
    #[serde(default)]
    data: Vec<JsonChartPoint>,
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

fn parse_inline_points(raw: &str) -> Vec<ChartPoint> {
    let inner = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    let mut points = Vec::new();
    for entry in inner.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some((k, v)) = entry.split_once(':') {
            let label = unquote(k);
            if let Ok(value) = v.trim().parse::<f64>()
                && value.is_finite()
                && !label.is_empty()
            {
                points.push(ChartPoint { label, value });
            }
        }
    }
    points
}

/// Streaming-safe parser for `chart` / `charts` fenced blocks.
pub fn parse_chart(source: &str) -> ChartSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return ChartSpec::default();
    }

    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonChartSpec>(trimmed)
    {
        let mut series: Vec<ChartSeries> = raw
            .series
            .into_iter()
            .map(|s| ChartSeries {
                name: if s.name.is_empty() {
                    "数值".to_owned()
                } else {
                    s.name
                },
                data: s
                    .data
                    .into_iter()
                    .filter(|p| p.value.is_finite())
                    .map(|p| ChartPoint {
                        label: p.label,
                        value: p.value,
                    })
                    .collect(),
            })
            .filter(|s| !s.data.is_empty())
            .collect();
        if series.is_empty() && !raw.data.is_empty() {
            series.push(ChartSeries {
                name: raw.y.clone().unwrap_or_else(|| "数值".to_owned()),
                data: raw
                    .data
                    .into_iter()
                    .filter(|p| p.value.is_finite())
                    .map(|p| ChartPoint {
                        label: p.label,
                        value: p.value,
                    })
                    .collect(),
            });
        }
        return ChartSpec {
            kind: raw.kind.as_deref().map(ChartKind::from_str).unwrap_or_default(),
            title: raw.title,
            x_label: raw.x,
            y_label: raw.y,
            series,
        };
    }

    let mut spec = ChartSpec::default();
    let mut current_series: Option<ChartSeries> = None;
    let mut pending_label: Option<String> = None;
    let mut in_series = false;
    let mut top_level_data = Vec::new();

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("series:") {
            in_series = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            if let Some((k, v)) = after_dash.split_once(':') {
                let mut key_buf = [0u8; 32];
                let val = v.trim();
                match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                    Some("name") => {
                        in_series = true;
                        flush_pending_series(&mut spec, &mut current_series);
                        current_series = Some(ChartSeries {
                            name: unquote(val),
                            data: Vec::new(),
                        });
                        pending_label = None;
                    }
                    Some("label" | "x") => {
                        pending_label = Some(unquote(val));
                    }
                    Some("value" | "y") => {
                        if let (Some(label), Ok(value)) =
                            (pending_label.take(), val.parse::<f64>())
                            && value.is_finite()
                        {
                            let pt = ChartPoint { label, value };
                            if let Some(s) = current_series.as_mut() {
                                s.data.push(pt);
                            } else {
                                top_level_data.push(pt);
                            }
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            let val = v.trim();
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("type" | "kind") if !in_series => spec.kind = ChartKind::from_str(&unquote(val)),
                Some("title") if !in_series => {
                    let t = unquote(val);
                    if !t.is_empty() {
                        spec.title = Some(t);
                    }
                }
                Some("x" | "x_label") if !in_series => {
                    let t = unquote(val);
                    if !t.is_empty() {
                        spec.x_label = Some(t);
                    }
                }
                Some("y" | "y_label") if !in_series => {
                    let t = unquote(val);
                    if !t.is_empty() {
                        spec.y_label = Some(t);
                    }
                }
                Some("label") => {
                    pending_label = Some(unquote(val));
                }
                Some("value") => {
                    if let (Some(label), Ok(value)) = (pending_label.take(), val.parse::<f64>())
                        && value.is_finite()
                    {
                        let pt = ChartPoint { label, value };
                        if let Some(s) = current_series.as_mut() {
                            s.data.push(pt);
                        } else {
                            top_level_data.push(pt);
                        }
                    }
                }
                Some("data" | "values") => {
                    let parsed = parse_inline_points(val);
                    if !parsed.is_empty() {
                        if let Some(s) = current_series.as_mut() {
                            s.data.extend(parsed);
                        } else {
                            top_level_data.extend(parsed);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    flush_pending_series(&mut spec, &mut current_series);
    if !top_level_data.is_empty() {
        spec.series.push(ChartSeries {
            name: spec.y_label.clone().unwrap_or_else(|| "数值".to_owned()),
            data: top_level_data,
        });
    }
    spec
}

fn flush_pending_series(spec: &mut ChartSpec, current: &mut Option<ChartSeries>) {
    if let Some(series) = current.take()
        && !series.data.is_empty()
    {
        spec.series.push(series);
    }
}

fn format_value(value: f64) -> String {
    let abs = value.abs();
    if abs >= 1_000_000. {
        format!("{:.1}M", value / 1_000_000.)
    } else if abs >= 10_000. {
        format!("{:.1}k", value / 1_000.)
    } else if (value - value.round()).abs() < 0.01 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.1}")
    }
}

fn rgb_with_alpha(hex: u32, alpha: u8) -> u32 {
    (hex << 8) | alpha as u32
}

fn series_palette(theme: ThemePreset) -> [u32; 6] {
    if theme.is_dark() {
        [
            theme.tokens().accent,
            theme.tokens().success,
            0xf0b85a,
            0xc792ea,
            0x56cfe1,
            theme.tokens().danger,
        ]
    } else {
        [
            theme.tokens().accent,
            theme.tokens().success,
            0xd9822b,
            0x7a4ea3,
            0x0e8a9c,
            theme.tokens().danger,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChartTab {
    Chart,
    Data,
    Source,
}

/// Events emitted by [`ChartCard`].
#[derive(Clone, Debug)]
pub enum ChartEvent {
    InsertMarkdown(SharedString),
}

/// Native GPUI chart card supporting bar, horizontal bar, line, area, and donut charts
/// alongside an interactive `DataTable` tab and optional `CodeCard` source editor.
pub struct ChartCard {
    source: String,
    spec: ChartSpec,
    categories: Vec<String>,
    matrix: Vec<Vec<Option<f64>>>,
    tab: ChartTab,
    hidden_series: HashSet<usize>,
    hovered_index: Option<usize>,
    data_table: Option<Entity<DataTable>>,
    data_table_theme: Option<ThemePreset>,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    copied: bool,
    hovered: bool,
}

impl EventEmitter<ChartEvent> for ChartCard {}

fn build_chart_index(spec: &ChartSpec) -> (Vec<String>, Vec<Vec<Option<f64>>>) {
    let mut categories = Vec::new();
    let mut cat_map: HashMap<&str, usize> = HashMap::new();
    for s in &spec.series {
        for pt in &s.data {
            if !cat_map.contains_key(pt.label.as_str()) {
                let idx = categories.len();
                cat_map.insert(pt.label.as_str(), idx);
                categories.push(pt.label.clone());
            }
        }
    }
    let cat_count = categories.len();
    let mut matrix = vec![vec![None; cat_count]; spec.series.len()];
    for (s_idx, s) in spec.series.iter().enumerate() {
        for pt in &s.data {
            if let Some(&c_idx) = cat_map.get(pt.label.as_str()) {
                matrix[s_idx][c_idx] = Some(pt.value);
            }
        }
    }
    (categories, matrix)
}

impl ChartCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_chart(&source);
        let (categories, matrix) = build_chart_index(&spec);
        Self {
            source,
            spec,
            categories,
            matrix,
            tab: ChartTab::Chart,
            hidden_series: HashSet::new(),
            hovered_index: None,
            data_table: None,
            data_table_theme: None,
            theme: None,
            source_editor: None,
            copied: false,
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
            self.spec = parse_chart(&self.source);
            let (categories, matrix) = build_chart_index(&self.spec);
            self.categories = categories;
            self.matrix = matrix;
            self.data_table = None;
            self.hovered_index = None;
            self.hidden_series.clear();
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            if let Some(table) = &self.data_table {
                table.update(cx, |table, cx| table.set_theme(theme, cx));
                self.data_table_theme = Some(theme);
            }
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            if let Some(table) = &self.data_table {
                table.update(cx, |table, cx| table.clear_theme(cx));
                self.data_table_theme = None;
            }
            cx.notify();
        }
    }

    pub fn spec(&self) -> &ChartSpec {
        &self.spec
    }

    fn ensure_data_table(&mut self, cx: &mut Context<Self>) -> Entity<DataTable> {
        if let Some(table) = &self.data_table {
            if self.data_table_theme != self.theme {
                match self.theme {
                    Some(t) => table.update(cx, |tbl, cx| tbl.set_theme(t, cx)),
                    None => table.update(cx, |tbl, cx| tbl.clear_theme(cx)),
                }
                self.data_table_theme = self.theme;
            }
            return table.clone();
        }
        let x_title = self
            .spec
            .x_label
            .clone()
            .unwrap_or_else(|| "类别".to_owned());
        let mut columns = vec![TableColumn::new(x_title, 160.).flexible().sortable()];
        for s in &self.spec.series {
            columns.push(TableColumn::new(s.name.clone(), 110.).right().sortable());
        }
        let rows: Vec<TableRow> = self
            .categories
            .iter()
            .enumerate()
            .map(|(row_idx, cat)| {
                let mut cells = vec![TableCell::text(cat.clone())];
                for s_idx in 0..self.spec.series.len() {
                    match self
                        .matrix
                        .get(s_idx)
                        .and_then(|row| row.get(row_idx))
                        .copied()
                        .flatten()
                    {
                        Some(v) => cells.push(TableCell::mono(format_value(v)).sort_number(v)),
                        None => cells.push(TableCell::mono("—")),
                    }
                }
                TableRow::new(format!("row-{row_idx}"), cells)
            })
            .collect();
        let override_theme = self.theme;
        let table = cx.new(|cx| {
            let tbl = DataTable::new(cx, columns, rows).compact().document();
            if let Some(theme) = override_theme {
                tbl.theme(theme)
            } else {
                tbl
            }
        });
        self.data_table_theme = override_theme;
        self.data_table = Some(table.clone());
        table
    }

    fn visible_series(&self) -> Vec<(usize, &ChartSeries)> {
        self.spec
            .series
            .iter()
            .enumerate()
            .filter(|(idx, _)| !self.hidden_series.contains(idx))
            .collect()
    }

    fn render_legend(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let palette = series_palette(theme);
        let t = theme.tokens();
        let mut row = div().flex().flex_wrap().flex_shrink_0().items_center().gap_2();
        for (idx, series) in self.spec.series.iter().enumerate() {
            let color = palette[idx % palette.len()];
            let hidden = self.hidden_series.contains(&idx);
            row = row.child(
                div()
                    .id(("chart-legend", idx))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2()
                    .py(px(2.))
                    .rounded(px(999.))
                    .cursor_pointer()
                    .bg(rgb(t.surface_subtle))
                    .opacity(if hidden { 0.45 } else { 1. })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.hidden_series.remove(&idx) {
                            this.hidden_series.insert(idx);
                        }
                        cx.notify();
                    }))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(color)))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_secondary))
                            .child(series.name.clone()),
                    ),
            );
        }
        row
    }

    fn render_hover_readout(&self, categories: &[String], theme: ThemePreset) -> Option<gpui::Div> {
        let idx = self.hovered_index?;
        let label = categories.get(idx)?;
        let t = theme.tokens();
        let palette = series_palette(theme);
        let mut bar = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_3()
            .text_size(px(11.))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(t.text))
                    .child(label.clone()),
            );

        if self.spec.kind == ChartKind::Donut {
            if let Some(series) = self.spec.series.first()
                && let Some(pt) = series.data.get(idx)
            {
                let total: f64 = series
                    .data
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.hidden_series.contains(i))
                    .map(|(_, p)| p.value.max(0.))
                    .sum();
                let pct = if total > 0. {
                    pt.value.max(0.) / total * 100.
                } else {
                    0.
                };
                bar = bar.child(
                    div()
                        .font_family(crate::code_font::family())
                        .text_color(rgb(palette[idx % palette.len()]))
                        .child(format!("{} ({pct:.1}%)", format_value(pt.value))),
                );
            }
        } else {
            for (s_idx, series) in self.visible_series() {
                if let Some(val) = self
                    .matrix
                    .get(s_idx)
                    .and_then(|row| row.get(idx))
                    .copied()
                    .flatten()
                {
                    let color = palette[s_idx % palette.len()];
                    bar = bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                            .child(
                                div()
                                    .font_family(crate::code_font::family())
                                    .text_color(rgb(t.text_secondary))
                                    .child(format!("{}: {}", series.name, format_value(val))),
                            ),
                    );
                }
            }
        }
        Some(bar)
    }

    fn render_bar(&self, categories: &[String], cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let palette = series_palette(theme);
        let visible = self.visible_series();
        let max_val = visible
            .iter()
            .flat_map(|(_, s)| s.data.iter().map(|p| p.value.max(0.)))
            .fold(0.0_f64, f64::max)
            .max(1e-6);
        let plot_height = 176.0_f32;

        let mut y_axis = div()
            .w(px(46.))
            .h(px(plot_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .font_family(crate::code_font::family())
            .text_size(px(10.))
            .text_color(rgb(t.text_muted));
        for step in [1.0, 0.5, 0.0] {
            y_axis = y_axis.child(format_value(max_val * step));
        }

        let mut cols = div()
            .flex_1()
            .h(px(plot_height))
            .min_w_0()
            .relative()
            .flex()
            .items_end()
            .justify_around()
            .gap_2()
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(rgb(t.border_subtle))
                    .opacity(0.6),
            )
            .child(
                div()
                    .absolute()
                    .top(px(plot_height / 2.))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(rgb(t.border_subtle))
                    .opacity(0.6),
            );

        for (c_idx, _cat) in categories.iter().enumerate() {
            let is_hovered = self.hovered_index == Some(c_idx);
            let mut group = div()
                .id(("chart-bar-group", c_idx))
                .flex_1()
                .min_w(px(28.))
                .h_full()
                .flex()
                .items_end()
                .justify_center()
                .gap(px(4.))
                .px_1()
                .rounded_t(px(4.))
                .when(is_hovered, |el| el.bg(rgb(t.surface_subtle)))
                .on_hover(cx.listener(move |this, hovered, _, cx| {
                    if *hovered {
                        if this.hovered_index != Some(c_idx) {
                            this.hovered_index = Some(c_idx);
                            cx.notify();
                        }
                    } else if this.hovered_index == Some(c_idx) {
                        this.hovered_index = None;
                        cx.notify();
                    }
                }));
            for (s_idx, _) in &visible {
                let value = self
                    .matrix
                    .get(*s_idx)
                    .and_then(|row| row.get(c_idx))
                    .copied()
                    .flatten()
                    .unwrap_or(0.)
                    .max(0.);
                let bar_h = ((value / max_val) as f32 * (plot_height - 12.)).max(if value > 0. {
                    3.
                } else {
                    0.
                });
                let color = palette[*s_idx % palette.len()];
                group = group.child(
                    div()
                        .flex_1()
                        .max_w(px(34.))
                        .h(px(bar_h))
                        .rounded_t(px(4.))
                        .bg(rgb(color)),
                );
            }
            cols = cols.child(group);
        }

        let mut x_labels = div().flex().items_center().pl(px(54.)).gap_2();
        for cat in categories {
            x_labels = x_labels.child(
                div()
                    .flex_1()
                    .min_w(px(28.))
                    .truncate()
                    .text_center()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(cat.clone()),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_2().child(y_axis).child(cols))
            .child(x_labels)
    }

    fn render_hbar(&self, categories: &[String], cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let palette = series_palette(theme);
        let visible = self.visible_series();
        let max_val = visible
            .iter()
            .flat_map(|(_, s)| s.data.iter().map(|p| p.value.max(0.)))
            .fold(0.0_f64, f64::max)
            .max(1e-6);

        let mut rows = div().flex().flex_col().gap_2p5();
        for (c_idx, cat) in categories.iter().enumerate() {
            let is_hovered = self.hovered_index == Some(c_idx);
            let mut bars = div().flex_1().min_w_0().flex().flex_col().gap_1();
            for (s_idx, _) in &visible {
                let value = self
                    .matrix
                    .get(*s_idx)
                    .and_then(|row| row.get(c_idx))
                    .copied()
                    .flatten()
                    .unwrap_or(0.)
                    .max(0.);
                let pct = (value / max_val).clamp(0.01, 1.) as f32;
                let color = palette[*s_idx % palette.len()];
                bars = bars.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .h(px(12.))
                                .rounded(px(4.))
                                .bg(rgb(t.surface_subtle))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(pct))
                                        .rounded(px(4.))
                                        .bg(rgb(color)),
                                ),
                        )
                        .child(
                            div()
                                .w(px(52.))
                                .flex_shrink_0()
                                .text_right()
                                .font_family(crate::code_font::family())
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(format_value(value)),
                        ),
                );
            }

            rows = rows.child(
                div()
                    .id(("chart-hbar-row", c_idx))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_1p5()
                    .py_1()
                    .rounded(px(6.))
                    .when(is_hovered, |el| el.bg(rgb(t.surface_subtle)))
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        if *hovered {
                            if this.hovered_index != Some(c_idx) {
                                this.hovered_index = Some(c_idx);
                                cx.notify();
                            }
                        } else if this.hovered_index == Some(c_idx) {
                            this.hovered_index = None;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(t.text))
                            .child(cat.clone()),
                    )
                    .child(bars),
            );
        }
        rows
    }

    fn render_line_or_area(&self, categories: &[String], area: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let palette = series_palette(theme);
        let visible = self.visible_series();
        let max_val = visible
            .iter()
            .flat_map(|(_, s)| s.data.iter().map(|p| p.value))
            .fold(f64::NEG_INFINITY, f64::max);
        let min_val = visible
            .iter()
            .flat_map(|(_, s)| s.data.iter().map(|p| p.value))
            .fold(f64::INFINITY, f64::min)
            .min(0.);
        let (min_val, max_val) = if min_val.is_finite() && max_val.is_finite() {
            (min_val, max_val.max(min_val + 1.))
        } else {
            (0., 1.)
        };
        let span = (max_val - min_val).max(1e-6);
        let plot_height = 176.0_f32;
        let grid_color = t.border_subtle;

        let series_data: Vec<(u32, Vec<Option<f64>>)> = visible
            .iter()
            .map(|(s_idx, _)| {
                let color = palette[*s_idx % palette.len()];
                let vals = self.matrix.get(*s_idx).cloned().unwrap_or_default();
                (color, vals)
            })
            .collect();
        let count = categories.len();

        let mut y_axis = div()
            .w(px(46.))
            .h(px(plot_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .font_family(crate::code_font::family())
            .text_size(px(10.))
            .text_color(rgb(t.text_muted));
        for step in [1.0, 0.5, 0.0] {
            y_axis = y_axis.child(format_value(min_val + span * step));
        }

        let plot = div().flex_1().h(px(plot_height)).min_w_0().relative().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 4. || h <= 4. || count == 0 {
                        return;
                    }
                    let pad_x = 12.0_f32;
                    let pad_y = 10.0_f32;
                    let usable_w = (w - pad_x * 2.).max(1.);
                    let usable_h = (h - pad_y * 2.).max(1.);

                    // Horizontal grid lines
                    for step in [0.0_f32, 0.5, 1.0] {
                        let y = bounds.origin.y + px(pad_y + step * usable_h);
                        let mut grid = PathBuilder::stroke(px(1.));
                        grid.move_to(point(bounds.origin.x, y));
                        grid.line_to(point(bounds.origin.x + px(w), y));
                        if let Ok(path) = grid.build() {
                            window.paint_path(path, rgb(grid_color));
                        }
                    }

                    let base_y = bounds.origin.y + px(pad_y + usable_h);
                    for (color, vals) in &series_data {
                        let coords: Vec<_> = vals
                            .iter()
                            .enumerate()
                            .filter_map(|(i, v)| {
                                let v = (*v)?;
                                let x_ratio = if count <= 1 {
                                    0.5
                                } else {
                                    i as f32 / (count - 1) as f32
                                };
                                let y_ratio = ((v - min_val) / span).clamp(0., 1.) as f32;
                                Some(point(
                                    bounds.origin.x + px(pad_x + x_ratio * usable_w),
                                    bounds.origin.y + px(pad_y + (1. - y_ratio) * usable_h),
                                ))
                            })
                            .collect();
                        if coords.is_empty() {
                            continue;
                        }
                        if area && coords.len() >= 2 {
                            let mut fill = PathBuilder::fill();
                            fill.move_to(point(coords[0].x, base_y));
                            for &pt in &coords {
                                fill.line_to(pt);
                            }
                            if let Some(last) = coords.last() {
                                fill.line_to(point(last.x, base_y));
                            }
                            fill.close();
                            if let Ok(path) = fill.build() {
                                window.paint_path(path, rgba(rgb_with_alpha(*color, 0x28)));
                            }
                        }
                        if coords.len() >= 2 {
                            let mut stroke = PathBuilder::stroke(px(2.));
                            stroke.move_to(coords[0]);
                            for &pt in &coords[1..] {
                                stroke.line_to(pt);
                            }
                            if let Ok(path) = stroke.build() {
                                window.paint_path(path, rgb(*color));
                            }
                        }
                        for &pt in &coords {
                            let r = 3.2_f32;
                            let mut dot = PathBuilder::fill();
                            for seg in 0..=12 {
                                let angle = std::f32::consts::TAU * seg as f32 / 12.;
                                let p = point(
                                    pt.x + px(r * angle.cos()),
                                    pt.y + px(r * angle.sin()),
                                );
                                if seg == 0 {
                                    dot.move_to(p);
                                } else {
                                    dot.line_to(p);
                                }
                            }
                            dot.close();
                            if let Ok(path) = dot.build() {
                                window.paint_path(path, rgb(*color));
                            }
                        }
                    }
                },
            )
            .size_full(),
        );

        let mut x_labels = div().flex().items_center().pl(px(54.));
        for (c_idx, cat) in categories.iter().enumerate() {
            let is_hovered = self.hovered_index == Some(c_idx);
            x_labels = x_labels.child(
                div()
                    .id(("chart-x-label", c_idx))
                    .flex_1()
                    .min_w(px(24.))
                    .truncate()
                    .text_center()
                    .text_size(px(11.))
                    .text_color(rgb(if is_hovered { t.text } else { t.text_muted }))
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        if *hovered {
                            if this.hovered_index != Some(c_idx) {
                                this.hovered_index = Some(c_idx);
                                cx.notify();
                            }
                        } else if this.hovered_index == Some(c_idx) {
                            this.hovered_index = None;
                            cx.notify();
                        }
                    }))
                    .child(cat.clone()),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_2().child(y_axis).child(plot))
            .child(x_labels)
    }

    fn render_donut(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let palette = series_palette(theme);
        let Some(series) = self.spec.series.first() else {
            return div();
        };

        let slices: Vec<(usize, String, f64, u32)> = series
            .data
            .iter()
            .enumerate()
            .filter(|(idx, p)| !self.hidden_series.contains(idx) && p.value > 0.)
            .map(|(idx, p)| (idx, p.label.clone(), p.value, palette[idx % palette.len()]))
            .collect();
        let total: f64 = slices.iter().map(|(_, _, v, _)| *v).sum();

        let center_label = if let Some(idx) = self.hovered_index
            && let Some(pt) = series.data.get(idx)
        {
            (pt.label.clone(), format_value(pt.value))
        } else {
            ("总计".to_owned(), format_value(total))
        };

        let arc_data: Vec<(f32, f32, u32)> = if total > 0. {
            let mut cursor = -std::f32::consts::FRAC_PI_2;
            let gap = if slices.len() > 1 { 0.035_f32 } else { 0.0 };
            slices
                .iter()
                .map(|(_, _, v, color)| {
                    let sweep = (*v / total) as f32 * std::f32::consts::TAU;
                    let a0 = cursor + gap * 0.5;
                    let a1 = cursor + (sweep - gap * 0.5).max(0.02);
                    cursor += sweep;
                    (a0, a1, *color)
                })
                .collect()
        } else {
            Vec::new()
        };
        let empty_ring = t.border_subtle;

        let ring = div()
            .size(px(156.))
            .flex_shrink_0()
            .relative()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let center = bounds.center();
                        let radius = f32::from(bounds.size.width.min(bounds.size.height)) / 2. - 14.;
                        if arc_data.is_empty() {
                            let mut ring = PathBuilder::stroke(px(18.));
                            for seg in 0..=48 {
                                let angle = std::f32::consts::TAU * seg as f32 / 48.;
                                let p = point(
                                    center.x + px(radius * angle.cos()),
                                    center.y + px(radius * angle.sin()),
                                );
                                if seg == 0 {
                                    ring.move_to(p);
                                } else {
                                    ring.line_to(p);
                                }
                            }
                            if let Ok(path) = ring.build() {
                                window.paint_path(path, rgb(empty_ring));
                            }
                            return;
                        }
                        for &(a0, a1, color) in &arc_data {
                            let steps = (((a1 - a0) * 18.).ceil() as usize).max(6);
                            let mut arc = PathBuilder::stroke(px(18.));
                            for seg in 0..=steps {
                                let angle = a0 + (a1 - a0) * seg as f32 / steps as f32;
                                let p = point(
                                    center.x + px(radius * angle.cos()),
                                    center.y + px(radius * angle.sin()),
                                );
                                if seg == 0 {
                                    arc.move_to(p);
                                } else {
                                    arc.line_to(p);
                                }
                            }
                            if let Ok(path) = arc.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .max_w(px(88.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(center_label.0),
                    )
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(t.text))
                            .child(center_label.1),
                    ),
            );

        let mut legend = div().flex_1().min_w(px(140.)).flex().flex_col().gap_1p5();
        for (idx, pt) in series.data.iter().enumerate() {
            let color = palette[idx % palette.len()];
            let hidden = self.hidden_series.contains(&idx);
            let pct = if total > 0. && !hidden {
                pt.value.max(0.) / total * 100.
            } else {
                0.
            };
            legend = legend.child(
                div()
                    .id(("chart-donut-legend", idx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .opacity(if hidden { 0.4 } else { 1. })
                    .when(self.hovered_index == Some(idx), |el| {
                        el.bg(rgb(t.surface_subtle))
                    })
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        if *hovered {
                            if this.hovered_index != Some(idx) {
                                this.hovered_index = Some(idx);
                                cx.notify();
                            }
                        } else if this.hovered_index == Some(idx) {
                            this.hovered_index = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.hidden_series.remove(&idx) {
                            this.hidden_series.insert(idx);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(div().size(px(8.)).rounded_full().flex_shrink_0().bg(rgb(color)))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(t.text))
                                    .child(pt.label.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(format!("{} · {pct:.1}%", format_value(pt.value))),
                    ),
            );
        }

        div().flex().flex_wrap().flex_shrink_0().items_center().gap_6().child(ring).child(legend)
    }
}

impl Render for ChartCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();

        let mut options = vec![SegmentOption::new("图表"), SegmentOption::new("数据")];
        if has_editor {
            options.push(SegmentOption::new("源码"));
        }
        let selected = match self.tab {
            ChartTab::Chart => 0,
            ChartTab::Data => 1,
            ChartTab::Source if has_editor => 2,
            ChartTab::Source => 0,
        };

        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.tab != ChartTab::Chart;
        let title = self
            .spec
            .title
            .clone()
            .unwrap_or_else(|| "数据图表".to_owned());

        let entity = cx.entity();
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
                            .child(title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(!show_chrome, |el| el.opacity(0.))
                    .child(
                        SegmentedControl::new(options)
                            .id("chart-mode-switch")
                            .theme(theme)
                            .selected(selected)
                            .on_change(move |idx, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.tab = match idx {
                                        1 => ChartTab::Data,
                                        2 if this.source_editor.is_some() => ChartTab::Source,
                                        _ => ChartTab::Chart,
                                    };
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                    .child(
                        div()
                            .id("chart-insert-doc")
                            .h(px(22.))
                            .px_2()
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(t.accent))
                            .bg(rgb(t.accent_tint))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                let md = format!("```chart\n{}\n```", this.source.trim());
                                cx.emit(ChartEvent::InsertMarkdown(md.into()));
                            }))
                            .child("插入文档"),
                    )
                    .child(
                        IconButton::new(
                            if self.copied { Icon::Check } else { Icon::Copy },
                            "复制图表源码",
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
                    ),
            );

        let frame = div()
            .id("glass-chart-card")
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

        if self.tab == ChartTab::Source
            && let Some(editor) = &self.source_editor
        {
            return frame.child(editor.clone());
        }

        if self.spec.series.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无图表数据".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        if self.tab == ChartTab::Data {
            let table = self.ensure_data_table(cx);
            return frame.child(div().p_2().child(table));
        }

        let categories = self.categories.clone();
        let mut body = div().w_full().flex().flex_col().gap_3().p_4();
        if self.spec.kind != ChartKind::Donut {
            let left = if self.spec.series.len() > 1 {
                self.render_legend(cx)
            } else {
                div()
            };
            let right = self
                .render_hover_readout(&categories, theme)
                .unwrap_or_else(div);
            body = body.child(
                div()
                    .h(px(24.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(left)
                    .child(right),
            );
        }
        body = match self.spec.kind {
            ChartKind::Bar => body.child(self.render_bar(&categories, cx)),
            ChartKind::HorizontalBar => body.child(self.render_hbar(&categories, cx)),
            ChartKind::Line => body.child(self.render_line_or_area(&categories, false, cx)),
            ChartKind::Area => body.child(self.render_line_or_area(&categories, true, cx)),
            ChartKind::Donut => body.child(self.render_donut(cx)),
        };

        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_series_bar_chart() {
        let source = r#"
type: bar
title: 各阶段耗时对比
x: 阶段
y: 耗时 (ms)
series:
  - name: 优化前
    data: [Parse: 120, Layout: 340, Paint: 95]
  - name: 优化后
    data: [Parse: 85, Layout: 110, Paint: 62]
"#;
        let spec = parse_chart(source);
        assert_eq!(spec.kind, ChartKind::Bar);
        assert_eq!(spec.title.as_deref(), Some("各阶段耗时对比"));
        assert_eq!(spec.series.len(), 2);
        assert_eq!(spec.series[0].name, "优化前");
        assert_eq!(spec.series[0].data.len(), 3);
        assert_eq!(spec.series[1].data[1].value, 110.);
    }

    #[test]
    fn parses_single_series_shorthand_and_aliases() {
        for (kind_str, expected) in [
            ("hbar", ChartKind::HorizontalBar),
            ("horizontal_bar", ChartKind::HorizontalBar),
            ("line", ChartKind::Line),
            ("area", ChartKind::Area),
            ("donut", ChartKind::Donut),
            ("pie", ChartKind::Donut),
        ] {
            let source = format!("type: {kind_str}\ndata: [A: 10, B: 20, C: 30]\n");
            let spec = parse_chart(&source);
            assert_eq!(spec.kind, expected);
            assert_eq!(spec.series.len(), 1);
            assert_eq!(spec.series[0].data.len(), 3);
        }
    }

    #[test]
    fn parses_json_and_streaming_partial_chart() {
        let json = r#"{"type":"donut","title":"占比","data":[{"label":"Rust","value":70},{"label":"Other","value":30}]}"#;
        let spec = parse_chart(json);
        assert_eq!(spec.kind, ChartKind::Donut);
        assert_eq!(spec.series[0].data[0].label, "Rust");

        let partial = "type: line\nseries:\n  - name: QPS\n    data: [10s: 120, 20s: 180, 30s: ";
        let spec = parse_chart(partial);
        assert_eq!(spec.kind, ChartKind::Line);
        assert_eq!(spec.series[0].data.len(), 2);
    }
}
