use super::*;

// Use shape_text for rich runs: shape_line merges adjacent fonts with identical decorations.
pub(crate) fn line_visual_columns(text: &str) -> usize {
    text.chars().fold(0, |column, ch| {
        column
            + if ch == '\t' {
                4 - column % 4
            } else if ch.is_ascii() {
                1
            } else {
                2
            }
    })
}

pub(crate) fn estimate_wrapped_lines(columns: usize, advance: Pixels, wrap_width: Pixels) -> usize {
    if columns == 0 || wrap_width <= px(0.) || advance <= px(0.) {
        1
    } else {
        ((columns as f32 * f32::from(advance)) / f32::from(wrap_width))
            .ceil()
            .max(1.) as usize
    }
}

#[derive(Clone)]
pub(super) enum EditorLineShape {
    Plain(ShapedLine),
    Rich(std::sync::Arc<gpui::WrappedLine>),
}
#[derive(Clone)]
pub(crate) struct EditorLine {
    shape: EditorLineShape,
    source_len: usize,
    tabs: Vec<(usize, Range<usize>)>,
}
impl std::ops::Deref for EditorLine {
    type Target = gpui::LineLayout;
    fn deref(&self) -> &Self::Target {
        match &self.shape {
            EditorLineShape::Plain(line) => line,
            EditorLineShape::Rich(line) => &line.unwrapped_layout,
        }
    }
}
impl EditorLine {
    pub(crate) fn shape(
        window: &Window,
        rich: bool,
        text: SharedString,
        size: Pixels,
        runs: &[TextRun],
        _: Option<usize>,
    ) -> Self {
        Self::shape_wrapped(window, rich, text, size, runs, None)
    }

    pub(crate) fn shape_wrapped(
        window: &Window,
        rich: bool,
        text: SharedString,
        size: Pixels,
        runs: &[TextRun],
        wrap_width: Option<Pixels>,
    ) -> Self {
        let source_len = text.len();
        let mut tabs = Vec::new();
        let mut display_runs = Vec::new();
        let text = if text.contains('\t') {
            const TAB_WIDTH: usize = 4;
            let mut expanded = String::with_capacity(text.len());
            let mut column = 0;
            for (index, ch) in text.char_indices() {
                if ch == '\t' {
                    let count = TAB_WIDTH - column % TAB_WIDTH;
                    let start = expanded.len();
                    expanded.extend(std::iter::repeat_n(' ', count));
                    tabs.push((index, start..expanded.len()));
                    column += count;
                } else {
                    expanded.push(ch);
                    column += 1;
                }
            }
            let mut offset = 0;
            for run in runs {
                let start = Self::display_index(&tabs, offset);
                offset += run.len;
                let mut display_run = run.clone();
                display_run.len = Self::display_index(&tabs, offset) - start;
                display_runs.push(display_run);
            }
            expanded.into()
        } else {
            text
        };
        let runs = if tabs.is_empty() { runs } else { &display_runs };
        let shape = if (rich || wrap_width.is_some()) && !text.is_empty() {
            match window
                .text_system()
                .shape_text(text.clone(), size, runs, wrap_width, None)
            {
                Ok(mut lines) if !lines.is_empty() => {
                    EditorLineShape::Rich(std::sync::Arc::new(lines.remove(0)))
                }
                _ => EditorLineShape::Plain(window.text_system().shape_line(text, size, runs, None)),
            }
        } else {
            EditorLineShape::Plain(window.text_system().shape_line(text, size, runs, None))
        };
        Self {
            shape,
            source_len,
            tabs,
        }
    }
    pub(crate) fn display_index(tabs: &[(usize, Range<usize>)], index: usize) -> usize {
        let previous = tabs.partition_point(|(source, _)| *source < index);
        if previous == 0 {
            index
        } else {
            let (source, display) = &tabs[previous - 1];
            index + (display.end - source - 1)
        }
    }
    pub(crate) fn len(&self) -> usize {
        self.source_len
    }
    pub(crate) fn visual_lines(&self) -> usize {
        match &self.shape {
            EditorLineShape::Plain(_) => 1,
            EditorLineShape::Rich(line) => line.wrap_boundaries.len() + 1,
        }
    }
    pub(crate) fn wrapped_height(&self, line_height: Pixels) -> Pixels {
        line_height * self.visual_lines() as f32
    }
    pub(crate) fn x_for_index(&self, index: usize) -> Pixels {
        gpui::LineLayout::x_for_index(self, Self::display_index(&self.tabs, index))
    }
    pub(crate) fn position_for_index(
        &self,
        index: usize,
        line_height: Pixels,
    ) -> gpui::Point<Pixels> {
        let display = Self::display_index(&self.tabs, index.min(self.source_len));
        match &self.shape {
            EditorLineShape::Plain(line) => point(line.x_for_index(display), px(0.)),
            EditorLineShape::Rich(line) => line.position_for_index(display, line_height).unwrap_or_else(
                || point(px(0.), line_height * line.wrap_boundaries.len() as f32),
            ),
        }
    }
    pub(crate) fn source_index_from_display(&self, index: usize, unwrapped_x: Pixels) -> usize {
        let previous = self
            .tabs
            .partition_point(|(_, display)| display.start <= index);
        if previous == 0 {
            return index;
        }
        let (source, display) = &self.tabs[previous - 1];
        if index < display.end {
            let midpoint = (self.x_for_index(*source) + self.x_for_index(source + 1)) / 2.;
            return source + usize::from(unwrapped_x >= midpoint);
        }
        index - (display.end - source - 1)
    }
    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        let index = gpui::LineLayout::closest_index_for_x(self, x);
        self.source_index_from_display(index, x)
    }
    pub(crate) fn closest_index_for_position(
        &self,
        position: gpui::Point<Pixels>,
        line_height: Pixels,
    ) -> usize {
        match &self.shape {
            EditorLineShape::Plain(_) => self.closest_index_for_x(position.x),
            EditorLineShape::Rich(line) => {
                if line.wrap_boundaries.is_empty() {
                    return self.closest_index_for_x(position.x);
                }
                let max_y = line_height * line.wrap_boundaries.len() as f32 + line_height * 0.5;
                let clamped_y = position.y.clamp(px(0.), max_y);
                let display_idx = match line
                    .closest_index_for_position(point(position.x, clamped_y), line_height)
                {
                    Ok(i) | Err(i) => i,
                };
                let row_ix = ((clamped_y / line_height) as usize).min(line.wrap_boundaries.len());
                let row_start_x = if row_ix == 0 {
                    px(0.)
                } else {
                    let b = &line.wrap_boundaries[row_ix - 1];
                    line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix]
                        .position
                        .x
                };
                self.source_index_from_display(display_idx, position.x + row_start_x)
            }
        }
    }
    pub(crate) fn selection_rects(
        &self,
        range: Range<usize>,
        origin: gpui::Point<Pixels>,
        line_height: Pixels,
        extend_eol: bool,
    ) -> Vec<Bounds<Pixels>> {
        let clamped_start = range.start.min(self.source_len);
        let clamped_end = range.end.min(self.source_len).max(clamped_start);
        if clamped_start == clamped_end && !extend_eol {
            return Vec::new();
        }
        let disp_start = Self::display_index(&self.tabs, clamped_start);
        let disp_end = Self::display_index(&self.tabs, clamped_end);
        match &self.shape {
            EditorLineShape::Rich(line) if !line.wrap_boundaries.is_empty() => {
                let mut rects = Vec::new();
                let last_row = line.wrap_boundaries.len();
                let mut row_start = 0usize;
                for row in 0..=last_row {
                    let row_end = if row < last_row {
                        let b = &line.wrap_boundaries[row];
                        line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index
                    } else {
                        line.len()
                    };
                    let row_start_x = line.unwrapped_layout.x_for_index(row_start);
                    let touches_content = disp_start < disp_end
                        && disp_end > row_start
                        && disp_start < row_end;
                    let touches_eol = extend_eol && row == last_row;
                    if touches_content || touches_eol {
                        let seg_start = if touches_content {
                            disp_start.max(row_start)
                        } else {
                            disp_start.clamp(row_start, row_end)
                        };
                        let seg_end = disp_end.clamp(row_start, row_end);
                        let left = (line.unwrapped_layout.x_for_index(seg_start) - row_start_x)
                            .max(px(0.));
                        let mut right = (line.unwrapped_layout.x_for_index(seg_end) - row_start_x)
                            .max(left);
                        if extend_eol && row == last_row && disp_end >= row_end {
                            right = (line.unwrapped_layout.x_for_index(row_end) - row_start_x)
                                + px(8.);
                        }
                        if right > left {
                            rects.push(Bounds::new(
                                point(origin.x + left, origin.y + line_height * row as f32),
                                size(right - left, line_height),
                            ));
                        }
                    }
                    row_start = row_end;
                }
                rects
            }
            _ => {
                let left = gpui::LineLayout::x_for_index(self, disp_start);
                let right = if extend_eol {
                    self.width + px(8.)
                } else {
                    gpui::LineLayout::x_for_index(self, disp_end)
                };
                if right > left {
                    vec![Bounds::new(origin + point(left, px(0.)), size(right - left, line_height))]
                } else {
                    Vec::new()
                }
            }
        }
    }
    pub(crate) fn paint(
        &self,
        origin: gpui::Point<Pixels>,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        match &self.shape {
            EditorLineShape::Plain(l) => {
                l.paint(origin, height, gpui::TextAlign::Left, None, window, cx)
            }
            EditorLineShape::Rich(l) => {
                l.paint(origin, height, gpui::TextAlign::default(), None, window, cx)
            }
        }
        .unwrap();
    }
    pub(crate) fn paint_background(
        &self,
        origin: gpui::Point<Pixels>,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        match &self.shape {
            EditorLineShape::Plain(l) => {
                l.paint_background(origin, height, gpui::TextAlign::Left, None, window, cx)
            }
            EditorLineShape::Rich(l) => {
                l.paint_background(origin, height, gpui::TextAlign::default(), None, window, cx)
            }
        }
        .unwrap();
    }
}

pub(crate) fn overlapping_ranges(sorted: &[Range<usize>], start: usize, end: usize) -> Vec<Range<usize>> {
    if sorted.is_empty() || start >= end {
        return Vec::new();
    }
    let first = sorted.partition_point(|hit| hit.end <= start);
    sorted[first..]
        .iter()
        .take_while(|hit| hit.start < end)
        .filter_map(|hit| {
            let from = hit.start.max(start);
            let to = hit.end.min(end);
            (from < to).then_some(from..to)
        })
        .collect()
}

pub(super) struct CodeLine {
    pub(super) search_matches: Vec<Range<usize>>,
    pub(super) occurrence_matches: Vec<Range<usize>>,
    pub(super) input: Entity<CodeCard>,
    pub(super) start: usize,
    pub(super) line: EditorLine,
    pub(super) width: Pixels,
    pub(super) line_height: Pixels,
}

/// A glyph-sized icon drawn over the spaces reserved before an inline link.
#[cfg(feature = "markdown")]
#[cfg(feature = "markdown")]
enum LinkGlyph {
    Svg {
        icon: crate::components::Icon,
        color: gpui::Hsla,
    },
    Image(std::sync::Arc<gpui::RenderImage>),
}

#[cfg(feature = "markdown")]
pub(super) struct LinkIcon {
    bounds: Bounds<Pixels>,
    glyph: LinkGlyph,
}

#[cfg(feature = "markdown")]
pub(crate) fn file_link_icon(url: &str) -> crate::components::Icon {
    let mut path = url.rsplit_once("#L").map_or(url, |(path, _)| path);
    for _ in 0..2 {
        let Some((prefix, number)) = path.rsplit_once(':') else {
            break;
        };
        if number
            .split('-')
            .next()
            .unwrap_or_default()
            .parse::<usize>()
            .is_err()
        {
            break;
        }
        path = prefix;
    }
    if path.ends_with('/') {
        crate::components::Icon::Folder
    } else {
        crate::components::Icon::for_file_name(path)
    }
}

/// Size of the link glyph inside its reserved slot. It follows the body font
/// size instead of the slot width, so a heading does not inflate the icon, and
/// it is inset so the glyph never touches the surrounding text.
#[cfg(feature = "markdown")]
pub(crate) fn link_icon_size(font_size: Pixels, slot: Pixels) -> Pixels {
    (font_size * 0.76)
        .min(px(14.))
        .min(slot - px(4.))
        .max(px(0.))
}

/// Size of an inline website favicon inside its wider reserved slot, matching
/// body text height for crisp rounded-square legibility.
#[cfg(feature = "markdown")]
pub(crate) fn web_link_icon_size(font_size: Pixels, slot: Pixels) -> Pixels {
    (font_size * 1.0)
        .min(px(15.))
        .min(slot - px(2.))
        .max(px(0.))
}

/// Bounds of an inline website favicon drawn inside the reserved slot before a
/// web link. Mirrors [`link_icon_bounds`] with body-height sizing.
#[cfg(feature = "markdown")]
pub(crate) fn web_link_icon_bounds(
    line: &EditorLine,
    offset: usize,
    slot: usize,
    origin: gpui::Point<Pixels>,
    line_height: Pixels,
) -> Option<Bounds<Pixels>> {
    let reserved = slot.min(offset);
    let left = line.x_for_index(offset - reserved);
    let right = line.x_for_index(offset);
    if right <= left {
        return None;
    }
    let band = right - left;
    let size = web_link_icon_size(line.font_size, band);
    if size <= px(0.) {
        return None;
    }
    let baseline = origin.y + (line_height - line.ascent - line.descent) / 2. + line.ascent;
    let center_y = baseline - line.font_size * 0.34;
    Some(Bounds::new(
        point(origin.x + left + (band - size) / 2., center_y - size / 2.),
        gpui::size(size, size),
    ))
}

/// Bounds of the link glyph drawn inside the slot reserved before a link.
/// `offset` is the link start measured from the beginning of `line`, and
/// `slot` is the number of spaces reserved for the glyph, so the same geometry
/// drives painting and hit testing.
#[cfg(feature = "markdown")]
pub(crate) fn link_icon_bounds(
    line: &EditorLine,
    offset: usize,
    slot: usize,
    origin: gpui::Point<Pixels>,
    line_height: Pixels,
) -> Option<Bounds<Pixels>> {
    let reserved = slot.min(offset);
    let left = line.x_for_index(offset - reserved);
    let right = line.x_for_index(offset);
    if right <= left {
        return None;
    }
    let band = right - left;
    let size = link_icon_size(line.font_size, band);
    if size <= px(0.) {
        return None;
    }
    // Center the glyph on the text's visual middle: the baseline minus roughly
    // a quarter em. Centering on the line box instead drifts with extra leading
    // and with heading sizes.
    let baseline = origin.y + (line_height - line.ascent - line.descent) / 2. + line.ascent;
    let center_y = baseline - line.font_size * 0.32;
    Some(Bounds::new(
        point(origin.x + left + (band - size) / 2., center_y - size / 2.),
        gpui::size(size, size),
    ))
}

/// Absolute destination for a link tooltip. Web URLs stay readable as-is;
/// relative paths are joined to the project root and keep their line anchor.
#[cfg(feature = "markdown")]
pub(crate) fn link_tooltip_label(
    url: &str,
    root: Option<&std::path::Path>,
    fallback_roots: &[std::path::PathBuf],
) -> String {
    let web = (url.contains("://") && !url.starts_with("file://"))
        || url.starts_with("mailto:")
        || url.starts_with('#');
    if web {
        return url.to_owned();
    }
    let (path, anchor) = match url.rsplit_once("#L") {
        Some((path, anchor)) => (path, Some(anchor)),
        None => (url, None),
    };
    let path = match crate::paths::strip_file_uri(path) {
        Some(stripped) => stripped,
        None => crate::paths::normalize_path_str(path),
    };
    let format_target = |target: &std::path::Path| {
        let mut display = crate::paths::display_path(target);
        let bytes = display.as_bytes();
        if (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\')
            || display.starts_with(r"\\")
        {
            display = display.replace('/', "\\");
        }
        match anchor {
            Some(anchor) => format!("{display}（第 {anchor} 行）"),
            None => display,
        }
    };
    let bytes = path.as_bytes();
    let is_windows_abs = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/'))
        || path.starts_with(r"\\");
    if is_windows_abs || std::path::Path::new(path.as_ref()).is_absolute() {
        return format_target(std::path::Path::new(path.as_ref()));
    }
    match root {
        Some(root) => format_target(&crate::paths::resolve_relative_link(
            std::path::Path::new(path.as_ref()),
            root,
            fallback_roots,
        )),
        None => url.to_owned(),
    }
}

pub(super) struct LinePaint {
    inline_code_backgrounds: Vec<gpui::PaintQuad>,
    #[cfg(feature = "markdown")]
    link_icons: Vec<LinkIcon>,
    #[cfg(feature = "markdown")]
    file_link_underlines: Vec<gpui::PaintQuad>,
    occurrence_highlights: Vec<gpui::PaintQuad>,
    bracket_highlights: Vec<gpui::PaintQuad>,
    search_highlights: Vec<gpui::PaintQuad>,
    cursor: Option<gpui::PaintQuad>,
    extra_cursors: Vec<gpui::PaintQuad>,
    selection: Vec<gpui::PaintQuad>,
    underline: Vec<gpui::PaintQuad>,
    diagnostic_underlines: Vec<gpui::PaintQuad>,
}

impl IntoElement for CodeLine {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for CodeLine {
    type RequestLayoutState = ();
    type PrepaintState = LinePaint;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = self.width.into();
        style.size.height = self.line.wrapped_height(self.line_height).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> LinePaint {
        let input = self.input.read(cx);
        let focused = input.focus_handle.is_focused(window);
        let end = self.start + self.line.len();
        let selected = input
            .document_selection
            .as_ref()
            .unwrap_or(&input.selected_range);
        let selection_start = selected.start.max(self.start);
        let selection_end = selected.end.min(end);
        let theme = input.effective_theme(cx);
        let dark = theme.is_dark();
        let colors = CodeColors::for_theme(theme);
        #[cfg(feature = "markdown")]
        let inline_code_backgrounds = input
            .rich
            .as_ref()
            .map(|rich| {
                rich.code_ranges(self.start..end)
                    .into_iter()
                    .map(|range| {
                        let left = bounds.left() + self.line.x_for_index(range.start - self.start)
                            - px(3.);
                        let right =
                            bounds.left() + self.line.x_for_index(range.end - self.start) + px(3.);
                        fill(
                            Bounds::from_corners(
                                point(left, bounds.top() + px(2.)),
                                point(right, bounds.bottom() - px(2.)),
                            ),
                            rgb(colors.head),
                        )
                        .corner_radii(px(8.))
                    })
                    .collect()
            })
            .unwrap_or_default();
        #[cfg(not(feature = "markdown"))]
        let inline_code_backgrounds = Vec::new();
        let mut selection: Vec<gpui::PaintQuad> = if (focused || input.document_selection.is_some())
            && !selected.is_empty()
            && selection_start <= end
            && selection_end >= self.start
        {
            self.line
                .selection_rects(
                    selection_start - self.start..selection_end - self.start,
                    bounds.origin,
                    self.line_height,
                    selected.end > end,
                )
                .into_iter()
                .map(|rect| fill(rect, rgb(colors.selection)))
                .collect()
        } else {
            Vec::new()
        };
        let mut extra_cursors = Vec::new();
        if focused && input.document_selection.is_none() && !input.extra_selections.is_empty() {
            for extra in &input.extra_selections {
                if !extra.is_empty() {
                    let s = extra.start.max(self.start);
                    let e = extra.end.min(end);
                    if s < e {
                        selection.extend(
                            self.line
                                .selection_rects(
                                    s - self.start..e - self.start,
                                    bounds.origin,
                                    self.line_height,
                                    extra.end > end,
                                )
                                .into_iter()
                                .map(|rect| fill(rect, rgb(colors.selection))),
                        );
                    }
                } else if !input.read_only && extra.start >= self.start && extra.start <= end {
                    let pos = self
                        .line
                        .position_for_index(extra.start - self.start, self.line_height);
                    let caret_color = gpui::rgb_to_hsla(rgb(theme.tokens().accent));
                    extra_cursors.push(gpui::quad(
                        Bounds::new(
                            point(bounds.left() + pos.x, bounds.top() + pos.y + px(1.)),
                            size(px(2.), (self.line_height - px(2.)).max(px(10.))),
                        ),
                        px(1.),
                        caret_color,
                        px(0.),
                        gpui::transparent_black(),
                        Default::default(),
                    ));
                }
            }
        }
        let mut bracket_highlights = Vec::new();
        if focused
            && !input.prose
            && active_editor_settings(cx).match_brackets
            && input.document_selection.is_none()
            && input.selected_range.is_empty()
            && let Some((left_b, right_b)) =
                find_matching_bracket(&input.content, input.cursor_offset())
        {
            let bracket_fill = rgba(if dark { 0x38bdf833 } else { 0x0284c722 });
            let bracket_border = rgba(if dark { 0x38bdf888 } else { 0x0284c777 });
            for pos in [left_b, right_b] {
                if pos >= self.start && pos < end {
                    for rect in self.line.selection_rects(
                        pos - self.start..(pos + 1 - self.start),
                        bounds.origin,
                        self.line_height,
                        false,
                    ) {
                        bracket_highlights.push(gpui::quad(
                            rect,
                            px(2.),
                            bracket_fill,
                            px(1.),
                            bracket_border,
                            Default::default(),
                        ));
                    }
                }
            }
        }
        #[cfg(feature = "markdown")]
        let mut link_icons = Vec::new();
        #[cfg(feature = "markdown")]
        let mut pending_web_icons: Vec<(Bounds<Pixels>, String)> = Vec::new();
        #[cfg(feature = "markdown")]
        let mut file_link_underlines = Vec::new();
        #[cfg(feature = "markdown")]
        if let Some(rich) = &input.rich {
            let baseline = bounds.top()
                + (self.line_height - self.line.ascent - self.line.descent) / 2.
                + self.line.ascent;
            let underline_y = baseline + self.line.descent * 0.618;
            let file_color = gpui::rgb_to_hsla(rgb(file_link_color(dark)));
            for (range, url) in rich.file_links() {
                let start = range.start.max(self.start);
                let stop = range.end.min(end);
                if start >= stop {
                    continue;
                }
                let left = bounds.left() + self.line.x_for_index(start - self.start);
                let right = bounds.left() + self.line.x_for_index(stop - self.start);
                file_link_underlines.push(gpui::quad(
                    Bounds::new(point(left, underline_y), size(right - left, px(1.))),
                    px(0.),
                    gpui::transparent_black(),
                    gpui::Edges {
                        top: px(1.),
                        ..Default::default()
                    },
                    rgb(file_link_color(dark)),
                    gpui::BorderStyle::Dashed,
                ));
                if start == range.start
                    && let Some(bounds) = link_icon_bounds(
                        &self.line,
                        start - self.start,
                        rich.icon_slot(start),
                        bounds.origin,
                        self.line_height,
                    )
                {
                    link_icons.push(LinkIcon {
                        bounds,
                        glyph: LinkGlyph::Svg {
                            icon: file_link_icon(url),
                            color: file_color,
                        },
                    });
                }
            }
            if rich.has_web_link_icons() {
                for (range, url) in rich.web_links() {
                    if range.start < self.start || range.start >= end {
                        continue;
                    }
                    if let Some(bounds) = web_link_icon_bounds(
                        &self.line,
                        range.start - self.start,
                        rich.icon_slot(range.start),
                        bounds.origin,
                        self.line_height,
                    ) {
                        pending_web_icons.push((bounds, url.to_owned()));
                    }
                }
            }
        }
        if !focused && self.start == 0 && input.shared_caret.is_none() {
            input.caret_motion.borrow_mut().reset();
        }
        let cursor = (focused
            && input.document_selection.is_none()
            && !input.read_only
            && input.selected_range.is_empty()
            && input.cursor_offset() >= self.start
            && input.cursor_offset() <= end)
            .then(|| {
                let pos = self
                    .line
                    .position_for_index(input.cursor_offset() - self.start, self.line_height);
                let target = Bounds::new(
                    point(bounds.left() + pos.x, bounds.top() + pos.y + px(1.)),
                    size(px(2.), (self.line_height - px(2.)).max(px(10.))),
                );
                let key = super::CaretKey {
                    entity_id: self.input.entity_id(),
                    offset: input.cursor_offset(),
                    revision: input.layout_revision,
                };
                let now = cx.background_executor().now();
                let reduce_motion = cx.reduce_motion();
                let (visual, alpha, needs_frame) = match &input.shared_caret {
                    Some(shared) => {
                        shared
                            .borrow_mut()
                            .resolve(key, target, now, reduce_motion)
                    }
                    None => {
                        input
                            .caret_motion
                            .borrow_mut()
                            .resolve(key, target, now, reduce_motion)
                    }
                };
                if needs_frame {
                    window.request_animation_frame();
                }
                let mut color = gpui::rgb_to_hsla(rgb(theme.tokens().accent));
                color.alpha *= alpha;
                gpui::quad(
                    visual,
                    px(1.),
                    color,
                    px(0.),
                    gpui::transparent_black(),
                    Default::default(),
                )
            });
        let external = input.source_highlight.as_ref().and_then(|range| {
            let start = range.start.max(self.start);
            let end = range.end.min(end);
            (start < end).then_some(start..end)
        });
        let occurrence_fill = rgba(if dark { 0x60a5fa2e } else { 0x4c8bf522 });
        let occurrence_border = rgba(if dark { 0x60a5fa5e } else { 0x4c8bf54e });
        let occurrence_highlights = self
            .occurrence_matches
            .iter()
            .flat_map(|hit| {
                self.line
                    .selection_rects(
                        hit.start - self.start..hit.end - self.start,
                        bounds.origin,
                        self.line_height,
                        false,
                    )
                    .into_iter()
                    .map(move |rect| {
                        gpui::quad(
                            rect,
                            px(2.),
                            occurrence_fill,
                            px(1.),
                            occurrence_border,
                            Default::default(),
                        )
                    })
            })
            .collect();
        let search_highlights = self
            .search_matches
            .iter()
            .cloned()
            .chain(external)
            .flat_map(|hit| {
                let color = if input
                    .active_search_match
                    .as_ref()
                    .is_some_and(|active| active.start < hit.end && hit.start < active.end)
                {
                    gpui::rgb_to_hsla(gpui::rgba(if dark {
                        0xffa733aa
                    } else {
                        0xffa733bb
                    }))
                } else {
                    crate::components::search_highlight::color(dark)
                };
                self.line
                    .selection_rects(
                        hit.start - self.start..hit.end - self.start,
                        bounds.origin,
                        self.line_height,
                        false,
                    )
                    .into_iter()
                    .map(move |rect| fill(rect, color))
            })
            .collect();
        let underline = input
            .source_underline
            .as_ref()
            .map(|range| {
                let start = range.start.max(self.start);
                let end = range.end.min(end);
                if start < end {
                    self.line
                        .selection_rects(
                            start - self.start..end - self.start,
                            bounds.origin,
                            self.line_height,
                            false,
                        )
                        .into_iter()
                        .map(|rect| {
                            fill(
                                Bounds::new(
                                    point(rect.left(), rect.bottom() - px(2.)),
                                    size(rect.size.width, px(1.)),
                                ),
                                rgb(colors.text),
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            })
            .unwrap_or_default();
        let diagnostic_underlines: Vec<gpui::PaintQuad> = input
            .diagnostics
            .as_ref()
            .filter(|(content, _)| content == &input.content)
            .map(|(_, items)| {
                let mut quads = Vec::new();
                for diag in items.iter() {
                    let d_start = diag.range.start.max(self.start);
                    let d_end = diag.range.end.min(end);
                    if d_start >= d_end {
                        continue;
                    }
                    let color = match diag.severity {
                        CodeDiagnosticSeverity::Error => {
                            rgba(if dark { 0xf87171ee } else { 0xdc2626ee })
                        }
                        CodeDiagnosticSeverity::Warning => {
                            rgba(if dark { 0xfbbf24ee } else { 0xd97706ee })
                        }
                        CodeDiagnosticSeverity::Info => {
                            rgba(if dark { 0x60a5facc } else { 0x2563ebcc })
                        }
                    };
                    for rect in self.line.selection_rects(
                        d_start - self.start..d_end - self.start,
                        bounds.origin,
                        self.line_height,
                        false,
                    ) {
                        // Draw segmented wavy-like diagnostic underline along bottom of token.
                        let width = f32::from(rect.size.width).max(4.0);
                        let step = 4.0_f32;
                        let mut x = 0.0_f32;
                        let mut high = false;
                        while x < width {
                            let seg_w = (step - 1.0).min(width - x).max(1.5);
                            let y_off = if high { px(2.5) } else { px(1.5) };
                            quads.push(fill(
                                Bounds::new(
                                    point(rect.left() + px(x), rect.bottom() - y_off),
                                    size(px(seg_w), px(1.5)),
                                ),
                                color,
                            ));
                            x += step;
                            high = !high;
                        }
                    }
                }
                quads
            })
            .unwrap_or_default();
        #[cfg(feature = "markdown")]
        if !pending_web_icons.is_empty() {
            let fallback_color = gpui::rgb_to_hsla(rgb(0x007aff));
            let card_weak = self.input.downgrade();
            for (icon_bounds, url) in pending_web_icons {
                let glyph = match crate::components::web_link_icons::resolve_web_link_icon(
                    &url,
                    card_weak.clone(),
                    cx,
                ) {
                    Some(image) => LinkGlyph::Image(image),
                    None => LinkGlyph::Svg {
                        icon: crate::components::Icon::Globe,
                        color: fallback_color,
                    },
                };
                link_icons.push(LinkIcon {
                    bounds: icon_bounds,
                    glyph,
                });
            }
        }
        LinePaint {
            inline_code_backgrounds,
            #[cfg(feature = "markdown")]
            link_icons,
            #[cfg(feature = "markdown")]
            file_link_underlines,
            cursor,
            extra_cursors,
            selection,
            occurrence_highlights,
            bracket_highlights,
            search_highlights,
            underline,
            diagnostic_underlines,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        paint: &mut LinePaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.input
            .update(cx, |input, cx| input.activate_window(window, cx));
        let focus = self.input.read(cx).focus_handle.clone();
        if self.start == 0 && !self.input.read(cx).read_only && !self.input.read(cx).viewport {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.input.clone()),
                cx,
            );
        }
        self.line
            .paint_background(bounds.origin, self.line_height, window, cx);
        for background in paint.inline_code_backgrounds.drain(..) {
            window.paint_quad(background);
        }
        for highlight in paint.occurrence_highlights.drain(..) {
            window.paint_quad(highlight);
        }
        for highlight in paint.bracket_highlights.drain(..) {
            window.paint_quad(highlight);
        }
        for highlight in paint.search_highlights.drain(..) {
            window.paint_quad(highlight);
        }
        for selection in paint.selection.drain(..) {
            window.paint_quad(selection);
        }
        #[cfg(feature = "markdown")]
        {
            let ring_color = gpui::rgba(if self.input.read(cx).effective_dark(cx) {
                0xffffff24
            } else {
                0x00000018
            });
            for icon in paint.link_icons.drain(..) {
                match icon.glyph {
                    LinkGlyph::Svg { icon: svg_icon, color } => {
                        let _ = window.paint_svg(
                            icon.bounds,
                            format!("glint-ui/icons/{}.svg", svg_icon.name()).into(),
                            None,
                            gpui::TransformationMatrix::unit(),
                            color,
                            cx,
                        );
                    }
                    LinkGlyph::Image(image) => {
                        let radius = (icon.bounds.size.width * 0.25).min(px(4.));
                        let _ = window.paint_image(
                            icon.bounds,
                            icon.bounds,
                            gpui::Corners::all(radius),
                            image,
                            0,
                            false,
                        );
                        window.paint_quad(gpui::quad(
                            icon.bounds,
                            radius,
                            gpui::transparent_black(),
                            gpui::Edges::all(px(0.5)),
                            ring_color,
                            gpui::BorderStyle::Solid,
                        ));
                    }
                }
            }
        }
        self.line.paint(bounds.origin, self.line_height, window, cx);
        #[cfg(feature = "markdown")]
        for underline in paint.file_link_underlines.drain(..) {
            window.paint_quad(underline);
        }
        for underline in paint.underline.drain(..) {
            window.paint_quad(underline);
        }
        for underline in paint.diagnostic_underlines.drain(..) {
            window.paint_quad(underline);
        }
        if let Some(cursor) = paint.cursor.take() {
            window.paint_quad(cursor);
        }
        for cursor in paint.extra_cursors.drain(..) {
            window.paint_quad(cursor);
        }
        let viewport_width = self.input.read(cx).scroll.bounds().size.width;
        let input_entity = self.input.clone();
        let resized = self.input.update(cx, |input, _| {
            input
                .last_lines
                .push((self.start, self.line.clone(), bounds));
            let resized = self.start == 0
                && input.prose
                && viewport_width > px(0.)
                && input.wrap_width != viewport_width;
            if resized {
                input.wrap_width = viewport_width;
            }
            resized
        });
        if resized {
            cx.defer(move |cx| input_entity.update(cx, |_, cx| cx.notify()));
        }
    }
}

pub(crate) fn viewport_gutter_width(line_count: usize) -> Pixels {
    px((line_count.to_string().len() as f32 * 8. + 20.).max(42.))
}

