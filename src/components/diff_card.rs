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
/// Byte ranges of changed words between a deleted and its replacement line,
/// for the word-level tint used on paired rows.
pub(crate) fn changed_word_ranges(
    deleted: &str,
    added: &str,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    fn words(text: &str) -> Vec<(Range<usize>, &str)> {
        let mut result = Vec::new();
        let mut start = None;
        let mut wordlike = false;
        for (index, ch) in text.char_indices() {
            let current = ch.is_alphanumeric() || ch == '_';
            if current != wordlike
                && let Some(begin) = start.take()
            {
                result.push((begin..index, &text[begin..index]));
            }
            if current != wordlike || start.is_none() {
                start = Some(index);
            }
            wordlike = current;
        }
        if let Some(begin) = start {
            result.push((begin..text.len(), &text[begin..]));
        }
        result
    }
    let old_words = words(deleted);
    let new_words = words(added);
    // Generated/minified lines can contain thousands of tokens. Keep optional
    // word highlighting from allocating a quadratic table on the UI thread.
    if old_words.len().saturating_mul(new_words.len()) > 100_000 {
        return (vec![0..deleted.len()], vec![0..added.len()]);
    }
    // LCS over word tokens.
    let mut lcs = vec![vec![0u32; new_words.len() + 1]; old_words.len() + 1];
    for i in (0..old_words.len()).rev() {
        for j in (0..new_words.len()).rev() {
            lcs[i][j] = if old_words[i].1 == new_words[j].1 {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut deleted_changed: Vec<Range<usize>> = Vec::new();
    let mut added_changed: Vec<Range<usize>> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old_words.len() && j < new_words.len() {
        if old_words[i].1 == new_words[j].1 {
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            deleted_changed.push(old_words[i].0.clone());
            i += 1;
        } else {
            added_changed.push(new_words[j].0.clone());
            j += 1;
        }
    }
    while i < old_words.len() {
        deleted_changed.push(old_words[i].0.clone());
        i += 1;
    }
    while j < new_words.len() {
        added_changed.push(new_words[j].0.clone());
        j += 1;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffCardEvent {
    TitleClicked,
    HunkAction {
        index: usize,
        secondary: bool,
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
    title_clickable: bool,
    side_by_side: bool,
    diff_style: DiffStyle,
    left_title: SharedString,
    right_title: SharedString,
    fill_height: bool,
    theme: ThemePreset,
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
            title_clickable: false,
            side_by_side: false,
            diff_style: DiffStyle::default(),
            left_title: "修改前".into(),
            right_title: "修改后".into(),
            fill_height: false,
            theme: ThemePreset::default(),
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

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
            cx.notify();
        }
    }

    /// Wrap long lines instead of scrolling horizontally.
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
            let new_match = new_line.is_some_and(|line| {
                let start = h.new_start.max(1);
                let end = start + h.new_count.max(1);
                line >= start && line < end
            });
            let old_match = old_line.is_some_and(|line| {
                let start = h.old_start.max(1);
                let end = start + h.old_count.max(1);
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
        let p = self.theme.palette();
        let t = self.theme.tokens();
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
                    let deleted: Vec<_> = (deleted_start..deleted_end).collect();
                    let added: Vec<_> = (added_start..added_end).collect();
                    for (deleted, added) in align_replacements(&deleted, &added, &self.lines) {
                        let (Some(deleted), Some(added)) = (deleted, added) else {
                            continue;
                        };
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
        let width = if self.diff_style == DiffStyle::Bridge {
            (self.viewport_width - px(bridge::BRIDGE_GUTTER_WIDTH)) / 2.
                - px(bridge::BRIDGE_NUMBER_WIDTH + 24.)
        } else if effective_side_by_side {
            (self.viewport_width - px(12. + 1.)) / 2. - px(50. + 8.)
        } else {
            self.viewport_width - px(12. + 6. + 88. + 8.)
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

impl DiffCard {
    fn finish_selection(&mut self) {
        if let Some(selection) = &mut self.selection {
            selection.dragging = false;
        }
    }

    fn handle_selection_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key == "c"
            && (key.modifiers.control || key.modifiers.platform)
            && !key.modifiers.alt
            && !key.modifiers.shift
            && let Some(text) = self.selected_text()
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            cx.stop_propagation();
        }
    }

    fn handle_selection_mouse_down(
        &mut self,
        hits: &DiffTextHits,
        event: &gpui::MouseDownEvent,
        selection_focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = ClickSelectionMode::from_click_count(event.click_count);
        self.selection =
            hit_diff_text(hits, event.position, None).map(|(old, (row, offset), source)| {
                selection_focus.focus(window, cx);
                let unit = DiffSelection::unit_for(row, offset, &source, mode);
                if mode == ClickSelectionMode::Char
                    && event.modifiers.shift
                    && let Some(existing) = &self.selection
                    && existing.old == old
                {
                    DiffSelection {
                        old,
                        anchor: existing.anchor,
                        head: unit,
                        mode: ClickSelectionMode::Char,
                        dragging: true,
                    }
                } else {
                    DiffSelection {
                        old,
                        anchor: unit,
                        head: unit,
                        mode,
                        dragging: true,
                    }
                }
            });
        cx.notify();
    }

    fn handle_selection_mouse_move(
        &mut self,
        hits: &DiffTextHits,
        event: &gpui::MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = &mut self.selection
            && selection.dragging
            && let Some((_, (row, offset), source)) =
                hit_diff_text(hits, event.position, Some(selection.old))
        {
            let unit = DiffSelection::unit_for(row, offset, &source, selection.mode);
            if selection.head != unit {
                selection.head = unit;
                cx.notify();
            }
        }
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.selection.as_ref()?;
        if selection.is_empty() {
            return None;
        }
        let (start, end) = selection.span();
        if self.diff_style == DiffStyle::Bridge {
            let bridge = self.bridge.as_ref()?;
            let rows = if selection.old {
                &bridge.left_rows
            } else {
                &bridge.right_rows
            };
            let mut text = String::new();
            for (row_index, row) in (start.0..=end.0).zip(&rows[start.0..=end.0]) {
                let index = match row {
                    bridge::BridgeRow::Line { index, .. } => Some(*index),
                    bridge::BridgeRow::Whitespace { old, new } => {
                        Some(if selection.old { *old } else { *new })
                    }
                    bridge::BridgeRow::Fold { .. } => None,
                };
                if let Some(index) = index {
                    let source = &self.lines[index].text;
                    let range = selection.range(row_index, source.len())?;
                    if row_index != start.0 {
                        text.push('\n');
                    }
                    text.push_str(&source[range]);
                }
            }
            return Some(text);
        }
        let rows = self.rows.as_ref()?;
        let mut text = String::new();
        for (row_index, row) in (start.0..=end.0).zip(&rows[start.0..=end.0]) {
            let index = match row {
                Row::Line(index) | Row::Whitespace(_, index) => Some(*index),
                Row::Pair(old, new) => {
                    if selection.old {
                        *old
                    } else {
                        *new
                    }
                }
                Row::Hunk { .. } => None,
            };
            if let Some(index) = index {
                let source = &self.lines[index].text;
                let range = selection.range(row_index, source.len())?;
                if row_index != start.0 {
                    text.push('\n');
                }
                text.push_str(&source[range]);
            }
        }
        Some(text)
    }

    fn line_selection(
        &self,
        hits: &DiffTextHits,
        row: usize,
        old: bool,
        index: usize,
        colors: CodeColors,
    ) -> Option<DiffLineSelection> {
        let source = self.lines[index].text.clone();
        let range = self
            .selection
            .as_ref()
            .filter(|selection| selection.old == old && !selection.is_empty())
            .and_then(|selection| selection.range(row, source.len()));
        Some(DiffLineSelection {
            hits: hits.clone(),
            key: (row, old),
            source,
            range,
            color: colors.selection,
        })
    }

    fn shape_diff_row_line(
        &mut self,
        index: usize,
        colors: CodeColors,
        diff_colors: DiffColors,
        wrap_width: Pixels,
        advance: Pixels,
        window: &Window,
    ) -> bool {
        let prev = self.visual_lines_for(index, advance, Some(wrap_width));
        let (display_text, runs) = self.line_display_and_runs(index, colors, diff_colors);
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

    #[allow(clippy::too_many_arguments)]
    fn split_cell(
        &mut self,
        index: Option<usize>,
        location: (usize, bool),
        row_height: f32,
        wrap_width: Option<Pixels>,
        hits: &DiffTextHits,
        colors: CodeColors,
        palette: DiffColors,
        window: &Window,
        owner: gpui::EntityId,
    ) -> gpui::Div {
        let (row_index, old) = location;
        let mut cell = div()
            .flex_1()
            .min_w_0()
            .h(px(row_height))
            .flex()
            .overflow_hidden();
        let Some(index) = index else {
            let fill = if self.theme == ThemePreset::DarkMidnight {
                if old {
                    crate::theme::midnight::OPPOSITE_ADDITION
                } else {
                    crate::theme::midnight::OPPOSITE_DELETION
                }
            } else if self.theme == ThemePreset::JetBrainsDark {
                if old {
                    crate::theme::jetbrains::OPPOSITE_ADDITION
                } else {
                    crate::theme::jetbrains::OPPOSITE_DELETION
                }
            } else if self.theme == ThemePreset::JetBrainsLight {
                if old {
                    crate::theme::jetbrains::LIGHT_OPPOSITE_ADDITION
                } else {
                    crate::theme::jetbrains::LIGHT_OPPOSITE_DELETION
                }
            } else {
                palette.expander_bg
            };
            return cell.bg(rgb(fill));
        };
        let line = &self.lines[index];
        let old_number = line.old_number;
        let new_number = line.new_number;
        let whitespace_only = self.whitespace_pairs.contains(&index);
        let hidden_whitespace = whitespace_only && self.hide_whitespace;
        let background = if hidden_whitespace {
            None
        } else if whitespace_only {
            Some(palette.whitespace_row)
        } else {
            match line.kind {
                DiffLineKind::Deleted => Some(palette.deleted_row),
                DiffLineKind::Added => Some(palette.added_row),
                DiffLineKind::Context => None,
            }
        };
        let (display_text, runs) = self.line_display_and_runs(index, colors, palette);
        let shaped = wrap_width
            .map(|width| self.ensure_shaped_line(index, &display_text, &runs, Some(width), window));
        cell = cell.when_some(background, |cell, background| cell.bg(rgb(background)));
        cell.child(
            div()
                .w(px(50.))
                .flex_shrink_0()
                .pr(px(10.))
                .text_align(TextAlign::Right)
                .text_size(px(12.))
                .line_height(px(LINE_HEIGHT))
                .text_color(rgb(palette.number))
                .child(
                    (if old { old_number } else { new_number })
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .when(self.soft_wrap, |d| d.pr(px(8.)))
                .cursor(gpui::CursorStyle::IBeam)
                .line_height(px(LINE_HEIGHT))
                .child(DiffLineElement {
                    runs,
                    selection: self.line_selection(hits, row_index, old, index, colors),
                    text: display_text,
                    shaped,
                    horizontal: (!self.soft_wrap).then(|| self.horizontal_scroll.clone()),
                    measurement: (!self.soft_wrap).then(|| (self.measured_width.clone(), owner)),
                }),
        )
    }
}

impl Render for DiffCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection_focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let theme = self.theme;
        let p = theme.palette();
        let colors = CodeColors::for_theme(theme);
        let diff_colors = DiffColors::for_theme(theme);
        let (adds, dels) = self.stats();

        let header = div()
            .id("glass-diff-card-header")
            .debug_selector(|| "diff-card-header".into())
            .w_full()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(9.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_body(cx)))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::for_language(&self.language).render(15.)),
            )
            .child(
                div()
                    .id("diff-card-title")
                    .debug_selector(|| "diff-card-title".into())
                    .flex_shrink_0()
                    .text_size(px(13.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.name.clone())
                    .when(self.title_clickable, |title| {
                        title
                            .cursor_pointer()
                            .hover(|title| title.text_color(rgb(p.accent)))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(DiffCardEvent::TitleClicked);
                            }))
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(p.text_muted))
                    .child(crate::paths::display_path(self.path.as_ref())),
            )
            .child(div().flex_1())
            .when(self.whitespace_changed_pairs() > 0, |header| {
                header.child(
                    div()
                        .id("diff-card-whitespace-toggle")
                        .debug_selector(|| "diff-card-whitespace-toggle".into())
                        .flex_shrink_0()
                        .h(px(22.))
                        .px(px(9.))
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
                        .hover(|style| style.text_color(rgb(p.accent)))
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
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(rgb(diff_colors.added_marker))
                    .child(format!("+{adds}")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(rgb(diff_colors.deleted_marker))
                    .child(format!("-{dels}")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::disclosure(13., self.body_visible)),
            );

        let mut root = div()
            .id("glass-diff-card")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.surface))
            .overflow_hidden()
            .font_family(crate::code_font::family())
            .text_size(px(13.))
            .when(self.header_visible, |root| root.child(header))
            .when(self.fill_height, |root| root.flex_1().min_h_0());

        if self.body_visible {
            let effective_side_by_side = self.diff_style == DiffStyle::Split || self.side_by_side;
            let mut code_font = window.text_style().font();
            code_font.family = crate::code_font::family();
            let font = window.text_system().resolve_font(&code_font);
            let advance = window
                .text_system()
                .advance(font, px(13.), '0')
                .map_or(px(8.), |advance| advance.width);
            let text_extent = if self.diff_style == DiffStyle::Bridge {
                ((self.viewport_width - px(bridge::BRIDGE_GUTTER_WIDTH)) / 2.
                    - px(bridge::BRIDGE_NUMBER_WIDTH + 16.))
                .max(px(1.))
            } else {
                ((self.viewport_width - px(12.)) / if effective_side_by_side { 2. } else { 1. }
                    - px(if effective_side_by_side { 50. } else { 94. }))
                .max(px(1.))
            };
            let maximum = if !self.soft_wrap && self.viewport_width > px(0.) {
                ((advance * self.max_columns as f32).max(self.measured_width.get()) + px(16.)
                    - text_extent)
                    .max(px(0.))
            } else {
                px(0.)
            };
            self.horizontal_scroll.set_offset(gpui::point(
                self.horizontal_scroll.offset().x.clamp(-maximum, px(0.)),
                px(0.),
            ));
            if self.diff_style == DiffStyle::Bridge {
                let bridge_body = self.render_bridge_body(
                    window,
                    cx,
                    selection_focus,
                    colors,
                    diff_colors,
                    advance,
                    maximum,
                );
                return root.child(bridge_body);
            }
            if effective_side_by_side {
                root = root.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(div().flex_1().min_w_0().px_3().py_2().child("修改前"))
                        .child(div().flex_1().min_w_0().px_3().py_2().child("修改后")),
                );
            } else {
                let mut headings = div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .pl(px(6.))
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted));
                for label in ["旧行", "新行"] {
                    headings = headings.child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .pr(px(10.))
                            .text_align(TextAlign::Right)
                            .child(label),
                    );
                }
                root = root.child(headings);
            }
            let wrap_width = self.wrap_width(effective_side_by_side);
            let wrap_px = wrap_width.map_or(0, |w| f32::from(w).floor() as u32);
            if self.wrap_width_px != wrap_px || self.rows.is_none() {
                if self.wrap_width_px != wrap_px {
                    self.wrap_width_px = wrap_px;
                    self.shaped_lines.clear();
                    self.measured_visual_lines.clear();
                }
                self.rebuild_row_offsets(advance, wrap_width);
            }
            let (rows, mut visible) = self.visible_rows();
            if self.soft_wrap
                && let Some(wrap_width) = wrap_width
            {
                for _ in 0..2 {
                    let mut changed = false;
                    for row in rows[visible.clone()].iter() {
                        match *row {
                            Row::Line(index) | Row::Whitespace(_, index) => {
                                changed |= self.shape_diff_row_line(
                                    index,
                                    colors,
                                    diff_colors,
                                    wrap_width,
                                    advance,
                                    window,
                                );
                            }
                            Row::Pair(left, right) => {
                                if let Some(index) = left {
                                    changed |= self.shape_diff_row_line(
                                        index,
                                        colors,
                                        diff_colors,
                                        wrap_width,
                                        advance,
                                        window,
                                    );
                                }
                                if let Some(index) = right {
                                    changed |= self.shape_diff_row_line(
                                        index,
                                        colors,
                                        diff_colors,
                                        wrap_width,
                                        advance,
                                        window,
                                    );
                                }
                            }
                            Row::Hunk { .. } => {}
                        }
                    }
                    if !changed {
                        break;
                    }
                    self.rebuild_row_offsets(advance, Some(wrap_width));
                    visible = self.visible_rows().1;
                }
            }
            let hits = DiffTextHits::default();
            let down_hits = hits.clone();
            let move_hits = hits.clone();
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
                );
            let paint_offset = self.scroll.offset();
            let card = cx.entity();
            let mut body = body
                .on_children_prepainted(move |_, _, cx| {
                    card.update(cx, |this, cx| {
                        let width = this.scroll.bounds().size.width;
                        if this.scroll.offset() != paint_offset || this.viewport_width != width {
                            this.viewport_width = width;
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    });
                })
                .id("glass-diff-card-body")
                .debug_selector(|| "glass-diff-card-body".into())
                .w_full()
                .pr(px(12.))
                .when(self.fill_height, |body| body.flex_1().min_h_0())
                .when(!self.fill_height, |body| {
                    body.max_h(px(if effective_side_by_side {
                        (f32::from(window.viewport_size().height) - 220.).max(240.)
                    } else {
                        24. * LINE_HEIGHT
                    }))
                })
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .chain_scroll_y(&self.scroll)
                .flex()
                .flex_col();
            // Handle horizontal input inside the vertical scroll viewport, so
            // Shift+wheel is consumed before GPUI applies its vertical delta.
            let soft_wrap = self.soft_wrap;
            let mut content = div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .on_scroll_wheel(cx.listener(
                    move |this, event: &gpui::ScrollWheelEvent, _, cx| {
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
                            this.horizontal_scroll.set_offset(gpui::point(
                                (offset.x + horizontal).clamp(-maximum, px(0.)),
                                px(0.),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }
                    },
                ));
            let top = self.row_offsets.get(visible.start).copied().unwrap_or(0.);
            content = content.child(div().h(px(top)).flex_shrink_0());
            // Bound cached syntax runs as well as live UI elements.
            if self.runs.len() > 512 {
                self.runs.retain(|index, _| {
                    rows[visible.clone()].iter().any(|row| match row {
                        Row::Line(i) => i == index,
                        Row::Whitespace(_, i) => i == index,
                        Row::Pair(left, right) => {
                            left.as_ref() == Some(index) || right.as_ref() == Some(index)
                        }
                        Row::Hunk { .. } => false,
                    })
                });
            }
            if self.shaped_lines.len() > 512 {
                self.shaped_lines.retain(|index, _| {
                    rows[visible.clone()].iter().any(|row| match row {
                        Row::Line(i) => i == index,
                        Row::Whitespace(_, i) => i == index,
                        Row::Pair(left, right) => {
                            left.as_ref() == Some(index) || right.as_ref() == Some(index)
                        }
                        Row::Hunk { .. } => false,
                    })
                });
            }
            let mut hunk_pill_rows: HashMap<usize, DiffHunkAction> = HashMap::new();
            if !self.hunk_actions.is_empty() {
                let mut claimed = HashSet::new();
                for (r_idx, row) in rows.iter().enumerate() {
                    let (old_line, new_line, is_changed) = match *row {
                        Row::Line(idx) => {
                            let l = &self.lines[idx];
                            (l.old_number, l.new_number, l.kind != DiffLineKind::Context)
                        }
                        Row::Pair(left, right) => {
                            let old_l = left.and_then(|i| self.lines[i].old_number);
                            let new_l = right.and_then(|i| self.lines[i].new_number);
                            let changed = left.is_some_and(|i| {
                                self.lines[i].kind != DiffLineKind::Context
                            }) || right.is_some_and(|i| {
                                self.lines[i].kind != DiffLineKind::Context
                            });
                            (old_l, new_l, changed)
                        }
                        Row::Whitespace(_, _) | Row::Hunk { .. } => (None, None, false),
                    };
                    if is_changed
                        && let Some(action) = self.hunk_action_for_lines(old_line, new_line)
                        && claimed.insert(action.index)
                    {
                        hunk_pill_rows.insert(r_idx, action.clone());
                    }
                }
            }
            for (row_index, row) in (visible.clone()).zip(rows[visible.clone()].iter().cloned()) {
                let row_height = (self
                    .row_offsets
                    .get(row_index + 1)
                    .copied()
                    .unwrap_or(LINE_HEIGHT)
                    - self.row_offsets.get(row_index).copied().unwrap_or(0.))
                .max(LINE_HEIGHT);
                match row {
                    Row::Pair(left, right) => {
                        let left = self.split_cell(
                            left,
                            (row_index, true),
                            row_height,
                            wrap_width,
                            &hits,
                            colors,
                            diff_colors,
                            window,
                            cx.entity_id(),
                        );
                        let right = self.split_cell(
                            right,
                            (row_index, false),
                            row_height,
                            wrap_width,
                            &hits,
                            colors,
                            diff_colors,
                            window,
                            cx.entity_id(),
                        );
                        let mut pair_row = div()
                            .relative()
                            .w_full()
                            .h(px(row_height))
                            .flex_shrink_0()
                            .flex()
                            .child(left.border_r_1().border_color(rgb(p.border)))
                            .child(right);
                        if let Some(action) = hunk_pill_rows.get(&row_index) {
                            pair_row = pair_row.child(
                                self.render_hunk_action_pill(action, "split", cx)
                                    .absolute()
                                    .right(px(12.))
                                    .top(px(1.)),
                            );
                        }
                        content = content.child(pair_row);
                    }
                    Row::Line(index) | Row::Whitespace(_, index) => {
                        let line = &self.lines[index];
                        let new_number = line.new_number;
                        let whitespace_only = self.whitespace_pairs.contains(&index);
                        let hidden_whitespace = whitespace_only && self.hide_whitespace;
                        let tint = if hidden_whitespace {
                            None
                        } else if whitespace_only {
                            Some(rgb(diff_colors.whitespace_row))
                        } else {
                            match line.kind {
                                DiffLineKind::Context => None,
                                DiffLineKind::Added => Some(rgb(diff_colors.added_row)),
                                DiffLineKind::Deleted => Some(rgb(diff_colors.deleted_row)),
                            }
                        };
                        let old_number = match row {
                            Row::Whitespace(old, _) => self.lines[old].old_number,
                            _ => line.old_number,
                        };
                        let marker = match line.kind {
                            _ if hidden_whitespace => None,
                            DiffLineKind::Added => Some(if whitespace_only {
                                diff_colors.whitespace_marker
                            } else {
                                diff_colors.added_marker
                            }),
                            DiffLineKind::Deleted => Some(if whitespace_only {
                                diff_colors.whitespace_marker
                            } else {
                                diff_colors.deleted_marker
                            }),
                            DiffLineKind::Context => None,
                        };
                        let (display_text, runs) =
                            self.line_display_and_runs(index, colors, diff_colors);
                        let shaped = wrap_width.map(|width| {
                            self.ensure_shaped_line(index, &display_text, &runs, Some(width), window)
                        });
                        let mut row = div()
                            .w_full()
                            .h(px(row_height))
                            .flex_shrink_0()
                            .flex()
                            .when_some(tint, |row: gpui::Div, tint| row.bg(tint));
                        if let Some(color) = marker {
                            let bar = div()
                                .w(px(6.))
                                .h_full()
                                .flex_shrink_0()
                                .border_l_3()
                                .border_color(rgb(color));
                            row = row.child(bar);
                        } else {
                            row = row.child(div().w(px(6.)).h_full().flex_shrink_0());
                        }
                        for number in [old_number, new_number] {
                            row = row.child(
                                div()
                                    .w(px(44.))
                                    .flex_shrink_0()
                                    .pr(px(10.))
                                    .text_align(TextAlign::Right)
                                    .text_size(px(12.))
                                    .line_height(px(LINE_HEIGHT))
                                    .text_color(rgb(diff_colors.number))
                                    .child(number.map(|n| n.to_string()).unwrap_or_default()),
                            );
                        }
                        row = row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .when(self.soft_wrap, |d| d.pr(px(8.)))
                                .cursor(gpui::CursorStyle::IBeam)
                                .line_height(px(LINE_HEIGHT))
                                .child(DiffLineElement {
                                    runs,
                                    selection: self
                                        .line_selection(&hits, row_index, false, index, colors),
                                    text: display_text,
                                    shaped,
                                    horizontal: (!self.soft_wrap)
                                        .then(|| self.horizontal_scroll.clone()),
                                    measurement: (!self.soft_wrap)
                                        .then(|| (self.measured_width.clone(), cx.entity_id())),
                                }),
                        );
                        let mut row = row.relative();
                        if let Some(action) = hunk_pill_rows.get(&row_index) {
                            row = row.child(
                                self.render_hunk_action_pill(action, "unified", cx)
                                    .absolute()
                                    .right(px(12.))
                                    .top(px(1.)),
                            );
                        }
                        content = content.child(row);
                    }
                    Row::Hunk {
                        id,
                        count,
                        first,
                        whitespace_count,
                    } => {
                        let _ = first;
                        let all_label = if whitespace_count > 0 {
                            format!("+{count} lines ({whitespace_count} whitespace-only)")
                        } else {
                            format!("+{count} more lines")
                        };
                        let expand_all_pill = div()
                            .id(SharedString::from(format!("glass-diff-hunk-{id}")))
                            .debug_selector(move || format!("glass-diff-hunk-{id}"))
                            .h(px(24.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(diff_colors.expander_border))
                            .bg(rgb(p.surface))
                            .text_size(px(11.))
                            .font_family(".SystemUIFont")
                            .text_color(rgb(p.text_muted))
                            .hover(|style| {
                                style
                                    .bg(rgb(p.surface_subtle))
                                    .text_color(rgb(p.text))
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.expand_hunk_all(id, cx);
                            }))
                            .child(all_label);
                        let mut bar = div()
                            .my(px(2.))
                            .h(px(42.))
                            .flex_shrink_0()
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .border_t_1()
                            .border_b_1()
                            .border_color(rgb(diff_colors.expander_border))
                            .bg(rgb(diff_colors.expander_bg))
                            .child(expand_all_pill);
                        if count > CONTEXT_STEP {
                            let step = CONTEXT_STEP;
                            let step_btn = |kind: &'static str, down: bool| {
                                div()
                                    .id(SharedString::from(format!(
                                        "glass-diff-hunk-{id}-{kind}"
                                    )))
                                    .debug_selector(move || {
                                        format!("glass-diff-hunk-{id}-{kind}")
                                    })
                                    .h(px(18.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(diff_colors.expander_border))
                                    .bg(rgb(p.surface))
                                    .text_size(px(10.))
                                    .font_family(".SystemUIFont")
                                    .text_color(rgb(p.text_muted))
                                    .hover(|style| {
                                        style
                                            .bg(rgb(p.surface_subtle))
                                            .text_color(rgb(p.text))
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if down {
                                            this.expand_hunk_top(id, step, cx);
                                        } else {
                                            this.expand_hunk_bottom(id, step, cx);
                                        }
                                    }))
                                    .child(format!("+{step}"))
                            };
                            bar = bar.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(step_btn("top", true))
                                    .child(step_btn("bottom", false)),
                            );
                        }
                        content = content.child(bar);
                    }
                }
            }
            let bottom = self.row_offsets.last().copied().unwrap_or(0.)
                - self.row_offsets.get(visible.end).copied().unwrap_or(0.);
            content = content.child(div().h(px(bottom.max(0.))).flex_shrink_0());
            body = body.child(content);
            root = root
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
                });
        }
        root
    }
}

/// Builds paint runs for one diff row: syntax colors underneath, word-level
/// background tints on top. Runs are contiguous and cover the whole text.
fn line_runs(
    text: &str,
    language: &str,
    colors: CodeColors,
    word_ranges: Option<&[Range<usize>]>,
    word_bg: Option<u32>,
) -> Vec<TextRun> {
    let syntax = super::code_card::highlight_runs(text, language, colors);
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
fn is_whitespace_only_change(old: &str, new: &str) -> bool {
    old != new && old.split_whitespace().eq(new.split_whitespace())
}

/// Makes whitespace visible on de-emphasized rows so the exact spacing change
/// can be spotted at a glance: spaces render as `·`, tabs as `→`.
fn visualize_whitespace(text: &str) -> SharedString {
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
fn dim_runs(text: &str, color: u32) -> Vec<TextRun> {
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
fn window_font() -> gpui::Font {
    gpui::font(".SystemUIFont")
}

fn hit_diff_text(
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

struct DiffLineSelection {
    hits: DiffTextHits,
    key: (usize, bool),
    source: SharedString,
    range: Option<Range<usize>>,
    color: u32,
}

/// Paints one highlighted code line, including per-run background tints.
struct DiffLineElement {
    selection: Option<DiffLineSelection>,
    text: SharedString,
    runs: Vec<TextRun>,
    shaped: Option<Rc<EditorLine>>,
    horizontal: Option<ScrollHandle>,
    measurement: Option<(Rc<std::cell::Cell<Pixels>>, gpui::EntityId)>,
}

struct DiffLinePrepaint {
    line: Option<Rc<EditorLine>>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    #[gpui::test]
    fn drag_copies_original_text_in_unified_and_split_diffs(cx: &mut gpui::TestAppContext) {
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "text", "旧  value\nnext\n", "旧 value\nnext\n")
        });
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        window.run_until_parked();
        let drag = |window: &mut gpui::VisualTestContext, from_x: Pixels, to_x: Pixels| {
            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            let start = gpui::point(from_x, body.top() + px(LINE_HEIGHT / 2.));
            let end = gpui::point(to_x, start.y + px(LINE_HEIGHT));
            window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
        };

        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        drag(window, body.left() + px(94.), body.left() + px(250.));
        window.simulate_keystrokes("ctrl-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "旧 value\nnext"
        );

        card.update(window, |card, cx| card.set_side_by_side(true, cx));
        window.run_until_parked();
        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        drag(window, body.left() + px(50.), body.right() - px(20.));
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "旧  value\nnext"
        );
    }

    #[gpui::test]
    fn background_preparation_installs_cached_rows_and_keeps_virtual_rendering(
        cx: &mut gpui::TestAppContext,
    ) {
        let prepared = std::thread::spawn(|| {
            let old = "context: original value\n".repeat(100_000);
            let new = format!("{old}changed: yes\n");
            DiffCard::prepare(diff_lines(&old, &new), true)
        })
        .join()
        .unwrap();
        assert_eq!(prepared.totals, (1, 0));
        assert!(
            prepared.rows.len() < 20,
            "unchanged context stays collapsed"
        );
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::from_prepared(cx, "yaml", prepared).side_by_side(true)
        });
        card.read_with(window, |card, _| {
            assert_eq!(card.stats(), (1, 0));
            assert!(card.side_by_side);
            assert!(card.rows.is_some());
            assert!(card.runs.len() < 64);
            assert!(card.rendered_rows.len() < 64);
        });
    }

    #[gpui::test]
    fn fill_height_respects_host_height_instead_of_window_height(cx: &mut gpui::TestAppContext) {
        struct Host {
            card: gpui::Entity<DiffCard>,
            height: Pixels,
        }
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(600.))
                    .h(self.height)
                    .flex()
                    .flex_col()
                    .child(div().h(px(48.)).flex_shrink_0())
                    .child(self.card.clone())
                    .child(
                        div()
                            .debug_selector(|| "bounded-diff-footer".into())
                            .h(px(24.))
                            .flex_shrink_0(),
                    )
            }
        }
        let card = cx.new(|cx| {
            DiffCard::new(cx, "text", "", "changed\n".repeat(1000))
                .side_by_side(true)
                .fill_height(true)
                .header_visible(false)
        });
        let (host, window) = cx.add_window_view(|_, _| Host {
            card: card.clone(),
            height: px(260.),
        });
        for height in [260., 180., 420.] {
            host.update(window, |host, cx| {
                host.height = px(height);
                cx.notify();
            });
            window.run_until_parked();
            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            assert!(
                window
                    .debug_bounds("diff-card-horizontal-scrollbar")
                    .is_none()
            );
            let footer = window.debug_bounds("bounded-diff-footer").unwrap();
            assert!(body.size.height > px(20.));
            assert!(body.bottom() <= footer.top() + px(1.));
            assert!(footer.bottom() <= px(height) + px(1.));
            card.read_with(window, |card, _| {
                assert!(card.scroll.max_offset().y > px(1000.))
            });
        }
    }

    #[gpui::test]
    fn diff_scrollbars_reveal_long_lines_and_drag_virtual_rows_to_both_ends(
        cx: &mut gpui::TestAppContext,
    ) {
        let old = (0..300)
            .map(|i| format!("old_{i} = \"{}\";\n", "a".repeat(400)))
            .collect::<String>();
        let new = (0..300)
            .map(|i| format!("new_{i} = \"{}\";\n", "b".repeat(400)))
            .collect::<String>();
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", old, new)
                .side_by_side(true)
                .soft_wrap(false)
        });
        window.simulate_resize(gpui::size(px(800.), px(500.)));
        window.run_until_parked();
        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        let horizontal = window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .unwrap();
        let vertical = window.debug_bounds("diff-card-vertical-scrollbar").unwrap();
        assert_eq!(horizontal.size.height, px(12.));
        assert_eq!(vertical.size.width, px(12.));
        assert!(vertical.size.height > px(100.));
        window.simulate_event(gpui::ScrollWheelEvent {
            position: body.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert!(card.horizontal_scroll.offset().x < px(0.));
            assert_eq!(
                card.scroll.offset().y,
                px(0.),
                "Shift+wheel only scrolls horizontally"
            );
        });
        for (start, end, right) in [
            (
                horizontal.left() + px(3.),
                horizontal.right() + px(80.),
                true,
            ),
            (
                horizontal.right() - px(3.),
                horizontal.left() - px(80.),
                false,
            ),
        ] {
            let from = gpui::point(start, horizontal.center().y);
            let to = gpui::point(end, horizontal.center().y + px(35.));
            window.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
            card.read_with(window, |card, _| {
                if right {
                    assert!(card.horizontal_scroll.offset().x < px(-1000.));
                } else {
                    assert_eq!(card.horizontal_scroll.offset().x, px(0.));
                }
            });
        }
        for (start, end, bottom) in [
            (vertical.top() + px(3.), vertical.bottom() + px(80.), true),
            (vertical.bottom() - px(3.), vertical.top() - px(80.), false),
        ] {
            let from = gpui::point(vertical.center().x, start);
            let to = gpui::point(vertical.center().x + px(35.), end);
            window.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
            card.read_with(window, |card, _| {
                if bottom {
                    assert_eq!(card.rendered_rows.end, 300);
                    assert!(card.scroll.offset().y < px(-1000.));
                } else {
                    assert_eq!(card.scroll.offset().y, px(0.));
                }
                assert!(
                    card.rendered_rows.len() < 80,
                    "dragging keeps row virtualization"
                );
            });
        }
    }

    #[gpui::test]
    fn tabs_keep_indentation_and_source_offsets_in_diff_lines(cx: &mut gpui::TestAppContext) {
        let (_, window) =
            cx.add_window_view(|_, cx| DiffCard::new(cx, "go", "\treturn nil", "\t\treturn err"));
        window.update(|window, cx| {
            let text: SharedString = "\t \t中文 return".into();
            let mut element = DiffLineElement {
                selection: None,
                runs: dim_runs(&text, 0x555555),
                text: text.clone(),
                shaped: None,
                horizontal: None,
                measurement: None,
            };
            let mut spaces = DiffLineElement {
                selection: None,
                runs: dim_runs("        中文 return", 0x555555),
                text: "        中文 return".into(),
                shaped: None,
                horizontal: None,
                measurement: None,
            };
            let tabbed = element
                .prepaint(None, None, Bounds::default(), &mut (), window, cx)
                .line
                .unwrap();
            let spaced = spaces
                .prepaint(None, None, Bounds::default(), &mut (), window, cx)
                .line
                .unwrap();
            assert!(tabbed.x_for_index(1) > tabbed.x_for_index(0));
            assert_eq!(tabbed.x_for_index(3), spaced.x_for_index(8));
            assert_eq!(tabbed.len(), text.len());
            assert_eq!(
                element.text, text,
                "display expansion must not alter copy/source data"
            );
        });
    }

    #[gpui::test]
    fn clickable_title_emits_navigation_without_folding_diff(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", "old", "new")
                .name("src/main.rs")
                .title_clickable(true)
        });
        let count = Rc::new(Cell::new(0));
        let hits = count.clone();
        window.update(|_, cx| {
            cx.subscribe(&card, move |_, _: &DiffCardEvent, _| {
                hits.set(hits.get() + 1)
            })
            .detach()
        });
        let title = window.debug_bounds("diff-card-title").unwrap();
        window.simulate_click(title.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(count.get(), 1);
        card.read_with(window, |card, _| assert!(card.body_visible));
        let header = window.debug_bounds("diff-card-header").unwrap();
        window.simulate_click(
            gpui::point(header.right() - px(10.), header.center().y),
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        card.read_with(window, |card, _| assert!(!card.body_visible));
        assert_eq!(count.get(), 1);
    }

    #[gpui::test]
    fn long_diff_only_builds_visible_rows_reuses_highlights_and_scrolls_to_end(
        cx: &mut gpui::TestAppContext,
    ) {
        let text = (0..3000)
            .map(|index| format!("let item_{index} = {index};\n"))
            .collect::<String>();
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rust", "", text));
        window.run_until_parked();
        let rows = card.update(window, |card, cx| {
            assert!(card.rendered_rows.len() < 50);
            assert!(card.runs.len() < 50);
            assert!(card.scroll.max_offset().y > px(50_000.));
            let rows = card.rows.as_ref().unwrap().clone();
            cx.notify();
            rows
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("glass-diff-card-body").unwrap();
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.))),
            ..Default::default()
        });
        window.run_until_parked();
        card.update(window, |card, _| assert!(card.rendered_rows.start > 50));
        card.update(window, |card, cx| {
            assert!(Rc::ptr_eq(&rows, card.rows.as_ref().unwrap()));
            card.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.rendered_rows.end, 3000);
            assert!(card.rendered_rows.len() < 50);
            assert!(card.runs.contains_key(&2999));
            card.set_lines(Vec::new(), cx);
        });
        window.run_until_parked();
        card.update(window, |card, _| {
            assert_eq!(card.stats(), (0, 0));
            assert_eq!(card.row_offsets, vec![0.]);
            assert!(card.runs.is_empty());
        });
    }

    #[test]
    fn minified_word_diff_has_bounded_cost() {
        let old = "a + ".repeat(2000);
        let new = "b + ".repeat(2000);
        let (deleted, added) = changed_word_ranges(&old, &new);
        assert_eq!(deleted, vec![0..old.len()]);
        assert_eq!(added, vec![0..new.len()]);
    }

    #[test]
    fn diff_produces_context_and_pairs() {
        let old = "mod a;\npub use b::{One, Two};\nmod c;\n";
        let new = "mod a;\npub use b::{One, Two};\nmod d;\n\nmod e;\n";
        let lines = diff_lines(old, new);
        let kinds: Vec<DiffLineKind> = lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            vec![
                DiffLineKind::Context,
                DiffLineKind::Context,
                DiffLineKind::Deleted,
                DiffLineKind::Added,
                DiffLineKind::Added,
                DiffLineKind::Added,
            ]
        );
        // Context rows carry the new numbering; deleted keep the old one.
        assert_eq!(lines[0].new_number, Some(1));
        assert_eq!(lines[2].old_number, Some(3));
        assert_eq!(lines[3].new_number, Some(3));
        assert_eq!(lines[3].old_number, None);
    }

    #[test]
    fn side_by_side_aligns_replacements_and_pads_unequal_change_groups() {
        let lines = diff_lines("same\nold1\nold2\ntail\n", "same\nnew\ntail\nextra\n");
        let rows = split_rows((0..lines.len()).map(Row::Line).collect(), &lines);
        let pairs: Vec<_> = rows
            .into_iter()
            .map(|row| match row {
                Row::Pair(left, right) => (
                    left.map(|i| lines[i].text.to_string()),
                    right.map(|i| lines[i].text.to_string()),
                ),
                _ => panic!("expected paired lines"),
            })
            .collect();
        assert_eq!(
            pairs,
            vec![
                (Some("same".into()), Some("same".into())),
                (Some("old1".into()), Some("new".into())),
                (Some("old2".into()), None),
                (Some("tail".into()), Some("tail".into())),
                (None, Some("extra".into())),
            ]
        );
    }

    #[gpui::test]
    fn side_by_side_reuses_hunk_disclosures_and_virtualizes_rows(cx: &mut gpui::TestAppContext) {
        let old = (0..3000).map(|i| format!("line {i}\n")).collect::<String>();
        let new = old.replace("line 1500\n", "changed\n");
        let (card, window) =
            cx.add_window_view(|_, cx| DiffCard::new(cx, "text", old, new).side_by_side(true));
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert!(
                card.rows
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|row| matches!(row, Row::Hunk { .. }))
            );
            card.expand_all(cx);
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.rows.as_ref().unwrap().len(), 3000);
            assert!(card.rendered_rows.len() < 100);
            card.set_side_by_side(false, cx);
        });
        window.run_until_parked();
        card.update(window, |card, _| {
            assert!(
                card.rows
                    .as_ref()
                    .unwrap()
                    .iter()
                    .all(|row| matches!(row, Row::Line(_)))
            );
        });
    }

    #[test]
    fn word_ranges_mark_only_changed_tokens() {
        let (deleted, added) = changed_word_ranges("mod compound_input;", "mod select_field;");
        assert_eq!(deleted, vec![4..18]); // compound_input
        assert_eq!(added, vec![4..16]); // select_field
    }

    #[test]
    fn trailing_newline_yields_no_phantom_line() {
        let lines = diff_lines("a\n", "a\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].kind, DiffLineKind::Context);
    }

    #[test]
    fn whitespace_only_detection_ignores_spacing_but_not_content() {
        assert!(is_whitespace_only_change("let a  = 1;", "let a = 1;"));
        assert!(is_whitespace_only_change("\tx = y;", "        x = y;"));
        assert!(is_whitespace_only_change("a  b", "a b  "));
        // Identical text is not a change, and punctuation is content.
        assert!(!is_whitespace_only_change("let a = 1;", "let a = 1;"));
        assert!(!is_whitespace_only_change("a.b", "a,b"));
        assert!(!is_whitespace_only_change("let a = 1;", "let a = 2;"));
    }

    #[test]
    fn visualize_whitespace_marks_spaces_and_tabs() {
        assert_eq!(visualize_whitespace("a  b\tc"), "a··b→c");
    }

    #[gpui::test]
    fn alignment_changes_with_insertions_keep_pairs_and_source_numbers(
        cx: &mut gpui::TestAppContext,
    ) {
        // Reproduce the Go constant block: 47 realigned constants, with three
        // new definitions inserted at new lines 665..667 after 14 old entries.
        let prefix = (1..=650)
            .map(|i| format!("// context {i}\n"))
            .collect::<String>();
        let mut old = prefix.clone();
        let mut new = prefix;
        for i in 0..47 {
            old.push_str(&format!("\tMLangItem{i:<2} = \"item_{i}\"\n"));
            if i == 14 {
                for name in ["Layout", "VerticalSpacing", "HorizontalSpacing"] {
                    new.push_str(&format!("\tMLangContainer{name} = \"container_{name}\"\n"));
                }
            }
            new.push_str(&format!("\tMLangItem{i:<2}  = \"item_{i}\"\n"));
        }
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "go", old, new));
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.whitespace_changed_pairs(), 47);
            assert_eq!(card.stats(), (50, 47));
            let rows = unified_rows(&card.lines);
            assert_eq!(rows.len(), 700);
            let added: Vec<_> = rows
                .iter()
                .filter_map(|row| match row {
                    Row::Line(i) if card.lines[*i].kind == DiffLineKind::Added => {
                        card.lines[*i].new_number
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(added, vec![665, 666, 667]);
            assert!(rows.iter().any(|row| match *row {
                Row::Whitespace(old, new) =>
                    card.lines[old].old_number == Some(665)
                        && card.lines[new].new_number == Some(668),
                _ => false,
            }));
            let split = split_rows(rows, &card.lines);
            assert_eq!(split.len(), 700);
            assert_eq!(
                split
                    .iter()
                    .filter(|row| matches!(row, Row::Pair(None, Some(_))))
                    .count(),
                3
            );
            card.set_hide_whitespace(true, cx);
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert!(card.hunks().iter().any(
                |row| matches!(row, Row::Hunk { whitespace_count, .. } if *whitespace_count > 0)
            ));
            card.expand_all(cx);
            assert_eq!(card.hunks().len(), 700);
        });
    }

    #[test]
    fn normalized_alignment_handles_deletions_and_duplicate_lines() {
        let lines = diff_lines(
            "\t重复 = 1;\n\tremoved = 0;\n\t重复 = 1;\n\tlast = 2;\n",
            "\t重复  = 1;\n\t重复  = 1;\n\tlast  = 2;\n",
        );
        let rows = unified_rows(&lines);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows.iter()
                .filter(|row| matches!(row, Row::Whitespace(_, _)))
                .count(),
            3
        );
        assert!(
            rows.iter()
                .any(|row| matches!(row, Row::Line(i) if lines[*i].text.contains("removed")))
        );
        let split = split_rows(rows, &lines);
        assert_eq!(
            split
                .iter()
                .filter(|row| matches!(row, Row::Pair(Some(_), None)))
                .count(),
            1
        );
    }

    #[gpui::test]
    fn grouped_replacements_pair_positionally_for_whitespace_detection(
        cx: &mut gpui::TestAppContext,
    ) {
        // A whole-block replace emits D D A A; alignment pairs 0↔2 and 1↔3.
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(
                cx,
                "text",
                "alpha = 1;\nbeta = 2;\n",
                "alpha =  1;\ngamma = 3;\n",
            )
        });
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert_eq!(card.whitespace_changed_pairs(), 1);
            assert!(card.whitespace_pairs.contains(&0) && card.whitespace_pairs.contains(&2));
            assert!(!card.whitespace_pairs.contains(&1));
        });
    }

    #[gpui::test]
    fn whitespace_only_pairs_toggle_between_dimmed_and_context(cx: &mut gpui::TestAppContext) {
        let old = "keep\nalpha = 1;\nmid\nbeta = 2;\ntail\n";
        let new = "keep\nalpha =  1;\nmid\ngamma = 3;\ntail\n";
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "text", old, new));
        window.run_until_parked();
        card.update(window, |card, cx| {
            // Line 1/2 differ only in alignment; 3/4 rename a constant.
            assert_eq!(card.whitespace_changed_pairs(), 1);
            assert!(card.whitespace_pairs.contains(&1) && card.whitespace_pairs.contains(&2));
            let rows = card.rows.as_ref().unwrap().clone();
            assert!(rows.iter().any(|row| matches!(row, Row::Whitespace(1, 2))));
            assert_eq!(card.stats(), (2, 2));
            card.set_hide_whitespace(true, cx);
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            let rows = card.rows.as_ref().unwrap().clone();
            assert!(
                rows.iter()
                    .all(|row| !matches!(row, Row::Line(1) | Row::Line(2)))
            );
            assert!(rows.iter().any(|row| matches!(row, Row::Line(3))));
            // Formatting is retained as context, so hiding it never silently
            // drops source lines or loses the old/new origins.
            assert!(rows.iter().any(|row| matches!(row, Row::Whitespace(1, 2))));
            // Raw stats keep counting the whitespace churn.
            assert_eq!(card.stats(), (2, 2));
            card.set_hide_whitespace(false, cx);
        });
        window.run_until_parked();
        let pill = window.debug_bounds("diff-card-whitespace-toggle").unwrap();
        window.simulate_click(pill.center(), gpui::Modifiers::default());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert!(card.hide_whitespace_enabled());
            // The pill click must not fold the diff body.
            assert!(card.body_visible);
        });
    }

    #[test]
    fn bridge_layout_builds_compact_streams_and_syncs_scroll_monotonically() {
        let mut old = String::new();
        let mut new = String::new();
        // Leading context + pure insertion of 8 lines
        for i in 1..=6 {
            old.push_str(&format!("let line_{i} = {i};\n"));
            new.push_str(&format!("let line_{i} = {i};\n"));
        }
        for i in 1..=8 {
            new.push_str(&format!("let added_{i} = {i};\n"));
        }
        // Long unchanged context that creates a fold
        for i in 1..=20 {
            old.push_str(&format!("let middle_{i} = {i};\n"));
            new.push_str(&format!("let middle_{i} = {i};\n"));
        }
        // Replacement block + deletion block
        old.push_str("let old_value = 1;\nlet deleted_extra = 2;\n");
        new.push_str("let new_value = 99;\n");
        for i in 1..=6 {
            old.push_str(&format!("let tail_{i} = {i};\n"));
            new.push_str(&format!("let tail_{i} = {i};\n"));
        }

        let lines = diff_lines(&old, &new);
        let card = DiffCard::with_lines("rust".into(), lines);
        let hunks = card.hunks();
        let layout = bridge::BridgeLayout::build(&hunks, &card.lines, false);

        // Pure insertion must not add blank spacer rows to the left stream.
        let added_block = layout
            .blocks
            .iter()
            .find(|b| b.kind == bridge::BridgeBlockKind::Added)
            .expect("added block");
        assert_eq!(added_block.left_y.start, added_block.left_y.end);
        assert_eq!(
            (added_block.right_y.end - added_block.right_y.start).round(),
            (8. * LINE_HEIGHT).round()
        );
        // Modified block has 2 left lines and 1 right line.
        let mod_block = layout
            .blocks
            .iter()
            .find(|b| b.kind == bridge::BridgeBlockKind::Modified)
            .expect("modified block");
        assert_eq!(
            (mod_block.left_y.end - mod_block.left_y.start).round(),
            (2. * LINE_HEIGHT).round()
        );
        assert_eq!(
            (mod_block.right_y.end - mod_block.right_y.start).round(),
            LINE_HEIGHT.round()
        );

        let vh = 200.;
        let max_m = (layout.master_total - vh).max(0.);
        assert_eq!(layout.pane_scrolls(0., vh), (0., 0.));

        let mut prev = (0f32, 0f32);
        for step in 1..=10 {
            let y = max_m * (step as f32 / 10.);
            let current = layout.pane_scrolls(y, vh);
            assert!(current.0 >= prev.0 - 0.01);
            assert!(current.1 >= prev.1 - 0.01);
            prev = current;
        }
        let left_max = (layout.left_offsets.last().copied().unwrap_or(0.) - vh).max(0.);
        let right_max = (layout.right_offsets.last().copied().unwrap_or(0.) - vh).max(0.);
        let end = layout.pane_scrolls(max_m, vh);
        assert!((end.0 - left_max).abs() < 0.01);
        assert!((end.1 - right_max).abs() < 0.01);
    }

    #[gpui::test]
    fn bridge_diff_renders_curves_navigates_hunks_and_expands_folds(cx: &mut gpui::TestAppContext) {
        let mut old = String::new();
        let mut new = String::new();
        for i in 1..=4 {
            old.push_str(&format!("let head_{i} = {i};\n"));
            new.push_str(&format!("let head_{i} = {i};\n"));
        }
        new.push_str("let first_change = true;\n");
        for i in 1..=20 {
            old.push_str(&format!("let mid_{i} = {i};\n"));
            new.push_str(&format!("let mid_{i} = {i};\n"));
        }
        old.push_str("let old_second = 10;\n");
        new.push_str("let new_second = 20;\n");
        for i in 1..=4 {
            old.push_str(&format!("let end_{i} = {i};\n"));
            new.push_str(&format!("let end_{i} = {i};\n"));
        }

        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", old, new)
                .path("src/demo.rs")
                .left_title("HEAD")
                .right_title("工作区")
                .diff_style(DiffStyle::Bridge)
                .header_visible(false)
        });
        window.simulate_resize(gpui::size(px(1100.), px(720.)));
        window.run_until_parked();

        assert!(window.debug_bounds("diff-bridge-canvas").is_some());
        assert!(window.debug_bounds("diff-bridge-hunk-counter").is_some());

        let next = window
            .debug_bounds("diff-bridge-next-change")
            .expect("next change button");
        window.simulate_click(next.center(), gpui::Modifiers::default());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert_eq!(card.active_change, 1);
            assert!(card.scroll.offset().y <= px(0.));
        });

        let prev = window
            .debug_bounds("diff-bridge-prev-change")
            .expect("prev change button");
        window.simulate_click(prev.center(), gpui::Modifiers::default());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert_eq!(card.active_change, 0);
        });

        let fold = window
            .debug_bounds("diff-bridge-fold-left-0")
            .expect("folded context bar");
        let before_rows = card.read_with(window, |card, _| {
            card.bridge.as_ref().unwrap().left_rows.len()
        });
        window.simulate_click(fold.center(), gpui::Modifiers::default());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert!(card.expanded_hunks.get(&0).is_some_and(|e| e.all));
            assert!(card.bridge.as_ref().unwrap().left_rows.len() > before_rows);
        });
        assert!(window.debug_bounds("diff-bridge-fold-right-0").is_none());
    }

    #[test]
    fn bridge_snap_y_eliminates_fractional_dpi_row_drift() {
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let scroll = 37.3_f32;
            let mut prev_bottom = bridge::snap_y(-scroll, scale);
            for row in 0..120 {
                let raw_y0 = row as f32 * LINE_HEIGHT - scroll;
                let raw_y1 = (row + 1) as f32 * LINE_HEIGHT - scroll;
                let y0 = bridge::snap_y(raw_y0, scale);
                let y1 = bridge::snap_y(raw_y1, scale);
                assert!(
                    (y0 - prev_bottom).abs() < 1e-5,
                    "adjacent rows must share exact snapped boundary at scale {scale}"
                );
                assert!(
                    ((y1 - y0) * scale - ((y1 - y0) * scale).round()).abs() < 1e-3,
                    "row height must be an integer number of device pixels at scale {scale}"
                );
                prev_bottom = y1;
            }
            let expected_end = bridge::snap_y(120. * LINE_HEIGHT - scroll, scale);
            assert!(
                (prev_bottom - expected_end).abs() < 1e-5,
                "row 120 bottom must match block endpoint with zero drift at scale {scale}"
            );
        }
    }

    #[gpui::test]
    fn soft_wrap_wraps_long_lines_in_classic_split_and_bridge_without_horizontal_scrollbar(
        cx: &mut gpui::TestAppContext,
    ) {
        let old = format!(
            "let alpha_old = \"{}\";\nlet second = 2;\n",
            "word_old ".repeat(24)
        );
        let new = format!(
            "let alpha_new = \"{}\";\nlet second = 2;\n",
            "word_new ".repeat(24)
        );
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", old, new).header_visible(false)
        });
        window.simulate_resize(gpui::size(px(420.), px(520.)));
        window.run_until_parked();

        // Classic mode wraps and hides horizontal scrollbar
        assert!(
            window
                .debug_bounds("diff-card-horizontal-scrollbar")
                .is_none()
        );
        card.read_with(window, |card, _| {
            let total = card.row_offsets.last().copied().unwrap_or(0.);
            assert!(
                total > card.rows.as_ref().unwrap().len() as f32 * LINE_HEIGHT,
                "classic wrapped height {total} should exceed single-line row heights"
            );
        });

        // Dragging across wrapped sub-lines copies the unbroken source line
        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        let start = gpui::point(body.left() + px(110.), body.top() + px(LINE_HEIGHT * 0.5));
        let end = gpui::point(body.left() + px(220.), body.top() + px(LINE_HEIGHT * 1.5));
        window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
        window.run_until_parked();
        window.simulate_keystrokes("cmd-c");
        let copied = window.read_from_clipboard().unwrap().text().unwrap();
        assert!(!copied.contains('\n'), "soft wrap must not insert newlines");
        assert!(copied.contains("word_old"));

        // Split mode wraps without horizontal scrollbar
        card.update(window, |card, cx| {
            card.set_diff_style(DiffStyle::Split, cx);
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("diff-card-horizontal-scrollbar")
                .is_none()
        );
        card.read_with(window, |card, _| {
            let total = card.row_offsets.last().copied().unwrap_or(0.);
            assert!(
                total > card.rows.as_ref().unwrap().len() as f32 * LINE_HEIGHT,
                "split wrapped height {total} should exceed single-line row heights"
            );
        });

        // Bridge mode wraps and keeps ribbon blocks aligned with offsets
        card.update(window, |card, cx| {
            card.set_diff_style(DiffStyle::Bridge, cx);
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("diff-card-horizontal-scrollbar")
                .is_none()
        );
        card.read_with(window, |card, _| {
            let bridge = card.bridge.as_ref().expect("bridge layout");
            let left_total = bridge.left_offsets.last().copied().unwrap_or(0.);
            let right_total = bridge.right_offsets.last().copied().unwrap_or(0.);
            assert!(left_total > bridge.left_rows.len() as f32 * LINE_HEIGHT);
            assert!(right_total > bridge.right_rows.len() as f32 * LINE_HEIGHT);
            assert_eq!(bridge.blocks.last().unwrap().left_y.end, left_total);
            assert_eq!(bridge.blocks.last().unwrap().right_y.end, right_total);
        });
    }

    #[gpui::test]
    fn primary_changed_line_resolves_added_deleted_and_active_hunks(cx: &mut gpui::TestAppContext) {
        let old = (1..=30)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (1..=30)
            .map(|i| match i {
                10 => "line 10 modified".to_owned(),
                25 => "line 25 modified".to_owned(),
                _ => format!("line {i}"),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rs", old, new));
        window.run_until_parked();

        // Defaults to the first changed hunk (line 10).
        card.read_with(window, |card, _| {
            assert_eq!(card.primary_changed_line(), Some(10));
        });

        // Stepping to the second change hunk targets line 25.
        card.update(window, |card, _| {
            card.active_change = 1;
        });
        card.read_with(window, |card, _| {
            assert_eq!(card.primary_changed_line(), Some(25));
        });

        // Pure deletion maps to the adjacent new-file line.
        card.update(window, |card, cx| {
            card.set_diff("a\nb\nc\nd\n", "a\nc\nd\n", cx);
        });
        card.read_with(window, |card, _| {
            assert_eq!(card.primary_changed_line(), Some(2));
        });
    }

    #[gpui::test]
    fn partial_context_expansion_reveals_ten_lines_from_either_edge(cx: &mut gpui::TestAppContext) {
        let old = (1..=40)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (1..=40)
            .map(|i| {
                if i == 40 {
                    "line 40 modified".to_owned()
                } else {
                    format!("line {i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rs", old, new));
        window.simulate_resize(gpui::size(px(900.), px(900.)));
        window.run_until_parked();

        let hidden_count = |card: &DiffCard| {
            card.hunks().into_iter().find_map(|row| match row {
                Row::Hunk { count, .. } => Some(count),
                _ => None,
            })
        };

        let initial = card.read_with(window, |card, _| hidden_count(card)).unwrap();
        assert!(initial > CONTEXT_STEP * 2);

        let top_btn = window.debug_bounds("glass-diff-hunk-0-top").unwrap();
        window.simulate_click(top_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(
            card.read_with(window, |card, _| hidden_count(card)),
            Some(initial - CONTEXT_STEP)
        );

        let bottom_btn = window.debug_bounds("glass-diff-hunk-0-bottom").unwrap();
        window.simulate_click(bottom_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(
            card.read_with(window, |card, _| hidden_count(card)),
            Some(initial - CONTEXT_STEP * 2)
        );

        let expand_all = window.debug_bounds("glass-diff-hunk-0").unwrap();
        window.simulate_click(expand_all.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(card.read_with(window, |card, _| hidden_count(card)), None);
    }

    #[gpui::test]
    fn double_and_triple_click_select_word_and_line_across_diff_styles(
        cx: &mut gpui::TestAppContext,
    ) {
        let old = "    external_status_bar: bool,\n    next_document_id: u64,\n";
        let new = "    external_status_bar: bool,\n    next_document_id: usize,\n";
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", old, new).header_visible(false)
        });
        window.simulate_resize(gpui::size(px(1000.), px(400.)));

        for style in [DiffStyle::Classic, DiffStyle::Split, DiffStyle::Bridge] {
            card.update(window, |card, cx| {
                card.set_diff_style(style, cx);
                card.selection = None;
            });
            window.run_until_parked();

            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            let line0_y = body.top() + px(LINE_HEIGHT / 2.);
            let line1_y = line0_y + px(LINE_HEIGHT);
            let text_x = match style {
                DiffStyle::Classic => body.left() + px(130.),
                DiffStyle::Split => body.left() + px(95.),
                DiffStyle::Bridge => body.left() + px(55.),
            };

            // Double click on `external_status_bar` selects the whole identifier.
            window.simulate_event(gpui::MouseDownEvent {
                position: gpui::point(text_x, line0_y),
                button: gpui::MouseButton::Left,
                click_count: 2,
                ..Default::default()
            });
            window.simulate_mouse_up(
                gpui::point(text_x, line0_y),
                gpui::MouseButton::Left,
                Default::default(),
            );
            window.run_until_parked();
            let selected_word = card.read_with(window, |card, _| card.selected_text());
            assert_eq!(
                selected_word.as_deref(),
                Some("external_status_bar"),
                "double-click should select identifier in {style:?}"
            );
            window.simulate_keystrokes("cmd-c");
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                "external_status_bar"
            );

            // Triple click on row 0 selects the full row; dragging to row 1 extends to both full rows.
            window.simulate_event(gpui::MouseDownEvent {
                position: gpui::point(text_x, line0_y),
                button: gpui::MouseButton::Left,
                click_count: 3,
                ..Default::default()
            });
            window.run_until_parked();
            let selected_line = card.read_with(window, |card, _| card.selected_text());
            assert_eq!(
                selected_line.as_deref(),
                Some("    external_status_bar: bool,"),
                "triple-click should select full line in {style:?}"
            );

            window.simulate_mouse_move(
                gpui::point(text_x, line1_y),
                gpui::MouseButton::Left,
                Default::default(),
            );
            window.simulate_mouse_up(
                gpui::point(text_x, line1_y),
                gpui::MouseButton::Left,
                Default::default(),
            );
            window.run_until_parked();
            let selected_lines = card.read_with(window, |card, _| card.selected_text());
            assert_eq!(
                selected_lines.as_deref(),
                Some("    external_status_bar: bool,\n    next_document_id: u64,"),
                "triple-click + drag should extend by full lines in {style:?}"
            );
        }
    }
}
