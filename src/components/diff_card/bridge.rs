use std::{ops::Range, rc::Rc};

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels,
    SharedString, StatefulInteractiveElement, Styled, TextAlign, TextRun, Window, div, point, px,
    rgb,
};

use super::super::code_card::CodeColors;
use super::super::scroll_chain::ChainScroll;
use super::super::{Icon, Scrollbar};
use super::{
    DiffCard, DiffColors, DiffLine, DiffLineElement, DiffLineKind, DiffTextHits, LINE_HEIGHT, Row,
    dim_runs, line_runs, visualize_whitespace,
};

pub(super) const BRIDGE_GUTTER_WIDTH: f32 = 44.;
pub(super) const BRIDGE_NUMBER_WIDTH: f32 = 46.;
pub(super) const BRIDGE_FOLD_HEIGHT: f32 = 42.;
const BRIDGE_BAR_HEIGHT: f32 = 36.;

/// Snaps a logical Y coordinate to the device-pixel grid so that absolutely
/// positioned pane rows, indicator hairlines, and center-gutter bezier ribbons
/// share the exact same vertical coordinates without per-row rounding drift
/// under fractional DPI scaling (e.g. 125% / 150% / 175% on Windows).
pub(super) fn snap_y(y: f32, scale: f32) -> f32 {
    if scale > 0. && scale.is_finite() {
        (y * scale).round() / scale
    } else {
        y
    }
}

pub(super) type BridgeColors = crate::theme::DiffBridgeColors;

fn bridge_block_colors(colors: BridgeColors, kind: BridgeBlockKind) -> (u32, u32, u32) {
    match kind {
        BridgeBlockKind::Added => (colors.added_row, colors.added_border, colors.added_accent),
        BridgeBlockKind::Deleted => (
            colors.deleted_row,
            colors.deleted_border,
            colors.deleted_accent,
        ),
        BridgeBlockKind::Modified => (
            colors.modified_row,
            colors.modified_border,
            colors.modified_accent,
        ),
        BridgeBlockKind::Context | BridgeBlockKind::Fold => (0, 0, 0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BridgeBlockKind {
    Context,
    Fold,
    Added,
    Deleted,
    Modified,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum BridgeRow {
    Line {
        index: usize,
        kind: BridgeBlockKind,
        change_id: Option<usize>,
    },
    Whitespace {
        old: usize,
        new: usize,
    },
    Fold {
        id: usize,
        count: usize,
        whitespace_count: usize,
    },
}

#[derive(Clone, Debug)]
pub(super) struct BridgeBlock {
    pub kind: BridgeBlockKind,
    pub change_id: Option<usize>,
    pub left_y: Range<f32>,
    pub right_y: Range<f32>,
    pub master_y: Range<f32>,
    pub first_old_line: Option<usize>,
    pub first_new_line: Option<usize>,
}

pub(super) struct BridgeLayout {
    pub left_rows: Vec<BridgeRow>,
    pub left_offsets: Vec<f32>,
    pub right_rows: Vec<BridgeRow>,
    pub right_offsets: Vec<f32>,
    pub blocks: Vec<BridgeBlock>,
    pub change_blocks: Vec<usize>,
    pub master_total: f32,
}

fn build_offsets(rows: &[BridgeRow], line_height: &impl Fn(usize) -> f32) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(rows.len() + 1);
    offsets.push(0.);
    for row in rows {
        let height = match *row {
            BridgeRow::Line { index, .. } => line_height(index),
            BridgeRow::Whitespace { old, new } => line_height(old).max(line_height(new)),
            BridgeRow::Fold { .. } => BRIDGE_FOLD_HEIGHT,
        };
        offsets.push(offsets.last().copied().unwrap_or(0.) + height);
    }
    offsets
}

impl BridgeLayout {
    #[cfg(test)]
    pub fn build(hunks: &[Row], lines: &[DiffLine], hide_whitespace: bool) -> Self {
        Self::build_with_heights(hunks, lines, hide_whitespace, |_| LINE_HEIGHT)
    }

    pub fn build_with_heights(
        hunks: &[Row],
        lines: &[DiffLine],
        hide_whitespace: bool,
        line_height: impl Fn(usize) -> f32,
    ) -> Self {
        let mut left_rows = Vec::new();
        let mut right_rows = Vec::new();
        let mut blocks = Vec::<BridgeBlock>::new();
        let mut change_blocks = Vec::new();
        let mut left_y = 0f32;
        let mut right_y = 0f32;
        let mut master_y = 0f32;

        let push_context_height = |blocks: &mut Vec<BridgeBlock>,
                                   left_y: &mut f32,
                                   right_y: &mut f32,
                                   master_y: &mut f32,
                                   height: f32| {
            let l0 = *left_y;
            let r0 = *right_y;
            let m0 = *master_y;
            *left_y += height;
            *right_y += height;
            *master_y += height;
            if let Some(last) = blocks.last_mut()
                && last.kind == BridgeBlockKind::Context
            {
                last.left_y.end = *left_y;
                last.right_y.end = *right_y;
                last.master_y.end = *master_y;
            } else {
                blocks.push(BridgeBlock {
                    kind: BridgeBlockKind::Context,
                    change_id: None,
                    left_y: l0..*left_y,
                    right_y: r0..*right_y,
                    master_y: m0..*master_y,
                    first_old_line: None,
                    first_new_line: None,
                });
            }
        };

        let mut left_buf: Vec<usize> = Vec::new();
        let mut right_buf: Vec<usize> = Vec::new();
        let flush_change = |left_rows: &mut Vec<BridgeRow>,
                            right_rows: &mut Vec<BridgeRow>,
                            blocks: &mut Vec<BridgeBlock>,
                            change_blocks: &mut Vec<usize>,
                            left_buf: &mut Vec<usize>,
                            right_buf: &mut Vec<usize>,
                            left_y: &mut f32,
                            right_y: &mut f32,
                            master_y: &mut f32| {
            if left_buf.is_empty() && right_buf.is_empty() {
                return;
            }
            let kind = match (!left_buf.is_empty(), !right_buf.is_empty()) {
                (true, true) => BridgeBlockKind::Modified,
                (false, true) => BridgeBlockKind::Added,
                (true, false) => BridgeBlockKind::Deleted,
                (false, false) => unreachable!(),
            };
            let change_id = change_blocks.len();
            change_blocks.push(blocks.len());
            let mut lh = 0f32;
            for &index in left_buf.iter() {
                lh += line_height(index);
                left_rows.push(BridgeRow::Line {
                    index,
                    kind,
                    change_id: Some(change_id),
                });
            }
            let mut rh = 0f32;
            for &index in right_buf.iter() {
                rh += line_height(index);
                right_rows.push(BridgeRow::Line {
                    index,
                    kind,
                    change_id: Some(change_id),
                });
            }
            let mh = lh.max(rh);
            let l0 = *left_y;
            let r0 = *right_y;
            let m0 = *master_y;
            *left_y += lh;
            *right_y += rh;
            *master_y += mh;
            let first_old_line = left_buf.first().and_then(|&i| lines[i].old_number);
            let first_new_line = right_buf.first().and_then(|&i| lines[i].new_number);
            blocks.push(BridgeBlock {
                kind,
                change_id: Some(change_id),
                left_y: l0..*left_y,
                right_y: r0..*right_y,
                master_y: m0..*master_y,
                first_old_line,
                first_new_line,
            });
            left_buf.clear();
            right_buf.clear();
        };

        for row in hunks {
            match *row {
                Row::Line(index) => match lines[index].kind {
                    DiffLineKind::Deleted => left_buf.push(index),
                    DiffLineKind::Added => right_buf.push(index),
                    DiffLineKind::Context => {
                        flush_change(
                            &mut left_rows,
                            &mut right_rows,
                            &mut blocks,
                            &mut change_blocks,
                            &mut left_buf,
                            &mut right_buf,
                            &mut left_y,
                            &mut right_y,
                            &mut master_y,
                        );
                        left_rows.push(BridgeRow::Line {
                            index,
                            kind: BridgeBlockKind::Context,
                            change_id: None,
                        });
                        right_rows.push(BridgeRow::Line {
                            index,
                            kind: BridgeBlockKind::Context,
                            change_id: None,
                        });
                        push_context_height(
                            &mut blocks,
                            &mut left_y,
                            &mut right_y,
                            &mut master_y,
                            line_height(index),
                        );
                    }
                },
                Row::Whitespace(old, new) => {
                    if !hide_whitespace {
                        // Formatting-only differences align vertically as context while
                        // preserving both origin line numbers.
                    }
                    flush_change(
                        &mut left_rows,
                        &mut right_rows,
                        &mut blocks,
                        &mut change_blocks,
                        &mut left_buf,
                        &mut right_buf,
                        &mut left_y,
                        &mut right_y,
                        &mut master_y,
                    );
                    left_rows.push(BridgeRow::Whitespace { old, new });
                    right_rows.push(BridgeRow::Whitespace { old, new });
                    push_context_height(
                        &mut blocks,
                        &mut left_y,
                        &mut right_y,
                        &mut master_y,
                        line_height(old).max(line_height(new)),
                    );
                }
                Row::Hunk {
                    id,
                    count,
                    whitespace_count,
                    ..
                } => {
                    flush_change(
                        &mut left_rows,
                        &mut right_rows,
                        &mut blocks,
                        &mut change_blocks,
                        &mut left_buf,
                        &mut right_buf,
                        &mut left_y,
                        &mut right_y,
                        &mut master_y,
                    );
                    let fold = BridgeRow::Fold {
                        id,
                        count,
                        whitespace_count,
                    };
                    left_rows.push(fold);
                    right_rows.push(fold);
                    let l0 = left_y;
                    let r0 = right_y;
                    let m0 = master_y;
                    left_y += BRIDGE_FOLD_HEIGHT;
                    right_y += BRIDGE_FOLD_HEIGHT;
                    master_y += BRIDGE_FOLD_HEIGHT;
                    blocks.push(BridgeBlock {
                        kind: BridgeBlockKind::Fold,
                        change_id: None,
                        left_y: l0..left_y,
                        right_y: r0..right_y,
                        master_y: m0..master_y,
                        first_old_line: None,
                        first_new_line: None,
                    });
                }
                Row::Pair(_, _) => {}
            }
        }
        flush_change(
            &mut left_rows,
            &mut right_rows,
            &mut blocks,
            &mut change_blocks,
            &mut left_buf,
            &mut right_buf,
            &mut left_y,
            &mut right_y,
            &mut master_y,
        );

        let left_offsets = build_offsets(&left_rows, &line_height);
        let right_offsets = build_offsets(&right_rows, &line_height);
        Self {
            left_rows,
            left_offsets,
            right_rows,
            right_offsets,
            blocks,
            change_blocks,
            master_total: master_y,
        }
    }

    pub fn pane_scrolls(&self, scroll_y: f32, viewport_height: f32) -> (f32, f32) {
        let left_total = self.left_offsets.last().copied().unwrap_or(0.);
        let right_total = self.right_offsets.last().copied().unwrap_or(0.);
        let max_master = (self.master_total - viewport_height).max(0.);
        if max_master <= 0. || self.blocks.is_empty() {
            return (0., 0.);
        }
        let scroll_y = scroll_y.clamp(0., max_master);
        let anchor = viewport_height * 0.35;
        let anchor_master = (scroll_y + anchor).clamp(0., self.master_total);

        let idx = self
            .blocks
            .partition_point(|b| b.master_y.end < anchor_master)
            .min(self.blocks.len().saturating_sub(1));
        let block = &self.blocks[idx];
        let master_len = block.master_y.end - block.master_y.start;
        let u = if master_len > 0. {
            ((anchor_master - block.master_y.start) / master_len).clamp(0., 1.)
        } else {
            0.
        };
        let left_anchor = block.left_y.start + (block.left_y.end - block.left_y.start) * u;
        let right_anchor = block.right_y.start + (block.right_y.end - block.right_y.start) * u;
        let left_scroll = (left_anchor - anchor).clamp(0., (left_total - viewport_height).max(0.));
        let right_scroll =
            (right_anchor - anchor).clamp(0., (right_total - viewport_height).max(0.));
        (left_scroll, right_scroll)
    }
}

impl DiffCard {
    pub(super) fn bridge_layout_wrapped(
        &mut self,
        wrap_width: Option<Pixels>,
        advance: Pixels,
    ) -> Rc<BridgeLayout> {
        if let Some(layout) = &self.bridge {
            return layout.clone();
        }
        let hunks = self.hunks();
        let layout = Rc::new(BridgeLayout::build_with_heights(
            &hunks,
            &self.lines,
            self.hide_whitespace,
            |index| self.visual_lines_for(index, advance, wrap_width) as f32 * LINE_HEIGHT,
        ));
        self.bridge = Some(layout.clone());
        layout
    }

    #[allow(clippy::too_many_arguments)]
    fn bridge_row_display_and_runs(
        &mut self,
        row: BridgeRow,
        old: bool,
        theme: crate::theme::ThemePreset,
        colors: CodeColors,
        diff_colors: DiffColors,
        bridge_colors: BridgeColors,
    ) -> Option<(usize, SharedString, Vec<TextRun>)> {
        match row {
            BridgeRow::Fold { .. } => None,
            BridgeRow::Whitespace {
                old: old_i,
                new: new_i,
            } => {
                let index = if old { old_i } else { new_i };
                let line = &self.lines[index];
                let hidden = self.hide_whitespace;
                let display_text: SharedString = if hidden {
                    line.text.clone()
                } else {
                    visualize_whitespace(&line.text)
                };
                let mut runs = self
                    .runs
                    .entry(index)
                    .or_insert_with(|| {
                        if hidden {
                            line_runs(&line.text, &self.language, colors, None, None)
                        } else {
                            dim_runs(&display_text, diff_colors.whitespace_text)
                        }
                    })
                    .clone();
                if !old
                    && let Some(nl) = line.new_number
                    && let Some(color) = self.annotation_line_color(nl, theme)
                {
                    runs = super::line_annotations::apply_annotation_wavy_underline(
                        &display_text,
                        runs,
                        color,
                    );
                }
                Some((index, display_text, runs))
            }
            BridgeRow::Line { index, kind, .. } => {
                let line = &self.lines[index];
                let (word_bg, ranges) = match kind {
                    BridgeBlockKind::Modified => (
                        Some(bridge_colors.modified_word),
                        self.word_tints[index]
                            .as_ref()
                            .map(|(d, a)| if old { d.as_slice() } else { a.as_slice() }),
                    ),
                    BridgeBlockKind::Deleted => (
                        Some(bridge_colors.deleted_word),
                        self.word_tints[index].as_ref().map(|(d, _)| d.as_slice()),
                    ),
                    BridgeBlockKind::Added => (
                        Some(bridge_colors.added_word),
                        self.word_tints[index].as_ref().map(|(_, a)| a.as_slice()),
                    ),
                    BridgeBlockKind::Context | BridgeBlockKind::Fold => (None, None),
                };
                let mut runs = self
                    .runs
                    .entry(index)
                    .or_insert_with(|| {
                        line_runs(&line.text, &self.language, colors, ranges, word_bg)
                    })
                    .clone();
                if !old
                    && let Some(nl) = line.new_number
                    && let Some(color) = self.annotation_line_color(nl, theme)
                {
                    runs = super::line_annotations::apply_annotation_wavy_underline(
                        &line.text,
                        runs,
                        color,
                    );
                }
                Some((index, line.text.clone(), runs))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_bridge_row(
        &mut self,
        row: BridgeRow,
        old: bool,
        theme: crate::theme::ThemePreset,
        colors: CodeColors,
        diff_colors: DiffColors,
        bridge_colors: BridgeColors,
        wrap_width: Pixels,
        advance: Pixels,
        window: &Window,
    ) -> bool {
        let Some((index, display_text, runs)) =
            self.bridge_row_display_and_runs(row, old, theme, colors, diff_colors, bridge_colors)
        else {
            return false;
        };
        let prev = self.visual_lines_for(index, advance, Some(wrap_width));
        let shaped = self.ensure_shaped_line(index, &display_text, &runs, Some(wrap_width), window);
        let actual = shaped.visual_lines();
        if actual != prev {
            self.measured_visual_lines.insert(index, actual);
            true
        } else {
            self.measured_visual_lines.entry(index).or_insert(actual);
            false
        }
    }

    pub(super) fn jump_to_change(&mut self, layout: &BridgeLayout, next_idx: usize, fallback_height: f32) {
        let Some(&block_idx) = layout.change_blocks.get(next_idx) else {
            return;
        };
        self.active_change = next_idx;
        let vh = if f32::from(self.viewport_height) > 0. {
            f32::from(self.viewport_height)
        } else {
            fallback_height
        };
        let max_m = (layout.master_total - vh).max(0.);
        let target_y = (layout.blocks[block_idx].master_y.start - vh * 0.35).clamp(0., max_m);
        self.scroll.set_offset(point(px(0.), px(-target_y)));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_bridge_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        selection_focus: gpui::FocusHandle,
        colors: CodeColors,
        diff_colors: DiffColors,
        advance: Pixels,
        maximum: Pixels,
    ) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let bridge_colors = theme.diff_bridge_colors();
        let wrap_width = self.wrap_width(true);
        let wrap_px = wrap_width.map_or(0, |w| f32::from(w).floor() as u32);
        if self.wrap_width_px != wrap_px {
            self.wrap_width_px = wrap_px;
            self.bridge = None;
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
        }
        let mut layout = self.bridge_layout_wrapped(wrap_width, advance);
        let fallback_height = if self.fill_height {
            (f32::from(window.viewport_size().height) - 180.).max(240.)
        } else {
            layout
                .master_total
                .min((f32::from(window.viewport_size().height) - 220.).max(240.))
                .max(120.)
        };
        let viewport_height = if f32::from(self.viewport_height) > 0. {
            f32::from(self.viewport_height)
        } else {
            fallback_height
        };
        let raw_scroll_y = -f32::from(self.scroll.offset().y);
        let visible_window = |layout: &BridgeLayout| {
            let max_master = (layout.master_total - viewport_height).max(0.);
            let scroll_y = raw_scroll_y.clamp(0., max_master);
            let (left_scroll, right_scroll) = layout.pane_scrolls(scroll_y, viewport_height);
            let left_start = layout
                .left_offsets
                .partition_point(|offset| *offset < left_scroll)
                .saturating_sub(4)
                .min(layout.left_rows.len());
            let left_end = (layout
                .left_offsets
                .partition_point(|offset| *offset <= left_scroll + viewport_height)
                + 4)
            .min(layout.left_rows.len());
            let right_start = layout
                .right_offsets
                .partition_point(|offset| *offset < right_scroll)
                .saturating_sub(4)
                .min(layout.right_rows.len());
            let right_end = (layout
                .right_offsets
                .partition_point(|offset| *offset <= right_scroll + viewport_height)
                + 4)
            .min(layout.right_rows.len());
            (
                scroll_y,
                left_scroll,
                right_scroll,
                left_start..left_end,
                right_start..right_end,
            )
        };
        let (mut scroll_y, mut left_scroll, mut right_scroll, mut left_range, mut right_range) =
            visible_window(&layout);
        if self.soft_wrap
            && let Some(wrap_width) = wrap_width
        {
            for _ in 0..2 {
                let mut changed = false;
                for row_idx in left_range.clone() {
                    let row = layout.left_rows[row_idx];
                    changed |= self.shape_bridge_row(
                        row,
                        true,
                        theme,
                        colors,
                        diff_colors,
                        bridge_colors,
                        wrap_width,
                        advance,
                        window,
                    );
                }
                for row_idx in right_range.clone() {
                    let row = layout.right_rows[row_idx];
                    changed |= self.shape_bridge_row(
                        row,
                        false,
                        theme,
                        colors,
                        diff_colors,
                        bridge_colors,
                        wrap_width,
                        advance,
                        window,
                    );
                }
                if !changed {
                    break;
                }
                self.bridge = None;
                layout = self.bridge_layout_wrapped(Some(wrap_width), advance);
                (scroll_y, left_scroll, right_scroll, left_range, right_range) =
                    visible_window(&layout);
            }
        }
        let total_changes = layout.change_blocks.len();
        if total_changes == 0 {
            self.active_change = 0;
        } else if self.active_change >= total_changes {
            self.active_change = total_changes - 1;
        }
        let active_change = self.active_change;
        let (adds, dels) = self.stats();

        let nav_prev_layout = layout.clone();
        let nav_next_layout = layout.clone();

        let top_bar = div()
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
                    .when(self.hunk_count() > 0, |row| {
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
            );

        let hits = DiffTextHits::default();
        let down_hits = hits.clone();
        let move_hits = hits.clone();

        let left_start = left_range.start;
        let left_end = left_range.end;
        let right_start = right_range.start;
        let right_end = right_range.end;

        // Bound accumulated syntax runs when browsing large diffs.
        if self.runs.len() > 512 {
            self.runs.retain(|index, _| {
                layout.left_rows[left_start..left_end]
                    .iter()
                    .chain(&layout.right_rows[right_start..right_end])
                    .any(|row| match *row {
                        BridgeRow::Line { index: i, .. } => i == *index,
                        BridgeRow::Whitespace { old, new } => old == *index || new == *index,
                        BridgeRow::Fold { .. } => false,
                    })
            });
        }
        if self.shaped_lines.len() > 512 {
            self.shaped_lines.retain(|index, _| {
                layout.left_rows[left_start..left_end]
                    .iter()
                    .chain(&layout.right_rows[right_start..right_end])
                    .any(|row| match *row {
                        BridgeRow::Line { index: i, .. } => i == *index,
                        BridgeRow::Whitespace { old, new } => old == *index || new == *index,
                        BridgeRow::Fold { .. } => false,
                    })
            });
        }

        let scale = window.scale_factor();

        let mut left_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden();
        for row_idx in left_start..left_end {
            let row = layout.left_rows[row_idx];
            let y0 = snap_y(layout.left_offsets[row_idx] - left_scroll, scale);
            let y1 = snap_y(layout.left_offsets[row_idx + 1] - left_scroll, scale);
            left_pane = left_pane.child(self.bridge_pane_row(
                row,
                row_idx,
                true,
                y0,
                (y1 - y0).max(0.),
                active_change,
                wrap_width,
                &hits,
                colors,
                diff_colors,
                bridge_colors,
                window,
                cx,
            ));
        }

        let mut right_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden();
        for row_idx in right_start..right_end {
            let row = layout.right_rows[row_idx];
            let y0 = snap_y(layout.right_offsets[row_idx] - right_scroll, scale);
            let y1 = snap_y(layout.right_offsets[row_idx + 1] - right_scroll, scale);
            right_pane = right_pane.child(self.bridge_pane_row(
                row,
                row_idx,
                false,
                y0,
                (y1 - y0).max(0.),
                active_change,
                wrap_width,
                &hits,
                colors,
                diff_colors,
                bridge_colors,
                window,
                cx,
            ));
        }

        let is_dark = theme.is_dark();
        let tail_hatch_alpha = if is_dark { 0x16u32 } else { 0x14u32 };
        let tail_hatch_color = gpui::rgba((p.text_muted << 8) | tail_hatch_alpha);
        let tail_bg = bridge_colors.gutter_bg;
        let empty_tail = |selector: &'static str, end_y: f32| {
            if end_y >= viewport_height - 0.5 {
                return None;
            }
            Some(
                div()
                    .debug_selector(move || selector.into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(end_y.max(0.)))
                    .bottom_0()
                    .bg(rgb(tail_bg))
                    .overflow_hidden()
                    .child(
                        gpui::canvas(
                            |_, _, _| (),
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                let w = f32::from(bounds.size.width).max(0.);
                                let h = f32::from(bounds.size.height).max(0.);
                                if w <= 0. || h <= 0. {
                                    return;
                                }
                                let step = 12.0_f32;
                                let mut x = -h;
                                while x < w {
                                    let mut line = PathBuilder::stroke(px(1.));
                                    line.move_to(point(
                                        bounds.left() + px(x),
                                        bounds.bottom(),
                                    ));
                                    line.line_to(point(
                                        bounds.left() + px(x + h),
                                        bounds.top(),
                                    ));
                                    if let Ok(path) = line.build() {
                                        window.paint_path(path, tail_hatch_color);
                                    }
                                    x += step;
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
        };
        let left_total = layout.left_offsets.last().copied().unwrap_or(0.);
        let left_end_y = snap_y(left_total - left_scroll, scale);
        if let Some(tail) = empty_tail("diff-bridge-empty-tail-left", left_end_y) {
            left_pane = left_pane.child(tail);
        }
        let right_total = layout.right_offsets.last().copied().unwrap_or(0.);
        let right_end_y = snap_y(right_total - right_scroll, scale);
        if let Some(tail) = empty_tail("diff-bridge-empty-tail-right", right_end_y) {
            right_pane = right_pane.child(tail);
        }

        for block in &layout.blocks {
            match block.kind {
                BridgeBlockKind::Added => {
                    let y = snap_y(block.left_y.start - left_scroll, scale);
                    if (-2.0..=viewport_height + 2.0).contains(&y) {
                        left_pane = left_pane.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(y - 0.75))
                                .h(px(1.5))
                                .bg(rgb(bridge_colors.added_accent)),
                        );
                    }
                }
                BridgeBlockKind::Deleted => {
                    let y = snap_y(block.right_y.start - right_scroll, scale);
                    if (-2.0..=viewport_height + 2.0).contains(&y) {
                        right_pane = right_pane.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(y - 0.75))
                                .h(px(1.5))
                                .bg(rgb(bridge_colors.deleted_accent)),
                        );
                    }
                }
                _ => {}
            }
        }

        if !self.hunk_actions.is_empty() {
            let mut shown_hunks = std::collections::HashSet::new();
            for block in &layout.blocks {
                if block.change_id.is_none() {
                    continue;
                }
                let Some(action) = self
                    .hunk_action_for_lines(block.first_old_line, block.first_new_line)
                    .cloned()
                else {
                    continue;
                };
                if !shown_hunks.insert(action.index) {
                    continue;
                }
                let y = snap_y(block.right_y.start - right_scroll, scale);
                let pill_y = if y >= 22.0 { y - 21.0 } else { y + 2.0 };
                if (-24.0..=viewport_height + 4.0).contains(&pill_y) {
                    right_pane = right_pane.child(
                        self.render_hunk_action_pill(&action, "bridge", cx)
                            .absolute()
                            .right(px(12.))
                            .top(px(pill_y)),
                    );
                }
            }
        }

        if let Some(exp_line) = self.expanded_annotation_line
            && !self.line_annotations.is_empty()
        {
            let mut expanded_y: Option<f32> = None;
            for (r_idx, row) in layout.right_rows.iter().enumerate() {
                let line_idx = match *row {
                    BridgeRow::Line { index, .. } | BridgeRow::Whitespace { new: index, .. } => {
                        index
                    }
                    BridgeRow::Fold { .. } => continue,
                };
                if self.lines.get(line_idx).and_then(|l| l.new_number) == Some(exp_line) {
                    let y = snap_y(
                        layout.right_offsets.get(r_idx).copied().unwrap_or(0.) - right_scroll,
                        scale,
                    );
                    if (-LINE_HEIGHT..=viewport_height + LINE_HEIGHT).contains(&y) {
                        expanded_y = Some(y);
                    }
                    break;
                }
            }
            if let Some(y) = expanded_y
                && let Some(popover) = self.render_annotation_popover(exp_line, "bridge", cx)
            {
                let pop_top = (y + LINE_HEIGHT + 2.).min((viewport_height - 120.).max(8.));
                right_pane = right_pane.child(
                    popover
                        .absolute()
                        .left(px(
                            BRIDGE_NUMBER_WIDTH + super::line_annotations::ANNOTATION_GUTTER_WIDTH,
                        ))
                        .right(px(16.))
                        .top(px(pop_top)),
                );
            }
        }

        let canvas_layout = layout.clone();
        let center_gutter = div()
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

                        for block in &canvas_layout.blocks {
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
            );

        let pinned_frame = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(scroll_y))
            .h(px(viewport_height))
            .overflow_hidden()
            .flex()
            .child(left_pane)
            .child(center_gutter)
            .child(right_pane);

        let content_height = layout.master_total.max(LINE_HEIGHT);
        let paint_offset = self.scroll.offset();
        let card = cx.entity();
        let body = div()
            .track_focus(&selection_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                this.handle_selection_key_down(event, cx);
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    this.handle_selection_mouse_down(
                        &down_hits,
                        event,
                        &selection_focus,
                        window,
                        cx,
                    );
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                    this.handle_selection_mouse_move(&move_hits, event, cx);
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.finish_selection()),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.finish_selection()),
            )
            .on_children_prepainted(move |_, _, cx| {
                card.update(cx, |this, cx| {
                    let size = this.scroll.bounds().size;
                    if this.scroll.offset() != paint_offset
                        || (size.width - this.viewport_width).abs() > px(0.5)
                        || (size.height - this.viewport_height).abs() > px(0.5)
                    {
                        this.viewport_width = size.width;
                        this.viewport_height = size.height;
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("glass-diff-card-body")
            .debug_selector(|| "glass-diff-card-body".into())
            .w_full()
            .when(self.fill_height, |body| body.flex_1().min_h_0())
            .when(!self.fill_height, |body| {
                body.max_h(px(
                    (f32::from(window.viewport_size().height) - 220.).max(240.)
                ))
            })
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(!self.fill_height, |body| body.chain_scroll_y(&self.scroll))
            .flex()
            .flex_col()
            .on_scroll_wheel({
                let soft_wrap = self.soft_wrap;
                cx.listener(move |this, event: &gpui::ScrollWheelEvent, _, cx| {
                    if soft_wrap {
                        return;
                    }
                    let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
                    if event.modifiers.shift || delta.x != px(0.) {
                        let horizontal = if event.modifiers.shift && delta.x == px(0.) {
                            delta.y
                        } else {
                            delta.x
                        };
                        let offset = this.horizontal_scroll.offset();
                        this.horizontal_scroll.set_offset(point(
                            (offset.x + horizontal).clamp(-maximum, px(0.)),
                            px(0.),
                        ));
                        cx.stop_propagation();
                        cx.notify();
                    }
                })
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(content_height))
                    .flex_shrink_0()
                    .child(pinned_frame),
            );

        let text_extent = ((self.viewport_width - px(BRIDGE_GUTTER_WIDTH)) / 2.
            - px(BRIDGE_NUMBER_WIDTH + 16.))
        .max(px(1.));

        div()
            .w_full()
            .min_w_0()
            .when(self.fill_height, |wrap| wrap.flex_1().min_h_0())
            .flex()
            .flex_col()
            .when(self.bridge_topbar_visible, |el| el.child(top_bar))
            .child(
                div()
                    .relative()
                    .w_full()
                    .when(self.fill_height, |viewport| {
                        viewport.flex_1().min_h_0().flex().flex_col()
                    })
                    .child(body)
                    .child(
                        Scrollbar::vertical(&self.scroll, &self.vertical_bar)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "diff-card-vertical-scrollbar".into())
                            .absolute()
                            .right_0()
                            .top_0(),
                    ),
            )
            .when(!self.soft_wrap, |root| {
                root.child(
                    Scrollbar::horizontal(&self.horizontal_scroll, &self.horizontal_bar)
                        .theme(theme)
                        .range(maximum, text_extent)
                        .render()
                        .debug_selector(|| "diff-card-horizontal-scrollbar".into()),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn bridge_pane_row(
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
                if count > super::CONTEXT_STEP {
                    let step = super::CONTEXT_STEP;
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
