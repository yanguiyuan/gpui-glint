use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, InteractiveElement, ParentElement, PathBuilder, Pixels, SharedString,
    StatefulInteractiveElement, Styled, TextRun, Window, div, point, px, rgb,
};

use super::super::code_card::CodeColors;
use super::super::scroll_chain::ChainScroll;
use super::super::Scrollbar;
use super::{DiffCard, DiffColors, DiffTextHits, LINE_HEIGHT, dim_runs, line_runs, visualize_whitespace};

mod layout;
mod row;
pub(super) use layout::*;
use row::render_center_gutter;

impl DiffCard {
    pub(super) fn bridge_layout_wrapped(
        &mut self,
        wrap_width: Option<Pixels>,
        advance: Pixels,
    ) -> Rc<BridgeLayout> {
        if let Some(layout) = &self.bridge {
            return layout.clone();
        }
        let hunks = self.hunks_cached();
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
                let mut runs = if let Some(cached) = self.runs.get(&index) {
                    cached.clone()
                } else {
                    let (word_bg, needs_words) = match kind {
                        BridgeBlockKind::Modified => (Some(bridge_colors.modified_word), true),
                        BridgeBlockKind::Deleted => (Some(bridge_colors.deleted_word), true),
                        BridgeBlockKind::Added => (Some(bridge_colors.added_word), true),
                        BridgeBlockKind::Context | BridgeBlockKind::Fold => (None, false),
                    };
                    if needs_words {
                        let _ = self.ensure_word_ranges(index);
                    }
                    let ranges = if needs_words {
                        self.word_tints.get(&index).map(Vec::as_slice)
                    } else {
                        None
                    };
                    let built =
                        line_runs(&self.lines[index].text, &self.language, colors, ranges, word_bg);
                    self.runs.insert(index, built.clone());
                    built
                };
                let line = &self.lines[index];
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

        let top_bar = self.render_bridge_topbar(
            &layout,
            active_change,
            total_changes,
            adds,
            dels,
            fallback_height,
            p,
            diff_colors,
            bridge_colors,
            cx,
        );

        let hits = DiffTextHits::default();
        let down_hits = hits.clone();
        let move_hits = hits.clone();

        let left_start = left_range.start;
        let left_end = left_range.end;
        let right_start = right_range.start;
        let right_end = right_range.end;

        // Bound accumulated syntax runs, shaped lines, and lazy word tints to visible rows.
        if self.runs.len() > 512 || self.shaped_lines.len() > 512 || self.word_tints.len() > 512 {
            let mut visible_indices =
                std::collections::HashSet::with_capacity((left_end - left_start) + (right_end - right_start));
            for row in layout.left_rows[left_start..left_end]
                .iter()
                .chain(&layout.right_rows[right_start..right_end])
            {
                match *row {
                    BridgeRow::Line { index: i, .. } => {
                        visible_indices.insert(i);
                    }
                    BridgeRow::Whitespace { old, new } => {
                        visible_indices.insert(old);
                        visible_indices.insert(new);
                    }
                    BridgeRow::Fold { .. } => {}
                }
            }
            if self.runs.len() > 512 {
                self.runs.retain(|index, _| visible_indices.contains(index));
            }
            if self.shaped_lines.len() > 512 {
                self.shaped_lines
                    .retain(|index, _| visible_indices.contains(index));
            }
            if self.word_tints.len() > 512 {
                self.word_tints
                    .retain(|index, _| visible_indices.contains(index));
            }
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

        let visible_blocks = layout.visible_block_range(left_scroll, right_scroll, viewport_height);
        for block in &layout.blocks[visible_blocks.clone()] {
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
            for block in &layout.blocks[visible_blocks.clone()] {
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
            for r_idx in right_start..right_end {
                let row = layout.right_rows[r_idx];
                let line_idx = match row {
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

        let center_gutter = render_center_gutter(
            layout.clone(),
            visible_blocks,
            left_scroll,
            right_scroll,
            viewport_height,
            scale,
            active_change,
            bridge_colors,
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

}
