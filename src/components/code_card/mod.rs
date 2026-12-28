mod analysis;
mod settings;
mod source_syntax;
pub use analysis::{
    ClickSelectionMode, extend_click_selection, line_click_selection, line_word_range_at,
    text_click_selection,
};
use analysis::{
    active_symbol_for_occurrences, auto_closing_pair, find_identifier_occurrences,
    find_matching_bracket, is_closing_delimiter, is_empty_auto_pair, opening_pair_close,
    word_range_at_offset,
};
pub use settings::EditorFeatureSettings;
use settings::active_editor_settings;
#[cfg(feature = "markdown")]
use super::rich_text::{Format, RichText, file_link_color};
use super::text_completion::{CompletionKey, CompletionState, TextCompletion, completion_menu};
use super::text_reference::{TextReference, TextReferenceResolver, reference_colors, references};
use crate::theme::ThemePreset;
#[cfg(any(feature = "markdown", test))]
use gpui::AppContext;
use gpui::prelude::FluentBuilder;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use gpui::{
    App, Bounds, ColorExt, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, ScrollHandle, ShapedLine,
    SharedString, StatefulInteractiveElement, Style, Styled, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, div, fill, point, px, rgb, rgba, size,
};

actions!(
    glass_code_card,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Up,
        Down,
        SelectUp,
        SelectDown,
        Newline,
        Indent,
        Undo,
        Redo,
        Continue,
        SoftNewline,
        RichBold,
        RichItalic,
        QuoteSelection,
        ExpandSelection,
        ShrinkSelection,
    ]
);

/// Register once to enable code editing and clipboard shortcuts.
pub fn bind_code_card_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-shift-l", QuoteSelection, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-shift-l", QuoteSelection, Some("GlassCodeCard")),
        KeyBinding::new("alt-shift-up", ExpandSelection, Some("GlassCodeCard")),
        KeyBinding::new("alt-shift-down", ShrinkSelection, Some("GlassCodeCard")),
        KeyBinding::new("cmd-b", RichBold, Some("GlassCodeCard")),
        KeyBinding::new("cmd-i", RichItalic, Some("GlassCodeCard")),
        KeyBinding::new("backspace", Backspace, Some("GlassCodeCard")),
        KeyBinding::new("delete", Delete, Some("GlassCodeCard")),
        KeyBinding::new("left", Left, Some("GlassCodeCard")),
        KeyBinding::new("right", Right, Some("GlassCodeCard")),
        KeyBinding::new("shift-left", SelectLeft, Some("GlassCodeCard")),
        KeyBinding::new("shift-right", SelectRight, Some("GlassCodeCard")),
        KeyBinding::new("cmd-a", SelectAll, Some("GlassCodeCard")),
        KeyBinding::new("home", Home, Some("GlassCodeCard")),
        KeyBinding::new("end", End, Some("GlassCodeCard")),
        KeyBinding::new("cmd-v", Paste, Some("GlassCodeCard")),
        KeyBinding::new("cmd-x", Cut, Some("GlassCodeCard")),
        KeyBinding::new("cmd-c", Copy, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-a", SelectAll, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-v", Paste, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-x", Cut, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-c", Copy, Some("GlassCodeCard")),
        KeyBinding::new("up", Up, Some("GlassCodeCard")),
        KeyBinding::new("down", Down, Some("GlassCodeCard")),
        KeyBinding::new("shift-up", SelectUp, Some("GlassCodeCard")),
        KeyBinding::new("shift-down", SelectDown, Some("GlassCodeCard")),
        KeyBinding::new("enter", Newline, Some("GlassCodeCard")),
        KeyBinding::new("shift-enter", SoftNewline, Some("GlassCodeCard")),
        KeyBinding::new("tab", Indent, Some("GlassCodeCard")),
        KeyBinding::new("cmd-z", Undo, Some("GlassCodeCard")),
        KeyBinding::new("cmd-shift-z", Redo, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-z", Undo, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("GlassCodeCard")),
        KeyBinding::new("cmd-enter", Continue, Some("GlassCodeCard")),
        KeyBinding::new("ctrl-enter", Continue, Some("GlassCodeCard")),
    ]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSelection {
    pub text: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SymbolAction {
    Definition,
    Implementation,
    References,
    CallHierarchy,
    Hover,
    SignatureHelp,
    Completion,
    Rename,
    CodeAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeDiagnosticSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeDiagnostic {
    pub range: Range<usize>,
    pub severity: CodeDiagnosticSeverity,
    pub message: SharedString,
}

pub(super) type SymbolHandler = Rc<dyn Fn(SymbolAction, SharedString, usize, &mut gpui::App)>;

/// Custom context-menu action contributed by the host or plugins to a `CodeCard` / `FilePreview`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorContextAction {
    pub id: SharedString,
    pub label: SharedString,
    pub requires_selection: bool,
}

/// Notifications for integrating source edits into the owning document.
#[derive(Clone, Debug)]
pub enum CodeCardEvent {
    QuoteRequested,
    CustomActionRequested(SharedString),
    HistoryRequested,
    SyncScrollToggled(bool),
    LinkActivated(SharedString),
    Changed(SharedString),
    LanguageChanged(SharedString),
    Focused,
    SelectionStarted {
        editor: gpui::EntityId,
        offset: usize,
        extend: bool,
    },
    FormatApplied,
    FormatRequested,
    ContinueAfter,
    Split {
        before: String,
        after: String,
    },
    MergePrevious,
    UndoRequested,
    RedoRequested,
    CommandKey(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaretKey {
    pub entity_id: gpui::EntityId,
    pub offset: usize,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct CaretMotion {
    from: gpui::Bounds<Pixels>,
    to: gpui::Bounds<Pixels>,
    started_at: std::time::Instant,
    last_activity_at: std::time::Instant,
    last_key: Option<CaretKey>,
    initialized: bool,
}

impl CaretMotion {
    pub(crate) const GLIDE_DURATION: std::time::Duration = std::time::Duration::from_millis(85);
    pub(crate) const BLINK_IDLE_DELAY: std::time::Duration = std::time::Duration::from_millis(520);
    const BLINK_PERIOD_SECS: f32 = 1.1;
    const MAX_GLIDE_DISTANCE: f32 = 240.0;

    pub(crate) fn new() -> Self {
        let now = std::time::Instant::now();
        let zero = gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(0.), px(0.)));
        Self {
            from: zero,
            to: zero,
            started_at: now,
            last_activity_at: now,
            last_key: None,
            initialized: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.initialized = false;
        self.last_key = None;
    }

    fn current_bounds(&self, now: std::time::Instant) -> gpui::Bounds<Pixels> {
        if self.from == self.to {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        let t = (elapsed.as_secs_f32() / Self::GLIDE_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let lerp = |a: Pixels, b: Pixels| -> Pixels {
            let a = f32::from(a);
            let b = f32::from(b);
            px(a + (b - a) * eased)
        };
        gpui::Bounds::new(
            gpui::point(
                lerp(self.from.origin.x, self.to.origin.x),
                lerp(self.from.origin.y, self.to.origin.y),
            ),
            gpui::size(
                lerp(self.from.size.width, self.to.size.width),
                lerp(self.from.size.height, self.to.size.height),
            ),
        )
    }

    /// Resolve the animated caret bounds, opacity, and whether another animation
    /// frame should be requested.
    pub(crate) fn resolve(
        &mut self,
        key: CaretKey,
        target: gpui::Bounds<Pixels>,
        now: std::time::Instant,
        reduce_motion: bool,
    ) -> (gpui::Bounds<Pixels>, f32, bool) {
        if reduce_motion {
            self.from = target;
            self.to = target;
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
            self.initialized = true;
            return (target, 1.0, false);
        }

        if !self.initialized {
            self.from = target;
            self.to = target;
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
            self.initialized = true;
            return (target, 1.0, !cfg!(test));
        }

        if self.last_key == Some(key) {
            // Same logical caret: keep it locked to scroll/resize shifts with zero lag.
            if target != self.to {
                let dx = target.origin.x - self.to.origin.x;
                let dy = target.origin.y - self.to.origin.y;
                self.from.origin.x += dx;
                self.from.origin.y += dy;
                self.to = target;
            }
        } else {
            let current = self.current_bounds(now);
            let dx = f32::from(target.origin.x - current.origin.x);
            let dy = f32::from(target.origin.y - current.origin.y);
            let dist = dx.hypot(dy);
            if dist > Self::MAX_GLIDE_DISTANCE || dist < 0.5 {
                self.from = target;
                self.to = target;
            } else {
                self.from = current;
                self.to = target;
            }
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
        }

        let visual = self.current_bounds(now);
        let elapsed = now.saturating_duration_since(self.started_at);
        let gliding = self.from != self.to && elapsed < Self::GLIDE_DURATION;
        if !gliding {
            self.from = self.to;
        }

        let idle = now.saturating_duration_since(self.last_activity_at);
        let alpha = if idle < Self::BLINK_IDLE_DELAY || cfg!(test) {
            1.0
        } else {
            let blink_secs = (idle - Self::BLINK_IDLE_DELAY).as_secs_f32();
            let wave = 0.5 + 0.5 * (blink_secs * std::f32::consts::TAU / Self::BLINK_PERIOD_SECS).cos();
            0.16 + 0.84 * wave
        };

        let needs_next_frame = gliding || !cfg!(test);
        (visual, alpha, needs_next_frame)
    }
}

#[derive(Clone)]
struct Snapshot {
    content: SharedString,
    selection: Range<usize>,
}

#[derive(Clone, PartialEq)]
struct LineCacheKey {
    code_font: SharedString,
    content: SharedString,
    revision: u64,
    language: SharedString,
    font: gpui::Font,
    color: gpui::Hsla,
    font_size: Pixels,
    wrap_width: Pixels,
    dark: bool,
    theme: ThemePreset,
    prose: bool,
    inherit_style: bool,
    rich: bool,
    marked: Option<Range<usize>>,
    syntax_revision: u64,
}
struct ViewportCache {
    key: LineCacheKey,
    ranges: Vec<Range<usize>>,
    line_columns: Vec<usize>,
    folds: Option<HashMap<usize, super::json_folding::JsonFold>>,
    visible: Vec<usize>,
    fold_revision: u64,
    row_offsets: Vec<f32>,
    measured_visual_lines: HashMap<usize, usize>,
    wrap_width_px: u32,
    offsets_wrap_px: u32,
    offsets_fold_revision: u64,
    tokens: Vec<(Range<usize>, TokenKind)>,
    lines: HashMap<usize, EditorLine>,
    width: Pixels,
}
impl ViewportCache {
    fn visual_lines_for(&self, index: usize, advance: Pixels, wrap_width: Option<Pixels>) -> usize {
        let Some(wrap_width) = wrap_width else {
            return 1;
        };
        if let Some(&count) = self.measured_visual_lines.get(&index) {
            return count;
        }
        let cols = self.line_columns.get(index).copied().unwrap_or(0);
        estimate_wrapped_lines(cols, advance, wrap_width)
    }

    fn rebuild_row_offsets(&mut self, advance: Pixels, wrap_width: Option<Pixels>) {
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

    fn sync_wrapped_offsets(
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
    fn ensure_line(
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
fn token_slice(
    tokens: &[(Range<usize>, TokenKind)],
    range: Range<usize>,
) -> &[(Range<usize>, TokenKind)] {
    let from = tokens.partition_point(|(token, _)| token.end <= range.start);
    let to = tokens.partition_point(|(token, _)| token.start < range.end);
    &tokens[from..to.max(from)]
}
struct LineCache {
    key: LineCacheKey,
    lines: Rc<Vec<(usize, EditorLine)>>,
    width: Pixels,
}

/// Overlay reference colors without losing syntax runs, IME underlines, or UTF-8 offsets.
fn reference_runs(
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

#[derive(Default)]
struct WindowLayout {
    scrollbar_drag: Rc<std::cell::Cell<Option<Pixels>>>,
    vertical_scrollbar_drag: Rc<std::cell::Cell<Option<Pixels>>>,
    wrap_width: Pixels,
    line_cache: Option<LineCache>,
    viewport_cache: Option<ViewportCache>,
    viewport_scroll: gpui::UniformListScrollHandle,
    scroll: ScrollHandle,
    scroll_y: ScrollHandle,
    last_lines: Vec<(usize, EditorLine, Bounds<Pixels>)>,
}

/// An inline code editor with line numbers, restrained syntax colors and JSON validation.
/// Unknown fence languages render as plain text. Create with `cx.new(...)` and
/// subscribe to [`CodeCardEvent`] to integrate with a document.
pub struct CodeCard {
    pub(super) symbol_handler: Option<SymbolHandler>,
    menu_symbol: Option<usize>,
    scrollbar_drag: Rc<std::cell::Cell<Option<Pixels>>>,
    vertical_scrollbar_drag: Rc<std::cell::Cell<Option<Pixels>>>,
    active_window: Option<gpui::WindowId>,
    window_layouts: HashMap<gpui::WindowId, WindowLayout>,
    viewport: bool,
    soft_wrap: bool,
    json_folding: bool,
    collapsed_json: HashSet<usize>,
    fold_revision: u64,
    viewport_cache: Option<ViewportCache>,
    viewport_scroll: gpui::UniformListScrollHandle,
    layout_revision: u64,
    line_cache: Option<LineCache>,
    search_cache: Option<(SharedString, SharedString, Rc<Vec<Range<usize>>>)>,
    occurrence_cache: Option<(SharedString, SharedString, Rc<Vec<Range<usize>>>)>,
    semantic_occurrences: Option<(SharedString, Range<usize>, Rc<Vec<Range<usize>>>)>,
    diagnostics: Option<(SharedString, Rc<Vec<CodeDiagnostic>>)>,
    search_query: SharedString,
    active_search_match: Option<Range<usize>>,
    pending_reveal: Option<Range<usize>>,
    selected_lines: Option<(usize, usize)>,
    track_selected_line: bool,
    navigation_anchor: Option<usize>,
    focus_handle: FocusHandle,
    content: SharedString,
    language: SharedString,
    language_menu_open: bool,
    read_only: bool,
    format_action: bool,
    pub(super) external_formatter: Option<bool>,
    history_action: bool,
    split_sync_scroll: Option<bool>,
    line_annotations: Option<(SharedString, Rc<Vec<SharedString>>)>,
    selection_history: Vec<Range<usize>>,
    preview_links: bool,
    quote_context: bool,
    quote_label: SharedString,
    extra_context_actions: Vec<EditorContextAction>,
    context_menu: Option<(gpui::WindowId, gpui::Point<Pixels>)>,
    hovered_preview_link: bool,
    completions: CompletionState,
    reference_resolver: Option<TextReferenceResolver>,
    reference_cache: Option<(SharedString, Rc<Vec<TextReference>>)>,
    show_header: bool,
    inline_preview: Option<(usize, Option<u32>)>,
    prose: bool,
    inherit_style: bool,
    #[cfg(feature = "markdown")]
    rich: Option<RichText>,
    #[cfg(feature = "markdown")]
    link_editor: Option<Entity<CodeCard>>,
    /// Project root used to expand relative link destinations in tooltips.
    #[cfg(feature = "markdown")]
    link_root: Option<std::path::PathBuf>,
    #[cfg(feature = "markdown")]
    link_fallback_roots: Vec<std::path::PathBuf>,
    #[cfg(feature = "markdown")]
    link_tooltip_cache: std::cell::RefCell<std::collections::HashMap<String, String>>,
    wrap_width: Pixels,
    document_managed: bool,
    command_mode: bool,
    block_editing: bool,
    conflict_highlights: bool,
    caret_motion: std::cell::RefCell<CaretMotion>,
    shared_caret: Option<Rc<std::cell::RefCell<CaretMotion>>>,
    dark: bool,
    theme: ThemePreset,
    history: Vec<Snapshot>,
    future: Vec<Snapshot>,
    scroll: ScrollHandle,
    scroll_y: ScrollHandle,
    selected_range: Range<usize>,
    selection_reversed: bool,
    extra_selections: Vec<Range<usize>>,
    marked_range: Option<Range<usize>>,
    last_lines: Vec<(usize, EditorLine, Bounds<Pixels>)>,
    is_selecting: bool,
    selection_mode: ClickSelectionMode,
    selection_anchor_range: Range<usize>,
    document_selection: Option<Range<usize>>,
    source_highlight: Option<Range<usize>>,
    source_underline: Option<Range<usize>>,
    reveal_cursor: bool,
}

impl CodeCard {
    // Shared editor content can appear in several windows. Geometry and scroll
    // caches must remain local to each window to avoid resize/paint feedback.
    fn activate_window(&mut self, window: &Window, cx: &App) {
        let id = window.window_handle().window_id();
        let Some(previous) = self.active_window.replace(id) else {
            return;
        };
        if previous == id {
            return;
        }
        let open = cx
            .windows()
            .into_iter()
            .map(|window| window.window_id())
            .collect::<HashSet<_>>();
        self.window_layouts.retain(|id, _| open.contains(id));
        let mut layout = self.window_layouts.remove(&id).unwrap_or_default();
        std::mem::swap(&mut self.scrollbar_drag, &mut layout.scrollbar_drag);
        std::mem::swap(
            &mut self.vertical_scrollbar_drag,
            &mut layout.vertical_scrollbar_drag,
        );
        std::mem::swap(&mut self.wrap_width, &mut layout.wrap_width);
        std::mem::swap(&mut self.line_cache, &mut layout.line_cache);
        std::mem::swap(&mut self.viewport_cache, &mut layout.viewport_cache);
        std::mem::swap(&mut self.viewport_scroll, &mut layout.viewport_scroll);
        std::mem::swap(&mut self.scroll, &mut layout.scroll);
        std::mem::swap(&mut self.scroll_y, &mut layout.scroll_y);
        std::mem::swap(&mut self.last_lines, &mut layout.last_lines);
        if open.contains(&previous) {
            self.window_layouts.insert(previous, layout);
        }
    }
    /// Enable object/array folding in a read-only JSON viewport. Disabled by default.
    pub fn json_folding(mut self, enabled: bool) -> Self {
        self.json_folding = enabled;
        self
    }
    /// Temporarily disabling folding shows the full source while retaining folded blocks.
    pub fn set_json_folding(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.json_folding != enabled {
            self.json_folding = enabled;
            self.fold_revision = self.fold_revision.wrapping_add(1);
            cx.notify();
        }
    }
    fn toggle_json_fold(&mut self, line: usize, cx: &mut Context<Self>) {
        if !self.collapsed_json.remove(&line) {
            self.collapsed_json.insert(line);
        }
        self.fold_revision = self.fold_revision.wrapping_add(1);
        cx.notify();
    }
    /// Offer template expressions after `{{`; empty by default.
    pub fn set_completions(&mut self, items: Vec<TextCompletion>, cx: &mut Context<Self>) {
        if self.completions.set_items(items) {
            cx.notify();
        }
    }
    /// Highlight template expressions and show their resolved values (or errors) on hover.
    /// Display references never replace the source, selection, or clipboard contents.
    pub fn set_reference_resolver(
        &mut self,
        resolver: Option<TextReferenceResolver>,
        cx: &mut Context<Self>,
    ) {
        self.reference_resolver = resolver;
        self.reference_cache = None;
        self.layout_revision = self.layout_revision.wrapping_add(1);
        cx.notify();
    }

    fn resolved_references(&mut self) -> Rc<Vec<TextReference>> {
        if self.prose || self.reference_resolver.is_none() {
            return Rc::default();
        }
        if let Some((content, references)) = &self.reference_cache
            && content == &self.content
        {
            return references.clone();
        }
        let references = Rc::new(references(
            &self.content,
            self.reference_resolver.as_ref().unwrap(),
        ));
        self.reference_cache = Some((self.content.clone(), references.clone()));
        references
    }

    fn effective_theme(&self) -> ThemePreset {
        if self.dark {
            if self.theme.is_dark() {
                self.theme
            } else {
                ThemePreset::DarkObsidian
            }
        } else if !self.theme.is_dark() {
            self.theme
        } else {
            ThemePreset::Moonstone
        }
    }

    fn reference_theme(&self) -> ThemePreset {
        self.effective_theme()
    }

    fn reference_tooltips(
        content: &str,
        theme: ThemePreset,
        refs: &[TextReference],
        source_line: (usize, &EditorLine),
        inset: Pixels,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let (start, line) = source_line;
        let end = start + line.len();
        refs.iter()
            .filter_map(|reference| {
                let from = reference.range.start.max(start);
                let to = reference.range.end.min(end);
                if from >= to {
                    return None;
                }
                let expression = &content[reference.range.clone()];
                let label = match &reference.value {
                    Ok(value) => format!("{expression} → {value}"),
                    Err(error) => format!("{expression} · {error}"),
                };
                let rects = line.selection_rects(from - start..to - start, point(inset, px(0.)), height, false);
                let Some(rect) = rects.first() else {
                    return None;
                };
                let offset = reference.range.start;
                Some(
                    super::Tooltip::new(div().size_full(), label)
                        .theme(theme)
                        .render(cx)
                        .id(("code-reference", offset))
                        .debug_selector(move || format!("code-reference-{offset}").into())
                        .absolute()
                        .left(rect.left())
                        .top(rect.top())
                        .w(rect.size.width)
                        .h(height)
                        .into_any_element(),
                )
            })
            .collect()
    }
    /// Hover labels for inline links: the destination expanded to an absolute
    /// path so the reader can see where a relative link points.
    #[cfg(feature = "markdown")]
    fn link_tooltips(
        &self,
        rich: &super::rich_text::RichText,
        source_line: (usize, &EditorLine),
        inset: Pixels,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let (start, line) = source_line;
        let end = start + line.len();
        let label_color = self.effective_theme();
        let root = self.link_root.clone();
        rich.links()
            .filter_map(|(range, url)| {
                let from = range.start.max(start);
                let to = range.end.min(end);
                if from >= to {
                    return None;
                }
                let left = line.x_for_index(from - start);
                let width = line.x_for_index(to - start) - left;
                let label = self
                    .link_tooltip_cache
                    .borrow_mut()
                    .entry(url.to_owned())
                    .or_insert_with(|| {
                        link_tooltip_label(url, root.as_deref(), &self.link_fallback_roots)
                    })
                    .clone();
                let offset = range.start;
                let overlay = super::Tooltip::new(div().size_full(), label)
                    .theme(label_color)
                    .render(cx)
                    .id(("code-link", offset))
                    .debug_selector(move || format!("code-link-{offset}").into())
                    .absolute()
                    .left(inset + left)
                    .top_0()
                    .w(width)
                    .h(height)
                    .cursor_pointer();
                Some(overlay.into_any_element())
            })
            .collect()
    }

    fn handle_completion_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        if let Some(action) = self.completions.key(
            &self.content,
            &self.selected_range,
            self.marked_range.is_some(),
            key,
        ) {
            if let CompletionKey::Insert(range, text) = action {
                self.selected_range = range;
                self.replace_selection(&text, cx);
            }
            cx.stop_propagation();
            cx.notify();
            true
        } else {
            false
        }
    }
    fn choose_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || self.marked_range.is_some() {
            return;
        }
        if let Some(active) = self
            .completions
            .active(&self.content, &self.selected_range, false)
            && let Some(item) = active.items.get(index)
        {
            self.selected_range = active.range;
            self.replace_selection(&format!("{{{{{}}}}}", item.expression), cx);
            window.focus(&self.focus_handle, cx);
        }
    }
    fn completion_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = &event.keystroke.modifiers;
        if self.read_only
            || modifiers.platform
            || modifiers.control
            || modifiers.alt
            || modifiers.shift
        {
            return;
        }
        if self.handle_completion_key(&event.keystroke.key, cx) {
            window.prevent_default();
        }
    }

    #[cfg(test)]
    pub(super) fn wrapped_line_height_for_test(&self, index: usize) -> Option<Pixels> {
        self.last_lines
            .get(index)
            .map(|(_, _, bounds)| bounds.size.height)
    }

    #[cfg(all(test, feature = "markdown"))]
    pub(super) fn measured_widths(&self) -> (Pixels, Pixels, Pixels) {
        (
            self.scroll.bounds().size.width,
            self.wrap_width,
            self.line_cache.as_ref().map_or(px(0.), |cache| cache.width),
        )
    }
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Search decoration only; does not change content, text selection, or undo history.
    pub fn set_search_query(&mut self, query: impl Into<SharedString>, cx: &mut Context<Self>) {
        let query = query.into();
        if self.search_query != query {
            self.search_query = query;
            self.active_search_match = None;
            if self
                .pending_reveal
                .as_ref()
                .is_some_and(|hit| !hit.is_empty())
            {
                self.pending_reveal = None;
            }
            cx.notify();
        }
    }

    fn cached_search_matches(&mut self) -> Rc<Vec<Range<usize>>> {
        if self
            .search_cache
            .as_ref()
            .is_none_or(|(content, query, _)| {
                content != &self.content || query != &self.search_query
            })
        {
            self.search_cache = Some((
                self.content.clone(),
                self.search_query.clone(),
                Rc::new(super::search_highlight::match_ranges(
                    &self.content,
                    &self.search_query,
                )),
            ));
        }
        self.search_cache.as_ref().unwrap().2.clone()
    }

    fn cached_symbol_occurrences(&mut self, cx: &App) -> Rc<Vec<Range<usize>>> {
        if self.prose || !active_editor_settings(cx).highlight_symbol_occurrences {
            return Rc::new(Vec::new());
        }
        if let Some((content, range, matches)) = &self.semantic_occurrences
            && content == &self.content
            && range == &self.selected_range
            && !matches.is_empty()
        {
            return matches.clone();
        }
        let symbol = active_symbol_for_occurrences(&self.content, &self.selected_range)
            .unwrap_or_default();
        if symbol.is_empty() {
            return Rc::new(Vec::new());
        }
        if self
            .occurrence_cache
            .as_ref()
            .is_none_or(|(content, cached_symbol, _)| {
                content != &self.content || cached_symbol.as_ref() != symbol
            })
        {
            let symbol_shared: SharedString = symbol.to_owned().into();
            let matches = find_identifier_occurrences(&self.content, symbol);
            self.occurrence_cache = Some((
                self.content.clone(),
                symbol_shared,
                Rc::new(matches),
            ));
        }
        self.occurrence_cache.as_ref().unwrap().2.clone()
    }

    /// Number of case-insensitive matches in the current content.
    pub fn search_match_count(&mut self) -> usize {
        self.cached_search_matches().len()
    }

    /// Locate the first match on or after a one-based source line.
    pub fn reveal_search_at_line(&mut self, line: usize, cx: &mut Context<Self>) -> Option<usize> {
        let offset = self.source_line_start(line);
        let matches = self.cached_search_matches();
        if matches.is_empty() {
            return None;
        }
        let index = matches
            .partition_point(|range| range.start < offset)
            .min(matches.len() - 1);
        self.reveal_search_match(index, cx).then_some(index)
    }

    /// Highlight a zero-based match and reveal it in a viewport card, without
    /// moving keyboard focus or changing the text selection.
    pub fn reveal_search_match(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(range) = self.cached_search_matches().get(index).cloned() else {
            return false;
        };
        if self.track_selected_line {
            let line = self.source_line_at_offset(range.start);
            self.selected_lines = Some((line, line));
        }
        self.active_search_match = Some(range.clone());
        self.navigation_anchor = Some(range.start);
        self.pending_reveal = Some(range);
        cx.notify();
        true
    }

    pub fn new(
        cx: &mut Context<Self>,
        language: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        let content = value.into();
        let end = content.len();
        Self {
            symbol_handler: None,
            menu_symbol: None,
            active_window: None,
            window_layouts: HashMap::new(),
            viewport: false,
            soft_wrap: false,
            json_folding: false,
            collapsed_json: HashSet::new(),
            fold_revision: 0,
            viewport_cache: None,
            viewport_scroll: gpui::UniformListScrollHandle::default(),
            scrollbar_drag: Default::default(),
            vertical_scrollbar_drag: Default::default(),
            layout_revision: 0,
            line_cache: None,
            search_cache: None,
            occurrence_cache: None,
            semantic_occurrences: None,
            diagnostics: None,
            search_query: "".into(),
            active_search_match: None,
            pending_reveal: None,
            selected_lines: None,
            track_selected_line: false,
            navigation_anchor: Some(0),
            focus_handle: cx.focus_handle(),
            content,
            language: language.into(),
            language_menu_open: false,
            read_only: false,
            format_action: false,
            external_formatter: None,
            history_action: false,
            split_sync_scroll: None,
            line_annotations: None,
            selection_history: Vec::new(),
            preview_links: false,
            quote_context: false,
            quote_label: "引用选中内容".into(),
            extra_context_actions: Vec::new(),
            context_menu: None,
            hovered_preview_link: false,
            completions: CompletionState::default(),
            reference_resolver: None,
            reference_cache: None,
            show_header: true,
            inline_preview: None,
            prose: false,
            inherit_style: false,
            #[cfg(feature = "markdown")]
            rich: None,
            #[cfg(feature = "markdown")]
            link_editor: None,
            #[cfg(feature = "markdown")]
            link_root: None,
            #[cfg(feature = "markdown")]
            link_fallback_roots: Vec::new(),
            #[cfg(feature = "markdown")]
            link_tooltip_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            wrap_width: px(0.),
            document_managed: false,
            command_mode: false,
            block_editing: false,
            conflict_highlights: false,
            caret_motion: std::cell::RefCell::new(CaretMotion::new()),
            shared_caret: None,
            dark: false,
            theme: ThemePreset::default(),
            history: Vec::new(),
            future: Vec::new(),
            scroll: ScrollHandle::new(),
            scroll_y: ScrollHandle::new(),
            selected_range: end..end,
            selection_reversed: false,
            extra_selections: Vec::new(),
            marked_range: None,
            last_lines: Vec::new(),
            is_selecting: false,
            selection_mode: ClickSelectionMode::Char,
            selection_anchor_range: end..end,
            document_selection: None,
            source_highlight: None,
            source_underline: None,
            reveal_cursor: false,
        }
    }

    fn scroll_wheel(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_window(window, cx);
        if !event.modifiers.shift {
            return;
        }
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
        let horizontal = if delta.x != px(0.) { delta.x } else { delta.y };
        let offset = self.scroll.offset();
        let x = (offset.x + horizontal).clamp(-self.scroll.max_offset().x, px(0.));
        self.scroll.set_offset(point(x, px(0.)));
        cx.stop_propagation();
        if x != offset.x {
            cx.notify();
        }
    }

    #[cfg(feature = "markdown")]
    pub(super) fn rich_text(mut self, markdown: &str) -> Self {
        let rich = RichText::parse(markdown);
        self.content = rich.text.clone().into();
        self.selected_range = self.content.len()..self.content.len();
        self.rich = Some(rich);
        self.prose = true;
        self
    }

    /// Project root used to expand relative link destinations for tooltips.
    #[cfg(feature = "markdown")]
    pub(super) fn link_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.link_root = root;
        self
    }

    /// Fallback roots searched when a relative link does not exist under `link_root`.
    #[cfg(feature = "markdown")]
    pub(super) fn link_fallback_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.link_fallback_roots = roots;
        self
    }

    #[cfg(feature = "markdown")]
    pub(super) fn set_link_fallback_roots(
        &mut self,
        roots: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.link_fallback_roots != roots {
            self.link_fallback_roots = roots;
            self.link_tooltip_cache.borrow_mut().clear();
            cx.notify();
        }
    }

    /// Update a streamed preview without replacing its entity or scroll state.
    #[cfg(feature = "markdown")]
    pub(super) fn sync_rich_text(&mut self, markdown: &str, cx: &mut Context<Self>) {
        let rich = RichText::parse(markdown);
        if self.rich.as_ref() == Some(&rich) && self.content.as_ref() == rich.text {
            return;
        }
        self.content = rich.text.clone().into();
        let clamp = |offset: usize| {
            let mut offset = offset.min(self.content.len());
            while !self.content.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        self.selected_range = clamp(self.selected_range.start)..clamp(self.selected_range.end);
        self.rich = Some(rich);
        self.link_tooltip_cache.borrow_mut().clear();
        self.layout_revision += 1;
        self.line_cache = None;
        self.last_lines.clear();
        cx.notify();
    }
    #[cfg(feature = "markdown")]
    fn apply_format(
        &mut self,
        format: Option<Format>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || self.selected_range.is_empty() {
            return;
        }
        if let Some(rich) = &mut self.rich {
            cx.emit(CodeCardEvent::FormatApplied);
            rich.toggle(self.selected_range.clone(), format);
            self.link_editor = None;
            window.focus(&self.focus_handle, cx);
            self.changed(cx);
        }
    }
    fn rich_bold(&mut self, _: &RichBold, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown")]
        self.apply_format(Some(Format::Bold), window, cx);
        #[cfg(not(feature = "markdown"))]
        let _ = (window, cx);
    }
    fn rich_italic(&mut self, _: &RichItalic, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown")]
        self.apply_format(Some(Format::Italic), window, cx);
        #[cfg(not(feature = "markdown"))]
        let _ = (window, cx);
    }
    /// Borderless, soft-wrapped multiline editor for document blocks and cells.
    pub fn prose(mut self, value: bool) -> Self {
        self.prose = value;
        self
    }
    /// Inherit font size, weight, color, line height, and transparent background from parent styles.
    pub fn inherit_style(mut self, value: bool) -> Self {
        self.inherit_style = value;
        self
    }
    /// Switch between soft-wrapped prose and the code layout without changing content.
    pub fn set_prose(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.prose != value {
            self.prose = value;
            self.last_lines.clear();
            cx.notify();
        }
    }
    pub fn block_editing(mut self, value: bool) -> Self {
        self.block_editing = value;
        self
    }

    /// Highlight Git merge conflict markers inline with one-click resolution actions.
    pub fn conflict_highlights(mut self, value: bool) -> Self {
        self.conflict_highlights = value;
        self
    }

    pub fn set_conflict_editor(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.viewport != value || self.conflict_highlights != value {
            self.viewport = value;
            self.conflict_highlights = value;
            self.viewport_cache = None;
            cx.notify();
        }
    }
    pub fn selected_excerpt(&self) -> Option<CodeSelection> {
        let range = &self.selected_range;
        if range.is_empty() {
            return None;
        }
        let text = self.content.get(range.clone())?.to_owned();
        let start_line = self.content.as_bytes()[..range.start]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1;
        let end_line = self.content.as_bytes()[..range.end.saturating_sub(1)]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1;
        Some(CodeSelection {
            text,
            start_line,
            end_line,
        })
    }
    fn quote_selection(&mut self, _: &QuoteSelection, _: &mut Window, cx: &mut Context<Self>) {
        if self.quote_context && (!self.selected_range.is_empty() || !self.read_only) {
            self.context_menu = None;
            cx.emit(CodeCardEvent::QuoteRequested);
            cx.notify();
        }
    }

    /// Adds a quote action to the selection context menu; the host handles QuoteRequested.
    pub fn quote_context(mut self, enabled: bool) -> Self {
        self.quote_context = enabled;
        self
    }

    /// Set the menu label for the host's quote action.
    pub fn quote_label(mut self, label: impl Into<SharedString>) -> Self {
        self.quote_label = label.into();
        self
    }

    /// Attach plugin/host-contributed context menu actions shown below the quote action.
    pub fn extra_context_actions(mut self, actions: Vec<EditorContextAction>) -> Self {
        self.extra_context_actions = actions;
        self
    }

    /// Update extra context menu actions dynamically on a mounted `CodeCard`.
    pub fn set_extra_context_actions(
        &mut self,
        actions: Vec<EditorContextAction>,
        cx: &mut Context<Self>,
    ) {
        if self.extra_context_actions != actions {
            self.extra_context_actions = actions;
            cx.notify();
        }
    }

    fn on_context_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Embedded hosts may provide a domain-specific context menu (e.g.
        // JSONPath picking). Intercept right-click only when opted in.
        if !self.quote_context && !self.history_action && self.split_sync_scroll.is_none() {
            return;
        }
        self.activate_window(window, cx);
        self.menu_symbol = self
            .symbol_handler
            .as_ref()
            .and_then(|_| self.identifier_source_at(event.position))
            .map(|(_, offset)| offset);
        let offset = self.index_for_mouse_position(event.position);
        if !self.selected_range.contains(&offset) {
            self.move_to(offset, cx);
        }
        let items = self.context_menu_entries(cx);
        self.context_menu = None;
        if !super::open_context_popup(items, event.position, window, cx) {
            self.context_menu = Some((window.window_handle().window_id(), event.position));
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn apply_text_transform(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only || self.selected_range.is_empty() {
            return;
        }
        let range = self.selected_range.clone();
        let Some(selected) = self.content.get(range.clone()) else {
            return;
        };
        let Ok(formatted) = crate::text_transform::apply(id, selected) else {
            return;
        };
        if formatted == selected {
            return;
        }
        self.remember();
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            formatted,
            &self.content[range.end..]
        )
        .into();
        let end = range.start + formatted.len();
        self.selected_range = range.start..end;
        self.marked_range = None;
        self.changed(cx);
    }

    fn context_menu_entries(&self, cx: &Context<Self>) -> Vec<super::PopupMenuEntry> {
        use super::{PopupMenuAction, PopupMenuEntry};

        let selected = !self.selected_range.is_empty();
        let mut items = vec![
            PopupMenuAction::in_context("code-card-copy", "复制", cx, |this, window, cx| {
                this.copy(&Copy, window, cx);
                this.context_menu = None;
                cx.notify();
            })
            .enabled(selected)
            .command_key('c')
            .into(),
        ];
        if self.quote_context {
            items.push(
                PopupMenuAction::in_context(
                    "code-card-quote",
                    self.quote_label.clone(),
                    cx,
                    |this, window, cx| this.quote_selection(&QuoteSelection, window, cx),
                )
                .enabled(selected || !self.read_only)
                .into(),
            );
            for action in &self.extra_context_actions {
                let action_id = action.id.clone();
                let menu_id = SharedString::from(format!("code-card-extra-{action_id}"));
                let enabled = !action.requires_selection || selected;
                items.push(
                    PopupMenuAction::in_context(menu_id, action.label.clone(), cx, move |this, _, cx| {
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::CustomActionRequested(action_id.clone()));
                        cx.notify();
                    })
                    .enabled(enabled)
                    .into(),
                );
            }
        }
        if let (Some(handler), Some(offset)) = (&self.symbol_handler, self.menu_symbol) {
            items.push(PopupMenuEntry::Separator);
            for (id, label, action) in [
                ("code-card-definition", "转到定义", SymbolAction::Definition),
                ("code-card-implementation", "转到实现", SymbolAction::Implementation),
                ("code-card-references", "查看引用", SymbolAction::References),
                ("code-card-call-hierarchy", "查看调用层级", SymbolAction::CallHierarchy),
                ("code-card-hover", "查看类型文档 (Ctrl+Q)", SymbolAction::Hover),
                ("code-card-signature", "查看函数签名 (Ctrl+P)", SymbolAction::SignatureHelp),
                ("code-card-completion", "语义补全 (Ctrl+Space)", SymbolAction::Completion),
                ("code-card-rename", "重命名符号 (F2)", SymbolAction::Rename),
                ("code-card-code-action", "快速修复 (Alt+Enter)", SymbolAction::CodeAction),
            ] {
                let handler = handler.clone();
                let source = self.content.clone();
                items.push(
                    PopupMenuAction::in_context(id, label, cx, move |this, _, cx| {
                        this.context_menu = None;
                        if this.content == source && source.is_char_boundary(offset) {
                            handler(action, source.clone(), offset, cx);
                        }
                        cx.notify();
                    })
                    .into(),
                );
            }
        }
        if self.can_format() {
            items.push(
                PopupMenuAction::in_context("code-card-format", "格式化", cx, |this, _, cx| {
                    this.format_document(cx);
                })
                .into(),
            );
        }
        if !self.read_only
            && selected
            && let Some(selected_text) = self.content.get(self.selected_range.clone())
        {
            let transforms = crate::text_transform::list_for_text(selected_text);
            if !transforms.is_empty() {
                items.push(PopupMenuEntry::Separator);
                for transform in transforms {
                    let transform_id = transform.id.clone();
                    let action_id = format!("code-card-transform-{}", transform.id);
                    items.push(
                        PopupMenuAction::in_context(
                            action_id,
                            transform.title,
                            cx,
                            move |this, _, cx| {
                                this.context_menu = None;
                                this.apply_text_transform(&transform_id, cx);
                            },
                        )
                        .into(),
                    );
                }
            }
        }
        items.extend([
            PopupMenuEntry::Separator,
            PopupMenuAction::in_context(
                "code-card-select-all",
                "全选",
                cx,
                |this, window, cx| {
                    this.select_all(&SelectAll, window, cx);
                    this.context_menu = None;
                    cx.notify();
                },
            )
            .command_key('a')
            .into(),
        ]);
        if self.history_action {
            items.extend([
                PopupMenuEntry::Separator,
                PopupMenuAction::in_context(
                    "code-card-history",
                    "查看文件改动历史",
                    cx,
                    |this, _, cx| {
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::HistoryRequested);
                        cx.notify();
                    },
                )
                .into(),
            ]);
        }
        if let Some(enabled) = self.split_sync_scroll {
            let label = if enabled {
                "✓ 同步滚动"
            } else {
                "同步滚动"
            };
            items.extend([
                PopupMenuEntry::Separator,
                PopupMenuAction::in_context(
                    "code-card-sync-scroll",
                    label,
                    cx,
                    move |this, _, cx| {
                        let next = !enabled;
                        this.split_sync_scroll = Some(next);
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::SyncScrollToggled(next));
                        cx.notify();
                    },
                )
                .into(),
            ]);
        }
        items
    }

    fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let (owner, position) = self.context_menu?;
        if owner != window.window_handle().window_id() {
            return None;
        }
        let theme = self.reference_theme();
        let menu =
            super::context_menu_surface_with_preferences("code-card-context-menu", theme, 220., cx)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }))
                .children(
                    self.context_menu_entries(cx)
                        .into_iter()
                        .map(|entry| entry.render(theme)),
                );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    /// Select the source line under a click or revealed by navigation or search.
    pub fn track_selected_line(mut self, enabled: bool) -> Self {
        self.track_selected_line = enabled;
        self
    }

    /// The first highlighted one-based source line, independent of the text selection.
    pub fn selected_line(&self) -> Option<usize> {
        self.selected_lines.map(|(start, _)| start)
    }

    /// The highlighted inclusive one-based source line range, independent of the text selection.
    pub fn selected_lines(&self) -> Option<(usize, usize)> {
        self.selected_lines
    }

    fn is_line_selected(&self, line: usize) -> bool {
        self.selected_lines
            .is_some_and(|(start, end)| start <= line && line <= end)
    }

    fn source_line_count(&self) -> usize {
        self.source_ranges().map_or_else(
            || 1 + self.content.bytes().filter(|&b| b == b'\n').count(),
            |ranges| ranges.len().max(1),
        )
    }

    fn normalize_line_range(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start == 0 || end == 0 {
            return None;
        }
        let total = self.source_line_count();
        let (lo, hi) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        if lo > total {
            return None;
        }
        Some((lo, hi.min(total)))
    }

    /// Highlight a one-based source line without scrolling or changing focus.
    /// Pass `None` or an out-of-range number to clear the highlight.
    pub fn set_selected_line(&mut self, line: Option<usize>, cx: &mut Context<Self>) {
        self.set_selected_lines(line.map(|line| (line, line)), cx);
    }

    /// Highlight an inclusive one-based source line range without scrolling or changing focus.
    /// Pass `None` or an out-of-range start line to clear the highlight.
    pub fn set_selected_lines(&mut self, lines: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let lines = lines.and_then(|(start, end)| self.normalize_line_range(start, end));
        if self.selected_lines != lines {
            self.selected_lines = lines;
            cx.notify();
        }
    }

    fn source_ranges(&self) -> Option<&[Range<usize>]> {
        self.viewport_cache
            .as_ref()
            .filter(|cache| cache.key.content == self.content)
            .map(|cache| cache.ranges.as_slice())
    }

    fn source_line_at_offset(&self, offset: usize) -> usize {
        self.source_ranges().map_or_else(
            || {
                1 + self.content.as_bytes()[..offset]
                    .iter()
                    .filter(|&&byte| byte == b'\n')
                    .count()
            },
            |ranges| ranges.partition_point(|line| line.start <= offset),
        )
    }

    pub fn navigation_position(&self) -> (usize, usize) {
        let offset = self
            .navigation_anchor
            .unwrap_or_else(|| self.cursor_offset())
            .min(self.content.len());
        let line = self.source_line_at_offset(offset);
        (line, offset.saturating_sub(self.source_line_start(line)))
    }

    pub(super) fn restore_position(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        self.reveal_line(line, cx);
        let start = self.source_line_start(line);
        let rest = &self.content[start..];
        let end = rest.find('\n').unwrap_or(rest.len());
        let offset = start + rest.floor_char_boundary(column.min(end));
        self.move_to(offset, cx);
        self.pending_reveal = Some(offset..offset);
    }

    fn source_line_start(&self, line: usize) -> usize {
        let index = line.saturating_sub(1);
        self.source_ranges().map_or_else(
            || {
                self.content
                    .split_inclusive('\n')
                    .take(index)
                    .map(str::len)
                    .sum()
            },
            |ranges| {
                ranges
                    .get(index)
                    .map_or(self.content.len(), |range| range.start)
            },
        )
    }

    /// Reveal a one-based source line in the read-only viewport without focus changes.
    pub fn reveal_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.reveal_line_range(line, line, cx);
    }

    /// Reveal and highlight an inclusive one-based source line range in the read-only viewport.
    pub fn reveal_line_range(
        &mut self,
        start_line: usize,
        end_line: usize,
        cx: &mut Context<Self>,
    ) {
        let (start_line, end_line) = if start_line <= end_line {
            (start_line, end_line)
        } else {
            (end_line, start_line)
        };
        let offset = self.source_line_start(start_line);
        self.navigation_anchor = Some(offset);
        if self.track_selected_line {
            let resolved_start = self.source_line_at_offset(offset);
            let total = self.source_line_count();
            let resolved_end = end_line.max(resolved_start).min(total);
            self.selected_lines = Some((resolved_start, resolved_end));
        }
        self.pending_reveal = Some(offset..offset);
        cx.notify();
    }

    /// Opt-in activation of Markdown links in a read-only rich-text preview.
    pub fn set_preview_links(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.preview_links != enabled {
            self.preview_links = enabled;
            self.hovered_preview_link = false;
            cx.notify();
        }
    }

    pub fn set_read_only(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.read_only != value {
            self.read_only = value;
            cx.notify();
        }
    }
    pub fn document_managed(mut self, value: bool) -> Self {
        self.document_managed = value;
        self
    }
    pub(crate) fn shared_caret(
        mut self,
        caret: Rc<std::cell::RefCell<CaretMotion>>,
    ) -> Self {
        self.shared_caret = Some(caret);
        self
    }
    pub fn set_command_mode(&mut self, value: bool, cx: &mut Context<Self>) {
        self.command_mode = value;
        cx.notify();
    }
    /// Replace from document history without emitting a new edit event.
    pub fn sync_content(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) {
        let value = value.into();
        if self.content == value {
            return;
        }
        self.content = value;
        self.extra_selections.clear();
        self.active_search_match = None;
        self.pending_reveal = None;
        self.selected_lines = None;
        self.selected_range = self.content.len()..self.content.len();
        self.marked_range = None;
        self.history.clear();
        self.future.clear();
        cx.notify();
    }
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Offer a "格式化" context-menu action when the language has a formatter.
    pub fn format_action(mut self, enabled: bool) -> Self {
        self.format_action = enabled;
        self
    }

    /// Offer a "查看文件改动历史" context-menu action.
    pub fn history_action(mut self, enabled: bool) -> Self {
        self.history_action = enabled;
        self
    }

    pub fn set_split_sync_scroll(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        if self.split_sync_scroll != enabled {
            self.split_sync_scroll = enabled;
            cx.notify();
        }
    }

    fn active_vertical_scroll(&self) -> ScrollHandle {
        if self.viewport && !self.soft_wrap {
            self.viewport_scroll.0.borrow().base_handle.clone()
        } else {
            self.scroll_y.clone()
        }
    }

    pub fn scroll_ratio_y(&self) -> f32 {
        let scroll = self.active_vertical_scroll();
        let max_y = f32::from(scroll.max_offset().y).max(0.0);
        if max_y <= 0.5 {
            return 0.0;
        }
        (-f32::from(scroll.offset().y) / max_y).clamp(0.0, 1.0)
    }

    pub fn set_scroll_ratio_y(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let scroll = self.active_vertical_scroll();
        let max_y = f32::from(scroll.max_offset().y).max(0.0);
        let target = -max_y * ratio.clamp(0.0, 1.0);
        let current = scroll.offset();
        if (f32::from(current.y) - target).abs() > 0.5 {
            scroll.set_offset(gpui::point(current.x, px(target)));
            cx.notify();
        }
    }

    /// Per-line notes (e.g. git blame) shown while a line is hovered. They only
    /// apply while the content still equals `content`, as edits shift lines.
    pub fn set_line_annotations(
        &mut self,
        content: &str,
        lines: Vec<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.line_annotations = Some((content.to_owned().into(), Rc::new(lines)));
        cx.notify();
    }

    /// Attach LSP diagnostics (error/warning/info underlines and overview ruler ticks).
    pub fn set_diagnostics(
        &mut self,
        content: &str,
        items: Vec<CodeDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            if self.diagnostics.take().is_some() {
                cx.notify();
            }
            return;
        }
        self.diagnostics = Some((content.to_owned().into(), Rc::new(items)));
        cx.notify();
    }

    /// Supply LSP semantic `documentHighlight` ranges for the current selection.
    /// When empty or stale, `CodeCard` falls back cleanly to lexical identifier occurrences.
    pub fn set_semantic_occurrences(
        &mut self,
        content: &str,
        selection: Range<usize>,
        ranges: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if ranges.is_empty() {
            if self.semantic_occurrences.take().is_some() {
                cx.notify();
            }
            return;
        }
        self.semantic_occurrences = Some((content.to_owned().into(), selection, Rc::new(ranges)));
        cx.notify();
    }

    pub fn clear_semantic_occurrences(&mut self, cx: &mut Context<Self>) {
        if self.semantic_occurrences.take().is_some() {
            cx.notify();
        }
    }

    pub fn selection_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// Insert a completion item at the caret, replacing any partial identifier prefix
    /// immediately preceding the caret.
    pub fn insert_completion(&mut self, insert_text: &str, cx: &mut Context<Self>) -> bool {
        if self.read_only || insert_text.is_empty() {
            return false;
        }
        let end = self.selected_range.end.min(self.content.len());
        let mut start = self.selected_range.start.min(end);
        if start == end {
            let before = &self.content[..end];
            let prefix_len = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .map(char::len_utf8)
                .sum::<usize>();
            start = end.saturating_sub(prefix_len);
        }
        if !self.content.is_char_boundary(start) || !self.content.is_char_boundary(end) {
            return false;
        }
        let mut updated = String::with_capacity(self.content.len() - (end - start) + insert_text.len());
        updated.push_str(&self.content[..start]);
        updated.push_str(insert_text);
        updated.push_str(&self.content[end..]);
        let new_cursor = start + insert_text.len();
        self.history.push(Snapshot {
            content: self.content.clone(),
            selection: self.selected_range.clone(),
        });
        self.future.clear();
        self.content = updated.into();
        self.selected_range = new_cursor..new_cursor;
        self.extra_selections.clear();
        self.marked_range = None;
        self.changed(cx);
        true
    }

    fn can_format(&self) -> bool {
        self.format_action
            && !self.read_only
            && self
                .external_formatter
                .unwrap_or_else(|| super::code_format::supported(&self.language))
    }

    fn format_document(&mut self, cx: &mut Context<Self>) {
        self.context_menu = None;
        if self.external_formatter == Some(true) {
            cx.emit(CodeCardEvent::FormatRequested);
        } else if self.can_format()
            && let Some(formatted) = super::code_format::format(&self.language, &self.content)
        {
            self.apply_formatted(formatted, cx);
        }
        cx.notify();
    }

    pub fn apply_formatted(&mut self, formatted: String, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let cursor = self.selected_range.end;
        self.set_content(formatted, cx);
        let cursor = cursor.min(self.content.len());
        let cursor = (0..=cursor)
            .rev()
            .find(|i| self.content.is_char_boundary(*i))
            .unwrap_or(0);
        self.selected_range = cursor..cursor;
        cx.emit(CodeCardEvent::FormatApplied);
        cx.notify();
    }

    pub fn read_only(mut self, value: bool) -> Self {
        self.read_only = value;
        self
    }

    /// Present a read-only slice as part of a continuous, numbered source file.
    pub fn set_inline_preview(
        &mut self,
        first_line: usize,
        background: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let style = Some((first_line.max(1), background));
        if self.inline_preview != style {
            self.inline_preview = style;
            cx.notify();
        }
    }

    /// Show the language, JSON status and formatting bar. Defaults to true.
    /// When hidden, the card starts directly with the numbered source content.
    pub fn show_header(mut self, value: bool) -> Self {
        self.show_header = value;
        self
    }

    /// Change header visibility without resetting content or editor state.
    pub fn set_show_header(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.show_header != value {
            self.show_header = value;
            cx.notify();
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self.dark = theme.is_dark();
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        let changed = self.theme != theme || self.dark != theme.is_dark();
        self.theme = theme;
        self.dark = theme.is_dark();
        #[cfg(feature = "markdown")]
        if let Some(editor) = &self.link_editor {
            editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
        }
        if changed {
            cx.notify();
        }
    }

    /// Overrides the code editor appearance independently of a surface preset.
    pub fn dark(mut self, value: bool) -> Self {
        self.dark = value;
        if self.theme.is_dark() != value {
            self.theme = if value {
                ThemePreset::DarkObsidian
            } else {
                ThemePreset::Moonstone
            };
        }
        self
    }

    pub fn set_dark(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.dark != value {
            self.dark = value;
            if self.theme.is_dark() != value {
                self.theme = if value {
                    ThemePreset::DarkObsidian
                } else {
                    ThemePreset::Moonstone
                };
            }
            cx.notify();
        }
    }

    /// Fixed-height, internally scrolling, lazy read-only source viewer.
    /// Give the parent a definite height. Editable/prose cards retain their normal layout.
    pub fn viewport(mut self) -> Self {
        self.viewport = true;
        self
    }

    /// Wrap long lines in viewport mode instead of scrolling horizontally.
    pub fn soft_wrap(mut self, enabled: bool) -> Self {
        self.soft_wrap = enabled;
        self
    }

    pub fn set_soft_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.soft_wrap != enabled {
            self.soft_wrap = enabled;
            self.viewport_cache = None;
            self.last_lines.clear();
            cx.notify();
        }
    }

    pub fn set_language(&mut self, language: impl Into<SharedString>, cx: &mut Context<Self>) {
        let language = language.into();
        if self.language == language {
            return;
        }
        self.language = language;
        cx.notify();
    }

    pub fn set_content(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) {
        let value = value.into();
        if self.content == value {
            return;
        }
        if !self.read_only {
            self.remember();
        }
        self.content = value;
        let cursor = self.content.len();
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.changed(cx);
    }

    /// Replace editor text from an external disk reload without moving the
    /// viewport or emitting a user edit event.
    pub fn reload_content(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) -> bool {
        let value = value.into();
        if self.content == value {
            return false;
        }
        self.content = value;
        let clamp = |offset: usize| {
            let mut offset = offset.min(self.content.len());
            while !self.content.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let start = clamp(self.selected_range.start);
        let end = clamp(self.selected_range.end).max(start);
        self.selected_range = start..end;
        self.marked_range = None;
        self.navigation_anchor = None;
        self.active_search_match = None;
        self.pending_reveal = None;
        self.selected_lines = None;
        self.history.clear();
        self.future.clear();
        self.line_cache = None;
        self.last_lines.clear();
        self.layout_revision = self.layout_revision.wrapping_add(1);
        #[cfg(feature = "markdown")]
        if let Some(rich) = &mut self.rich {
            rich.update_text(&self.content);
        }
        cx.notify();
        true
    }

    #[cfg(feature = "markdown")]
    pub(super) fn set_cursor_position(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.move_to(offset.min(self.content.len()), cx);
    }

    #[cfg(feature = "markdown")]
    pub(super) fn set_document_selection(
        &mut self,
        range: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.document_selection != range {
            self.document_selection = range;
            #[cfg(feature = "markdown")]
            {
                self.link_editor = None;
            }
            cx.notify();
        }
    }

    /// Byte offset under a pointer on a visible source line, including virtualized cards.
    pub fn source_offset_at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        self.mouse_text_hit(position)
            .and_then(|(distance, offset)| (distance == 0.).then_some(offset))
    }
    pub(super) fn identifier_source_at(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<(SharedString, usize)> {
        let (start, line, bounds) = self.last_lines.iter().find(|(_, line, bounds)| {
            bounds.contains(&position) && position.x - bounds.left() < line.width
        })?;
        let x = position.x - bounds.left();
        let index = line.closest_index_for_x(x);
        let mut offset = start + index;
        // Caret hit testing rounds to the nearest boundary. Use the character under the pointer.
        if index > 0 && x < line.x_for_index(index) {
            offset = start + self.content[*start..offset].char_indices().next_back()?.0;
        }
        let ch = self.content[offset..].chars().next()?;
        (ch == '_' || ch.is_alphanumeric()).then(|| (self.content.clone(), offset))
    }
    /// Temporary source decoration without changing selection, content or search results.
    pub fn set_source_highlight(&mut self, range: Option<Range<usize>>, cx: &mut Context<Self>) {
        if self.source_highlight != range {
            self.source_highlight = range;
            cx.notify();
        }
    }
    pub(super) fn set_source_underline(
        &mut self,
        range: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.source_underline != range {
            self.source_underline = range;
            cx.notify();
        }
    }
    pub(super) fn mouse_text_hit(&self, position: gpui::Point<Pixels>) -> Option<(f32, usize)> {
        let distance = self
            .last_lines
            .iter()
            .map(|(_, _, bounds)| {
                let dy = if position.y < bounds.top() {
                    bounds.top() - position.y
                } else if position.y > bounds.bottom() {
                    position.y - bounds.bottom()
                } else {
                    px(0.)
                };
                let dx = if position.x < bounds.left() {
                    bounds.left() - position.x
                } else if position.x > bounds.right() {
                    position.x - bounds.right()
                } else {
                    px(0.)
                };
                f32::from(dy) * 1000. + f32::from(dx)
            })
            .min_by(f32::total_cmp)?;
        Some((distance, self.index_for_mouse_position(position)))
    }

    pub fn json_valid(&self) -> Option<bool> {
        self.is_json()
            .then(|| serde_json::from_str::<serde_json::Value>(&self.content).is_ok())
    }

    pub fn format_json(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only || !self.is_json() {
            return false;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&self.content) else {
            return false;
        };
        let formatted = serde_json::to_string_pretty(&value).expect("JSON value is serializable");
        if formatted != self.content.as_ref() {
            self.set_content(formatted, cx);
        }
        true
    }

    fn is_json(&self) -> bool {
        self.language.eq_ignore_ascii_case("json")
    }

    /// JSON folds by structure, Markdown by heading, other source by indentation.
    fn is_foldable(&self) -> bool {
        let mut buf = [0u8; 16];
        !matches!(
            crate::ascii::lower_stack(&self.language, &mut buf),
            Some("" | "text" | "txt" | "plain" | "plaintext")
        )
    }

    fn remember(&mut self) {
        self.history.push(Snapshot {
            content: self.content.clone(),
            selection: self.selected_range.clone(),
        });
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        self.future.clear();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.navigation_anchor = None;
        self.active_search_match = None;
        self.pending_reveal = None;
        self.selected_lines = None;
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.reveal_cursor = true;
        #[cfg(feature = "markdown")]
        let value = if let Some(rich) = &mut self.rich {
            rich.update_text(&self.content);
            rich.markdown().into()
        } else {
            self.content.clone()
        };
        #[cfg(not(feature = "markdown"))]
        let value = self.content.clone();
        cx.emit(CodeCardEvent::Changed(value));
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.document_managed {
            cx.emit(CodeCardEvent::UndoRequested);
            return;
        }
        if let Some(snapshot) = self.history.pop() {
            self.future.push(Snapshot {
                content: self.content.clone(),
                selection: self.selected_range.clone(),
            });
            self.restore(snapshot, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.document_managed {
            cx.emit(CodeCardEvent::RedoRequested);
            return;
        }
        if let Some(snapshot) = self.future.pop() {
            self.history.push(Snapshot {
                content: self.content.clone(),
                selection: self.selected_range.clone(),
            });
            self.restore(snapshot, cx);
        }
    }

    fn restore(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.content = snapshot.content;
        self.selected_range = snapshot.selection;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(cx);
    }

    fn newline(&mut self, _: &Newline, _window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_completion_key("enter", cx) {
            return;
        }
        if self.read_only {
            return;
        }
        if self.command_mode {
            cx.emit(CodeCardEvent::CommandKey("enter".into()));
            return;
        }
        if self.block_editing {
            #[cfg(feature = "markdown")]
            let (before, after) = (
                self.rich
                    .as_ref()
                    .map(|rich| rich.slice_markdown(0..self.selected_range.start))
                    .unwrap_or_else(|| self.content[..self.selected_range.start].to_owned()),
                self.rich
                    .as_ref()
                    .map(|rich| rich.slice_markdown(self.selected_range.end..self.content.len()))
                    .unwrap_or_else(|| self.content[self.selected_range.end..].to_owned()),
            );
            #[cfg(not(feature = "markdown"))]
            let (before, after) = (
                self.content[..self.selected_range.start].to_owned(),
                self.content[self.selected_range.end..].to_owned(),
            );
            cx.emit(CodeCardEvent::Split { before, after });
            return;
        }
        self.soft_newline(&SoftNewline, _window, cx);
    }
    fn soft_newline(&mut self, _: &SoftNewline, _: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let start = self.content[..cursor].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = self.content[start..cursor]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.replace_selection(&format!("\n{indent}"), cx);
    }

    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        if self.handle_completion_key("tab", cx) {
            return;
        }
        self.replace_selection("    ", cx);
    }

    fn continue_after(&mut self, _: &Continue, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(CodeCardEvent::ContinueAfter);
    }

    fn vertical(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        if self.command_mode {
            cx.emit(CodeCardEvent::CommandKey(
                if down { "down" } else { "up" }.into(),
            ));
            return;
        }
        let cursor = self.cursor_offset();
        let start = self.content[..cursor].rfind('\n').map_or(0, |i| i + 1);
        let column = self.content[start..cursor].chars().count();
        let target = if down {
            self.content[cursor..].find('\n').map(|i| cursor + i + 1)
        } else if start > 0 {
            Some(self.content[..start - 1].rfind('\n').map_or(0, |i| i + 1))
        } else {
            None
        };
        if let Some(target) = target {
            let line = self.content[target..].split('\n').next().unwrap_or("");
            let offset = target
                + line
                    .char_indices()
                    .nth(column)
                    .map_or(line.len(), |(i, _)| i);
            if select {
                self.select_to(offset, cx);
            } else {
                self.move_to(offset, cx);
            }
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        if self.handle_completion_key("up", cx) {
            return;
        }
        self.vertical(false, false, cx);
    }
    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        if self.handle_completion_key("down", cx) {
            return;
        }
        self.vertical(true, false, cx);
    }
    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        self.vertical(false, true, cx);
    }
    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        self.vertical(true, true, cx);
    }

    pub fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.content.len())
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.navigation_anchor = None;
        self.extra_selections.clear();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reveal_cursor = true;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.navigation_anchor = None;
        self.extra_selections.clear();
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.reveal_cursor = true;
        cx.notify();
    }

    fn replace_selection(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.extra_selections.clear();
        self.remember();
        let range = self.selected_range.clone();
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            text,
            &self.content[range.end..]
        )
        .into();
        let cursor = range.start + text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn expand_selection(&mut self, _: &ExpandSelection, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.selected_range.clone();
        let next = super::selection_expand::expand(&self.content, current.clone());
        if next != current {
            self.selection_history.push(current);
            self.selected_range = next;
            self.selection_reversed = false;
            self.reveal_cursor = true;
            cx.notify();
        }
    }

    fn shrink_selection(&mut self, _: &ShrinkSelection, _: &mut Window, cx: &mut Context<Self>) {
        while let Some(previous) = self.selection_history.pop() {
            let current = &self.selected_range;
            if previous.end <= self.content.len()
                && current.start <= previous.start
                && previous.end <= current.end
                && previous != *current
            {
                self.selected_range = previous;
                self.reveal_cursor = true;
                cx.notify();
                return;
            }
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.content[..self.cursor_offset()]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        self.move_to(start, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let end = self.content[cursor..]
            .find('\n')
            .map_or(self.content.len(), |i| cursor + i);
        self.move_to(end, cx);
    }

    /// Replace the currently active (or first) search match with `replacement`
    /// and advance to the next match if any remain.
    pub fn replace_active_search_match(
        &mut self,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.read_only || self.search_query.is_empty() {
            return false;
        }
        let matches = self.cached_search_matches();
        if matches.is_empty() {
            return false;
        }
        let target = self
            .active_search_match
            .clone()
            .filter(|active| matches.iter().any(|m| m == active))
            .unwrap_or_else(|| matches[0].clone());
        if !self.content.is_char_boundary(target.start)
            || !self.content.is_char_boundary(target.end)
        {
            return false;
        }
        self.remember();
        self.extra_selections.clear();
        let next_anchor = target.start + replacement.len();
        self.content = format!(
            "{}{}{}",
            &self.content[..target.start],
            replacement,
            &self.content[target.end..]
        )
        .into();
        self.selected_range = next_anchor..next_anchor;
        self.selection_reversed = false;
        self.active_search_match = None;
        self.changed(cx);

        let remaining = self.cached_search_matches();
        if !remaining.is_empty() {
            let next_index = remaining
                .partition_point(|m| m.start < next_anchor)
                .min(remaining.len() - 1);
            let wrapped = if remaining[next_index].start < next_anchor {
                0
            } else {
                next_index
            };
            self.reveal_search_match(wrapped, cx);
        }
        true
    }

    /// Replace every current search match with `replacement` as a single undo step.
    pub fn replace_all_search_matches(
        &mut self,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> usize {
        if self.read_only || self.search_query.is_empty() {
            return 0;
        }
        let matches = self.cached_search_matches();
        if matches.is_empty() {
            return 0;
        }
        self.remember();
        self.extra_selections.clear();
        let mut rebuilt = String::with_capacity(self.content.len());
        let mut cursor = 0usize;
        let mut count = 0usize;
        for range in matches.iter() {
            if range.start < cursor
                || range.end > self.content.len()
                || !self.content.is_char_boundary(range.start)
                || !self.content.is_char_boundary(range.end)
            {
                continue;
            }
            rebuilt.push_str(&self.content[cursor..range.start]);
            rebuilt.push_str(replacement);
            cursor = range.end;
            count += 1;
        }
        if count == 0 {
            return 0;
        }
        rebuilt.push_str(&self.content[cursor..]);
        self.content = rebuilt.into();
        let len = self.content.len();
        let caret = self.selected_range.start.min(len);
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.active_search_match = None;
        self.changed(cx);
        count
    }

    /// Select the word under the caret (when nothing is selected) or add the next
    /// matching occurrence to the multi-cursor selection list (IDEA Alt+J / Ctrl+D).
    pub fn select_next_occurrence(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only || self.prose || !active_editor_settings(cx).multi_cursor {
            return false;
        }
        if self.selected_range.is_empty() {
            let Some(word) = word_range_at_offset(&self.content, self.cursor_offset()) else {
                return false;
            };
            self.extra_selections.clear();
            self.selected_range = word;
            self.selection_reversed = false;
            self.reveal_cursor = true;
            cx.notify();
            return true;
        }
        let Some(needle) = self.content.get(self.selected_range.clone()) else {
            return false;
        };
        if needle.is_empty() {
            return false;
        }
        let mut existing = Vec::with_capacity(1 + self.extra_selections.len());
        existing.push(self.selected_range.clone());
        existing.extend(self.extra_selections.iter().cloned());

        let search_from = self
            .extra_selections
            .last()
            .unwrap_or(&self.selected_range)
            .end;
        let whole_word = active_symbol_for_occurrences(&self.content, &self.selected_range)
            .is_some_and(|sym| sym == needle);
        let candidates: Vec<Range<usize>> = if whole_word {
            find_identifier_occurrences(&self.content, needle)
        } else {
            let mut found = Vec::new();
            let mut offset = 0usize;
            while let Some(pos) = self.content[offset..].find(needle) {
                let start = offset + pos;
                let end = start + needle.len();
                found.push(start..end);
                offset = end;
            }
            found
        };

        let next = candidates
            .iter()
            .find(|r| r.start >= search_from && !existing.contains(r))
            .or_else(|| candidates.iter().find(|r| !existing.contains(r)))
            .cloned();
        let Some(next) = next else {
            return false;
        };
        self.extra_selections.push(next.clone());
        self.pending_reveal = Some(next);
        cx.notify();
        true
    }

    fn apply_multi_cursor_edit(
        &mut self,
        new_text: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let mut indexed: Vec<(usize, Range<usize>)> =
            Vec::with_capacity(1 + self.extra_selections.len());
        indexed.push((0, self.selected_range.clone()));
        for (idx, range) in self.extra_selections.iter().enumerate() {
            indexed.push((idx + 1, range.clone()));
        }
        indexed.sort_by_key(|(_, r)| (r.start, r.end));

        self.remember();
        let mut rebuilt = String::with_capacity(self.content.len());
        let mut cursor = 0usize;
        let mut updated: Vec<(usize, Range<usize>)> = Vec::with_capacity(indexed.len());
        for (idx, range) in indexed {
            let delete_range = match new_text {
                Some(_) => range,
                None if !range.is_empty() => range,
                None => self.previous_boundary(range.start)..range.start,
            };
            let start = delete_range.start.max(cursor).min(self.content.len());
            let end = delete_range.end.max(start).min(self.content.len());
            rebuilt.push_str(&self.content[cursor..start]);
            let insert = new_text.unwrap_or("");
            rebuilt.push_str(insert);
            let new_caret = rebuilt.len();
            updated.push((idx, new_caret..new_caret));
            cursor = end;
        }
        rebuilt.push_str(&self.content[cursor..]);
        self.content = rebuilt.into();
        updated.sort_by_key(|(idx, _)| *idx);
        let mut iter = updated.into_iter().map(|(_, r)| r);
        if let Some(primary) = iter.next() {
            self.selected_range = primary;
        }
        self.extra_selections = iter.collect();
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if !self.extra_selections.is_empty() {
            self.apply_multi_cursor_edit(None, cx);
            return;
        }
        if self.block_editing && self.selected_range == (0..0) {
            cx.emit(CodeCardEvent::MergePrevious);
            return;
        }
        if self.selected_range.is_empty() {
            let offset = self.cursor_offset();
            if !self.prose
                && active_editor_settings(cx).auto_close_pairs
                && is_empty_auto_pair(&self.content, offset)
            {
                self.selected_range = (offset - 1)..(offset + 1);
                self.selection_reversed = false;
            } else {
                self.select_to(self.previous_boundary(offset), cx);
            }
        }
        self.replace_selection("", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_selection("", cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_selection(&text.replace("\r\n", "\n"), cx);
        }
    }

    fn copy_selection_range(&self) -> Range<usize> {
        let mut range = self.selected_range.clone();
        if range.is_empty() || !self.json_folding || self.collapsed_json.is_empty() {
            return range;
        }
        let Some(cache) = &self.viewport_cache else {
            return range;
        };
        let Some(folds) = &cache.folds else {
            return range;
        };
        if cache.ranges.is_empty() {
            return range;
        }
        let end_line = cache
            .ranges
            .partition_point(|line| line.start <= range.end.saturating_sub(1))
            .saturating_sub(1);
        if self.collapsed_json.contains(&end_line)
            && let Some(fold) = folds.get(&end_line)
            && let (Some(start_line_range), Some(end_line_range)) =
                (cache.ranges.get(end_line), cache.ranges.get(fold.end_line))
            && range.end >= start_line_range.end
        {
            let trailing_newline = range.end > start_line_range.end;
            range.end = if trailing_newline {
                (end_line_range.end + 1).min(self.content.len())
            } else {
                end_line_range.end
            };
        }
        range
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let range = self.copy_selection_range();
            #[cfg(feature = "markdown")]
            let text = self.rich.as_ref().map_or_else(
                || self.content[range.clone()].to_string(),
                |rich| rich.copy_text(range.clone()),
            );
            #[cfg(not(feature = "markdown"))]
            let text = self.content[range.clone()].to_string();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace_selection("", cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_window(window, cx);
        #[cfg(feature = "markdown")]
        {
            self.link_editor = None;
        }
        cx.emit(CodeCardEvent::Focused);
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        let offset = self.index_for_mouse_position(event.position);
        self.navigation_anchor = None;
        let in_viewport = if self.soft_wrap {
            self.scroll_y.bounds().contains(&event.position)
        } else {
            self.viewport_scroll
                .0
                .borrow()
                .base_handle
                .bounds()
                .contains(&event.position)
        };
        if self.track_selected_line
            && (!self.viewport || !self.read_only || self.prose || in_viewport)
            && let Some((start, _, _)) = self.last_lines.iter().find(|(_, _, bounds)| {
                event.position.y >= bounds.top() && event.position.y < bounds.bottom()
            })
        {
            let line = self.source_line_at_offset(*start);
            self.selected_lines = Some((line, line));
        }
        if self.document_managed {
            cx.emit(CodeCardEvent::SelectionStarted {
                editor: cx.entity_id(),
                offset,
                extend: event.modifiers.shift,
            });
        }
        let mode = ClickSelectionMode::from_click_count(event.click_count);
        self.selection_mode = mode;
        if mode != ClickSelectionMode::Char {
            let range = text_click_selection(&self.content, offset, mode);
            self.selection_anchor_range = range.clone();
            self.selected_range = range;
            self.selection_reversed = false;
            self.extra_selections.clear();
            self.reveal_cursor = true;
            cx.notify();
        } else if event.modifiers.shift {
            let anchor = if self.selection_reversed {
                self.selected_range.end
            } else {
                self.selected_range.start
            };
            self.selection_anchor_range = anchor..anchor;
            self.select_to(offset, cx);
        } else {
            self.selection_anchor_range = offset..offset;
            self.move_to(offset, cx);
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let click = self.is_selecting
            && self.selection_mode == ClickSelectionMode::Char
            && self.selected_range.is_empty();
        self.is_selecting = false;
        self.selection_mode = ClickSelectionMode::Char;
        #[cfg(feature = "markdown")]
        if click && self.read_only && self.preview_links {
            if let Some(url) = self.link_url_at(event.position) {
                cx.emit(CodeCardEvent::LinkActivated(url.into()));
                cx.stop_propagation();
            }
        }
        #[cfg(not(feature = "markdown"))]
        let _ = (click, event);
        cx.notify();
    }

    /// Link destination under a pointer position. The icon drawn over the
    /// spaces that precede a link is part of the same target, but only when the
    /// click lands on the ink rather than the empty corners of the slot.
    #[cfg(feature = "markdown")]
    fn link_url_at(&self, position: gpui::Point<Pixels>) -> Option<String> {
        let rich = self.rich.as_ref()?;
        let (start, line, bounds) = self
            .last_lines
            .iter()
            .find(|(_, _, bounds)| position.y >= bounds.top() && position.y < bounds.bottom())?;
        let end = start + line.len();
        let x = position.x - bounds.left();
        for (range, url) in rich.links() {
            let from = range.start.max(*start);
            let to = range.end.min(end);
            if from >= to {
                continue;
            }
            if x >= line.x_for_index(from - start) && x < line.x_for_index(to - start) {
                return Some(url.to_owned());
            }
        }
        for (range, url) in rich.file_links() {
            let link = range.start;
            if link < *start || link >= end {
                continue;
            }
            let Some(icon) = link_icon_bounds(
                line,
                link - *start,
                rich.icon_slot(link),
                bounds.origin,
                bounds.size.height,
            ) else {
                continue;
            };
            // A circular hit area matches the drawn glyph inside the slot.
            let center = icon.center() - bounds.origin;
            let radius: f32 = (icon.size.width / 2.).into();
            let dx: f32 = (x - center.x).into();
            let dy: f32 = (position.y - bounds.top() - center.y).into();
            if dx * dx + dy * dy <= radius * radius {
                return Some(url.to_owned());
            }
        }
        None
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_window(window, cx);
        #[cfg(feature = "markdown")]
        let hover =
            self.read_only && self.preview_links && self.link_url_at(event.position).is_some();
        #[cfg(not(feature = "markdown"))]
        let hover = false;
        if hover != self.hovered_preview_link {
            self.hovered_preview_link = hover;
            cx.notify();
        }
        if self.is_selecting {
            let offset = self.index_for_mouse_position(event.position);
            if self.selection_mode == ClickSelectionMode::Char {
                self.select_to(offset, cx);
            } else {
                let head = text_click_selection(&self.content, offset, self.selection_mode);
                let (range, reversed) =
                    extend_click_selection(self.selection_anchor_range.clone(), head);
                self.selected_range = range;
                self.selection_reversed = reversed;
                if self.track_selected_line {
                    let start_line = self.source_line_at_offset(self.selected_range.start);
                    let end_offset = self
                        .selected_range
                        .end
                        .saturating_sub(1)
                        .max(self.selected_range.start);
                    let end_line = self.source_line_at_offset(end_offset);
                    self.selected_lines = Some((start_line, end_line));
                }
                self.reveal_cursor = true;
                cx.notify();
            }
        }
    }

    fn index_for_mouse_position(&self, position: gpui::Point<Pixels>) -> usize {
        let Some((start, line, bounds)) = self.last_lines.iter().min_by(|a, b| {
            let distance = |bounds: &Bounds<Pixels>| {
                if position.y < bounds.top() {
                    f32::from(bounds.top() - position.y)
                } else if position.y > bounds.bottom() {
                    f32::from(position.y - bounds.bottom())
                } else {
                    0.
                }
            };
            distance(&a.2).total_cmp(&distance(&b.2))
        }) else {
            return 0;
        };
        start
            + line.closest_index_for_position(
                point(position.x - bounds.left(), position.y - bounds.top()),
                px(LINE_HEIGHT),
            )
    }
}

impl EventEmitter<CodeCardEvent> for CodeCard {}

impl EntityInputHandler for CodeCard {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if range_utf16.is_none()
            && self.marked_range.is_none()
            && !self.extra_selections.is_empty()
        {
            self.apply_multi_cursor_edit(Some(new_text), cx);
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        if !self.prose
            && active_editor_settings(cx).auto_close_pairs
            && range_utf16.is_none()
            && self.marked_range.is_none()
        {
            // Skip over an already-present closing delimiter right after the caret.
            if range.is_empty()
                && is_closing_delimiter(new_text)
                && self.content[range.start..].starts_with(new_text)
            {
                let next = range.start + new_text.len();
                self.selected_range = next..next;
                self.selection_reversed = false;
                self.reveal_cursor = true;
                cx.notify();
                return;
            }
            // Wrap active selection with matching pair when typing an opening delimiter.
            if !range.is_empty()
                && let Some(close) = opening_pair_close(new_text)
            {
                self.remember();
                self.content = format!(
                    "{}{}{}{}{}",
                    &self.content[..range.start],
                    new_text,
                    &self.content[range.start..range.end],
                    close,
                    &self.content[range.end..]
                )
                .into();
                self.selected_range = (range.start + new_text.len())..(range.end + new_text.len());
                self.marked_range = None;
                self.selection_reversed = false;
                self.changed(cx);
                return;
            }
            // Auto-close empty pair when typing an opening delimiter before whitespace/closer/EOL.
            if range.is_empty()
                && let Some(close) = auto_closing_pair(&self.content, range.start, new_text)
            {
                self.remember();
                self.content = format!(
                    "{}{}{}{}",
                    &self.content[..range.start],
                    new_text,
                    close,
                    &self.content[range.end..]
                )
                .into();
                let cursor = range.start + new_text.len();
                self.selected_range = cursor..cursor;
                self.marked_range = None;
                self.selection_reversed = false;
                self.changed(cx);
                return;
            }
        }
        if self.marked_range.is_none() {
            self.remember();
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        )
        .into();
        let cursor = range.start + new_text.len();
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.selection_reversed = false;
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        if self.read_only {
            return;
        }
        if self.marked_range.is_none() {
            self.remember();
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        )
        .into();
        self.selection_reversed = false;
        self.marked_range =
            (!new_text.is_empty()).then_some(range.start..range.start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| utf16_range(new_text, range))
            .map(|new_range| new_range.start + range.start..new_range.end + range.start)
            .unwrap_or_else(|| {
                let cursor = range.start + new_text.len();
                cursor..cursor
            });
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.activate_window(window, _cx);
        let range = self.range_from_utf16(&range_utf16);
        let (start, line, bounds) = self
            .last_lines
            .iter()
            .rev()
            .find(|(start, _, _)| *start <= range.start)?;
        let start_pos = line.position_for_index(range.start - start, px(LINE_HEIGHT));
        let end_pos =
            line.position_for_index((range.end - start).min(line.len()), px(LINE_HEIGHT));
        Some(Bounds::from_corners(
            bounds.origin + start_pos,
            bounds.origin + point(end_pos.x, end_pos.y + px(LINE_HEIGHT)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.activate_window(window, _cx);
        Some(self.offset_to_utf16(self.index_for_mouse_position(point)))
    }
}

const LINE_HEIGHT: f32 = 21.;

/// Semantic syntax colors, shared by the source and the showcase legend.

mod highlight;
mod inline_conflicts;
mod layout;
mod render;
mod scrollbar;
mod sticky_scopes;
#[cfg(test)]
mod tests;
mod viewport;

pub use highlight::{CodeColors, highlight_code_snippet};
pub(crate) use highlight::{TokenKind, highlight_runs};
pub(super) use layout::{EditorLine, estimate_wrapped_lines, line_visual_columns};
use highlight::*;
use layout::*;
