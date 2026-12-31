use super::*;

impl DiffCard {
    /// Attach per-hunk inline actions (e.g., Stage / Unstage / Revert) to be
    /// rendered directly above each changed block in the diff body.
    pub fn set_hunk_actions(&mut self, mut actions: Vec<DiffHunkAction>, cx: &mut Context<Self>) {
        if !actions.is_sorted_by_key(|h| (h.new_start, h.old_start)) {
            actions.sort_by_key(|h| (h.new_start, h.old_start));
        }
        if self.hunk_actions != actions {
            self.hunk_actions = actions;
            cx.notify();
        }
    }

    pub(super) fn hunk_action_for_lines(
        &self,
        old_line: Option<usize>,
        new_line: Option<usize>,
    ) -> Option<&DiffHunkAction> {
        if self.hunk_actions.is_empty() {
            return None;
        }
        if let Some(line) = new_line {
            let pos = self
                .hunk_actions
                .partition_point(|h| h.new_start.max(1) <= line);
            let mut i = pos;
            while i > 0 {
                i -= 1;
                let h = &self.hunk_actions[i];
                if h.new_count > 0 {
                    let start = h.new_start.max(1);
                    let end = start + h.new_count;
                    if line >= start && line < end {
                        return Some(h);
                    }
                    if end <= line {
                        break;
                    }
                }
            }
        }
        if let Some(line) = old_line {
            let pos = self
                .hunk_actions
                .partition_point(|h| h.old_start.max(1) <= line);
            let mut i = pos;
            while i > 0 {
                i -= 1;
                let h = &self.hunk_actions[i];
                if h.old_count > 0 {
                    let start = h.old_start.max(1);
                    let end = start + h.old_count;
                    if line >= start && line < end {
                        return Some(h);
                    }
                    if end <= line {
                        break;
                    }
                }
            }
        }
        None
    }

    pub(super) fn render_hunk_action_pill(
        &self,
        action: &DiffHunkAction,
        id_prefix: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let t = theme.tokens();
        let idx = action.index;
        let primary_label = action.primary_label.clone();
        let secondary_label = action.secondary_label.clone();
        div()
            .h(px(20.))
            .px(px(4.))
            .rounded(px(5.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(px(10.5))
            .font_family(".SystemUIFont")
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id(SharedString::from(format!(
                        "{id_prefix}-hunk-primary-{idx}"
                    )))
                    .px(px(5.))
                    .h(px(16.))
                    .rounded(px(3.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_color(rgb(p.accent))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(DiffCardEvent::HunkAction {
                            index: idx,
                            secondary: false,
                        });
                    }))
                    .child(primary_label),
            )
            .when_some(secondary_label, |pill, label| {
                pill.child(div().w(px(1.)).h(px(10.)).bg(rgb(p.border)))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "{id_prefix}-hunk-secondary-{idx}"
                            )))
                            .px(px(5.))
                            .h(px(16.))
                            .rounded(px(3.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_color(rgb(t.danger))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(DiffCardEvent::HunkAction {
                                    index: idx,
                                    secondary: true,
                                });
                            }))
                            .child(label),
                    )
            })
    }


    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.expanded_hunks.clear();
        self.expanded_hunks = (0..self.hunk_count())
            .map(|id| (id, HunkExpansion::ALL))
            .collect();
        self.cached_hunk_count = Some(0);
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    pub(super) fn expand_hunk_all(&mut self, id: usize, cx: &mut Context<Self>) {
        self.expanded_hunks.insert(id, HunkExpansion::ALL);
        self.cached_hunk_count = None;
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    pub(super) fn expand_hunk_top(&mut self, id: usize, count: usize, cx: &mut Context<Self>) {
        let entry = self.expanded_hunks.entry(id).or_default();
        entry.top = entry.top.saturating_add(count);
        self.cached_hunk_count = None;
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    pub(super) fn expand_hunk_bottom(&mut self, id: usize, count: usize, cx: &mut Context<Self>) {
        let entry = self.expanded_hunks.entry(id).or_default();
        entry.bottom = entry.bottom.saturating_add(count);
        self.cached_hunk_count = None;
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    pub fn body_visible(&self) -> bool {
        self.body_visible
    }

    pub fn stats(&self) -> (usize, usize) {
        self.totals
    }

    pub fn has_folded_hunks(&self) -> bool {
        self.hunk_count() > 0
    }

    fn count_change_blocks(&self) -> usize {
        let mut total = 0;
        let mut in_change = false;
        for (i, line) in self.lines.iter().enumerate() {
            let changed = line.kind != DiffLineKind::Context
                && !(self.hide_whitespace && self.whitespace_pairs.contains(&i));
            if changed && !in_change {
                total += 1;
            }
            in_change = changed;
        }
        total
    }

    /// Returns `(active_index, total_change_blocks)`.
    pub fn change_progress(&self) -> (usize, usize) {
        let total = self
            .bridge
            .as_ref()
            .map(|b| b.change_blocks.len())
            .unwrap_or_else(|| self.count_change_blocks());
        (self.active_change.min(total.saturating_sub(1)), total)
    }

    /// Jumps to the next (`delta > 0`) or previous (`delta < 0`) change block.
    pub fn jump_change(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.diff_style == DiffStyle::Bridge
            && let Some(layout) = self.bridge.clone()
        {
            let total = layout.change_blocks.len();
            if total == 0 {
                return;
            }
            let next = (self.active_change as isize + delta).rem_euclid(total as isize) as usize;
            self.jump_to_change(&layout, next, 360.);
            cx.notify();
            return;
        }
        let rows = self.ensure_rows();
        let is_changed_line = |idx: usize| {
            self.lines[idx].kind != DiffLineKind::Context
                && !(self.hide_whitespace && self.whitespace_pairs.contains(&idx))
        };
        let mut starts = Vec::new();
        let mut in_change = false;
        for (row_idx, row) in rows.iter().enumerate() {
            let changed = match *row {
                Row::Line(idx) => is_changed_line(idx),
                Row::Pair(l, r) => l.is_some_and(is_changed_line) || r.is_some_and(is_changed_line),
                Row::Whitespace(_, _) | Row::Hunk { .. } => false,
            };
            if changed && !in_change {
                starts.push(row_idx);
            }
            in_change = changed;
        }
        if starts.is_empty() {
            return;
        }
        let next = (self.active_change as isize + delta).rem_euclid(starts.len() as isize) as usize;
        self.active_change = next;
        let vh = if f32::from(self.viewport_height) > 0. {
            f32::from(self.viewport_height)
        } else {
            f32::from(self.scroll.bounds().size.height).max(240.)
        };
        let row_y = self
            .row_offsets
            .get(starts[next])
            .copied()
            .unwrap_or_else(|| starts[next] as f32 * LINE_HEIGHT);
        let target_y = (row_y - vh * 0.35).max(0.);
        self.scroll.set_offset(gpui::point(px(0.), px(-target_y)));
        cx.notify();
    }

    /// Returns the 1-based new-file line number of the active, visible, or first
    /// changed hunk so hosts jumping from a diff to file preview land directly
    /// on a modification instead of line 1.
    pub fn primary_changed_line(&self) -> Option<usize> {
        let mut groups: Vec<(usize, usize, usize)> = Vec::new();
        let mut index = 0;
        while index < self.lines.len() {
            if self.lines[index].kind == DiffLineKind::Context {
                index += 1;
                continue;
            }
            let start = index;
            while index < self.lines.len() && self.lines[index].kind != DiffLineKind::Context {
                index += 1;
            }
            let end = index;
            let target = self.lines[start..end]
                .iter()
                .find_map(|line| {
                    (line.kind == DiffLineKind::Added)
                        .then_some(line.new_number)
                        .flatten()
                })
                .or_else(|| self.lines[end..].iter().find_map(|line| line.new_number))
                .or_else(|| {
                    self.lines[..start]
                        .iter()
                        .rev()
                        .find_map(|line| line.new_number)
                })
                .unwrap_or(1);
            groups.push((start, end, target));
        }
        if groups.is_empty() {
            return None;
        }
        if self.active_change > 0
            && let Some(&(_, _, target)) = groups.get(self.active_change)
        {
            return Some(target);
        }
        if f32::from(self.scroll.offset().y) < -1.
            && let Some(rows) = self.rows.as_ref()
            && !self.rendered_rows.is_empty()
        {
            let top = (-f32::from(self.scroll.offset().y)).max(0.);
            let first_visible = if self.row_offsets.len() == rows.len() + 1 {
                self.row_offsets
                    .partition_point(|offset| *offset < top)
                    .min(rows.len())
            } else {
                self.rendered_rows.start.min(rows.len())
            };
            let end_visible = self.rendered_rows.end.min(rows.len());
            for row in &rows[first_visible..end_visible] {
                let line_idx = match *row {
                    Row::Line(i) if self.lines[i].kind != DiffLineKind::Context => Some(i),
                    Row::Pair(old, new) => new
                        .filter(|&i| self.lines[i].kind != DiffLineKind::Context)
                        .or_else(|| old.filter(|&i| self.lines[i].kind != DiffLineKind::Context)),
                    _ => None,
                };
                if let Some(i) = line_idx
                    && let Some(&(_, _, target)) =
                        groups.iter().find(|&&(s, e, _)| (s..e).contains(&i))
                {
                    return Some(target);
                }
            }
        }
        Some(groups[0].2)
    }

    fn hunk_count(&self) -> usize {
        if let Some(count) = self.cached_hunk_count {
            return count;
        }
        if let Some(bridge) = self.bridge.as_ref() {
            return bridge.fold_count;
        }
        self.hunks()
            .iter()
            .filter(|row| matches!(row, Row::Hunk { .. }))
            .count()
    }

    pub(super) fn ensure_word_ranges(&mut self, index: usize) -> Option<&[Range<usize>]> {
        let partner = *self.paired_line.get(index)?;
        if partner == NO_PARTNER {
            return None;
        }
        let partner = partner as usize;
        if !self.word_tints.contains_key(&index) {
            let (deleted_idx, added_idx) = match self.lines.get(index)?.kind {
                DiffLineKind::Deleted => (index, partner),
                DiffLineKind::Added => (partner, index),
                DiffLineKind::Context => return None,
            };
            let (deleted_words, added_words) = changed_word_ranges(
                &self.lines.get(deleted_idx)?.text,
                &self.lines.get(added_idx)?.text,
            );
            self.word_tints.insert(deleted_idx, deleted_words);
            self.word_tints.insert(added_idx, added_words);
        }
        self.word_tints.get(&index).map(Vec::as_slice)
    }

    pub(super) fn recompute_word_tints(&mut self) {
        self.selection = None;
        self.measured_width.set(px(0.));
        // A cheap upper bound avoids shaping every line just to size a rail.
        self.line_columns = self
            .lines
            .iter()
            .map(|line| line_visual_columns(&line.text))
            .collect();
        self.max_columns = self.line_columns.iter().copied().max().unwrap_or(0);
        self.base_unified_rows = None;
        self.cached_hunk_count = None;
        self.rows = None;
        self.row_offsets.clear();
        self.bridge = None;
        self.runs.clear();
        self.shaped_lines.clear();
        self.measured_visual_lines.clear();
        self.wrap_width_px = 0;
        self.whitespace_pairs.clear();
        self.word_tints.clear();
        self.totals = self.lines.iter().fold((0, 0), |(adds, dels), line| {
            (
                adds + usize::from(line.kind == DiffLineKind::Added),
                dels + usize::from(line.kind == DiffLineKind::Deleted),
            )
        });
        self.paired_line = vec![NO_PARTNER; self.lines.len()];
        // Record replacement pairs and whitespace-only lines in one pass.
        // Word-level LCS ranges are computed lazily only for visible lines.
        let mut index = 0;
        while index < self.lines.len() {
            if self.lines[index].kind == DiffLineKind::Deleted {
                let deleted_start = index;
                let mut end = index;
                while end < self.lines.len() && self.lines[end].kind == DiffLineKind::Deleted {
                    end += 1;
                }
                let deleted_end = end;
                let added_start = end;
                let mut added_end = added_start;
                while added_end < self.lines.len()
                    && self.lines[added_end].kind == DiffLineKind::Added
                {
                    added_end += 1;
                }
                if added_end > added_start {
                    if deleted_end - deleted_start == 1 && added_end - added_start == 1 {
                        let deleted = deleted_start;
                        let added = added_start;
                        self.paired_line[deleted] = added as u32;
                        self.paired_line[added] = deleted as u32;
                        if is_whitespace_only_change(
                            &self.lines[deleted].text,
                            &self.lines[added].text,
                        ) {
                            self.whitespace_pairs.insert(deleted);
                            self.whitespace_pairs.insert(added);
                        }
                    } else if self.lines.len() >= LARGE_DIFF_LINE_THRESHOLD
                        || (deleted_end - deleted_start) > MAX_ALIGNMENT_BLOCK
                        || (added_end - added_start) > MAX_ALIGNMENT_BLOCK
                    {
                        let pair_count = (deleted_end - deleted_start).min(added_end - added_start);
                        for offset in 0..pair_count {
                            let deleted = deleted_start + offset;
                            let added = added_start + offset;
                            self.paired_line[deleted] = added as u32;
                            self.paired_line[added] = deleted as u32;
                            if is_whitespace_only_change(
                                &self.lines[deleted].text,
                                &self.lines[added].text,
                            ) {
                                self.whitespace_pairs.insert(deleted);
                                self.whitespace_pairs.insert(added);
                            }
                        }
                    } else {
                        let deleted: Vec<_> = (deleted_start..deleted_end).collect();
                        let added: Vec<_> = (added_start..added_end).collect();
                        for (deleted, added) in align_replacements(&deleted, &added, &self.lines) {
                            let (Some(deleted), Some(added)) = (deleted, added) else {
                                continue;
                            };
                            self.paired_line[deleted] = added as u32;
                            self.paired_line[added] = deleted as u32;
                            if is_whitespace_only_change(
                                &self.lines[deleted].text,
                                &self.lines[added].text,
                            ) {
                                self.whitespace_pairs.insert(deleted);
                                self.whitespace_pairs.insert(added);
                            }
                        }
                    }
                }
                index = if added_end > added_start {
                    added_end
                } else {
                    deleted_end
                };
            } else {
                index += 1;
            }
        }
    }

    pub(super) fn ensure_rows(&mut self) -> Rc<Vec<Row>> {
        let effective_side_by_side = self.diff_style == DiffStyle::Split || self.side_by_side;
        if let Some(rows) = &self.rows {
            return rows.clone();
        }
        let hunks = self.hunks_cached();
        let rows = Rc::new(if effective_side_by_side {
            split_rows(hunks, &self.lines)
        } else {
            hunks
        });
        self.rows = Some(rows.clone());
        self.row_offsets.clear();
        rows
    }

    pub(super) fn wrap_width(&self, effective_side_by_side: bool) -> Option<Pixels> {
        if !self.soft_wrap || self.viewport_width <= px(0.) {
            return None;
        }
        let annotation_gutter = if self.line_annotations.is_empty() {
            0.
        } else {
            line_annotations::ANNOTATION_GUTTER_WIDTH
        };
        let width = if self.diff_style == DiffStyle::Bridge {
            (self.viewport_width - px(bridge::BRIDGE_GUTTER_WIDTH)) / 2.
                - px(bridge::BRIDGE_NUMBER_WIDTH + annotation_gutter + 36.)
        } else if effective_side_by_side {
            (self.viewport_width - px(12. + 1.)) / 2. - px(50. + annotation_gutter + 8.)
        } else {
            self.viewport_width - px(12. + 6. + 88. + annotation_gutter + 8.)
        };
        Some(width.max(px(60.)))
    }

    pub(super) fn visual_lines_for(
        &self,
        index: usize,
        advance: Pixels,
        wrap_width: Option<Pixels>,
    ) -> usize {
        let Some(wrap_width) = wrap_width else {
            return 1;
        };
        if let Some(&count) = self.measured_visual_lines.get(&index) {
            return count;
        }
        let columns = self.line_columns.get(index).copied().unwrap_or(0);
        estimate_wrapped_lines(columns, advance, wrap_width)
    }

    pub(super) fn rebuild_row_offsets(&mut self, advance: Pixels, wrap_width: Option<Pixels>) {
        let rows = self.ensure_rows();
        self.row_offsets.clear();
        self.row_offsets.reserve(rows.len() + 1);
        self.row_offsets.push(0.);
        for row in rows.iter() {
            let height = match row {
                Row::Line(i) | Row::Whitespace(_, i) => {
                    self.visual_lines_for(*i, advance, wrap_width) as f32 * LINE_HEIGHT
                }
                Row::Pair(l, r) => {
                    let lh = l.map_or(1, |i| self.visual_lines_for(i, advance, wrap_width));
                    let rh = r.map_or(1, |i| self.visual_lines_for(i, advance, wrap_width));
                    lh.max(rh) as f32 * LINE_HEIGHT
                }
                Row::Hunk { .. } => 46.,
            };
            self.row_offsets
                .push(self.row_offsets.last().copied().unwrap_or(0.) + height);
        }
    }

    pub(super) fn ensure_shaped_line(
        &mut self,
        index: usize,
        display_text: &SharedString,
        runs: &[TextRun],
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> Rc<EditorLine> {
        if let Some(existing) = self.shaped_lines.get(&index) {
            return existing.clone();
        }
        let mut font = window.text_style().font();
        font.family = crate::code_font::family();
        let mut font_runs = runs.to_vec();
        for run in &mut font_runs {
            run.font = font.clone();
        }
        let shaped = Rc::new(EditorLine::shape_wrapped(
            window,
            false,
            display_text.clone(),
            px(13.),
            &font_runs,
            wrap_width,
        ));
        self.shaped_lines.insert(index, shaped.clone());
        shaped
    }

    pub(super) fn line_display_and_runs(
        &mut self,
        index: usize,
        colors: CodeColors,
        diff_colors: DiffColors,
    ) -> (SharedString, Vec<TextRun>) {
        let whitespace_only = self.whitespace_pairs.contains(&index);
        let hidden_whitespace = whitespace_only && self.hide_whitespace;
        let display_text: SharedString = if whitespace_only && !hidden_whitespace {
            visualize_whitespace(&self.lines[index].text)
        } else {
            self.lines[index].text.clone()
        };
        if let Some(runs) = self.runs.get(&index) {
            return (display_text, runs.clone());
        }
        let built = if whitespace_only && !hidden_whitespace {
            dim_runs(&display_text, diff_colors.whitespace_text)
        } else {
            let kind = self.lines[index].kind;
            let (word_bg, needs_words) = if hidden_whitespace {
                (None, false)
            } else {
                match kind {
                    DiffLineKind::Added => (Some(diff_colors.added_word), true),
                    DiffLineKind::Deleted => (Some(diff_colors.deleted_word), true),
                    DiffLineKind::Context => (None, false),
                }
            };
            if needs_words {
                let _ = self.ensure_word_ranges(index);
            }
            let word_ranges = if needs_words {
                self.word_tints.get(&index).map(Vec::as_slice)
            } else {
                None
            };
            line_runs(
                &self.lines[index].text,
                &self.language,
                colors,
                word_ranges,
                word_bg,
            )
        };
        self.runs.insert(index, built.clone());
        (display_text, built)
    }

    pub(super) fn visible_rows(&mut self) -> (Rc<Vec<Row>>, Range<usize>) {
        let rows = self.ensure_rows();
        if self.row_offsets.len() != rows.len() + 1 {
            self.rebuild_row_offsets(px(8.), None);
        }
        let top = (-f32::from(self.scroll.offset().y)).max(0.);
        let height = f32::from(self.scroll.bounds().size.height).max(24. * LINE_HEIGHT);
        let start = self
            .row_offsets
            .partition_point(|offset| *offset < top)
            .saturating_sub(9)
            .min(rows.len());
        let end = (self
            .row_offsets
            .partition_point(|offset| *offset <= top + height)
            + 8)
        .min(rows.len());
        self.rendered_rows = start..end;
        // Bound accumulated syntax runs, word tints, and shaped lines when browsing very large diffs.
        if self.runs.len() > 2048 {
            self.runs.clear();
        }
        if self.shaped_lines.len() > 2048 {
            self.shaped_lines.clear();
        }
        if self.word_tints.len() > 2048 {
            self.word_tints.clear();
        }
        (rows, self.rendered_rows.clone())
    }

    pub(super) fn hunks_cached(&mut self) -> Vec<Row> {
        let base = if let Some(cached) = self.base_unified_rows.as_ref() {
            cached.clone()
        } else {
            let built = if self.lines.len() >= LARGE_DIFF_LINE_THRESHOLD {
                // Fast linear pass: reuse already-detected whitespace pairs without
                // running a second split_rows/alignment round-trip.
                let mut rows = Vec::with_capacity(self.lines.len());
                for (i, line) in self.lines.iter().enumerate() {
                    if self.whitespace_pairs.contains(&i) {
                        if line.kind == DiffLineKind::Deleted {
                            let partner = self.paired_line[i];
                            if partner != NO_PARTNER {
                                rows.push(Row::Whitespace(i, partner as usize));
                            } else {
                                rows.push(Row::Line(i));
                            }
                        }
                        // Skip the paired Added line; already emitted as Row::Whitespace.
                    } else {
                        rows.push(Row::Line(i));
                    }
                }
                Rc::new(rows)
            } else {
                Rc::new(unified_rows(&self.lines))
            };
            self.base_unified_rows = Some(built.clone());
            built
        };
        let (rows, fold_count) = self.fold_hunks(&base);
        self.cached_hunk_count = Some(fold_count);
        rows
    }

    /// Walks the rows, grouping long context runs into collapsible hunks.
    pub(super) fn hunks(&self) -> Vec<Row> {
        if let Some(base) = self.base_unified_rows.as_ref() {
            self.fold_hunks(base).0
        } else {
            let base = unified_rows(&self.lines);
            self.fold_hunks(&base).0
        }
    }

    fn fold_hunks(&self, base_rows: &[Row]) -> (Vec<Row>, usize) {
        let mut rows = Vec::with_capacity(base_rows.len());
        let mut hunk_index = 0usize;
        let mut fold_count = 0usize;
        let mut run: Vec<Row> = Vec::new();
        let flush_run = |rows: &mut Vec<Row>,
                         run: &mut Vec<Row>,
                         hunk_index: &mut usize,
                         fold_count: &mut usize,
                         expanded: &HashMap<usize, HunkExpansion>| {
            if run.len() > CONTEXT_VISIBLE * 2 + 1 {
                rows.extend_from_slice(&run[..CONTEXT_VISIBLE]);
                let total_hidden = run.len() - CONTEXT_VISIBLE * 2;
                let id = *hunk_index;
                *hunk_index += 1;
                let expansion = expanded.get(&id).copied().unwrap_or_default();
                if expansion.all || expansion.top.saturating_add(expansion.bottom) >= total_hidden {
                    rows.extend_from_slice(&run[CONTEXT_VISIBLE..]);
                } else {
                    let start = CONTEXT_VISIBLE + expansion.top;
                    let end = run.len() - CONTEXT_VISIBLE - expansion.bottom;
                    rows.extend_from_slice(&run[CONTEXT_VISIBLE..start]);
                    *fold_count += 1;
                    rows.push(Row::Hunk {
                        id,
                        count: end - start,
                        whitespace_count: run[start..end]
                            .iter()
                            .filter(|row| matches!(row, Row::Whitespace(_, _)))
                            .count(),
                        first: match run[start] {
                            Row::Line(i) | Row::Whitespace(_, i) => i,
                            _ => unreachable!(),
                        },
                    });
                    rows.extend_from_slice(&run[end..]);
                }
            } else {
                rows.extend_from_slice(run);
            }
            run.clear();
        };
        for &row in base_rows {
            let context = match row {
                Row::Line(index) => self.lines[index].kind == DiffLineKind::Context,
                Row::Whitespace(_, _) => self.hide_whitespace,
                _ => false,
            };
            if context {
                run.push(row);
            } else {
                flush_run(
                    &mut rows,
                    &mut run,
                    &mut hunk_index,
                    &mut fold_count,
                    &self.expanded_hunks,
                );
                rows.push(row);
            }
        }
        flush_run(
            &mut rows,
            &mut run,
            &mut hunk_index,
            &mut fold_count,
            &self.expanded_hunks,
        );
        (rows, fold_count)
    }
}
