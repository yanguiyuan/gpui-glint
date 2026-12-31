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

mod bridge;
mod render;
mod selection;
use render::*;
#[cfg(test)]
mod tests;

/// Presentation mode of a `DiffCard`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStyle {
    #[default]
    Classic,
    Split,
    Bridge,
}

/// One rendered line of a diff: context, added, or deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Deleted,
}

/// A single line of a unified diff with its origin line numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_number: Option<usize>,
    pub new_number: Option<usize>,
    pub text: SharedString,
}

pub use crate::theme::DiffColors;

/// Line-level diff with bounded computation time and original line numbers.
pub fn diff_lines(old_text: &str, new_text: &str) -> Vec<DiffLine> {
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(250))
        .diff_lines(old_text, new_text);
    diff.iter_all_changes()
        .map(|change| DiffLine {
            kind: match change.tag() {
                similar::ChangeTag::Equal => DiffLineKind::Context,
                similar::ChangeTag::Insert => DiffLineKind::Added,
                similar::ChangeTag::Delete => DiffLineKind::Deleted,
            },
            old_number: change.old_index().map(|index| index + 1),
            new_number: change.new_index().map(|index| index + 1),
            text: change
                .value()
                .trim_end_matches('\n')
                .trim_end_matches('\r')
                .to_owned()
                .into(),
        })
        .collect()
}
#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn words_in_slice<'a>(slice: &'a str, base: usize) -> Vec<(Range<usize>, &'a str)> {
    let mut result = Vec::new();
    if slice.is_empty() {
        return result;
    }
    if slice.is_ascii() {
        let bytes = slice.as_bytes();
        let mut start = 0usize;
        let mut wordlike = is_word_byte(bytes[0]);
        for (index, &b) in bytes.iter().enumerate().skip(1) {
            let current = is_word_byte(b);
            if current != wordlike {
                result.push((base + start..base + index, &slice[start..index]));
                start = index;
                wordlike = current;
            }
        }
        result.push((base + start..base + slice.len(), &slice[start..]));
        return result;
    }
    let mut start = None;
    let mut wordlike = false;
    for (index, ch) in slice.char_indices() {
        let current = is_word_char(ch);
        if current != wordlike
            && let Some(begin) = start.take()
        {
            result.push((base + begin..base + index, &slice[begin..index]));
        }
        if current != wordlike || start.is_none() {
            start = Some(index);
        }
        wordlike = current;
    }
    if let Some(begin) = start {
        result.push((base + begin..base + slice.len(), &slice[begin..]));
    }
    result
}

/// Byte ranges of changed words between a deleted and its replacement line,
/// for the word-level tint used on paired rows.
pub(crate) fn changed_word_ranges(
    deleted: &str,
    added: &str,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if deleted == added {
        return (Vec::new(), Vec::new());
    }

    // 1. Trim common byte prefix, then step back to an exact token boundary in both lines.
    let mut bp = deleted
        .as_bytes()
        .iter()
        .zip(added.as_bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !deleted.is_char_boundary(bp) {
        bp -= 1;
    }
    if bp > 0 {
        let prev_word = is_word_char(deleted[..bp].chars().next_back().unwrap());
        let crosses_boundary = deleted[bp..]
            .chars()
            .next()
            .is_some_and(|c| is_word_char(c) == prev_word)
            || added[bp..]
                .chars()
                .next()
                .is_some_and(|c| is_word_char(c) == prev_word);
        if crosses_boundary {
            while bp > 0 {
                let prev = deleted[..bp].chars().next_back().unwrap();
                if is_word_char(prev) != prev_word {
                    break;
                }
                bp -= prev.len_utf8();
            }
        }
    }

    // 2. Trim common byte suffix strictly after `bp`, then step forward to a token boundary.
    let d_tail = &deleted[bp..];
    let a_tail = &added[bp..];
    let mut bs = d_tail
        .as_bytes()
        .iter()
        .rev()
        .zip(a_tail.as_bytes().iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while bs > 0
        && (!deleted.is_char_boundary(deleted.len() - bs)
            || !added.is_char_boundary(added.len() - bs))
    {
        bs -= 1;
    }
    let mut d_end = deleted.len() - bs;
    let mut a_end = added.len() - bs;
    if d_end < deleted.len() {
        let next_word = is_word_char(deleted[d_end..].chars().next().unwrap());
        let crosses_boundary = (d_end > 0
            && is_word_char(deleted[..d_end].chars().next_back().unwrap()) == next_word)
            || (a_end > 0
                && is_word_char(added[..a_end].chars().next_back().unwrap()) == next_word);
        if crosses_boundary {
            while d_end < deleted.len() {
                let next = deleted[d_end..].chars().next().unwrap();
                if is_word_char(next) != next_word {
                    break;
                }
                let step = next.len_utf8();
                d_end += step;
                a_end += step;
            }
        }
    }

    // 3. Tokenize only the trimmed middle region and trim matching boundary tokens.
    let old_words = words_in_slice(&deleted[bp..d_end], bp);
    let new_words = words_in_slice(&added[bp..a_end], bp);
    let mut prefix = 0usize;
    let min_len = old_words.len().min(new_words.len());
    while prefix < min_len && old_words[prefix].1 == new_words[prefix].1 {
        prefix += 1;
    }
    let mut old_len = old_words.len();
    let mut new_len = new_words.len();
    while old_len > prefix
        && new_len > prefix
        && old_words[old_len - 1].1 == new_words[new_len - 1].1
    {
        old_len -= 1;
        new_len -= 1;
    }
    let old_mid = &old_words[prefix..old_len];
    let new_mid = &new_words[prefix..new_len];
    let m = old_mid.len();
    let n = new_mid.len();

    // 4. Zero-DP fast paths for common small edits.
    if m == 0 {
        return (
            Vec::new(),
            new_mid.iter().map(|(r, _)| r.clone()).collect(),
        );
    }
    if n == 0 {
        return (
            old_mid.iter().map(|(r, _)| r.clone()).collect(),
            Vec::new(),
        );
    }
    if m == 1 && n == 1 {
        return (vec![old_mid[0].0.clone()], vec![new_mid[0].0.clone()]);
    }
    if m == 1 {
        let needle = old_mid[0].1;
        if let Some(pos) = new_mid.iter().position(|(_, tok)| *tok == needle) {
            let added_changed = new_mid
                .iter()
                .enumerate()
                .filter_map(|(i, (r, _))| (i != pos).then(|| r.clone()))
                .collect();
            return (Vec::new(), added_changed);
        }
        return (
            vec![old_mid[0].0.clone()],
            new_mid.iter().map(|(r, _)| r.clone()).collect(),
        );
    }
    if n == 1 {
        let needle = new_mid[0].1;
        if let Some(pos) = old_mid.iter().position(|(_, tok)| *tok == needle) {
            let deleted_changed = old_mid
                .iter()
                .enumerate()
                .filter_map(|(i, (r, _))| (i != pos).then(|| r.clone()))
                .collect();
            return (deleted_changed, Vec::new());
        }
        return (
            old_mid.iter().map(|(r, _)| r.clone()).collect(),
            vec![new_mid[0].0.clone()],
        );
    }

    // Generated/minified lines can contain thousands of tokens. Keep optional
    // word highlighting from allocating a quadratic table on the UI thread.
    if m.saturating_mul(n) > 100_000 {
        return (vec![0..deleted.len()], vec![0..added.len()]);
    }

    // 5. Flat 1D LCS DP (stack buffer for small tables, single Vec otherwise).
    let cols = n + 1;
    let cells = (m + 1) * cols;
    let mut deleted_changed = Vec::new();
    let mut added_changed = Vec::new();
    if cells <= 2048 {
        let mut lcs = [0u16; 2048];
        for i in (0..m).rev() {
            let row = i * cols;
            let next_row = row + cols;
            let old_tok = old_mid[i].1;
            for j in (0..n).rev() {
                lcs[row + j] = if old_tok == new_mid[j].1 {
                    lcs[next_row + j + 1] + 1
                } else {
                    lcs[next_row + j].max(lcs[row + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if old_mid[i].1 == new_mid[j].1 {
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1] {
                deleted_changed.push(old_mid[i].0.clone());
                i += 1;
            } else {
                added_changed.push(new_mid[j].0.clone());
                j += 1;
            }
        }
        while i < m {
            deleted_changed.push(old_mid[i].0.clone());
            i += 1;
        }
        while j < n {
            added_changed.push(new_mid[j].0.clone());
            j += 1;
        }
    } else {
        let mut lcs = vec![0u32; cells];
        for i in (0..m).rev() {
            let row = i * cols;
            let next_row = row + cols;
            let old_tok = old_mid[i].1;
            for j in (0..n).rev() {
                lcs[row + j] = if old_tok == new_mid[j].1 {
                    lcs[next_row + j + 1] + 1
                } else {
                    lcs[next_row + j].max(lcs[row + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if old_mid[i].1 == new_mid[j].1 {
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1] {
                deleted_changed.push(old_mid[i].0.clone());
                i += 1;
            } else {
                added_changed.push(new_mid[j].0.clone());
                j += 1;
            }
        }
        while i < m {
            deleted_changed.push(old_mid[i].0.clone());
            i += 1;
        }
        while j < n {
            added_changed.push(new_mid[j].0.clone());
            j += 1;
        }
    }
    (deleted_changed, added_changed)
}

const LINE_HEIGHT: f32 = 21.;
const CONTEXT_VISIBLE: usize = 3;
const CONTEXT_STEP: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HunkExpansion {
    /// Extra hidden lines revealed from the start (top) of the folded run.
    top: usize,
    /// Extra hidden lines revealed from the end (bottom) of the folded run.
    bottom: usize,
    /// Whether the entire folded run has been expanded.
    all: bool,
}

impl HunkExpansion {
    const ALL: Self = Self {
        top: 0,
        bottom: 0,
        all: true,
    };
}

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
    word_tints: Vec<Option<(Vec<Range<usize>>, Vec<Range<usize>>)>>,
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
    word_tints: Vec<Option<(Vec<Range<usize>>, Vec<Range<usize>>)>>,
    line_columns: Vec<usize>,
    max_columns: usize,
    totals: (usize, usize),
    whitespace_pairs: HashSet<usize>,
    rows: Vec<Row>,
    row_offsets: Vec<f32>,
    side_by_side: bool,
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
            word_tints: Vec::new(),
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

    /// Compute all initial row metadata away from the UI thread. Syntax styling
    /// and shaping remain lazy and are limited to the visible viewport.
    pub fn prepare(lines: Vec<DiffLine>, side_by_side: bool) -> PreparedDiff {
        let mut card = Self::with_lines("".into(), lines);
        card.side_by_side = side_by_side;
        card.recompute_word_tints();
        let _ = card.visible_rows();
        PreparedDiff {
            lines: card.lines,
            word_tints: card.word_tints,
            line_columns: card.line_columns,
            max_columns: card.max_columns,
            totals: card.totals,
            whitespace_pairs: card.whitespace_pairs,
            rows: Rc::try_unwrap(card.rows.take().unwrap()).expect("exclusive prepared rows"),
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
        card.word_tints = prepared.word_tints;
        card.line_columns = prepared.line_columns;
        card.max_columns = prepared.max_columns;
        card.totals = prepared.totals;
        card.whitespace_pairs = prepared.whitespace_pairs;
        card.rows = Some(Rc::new(prepared.rows));
        card.row_offsets = prepared.row_offsets;
        card.side_by_side = prepared.side_by_side;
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

    /// Attach per-hunk inline actions (e.g., Stage / Unstage / Revert) to be
    /// rendered directly above each changed block in the diff body.
    pub fn set_hunk_actions(&mut self, actions: Vec<DiffHunkAction>, cx: &mut Context<Self>) {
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
        self.hunk_actions.iter().find(|h| {
            let new_match = h.new_count > 0
                && new_line.is_some_and(|line| {
                    let start = h.new_start.max(1);
                    let end = start + h.new_count;
                    line >= start && line < end
                });
            let old_match = h.old_count > 0
                && old_line.is_some_and(|line| {
                    let start = h.old_start.max(1);
                    let end = start + h.old_count;
                    line >= start && line < end
                });
            new_match || old_match
        })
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

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.expanded_hunks.clear();
        self.expanded_hunks = (0..self.hunk_count())
            .map(|id| (id, HunkExpansion::ALL))
            .collect();
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    fn expand_hunk_all(&mut self, id: usize, cx: &mut Context<Self>) {
        self.expanded_hunks.insert(id, HunkExpansion::ALL);
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    fn expand_hunk_top(&mut self, id: usize, count: usize, cx: &mut Context<Self>) {
        let entry = self.expanded_hunks.entry(id).or_default();
        entry.top = entry.top.saturating_add(count);
        self.rows = None;
        self.bridge = None;
        self.selection = None;
        cx.notify();
    }

    fn expand_hunk_bottom(&mut self, id: usize, count: usize, cx: &mut Context<Self>) {
        let entry = self.expanded_hunks.entry(id).or_default();
        entry.bottom = entry.bottom.saturating_add(count);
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
        self.hunks()
            .iter()
            .filter(|row| matches!(row, Row::Hunk { .. }))
            .count()
    }

    fn recompute_word_tints(&mut self) {
        self.selection = None;
        self.measured_width.set(px(0.));
        // A cheap upper bound avoids shaping every line just to size a rail.
        self.line_columns = self
            .lines
            .iter()
            .map(|line| line_visual_columns(&line.text))
            .collect();
        self.max_columns = self.line_columns.iter().copied().max().unwrap_or(0);
        self.rows = None;
        self.row_offsets.clear();
        self.bridge = None;
        self.runs.clear();
        self.shaped_lines.clear();
        self.measured_visual_lines.clear();
        self.wrap_width_px = 0;
        self.whitespace_pairs.clear();
        self.totals = self.lines.iter().fold((0, 0), |(adds, dels), line| {
            (
                adds + usize::from(line.kind == DiffLineKind::Added),
                dels + usize::from(line.kind == DiffLineKind::Deleted),
            )
        });
        self.word_tints = vec![None; self.lines.len()];
        // Anchor pairs by whitespace-normalized content before pairing the
        // remaining replacements. Insertions must not shift every later pair.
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
                        let (deleted_words, added_words) =
                            changed_word_ranges(&self.lines[deleted].text, &self.lines[added].text);
                        self.word_tints[deleted] = Some((deleted_words, Vec::new()));
                        self.word_tints[added] = Some((Vec::new(), added_words));
                        if is_whitespace_only_change(
                            &self.lines[deleted].text,
                            &self.lines[added].text,
                        ) {
                            self.whitespace_pairs.insert(deleted);
                            self.whitespace_pairs.insert(added);
                        }
                    } else {
                        let deleted: Vec<_> = (deleted_start..deleted_end).collect();
                        let added: Vec<_> = (added_start..added_end).collect();
                        for (deleted, added) in align_replacements(&deleted, &added, &self.lines) {
                            let (Some(deleted), Some(added)) = (deleted, added) else {
                                continue;
                            };
                            let (deleted_words, added_words) = changed_word_ranges(
                                &self.lines[deleted].text,
                                &self.lines[added].text,
                            );
                            self.word_tints[deleted] = Some((deleted_words, Vec::new()));
                            self.word_tints[added] = Some((Vec::new(), added_words));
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

    fn ensure_rows(&mut self) -> Rc<Vec<Row>> {
        let effective_side_by_side = self.diff_style == DiffStyle::Split || self.side_by_side;
        if let Some(rows) = &self.rows {
            return rows.clone();
        }
        let rows = Rc::new(if effective_side_by_side {
            split_rows(self.hunks(), &self.lines)
        } else {
            self.hunks()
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

    fn rebuild_row_offsets(&mut self, advance: Pixels, wrap_width: Option<Pixels>) {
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

    fn line_display_and_runs(
        &mut self,
        index: usize,
        colors: CodeColors,
        diff_colors: DiffColors,
    ) -> (SharedString, Vec<TextRun>) {
        let line = &self.lines[index];
        let whitespace_only = self.whitespace_pairs.contains(&index);
        let hidden_whitespace = whitespace_only && self.hide_whitespace;
        let display_text: SharedString = if whitespace_only && !hidden_whitespace {
            visualize_whitespace(&line.text)
        } else {
            line.text.clone()
        };
        let runs = self
            .runs
            .entry(index)
            .or_insert_with(|| {
                if whitespace_only && !hidden_whitespace {
                    dim_runs(&display_text, diff_colors.whitespace_text)
                } else {
                    let (word_bg, word_ranges) = if hidden_whitespace {
                        (None, None)
                    } else {
                        match line.kind {
                            DiffLineKind::Added => (
                                Some(diff_colors.added_word),
                                self.word_tints[index].as_ref().map(|(_, a)| a.as_slice()),
                            ),
                            DiffLineKind::Deleted => (
                                Some(diff_colors.deleted_word),
                                self.word_tints[index].as_ref().map(|(d, _)| d.as_slice()),
                            ),
                            DiffLineKind::Context => (None, None),
                        }
                    };
                    line_runs(&line.text, &self.language, colors, word_ranges, word_bg)
                }
            })
            .clone();
        (display_text, runs)
    }

    fn visible_rows(&mut self) -> (Rc<Vec<Row>>, Range<usize>) {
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
        // Bound accumulated syntax runs when browsing very large diffs.
        if self.runs.len() > 2048 {
            self.runs.clear();
        }
        if self.shaped_lines.len() > 2048 {
            self.shaped_lines.clear();
        }
        (rows, self.rendered_rows.clone())
    }

    /// Walks the rows, grouping long context runs into collapsible hunks.
    fn hunks(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut hunk_index = 0usize;
        let mut run: Vec<Row> = Vec::new();
        let flush_run = |rows: &mut Vec<Row>,
                         run: &mut Vec<Row>,
                         hunk_index: &mut usize,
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
        for row in unified_rows(&self.lines) {
            let context = match row {
                Row::Line(index) => self.lines[index].kind == DiffLineKind::Context,
                Row::Whitespace(_, _) => self.hide_whitespace,
                _ => false,
            };
            if context {
                run.push(row);
            } else {
                flush_run(&mut rows, &mut run, &mut hunk_index, &self.expanded_hunks);
                rows.push(row);
            }
        }
        flush_run(&mut rows, &mut run, &mut hunk_index, &self.expanded_hunks);
        rows
    }
}

#[derive(Clone, Copy, Debug)]
enum Row {
    Line(usize),
    /// One neutral row for a formatting-only replacement, with both origins.
    Whitespace(usize, usize),
    Pair(Option<usize>, Option<usize>),
    Hunk {
        id: usize,
        count: usize,
        whitespace_count: usize,
        first: usize,
    },
}

/// Align exact token sequences first, then pair only within the gaps between
/// anchors. Keep token boundaries: removing all spaces could merge identifiers.
fn align_replacements(
    deleted: &[usize],
    added: &[usize],
    lines: &[DiffLine],
) -> Vec<(Option<usize>, Option<usize>)> {
    if deleted.is_empty() {
        return added.iter().map(|&i| (None, Some(i))).collect();
    }
    if added.is_empty() {
        return deleted.iter().map(|&i| (Some(i), None)).collect();
    }
    if deleted.len() == 1 && added.len() == 1 {
        return vec![(Some(deleted[0]), Some(added[0]))];
    }
    let keys = |indices: &[usize]| -> Vec<String> {
        indices
            .iter()
            .map(|&i| {
                lines[i]
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    let old_keys = keys(deleted);
    let new_keys = keys(added);
    let old_refs: Vec<_> = old_keys.iter().map(String::as_str).collect();
    let new_refs: Vec<_> = new_keys.iter().map(String::as_str).collect();
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(50))
        .diff_slices(&old_refs, &new_refs);
    let mut pairs = Vec::new();
    let (mut old, mut new) = (0, 0);
    let gap = |pairs: &mut Vec<_>, old: Range<usize>, new: Range<usize>| {
        for offset in 0..old.len().max(new.len()) {
            pairs.push((
                (offset < old.len()).then(|| deleted[old.start + offset]),
                (offset < new.len()).then(|| added[new.start + offset]),
            ));
        }
    };
    for change in diff.iter_all_changes() {
        if change.tag() != similar::ChangeTag::Equal {
            continue;
        }
        let i = change.old_index().unwrap();
        let j = change.new_index().unwrap();
        gap(&mut pairs, old..i, new..j);
        pairs.push((Some(deleted[i]), Some(added[j])));
        old = i + 1;
        new = j + 1;
    }
    gap(&mut pairs, old..deleted.len(), new..added.len());
    pairs
}

fn unified_rows(lines: &[DiffLine]) -> Vec<Row> {
    let pairs = split_rows((0..lines.len()).map(Row::Line).collect(), lines);
    let mut rows = Vec::new();
    let mut deleted = Vec::new();
    let mut added = Vec::new();
    let flush = |rows: &mut Vec<Row>, deleted: &mut Vec<Row>, added: &mut Vec<Row>| {
        rows.append(deleted);
        rows.append(added);
    };
    for row in pairs {
        let Row::Pair(old, new) = row else {
            unreachable!()
        };
        match (old, new) {
            (Some(old), Some(new)) if old == new => {
                flush(&mut rows, &mut deleted, &mut added);
                rows.push(Row::Line(new));
            }
            (Some(old), Some(new))
                if is_whitespace_only_change(&lines[old].text, &lines[new].text) =>
            {
                flush(&mut rows, &mut deleted, &mut added);
                rows.push(Row::Whitespace(old, new));
            }
            (old, new) => {
                if let Some(old) = old {
                    deleted.push(Row::Line(old));
                }
                if let Some(new) = new {
                    added.push(Row::Line(new));
                }
            }
        }
    }
    flush(&mut rows, &mut deleted, &mut added);
    rows
}

fn split_rows(rows: Vec<Row>, lines: &[DiffLine]) -> Vec<Row> {
    let mut output = Vec::new();
    let mut deleted = Vec::new();
    let mut added = Vec::new();
    let flush = |output: &mut Vec<Row>, deleted: &mut Vec<usize>, added: &mut Vec<usize>| {
        for (old, new) in align_replacements(deleted, added, lines) {
            output.push(Row::Pair(old, new));
        }
        deleted.clear();
        added.clear();
    };
    for row in rows {
        match row {
            Row::Line(i) if lines[i].kind == DiffLineKind::Deleted => deleted.push(i),
            Row::Line(i) if lines[i].kind == DiffLineKind::Added => added.push(i),
            Row::Line(i) => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(Row::Pair(Some(i), Some(i)));
            }
            Row::Whitespace(old, new) => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(Row::Pair(Some(old), Some(new)));
            }
            other => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(other);
            }
        }
    }
    flush(&mut output, &mut deleted, &mut added);
    output
}
