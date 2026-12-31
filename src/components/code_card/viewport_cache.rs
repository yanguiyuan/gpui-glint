use super::*;

pub(super) type InlineConflictHunk = (usize, usize, usize, String, String);

pub(super) struct ViewportCache {
    pub(super) key: LineCacheKey,
    pub(super) ranges: Vec<Range<usize>>,
    pub(super) line_columns: Vec<usize>,
    pub(super) folds: Option<HashMap<usize, crate::components::json_folding::JsonFold>>,
    pub(super) visible: Vec<usize>,
    pub(super) fold_revision: u64,
    pub(super) row_offsets: Vec<f32>,
    pub(super) measured_visual_lines: HashMap<usize, usize>,
    pub(super) wrap_width_px: u32,
    pub(super) offsets_wrap_px: u32,
    pub(super) offsets_fold_revision: u64,
    pub(super) tokens: Vec<(Range<usize>, TokenKind)>,
    pub(super) inline_conflicts: Option<Rc<Vec<InlineConflictHunk>>>,
    pub(super) lines: HashMap<usize, EditorLine>,
    pub(super) width: Pixels,
}
impl ViewportCache {
    pub(super) fn ensure_inline_conflicts(&mut self, content: &str) -> Rc<Vec<InlineConflictHunk>> {
        if let Some(conflicts) = &self.inline_conflicts {
            return conflicts.clone();
        }
        let parsed = Rc::new(CodeCard::parse_inline_conflicts(content, &self.ranges));
        self.inline_conflicts = Some(parsed.clone());
        parsed
    }

    pub(super) fn conflict_role_for_line(
        conflicts: &[InlineConflictHunk],
        index: usize,
    ) -> Option<(usize, usize, usize, usize, &str, &str)> {
        let pos = conflicts.partition_point(|(_, _, end, _, _)| *end < index);
        conflicts.get(pos).and_then(|(s, m, e, ours, theirs)| {
            (index >= *s && index <= *e)
                .then_some((pos, *s, *m, *e, ours.as_str(), theirs.as_str()))
        })
    }
    pub(super) fn visual_lines_for(&self, index: usize, advance: Pixels, wrap_width: Option<Pixels>) -> usize {
        let Some(wrap_width) = wrap_width else {
            return 1;
        };
        if let Some(&count) = self.measured_visual_lines.get(&index) {
            return count;
        }
        let cols = self.line_columns.get(index).copied().unwrap_or(0);
        estimate_wrapped_lines(cols, advance, wrap_width)
    }

    pub(super) fn rebuild_row_offsets(&mut self, advance: Pixels, wrap_width: Option<Pixels>) {
        self.row_offsets.clear();
        self.row_offsets.reserve(self.visible.len() + 1);
        self.row_offsets.push(0.);
        for &index in &self.visible {
            let h = self.visual_lines_for(index, advance, wrap_width) as f32 * LINE_HEIGHT;
            self.row_offsets
                .push(self.row_offsets.last().copied().unwrap_or(0.) + h);
        }
        self.offsets_wrap_px = wrap_width.map_or(0, |w| f32::from(w).floor() as u32);
        self.offsets_fold_revision = self.fold_revision;
    }

    pub(super) fn sync_wrapped_offsets(
        &mut self,
        content: &str,
        advance: Pixels,
        wrap_width: Option<Pixels>,
    ) {
        let wrap_px = wrap_width.map_or(0, |w| f32::from(w).floor() as u32);
        if self.line_columns.len() != self.ranges.len() {
            self.line_columns = self
                .ranges
                .iter()
                .map(|r| line_visual_columns(&content[r.clone()]))
                .collect();
        }
        if self.wrap_width_px != wrap_px {
            self.wrap_width_px = wrap_px;
            self.lines.clear();
            self.measured_visual_lines.clear();
        }
        if self.offsets_wrap_px != wrap_px
            || self.offsets_fold_revision != self.fold_revision
            || self.row_offsets.len() != self.visible.len() + 1
        {
            self.rebuild_row_offsets(advance, wrap_width);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ensure_line(
        &mut self,
        index: usize,
        content: &str,
        marked_range: Option<&Range<usize>>,
        refs: &[TextReference],
        reference_theme: ThemePreset,
        font: &gpui::Font,
        font_size: Pixels,
        colors: CodeColors,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> EditorLine {
        if let Some(line) = self.lines.get(&index) {
            return line.clone();
        }
        let range = self.ranges[index].clone();
        let start = range.start;
        let runs = token_slice(&self.tokens, range.clone())
            .iter()
            .filter_map(|(token, kind)| {
                let from = token.start.max(range.start);
                let to = token.end.min(range.end);
                (from < to).then(|| TextRun {
                    letter_spacing: None,
                    len: to - from,
                    font: font.clone(),
                    color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                    background_color: None,
                    underline: marked_range
                        .filter(|marked| marked.start < to && marked.end > from)
                        .map(|_| UnderlineStyle {
                            color: Some(gpui::rgb_to_hsla(rgb(colors.text))),
                            thickness: px(1.),
                            wavy: false,
                        }),
                    strikethrough: None,
                })
            })
            .collect::<Vec<_>>();
        let runs = reference_runs(runs, start, refs, reference_theme);
        let shaped = EditorLine::shape_wrapped(
            window,
            false,
            content[range].to_owned().into(),
            font_size,
            &runs,
            wrap_width,
        );
        self.lines.insert(index, shaped.clone());
        shaped
    }
}
pub(super) fn token_slice(
    tokens: &[(Range<usize>, TokenKind)],
    range: Range<usize>,
) -> &[(Range<usize>, TokenKind)] {
    let from = tokens.partition_point(|(token, _)| token.end <= range.start);
    let to = tokens.partition_point(|(token, _)| token.start < range.end);
    &tokens[from..to.max(from)]
}
pub(super) struct LineCache {
    pub(super) key: LineCacheKey,
    pub(super) lines: Rc<Vec<(usize, EditorLine)>>,
    pub(super) width: Pixels,
}

/// Overlay reference colors without losing syntax runs, IME underlines, or UTF-8 offsets.
pub(super) fn reference_runs(
    runs: Vec<TextRun>,
    start: usize,
    refs: &[TextReference],
    theme: ThemePreset,
) -> Vec<TextRun> {
    if refs.is_empty() {
        return runs;
    }
    let mut result = Vec::new();
    let mut offset = start;
    for run in runs {
        let end = offset + run.len;
        let mut boundaries = vec![offset, end];
        for reference in refs {
            if reference.range.start < end && reference.range.end > offset {
                boundaries.push(reference.range.start.max(offset));
                boundaries.push(reference.range.end.min(end));
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        for pair in boundaries.windows(2) {
            let mut part = run.clone();
            part.len = pair[1] - pair[0];
            if let Some(reference) = refs.iter().find(|r| r.range.contains(&pair[0])) {
                let (foreground, background) = reference_colors(theme, reference.value.is_err());
                part.color = gpui::rgb_to_hsla(rgb(foreground));
                part.background_color = Some(gpui::rgb_to_hsla(rgb(background)));
            }
            result.push(part);
        }
        offset = end;
    }
    result
}
