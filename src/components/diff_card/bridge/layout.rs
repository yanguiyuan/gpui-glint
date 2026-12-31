use std::ops::Range;

#[cfg(test)]
use super::super::LINE_HEIGHT;
use super::super::{DiffLine, DiffLineKind, Row};

pub(in super::super) const BRIDGE_GUTTER_WIDTH: f32 = 44.;
pub(in super::super) const BRIDGE_NUMBER_WIDTH: f32 = 46.;
pub(in super::super) const BRIDGE_FOLD_HEIGHT: f32 = 42.;
pub(super) const BRIDGE_BAR_HEIGHT: f32 = 36.;

/// Snaps a logical Y coordinate to the device-pixel grid so that absolutely
/// positioned pane rows, indicator hairlines, and center-gutter bezier ribbons
/// share the exact same vertical coordinates without per-row rounding drift
/// under fractional DPI scaling (e.g. 125% / 150% / 175% on Windows).
pub(in super::super) fn snap_y(y: f32, scale: f32) -> f32 {
    if scale > 0. && scale.is_finite() {
        (y * scale).round() / scale
    } else {
        y
    }
}

pub(in super::super) type BridgeColors = crate::theme::DiffBridgeColors;

pub(super) fn bridge_block_colors(colors: BridgeColors, kind: BridgeBlockKind) -> (u32, u32, u32) {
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
pub(in super::super) enum BridgeBlockKind {
    Context,
    Fold,
    Added,
    Deleted,
    Modified,
}

#[derive(Clone, Copy, Debug)]
pub(in super::super) enum BridgeRow {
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
pub(in super::super) struct BridgeBlock {
    pub kind: BridgeBlockKind,
    pub change_id: Option<usize>,
    pub left_y: Range<f32>,
    pub right_y: Range<f32>,
    pub master_y: Range<f32>,
    pub first_old_line: Option<usize>,
    pub first_new_line: Option<usize>,
}

pub(in super::super) struct BridgeLayout {
    pub left_rows: Vec<BridgeRow>,
    pub left_offsets: Vec<f32>,
    pub right_rows: Vec<BridgeRow>,
    pub right_offsets: Vec<f32>,
    pub blocks: Vec<BridgeBlock>,
    pub change_blocks: Vec<usize>,
    pub fold_count: usize,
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
        let mut fold_count = 0usize;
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
                    fold_count += 1;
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
            fold_count,
            master_total: master_y,
        }
    }

    pub fn visible_block_range(
        &self,
        left_scroll: f32,
        right_scroll: f32,
        viewport_height: f32,
    ) -> Range<usize> {
        if self.blocks.is_empty() {
            return 0..0;
        }
        let margin = 24.0_f32;
        let l_start = self
            .blocks
            .partition_point(|b| b.left_y.end < left_scroll - margin);
        let r_start = self
            .blocks
            .partition_point(|b| b.right_y.end < right_scroll - margin);
        let start = l_start.min(r_start);
        let l_end = self
            .blocks
            .partition_point(|b| b.left_y.start <= left_scroll + viewport_height + margin);
        let r_end = self
            .blocks
            .partition_point(|b| b.right_y.start <= right_scroll + viewport_height + margin);
        let end = l_end.max(r_end).min(self.blocks.len());
        start.min(end)..end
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

