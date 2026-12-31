use std::{ops::Range, rc::Rc};

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels,
    SharedString, StatefulInteractiveElement, Styled, TextAlign, Window, div, point, px, rgb,
};

use super::super::super::Icon;
use super::super::super::code_card::CodeColors;
use super::super::{DiffCard, DiffColors, DiffLineElement, DiffTextHits, LINE_HEIGHT};
use super::{
    BRIDGE_BAR_HEIGHT, BRIDGE_GUTTER_WIDTH, BRIDGE_NUMBER_WIDTH, BridgeBlockKind, BridgeColors,
    BridgeLayout, BridgeRow, bridge_block_colors, snap_y,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_center_gutter(
    canvas_layout: Rc<BridgeLayout>,
    canvas_blocks: Range<usize>,
    left_scroll: f32,
    right_scroll: f32,
    viewport_height: f32,
    scale: f32,
    active_change: usize,
    bridge_colors: BridgeColors,
) -> gpui::Div {
    div()
        .w(px(BRIDGE_GUTTER_WIDTH))
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .bg(rgb(bridge_colors.gutter_bg))
        .debug_selector(|| "diff-bridge-canvas".into())
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let x0 = bounds.left();
                    let x1 = bounds.right();
                    let w = f32::from(bounds.size.width);
                    let cx1 = x0 + px(w * 0.45);
                    let cx2 = x0 + px(w * 0.55);

                    for block in &canvas_layout.blocks[canvas_blocks.clone()] {
                        if !matches!(
                            block.kind,
                            BridgeBlockKind::Added
                                | BridgeBlockKind::Deleted
                                | BridgeBlockKind::Modified
                        ) {
                            continue;
                        }
                        let ly0 = snap_y(block.left_y.start - left_scroll, scale);
                        let ly1 = snap_y(block.left_y.end - left_scroll, scale);
                        let ry0 = snap_y(block.right_y.start - right_scroll, scale);
                        let ry1 = snap_y(block.right_y.end - right_scroll, scale);
                        if ly1.max(ry1) < -2. || ly0.min(ry0) > viewport_height + 2. {
                            continue;
                        }
                        let (ly0, ly1) = if ly1 - ly0 < 2. {
                            let mid = (ly0 + ly1) * 0.5;
                            (mid - 1., mid + 1.)
                        } else {
                            (ly0, ly1)
                        };
                        let (ry0, ry1) = if ry1 - ry0 < 2. {
                            let mid = (ry0 + ry1) * 0.5;
                            (mid - 1., mid + 1.)
                        } else {
                            (ry0, ry1)
                        };

                        let y0_left = bounds.top() + px(ly0);
                        let y1_left = bounds.top() + px(ly1);
                        let y0_right = bounds.top() + px(ry0);
                        let y1_right = bounds.top() + px(ry1);

                        let (fill_hex, border_hex, accent_hex) =
                            bridge_block_colors(bridge_colors, block.kind);
                        let stroke_hex = if block.change_id == Some(active_change) {
                            accent_hex
                        } else {
                            border_hex
                        };

                        let mut ribbon = PathBuilder::fill();
                        ribbon.move_to(point(x0, y0_left));
                        ribbon.cubic_bezier_to(
                            point(x1, y0_right),
                            point(cx1, y0_left),
                            point(cx2, y0_right),
                        );
                        ribbon.line_to(point(x1, y1_right));
                        ribbon.cubic_bezier_to(
                            point(x0, y1_left),
                            point(cx2, y1_right),
                            point(cx1, y1_left),
                        );
                        ribbon.close();
                        if let Ok(path) = ribbon.build() {
                            window.paint_path(path, rgb(fill_hex));
                        }

                        let mut top_stroke = PathBuilder::stroke(px(1.));
                        top_stroke.move_to(point(x0, y0_left));
                        top_stroke.cubic_bezier_to(
                            point(x1, y0_right),
                            point(cx1, y0_left),
                            point(cx2, y0_right),
                        );
                        if let Ok(path) = top_stroke.build() {
                            window.paint_path(path, rgb(stroke_hex));
                        }

                        let mut bottom_stroke = PathBuilder::stroke(px(1.));
                        bottom_stroke.move_to(point(x0, y1_left));
                        bottom_stroke.cubic_bezier_to(
                            point(x1, y1_right),
                            point(cx1, y1_left),
                            point(cx2, y1_right),
                        );
                        if let Ok(path) = bottom_stroke.build() {
                            window.paint_path(path, rgb(stroke_hex));
                        }
                    }
                },
            )
            .size_full(),
        )
}

impl DiffCard {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_bridge_topbar(
        &self,
        layout: &Rc<BridgeLayout>,
        active_change: usize,
        total_changes: usize,
        adds: usize,
        dels: usize,
        fallback_height: f32,
        p: crate::theme::ThemePalette,
        diff_colors: DiffColors,
        bridge_colors: BridgeColors,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let nav_prev_layout = layout.clone();
        let nav_next_layout = layout.clone();
        div()
            .id("diff-bridge-topbar")
            .debug_selector(|| "diff-bridge-topbar".into())
            .w_full()
            .h(px(BRIDGE_BAR_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .font_family(".SystemUIFont")
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::GitBranch
                            .render(12.)
                            .flex_shrink_0()
                            .text_color(rgb(p.text_muted)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(self.left_title.clone()),
                    )
                    .when(!self.path.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child(crate::paths::display_path(self.path.as_ref())),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(BRIDGE_GUTTER_WIDTH))
                    .h_full()
                    .flex_shrink_0()
                    .bg(rgb(bridge_colors.gutter_bg))
                    .border_l_1()
                    .border_r_1()
                    .border_color(rgb(p.border)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(self.right_title.clone()),
                    )
                    .when(total_changes > 0, |row| {
                        row.child(
                            div()
                                .debug_selector(|| "diff-bridge-hunk-counter".into())
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .font_family("Menlo")
                                .text_color(rgb(p.text_muted))
                                .child(format!("{}/{}", active_change + 1, total_changes)),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .font_family("Menlo")
                            .child(
                                div()
                                    .text_color(rgb(diff_colors.added_marker))
                                    .child(format!("+{adds}")),
                            )
                            .child(
                                div()
                                    .text_color(rgb(diff_colors.deleted_marker))
                                    .child(format!("-{dels}")),
                            ),
                    )
                    .when(total_changes > 0, |row| {
                        row.child(
                            div()
                                .id("diff-bridge-prev-change")
                                .debug_selector(|| "diff-bridge-prev-change".into())
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .cursor_pointer()
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .child(Icon::ChevronUp.render(12.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let prev = if this.active_change == 0 {
                                        total_changes - 1
                                    } else {
                                        this.active_change - 1
                                    };
                                    this.jump_to_change(&nav_prev_layout, prev, fallback_height);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("diff-bridge-next-change")
                                .debug_selector(|| "diff-bridge-next-change".into())
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .cursor_pointer()
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .child(Icon::ChevronDown.render(12.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let next = (this.active_change + 1) % total_changes;
                                    this.jump_to_change(&nav_next_layout, next, fallback_height);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(self.whitespace_changed_pairs() > 0, |row| {
                        row.child(
                            div()
                                .id("diff-card-whitespace-toggle")
                                .debug_selector(|| "diff-card-whitespace-toggle".into())
                                .h(px(22.))
                                .px(px(8.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .rounded(px(11.))
                                .border_1()
                                .border_color(rgb(if self.hide_whitespace {
                                    p.accent
                                } else {
                                    p.border
                                }))
                                .text_size(px(11.))
                                .text_color(rgb(if self.hide_whitespace {
                                    p.accent
                                } else {
                                    p.text_muted
                                }))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(p.accent)))
                                .child(if self.hide_whitespace {
                                    format!("显示空白 {}", self.whitespace_changed_pairs())
                                } else {
                                    format!("隐藏空白 {}", self.whitespace_changed_pairs())
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_hide_whitespace(!this.hide_whitespace, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .id("diff-card-wrap-toggle")
                            .debug_selector(|| "diff-card-wrap-toggle".into())
                            .h(px(22.))
                            .px(px(8.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .rounded(px(11.))
                            .border_1()
                            .border_color(rgb(if self.soft_wrap {
                                p.accent
                            } else {
                                p.border
                            }))
                            .text_size(px(11.))
                            .text_color(rgb(if self.soft_wrap {
                                p.accent
                            } else {
                                p.text_muted
                            }))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(p.accent)))
                            .child("折行")
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.set_soft_wrap(!this.soft_wrap, cx);
                            })),
                    )
                    .when(layout.fold_count > 0, |row| {
                        row.child(
                            div()
                                .id("diff-bridge-expand-all")
                                .debug_selector(|| "diff-bridge-expand-all".into())
                                .h(px(22.))
                                .px(px(7.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .rounded(px(5.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .child("展开全部")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.expand_all(cx);
                                })),
                        )
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn bridge_pane_row(
        &mut self,
        row: BridgeRow,
        row_idx: usize,
        old: bool,
        top_y: f32,
        row_height: f32,
        active_change: usize,
        wrap_width: Option<Pixels>,
        hits: &DiffTextHits,
        colors: CodeColors,
        diff_colors: DiffColors,
        bridge_colors: BridgeColors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        match row {
            BridgeRow::Fold {
                id,
                count,
                whitespace_count,
            } => {
                let side = if old { "left" } else { "right" };
                let label = if whitespace_count > 0 {
                    format!("+{count} 行（含 {whitespace_count} 行空白）")
                } else {
                    format!("+{count} 行未更改")
                };
                let expand_all_pill = div()
                    .id(SharedString::from(format!("diff-bridge-fold-{side}-{id}")))
                    .debug_selector(move || format!("diff-bridge-fold-{side}-{id}"))
                    .h(px(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(bridge_colors.fold_border))
                    .bg(rgb(p.surface))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .font_family(".SystemUIFont")
                    .text_color(rgb(p.text_muted))
                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.expand_hunk_all(id, cx);
                    }))
                    .child(label);
                let mut bar = div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(top_y))
                    .h(px(row_height))
                    .bg(rgb(bridge_colors.fold_bg))
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(bridge_colors.fold_border))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.));
                if count > super::super::CONTEXT_STEP {
                    let step = super::super::CONTEXT_STEP;
                    let step_btn = |kind: &'static str, down: bool| {
                        div()
                            .id(SharedString::from(format!(
                                "diff-bridge-fold-{side}-{id}-{kind}"
                            )))
                            .debug_selector(move || {
                                format!("diff-bridge-fold-{side}-{id}-{kind}")
                            })
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(bridge_colors.fold_border))
                            .bg(rgb(p.surface))
                            .cursor_pointer()
                            .text_size(px(10.5))
                            .font_family(".SystemUIFont")
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if down {
                                    this.expand_hunk_top(id, step, cx);
                                } else {
                                    this.expand_hunk_bottom(id, step, cx);
                                }
                            }))
                            .child(if down {
                                format!("↓ {step}")
                            } else {
                                format!("↑ {step}")
                            })
                    };
                    bar = bar
                        .child(step_btn("top", true))
                        .child(expand_all_pill)
                        .child(step_btn("bottom", false));
                } else {
                    bar = bar.child(expand_all_pill);
                }
                if old {
                    bar = bar.border_r_1();
                } else {
                    bar = bar.border_l_1();
                }
                bar.into_any_element()
            }
            BridgeRow::Whitespace { .. } | BridgeRow::Line { .. } => {
                let (index, display_text, runs) = self
                    .bridge_row_display_and_runs(row, old, theme, colors, diff_colors, bridge_colors)
                    .expect("line bridge row");
                let line = &self.lines[index];
                let line_number = if old {
                    line.old_number
                } else {
                    line.new_number
                };
                let (row_bg, num_color) = match row {
                    BridgeRow::Whitespace { .. } => (
                        (!self.hide_whitespace).then_some(diff_colors.whitespace_row),
                        diff_colors.number,
                    ),
                    BridgeRow::Line {
                        kind, change_id, ..
                    } => {
                        let bg_color = match kind {
                            BridgeBlockKind::Modified => Some(bridge_colors.modified_row),
                            BridgeBlockKind::Deleted => Some(bridge_colors.deleted_row),
                            BridgeBlockKind::Added => Some(bridge_colors.added_row),
                            BridgeBlockKind::Context | BridgeBlockKind::Fold => None,
                        };
                        let is_active = change_id == Some(active_change);
                        let color = if is_active {
                            bridge_block_colors(bridge_colors, kind).2
                        } else {
                            diff_colors.number
                        };
                        (bg_color, color)
                    }
                    BridgeRow::Fold { .. } => unreachable!(),
                };
                let shaped = wrap_width.map(|width| {
                    self.ensure_shaped_line(index, &display_text, &runs, Some(width), window)
                });
                let selection = self.line_selection(hits, row_idx, old, index, colors);
                let num_cell = div()
                    .w(px(BRIDGE_NUMBER_WIDTH))
                    .h_full()
                    .flex_shrink_0()
                    .pr(px(8.))
                    .text_align(TextAlign::Right)
                    .text_size(px(11.5))
                    .line_height(px(LINE_HEIGHT))
                    .text_color(rgb(num_color))
                    .when(old, |d| d.border_r_1().border_color(rgb(p.border)))
                    .when(!old, |d| d.border_l_1().border_color(rgb(p.border)))
                    .child(line_number.map(|n| n.to_string()).unwrap_or_default());
                let code_cell = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when(old, |d| {
                        if self.soft_wrap {
                            d.pl_3().pr_3()
                        } else {
                            d.pl_3().pr_1()
                        }
                    })
                    .when(!old, |d| {
                        if self.soft_wrap {
                            d.pl(px(10.)).pr(px(24.))
                        } else {
                            d.pl_2().pr(px(22.))
                        }
                    })
                    .cursor(gpui::CursorStyle::IBeam)
                    .line_height(px(LINE_HEIGHT))
                    .child(DiffLineElement {
                        runs,
                        selection,
                        text: display_text,
                        shaped,
                        horizontal: (!self.soft_wrap).then(|| self.horizontal_scroll.clone()),
                        measurement: (!self.soft_wrap)
                            .then(|| (self.measured_width.clone(), cx.entity_id())),
                    });

                let mut row_div = div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(top_y))
                    .h(px(row_height))
                    .flex()
                    .when_some(row_bg, |d, color| d.bg(rgb(color)));
                if old {
                    row_div = row_div.child(code_cell).child(num_cell);
                } else {
                    row_div = row_div.child(num_cell);
                    if !self.line_annotations.is_empty() {
                        row_div = row_div.child(
                            self.render_annotation_gutter_slot(line_number, "bridge", cx),
                        );
                    }
                    row_div = row_div.child(code_cell);
                }
                row_div.into_any_element()
            }
        }
    }
}
