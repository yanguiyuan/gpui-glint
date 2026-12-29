//! Inline per-line diagnostic lightbulb markers and expandable inspection
//! popovers for [`DiffCard`], inspired by JetBrains IDE intention bulbs.

use super::{DiffCard, DiffCardEvent, DiffStyle, LINE_HEIGHT, Row};
use crate::components::Icon;
use gpui::prelude::*;
use gpui::{Context, FontWeight, SharedString, TextRun, UnderlineStyle, div, point, px, rgb};

/// Dedicated gutter strip width (between line numbers and code) reserved when
/// line annotations exist, so lightbulb markers never overlap line numbers.
pub(super) const ANNOTATION_GUTTER_WIDTH: f32 = 24.;

/// Apply a colored wavy underline to the non-whitespace code span of a line's
/// `TextRun`s, mirroring JetBrains / VS Code diagnostic squiggles.
pub(super) fn apply_annotation_wavy_underline(
    text: &str,
    runs: Vec<TextRun>,
    color: u32,
) -> Vec<TextRun> {
    let trim_start = text.len().saturating_sub(text.trim_start().len());
    let trim_end = text.trim_end().len();
    if trim_start >= trim_end {
        return runs;
    }
    let style = UnderlineStyle {
        thickness: px(1.5),
        color: Some(gpui::rgb_to_hsla(rgb(color))),
        wavy: true,
    };
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut offset = 0usize;
    for run in runs {
        let start = offset;
        let end = offset + run.len;
        offset = end;
        if end <= trim_start || start >= trim_end {
            out.push(run);
            continue;
        }
        if start < trim_start {
            let mut prefix = run.clone();
            prefix.len = trim_start - start;
            out.push(prefix);
        }
        let mid_start = start.max(trim_start);
        let mid_end = end.min(trim_end);
        if mid_end > mid_start {
            let mut middle = run.clone();
            middle.len = mid_end - mid_start;
            middle.underline = Some(style);
            out.push(middle);
        }
        if end > trim_end {
            let mut suffix = run;
            suffix.len = end - trim_end;
            out.push(suffix);
        }
    }
    out
}

/// Severity of an inline code review annotation attached to a diff line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffAnnotationSeverity {
    Error,
    Warning,
    Info,
}

/// A single diagnostic annotation anchored to a 1-based new-file line number in [`DiffCard`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLineAnnotation {
    pub id: SharedString,
    pub rule_id: SharedString,
    pub title: SharedString,
    pub message: SharedString,
    pub suggestion: Option<SharedString>,
    pub line: usize,
    pub severity: DiffAnnotationSeverity,
}

impl DiffCard {
    /// Attach per-line annotations to this diff card.
    pub fn set_line_annotations(
        &mut self,
        annotations: Vec<DiffLineAnnotation>,
        cx: &mut Context<Self>,
    ) {
        if self.line_annotations == annotations {
            return;
        }
        self.line_annotations = annotations;
        self.shaped_lines.clear();
        self.measured_visual_lines.clear();
        self.bridge = None;
        if let Some(expanded) = self.expanded_annotation_line
            && !self.line_annotations.iter().any(|a| a.line == expanded)
        {
            self.expanded_annotation_line = None;
        }
        cx.notify();
    }

    pub(super) fn annotations_for_line(&self, line: usize) -> Vec<&DiffLineAnnotation> {
        self.line_annotations
            .iter()
            .filter(|a| a.line == line)
            .collect()
    }

    /// Highest-severity theme color for a 1-based new-file line, if annotated.
    pub(super) fn annotation_line_color(&self, line: usize, theme: crate::theme::ThemePreset) -> Option<u32> {
        let items = self.annotations_for_line(line);
        if items.is_empty() {
            return None;
        }
        let t = theme.tokens();
        Some(
            if items
                .iter()
                .any(|a| a.severity == DiffAnnotationSeverity::Error)
            {
                t.danger
            } else if items
                .iter()
                .any(|a| a.severity == DiffAnnotationSeverity::Warning)
            {
                t.warning
            } else {
                t.accent
            },
        )
    }

    /// Fixed-width gutter slot placed between the line number column and code
    /// column so lightbulb markers align cleanly without covering digits or text.
    pub(super) fn render_annotation_gutter_slot(
        &self,
        line: Option<usize>,
        scope: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut slot = div()
            .w(px(ANNOTATION_GUTTER_WIDTH))
            .h(px(LINE_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center();
        if let Some(nl) = line
            && let Some(bulb) = self.render_annotation_lightbulb(nl, scope, cx)
        {
            slot = slot.child(bulb);
        }
        slot
    }

    /// Scroll to a 1-based new-file line number and optionally expand its inline
    /// review lightbulb popover.
    pub fn reveal_new_line(
        &mut self,
        line: usize,
        expand_annotation: bool,
        cx: &mut Context<Self>,
    ) {
        if expand_annotation && self.line_annotations.iter().any(|a| a.line == line) {
            self.expanded_annotation_line = Some(line);
        }
        let vh = if f32::from(self.viewport_height) > 0. {
            f32::from(self.viewport_height)
        } else {
            f32::from(self.scroll.bounds().size.height).max(240.)
        };

        if self.diff_style == DiffStyle::Bridge {
            // Ensure folded hunks containing this line are expanded if needed.
            if self.has_folded_hunks() {
                let in_visible_row = self.bridge.as_ref().is_some_and(|layout| {
                    layout.right_rows.iter().any(|r| match *r {
                        super::bridge::BridgeRow::Line { index, .. }
                        | super::bridge::BridgeRow::Whitespace { new: index, .. } => {
                            self.lines.get(index).and_then(|l| l.new_number) == Some(line)
                        }
                        super::bridge::BridgeRow::Fold { .. } => false,
                    })
                });
                if !in_visible_row {
                    self.expand_all(cx);
                }
            }
            if let Some(layout) = self.bridge.clone()
                && let Some(r_idx) = layout.right_rows.iter().position(|r| match *r {
                    super::bridge::BridgeRow::Line { index, .. }
                    | super::bridge::BridgeRow::Whitespace { new: index, .. } => {
                        self.lines.get(index).and_then(|l| l.new_number) == Some(line)
                    }
                    super::bridge::BridgeRow::Fold { .. } => false,
                })
            {
                let row_y = layout
                    .right_offsets
                    .get(r_idx)
                    .copied()
                    .unwrap_or(r_idx as f32 * LINE_HEIGHT);
                let target_y = (row_y - vh * 0.30).max(0.);
                self.scroll.set_offset(point(px(0.), px(-target_y)));
                cx.notify();
                return;
            }
        }

        let rows = self.ensure_rows();
        let find_row = |rows: &[Row], lines: &[super::DiffLine]| {
            rows.iter().position(|row| match *row {
                Row::Line(idx) | Row::Whitespace(_, idx) => {
                    lines.get(idx).and_then(|l| l.new_number) == Some(line)
                }
                Row::Pair(_, right) => {
                    right.and_then(|idx| lines.get(idx).and_then(|l| l.new_number)) == Some(line)
                }
                Row::Hunk { .. } => false,
            })
        };
        let row_idx = match find_row(&rows, &self.lines) {
            Some(idx) => Some(idx),
            None if self.has_folded_hunks() => {
                self.expand_all(cx);
                let rows = self.ensure_rows();
                find_row(&rows, &self.lines)
            }
            None => None,
        };
        if let Some(idx) = row_idx {
            let row_y = self
                .row_offsets
                .get(idx)
                .copied()
                .unwrap_or_else(|| idx as f32 * LINE_HEIGHT);
            let target_y = (row_y - vh * 0.30).max(0.);
            self.scroll.set_offset(point(px(0.), px(-target_y)));
        }
        cx.notify();
    }

    pub(super) fn render_annotation_lightbulb(
        &self,
        line: usize,
        scope: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let items = self.annotations_for_line(line);
        if items.is_empty() {
            return None;
        }
        let t = crate::theme::resolve_theme(self.theme, cx).tokens();
        let is_expanded = self.expanded_annotation_line == Some(line);
        let bulb_color = if items
            .iter()
            .any(|a| a.severity == DiffAnnotationSeverity::Error)
        {
            t.danger
        } else if items
            .iter()
            .any(|a| a.severity == DiffAnnotationSeverity::Warning)
        {
            t.warning
        } else {
            t.accent
        };
        let count = items.len();
        let mut bulb_bg = gpui::rgb_to_hsla(rgb(bulb_color));
        bulb_bg.alpha = if is_expanded { 0.22 } else { 0.12 };
        let mut hover_bg = gpui::rgb_to_hsla(rgb(bulb_color));
        hover_bg.alpha = 0.26;
        Some(
            div()
                .id(SharedString::from(format!("diff-review-bulb-{scope}-{line}")))
                .h(px(17.))
                .px(px(if count > 1 { 3. } else { 2.5 }))
                .rounded(px(4.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(1.5))
                .bg(bulb_bg)
                .when(is_expanded, |el| el.border_1().border_color(rgb(bulb_color)))
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.expanded_annotation_line == Some(line) {
                        this.expanded_annotation_line = None;
                    } else {
                        this.expanded_annotation_line = Some(line);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(Icon::Lightbulb.render(12.).text_color(rgb(bulb_color)))
                .when(count > 1, |el| {
                    el.child(
                        div()
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(bulb_color))
                            .child(count.to_string()),
                    )
                }),
        )
    }

    pub(super) fn render_annotation_popover(
        &self,
        line: usize,
        scope: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let items: Vec<DiffLineAnnotation> = self
            .annotations_for_line(line)
            .into_iter()
            .cloned()
            .collect();
        if items.is_empty() {
            return None;
        }
        let t = crate::theme::resolve_theme(self.theme, cx).tokens();
        let accent_color = if items
            .iter()
            .any(|a| a.severity == DiffAnnotationSeverity::Error)
        {
            t.danger
        } else if items
            .iter()
            .any(|a| a.severity == DiffAnnotationSeverity::Warning)
        {
            t.warning
        } else {
            t.accent
        };

        Some(
            div()
                .id(SharedString::from(format!(
                    "diff-review-popover-{scope}-{line}"
                )))
                .rounded(px(8.))
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.border))
                .border_l_2()
                .shadow_md()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .font_family(".SystemUIFont")
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::Lightbulb.render(13.).text_color(rgb(accent_color)))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child(format!("第 {line} 行 · {} 处审查建议", items.len())),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "diff-review-open-src-{scope}-{line}"
                                )))
                                .px_1p5()
                                .py(px(1.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(t.accent))
                                .hover(|s| s.bg(rgb(t.surface_subtle)))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(DiffCardEvent::OpenAnnotatedLine { line });
                                    cx.stop_propagation();
                                }))
                                .child("打开源码"),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "diff-review-close-{scope}-{line}"
                                )))
                                .w(px(18.))
                                .h(px(18.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(t.text_muted))
                                .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.expanded_annotation_line = None;
                                    cx.stop_propagation();
                                    cx.notify();
                                }))
                                .child(Icon::Close.render(11.)),
                        ),
                )
                .children(items.into_iter().map(|item| {
                    let sev_color = match item.severity {
                        DiffAnnotationSeverity::Error => t.danger,
                        DiffAnnotationSeverity::Warning => t.warning,
                        DiffAnnotationSeverity::Info => t.accent,
                    };
                    let sev_label = match item.severity {
                        DiffAnnotationSeverity::Error => "Error",
                        DiffAnnotationSeverity::Warning => "Warning",
                        DiffAnnotationSeverity::Info => "Info",
                    };
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(t.border))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .px_1()
                                        .rounded(px(3.))
                                        .bg(rgb(t.surface_subtle))
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(sev_color))
                                        .child(sev_label),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(t.text))
                                        .child(item.title),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(t.text_muted))
                                        .child(item.rule_id),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text_secondary))
                                .child(item.message),
                        )
                        .when_some(item.suggestion, |col, suggestion| {
                            col.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .bg(rgb(t.surface_subtle))
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text))
                                    .child(format!("建议：{suggestion}")),
                            )
                        })
                })),
        )
    }
}
