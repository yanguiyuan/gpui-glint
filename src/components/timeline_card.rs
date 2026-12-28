use std::collections::HashSet;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton, SegmentOption, SegmentedControl};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// Semantic status of a timeline item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelineStatus {
    Success,
    Warning,
    Error,
    #[default]
    Info,
    Pending,
}

impl TimelineStatus {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("success" | "ok" | "done" | "resolved" | "pass" | "passed") => Self::Success,
            Some("warning" | "warn" | "degraded") => Self::Warning,
            Some("error" | "fail" | "failed" | "critical" | "oom") => Self::Error,
            Some("pending" | "todo" | "queued" | "waiting") => Self::Pending,
            _ => Self::Info,
        }
    }

    fn color(self, theme: ThemePreset) -> u32 {
        let t = theme.tokens();
        match self {
            Self::Success => t.success,
            Self::Warning => t.warning,
            Self::Error => t.danger,
            Self::Info => t.accent,
            Self::Pending => t.text_muted,
        }
    }

    fn tint(self, theme: ThemePreset) -> u32 {
        let t = theme.tokens();
        match self {
            Self::Success => t.success_tint,
            Self::Warning => t.warning_tint,
            Self::Error => t.danger_tint,
            Self::Info => t.accent_tint,
            Self::Pending => t.surface_subtle,
        }
    }
}

/// Rendering mode for [`TimelineCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelineViewMode {
    #[default]
    Vertical,
    Waterfall,
}

impl TimelineViewMode {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("waterfall" | "gantt" | "span" | "trace") => Self::Waterfall,
            _ => Self::Vertical,
        }
    }
}

/// A single event or phase in a timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelineItem {
    pub time: String,
    pub title: String,
    pub status: TimelineStatus,
    pub detail: Option<String>,
    pub duration: Option<String>,
    pub start_ms: Option<f64>,
    pub duration_ms: Option<f64>,
}

/// Parsed specification of a `timeline` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelineSpec {
    pub title: Option<String>,
    pub view: TimelineViewMode,
    pub items: Vec<TimelineItem>,
}

#[derive(Deserialize)]
struct JsonTimelineItem {
    #[serde(default)]
    time: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    start: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct JsonTimelineSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    view: Option<String>,
    #[serde(default)]
    items: Vec<JsonTimelineItem>,
}

/// Parse a human-friendly duration string (`ms`, `s`, `m`, `h`, or bare ms) into milliseconds.
pub fn parse_duration_ms(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (num_part, factor) = if crate::ascii::ends_with_ignore_case(s, "ms") {
        (&s[..s.len() - 2], 1.0)
    } else if crate::ascii::ends_with_ignore_case(s, "s") {
        (&s[..s.len() - 1], 1_000.0)
    } else if crate::ascii::ends_with_ignore_case(s, "m") {
        (&s[..s.len() - 1], 60_000.0)
    } else if crate::ascii::ends_with_ignore_case(s, "h") {
        (&s[..s.len() - 1], 3_600_000.0)
    } else {
        (s, 1.0)
    };
    let val = num_part.trim().parse::<f64>().ok()?;
    if val.is_finite() && val >= 0. {
        Some(val * factor)
    } else {
        None
    }
}

fn format_duration_ms(ms: f64) -> String {
    if ms < 1_000. {
        format!("{}ms", ms.round() as u64)
    } else if ms < 60_000. {
        let s = ms / 1_000.;
        if (s - s.round()).abs() < 0.05 {
            format!("{}s", s.round() as u64)
        } else {
            format!("{s:.1}s")
        }
    } else if ms < 3_600_000. {
        let m = ms / 60_000.;
        if (m - m.round()).abs() < 0.05 {
            format!("{}m", m.round() as u64)
        } else {
            format!("{m:.1}m")
        }
    } else {
        let h = ms / 3_600_000.;
        format!("{h:.1}h")
    }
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

/// Streaming-safe parser for `timeline` fenced blocks.
pub fn parse_timeline(source: &str) -> TimelineSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return TimelineSpec::default();
    }

    let mut spec = if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonTimelineSpec>(trimmed)
    {
        TimelineSpec {
            title: raw.title,
            view: raw
                .view
                .as_deref()
                .map(TimelineViewMode::from_str)
                .unwrap_or_default(),
            items: raw
                .items
                .into_iter()
                .map(|item| {
                    let duration_ms = item.duration.as_deref().and_then(parse_duration_ms);
                    let start_ms = item.start.and_then(|v| match v {
                        serde_json::Value::Number(n) => n.as_f64(),
                        serde_json::Value::String(s) => parse_duration_ms(&s),
                        _ => None,
                    });
                    TimelineItem {
                        time: item.time,
                        title: item.title,
                        status: item
                            .status
                            .as_deref()
                            .map(TimelineStatus::from_str)
                            .unwrap_or_default(),
                        detail: item.detail,
                        duration: item.duration,
                        start_ms,
                        duration_ms,
                    }
                })
                .filter(|item| !item.title.is_empty() || !item.time.is_empty())
                .collect(),
        }
    } else {
        parse_yaml_timeline(source)
    };

    // Assign sequential start offsets for items that specify duration without explicit start.
    let mut cursor = 0.0_f64;
    for item in &mut spec.items {
        if let Some(dur) = item.duration_ms {
            let start = item.start_ms.unwrap_or(cursor);
            item.start_ms = Some(start);
            cursor = cursor.max(start + dur);
        }
    }

    spec
}

fn parse_yaml_timeline(source: &str) -> TimelineSpec {
    let mut spec = TimelineSpec::default();
    let mut current: Option<TimelineItem> = None;
    let mut in_items = false;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("items:") {
            in_items = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_items = true;
            if let Some(item) = current.take()
                && (!item.title.is_empty() || !item.time.is_empty())
            {
                spec.items.push(item);
            }
            let mut item = TimelineItem::default();
            apply_timeline_item_kv(&mut item, after_dash);
            current = Some(item);
            continue;
        }
        if in_items
            && let Some(item) = current.as_mut()
        {
            apply_timeline_item_kv(item, line);
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            let val = unquote(value);
            match crate::ascii::lower_stack(key.trim(), &mut key_buf) {
                Some("title") => {
                    if !val.is_empty() {
                        spec.title = Some(val);
                    }
                }
                Some("view" | "mode") => spec.view = TimelineViewMode::from_str(&val),
                _ => {}
            }
        }
    }

    if let Some(item) = current
        && (!item.title.is_empty() || !item.time.is_empty())
    {
        spec.items.push(item);
    }

    spec
}

fn apply_timeline_item_kv(item: &mut TimelineItem, line: &str) {
    let Some((key, value)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(value);
    match crate::ascii::lower_stack(key.trim(), &mut key_buf) {
        Some("time" | "at" | "timestamp") => item.time = val,
        Some("title" | "label" | "event" | "name") => item.title = val,
        Some("status" | "state" | "tone") => item.status = TimelineStatus::from_str(&val),
        Some("detail" | "desc" | "description" | "note") => {
            if !val.is_empty() {
                item.detail = Some(val);
            }
        }
        Some("duration" | "cost" | "elapsed") => {
            if !val.is_empty() {
                item.duration_ms = parse_duration_ms(&val);
                item.duration = Some(val);
            }
        }
        Some("start" | "offset") => {
            item.start_ms = parse_duration_ms(&val);
        }
        _ => {}
    }
}

/// Native GPUI timeline component with vertical narrative and horizontal waterfall views.
pub struct TimelineCard {
    source: String,
    spec: TimelineSpec,
    view_mode: TimelineViewMode,
    show_source: bool,
    collapsed_details: HashSet<usize>,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    copied: bool,
    hovered: bool,
}

impl TimelineCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_timeline(&source);
        let view_mode = spec.view;
        Self {
            source,
            spec,
            view_mode,
            show_source: false,
            collapsed_details: HashSet::new(),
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
            let old_default = self.spec.view;
            self.source = source.to_owned();
            self.spec = parse_timeline(&self.source);
            if self.spec.view != old_default {
                self.view_mode = self.spec.view;
            }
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

    pub fn spec(&self) -> &TimelineSpec {
        &self.spec
    }

    fn has_waterfall_data(&self) -> bool {
        self.spec
            .items
            .iter()
            .any(|item| item.duration_ms.is_some_and(|d| d > 0.))
    }

    fn render_vertical(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let count = self.spec.items.len();
        let mut container = div().w_full().flex().flex_col().p_4();

        for (idx, item) in self.spec.items.iter().enumerate() {
            let is_last = idx + 1 == count;
            let dot_color = item.status.color(theme);
            let badge_bg = item.status.tint(theme);
            let has_detail = item.detail.as_ref().is_some_and(|d| !d.is_empty());
            let detail_collapsed = self.collapsed_details.contains(&idx);

            let mut body = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .pb(if is_last { px(0.) } else { px(16.) });

            let mut title_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(t.text))
                        .child(if item.title.is_empty() {
                            "事件".to_owned()
                        } else {
                            item.title.clone()
                        }),
                )
                .when_some(item.duration.as_ref(), |el, dur| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(999.))
                            .bg(rgb(badge_bg))
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .text_color(rgb(dot_color))
                            .child(dur.clone()),
                    )
                });

            if has_detail {
                title_row = title_row.cursor_pointer();
            }

            let title_el = div()
                .id(("timeline-item-header", idx))
                .child(title_row)
                .when(has_detail, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed_details.remove(&idx) {
                            this.collapsed_details.insert(idx);
                        }
                        cx.notify();
                    }))
                });

            body = body.child(title_el);

            if !detail_collapsed
                && let Some(detail) = item.detail.as_ref()
            {
                body = body.child(
                    div()
                        .mt_1()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(rgb(t.text_secondary))
                        .child(detail.clone()),
                );
            }

            container = container.child(
                div()
                    .w_full()
                    .flex()
                    .items_stretch()
                    .gap_3()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_shrink_0()
                            .pt(px(1.))
                            .line_height(px(18.))
                            .text_right()
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(item.time.clone()),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .mt(px(4.5))
                                    .size(px(9.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(dot_color)),
                            )
                            .when(!is_last, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .w(px(1.5))
                                        .mt(px(3.))
                                        .bg(rgb(t.border_subtle)),
                                )
                            }),
                    )
                    .child(body),
            );
        }

        container
    }

    fn render_waterfall(&self, theme: ThemePreset) -> gpui::Div {
        let t = theme.tokens();
        let mut min_start = f64::INFINITY;
        let mut max_end = 0.0_f64;

        for item in &self.spec.items {
            if let Some(dur) = item.duration_ms {
                let start = item.start_ms.unwrap_or(0.);
                min_start = min_start.min(start);
                max_end = max_end.max(start + dur);
            }
        }
        if !min_start.is_finite() {
            min_start = 0.;
        }
        let span = (max_end - min_start).max(1.);

        let mut container = div().w_full().flex().flex_col().gap_2().p_4();

        // Scale header
        container = container.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .pb_1()
                .border_b_1()
                .border_color(rgb(t.border_subtle))
                .child(
                    div()
                        .w(px(160.))
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child("阶段"),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_between()
                        .font_family(crate::code_font::family())
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(format_duration_ms(min_start))
                        .child(format_duration_ms(min_start + span * 0.5))
                        .child(format_duration_ms(max_end)),
                )
                .child(div().w(px(58.)).flex_shrink_0()),
        );

        for (idx, item) in self.spec.items.iter().enumerate() {
            let dot_color = item.status.color(theme);
            let start = item.start_ms.unwrap_or(min_start);
            let dur = item.duration_ms.unwrap_or(0.);
            let left_pct = ((start - min_start) / span).clamp(0., 1.) as f32;
            let width_pct = (dur / span).clamp(0.02, (1. - left_pct).max(0.02) as f64) as f32;
            let dur_label = item
                .duration
                .clone()
                .unwrap_or_else(|| if dur > 0. { format_duration_ms(dur) } else { "—".into() });

            container = container.child(
                div()
                    .id(("timeline-waterfall-row", idx))
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(28.))
                    .child(
                        div()
                            .w(px(160.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(rgb(dot_color)))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(t.text))
                                    .child(item.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(14.))
                            .relative()
                            .rounded(px(4.))
                            .bg(rgb(t.surface_subtle))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .bottom(px(2.))
                                    .left(gpui::relative(left_pct))
                                    .w(gpui::relative(width_pct))
                                    .rounded(px(3.))
                                    .bg(rgb(dot_color)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(dur_label),
                    ),
            );
        }

        container
    }
}

impl Render for TimelineCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_waterfall = self.has_waterfall_data();
        let has_editor = self.source_editor.is_some();

        let mut options = vec![SegmentOption::new("时间轴")];
        let waterfall_idx = has_waterfall.then(|| {
            options.push(SegmentOption::new("瀑布图"));
            options.len() - 1
        });
        let source_idx = has_editor.then(|| {
            options.push(SegmentOption::new("源码"));
            options.len() - 1
        });

        let selected = if self.show_source
            && let Some(idx) = source_idx
        {
            idx
        } else if self.view_mode == TimelineViewMode::Waterfall
            && let Some(idx) = waterfall_idx
        {
            idx
        } else {
            0
        };

        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;
        let title = self
            .spec
            .title
            .clone()
            .unwrap_or_else(|| "时间轴".to_owned());

        let entity = cx.entity();
        let mut header = div()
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
                    .child(Icon::Clock.render(14.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child(title),
                    ),
            );

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if options.len() > 1 {
            controls = controls.child(
                SegmentedControl::new(options)
                    .id("timeline-mode-switch")
                    .theme(theme)
                    .selected(selected)
                    .on_change(move |idx, _, cx| {
                        entity.update(cx, |this, cx| {
                            if source_idx == Some(idx) {
                                this.show_source = true;
                            } else if waterfall_idx == Some(idx) {
                                this.show_source = false;
                                this.view_mode = TimelineViewMode::Waterfall;
                            } else {
                                this.show_source = false;
                                this.view_mode = TimelineViewMode::Vertical;
                            }
                            cx.notify();
                        });
                    })
                    .render(),
            );
        }

        controls = controls.child(
            IconButton::new(
                if self.copied { Icon::Check } else { Icon::Copy },
                "复制时间轴源码",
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
        header = header.child(controls);

        let mut frame = div()
            .id("glass-timeline-card")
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

        if self.spec.items.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无时间轴事件".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        if self.view_mode == TimelineViewMode::Waterfall && has_waterfall {
            frame = frame.child(self.render_waterfall(theme));
        } else {
            frame = frame.child(self.render_vertical(cx));
        }

        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations_accurately() {
        assert_eq!(parse_duration_ms("120ms"), Some(120.));
        assert_eq!(parse_duration_ms("1.5s"), Some(1500.));
        assert_eq!(parse_duration_ms("23m"), Some(1_380_000.));
        assert_eq!(parse_duration_ms("2h"), Some(7_200_000.));
        assert_eq!(parse_duration_ms("45"), Some(45.));
        assert_eq!(parse_duration_ms("bad"), None);
    }

    #[test]
    fn parses_yaml_timeline_and_computes_sequential_starts() {
        let source = r#"
title: 内存泄漏排查
view: waterfall
items:
  - time: "14:02"
    status: error
    title: RSS 飙升至 4.2GB
    duration: 5m
    detail: 触发 OOM 告警
  - time: "14:07"
    status: warning
    title: 采样 Heap Profile
    duration: 10m
  - time: "14:17"
    status: success
    title: 热修复上线
    duration: 3m
"#;
        let spec = parse_timeline(source);
        assert_eq!(spec.title.as_deref(), Some("内存泄漏排查"));
        assert_eq!(spec.view, TimelineViewMode::Waterfall);
        assert_eq!(spec.items.len(), 3);
        assert_eq!(spec.items[0].status, TimelineStatus::Error);
        assert_eq!(spec.items[0].start_ms, Some(0.));
        assert_eq!(spec.items[1].start_ms, Some(300_000.));
        assert_eq!(spec.items[2].start_ms, Some(900_000.));
        assert_eq!(spec.items[2].status, TimelineStatus::Success);
    }

    #[test]
    fn parses_streaming_partial_and_json_timeline() {
        let partial = "title: 排障\nitems:\n  - time: 10:00\n    title: 发现告警\n  - time: 10:01\n";
        let spec = parse_timeline(partial);
        assert_eq!(spec.items.len(), 2);

        let json = r#"{"title":"Build","items":[{"time":"00:00","title":"Compile","duration":"12s","status":"ok"}]}"#;
        let spec = parse_timeline(json);
        assert_eq!(spec.title.as_deref(), Some("Build"));
        assert_eq!(spec.items[0].duration_ms, Some(12_000.));
        assert_eq!(spec.items[0].status, TimelineStatus::Success);
    }
}
