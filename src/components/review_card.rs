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

/// Severity level for a review item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSeverity {
    P0,
    P1,
    P2,
    #[default]
    Info,
}

impl ReviewSeverity {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("p0" | "critical" | "blocker" | "high") => Self::P0,
            Some("p1" | "warning" | "warn" | "medium") => Self::P1,
            Some("p2" | "low" | "minor") => Self::P2,
            _ => Self::Info,
        }
    }

    fn badge(self, theme: ThemePreset) -> (&'static str, u32, u32) {
        let t = theme.tokens();
        match self {
            Self::P0 => ("P0", t.danger, t.danger_tint),
            Self::P1 => ("P1", t.warning, t.warning_tint),
            Self::P2 => ("P2", t.accent, t.accent_tint),
            Self::Info => ("INFO", t.text_muted, t.surface_subtle),
        }
    }
}

/// Interactive review decision for an item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewDecision {
    #[default]
    Pending,
    Approved,
    Rejected,
}

impl ReviewDecision {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("approved" | "approve" | "ok" | "pass" | "accept" | "done") => Self::Approved,
            Some("rejected" | "reject" | "block" | "fail") => Self::Rejected,
            _ => Self::Pending,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Approved => "通过",
            Self::Rejected => "驳回",
            Self::Pending => "待定",
        }
    }
}

/// A single item in a [`ReviewCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewItem {
    pub severity: ReviewSeverity,
    pub title: String,
    pub file: Option<String>,
    pub detail: Option<String>,
    pub decision: ReviewDecision,
}

/// Parsed specification of a `review` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSpec {
    pub title: Option<String>,
    pub items: Vec<ReviewItem>,
}

/// Events emitted by [`ReviewCard`].
#[derive(Clone, Debug)]
pub enum ReviewEvent {
    OpenPath(SharedString),
    Submit(SharedString),
}

#[derive(Deserialize)]
struct JsonReviewItem {
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    decision: Option<String>,
}

#[derive(Deserialize)]
struct JsonReviewSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    items: Vec<JsonReviewItem>,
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

/// Streaming-safe parser for `review` fenced blocks.
pub fn parse_review(source: &str) -> ReviewSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return ReviewSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonReviewSpec>(trimmed)
    {
        return ReviewSpec {
            title: raw.title,
            items: raw
                .items
                .into_iter()
                .map(|i| ReviewItem {
                    severity: i
                        .severity
                        .as_deref()
                        .map(ReviewSeverity::from_str)
                        .unwrap_or_default(),
                    title: i.title,
                    file: i.file.filter(|f| !f.trim().is_empty()),
                    detail: i.detail.filter(|d| !d.trim().is_empty()),
                    decision: i
                        .decision
                        .as_deref()
                        .map(ReviewDecision::from_str)
                        .unwrap_or_default(),
                })
                .filter(|i| !i.title.is_empty())
                .collect(),
        };
    }

    let mut spec = ReviewSpec::default();
    let mut current: Option<ReviewItem> = None;
    let mut in_items = false;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("items:") || line.eq_ignore_ascii_case("checks:") {
            in_items = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_items = true;
            flush_review(&mut spec, &mut current);
            let mut item = ReviewItem::default();
            apply_review_kv(&mut item, after_dash);
            current = Some(item);
            continue;
        }
        if in_items
            && let Some(item) = current.as_mut()
        {
            apply_review_kv(item, line);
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

    flush_review(&mut spec, &mut current);
    spec
}

fn flush_review(spec: &mut ReviewSpec, current: &mut Option<ReviewItem>) {
    if let Some(item) = current.take()
        && !item.title.is_empty()
    {
        spec.items.push(item);
    }
}

fn apply_review_kv(item: &mut ReviewItem, line: &str) {
    let Some((k, v)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("severity" | "level" | "priority") => item.severity = ReviewSeverity::from_str(&val),
        Some("title" | "name" | "summary") => item.title = val,
        Some("file" | "path" | "location") => {
            if !val.is_empty() {
                item.file = Some(val);
            }
        }
        Some("detail" | "desc" | "note") => {
            if !val.is_empty() {
                item.detail = Some(val);
            }
        }
        Some("decision" | "status") => item.decision = ReviewDecision::from_str(&val),
        _ => {}
    }
}

/// Interactive review checklist card with severity badges, file links, and copyable summary.
pub struct ReviewCard {
    source: String,
    spec: ReviewSpec,
    decisions: Vec<ReviewDecision>,
    show_source: bool,
    copied_summary: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<ReviewEvent> for ReviewCard {}

impl ReviewCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_review(&source);
        let decisions = spec.items.iter().map(|i| i.decision).collect();
        Self {
            source,
            spec,
            decisions,
            show_source: false,
            copied_summary: false,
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
            self.spec = parse_review(&self.source);
            self.decisions.resize(self.spec.items.len(), ReviewDecision::Pending);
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

    pub fn spec(&self) -> &ReviewSpec {
        &self.spec
    }

    fn summary_markdown(&self) -> String {
        let title = self
            .spec
            .title
            .clone()
            .unwrap_or_else(|| "评审结论".to_owned());
        let mut lines = vec![format!("### {title}")];
        for (idx, item) in self.spec.items.iter().enumerate() {
            let decision = self
                .decisions
                .get(idx)
                .copied()
                .unwrap_or(item.decision);
            let file_suffix = item
                .file
                .as_ref()
                .map(|f| format!(" (`{f}`)"))
                .unwrap_or_default();
            lines.push(format!(
                "- [{}] {}{}",
                decision.label(),
                item.title,
                file_suffix
            ));
        }
        lines.join("\n")
    }
}

impl Render for ReviewCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let mut approved = 0usize;
        let mut rejected = 0usize;
        let mut pending = 0usize;
        for (idx, item) in self.spec.items.iter().enumerate() {
            match self.decisions.get(idx).copied().unwrap_or(item.decision) {
                ReviewDecision::Approved => approved += 1,
                ReviewDecision::Rejected => rejected += 1,
                ReviewDecision::Pending => pending += 1,
            }
        }

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if !self.spec.items.is_empty() {
            controls = controls.child(
                div()
                    .id("review-copy-summary")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .bg(rgb(t.accent_tint))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(this.summary_markdown()));
                        this.copied_summary = true;
                        cx.notify();
                        cx.spawn(async move |view, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1200))
                                .await;
                            let _ = view.update(cx, |this, cx| {
                                this.copied_summary = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    }))
                    .child(if self.copied_summary {
                        "已复制"
                    } else {
                        "复制结论"
                    }),
            )
            .child(
                div()
                    .id("review-submit-agent")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(t.text_on_accent))
                    .bg(rgb(t.accent))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        let md = this.summary_markdown();
                        cx.emit(ReviewEvent::Submit(md.into()));
                    }))
                    .child("提交给 Agent"),
            );
        }
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "清单" } else { "源码" };
            controls = controls.child(
                div()
                    .id("review-card-source-toggle")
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
                    .child(Icon::CheckCircle.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "评审清单".to_owned()),
                            ),
                    )
                    .when(!self.spec.items.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .font_family(crate::code_font::family())
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(format!("{approved}通过 · {rejected}驳回 · {pending}待定")),
                        )
                    }),
            )
            .child(controls);

        let frame = div()
            .id("glass-review-card")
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
                        "暂无评审条目".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let mut list = div().w_full().flex().flex_col().gap_2().p_3();
        for (idx, item) in self.spec.items.iter().enumerate() {
            let (sev_label, sev_fg, sev_bg) = item.severity.badge(theme);
            let current_decision = self
                .decisions
                .get(idx)
                .copied()
                .unwrap_or(item.decision);

            let mut pills = div().flex().items_center().gap_1().flex_shrink_0();
            for (decision, fg, bg) in [
                (ReviewDecision::Approved, t.success, t.success_tint),
                (ReviewDecision::Rejected, t.danger, t.danger_tint),
                (ReviewDecision::Pending, t.text_muted, t.surface_subtle),
            ] {
                let active = current_decision == decision;
                pills = pills.child(
                    div()
                        .id(SharedString::from(format!(
                            "review-btn-{idx}-{}",
                            decision.label()
                        )))
                        .h(px(22.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(if active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(rgb(if active { fg } else { t.text_muted }))
                        .bg(if active {
                            rgb(bg)
                        } else {
                            rgba(0x00000000)
                        })
                        .border_1()
                        .border_color(if active {
                            rgb(fg)
                        } else {
                            rgba(0x00000000)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if idx < this.decisions.len() {
                                this.decisions[idx] = decision;
                                cx.notify();
                            }
                        }))
                        .child(decision.label()),
                );
            }

            let file_chip = item.file.clone().map(|file| {
                let target: SharedString = file.clone().into();
                div()
                    .id(SharedString::from(format!("review-file-{idx}")))
                    .h(px(20.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(t.surface_subtle))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(t.accent)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(ReviewEvent::OpenPath(target.clone()));
                    }))
                    .child(Icon::Link.render(10.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .max_w(px(220.))
                            .truncate()
                            .font_family(crate::code_font::family())
                            .text_size(px(10.))
                            .text_color(rgb(t.text_secondary))
                            .child(file),
                    )
            });

            list = list.child(
                div()
                    .p_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(p.surface))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgb(sev_bg))
                                            .font_family(crate::code_font::family())
                                            .text_size(px(10.))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(sev_fg))
                                            .child(sev_label),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(13.))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(t.text))
                                            .child(item.title.clone()),
                                    )
                                    .when_some(file_chip, |el, chip| el.child(chip)),
                            )
                            .child(pills),
                    )
                    .when_some(item.detail.as_ref(), |el, detail| {
                        el.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(rgb(t.text_secondary))
                                .child(detail.clone()),
                        )
                    }),
            );
        }

        let _ = IconButton::new(Icon::Copy, "");
        frame.child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_review_items_and_decisions() {
        let source = r#"
title: PR #42 审查
items:
  - severity: p0
    title: 缺少边界检查
    file: src/parser.rs#L88
    detail: 空输入会导致 panic
  - severity: p2
    title: 提取重复辅助函数
    decision: approved
"#;
        let spec = parse_review(source);
        assert_eq!(spec.title.as_deref(), Some("PR #42 审查"));
        assert_eq!(spec.items.len(), 2);
        assert_eq!(spec.items[0].severity, ReviewSeverity::P0);
        assert_eq!(spec.items[0].file.as_deref(), Some("src/parser.rs#L88"));
        assert_eq!(spec.items[1].decision, ReviewDecision::Approved);
    }

    #[test]
    fn parses_json_review() {
        let json = r#"{"items":[{"severity":"p1","title":"Check timeout","decision":"rejected"}]}"#;
        let spec = parse_review(json);
        assert_eq!(spec.items[0].severity, ReviewSeverity::P1);
        assert_eq!(spec.items[0].decision, ReviewDecision::Rejected);
    }
}
