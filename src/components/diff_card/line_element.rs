use super::*;

/// Builds paint runs for one diff row: syntax colors underneath, word-level
/// background tints on top. Runs are contiguous and cover the whole text.
pub(super) fn line_runs(
    text: &str,
    language: &str,
    colors: CodeColors,
    word_ranges: Option<&[Range<usize>]>,
    word_bg: Option<u32>,
) -> Vec<TextRun> {
    let syntax = crate::components::code_card::highlight_runs(text, language, colors);
    let mut boundaries: Vec<usize> = syntax
        .iter()
        .flat_map(|(range, _)| [range.start, range.end])
        .collect();
    if let Some(words) = word_ranges {
        boundaries.extend(words.iter().flat_map(|range| [range.start, range.end]));
    }
    boundaries.push(0);
    boundaries.push(text.len());
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut syntax_index = 0;
    let mut word_index = 0;
    let words = word_ranges.unwrap_or_default();
    let mut runs: Vec<TextRun> = boundaries
        .windows(2)
        .map(|pair| {
            let start = pair[0];
            while syntax_index < syntax.len() && syntax[syntax_index].0.end <= start {
                syntax_index += 1;
            }
            while word_index < words.len() && words[word_index].end <= start {
                word_index += 1;
            }
            let color = syntax
                .get(syntax_index)
                .filter(|(range, _)| range.start <= start && start < range.end)
                .map(|(_, color)| *color)
                .unwrap_or(colors.text);
            let tinted = word_bg.is_some()
                && words
                    .get(word_index)
                    .is_some_and(|range| range.start <= start && start < range.end);
            TextRun {
                letter_spacing: None,
                len: pair[1] - start,
                font: window_font(),
                color: gpui::rgb_to_hsla(rgb(color)),
                background_color: tinted.then(|| gpui::rgb_to_hsla(rgb(word_bg.unwrap()))),
                underline: None,
                strikethrough: None,
            }
        })
        .collect();
    if runs.is_empty() {
        runs.push(TextRun {
            letter_spacing: None,
            len: 0,
            font: window_font(),
            color: gpui::rgb_to_hsla(rgb(colors.text)),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    runs
}

/// True when two replaced lines differ only in whitespace: the non-whitespace
/// token sequence is identical but the raw text is not. Used to de-emphasize
/// formatting churn such as realigned `=` columns.
pub(super) fn is_whitespace_only_change(old: &str, new: &str) -> bool {
    if old == new {
        return false;
    }
    if old.is_ascii() && new.is_ascii() {
        let mut a = old.as_bytes().split(|b| b.is_ascii_whitespace()).filter(|s| !s.is_empty());
        let mut b = new.as_bytes().split(|b| b.is_ascii_whitespace()).filter(|s| !s.is_empty());
        loop {
            match (a.next(), b.next()) {
                (Some(x), Some(y)) if x == y => continue,
                (None, None) => return true,
                _ => return false,
            }
        }
    }
    old.split_whitespace().eq(new.split_whitespace())
}

/// Makes whitespace visible on de-emphasized rows so the exact spacing change
/// can be spotted at a glance: spaces render as `·`, tabs as `→`.
pub(super) fn visualize_whitespace(text: &str) -> SharedString {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            ' ' => out.push('·'),
            '\t' => out.push('→'),
            other if other.is_whitespace() => out.push('·'),
            other => out.push(other),
        }
    }
    out.into()
}

/// One muted run covering the whole (already visualized) line; de-emphasized
/// rows deliberately skip syntax and word coloring.
pub(super) fn dim_runs(text: &str, color: u32) -> Vec<TextRun> {
    vec![TextRun {
        letter_spacing: None,
        len: text.len(),
        font: window_font(),
        color: gpui::rgb_to_hsla(rgb(color)),
        background_color: None,
        underline: None,
        strikethrough: None,
    }]
}

// The selected code font is inherited from the card root at paint time.
pub(super) fn window_font() -> gpui::Font {
    gpui::font(".SystemUIFont")
}

pub(super) fn hit_diff_text(
    hits: &DiffTextHits,
    position: Point<Pixels>,
    old_column: Option<bool>,
) -> Option<(bool, DiffCursor, SharedString)> {
    let hits = hits.borrow();
    let (&(row, old), hit) = hits
        .iter()
        .filter(|((_, old), hit)| {
            old_column.map_or_else(|| hit.bounds.contains(&position), |column| *old == column)
        })
        .min_by(|(_, first), (_, second)| {
            let distance = |hit: &DiffTextHit| {
                if position.y < hit.bounds.top() {
                    f32::from(hit.bounds.top() - position.y)
                } else if position.y > hit.bounds.bottom() {
                    f32::from(position.y - hit.bounds.bottom())
                } else {
                    0.
                }
            };
            distance(first).total_cmp(&distance(second))
        })?;
    let offset = hit.shape.closest_index_for_position(
        gpui::point(position.x - hit.origin_x, position.y - hit.bounds.top()),
        px(LINE_HEIGHT),
    );
    Some((
        old,
        (row, offset_in(&hit.display, &hit.source, offset)),
        hit.source.clone(),
    ))
}

pub(super) struct DiffLineSelection {
    pub(super) hits: DiffTextHits,
    pub(super) key: (usize, bool),
    pub(super) source: SharedString,
    pub(super) range: Option<Range<usize>>,
    pub(super) color: u32,
}

/// Paints one highlighted code line, including per-run background tints.
pub(super) struct DiffLineElement {
    pub(super) selection: Option<DiffLineSelection>,
    pub(super) text: SharedString,
    pub(super) runs: Vec<TextRun>,
    pub(super) shaped: Option<Rc<EditorLine>>,
    pub(super) horizontal: Option<ScrollHandle>,
    pub(super) measurement: Option<(Rc<std::cell::Cell<Pixels>>, gpui::EntityId)>,
}

pub(super) struct DiffLinePrepaint {
    pub(super) line: Option<Rc<EditorLine>>,
}

impl IntoElement for DiffLineElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for DiffLineElement {
    type RequestLayoutState = ();
    type PrepaintState = DiffLinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.height = self
            .shaped
            .as_ref()
            .map_or(px(LINE_HEIGHT), |line| line.wrapped_height(px(LINE_HEIGHT)))
            .into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let line = if let Some(line) = self.shaped.clone() {
            line
        } else {
            let style = window.text_style();
            let mut runs = self.runs.clone();
            for run in &mut runs {
                run.font = style.font();
            }
            Rc::new(EditorLine::shape(
                window,
                false,
                self.text.clone(),
                style.font_size.to_pixels(window.rem_size()),
                &runs,
                None,
            ))
        };
        if let Some((hint, owner)) = &self.measurement {
            let width = line.x_for_index(line.len());
            if width > hint.get() {
                hint.set(width);
                let owner = *owner;
                cx.defer(move |cx| cx.notify(owner));
            }
        }
        DiffLinePrepaint { line: Some(line) }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = prepaint.line.take() {
            let origin = gpui::point(
                bounds.origin.x
                    + self
                        .horizontal
                        .as_ref()
                        .map_or(px(0.), |scroll| scroll.offset().x),
                bounds.origin.y,
            );
            line.paint_background(origin, px(LINE_HEIGHT), window, cx);
            if let Some(selection) = &self.selection {
                selection.hits.borrow_mut().insert(
                    selection.key,
                    DiffTextHit {
                        bounds,
                        origin_x: origin.x,
                        shape: line.clone(),
                        display: self.text.clone(),
                        source: selection.source.clone(),
                    },
                );
                if let Some(range) = &selection.range {
                    let start = offset_in(&selection.source, &self.text, range.start);
                    let end = offset_in(&selection.source, &self.text, range.end);
                    for rect in line.selection_rects(start..end, origin, px(LINE_HEIGHT), false) {
                        window.paint_quad(gpui::fill(rect, rgb(selection.color)));
                    }
                }
            }
            line.paint(origin, px(LINE_HEIGHT), window, cx);
        }
    }
}
