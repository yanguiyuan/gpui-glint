use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, Context, Element, ElementId, FocusHandle, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Style, Styled, TextAlign, TextRun, Window, div, px,
    rgb,
};

use super::code_card::{CodeColors, EditorLine, estimate_wrapped_lines, line_visual_columns};
use super::scroll_chain::ChainScroll;
use super::{Icon, Scrollbar, ScrollbarState};
use crate::theme::ThemePreset;

mod algorithm;
mod bridge;
mod line_element;
mod navigation;
mod render;
mod selection;
pub use algorithm::{DiffLine, DiffLineKind, DiffStyle, LARGE_DIFF_LINE_THRESHOLD, diff_lines};
use algorithm::*;
use line_element::*;
pub use crate::theme::DiffColors;
#[cfg(test)]
mod tests;


/// Action metadata attached to a diff hunk so [`DiffCard`] can render inline
/// stage / unstage / revert controls directly above each changed block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunkAction {
    pub index: usize,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub primary_label: SharedString,
    pub secondary_label: Option<SharedString>,
}

mod line_annotations;
pub use line_annotations::{DiffAnnotationSeverity, DiffLineAnnotation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffCardEvent {
    TitleClicked,
    HunkAction {
        index: usize,
        secondary: bool,
    },
    OpenAnnotatedLine {
        line: usize,
    },
}
/// A read-only unified diff card: file header with add/delete stats, numbered
/// rows tinted per kind with word-level highlights, and collapsible
/// "N unmodified lines" hunks. Built for reviewing AI-produced code changes.
pub struct DiffCard {
    language: SharedString,
    name: SharedString,
    path: SharedString,
    lines: Vec<DiffLine>,
    /// Index of the paired Deleted/Added partner line, or `NO_PARTNER`.
    paired_line: Vec<u32>,
    /// Lazily computed word-level change byte ranges for visible paired lines.
    word_tints: HashMap<usize, Vec<Range<usize>>>,
    expanded_hunks: HashMap<usize, HunkExpansion>,
    body_visible: bool,
    header_visible: bool,
    bridge_topbar_visible: bool,
    title_clickable: bool,
    side_by_side: bool,
    diff_style: DiffStyle,
    left_title: SharedString,
    right_title: SharedString,
    fill_height: bool,
    theme: Option<ThemePreset>,
    last_theme: Option<ThemePreset>,
    soft_wrap: bool,
    wrap_width_px: u32,
    line_columns: Vec<usize>,
    shaped_lines: HashMap<usize, Rc<EditorLine>>,
    measured_visual_lines: HashMap<usize, usize>,
    base_unified_rows: Option<Rc<Vec<Row>>>,
    cached_hunk_count: Option<usize>,
    rows: Option<Rc<Vec<Row>>>,
    row_offsets: Vec<f32>,
    bridge: Option<Rc<bridge::BridgeLayout>>,
    active_change: usize,
    runs: HashMap<usize, Vec<TextRun>>,
    scroll: ScrollHandle,
    horizontal_scroll: ScrollHandle,
    horizontal_bar: ScrollbarState,
    vertical_bar: ScrollbarState,
    viewport_width: Pixels,
    viewport_height: Pixels,
    max_columns: usize,
    measured_width: Rc<std::cell::Cell<Pixels>>,
    rendered_rows: Range<usize>,
    totals: (usize, usize),
    /// Line indices belonging to replaced pairs that differ only in whitespace.
    whitespace_pairs: HashSet<usize>,
    hide_whitespace: bool,
    focus: Option<FocusHandle>,
    selection: Option<DiffSelection>,
    hunk_actions: Vec<DiffHunkAction>,
    line_annotations: Vec<DiffLineAnnotation>,
    expanded_annotation_line: Option<usize>,
}

type DiffCursor = (usize, usize); // Display row and source byte offset.

use super::code_card::{ClickSelectionMode, line_click_selection};

struct DiffSelection {
    old: bool,
    anchor: (DiffCursor, DiffCursor),
    head: (DiffCursor, DiffCursor),
    mode: ClickSelectionMode,
    dragging: bool,
}

impl DiffSelection {
    fn unit_for(
        row: usize,
        offset: usize,
        source: &str,
        mode: ClickSelectionMode,
    ) -> (DiffCursor, DiffCursor) {
        let range = line_click_selection(source, offset, mode);
        ((row, range.start), (row, range.end))
    }

    fn span(&self) -> (DiffCursor, DiffCursor) {
        (
            self.anchor.0.min(self.head.0),
            self.anchor.1.max(self.head.1),
        )
    }

    fn is_empty(&self) -> bool {
        let (start, end) = self.span();
        start == end
    }

    fn range(&self, row: usize, len: usize) -> Option<Range<usize>> {
        let (start, end) = self.span();
        (start.0..=end.0).contains(&row).then(|| {
            let start = if row == start.0 { start.1 } else { 0 };
            let end = if row == end.0 { end.1 } else { len };
            start.min(len)..end.min(len)
        })
    }
}

type DiffTextHits = Rc<RefCell<HashMap<(usize, bool), DiffTextHit>>>;

struct DiffTextHit {
    bounds: Bounds<Pixels>,
    origin_x: Pixels,
    shape: Rc<EditorLine>,
    display: SharedString,
    source: SharedString,
}

pub struct PreparedDiff {
    lines: Vec<DiffLine>,
    paired_line: Vec<u32>,
    line_columns: Vec<usize>,
    max_columns: usize,
    totals: (usize, usize),
    whitespace_pairs: HashSet<usize>,
    base_unified_rows: Vec<Row>,
    cached_hunk_count: Option<usize>,
    rows: Vec<Row>,
    row_offsets: Vec<f32>,
    side_by_side: bool,
}

impl PreparedDiff {
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

fn offset_in(from: &str, to: &str, offset: usize) -> usize {
    if from == to {
        offset
    } else {
        // Visible whitespace substitutes one glyph for each source character.
        to.char_indices()
            .nth(from[..offset].chars().count())
            .map_or(to.len(), |(offset, _)| offset)
    }
}

impl gpui::EventEmitter<DiffCardEvent> for DiffCard {}
impl DiffCard {
    /// Opt into title navigation while keeping the disclosure arrow independent.
    pub fn title_clickable(mut self, enabled: bool) -> Self {
        self.title_clickable = enabled;
        self
    }
    pub fn new(
        cx: &mut Context<Self>,
        language: impl Into<SharedString>,
        old_text: impl Into<SharedString>,
        new_text: impl Into<SharedString>,
    ) -> Self {
        let mut card = Self::with_lines(language.into(), Vec::new());
        card.set_diff(old_text, new_text, cx);
        card
    }

    /// Builds from precomputed rows; hosts that already hold a diff skip the
    /// internal LCS.
    pub fn from_lines(
        cx: &mut Context<Self>,
        language: impl Into<SharedString>,
        lines: Vec<DiffLine>,
    ) -> Self {
        let mut card = Self::with_lines(language.into(), lines);
        card.recompute_word_tints();
        cx.notify();
        card
    }

    fn with_lines(language: SharedString, lines: Vec<DiffLine>) -> Self {
        Self {
            language,
            name: "diff".into(),
            path: "".into(),
            lines,
            paired_line: Vec::new(),
            word_tints: HashMap::new(),
            expanded_hunks: HashMap::new(),
            body_visible: true,
            header_visible: true,
            bridge_topbar_visible: true,
            title_clickable: false,
            side_by_side: false,
            diff_style: DiffStyle::default(),
            left_title: "修改前".into(),
            right_title: "修改后".into(),
            fill_height: false,
            theme: None,
            last_theme: None,
            soft_wrap: true,
            wrap_width_px: 0,
            line_columns: Vec::new(),
            shaped_lines: HashMap::new(),
            measured_visual_lines: HashMap::new(),
            base_unified_rows: None,
            cached_hunk_count: None,
            rows: None,
            row_offsets: Vec::new(),
            bridge: None,
            active_change: 0,
            runs: HashMap::new(),
            scroll: ScrollHandle::new(),
            horizontal_scroll: ScrollHandle::new(),
            horizontal_bar: ScrollbarState::default(),
            vertical_bar: ScrollbarState::default(),
            viewport_width: px(0.),
            viewport_height: px(0.),
            max_columns: 0,
            measured_width: Default::default(),
            rendered_rows: 0..0,
            totals: (0, 0),
            whitespace_pairs: HashSet::new(),
            hide_whitespace: false,
            focus: None,
            selection: None,
            hunk_actions: Vec::new(),
            line_annotations: Vec::new(),
            expanded_annotation_line: None,
        }
    }

    /// Compute all initial row metadata away from the UI thread. Syntax styling,
    /// word-level diff ranges, and shaping remain lazy and are limited to the
    /// visible viewport.
    pub fn prepare(lines: Vec<DiffLine>, side_by_side: bool) -> PreparedDiff {
        let mut card = Self::with_lines("".into(), lines);
        card.side_by_side = side_by_side;
        card.recompute_word_tints();
        let _ = card.visible_rows();
        let base_unified_rows = card
            .base_unified_rows
            .take()
            .and_then(|rc| Rc::try_unwrap(rc).ok())
            .unwrap_or_default();
        let rows = card
            .rows
            .take()
            .and_then(|rc| Rc::try_unwrap(rc).ok())
            .unwrap_or_default();
        PreparedDiff {
            lines: card.lines,
            paired_line: card.paired_line,
            line_columns: card.line_columns,
            max_columns: card.max_columns,
            totals: card.totals,
            whitespace_pairs: card.whitespace_pairs,
            base_unified_rows,
            cached_hunk_count: card.cached_hunk_count,
            rows,
            row_offsets: card.row_offsets,
            side_by_side,
        }
    }

    pub fn from_prepared(
        cx: &mut Context<Self>,
        language: impl Into<SharedString>,
        prepared: PreparedDiff,
    ) -> Self {
        let mut card = Self::with_lines(language.into(), prepared.lines);
        card.paired_line = prepared.paired_line;
        card.line_columns = prepared.line_columns;
        card.max_columns = prepared.max_columns;
        card.totals = prepared.totals;
        card.whitespace_pairs = prepared.whitespace_pairs;
        if !prepared.base_unified_rows.is_empty() {
            card.base_unified_rows = Some(Rc::new(prepared.base_unified_rows));
        }
        card.cached_hunk_count = prepared.cached_hunk_count;
        card.rows = Some(Rc::new(prepared.rows));
        card.row_offsets = prepared.row_offsets;
        card.side_by_side = prepared.side_by_side;
        card.diff_style = if prepared.side_by_side {
            DiffStyle::Split
        } else {
            DiffStyle::Classic
        };
        cx.notify();
        card
    }

    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = path.into();
        self
    }

    /// Hosts with their own file disclosure header can display just the diff.
    pub fn header_visible(mut self, visible: bool) -> Self {
        self.header_visible = visible;
        self
    }

    /// Hosts with a unified diff toolbar can hide the bridge mode's own top bar.
    pub fn bridge_topbar_visible(mut self, visible: bool) -> Self {
        self.bridge_topbar_visible = visible;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.last_theme = Some(theme);
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            let effective = crate::theme::active_theme(cx);
            if self.last_theme.replace(effective) != Some(effective) {
                self.runs.clear();
                self.shaped_lines.clear();
                self.measured_visual_lines.clear();
                self.wrap_width_px = 0;
            }
            cx.notify();
        }
    }

    /// Wrap long lines instead of scrolling horizontally.
    pub fn soft_wrap_enabled(&self) -> bool {
        self.soft_wrap
    }

    pub fn soft_wrap(mut self, enabled: bool) -> Self {
        if self.soft_wrap != enabled {
            self.soft_wrap = enabled;
            self.rows = None;
            self.bridge = None;
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
        }
        self
    }

    pub fn set_soft_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.soft_wrap != enabled {
            self.soft_wrap = enabled;
            self.rows = None;
            self.bridge = None;
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
            cx.notify();
        }
    }

    /// Align old/new lines in two columns, with blank cells for unmatched lines.
    pub fn side_by_side(mut self, enabled: bool) -> Self {
        if self.side_by_side != enabled {
            self.rows = None;
            self.bridge = None;
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
        }
        self.side_by_side = enabled;
        self
    }

    pub fn set_side_by_side(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.side_by_side != enabled {
            self.side_by_side = enabled;
            self.rows = None;
            self.bridge = None;
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
            cx.notify();
        }
    }

    /// Select the overall diff presentation style (`Classic`, `Split`, or `Bridge`).
    pub fn diff_style(mut self, style: DiffStyle) -> Self {
        if self.diff_style != style {
            self.diff_style = style;
            self.rows = None;
            self.bridge = None;
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
        }
        self
    }

    pub fn set_diff_style(&mut self, style: DiffStyle, cx: &mut Context<Self>) {
        if self.diff_style != style {
            self.diff_style = style;
            self.rows = None;
            self.bridge = None;
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            self.selection = None;
            cx.notify();
        }
    }

    pub fn diff_style_mode(&self) -> DiffStyle {
        self.diff_style
    }

    pub fn left_title(mut self, title: impl Into<SharedString>) -> Self {
        self.left_title = title.into();
        self
    }

    pub fn right_title(mut self, title: impl Into<SharedString>) -> Self {
        self.right_title = title.into();
        self
    }

    pub fn set_titles(
        &mut self,
        left: impl Into<SharedString>,
        right: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.left_title = left.into();
        self.right_title = right.into();
        cx.notify();
    }

    /// Use a host's bounded flex height; only the source rows scroll.
    pub fn fill_height(mut self, enabled: bool) -> Self {
        self.fill_height = enabled;
        self
    }

    pub fn set_fill_height(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.fill_height != enabled {
            self.fill_height = enabled;
            cx.notify();
        }
    }

    /// Number of replaced line pairs whose only difference is whitespace.
    pub fn whitespace_changed_pairs(&self) -> usize {
        self.whitespace_pairs.len() / 2
    }

    pub fn hide_whitespace_enabled(&self) -> bool {
        self.hide_whitespace
    }

    pub fn hide_whitespace(mut self, enabled: bool) -> Self {
        self.hide_whitespace = enabled;
        self
    }

    /// Treats formatting-only rows as foldable context; stats stay raw.
    pub fn set_hide_whitespace(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.hide_whitespace != enabled {
            self.hide_whitespace = enabled;
            self.cached_hunk_count = None;
            self.rows = None;
            self.bridge = None;
            self.selection = None;
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            cx.notify();
        }
    }

    pub fn set_name(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.name = name.into();
        cx.notify();
    }

    pub fn set_path(&mut self, path: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.path = path.into();
        cx.notify();
    }

    /// Recomputes the diff from raw texts; expansion state resets.
    pub fn set_diff(
        &mut self,
        old_text: impl Into<SharedString>,
        new_text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let old_text = old_text.into();
        let new_text = new_text.into();
        self.lines = diff_lines(&old_text, &new_text);
        self.recompute_word_tints();
        self.expanded_hunks.clear();
        self.active_change = 0;
        self.body_visible = true;
        cx.notify();
    }

    pub fn set_lines(&mut self, lines: Vec<DiffLine>, cx: &mut Context<Self>) {
        if self.lines == lines {
            return;
        }
        self.lines = lines;
        self.recompute_word_tints();
        self.expanded_hunks.clear();
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        self.active_change = 0;
        cx.notify();
    }

    pub fn toggle_body(&mut self, cx: &mut Context<Self>) {
        self.body_visible = !self.body_visible;
        cx.notify();
    }

}
