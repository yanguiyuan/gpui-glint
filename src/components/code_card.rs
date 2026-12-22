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

/// Notifications for integrating source edits into the owning document.
#[derive(Clone, Debug)]
pub enum CodeCardEvent {
    QuoteRequested,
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
        !matches!(
            self.language.to_ascii_lowercase().as_str(),
            "" | "text" | "txt" | "plain" | "plaintext"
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
pub use crate::theme::CodeColors;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Plain,
    Field,
    Keyword,
    Function,
    Key,
    String,
    Number,
    Type,
    Comment,
}

impl TokenKind {
    fn color(self, colors: CodeColors) -> u32 {
        match self {
            Self::Field if colors == CodeColors::DARK_MIDNIGHT => crate::theme::midnight::FIELD,
            Self::Field if colors == CodeColors::JETBRAINS_DARK => crate::theme::jetbrains::FIELD,
            Self::Field if colors == CodeColors::JETBRAINS_LIGHT => {
                crate::theme::jetbrains::LIGHT_FIELD
            }
            Self::Plain | Self::Field => colors.text,
            Self::Keyword
                if matches!(
                    colors,
                    CodeColors::JETBRAINS_DARK | CodeColors::JETBRAINS_LIGHT
                ) =>
            {
                colors.key
            }
            Self::Keyword => colors.number,
            Self::Function if colors == CodeColors::JETBRAINS_DARK => {
                crate::theme::jetbrains::FUNCTION
            }
            Self::Function if colors == CodeColors::JETBRAINS_LIGHT => {
                crate::theme::jetbrains::LIGHT_FUNCTION
            }
            Self::Function | Self::Key => colors.key,
            Self::String => colors.string,
            Self::Number => colors.number,
            Self::Type => colors.type_name,
            Self::Comment => colors.comment,
        }
    }
}

/// Lightweight source lexers for supported fence languages; others remain plain.
/// Ranges are byte offsets, so Unicode and original whitespace are preserved.
/// Syntax-colored ranges for one source snippet, as plain colors. Shared with
/// `DiffCard` so both cards highlight identically.
#[cfg(feature = "diff")]
pub(crate) fn highlight_runs(
    source: &str,
    language: &str,
    colors: CodeColors,
) -> Vec<(Range<usize>, u32)> {
    tokens(source, language)
        .into_iter()
        .map(|(range, kind)| (range, kind.color(colors)))
        .collect()
}

/// Syntax-highlight a short code snippet (such as an LSP hover signature or inline code block)
/// into a `gpui::StyledText` using the same tokenizer and theme palette as `CodeCard`.
pub fn highlight_code_snippet(
    source: impl Into<SharedString>,
    language: &str,
    theme: crate::theme::ThemePreset,
) -> gpui::StyledText {
    let text: SharedString = source.into();
    let colors = CodeColors::for_theme(theme);
    let highlights: Vec<(Range<usize>, gpui::HighlightStyle)> = tokens(text.as_ref(), language)
        .into_iter()
        .filter(|(range, _)| !range.is_empty())
        .map(|(range, kind)| {
            (
                range,
                gpui::HighlightStyle {
                    color: Some(gpui::rgb_to_hsla(rgb(kind.color(colors)))),
                    ..Default::default()
                },
            )
        })
        .collect();
    gpui::StyledText::new(text).with_highlights(highlights)
}

fn tokens(source: &str, language: &str) -> Vec<(Range<usize>, TokenKind)> {
    if let Some(tokens) = crate::syntax::global().tokens(source, language) {
        return tokens;
    }
    if ["ignore", "gitignore", "dockerignore"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::ignore_file(source);
    }
    if ["md", "markdown"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::markdown(source);
    }
    if language.eq_ignore_ascii_case("toml") {
        return source_syntax::toml(source);
    }
    if ["yaml", "yml"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::yaml(source);
    }
    if ["html", "htm", "xml", "svg"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return markup_tokens(source);
    }
    if ["make", "makefile", "mk", "gnumake"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::makefile(source);
    }
    if ["dockerfile", "docker", "containerfile"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::dockerfile(source);
    }
    if ["python", "python3", "py"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::python(source);
    }
    if ["javascript", "js", "mjs", "cjs"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::script(source, false);
    }
    if ["typescript", "ts", "mts", "cts"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::script(source, true);
    }
    if language.eq_ignore_ascii_case("css") {
        return web_tokens(source, true);
    }
    if language.eq_ignore_ascii_case("rust") || language.eq_ignore_ascii_case("rs") {
        return rust_tokens(source);
    }
    let json = language.eq_ignore_ascii_case("json");
    let go = language.eq_ignore_ascii_case("go") || language.eq_ignore_ascii_case("golang");
    if !json && !go {
        return vec![(0..source.len(), TokenKind::Plain)];
    }
    let mut result: Vec<(Range<usize>, TokenKind)> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let c = source[i..].chars().next().unwrap();
        let mut kind = TokenKind::Plain;
        if go && source[i..].starts_with("//") {
            i += source[i..].find('\n').unwrap_or(source.len() - i);
            kind = TokenKind::Comment;
        } else if go && source[i..].starts_with("/*") {
            i += source[i + 2..]
                .find("*/")
                .map_or(source.len() - i, |end| end + 4);
            kind = TokenKind::Comment;
        } else if c == '"' || (go && (c == '\'' || c == '`')) {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                i += next.len_utf8();
                if next == c {
                    break;
                }
                if next == '\\' && c != '`' && i < source.len() {
                    i += source[i..].chars().next().unwrap().len_utf8();
                }
            }
            kind = if json && source[i..].trim_start().starts_with(':') {
                TokenKind::Key
            } else {
                TokenKind::String
            };
        } else if c.is_ascii_digit()
            || (json && c == '-' && source[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !(next.is_ascii_alphanumeric()
                    || next == '.'
                    || next == '_'
                    || ((next == '+' || next == '-') && source[..i].ends_with(['e', 'E'])))
                {
                    break;
                }
                i += next.len_utf8();
            }
            kind = TokenKind::Number;
        } else if c.is_alphabetic() || c == '_' {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !next.is_alphanumeric() && next != '_' {
                    break;
                }
                i += next.len_utf8();
            }
            let word = &source[start..i];
            if matches!(word, "true" | "false" | "null")
                || (go
                    && matches!(
                        word,
                        "break"
                            | "case"
                            | "chan"
                            | "const"
                            | "continue"
                            | "default"
                            | "defer"
                            | "else"
                            | "fallthrough"
                            | "for"
                            | "func"
                            | "go"
                            | "goto"
                            | "if"
                            | "import"
                            | "interface"
                            | "map"
                            | "package"
                            | "range"
                            | "return"
                            | "select"
                            | "struct"
                            | "switch"
                            | "type"
                            | "var"
                            | "nil"
                    ))
            {
                kind = TokenKind::Keyword;
            } else if go && source[i..].trim_start().starts_with('(') {
                kind = TokenKind::Function;
            } else if go
                && (c.is_uppercase()
                    || source[i..].starts_with('.')
                    || matches!(
                        word,
                        "error"
                            | "string"
                            | "bool"
                            | "int"
                            | "int64"
                            | "uint"
                            | "byte"
                            | "rune"
                            | "float64"
                    ))
            {
                kind = TokenKind::Type;
            }
        } else {
            i += c.len_utf8();
        }
        if let Some((range, previous)) = result.last_mut()
            && *previous == kind
        {
            range.end = i;
            continue;
        }
        result.push((start..i, kind));
    }
    result
}

fn rust_literal_end(source: &str) -> Option<usize> {
    let prefix = usize::from(source.starts_with('b') || source.starts_with('c'));
    let tail = &source[prefix..];
    if let Some(raw) = tail.strip_prefix('r') {
        let hashes = raw.bytes().take_while(|b| *b == b'#').count();
        if raw.as_bytes().get(hashes) == Some(&b'"') {
            let start = prefix + 2 + hashes;
            let closing = format!("\"{}", "#".repeat(hashes));
            return Some(
                source[start..]
                    .find(&closing)
                    .map_or(source.len(), |end| start + end + closing.len()),
            );
        }
    }
    let quote = tail.chars().next()?;
    if quote == '\'' {
        let rest = &tail[1..];
        let ch = rest.chars().next()?;
        if ch != '\\' {
            // A lifetime/label starts with an apostrophe but has no closing quote.
            let end = 1 + ch.len_utf8();
            return (tail.as_bytes().get(end) == Some(&b'\'')).then_some(prefix + end + 1);
        }
    } else if quote != '"' {
        return None;
    }
    let mut i = prefix + 1;
    while i < source.len() {
        let ch = source[i..].chars().next().unwrap();
        i += ch.len_utf8();
        if ch == quote {
            return Some(i);
        }
        if ch == '\\' && i < source.len() {
            i += source[i..].chars().next().unwrap().len_utf8();
        } else if quote == '\'' && ch == '\n' {
            break;
        }
    }
    Some(i)
}

// Scan the complete document so multiline tags, comments, and raw text retain state.
fn push_web_token(
    result: &mut Vec<(Range<usize>, TokenKind)>,
    range: Range<usize>,
    kind: TokenKind,
) {
    if let Some((last, previous)) = result.last_mut() {
        if *previous == kind && last.end == range.start {
            last.end = range.end;
            return;
        }
    }
    result.push((range, kind));
}
fn markup_tokens(source: &str) -> Vec<(Range<usize>, TokenKind)> {
    let mut result = Vec::new();
    let mut i = 0;
    let lower = source.to_ascii_lowercase();
    while i < source.len() {
        let start = i;
        if source[i..].starts_with("<!--") {
            i = source[i + 4..]
                .find("-->")
                .map_or(source.len(), |end| i + 4 + end + 3);
            push_web_token(&mut result, start..i, TokenKind::Comment);
        } else if source.as_bytes()[i] == b'<' {
            i += 1;
            if i < source.len() && matches!(source.as_bytes()[i], b'/' | b'!' | b'?') {
                i += 1;
            }
            let name_start = i;
            while i < source.len()
                && (source.as_bytes()[i].is_ascii_alphanumeric()
                    || matches!(source.as_bytes()[i], b'-' | b':' | b'_'))
            {
                i += 1;
            }
            let tag = lower[name_start..i].to_owned();
            push_web_token(&mut result, start..i, TokenKind::Type);
            let mut closed = false;
            while i < source.len() {
                let start = i;
                let ch = source[i..].chars().next().unwrap();
                let kind = if ch == '>' {
                    i += 1;
                    closed = true;
                    TokenKind::Type
                } else if ch == '\'' || ch == '"' {
                    i += 1;
                    while i < source.len() {
                        let next = source[i..].chars().next().unwrap();
                        i += next.len_utf8();
                        if next == ch {
                            break;
                        }
                    }
                    TokenKind::String
                } else if ch.is_alphabetic() || matches!(ch, '_' | ':' | '-') {
                    i += ch.len_utf8();
                    while i < source.len() {
                        let next = source[i..].chars().next().unwrap();
                        if !(next.is_alphanumeric() || matches!(next, '_' | ':' | '-' | '.')) {
                            break;
                        }
                        i += next.len_utf8();
                    }
                    TokenKind::Key
                } else {
                    i += ch.len_utf8();
                    TokenKind::Plain
                };
                push_web_token(&mut result, start..i, kind);
                if closed {
                    break;
                }
            }
            if closed && !source[start..].starts_with("</") && (tag == "script" || tag == "style") {
                let closing = format!("</{tag}");
                // Raw-text closing tags need a name boundary, not merely a prefix.
                let end = lower[i..]
                    .match_indices(&closing)
                    .find_map(|(offset, _)| {
                        let end = i + offset + closing.len();
                        (end == source.len()
                            || matches!(
                                source.as_bytes()[end],
                                b'>' | b'/' | b' ' | b'\n' | b'\r' | b'\t'
                            ))
                        .then_some(i + offset)
                    })
                    .unwrap_or(source.len());
                result.extend(
                    web_tokens(&source[i..end], tag == "style")
                        .into_iter()
                        .map(|(range, kind)| ((i + range.start)..(i + range.end), kind)),
                );
                i = end;
            }
        } else if source.as_bytes()[i] == b'&'
            && source[i..]
                .find(';')
                .is_some_and(|end| end < 32 && !source[i..i + end].contains(char::is_whitespace))
        {
            i += source[i..].find(';').unwrap() + 1;
            push_web_token(&mut result, start..i, TokenKind::Number);
        } else {
            i += source[i..].chars().next().unwrap().len_utf8();
            push_web_token(&mut result, start..i, TokenKind::Plain);
        }
    }
    result
}
fn web_tokens(source: &str, css: bool) -> Vec<(Range<usize>, TokenKind)> {
    if !css {
        return source_syntax::script(source, false);
    }
    let mut result = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let ch = source[i..].chars().next().unwrap();
        let kind = if source[i..].starts_with("/*") {
            i = source[i + 2..]
                .find("*/")
                .map_or(source.len(), |end| i + 2 + end + 2);
            TokenKind::Comment
        } else if !css && source[i..].starts_with("//") {
            i = source[i..].find('\n').map_or(source.len(), |end| i + end);
            TokenKind::Comment
        } else if matches!(ch, '\'' | '"' | '`') {
            i += ch.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                i += next.len_utf8();
                if next == '\\' && i < source.len() {
                    i += source[i..].chars().next().unwrap().len_utf8();
                } else if next == ch {
                    break;
                }
            }
            TokenKind::String
        } else if ch.is_ascii_digit() || (css && ch == '#') {
            i += ch.len_utf8();
            while i < source.len()
                && (source.as_bytes()[i].is_ascii_alphanumeric()
                    || matches!(source.as_bytes()[i], b'.' | b'%'))
            {
                i += 1;
            }
            TokenKind::Number
        } else if ch.is_alphabetic() || matches!(ch, '_' | '$' | '-') {
            i += ch.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !(next.is_alphanumeric() || matches!(next, '_' | '$' | '-')) {
                    break;
                }
                i += next.len_utf8();
            }
            let word = &source[start..i];
            if (!css
                && matches!(
                    word,
                    "const"
                        | "let"
                        | "var"
                        | "function"
                        | "return"
                        | "if"
                        | "else"
                        | "for"
                        | "while"
                        | "class"
                        | "new"
                        | "async"
                        | "await"
                        | "import"
                        | "export"
                        | "throw"
                        | "try"
                        | "catch"
                        | "true"
                        | "false"
                        | "null"
                        | "undefined"
                ))
                || (css && source[i..].trim_start().starts_with(':'))
            {
                TokenKind::Key
            } else {
                TokenKind::Plain
            }
        } else {
            i += ch.len_utf8();
            TokenKind::Plain
        };
        push_web_token(&mut result, start..i, kind);
    }
    result
}

fn rust_tokens(source: &str) -> Vec<(Range<usize>, TokenKind)> {
    let mut result: Vec<(Range<usize>, TokenKind)> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let tail = &source[i..];
        let ch = tail.chars().next().unwrap();
        let mut kind = TokenKind::Plain;
        if tail.starts_with("//") {
            i += tail.find('\n').unwrap_or(tail.len());
            kind = TokenKind::Comment;
        } else if tail.starts_with("/*") {
            i += 2;
            let mut depth = 1;
            while i < source.len() && depth > 0 {
                if source[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if source[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += source[i..].chars().next().unwrap().len_utf8();
                }
            }
            kind = TokenKind::Comment;
        } else if let Some(end) = rust_literal_end(tail) {
            i += end;
            kind = TokenKind::String;
        } else if ch.is_ascii_digit() {
            i += 1;
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if next.is_ascii_alphanumeric()
                    || next == '_'
                    || (next == '.' && source[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
                    || ((next == '+' || next == '-') && source[..i].ends_with(['e', 'E']))
                {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            kind = TokenKind::Number;
        } else if ch.is_alphabetic() || ch == '_' || ch == '\'' {
            i += ch.len_utf8();
            if tail.starts_with("r#") {
                i += 1;
            }
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if next.is_alphanumeric() || next == '_' {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            let word = &source[start..i];
            kind = if matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "const"
                    | "continue"
                    | "crate"
                    | "dyn"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "fn"
                    | "for"
                    | "if"
                    | "impl"
                    | "in"
                    | "let"
                    | "loop"
                    | "match"
                    | "mod"
                    | "move"
                    | "mut"
                    | "pub"
                    | "ref"
                    | "return"
                    | "self"
                    | "Self"
                    | "static"
                    | "struct"
                    | "super"
                    | "trait"
                    | "true"
                    | "type"
                    | "unsafe"
                    | "use"
                    | "where"
                    | "while"
                    | "abstract"
                    | "become"
                    | "box"
                    | "do"
                    | "final"
                    | "macro"
                    | "override"
                    | "priv"
                    | "try"
                    | "typeof"
                    | "unsized"
                    | "virtual"
                    | "yield"
                    | "gen"
            ) {
                TokenKind::Keyword
            } else if ch == '\''
                || ch.is_uppercase()
                || matches!(
                    word,
                    "bool"
                        | "char"
                        | "str"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "f32"
                        | "f64"
                )
            {
                TokenKind::Type
            } else if source[i..].trim_start().starts_with(['(', '!'])
                || source[..start]
                    .trim_end()
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    == Some("fn")
            {
                TokenKind::Function
            } else if source[..start].trim_end().ends_with('.')
                && !source[..start].trim_end().ends_with("..")
            {
                TokenKind::Field
            } else {
                TokenKind::Plain
            };
        } else {
            i += ch.len_utf8();
        }
        if let Some((range, previous)) = result.last_mut()
            && *previous == kind
        {
            range.end = i;
        } else {
            result.push((start..i, kind));
        }
    }
    result
}

fn utf16_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let convert = |offset| {
        let mut count = 0;
        for (i, c) in text.char_indices() {
            if count >= offset {
                return i;
            }
            count += c.len_utf16();
        }
        text.len()
    };
    convert(range.start)..convert(range.end)
}

// Use shape_text for rich runs: shape_line merges adjacent fonts with identical decorations.
pub(super) fn line_visual_columns(text: &str) -> usize {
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

pub(super) fn estimate_wrapped_lines(columns: usize, advance: Pixels, wrap_width: Pixels) -> usize {
    if columns == 0 || wrap_width <= px(0.) || advance <= px(0.) {
        1
    } else {
        ((columns as f32 * f32::from(advance)) / f32::from(wrap_width))
            .ceil()
            .max(1.) as usize
    }
}

#[derive(Clone)]
enum EditorLineShape {
    Plain(ShapedLine),
    Rich(std::sync::Arc<gpui::WrappedLine>),
}
#[derive(Clone)]
pub(super) struct EditorLine {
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
    pub(super) fn shape(
        window: &Window,
        rich: bool,
        text: SharedString,
        size: Pixels,
        runs: &[TextRun],
        _: Option<usize>,
    ) -> Self {
        Self::shape_wrapped(window, rich, text, size, runs, None)
    }

    pub(super) fn shape_wrapped(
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
    fn display_index(tabs: &[(usize, Range<usize>)], index: usize) -> usize {
        let previous = tabs.partition_point(|(source, _)| *source < index);
        if previous == 0 {
            index
        } else {
            let (source, display) = &tabs[previous - 1];
            index + (display.end - source - 1)
        }
    }
    pub(super) fn len(&self) -> usize {
        self.source_len
    }
    pub(super) fn visual_lines(&self) -> usize {
        match &self.shape {
            EditorLineShape::Plain(_) => 1,
            EditorLineShape::Rich(line) => line.wrap_boundaries.len() + 1,
        }
    }
    pub(super) fn wrapped_height(&self, line_height: Pixels) -> Pixels {
        line_height * self.visual_lines() as f32
    }
    pub(super) fn x_for_index(&self, index: usize) -> Pixels {
        gpui::LineLayout::x_for_index(self, Self::display_index(&self.tabs, index))
    }
    pub(super) fn position_for_index(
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
    fn source_index_from_display(&self, index: usize, unwrapped_x: Pixels) -> usize {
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
    pub(super) fn closest_index_for_x(&self, x: Pixels) -> usize {
        let index = gpui::LineLayout::closest_index_for_x(self, x);
        self.source_index_from_display(index, x)
    }
    pub(super) fn closest_index_for_position(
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
    pub(super) fn selection_rects(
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
    pub(super) fn paint(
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
    pub(super) fn paint_background(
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

fn overlapping_ranges(sorted: &[Range<usize>], start: usize, end: usize) -> Vec<Range<usize>> {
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

struct CodeLine {
    search_matches: Vec<Range<usize>>,
    occurrence_matches: Vec<Range<usize>>,
    input: Entity<CodeCard>,
    start: usize,
    line: EditorLine,
    width: Pixels,
    line_height: Pixels,
}

/// A glyph-sized icon drawn over the spaces reserved before an inline link.
#[cfg(feature = "markdown")]
struct LinkIcon {
    bounds: Bounds<Pixels>,
    icon: super::Icon,
}

#[cfg(feature = "markdown")]
fn file_link_icon(url: &str) -> super::Icon {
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
        super::Icon::Folder
    } else {
        super::Icon::for_file_name(path)
    }
}

/// Size of the link glyph inside its reserved slot. It follows the body font
/// size instead of the slot width, so a heading does not inflate the icon, and
/// it is inset so the glyph never touches the surrounding text.
#[cfg(feature = "markdown")]
fn link_icon_size(font_size: Pixels, slot: Pixels) -> Pixels {
    (font_size * 0.76)
        .min(px(14.))
        .min(slot - px(4.))
        .max(px(0.))
}

/// Bounds of the link glyph drawn inside the slot reserved before a link.
/// `offset` is the link start measured from the beginning of `line`, and
/// `slot` is the number of spaces reserved for the glyph, so the same geometry
/// drives painting and hit testing.
#[cfg(feature = "markdown")]
fn link_icon_bounds(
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
fn link_tooltip_label(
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
        None => crate::paths::normalize_windows_verbatim_path(path),
    };
    let format_target = |target: &std::path::Path| {
        let display = crate::paths::display_path(target);
        match anchor {
            Some(anchor) => format!("{display}（第 {anchor} 行）"),
            None => display,
        }
    };
    if std::path::Path::new(path.as_ref()).is_absolute() {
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

struct LinePaint {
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
        let colors = CodeColors::for_theme(input.effective_theme());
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
                    extra_cursors.push(fill(
                        Bounds::new(
                            point(bounds.left() + pos.x, bounds.top() + pos.y),
                            size(px(1.5), self.line_height),
                        ),
                        rgb(0x007aff),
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
            let bracket_fill = rgba(if input.dark { 0x38bdf833 } else { 0x0284c722 });
            let bracket_border = rgba(if input.dark { 0x38bdf888 } else { 0x0284c777 });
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
        let mut file_link_underlines = Vec::new();
        #[cfg(feature = "markdown")]
        if let Some(rich) = &input.rich {
            let baseline = bounds.top()
                + (self.line_height - self.line.ascent - self.line.descent) / 2.
                + self.line.ascent;
            let underline_y = baseline + self.line.descent * 0.618;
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
                    rgb(file_link_color(input.dark)),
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
                        icon: file_link_icon(url),
                    });
                }
            }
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
                fill(
                    Bounds::new(
                        point(bounds.left() + pos.x, bounds.top() + pos.y),
                        size(px(1.5), self.line_height),
                    ),
                    rgb(0x007aff),
                )
            });
        let external = input.source_highlight.as_ref().and_then(|range| {
            let start = range.start.max(self.start);
            let end = range.end.min(end);
            (start < end).then_some(start..end)
        });
        let occurrence_fill = rgba(if input.dark { 0x60a5fa2e } else { 0x4c8bf522 });
        let occurrence_border = rgba(if input.dark { 0x60a5fa5e } else { 0x4c8bf54e });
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
                    gpui::rgb_to_hsla(gpui::rgba(if input.dark {
                        0xffa733aa
                    } else {
                        0xffa733bb
                    }))
                } else {
                    super::search_highlight::color(input.dark)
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
                            rgba(if input.dark { 0xf87171ee } else { 0xdc2626ee })
                        }
                        CodeDiagnosticSeverity::Warning => {
                            rgba(if input.dark { 0xfbbf24ee } else { 0xd97706ee })
                        }
                        CodeDiagnosticSeverity::Info => {
                            rgba(if input.dark { 0x60a5facc } else { 0x2563ebcc })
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
            let link_color = gpui::rgb_to_hsla(rgb(file_link_color(self.input.read(cx).dark)));
            for icon in paint.link_icons.drain(..) {
                let _ = window.paint_svg(
                    icon.bounds,
                    format!("glint-ui/icons/{}.svg", icon.icon.name()).into(),
                    None,
                    gpui::TransformationMatrix::unit(),
                    link_color,
                    cx,
                );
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

fn viewport_gutter_width(line_count: usize) -> Pixels {
    px((line_count.to_string().len() as f32 * 8. + 20.).max(42.))
}

impl CodeCard {
    fn viewport_horizontal_scrollbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.viewport_scrollbar(false, cx)
    }

    fn viewport_scrollbar(&self, vertical: bool, cx: &mut Context<Self>) -> gpui::Div {
        let entity = cx.entity();
        let scroll = if vertical {
            if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            }
        } else {
            self.scroll.clone()
        };
        let drag = if vertical {
            self.vertical_scrollbar_drag.clone()
        } else {
            self.scrollbar_drag.clone()
        };
        let dark = self.dark;
        let jetbrains_dark = self.effective_theme() == crate::theme::ThemePreset::JetBrainsDark;
        div()
            .when(vertical, |rail| rail.w(px(12.)).h_full())
            .when(!vertical, |rail| rail.h(px(12.)).w_full())
            .flex_shrink_0()
            .debug_selector(move || {
                if vertical {
                    "code-card-vertical-scrollbar"
                } else {
                    "code-card-horizontal-scrollbar"
                }
                .into()
            })
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        let maximum = if vertical {
                            scroll.max_offset().y
                        } else {
                            entity
                                .read(cx)
                                .viewport_cache
                                .as_ref()
                                .map_or(px(0.), |cache| {
                                    let gutter = viewport_gutter_width(cache.ranges.len())
                                        + if entity.read(cx).json_folding
                                            && entity.read(cx).is_foldable()
                                        {
                                            px(16.)
                                        } else {
                                            px(0.)
                                        };
                                    (cache.width + gutter + px(26.) - bounds.size.width).max(px(0.))
                                })
                        };
                        let extent = if vertical {
                            bounds.size.height
                        } else {
                            bounds.size.width
                        };
                        if maximum <= px(0.) || extent <= px(4.) {
                            return None;
                        }
                        let track = bounds.inset(px(2.));
                        let length = if vertical {
                            track.size.height
                        } else {
                            track.size.width
                        };
                        let width = (length * (extent / (extent + maximum)))
                            .max(px(24.))
                            .min(length);
                        let travel = length - width;
                        let offset = if vertical {
                            scroll.offset().y
                        } else {
                            scroll.offset().x
                        };
                        let position = travel * (-offset / maximum).clamp(0., 1.);
                        let thumb = if vertical {
                            Bounds::new(
                                point(bounds.left() + px(3.), track.top() + position),
                                size(px(6.), width),
                            )
                        } else {
                            Bounds::new(
                                point(track.left() + position, bounds.top() + px(3.)),
                                size(width, px(6.)),
                            )
                        };
                        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                        let mut ruler_ticks: Vec<(f32, u8)> = Vec::new();
                        if vertical && active_editor_settings(cx).overview_ruler {
                            let card = entity.read(cx);
                            let total_len = card.content.len().max(1) as f32;
                            if let Some((content, _, matches)) = &card.occurrence_cache
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 0));
                                    }
                                }
                            }
                            if let Some((content, query, matches)) = &card.search_cache
                                && content == &card.content
                                && query == &card.search_query
                                && !query.is_empty()
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 1));
                                    }
                                }
                            }
                            if let Some((content, diags)) = &card.diagnostics
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for diag in diags.iter() {
                                    let ratio = (diag.range.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    let kind = match diag.severity {
                                        CodeDiagnosticSeverity::Error => 2,
                                        CodeDiagnosticSeverity::Warning => 3,
                                        CodeDiagnosticSeverity::Info => 0,
                                    };
                                    if last_bucket != Some(bucket) || kind == 2 {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, kind));
                                    }
                                }
                            }
                        }
                        Some((hitbox, thumb, track, maximum, travel, scroll.clone(), ruler_ticks))
                    },
                    move |_, geometry, window, _| {
                        let Some((hitbox, thumb, track, maximum, travel, scroll, ruler_ticks)) =
                            geometry
                        else {
                            return;
                        };
                        for (ratio, kind) in ruler_ticks {
                            let y = track.top() + track.size.height * ratio;
                            let color = match kind {
                                2 => rgba(if dark { 0xf87171ee } else { 0xdc2626ee }),
                                3 => rgba(if dark { 0xfbbf24dd } else { 0xd97706dd }),
                                1 => rgba(if dark { 0xfbbf24cc } else { 0xd97706cc }),
                                _ => rgba(if dark { 0x60a5fabb } else { 0x2563ebaa }),
                            };
                            window.paint_quad(gpui::fill(
                                Bounds::new(point(track.left() + px(1.), y), size(px(6.), px(2.))),
                                color,
                            ));
                        }
                        window.paint_quad(gpui::quad(
                            thumb,
                            px(3.),
                            rgba(if jetbrains_dark {
                                0xffffff28
                            } else if dark {
                                0xffffff55
                            } else {
                                0x00000044
                            }),
                            px(0.),
                            rgba(0),
                            Default::default(),
                        ));
                        window.set_cursor_style(gpui::CursorStyle::Arrow, &hitbox);
                        let down_scroll = scroll.clone();
                        let down_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !hitbox.is_hovered(window)
                            {
                                return;
                            }
                            cx.stop_propagation();
                            window.prevent_default();
                            let grab = if thumb.contains(&event.position) {
                                if vertical {
                                    event.position.y - thumb.top()
                                } else {
                                    event.position.x - thumb.left()
                                }
                            } else {
                                if vertical {
                                    thumb.size.height / 2.
                                } else {
                                    thumb.size.width / 2.
                                }
                            };
                            down_drag.set(Some(grab));
                            Self::set_scrollbar_position(
                                &down_scroll,
                                if vertical {
                                    event.position.y - grab - track.top()
                                } else {
                                    event.position.x - grab - track.left()
                                },
                                travel,
                                maximum,
                                vertical,
                            );
                            window.refresh();
                        });
                        let move_scroll = scroll.clone();
                        let move_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            if let Some(grab) = move_drag.get() {
                                if !event.dragging() {
                                    move_drag.set(None);
                                } else {
                                    Self::set_scrollbar_position(
                                        &move_scroll,
                                        if vertical {
                                            event.position.y - grab - track.top()
                                        } else {
                                            event.position.x - grab - track.left()
                                        },
                                        travel,
                                        maximum,
                                        vertical,
                                    );
                                    cx.stop_propagation();
                                }
                                window.refresh();
                            }
                        });
                        let up_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && up_drag.take().is_some()
                            {
                                cx.stop_propagation();
                                window.refresh();
                            }
                        });
                    },
                )
                .size_full(),
            )
    }

    fn set_scrollbar_position(
        scroll: &ScrollHandle,
        position: Pixels,
        travel: Pixels,
        maximum: Pixels,
        vertical: bool,
    ) {
        let ratio = if travel > px(0.) {
            (position / travel).clamp(0., 1.)
        } else {
            0.
        };
        let offset = scroll.offset();
        scroll.set_offset(if vertical {
            point(offset.x, -maximum * ratio)
        } else {
            point(-maximum * ratio, offset.y)
        });
    }

    /// Returns true when the viewport used the wheel delta itself, so the
    /// caller can keep the conversation from scrolling at the same time.
    fn viewport_wheel(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.activate_window(window, cx);
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
        if event.modifiers.shift {
            if self.soft_wrap {
                return false;
            }
            let (width, gutter_width) =
                self.viewport_cache
                    .as_ref()
                    .map_or((px(0.), px(42.)), |cache| {
                        (
                            cache.width,
                            viewport_gutter_width(cache.ranges.len())
                                + if self.json_folding && self.is_foldable() {
                                    px(16.)
                                } else {
                                    px(0.)
                                },
                        )
                    });
            let bounds = self.viewport_scroll.0.borrow().base_handle.bounds();
            let max = (width + gutter_width + px(26.) - bounds.size.width).max(px(0.));
            let offset = self.scroll.offset();
            let horizontal = if event.modifiers.shift && delta.x == px(0.) {
                delta.y
            } else {
                delta.x
            };
            let next = (offset.x + horizontal).clamp(-max, px(0.));
            self.scroll.set_offset(point(next, px(0.)));
            if next != offset.x {
                cx.notify();
            }
            // Shift+wheel is horizontal intent for this card; never let it turn
            // into a vertical conversation scroll.
            true
        } else {
            let handle = if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            };
            let offset = handle.offset();
            let next = (offset.y + delta.y).clamp(-handle.max_offset().y, px(0.));
            if next != offset.y {
                handle.set_offset(point(offset.x, next));
                cx.notify();
                true
            } else {
                false
            }
        }
    }
    fn sticky_line_indent(line: &str) -> usize {
        let mut indent = 0usize;
        for ch in line.chars() {
            match ch {
                ' ' => indent += 1,
                '\t' => indent += 4,
                _ => break,
            }
        }
        indent
    }

    fn is_sticky_ignorable(trimmed: &str) -> bool {
        trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
            || trimmed.starts_with('#')
    }

    fn is_sticky_scope_opener(trimmed: &str) -> bool {
        trimmed.ends_with('{') || trimmed.ends_with(':') || trimmed.ends_with("=>")
    }

    fn sticky_scope_lines(
        content: &str,
        ranges: &[Range<usize>],
        target_line: usize,
    ) -> Vec<usize> {
        const MAX_STICKY_SCOPES: usize = 5;
        if target_line == 0 || target_line >= ranges.len() {
            return Vec::new();
        }
        let mut min_indent = None;
        for idx in target_line..ranges.len() {
            let line = &content[ranges[idx].clone()];
            if !Self::is_sticky_ignorable(line.trim()) {
                min_indent = Some(Self::sticky_line_indent(line));
                break;
            }
        }
        let Some(mut min_indent) = min_indent else {
            return Vec::new();
        };
        let mut scopes = Vec::new();
        for idx in (0..target_line).rev() {
            let line = &content[ranges[idx].clone()];
            let trimmed = line.trim();
            if Self::is_sticky_ignorable(trimmed) {
                continue;
            }
            let indent = Self::sticky_line_indent(line);
            if indent < min_indent {
                min_indent = indent;
                if Self::is_sticky_scope_opener(trimmed) {
                    scopes.push(idx);
                }
                if indent == 0 {
                    break;
                }
            }
        }
        scopes.reverse();
        if scopes.len() > MAX_STICKY_SCOPES {
            scopes.drain(..scopes.len() - MAX_STICKY_SCOPES);
        }
        scopes
    }

    fn sticky_scopes_for_scroll(
        content: &str,
        ranges: &[Range<usize>],
        scroll_top: f32,
        line_height: f32,
        visible: Option<&[usize]>,
        row_offsets: Option<&[f32]>,
    ) -> Vec<usize> {
        if scroll_top <= 0.5 || ranges.is_empty() || line_height <= 0. {
            return Vec::new();
        }
        let max_line = ranges.len() - 1;
        // Folded blocks hide rows, so a scroll row maps to a later source line.
        let source_line = |row: usize| match visible {
            Some(rows) if !rows.is_empty() => rows[row.min(rows.len() - 1)].min(max_line),
            _ => row.min(max_line),
        };
        let row_at_y = |y: f32| match row_offsets {
            Some(offsets) if offsets.len() >= 2 => offsets
                .partition_point(|offset| *offset <= y)
                .saturating_sub(1),
            _ => (y / line_height).floor() as usize,
        };
        let base_probe = source_line(row_at_y(scroll_top));
        let mut scopes = Self::sticky_scope_lines(content, ranges, base_probe);
        while !scopes.is_empty() {
            let probe = source_line(row_at_y(scroll_top + scopes.len() as f32 * line_height));
            let next = Self::sticky_scope_lines(content, ranges, probe);
            let prev_len = scopes.len();
            scopes.retain(|line| next.contains(line));
            if scopes.len() == prev_len {
                break;
            }
        }
        scopes
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sticky_scopes(
        &self,
        scopes: &[usize],
        ranges: &[Range<usize>],
        tokens: &[(Range<usize>, TokenKind)],
        refs: &[TextReference],
        gutter_width: Pixels,
        folding: bool,
        scroll_x: Pixels,
        font: &gpui::Font,
        font_size: Pixels,
        line_height: Pixels,
        colors: CodeColors,
        use_viewport_scroll: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if scopes.is_empty() {
            return None;
        }
        let gutter_pr = if folding { 5. } else { 9. };
        let reference_theme = self.reference_theme();
        let input = cx.entity();
        let rows = scopes
            .iter()
            .filter_map(|&index| {
                let range = ranges.get(index)?.clone();
                let start = range.start;
                let runs = token_slice(tokens, range.clone())
                    .iter()
                    .map(|(token, kind)| TextRun {
                        letter_spacing: None,
                        len: token.end.min(range.end) - token.start.max(range.start),
                        font: font.clone(),
                        color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    })
                    .collect::<Vec<_>>();
                let runs = reference_runs(runs, start, refs, reference_theme);
                let shaped = EditorLine::shape(
                    window,
                    false,
                    self.content[range].to_owned().into(),
                    font_size,
                    &runs,
                    None,
                );
                let line_number = (index + 1).to_string();
                let target_y = -(index as f32 * f32::from(line_height));
                Some(
                    div()
                        .id(SharedString::from(format!("code-sticky-line:{index}")))
                        .debug_selector(move || format!("code-sticky-line:{index}"))
                        .w_full()
                        .h(line_height)
                        .flex()
                        .cursor_pointer()
                        .hover(|row| row.bg(rgb(colors.head).opacity(0.45)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if use_viewport_scroll {
                                if this.soft_wrap {
                                    if let Some(cache) = &this.viewport_cache
                                        && let Ok(vis) = cache.visible.binary_search(&index)
                                        && let Some(&offset_y) = cache.row_offsets.get(vis)
                                    {
                                        let max_y =
                                            f32::from(this.scroll_y.max_offset().y).max(0.);
                                        let x = this.scroll_y.offset().x;
                                        this.scroll_y
                                            .set_offset(point(x, px(-offset_y.min(max_y))));
                                    }
                                } else {
                                    this.viewport_scroll
                                        .scroll_to_item(index, gpui::ScrollStrategy::Top);
                                }
                            } else {
                                let x = this.scroll_y.offset().x;
                                this.scroll_y.set_offset(point(x, px(target_y)));
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(gutter_width)
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_family(crate::code_font::family())
                                .overflow_hidden()
                                .pr(px(gutter_pr))
                                .border_r_1()
                                .border_color(rgb(colors.border))
                                .when(colors == CodeColors::JETBRAINS_DARK, |gutter| {
                                    gutter.text_color(rgb(0x585c65))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .text_right()
                                        .debug_selector(move || {
                                            format!("code-sticky-line-number:{index}")
                                        })
                                        .child(line_number),
                                )
                                .when(folding, |gutter| gutter.child(div().w(px(16.)).h_full())),
                        )
                        .child(
                            div().flex_1().min_w_0().h_full().overflow_hidden().child(
                                div()
                                    .relative()
                                    .ml(px(8.) + scroll_x)
                                    .w(shaped.width.max(px(1.)) + px(18.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .child(CodeLine {
                                        input: input.clone(),
                                        start,
                                        width: shaped.width,
                                        line: shaped,
                                        line_height,
                                        search_matches: Vec::new(),
                                        occurrence_matches: Vec::new(),
                                    }),
                            ),
                        )
                        .into_any_element(),
                )
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return None;
        }
        Some(
            div()
                .debug_selector(|| "code-card-sticky-scopes".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bg(rgb(colors.surface))
                .border_b_1()
                .border_color(rgb(colors.border))
                .shadow_sm()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    fn parse_inline_conflicts(
        content: &str,
        ranges: &[Range<usize>],
    ) -> Vec<(usize, usize, usize, String, String)> {
        let mut hunks = Vec::new();
        let mut start: Option<(usize, String)> = None;
        let mut mid: Option<usize> = None;
        for (line_idx, range) in ranges.iter().enumerate() {
            let line = content[range.clone()].trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("<<<<<<<") {
                start = Some((line_idx, rest.trim().to_owned()));
                mid = None;
            } else if start.is_some() && mid.is_none() && line.starts_with("=======") {
                mid = Some(line_idx);
            } else if let (Some((s, ours)), Some(m)) = (&start, mid)
                && let Some(rest) = line.strip_prefix(">>>>>>>")
            {
                hunks.push((*s, m, line_idx, ours.clone(), rest.trim().to_owned()));
                start = None;
                mid = None;
            }
        }
        hunks
    }

    fn resolve_inline_conflict(&mut self, hunk_index: usize, side: usize, cx: &mut Context<Self>) {
        let mut ranges = Vec::new();
        let mut start = 0usize;
        for (idx, byte) in self.content.bytes().enumerate() {
            if byte == b'\n' {
                ranges.push(start..idx);
                start = idx + 1;
            }
        }
        if start <= self.content.len() {
            ranges.push(start..self.content.len());
        }
        let hunks = Self::parse_inline_conflicts(&self.content, &ranges);
        let Some((s, m, e, _, _)) = hunks
            .get(hunk_index)
            .map(|(s, m, e, _, _)| (*s, *m, *e, (), ()))
        else {
            return;
        };
        let replace_start = ranges[s].start;
        let replace_end = if e + 1 < ranges.len() {
            ranges[e + 1].start
        } else {
            self.content.len()
        };
        let ours_start = if s + 1 < ranges.len() {
            ranges[s + 1].start
        } else {
            ranges[m].start
        };
        let ours = &self.content[ours_start..ranges[m].start];
        let theirs_start = if m + 1 < ranges.len() {
            ranges[m + 1].start
        } else {
            ranges[e].start
        };
        let theirs = &self.content[theirs_start..ranges[e].start];
        let replacement = match side {
            0 => ours.to_owned(),
            1 => theirs.to_owned(),
            _ => format!("{ours}{theirs}"),
        };
        if !self.read_only {
            self.remember();
        }
        let mut next = String::with_capacity(self.content.len());
        next.push_str(&self.content[..replace_start]);
        next.push_str(&replacement);
        next.push_str(&self.content[replace_end..]);
        self.content = next.into();
        let cursor = (replace_start + replacement.len()).min(self.content.len());
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.changed(cx);
    }

    fn attach_editing_actions(&self, card: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        card.on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::soft_newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::continue_after))
    }

    fn render_viewport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
    ) -> gpui::Div {
        let refs = self.resolved_references();
        let reference_theme = self.reference_theme();
        let mut font = window.text_style().font();
        font.family = crate::code_font::family();
        let font_size = px(13.);
        let key = LineCacheKey {
            code_font: crate::code_font::family(),
            content: self.content.clone(),
            revision: self.layout_revision,
            language: self.language.clone(),
            font: font.clone(),
            color: window.text_style().color,
            font_size,
            wrap_width: px(0.),
            dark: self.dark,
            theme: self.effective_theme(),
            prose: false,
            inherit_style: false,
            rich: false,
            marked: None,
            syntax_revision: crate::syntax::revision(),
        };
        if self
            .viewport_cache
            .as_ref()
            .is_none_or(|cache| cache.key != key)
        {
            let reset_scroll = self
                .viewport_cache
                .as_ref()
                .is_none_or(|cache| self.read_only && cache.key.content != key.content);
            if self
                .viewport_cache
                .as_ref()
                .is_some_and(|cache| cache.key.content != key.content)
            {
                // Line numbers shifted; stale folds would hide the wrong lines.
                self.collapsed_json.clear();
            }
            let mut offset = 0;
            let ranges = self
                .content
                .split('\n')
                .map(|line| {
                    let range = offset..offset + line.len();
                    offset += line.len() + 1;
                    range
                })
                .collect();
            self.viewport_cache = Some(ViewportCache {
                key,
                ranges,
                line_columns: Vec::new(),
                folds: None,
                visible: vec![],
                fold_revision: u64::MAX,
                row_offsets: Vec::new(),
                measured_visual_lines: HashMap::new(),
                wrap_width_px: 0,
                offsets_wrap_px: u32::MAX,
                offsets_fold_revision: u64::MAX,
                tokens: tokens(&self.content, &self.language),
                lines: HashMap::new(),
                width: px(0.),
            });
            if reset_scroll {
                self.collapsed_json.clear();
                self.viewport_scroll
                    .scroll_to_item(0, gpui::ScrollStrategy::Top);
                self.scroll.set_offset(point(px(0.), px(0.)));
                self.scroll_y.set_offset(point(px(0.), px(0.)));
            }
        }
        self.last_lines.clear();
        let folding = self.json_folding && self.is_foldable();
        let annotations = self
            .line_annotations
            .as_ref()
            .filter(|(content, _)| *content == self.content)
            .map(|(_, lines)| lines.clone());
        let is_json = self.is_json();
        let is_markdown = matches!(
            self.language.to_ascii_lowercase().as_str(),
            "md" | "markdown"
        );
        let cache = self.viewport_cache.as_mut().unwrap();
        if folding && cache.folds.is_none() {
            cache.folds = Some(if is_json {
                super::json_folding::folds(&self.content)
            } else if is_markdown {
                super::json_folding::markdown_folds(&self.content)
            } else {
                super::json_folding::indent_folds(&self.content)
            });
        }
        let pending_reveal = self.pending_reveal.take().map(|hit| {
            let index = cache
                .ranges
                .partition_point(|line| line.start <= hit.start)
                .saturating_sub(1);
            if folding && let Some(folds) = &cache.folds {
                let before = self.collapsed_json.len();
                self.collapsed_json.retain(|start| {
                    !folds
                        .get(start)
                        .is_some_and(|fold| *start < index && index <= fold.end_line)
                });
                if before != self.collapsed_json.len() {
                    self.fold_revision = self.fold_revision.wrapping_add(1);
                }
            }
            (hit, index)
        });
        if cache.fold_revision != self.fold_revision {
            cache.visible = if folding {
                super::json_folding::visible_lines(
                    cache.ranges.len(),
                    cache.folds.as_ref().unwrap(),
                    &self.collapsed_json,
                )
            } else {
                (0..cache.ranges.len()).collect()
            };
            cache.fold_revision = self.fold_revision;
        }
        let source_count = cache.ranges.len();
        let count = cache.visible.len();
        let gutter_width =
            viewport_gutter_width(source_count) + if folding { px(16.) } else { px(0.) };
        let search_matches = self.cached_search_matches();
        let occurrence_matches = self.cached_symbol_occurrences(cx);
        if self.soft_wrap {
            return self.render_viewport_wrapped(
                window,
                cx,
                colors,
                font,
                font_size,
                gutter_width,
                folding,
                annotations,
                &refs,
                reference_theme,
                &search_matches,
                &occurrence_matches,
                pending_reveal,
            );
        }
        if let Some((hit, index)) = pending_reveal {
            let cache = self.viewport_cache.as_mut().unwrap();
            let range = cache.ranges[index].clone();
            let text: SharedString = self.content[range.clone()].to_owned().into();
            let runs = [TextRun {
                len: text.len(),
                font: font.clone(),
                color: gpui::rgb_to_hsla(rgb(colors.text)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            }];
            let line = EditorLine::shape(window, false, text, font_size, &runs, None);
            cache.width = cache.width.max(line.width);
            let start = line.x_for_index(hit.start - range.start);
            let end = line.x_for_index(hit.end.min(range.end) - range.start);
            let viewport_width = self
                .viewport_scroll
                .0
                .borrow()
                .base_handle
                .bounds()
                .size
                .width
                - gutter_width;
            let offset = self.scroll.offset();
            let left = -offset.x - px(8.);
            let right = left + viewport_width;
            let next_x = if hit.is_empty() {
                px(0.)
            } else if viewport_width <= px(0.) || (start >= left && end <= right) {
                offset.x
            } else if start < left || end - start >= viewport_width {
                -start
            } else {
                (viewport_width - px(8.) - end).min(px(0.))
            };
            if next_x != offset.x {
                self.scroll.set_offset(point(next_x, offset.y));
            }
            self.viewport_scroll.scroll_to_item(
                cache.visible.binary_search(&index).unwrap_or(0),
                gpui::ScrollStrategy::Center,
            );
        }
        let sticky_overlay = {
            let cache = self.viewport_cache.as_ref().unwrap();
            let base = &self.viewport_scroll.0.borrow().base_handle;
            let max_y = f32::from(base.max_offset().y).max(0.0);
            let scroll_top = (-f32::from(base.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &cache.ranges,
                scroll_top,
                LINE_HEIGHT,
                folding.then_some(cache.visible.as_slice()),
                None,
            );
            self.render_sticky_scopes(
                &scopes,
                &cache.ranges,
                &cache.tokens,
                &refs,
                gutter_width,
                folding,
                self.scroll.offset().x,
                &font,
                font_size,
                px(LINE_HEIGHT),
                colors,
                true,
                window,
                cx,
            )
        };
        let inline_conflicts = if self.conflict_highlights {
            let cache = self.viewport_cache.as_ref().unwrap();
            Self::parse_inline_conflicts(&self.content, &cache.ranges)
        } else {
            Vec::new()
        };
        let list = gpui::uniform_list(
            "code-card-viewport-lines",
            count,
            cx.processor(move |this, indexes: Range<usize>, window, cx| {
                this.activate_window(window, cx);
                let content = this.content.clone();
                let input = cx.entity();
                let offset = this.scroll.offset().x;
                let selected_lines = this.selected_lines;
                let conflict_total = inline_conflicts.len();
                let cache = this.viewport_cache.as_mut().unwrap();
                // Bound shaped glyph memory while retaining the document/token index.
                if cache.lines.len() > 512 {
                    cache.lines.clear();
                }
                indexes
                    .map(|visible_index| {
                        let index = cache.visible[visible_index];
                        let selected = selected_lines
                            .is_some_and(|(start, end)| start <= index + 1 && index + 1 <= end);
                        let fold = if folding {
                            cache.folds.as_ref().and_then(|folds| folds.get(&index))
                        } else {
                            None
                        };
                        let collapsed = fold.is_some() && this.collapsed_json.contains(&index);
                        let fold_close = if collapsed {
                            fold.map(|fold| {
                                content[fold.close_offset..cache.ranges[fold.end_line].end]
                                    .to_owned()
                            })
                        } else {
                            None
                        };
                        let range = cache.ranges[index].clone();
                        let start = range.start;
                        let line = cache
                            .lines
                            .entry(index)
                            .or_insert_with(|| {
                                let runs = token_slice(&cache.tokens, range.clone())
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
                                            underline: this
                                                .marked_range
                                                .as_ref()
                                                .filter(|marked| {
                                                    marked.start < to && marked.end > from
                                                })
                                                .map(|_| UnderlineStyle {
                                                    color: Some(gpui::rgb_to_hsla(
                                                        rgb(colors.text),
                                                    )),
                                                    thickness: px(1.),
                                                    wavy: false,
                                                }),
                                            strikethrough: None,
                                        })
                                    })
                                    .collect::<Vec<_>>();
                                let runs = reference_runs(runs, start, &refs, reference_theme);
                                EditorLine::shape(
                                    window,
                                    false,
                                    content[range].to_owned().into(),
                                    font_size,
                                    &runs,
                                    None,
                                )
                            })
                            .clone();
                        let row_width = line.width
                            + if fold_close.is_some() {
                                px(80.)
                            } else {
                                px(0.)
                            };
                        cache.width = cache.width.max(row_width);
                        let end = start + line.len();
                        let reference_tooltips = Self::reference_tooltips(
                            &content,
                            reference_theme,
                            &refs,
                            (start, &line),
                            px(0.),
                            px(LINE_HEIGHT),
                            cx,
                        );
                        let conflict_role = inline_conflicts.iter().enumerate().find_map(
                            |(h, (s, m, e, ours_lbl, theirs_lbl))| {
                                if index < *s || index > *e {
                                    None
                                } else {
                                    Some((h, *s, *m, *e, ours_lbl.clone(), theirs_lbl.clone()))
                                }
                            },
                        );
                        let row_bg = match &conflict_role {
                            Some((_, s, m, e, _, _)) => {
                                if index == *s {
                                    Some(if this.dark {
                                        rgba(0x2563eb45)
                                    } else {
                                        rgb(0xc7dcff)
                                    })
                                } else if index > *s && index < *m {
                                    Some(if this.dark {
                                        rgba(0x2563eb1f)
                                    } else {
                                        rgb(0xeff5ff)
                                    })
                                } else if index == *m {
                                    Some(if this.dark {
                                        rgba(0x16a34a40)
                                    } else {
                                        rgb(0xccebd6)
                                    })
                                } else if index > *m && index < *e {
                                    Some(if this.dark {
                                        rgba(0x16a34a1c)
                                    } else {
                                        rgb(0xedf9f0)
                                    })
                                } else {
                                    Some(if this.dark {
                                        rgba(0x16a34a28)
                                    } else {
                                        rgb(0xdaf2e1)
                                    })
                                }
                            }
                            None => None,
                        };
                        let mut row = div()
                            .w_full()
                            .h(px(LINE_HEIGHT))
                            .flex()
                            .group(format!("code-row-{index}"))
                            .when_some(row_bg, |row, bg_color| row.bg(bg_color))
                            .when(row_bg.is_none() && selected, |row| {
                                row.bg(rgb(colors.key).opacity(0.09))
                            });
                        if let Some((h, s, m, _, _, _)) = &conflict_role {
                            if index == *s + 1 {
                                let h = *h;
                                row = row.debug_selector(move || format!("merge-side:{h}:0"));
                            } else if index == *m + 1 {
                                let h = *h;
                                row = row.debug_selector(move || format!("merge-side:{h}:1"));
                            }
                        }
                        let row = row.child(
                            div()
                                .w(gutter_width)
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_family(crate::code_font::family())
                                .overflow_hidden()
                                .pr(px(if folding { 5. } else { 9. }))
                                .border_r_1()
                                .border_color(rgb(colors.border))
                                .when(colors == CodeColors::JETBRAINS_DARK, |gutter| {
                                    gutter.text_color(rgb(0x585c65))
                                })
                                .when(selected, |gutter| {
                                    gutter
                                        .border_color(rgb(colors.key))
                                        .text_color(rgb(colors.key))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .text_right()
                                        .debug_selector(move || format!("code-line-number:{index}"))
                                        .child((index + 1).to_string()),
                                )
                                .when(folding, |gutter| {
                                    gutter.child(
                                        div()
                                            .id(("json-fold", index))
                                            .w(px(16.))
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(fold.is_some(), |button| {
                                                button
                                                    .debug_selector(move || {
                                                        format!("json-fold-{}", index + 1).into()
                                                    })
                                                    .cursor(gpui::CursorStyle::PointingHand)
                                                    .child(if collapsed { "▸" } else { "▾" })
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_json_fold(index, cx);
                                                    }))
                                            }),
                                    )
                                }),
                        );
                        if let Some((h, s, m, e, ours_lbl, theirs_lbl)) = conflict_role
                            && (index == s || index == m || index == e)
                        {
                            let accent_text = if this.dark { 0x93c5fd } else { 0x1d4ed8 };
                            let incoming_text = if this.dark { 0x86efac } else { 0x15803d };
                            let bar = if index == s {
                                let label = if ours_lbl.is_empty() {
                                    "当前".to_owned()
                                } else {
                                    format!("当前 · {ours_lbl}")
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_size(px(11.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(colors.text))
                                                    .child(label),
                                            )
                                            .children(
                                                [
                                                    ("采用当前", 0usize),
                                                    ("采用传入", 1usize),
                                                    ("保留两者", 2usize),
                                                ]
                                                .into_iter()
                                                .map(|(btn_label, side)| {
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "inline-merge-choice:{h}:{side}"
                                                        )))
                                                        .debug_selector(move || {
                                                            format!("merge-choice:{h}:{side}")
                                                        })
                                                        .cursor_pointer()
                                                        .text_color(rgb(accent_text))
                                                        .hover(|s| s.underline())
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.resolve_inline_conflict(
                                                                    h, side, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(btn_label)
                                                }),
                                            ),
                                    )
                                    .child(div().text_color(rgb(colors.comment)).child(format!(
                                        "{}/{}",
                                        h + 1,
                                        conflict_total
                                    )))
                            } else if index == m {
                                let label = if theirs_lbl.is_empty() {
                                    "传入".to_owned()
                                } else {
                                    format!("传入 · {theirs_lbl}")
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(incoming_text))
                                    .child(label)
                            } else {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .border_b_1()
                                    .border_color(rgb(incoming_text).opacity(0.4))
                            };
                            return row.child(bar).into_any_element();
                        }
                        row.child(
                            div().flex_1().min_w_0().h_full().overflow_hidden().child(
                                div()
                                    .relative()
                                    .ml(px(8.) + offset)
                                    .w(row_width + px(18.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .child(
                                        div().flex_shrink_0().child(CodeLine {
                                            input: input.clone(),
                                            start,
                                            width: line.width,
                                            line,
                                            line_height: px(LINE_HEIGHT),
                                            search_matches: overlapping_ranges(
                                                &search_matches,
                                                start,
                                                end,
                                            ),
                                            occurrence_matches: overlapping_ranges(
                                                &occurrence_matches,
                                                start,
                                                end,
                                            ),
                                        }),
                                    )
                                    .children(fold_close.map(|close_text| {
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .id(("fold-pill", index))
                                                    .debug_selector(move || {
                                                        format!("code-fold-pill-{}", index + 1)
                                                    })
                                                    .ml(px(6.))
                                                    .px(px(6.))
                                                    .h(px(15.))
                                                    .rounded(px(4.))
                                                    .bg(rgb(colors.head))
                                                    .border_1()
                                                    .border_color(rgb(colors.border).opacity(0.7))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(12.))
                                                    .line_height(px(12.))
                                                    .text_color(rgb(colors.comment))
                                                    .cursor(gpui::CursorStyle::PointingHand)
                                                    .hover(|pill| {
                                                        pill.bg(rgb(colors.key).opacity(0.18))
                                                            .border_color(
                                                                rgb(colors.key).opacity(0.45),
                                                            )
                                                            .text_color(rgb(colors.text))
                                                    })
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_json_fold(index, cx);
                                                    }))
                                                    .child("···"),
                                            )
                                            .when(!close_text.is_empty(), |wrap| {
                                                wrap.child(
                                                    div()
                                                        .ml(px(6.))
                                                        .whitespace_nowrap()
                                                        .text_color(rgb(colors.comment))
                                                        .child(close_text),
                                                )
                                            })
                                    }))
                                    .children(
                                        annotations
                                            .as_ref()
                                            .and_then(|lines| lines.get(index))
                                            .filter(|note| !note.is_empty())
                                            .map(|note| {
                                                div()
                                                    .ml(px(32.))
                                                    .flex_shrink_0()
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.))
                                                    .italic()
                                                    .text_color(rgb(colors.comment).opacity(0.68))
                                                    .invisible()
                                                    .group_hover(
                                                        format!("code-row-{index}"),
                                                        |style| style.visible(),
                                                    )
                                                    .child(note.clone())
                                            }),
                                    )
                                    .children(reference_tooltips),
                            ),
                        )
                        .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.viewport_scroll);
        let paint_viewport_offset = self.viewport_scroll.0.borrow().base_handle.offset();
        let card_for_scroll = cx.entity();
        div()
            .on_children_prepainted(move |_, _, cx| {
                card_for_scroll.update(cx, |this, cx| {
                    if this.viewport_scroll.0.borrow().base_handle.offset()
                        != paint_viewport_offset
                    {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .key_context("GlassCodeCard")
            .track_focus(&self.focus_handle)
            .text_size(font_size)
            .line_height(px(LINE_HEIGHT))
            .text_color(rgb(colors.comment))
            .bg(rgb(colors.surface))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(self.hovered_preview_link, |source| source.cursor_pointer())
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::expand_selection))
            .on_action(cx.listener(Self::shrink_selection))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::quote_selection))
            .when(!self.read_only, |card| {
                self.attach_editing_actions(card, cx)
            })
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    if this.context_menu.take().is_some() {
                        cx.stop_propagation();
                        cx.notify();
                    } else if !this.extra_selections.is_empty() {
                        this.extra_selections.clear();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }
                let select_next = (key.eq_ignore_ascii_case("j")
                    && event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform)
                    || (key.eq_ignore_ascii_case("d")
                        && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.shift);
                if select_next && this.select_next_occurrence(cx) {
                    cx.stop_propagation();
                }
            }))
            .children(self.show_header.then(|| {
                div()
                    .h(px(35.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(colors.head))
                    .child(self.language.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(list)
                            .children(sticky_overlay)
                            .child(
                                gpui::canvas(
                                    |bounds, window, _| {
                                        window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
                                    },
                                    {
                                        let entity = cx.entity().downgrade();
                                        let strong = cx.entity();
                                        let focus = self.focus_handle.clone();
                                        let read_only = self.read_only;
                                        move |bounds, hitbox: gpui::Hitbox, window, cx| {
                                            if !read_only {
                                                window.handle_input(
                                                    &focus,
                                                    ElementInputHandler::new(
                                                        bounds,
                                                        strong.clone(),
                                                    ),
                                                    cx,
                                                );
                                            }
                                            window.on_mouse_event(
                                    move |event: &gpui::ScrollWheelEvent, phase, window, cx| {
                                        if phase == gpui::DispatchPhase::Capture
                                            && hitbox.should_handle_scroll(window)
                                        {
                                            let consumed = entity
                                                .update(cx, |this, cx| {
                                                    this.viewport_wheel(event, window, cx)
                                                })
                                                .unwrap_or(false);
                                            // Once the inner viewport is pinned at the edge
                                            // the same wheel must reach the conversation.
                                            if consumed {
                                                cx.stop_propagation();
                                            }
                                        }
                                    },
                                );
                                        }
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            ),
                    )
                    .child(self.viewport_scrollbar(true, cx)),
            )
            .child(
                div()
                    .pr(px(12.))
                    .child(self.viewport_horizontal_scrollbar(cx)),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_viewport_wrapped(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
        font: gpui::Font,
        font_size: Pixels,
        gutter_width: Pixels,
        folding: bool,
        annotations: Option<Rc<Vec<SharedString>>>,
        refs: &[TextReference],
        reference_theme: ThemePreset,
        search_matches: &[Range<usize>],
        occurrence_matches: &[Range<usize>],
        pending_reveal: Option<(Range<usize>, usize)>,
    ) -> gpui::Div {
        let resolved_font = window.text_system().resolve_font(&font);
        let advance = window
            .text_system()
            .advance(resolved_font, font_size, '0')
            .map_or(px(8.), |advance| advance.width);
        let viewport_width = self.scroll_y.bounds().size.width;
        let wrap_width = (viewport_width > px(0.))
            .then(|| (viewport_width - gutter_width - px(16.)).max(px(60.)));
        let content = self.content.clone();
        let marked_range = self.marked_range.clone();
        let input = cx.entity();

        {
            let cache = self.viewport_cache.as_mut().unwrap();
            cache.sync_wrapped_offsets(&content, advance, wrap_width);
        }

        let vh = f32::from(self.scroll_y.bounds().size.height);
        let compute_reveal_scroll = |cache: &mut ViewportCache,
                                     hit: &Range<usize>,
                                     index: usize,
                                     window: &Window|
         -> f32 {
            let vis_idx = cache.visible.binary_search(&index).unwrap_or(0);
            let line = cache.ensure_line(
                index,
                &content,
                marked_range.as_ref(),
                refs,
                reference_theme,
                &font,
                font_size,
                colors,
                wrap_width,
                window,
            );
            let range_start = cache.ranges[index].start;
            let pos =
                line.position_for_index(hit.start.saturating_sub(range_start), px(LINE_HEIGHT));
            let row_top = cache.row_offsets.get(vis_idx).copied().unwrap_or(0.);
            let total = cache.row_offsets.last().copied().unwrap_or(0.);
            let target_y = row_top + f32::from(pos.y);
            (target_y + LINE_HEIGHT * 0.5 - vh * 0.5).clamp(0., (total - vh).max(0.))
        };

        let mut reveal_target = None;
        if let Some((hit, index)) = pending_reveal {
            if wrap_width.is_none() || vh <= 0. {
                // Viewport bounds are not measured yet on the first layout pass;
                // retain pending_reveal until wrap_width and height are known.
                self.pending_reveal = Some(hit);
            } else {
                let desired = {
                    let cache = self.viewport_cache.as_mut().unwrap();
                    compute_reveal_scroll(cache, &hit, index, window)
                };
                self.scroll_y.set_offset(point(px(0.), px(-desired)));
                reveal_target = Some((hit, index));
            }
        }

        let visible_range = |offsets: &[f32], scroll_top: f32, height: f32, len: usize| {
            let start = offsets
                .partition_point(|offset| *offset < scroll_top)
                .saturating_sub(8)
                .min(len);
            let end = (offsets.partition_point(|offset| *offset <= scroll_top + height) + 8)
                .min(len);
            start..end
        };

        let mut scroll_top = (-f32::from(self.scroll_y.offset().y)).max(0.);
        let viewport_h = f32::from(self.scroll_y.bounds().size.height).max(24. * LINE_HEIGHT);
        let mut visible = {
            let cache = self.viewport_cache.as_ref().unwrap();
            visible_range(&cache.row_offsets, scroll_top, viewport_h, cache.visible.len())
        };

        if let Some(wrap_width) = wrap_width {
            let cache = self.viewport_cache.as_mut().unwrap();
            if cache.lines.len() > 512 {
                let retain_visible = &cache.visible[visible.clone()];
                cache.lines.retain(|idx, _| retain_visible.contains(idx));
            }
            for _ in 0..2 {
                let mut changed = false;
                for vis_idx in visible.clone() {
                    let index = cache.visible[vis_idx];
                    let prev = cache.visual_lines_for(index, advance, Some(wrap_width));
                    let line = cache.ensure_line(
                        index,
                        &content,
                        marked_range.as_ref(),
                        refs,
                        reference_theme,
                        &font,
                        font_size,
                        colors,
                        Some(wrap_width),
                        window,
                    );
                    let actual = line.visual_lines();
                    if actual != prev {
                        cache.measured_visual_lines.insert(index, actual);
                        changed = true;
                    } else {
                        cache.measured_visual_lines.entry(index).or_insert(actual);
                    }
                }
                if !changed {
                    break;
                }
                cache.rebuild_row_offsets(advance, Some(wrap_width));
                if let Some((ref hit, index)) = reveal_target {
                    let desired = compute_reveal_scroll(cache, hit, index, window);
                    self.scroll_y.set_offset(point(px(0.), px(-desired)));
                    scroll_top = desired;
                }
                visible = visible_range(
                    &cache.row_offsets,
                    scroll_top,
                    viewport_h,
                    cache.visible.len(),
                );
            }
        }

        let sticky_overlay = {
            let cache = self.viewport_cache.as_ref().unwrap();
            let max_y = f32::from(self.scroll_y.max_offset().y).max(0.0);
            let sticky_top = (-f32::from(self.scroll_y.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &cache.ranges,
                sticky_top,
                LINE_HEIGHT,
                folding.then_some(cache.visible.as_slice()),
                Some(&cache.row_offsets),
            );
            self.render_sticky_scopes(
                &scopes,
                &cache.ranges,
                &cache.tokens,
                refs,
                gutter_width,
                folding,
                px(0.),
                &font,
                font_size,
                px(LINE_HEIGHT),
                colors,
                true,
                window,
                cx,
            )
        };

        let inline_conflicts = if self.conflict_highlights {
            let cache = self.viewport_cache.as_ref().unwrap();
            Self::parse_inline_conflicts(&self.content, &cache.ranges)
        } else {
            Vec::new()
        };
        let conflict_total = inline_conflicts.len();

        let (top_spacer, bottom_spacer, row_items) = {
            let cache = self.viewport_cache.as_mut().unwrap();
            let top = cache.row_offsets.get(visible.start).copied().unwrap_or(0.);
            let bottom = cache.row_offsets.last().copied().unwrap_or(0.)
                - cache.row_offsets.get(visible.end).copied().unwrap_or(0.);
            let mut items = Vec::with_capacity(visible.len());
            for vis_idx in visible.clone() {
                let index = cache.visible[vis_idx];
                let row_height = (cache.row_offsets.get(vis_idx + 1).copied().unwrap_or(LINE_HEIGHT)
                    - cache.row_offsets.get(vis_idx).copied().unwrap_or(0.))
                .max(LINE_HEIGHT);
                let line = cache.ensure_line(
                    index,
                    &content,
                    marked_range.as_ref(),
                    refs,
                    reference_theme,
                    &font,
                    font_size,
                    colors,
                    wrap_width,
                    window,
                );
                let fold = if folding {
                    cache.folds.as_ref().and_then(|folds| folds.get(&index))
                } else {
                    None
                };
                let collapsed = fold.is_some() && self.collapsed_json.contains(&index);
                let fold_close = if collapsed {
                    fold.map(|fold| {
                        content[fold.close_offset..cache.ranges[fold.end_line].end].to_owned()
                    })
                } else {
                    None
                };
                let range = cache.ranges[index].clone();
                items.push((index, row_height, range, line, fold.is_some(), collapsed, fold_close));
            }
            (top, bottom.max(0.), items)
        };

        let selected_lines = self.selected_lines;
        let mut rows_container = div().w_full().flex_shrink_0().flex().flex_col();
        rows_container = rows_container.child(div().h(px(top_spacer)).flex_shrink_0());
        for (index, row_height, range, line, has_fold, collapsed, fold_close) in row_items {
            let start = range.start;
            let end = start + line.len();
            let selected =
                selected_lines.is_some_and(|(s, e)| s <= index + 1 && index + 1 <= e);
            let reference_tooltips = Self::reference_tooltips(
                &content,
                reference_theme,
                refs,
                (start, &line),
                px(0.),
                px(LINE_HEIGHT),
                cx,
            );
            let conflict_role = inline_conflicts.iter().enumerate().find_map(
                |(h, (s, m, e, ours_lbl, theirs_lbl))| {
                    if index < *s || index > *e {
                        None
                    } else {
                        Some((h, *s, *m, *e, ours_lbl.clone(), theirs_lbl.clone()))
                    }
                },
            );
            let row_bg = match &conflict_role {
                Some((_, s, m, e, _, _)) => {
                    if index == *s {
                        Some(if self.dark {
                            rgba(0x2563eb45)
                        } else {
                            rgb(0xc7dcff)
                        })
                    } else if index > *s && index < *m {
                        Some(if self.dark {
                            rgba(0x2563eb1f)
                        } else {
                            rgb(0xeff5ff)
                        })
                    } else if index == *m {
                        Some(if self.dark {
                            rgba(0x16a34a40)
                        } else {
                            rgb(0xccebd6)
                        })
                    } else if index > *m && index < *e {
                        Some(if self.dark {
                            rgba(0x16a34a1c)
                        } else {
                            rgb(0xedf9f0)
                        })
                    } else {
                        Some(if self.dark {
                            rgba(0x16a34a28)
                        } else {
                            rgb(0xdaf2e1)
                        })
                    }
                }
                None => None,
            };
            let mut row = div()
                .w_full()
                .h(px(row_height))
                .flex_shrink_0()
                .flex()
                .group(format!("code-row-{index}"))
                .when_some(row_bg, |row, bg_color| row.bg(bg_color))
                .when(row_bg.is_none() && selected, |row| {
                    row.bg(rgb(colors.key).opacity(0.09))
                });
            if let Some((h, s, m, _, _, _)) = &conflict_role {
                if index == *s + 1 {
                    let h = *h;
                    row = row.debug_selector(move || format!("merge-side:{h}:0"));
                } else if index == *m + 1 {
                    let h = *h;
                    row = row.debug_selector(move || format!("merge-side:{h}:1"));
                }
            }
            row = row.child(
                div()
                    .w(gutter_width)
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_start()
                    .font_family(crate::code_font::family())
                    .overflow_hidden()
                    .border_r_1()
                    .border_color(rgb(colors.border))
                    .when(colors == CodeColors::JETBRAINS_DARK, |gutter| {
                        gutter.text_color(rgb(0x585c65))
                    })
                    .when(selected, |gutter| {
                        gutter
                            .border_color(rgb(colors.key))
                            .text_color(rgb(colors.key))
                    })
                    .child(
                        div()
                            .w_full()
                            .h(px(LINE_HEIGHT))
                            .flex()
                            .items_center()
                            .pr(px(if folding { 5. } else { 9. }))
                            .child(
                                div()
                                    .flex_1()
                                    .text_right()
                                    .debug_selector(move || format!("code-line-number:{index}"))
                                    .child((index + 1).to_string()),
                            )
                            .when(folding, |gutter| {
                                gutter.child(
                                    div()
                                        .id(("json-fold", index))
                                        .w(px(16.))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(has_fold, |button| {
                                            button
                                                .debug_selector(move || {
                                                    format!("json-fold-{}", index + 1).into()
                                                })
                                                .cursor(gpui::CursorStyle::PointingHand)
                                                .child(if collapsed { "▸" } else { "▾" })
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation()
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_json_fold(index, cx);
                                                }))
                                        }),
                                )
                            }),
                    ),
            );
            if let Some((h, s, m, e, ours_lbl, theirs_lbl)) = conflict_role
                && (index == s || index == m || index == e)
            {
                let accent_text = if self.dark { 0x93c5fd } else { 0x1d4ed8 };
                let incoming_text = if self.dark { 0x86efac } else { 0x15803d };
                let bar = if index == s {
                    let label = if ours_lbl.is_empty() {
                        "当前".to_owned()
                    } else {
                        format!("当前 · {ours_lbl}")
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(11.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.text))
                                        .child(label),
                                )
                                .children(
                                    [
                                        ("采用当前", 0usize),
                                        ("采用传入", 1usize),
                                        ("保留两者", 2usize),
                                    ]
                                    .into_iter()
                                    .map(|(btn_label, side)| {
                                        div()
                                            .id(SharedString::from(format!(
                                                "inline-merge-choice:{h}:{side}"
                                            )))
                                            .debug_selector(move || {
                                                format!("merge-choice:{h}:{side}")
                                            })
                                            .cursor_pointer()
                                            .text_color(rgb(accent_text))
                                            .hover(|s| s.underline())
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.resolve_inline_conflict(h, side, cx);
                                            }))
                                            .child(btn_label)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .text_color(rgb(colors.comment))
                                .child(format!("{}/{}", h + 1, conflict_total)),
                        )
                } else if index == m {
                    let label = if theirs_lbl.is_empty() {
                        "传入".to_owned()
                    } else {
                        format!("传入 · {theirs_lbl}")
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(incoming_text))
                        .child(label)
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .border_b_1()
                        .border_color(rgb(incoming_text).opacity(0.4))
                };
                rows_container = rows_container.child(row.child(bar));
                continue;
            }
            let code_line_width = wrap_width.unwrap_or(line.width);
            let end_pos = line.position_for_index(line.len(), px(LINE_HEIGHT));
            let row = row.child(
                div().flex_1().min_w_0().h_full().overflow_hidden().px(px(8.)).child(
                    div()
                        .relative()
                        .w_full()
                        .h_full()
                        .child(CodeLine {
                            input: input.clone(),
                            start,
                            width: code_line_width,
                            line,
                            line_height: px(LINE_HEIGHT),
                            search_matches: overlapping_ranges(search_matches, start, end),
                            occurrence_matches: overlapping_ranges(
                                occurrence_matches,
                                start,
                                end,
                            ),
                        })
                        .children(fold_close.map(|close_text| {
                            div()
                                .absolute()
                                .left(end_pos.x + px(6.))
                                .top(end_pos.y)
                                .h(px(LINE_HEIGHT))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .id(("fold-pill", index))
                                        .debug_selector(move || {
                                            format!("code-fold-pill-{}", index + 1)
                                        })
                                        .px(px(6.))
                                        .h(px(15.))
                                        .rounded(px(4.))
                                        .bg(rgb(colors.head))
                                        .border_1()
                                        .border_color(rgb(colors.border).opacity(0.7))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.))
                                        .line_height(px(12.))
                                        .text_color(rgb(colors.comment))
                                        .cursor(gpui::CursorStyle::PointingHand)
                                        .hover(|pill| {
                                            pill.bg(rgb(colors.key).opacity(0.18))
                                                .border_color(rgb(colors.key).opacity(0.45))
                                                .text_color(rgb(colors.text))
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_json_fold(index, cx);
                                        }))
                                        .child("···"),
                                )
                                .when(!close_text.is_empty(), |wrap| {
                                    wrap.child(
                                        div()
                                            .ml(px(6.))
                                            .whitespace_nowrap()
                                            .text_color(rgb(colors.comment))
                                            .child(close_text),
                                    )
                                })
                        }))
                        .children(
                            annotations
                                .as_ref()
                                .and_then(|lines| lines.get(index))
                                .filter(|note| !note.is_empty())
                                .map(|note| {
                                    div()
                                        .absolute()
                                        .right_0()
                                        .top_0()
                                        .h(px(LINE_HEIGHT))
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .text_size(px(11.))
                                        .italic()
                                        .text_color(rgb(colors.comment).opacity(0.68))
                                        .invisible()
                                        .group_hover(format!("code-row-{index}"), |style| {
                                            style.visible()
                                        })
                                        .child(note.clone())
                                }),
                        )
                        .children(reference_tooltips),
                ),
            );
            rows_container = rows_container.child(row);
        }
        rows_container = rows_container.child(div().h(px(bottom_spacer)).flex_shrink_0());

        let paint_offset = self.scroll_y.offset();
        let card = cx.entity();
        let scroll_view = div()
            .on_children_prepainted(move |_, _, cx| {
                card.update(cx, |this, cx| {
                    let size = this.scroll_y.bounds().size;
                    if this.scroll_y.offset() != paint_offset
                        || (size.width - this.wrap_width).abs() > px(0.5)
                        || (this.pending_reveal.is_some()
                            && size.width > px(0.)
                            && size.height > px(0.))
                    {
                        this.wrap_width = size.width;
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("code-card-wrapped-viewport")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_y)
            .child(rows_container);

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .key_context("GlassCodeCard")
            .track_focus(&self.focus_handle)
            .text_size(font_size)
            .line_height(px(LINE_HEIGHT))
            .text_color(rgb(colors.comment))
            .bg(rgb(colors.surface))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(self.hovered_preview_link, |source| source.cursor_pointer())
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::expand_selection))
            .on_action(cx.listener(Self::shrink_selection))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::quote_selection))
            .when(!self.read_only, |card| {
                self.attach_editing_actions(card, cx)
            })
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    if this.context_menu.take().is_some() {
                        cx.stop_propagation();
                        cx.notify();
                    } else if !this.extra_selections.is_empty() {
                        this.extra_selections.clear();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }
                let select_next = (key.eq_ignore_ascii_case("j")
                    && event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform)
                    || (key.eq_ignore_ascii_case("d")
                        && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.shift);
                if select_next && this.select_next_occurrence(cx) {
                    cx.stop_propagation();
                }
            }))
            .children(self.show_header.then(|| {
                div()
                    .h(px(35.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(colors.head))
                    .child(self.language.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(scroll_view)
                            .children(sticky_overlay)
                            .child(
                                gpui::canvas(
                                    |bounds, window, _| {
                                        window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
                                    },
                                    {
                                        let entity = cx.entity().downgrade();
                                        let strong = cx.entity();
                                        let focus = self.focus_handle.clone();
                                        let read_only = self.read_only;
                                        move |bounds, hitbox: gpui::Hitbox, window, cx| {
                                            if !read_only {
                                                window.handle_input(
                                                    &focus,
                                                    ElementInputHandler::new(
                                                        bounds,
                                                        strong.clone(),
                                                    ),
                                                    cx,
                                                );
                                            }
                                            window.on_mouse_event(
                                                move |event: &gpui::ScrollWheelEvent,
                                                      phase,
                                                      window,
                                                      cx| {
                                                    if phase == gpui::DispatchPhase::Capture
                                                        && hitbox.should_handle_scroll(window)
                                                    {
                                                        let consumed = entity
                                                            .update(cx, |this, cx| {
                                                                this.viewport_wheel(
                                                                    event, window, cx,
                                                                )
                                                            })
                                                            .unwrap_or(false);
                                                        if consumed {
                                                            cx.stop_propagation();
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            ),
                    )
                    .child(self.viewport_scrollbar(true, cx)),
            )
    }
}

impl Render for CodeCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activate_window(window, cx);
        let colors = CodeColors::for_theme(self.effective_theme());
        let context_menu = self.context_menu_view(window, cx);
        if self.viewport && !self.prose {
            return self
                .render_viewport(window, cx, colors)
                .children(context_menu);
        }
        let refs = self.resolved_references();
        let focused = self.focus_handle.is_focused(window);
        #[cfg(feature = "markdown")]
        let rich_mode = self.rich.is_some();
        #[cfg(not(feature = "markdown"))]
        let rich_mode = false;
        let inherit_style = rich_mode || self.inherit_style;
        let font_size = if inherit_style {
            window.text_style().font_size.to_pixels(window.rem_size())
        } else {
            px(if self.prose { 14. } else { 13. })
        };
        let line_height = if inherit_style {
            // A heading can inherit the paragraph's fixed line height while
            // overriding its font size. Leave room for ascenders/descenders.
            window
                .text_style()
                .line_height_in_pixels(window.rem_size())
                .max(font_size * 1.4)
        } else {
            px(LINE_HEIGHT)
        };
        #[cfg(feature = "markdown")]
        let anchor = self
            .last_lines
            .iter()
            .find(|(start, line, _)| {
                *start <= self.selected_range.start
                    && self.selected_range.start <= *start + line.len()
            })
            .map(|(start, line, bounds)| {
                point(
                    bounds.left() + line.x_for_index(self.selected_range.start - *start),
                    bounds.top() - px(36.),
                )
            });
        let completion_popup = if focused && !self.read_only {
            self.completions
                .active(
                    &self.content,
                    &self.selected_range,
                    self.marked_range.is_some(),
                )
                .and_then(|active| {
                    self.last_lines
                        .iter()
                        .rev()
                        .find(|(start, _, _)| *start <= self.selected_range.end)
                        .map(|(start, line, bounds)| {
                            let position = point(
                                bounds.left()
                                    + line.x_for_index(
                                        (self.selected_range.end - *start).min(line.len()),
                                    ),
                                bounds.bottom() + px(4.),
                            );
                            let owner = cx.entity().downgrade();
                            let dismiss_owner = owner.clone();
                            completion_menu(
                                active,
                                self.completions.selected,
                                position,
                                self.effective_theme(),
                                move |index, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.choose_completion(index, window, cx)
                                    });
                                },
                                move |_, cx| {
                                    let _ = dismiss_owner.update(cx, |this, cx| {
                                        this.completions.dismiss();
                                        cx.notify();
                                    });
                                },
                            )
                        })
                })
        } else {
            None
        };
        self.last_lines.clear();
        let mut font = window.text_style().font();
        if !self.prose {
            font.family = crate::code_font::family();
        }
        let key = LineCacheKey {
            code_font: crate::code_font::family(),
            content: self.content.clone(),
            revision: self.layout_revision,
            language: self.language.clone(),
            font: font.clone(),
            color: window.text_style().color,
            font_size,
            wrap_width: self.wrap_width,
            dark: self.dark,
            theme: self.effective_theme(),
            prose: self.prose,
            inherit_style: self.inherit_style,
            rich: rich_mode,
            marked: self.marked_range.clone(),
            syntax_revision: crate::syntax::revision(),
        };
        if !self
            .line_cache
            .as_ref()
            .is_some_and(|cache| cache.key == key)
        {
            #[cfg(feature = "markdown")]
            let has_rich = self.rich.is_some();
            #[cfg(not(feature = "markdown"))]
            let has_rich = false;
            let all_tokens = if has_rich || self.inherit_style {
                Vec::new()
            } else {
                tokens(&self.content, &self.language)
            };
            let mut shaped = Vec::new();
            let mut width = px(0.);
            let mut start = 0;
            let prose_width =
                (self.wrap_width - px(if inherit_style { 0. } else { 30. })).max(px(1.));
            let prose_width = if self.wrap_width > px(0.) {
                prose_width
            } else {
                px(560.)
            };
            let mut segments: Vec<(String, bool, Option<EditorLine>)> = Vec::new();
            #[cfg(feature = "markdown")]
            let mut wrap_start = 0;
            for logical in self.content.split('\n') {
                let mut seg_start = 0;
                let mut pre_shaped = None;
                if self.prose && !logical.is_empty() {
                    let run = TextRun {
                        letter_spacing: None,
                        len: logical.len(),
                        font: font.clone(),
                        color: gpui::rgb_to_hsla(rgb(colors.text)),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    #[cfg(feature = "markdown")]
                    let measure_runs = self
                        .rich
                        .as_ref()
                        .map(|rich| {
                            rich.runs(
                                wrap_start..wrap_start + logical.len(),
                                &font,
                                window.text_style().color,
                                self.dark,
                            )
                        })
                        .unwrap_or_else(|| vec![run]);
                    #[cfg(not(feature = "markdown"))]
                    let measure_runs = vec![run];
                    let measured = EditorLine::shape(
                        window,
                        rich_mode,
                        logical.to_owned().into(),
                        font_size,
                        &measure_runs,
                        None,
                    );
                    if measured.width <= prose_width {
                        if has_rich {
                            pre_shaped = Some(measured);
                        }
                    } else {
                        let mut row_x = px(0.);
                        while measured.width - row_x > prose_width && seg_start < logical.len() {
                            let min_step = logical[seg_start..].chars().next().unwrap().len_utf8();
                            let mut cut = measured
                                .closest_index_for_x(row_x + prose_width)
                                .max(seg_start + min_step)
                                .min(logical.len());
                            while !logical.is_char_boundary(cut) {
                                cut -= 1;
                            }
                            // closest_index can choose the glyph just past the right edge.
                            // Move back to a boundary that actually fits before splitting the line.
                            while cut > seg_start + min_step
                                && measured.x_for_index(cut) - row_x > prose_width
                            {
                                cut = logical[..cut].char_indices().last().unwrap().0;
                            }
                            if let Some(space) = logical[seg_start..cut].rfind(' ')
                                && space > (cut - seg_start) / 2
                            {
                                cut = seg_start + space + 1;
                            }
                            #[cfg(feature = "markdown")]
                            if let Some(rich) = &self.rich {
                                let row_start = wrap_start + seg_start;
                                let wrap_at = wrap_start + cut;
                                // Keep the icon's spaces on the same row as the label.
                                for (range, _) in rich.file_links() {
                                    let slot_start = range.start - rich.icon_slot(range.start);
                                    if row_start < slot_start
                                        && slot_start < wrap_at
                                        && wrap_at <= range.start
                                    {
                                        cut = slot_start - wrap_start;
                                        break;
                                    }
                                }
                            }
                            segments.push((logical[seg_start..cut].to_owned(), false, None));
                            seg_start = cut;
                            row_x = measured.x_for_index(cut);
                        }
                    }
                }
                let tail = &logical[seg_start..];
                segments.push((tail.to_owned(), true, pre_shaped));
                #[cfg(feature = "markdown")]
                {
                    wrap_start += logical.len() + 1;
                }
            }
            for (text, newline, pre_shaped) in segments {
                let text = text.as_str();
                let end = start + text.len();
                let line = if let Some(line) = pre_shaped {
                    line
                } else {
                    #[cfg(feature = "markdown")]
                    let runs = if let Some(rich) = &self.rich {
                        rich.runs(start..end, &font, window.text_style().color, self.dark)
                    } else if self.inherit_style {
                        let runs = if start < end {
                            vec![TextRun {
                                letter_spacing: None,
                                len: end - start,
                                font: font.clone(),
                                color: window.text_style().color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }]
                        } else {
                            Vec::new()
                        };
                        reference_runs(runs, start, &refs, self.reference_theme())
                    } else {
                        let runs: Vec<TextRun> = token_slice(&all_tokens, start..end)
                            .iter()
                            .filter_map(|(range, kind)| {
                                let from = range.start.max(start);
                                let to = range.end.min(end);
                                (from < to).then(|| TextRun {
                                    letter_spacing: None,
                                    len: to - from,
                                    font: font.clone(),
                                    color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                                    background_color: None,
                                    underline: self
                                        .marked_range
                                        .as_ref()
                                        .filter(|marked| marked.start < to && marked.end > from)
                                        .map(|_| UnderlineStyle {
                                            color: Some(gpui::rgb_to_hsla(rgb(colors.text))),
                                            thickness: px(1.),
                                            wavy: false,
                                        }),
                                    strikethrough: None,
                                })
                            })
                            .collect();
                        reference_runs(runs, start, &refs, self.reference_theme())
                    };
                    #[cfg(not(feature = "markdown"))]
                    let runs = if self.inherit_style {
                        let runs = if start < end {
                            vec![TextRun {
                                letter_spacing: None,
                                len: end - start,
                                font: font.clone(),
                                color: window.text_style().color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }]
                        } else {
                            Vec::new()
                        };
                        reference_runs(runs, start, &refs, self.reference_theme())
                    } else {
                        let runs: Vec<TextRun> = token_slice(&all_tokens, start..end)
                            .iter()
                            .filter_map(|(range, kind)| {
                                let from = range.start.max(start);
                                let to = range.end.min(end);
                                (from < to).then(|| TextRun {
                                    letter_spacing: None,
                                    len: to - from,
                                    font: font.clone(),
                                    color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                                    background_color: None,
                                    underline: self
                                        .marked_range
                                        .as_ref()
                                        .filter(|marked| marked.start < to && marked.end > from)
                                        .map(|_| UnderlineStyle {
                                            color: Some(gpui::rgb_to_hsla(rgb(colors.text))),
                                            thickness: px(1.),
                                            wavy: false,
                                        }),
                                    strikethrough: None,
                                })
                            })
                            .collect();
                        reference_runs(runs, start, &refs, self.reference_theme())
                    };
                    EditorLine::shape(
                        window,
                        rich_mode,
                        text.to_owned().into(),
                        font_size,
                        &runs,
                        None,
                    )
                };
                width = width.max(line.width);
                shaped.push((start, line));
                start = end + usize::from(newline);
            }
            self.line_cache = Some(LineCache {
                key,
                lines: Rc::new(shaped),
                width,
            });
        }
        let cached = self.line_cache.as_ref().unwrap();
        let shaped = cached.lines.clone();
        let width = cached.width;
        let cursor_x = shaped
            .iter()
            .find(|(start, line)| {
                self.cursor_offset() >= *start && self.cursor_offset() <= *start + line.len()
            })
            .map_or(px(0.), |(start, line)| {
                line.x_for_index(self.cursor_offset() - *start)
            });
        let search_matches = self.cached_search_matches();
        let occurrence_matches = self.cached_symbol_occurrences(cx);
        if self.reveal_cursor && focused && self.scroll.bounds().size.width > px(0.) {
            let viewport = self.scroll.bounds().size.width;
            let offset = self.scroll.offset().x;
            let visible = cursor_x + px(8.) + offset;
            let next = if visible < px(8.) {
                -cursor_x
            } else if visible > viewport - px(18.) {
                viewport - px(26.) - cursor_x
            } else {
                offset
            };
            self.scroll.set_offset(point(next.min(px(0.)), px(0.)));
            self.reveal_cursor = false;
        }
        let mut gutter = div()
            .w(px(if self.inline_preview.is_some() {
                64.
            } else {
                42.
            }))
            .flex_shrink_0()
            .py(px(if inherit_style || self.inline_preview.is_some() {
                0.
            } else if self.prose {
                3.
            } else {
                13.
            }))
            .flex()
            .flex_col();
        let mut lines = div()
            .min_w_full()
            .w(width + px(if inherit_style { 0. } else { 26. }))
            .flex_shrink_0()
            .py(px(if inherit_style || self.inline_preview.is_some() {
                0.
            } else if self.prose {
                3.
            } else {
                13.
            }))
            .flex()
            .flex_col();
        let mut source_line = 1;
        for (index, (start, line)) in shaped.iter().cloned().enumerate() {
            if start > 0 && self.content.as_bytes()[start - 1] == b'\n' {
                source_line += 1;
            }
            let selected = self.is_line_selected(source_line);
            let current = focused
                && self.selected_range.is_empty()
                && self.document_selection.is_none()
                && self.cursor_offset() >= start
                && self.cursor_offset() <= start + line.len();
            let background = if let Some((_, Some(color))) = self.inline_preview {
                color
            } else if self.prose {
                if self.dark {
                    colors.surface
                } else {
                    0xffffff
                }
            } else if current {
                colors.selection
            } else {
                colors.surface
            };
            // Keep the caret row subtler than a text selection in both themes.
            let background = if selected {
                rgb(colors.key).opacity(0.09)
            } else {
                rgb(background).opacity(if current && !self.prose { 0.35 } else { 1. })
            };
            gutter = gutter.child(
                div()
                    .h(px(LINE_HEIGHT))
                    .pr(px(9.))
                    .text_right()
                    .border_r_1()
                    .border_color(rgb(colors.border))
                    .bg(background)
                    .when(selected, |gutter| {
                        gutter
                            .border_color(rgb(colors.key))
                            .text_color(rgb(colors.key))
                    })
                    .child((index + self.inline_preview.map_or(1, |(first, _)| first)).to_string()),
            );
            let mut row = div()
                .relative()
                .min_w_full()
                .h(line_height)
                .pl(px(if inherit_style { 0. } else { 8. }))
                .pr(px(if inherit_style { 0. } else { 18. }));
            if !inherit_style || selected {
                row = row.bg(background);
            }
            let reference_tooltips = Self::reference_tooltips(
                &self.content,
                self.reference_theme(),
                &refs,
                (start, &line),
                px(if inherit_style { 0. } else { 8. }),
                line_height,
                cx,
            );
            #[cfg(feature = "markdown")]
            let link_tooltips = self
                .rich
                .as_ref()
                .map(|rich| {
                    self.link_tooltips(
                        rich,
                        (start, &line),
                        px(if inherit_style { 0. } else { 8. }),
                        line_height,
                        cx,
                    )
                })
                .unwrap_or_default();
            #[cfg(not(feature = "markdown"))]
            let link_tooltips: Vec<gpui::AnyElement> = Vec::new();
            lines = lines.child(
                row.children(reference_tooltips)
                    .children(link_tooltips)
                    .child(CodeLine {
                        search_matches: overlapping_ranges(
                            &search_matches,
                            start,
                            start + line.len(),
                        ),
                        occurrence_matches: overlapping_ranges(
                            &occurrence_matches,
                            start,
                            start + line.len(),
                        ),
                        input: cx.entity(),
                        start,
                        line,
                        width,
                        line_height,
                    }),
            );
        }
        let json_valid = self.json_valid();
        let can_format = json_valid == Some(true) && !self.read_only;
        let active_language = if self.language.is_empty() {
            SharedString::from("text")
        } else {
            self.language.clone()
        };
        let language_chip = if self.read_only {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    super::Icon::for_language(&self.language)
                        .render(13.)
                        .text_color(rgb(colors.comment)),
                )
                .child(active_language)
                .into_any_element()
        } else {
            const PRESET_LANGUAGES: [&str; 15] = [
                "text",
                "go",
                "json",
                "rust",
                "typescript",
                "javascript",
                "python",
                "sql",
                "bash",
                "yaml",
                "toml",
                "html",
                "css",
                "markdown",
                "mermaid",
            ];
            let theme = self.effective_theme();
            let p = theme.palette();
            let trigger = div()
                .id("code-card-language-trigger")
                .debug_selector(|| "code-card-language-trigger".into())
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(if self.dark { 0xffffff14 } else { 0x0000000a })))
                .child(
                    super::Icon::for_language(&self.language)
                        .render(13.)
                        .text_color(rgb(colors.comment)),
                )
                .child(active_language.clone())
                .child(
                    super::Icon::ChevronDown
                        .render(10.)
                        .text_color(rgb(colors.comment)),
                );
            let menu_content =
                if self.language_menu_open {
                    let mut options: Vec<SharedString> = PRESET_LANGUAGES
                        .iter()
                        .map(|&name| SharedString::from(name))
                        .collect();
                    if !options
                        .iter()
                        .any(|option| option.eq_ignore_ascii_case(active_language.as_ref()))
                    {
                        options.insert(0, active_language.clone());
                    }
                    div()
                        .id("code-card-language-menu")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(options.into_iter().map(|lang| {
                            let selected = lang.eq_ignore_ascii_case(active_language.as_ref());
                            let option_lang = lang.clone();
                            let selector = format!("code-card-language-option:{lang}");
                            div()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .px(px(8.))
                                .py(px(5.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .cursor_pointer()
                                .text_color(rgb(if selected { p.accent } else { p.text }))
                                .bg(if selected {
                                    rgb(p.accent_tint)
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.language_menu_open = false;
                                    this.set_language(option_lang.clone(), cx);
                                    cx.emit(CodeCardEvent::LanguageChanged(this.language.clone()));
                                    cx.notify();
                                }))
                                .child(super::Icon::for_language(&lang).render(13.).text_color(
                                    rgb(if selected { p.accent } else { p.text_muted }),
                                ))
                                .child(div().flex_1().child(lang))
                                .when(selected, |row| {
                                    row.child(
                                        super::Icon::CheckCircle
                                            .render(11.)
                                            .text_color(rgb(p.accent)),
                                    )
                                })
                        }))
                        .into_any_element()
                } else {
                    div().into_any_element()
                };
            let weak = cx.entity().downgrade();
            super::Popover::new("code-card-language-popover", trigger, menu_content)
                .open(self.language_menu_open)
                .align_left()
                .width(168.)
                .trigger_height(22.)
                .gap(4.)
                .padding(4.)
                .theme(theme)
                .on_open_change(move |open, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.language_menu_open = open;
                        cx.notify();
                    });
                })
                .into_any_element()
        };
        let mut head = div()
            .h(px(35.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.head))
            .text_size(px(10.))
            .text_color(rgb(colors.comment))
            .child(language_chip)
            .child(div().flex_1());
        if let Some(valid) = json_valid {
            head = head.child(
                div()
                    .text_color(rgb(if valid { 0x34c759 } else { 0xff3b30 }))
                    .child(if valid {
                        "✓ 有效 JSON"
                    } else {
                        "请检查 JSON 格式"
                    }),
            );
            let mut button = div()
                .id("format-json")
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(11.))
                .text_color(rgb(if can_format { 0x007aff } else { colors.comment }))
                .child("格式化");
            if can_format {
                button = button
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(0x007aff14)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.format_json(cx);
                    }));
            }
            head = head.child(button);
        }
        let mut source = div()
            .id("code-card-source")
            // Expose the body bounds to tests through `Window::debug_bounds`.
            .debug_selector(|| "code-card-source".into())
            .capture_key_down(cx.listener(Self::completion_key))
            .key_context("GlassCodeCard")
            .track_focus(&self.focus_handle)
            .tab_index(0)
            .min_w_0()
            .w_full()
            .text_size(font_size)
            .line_height(line_height)
            .text_color(rgb(colors.comment))
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(Self::rich_bold))
            .on_action(cx.listener(Self::rich_italic))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::quote_selection))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    if this.context_menu.take().is_some() {
                        cx.stop_propagation();
                        cx.notify();
                    } else if !this.extra_selections.is_empty() {
                        this.extra_selections.clear();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }
                let select_next = (key.eq_ignore_ascii_case("j")
                    && event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform)
                    || (key.eq_ignore_ascii_case("d")
                        && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.shift);
                if select_next && this.select_next_occurrence(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::soft_newline))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.document_managed {
                    cx.emit(CodeCardEvent::CommandKey("escape".into()));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::continue_after))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(self.hovered_preview_link, |source| source.cursor_pointer())
            // Static previews hug their content. Only editable cards reserve the
            // editor minimum, so a one-line read-only block like a chat code
            // snippet does not render with an empty half-card below the text.
            .min_h(if rich_mode || self.read_only {
                line_height
            } else {
                px(if self.prose { 27. } else { 89. })
            })
            .flex();
        if !self.prose {
            source = source.child(gutter);
        }
        source = source.child(
            div()
                .id("code-card-horizontal-scroll")
                .w(px(0.))
                .min_w_0()
                .flex_1()
                .overflow_x_hidden()
                .track_scroll(&self.scroll)
                .on_scroll_wheel(cx.listener(Self::scroll_wheel))
                .child(lines),
        );
        if self.prose {
            #[cfg(feature = "markdown")]
            let mut container = div()
                .relative()
                .w_full()
                .max_w_full()
                .min_w_0()
                .child(source);
            #[cfg(not(feature = "markdown"))]
            let container = div()
                .relative()
                .w_full()
                .max_w_full()
                .min_w_0()
                .child(source);
            #[cfg(feature = "markdown")]
            if rich_mode
                && self.document_selection.is_none()
                && !self.read_only
                && !self.is_selecting
                && !self.selected_range.is_empty()
                && (focused || self.link_editor.is_some())
                && let Some(anchor) = anchor
            {
                let mut toolbar = div()
                    .id("rich-format-toolbar")
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .rounded(px(7.))
                    .bg(rgb(colors.surface))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .shadow_md()
                    .text_size(px(12.))
                    .text_color(rgb(colors.text))
                    .font_weight(gpui::FontWeight::NORMAL)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    );
                for (label, format) in [
                    ("B", Some(Format::Bold)),
                    ("I", Some(Format::Italic)),
                    ("S", Some(Format::Strike)),
                    ("</>", Some(Format::Code)),
                    ("清除", None),
                ] {
                    toolbar = toolbar.child(
                        div()
                            .id(label)
                            .px_2()
                            .py_1()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0x007aff12)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.apply_format(format.clone(), window, cx);
                            }))
                            .child(label),
                    );
                }
                toolbar = toolbar.child(
                    div()
                        .id("rich-link")
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .child("链接")
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            let field = cx.new(|cx| {
                                CodeCard::new(cx, "text", "https://")
                                    .prose(true)
                                    .dark(this.dark)
                            });
                            window.focus(&field.focus_handle(cx), cx);
                            this.link_editor = Some(field);
                            cx.notify();
                        })),
                );
                if let Some(field) = &self.link_editor {
                    toolbar = toolbar.child(div().w(px(180.)).child(field.clone())).child(
                        div()
                            .id("apply-rich-link")
                            .px_2()
                            .cursor_pointer()
                            .child("应用")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                let url = this
                                    .link_editor
                                    .as_ref()
                                    .map(|field| field.read(cx).content().to_owned())
                                    .unwrap_or_default();
                                if !url.trim().is_empty() {
                                    this.apply_format(
                                        Some(Format::Link(url.trim().to_owned())),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    );
                }
                container = container.child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(anchor)
                            .snap_to_window()
                            .child(toolbar),
                    )
                    .with_priority(40),
                );
            }
            return container.children(completion_popup).children(context_menu);
        }
        if self.viewport && !self.prose {
            let mut ranges = Vec::new();
            let mut start = 0usize;
            for (idx, byte) in self.content.bytes().enumerate() {
                if byte == b'\n' {
                    ranges.push(start..idx);
                    start = idx + 1;
                }
            }
            if start <= self.content.len() {
                ranges.push(start..self.content.len());
            }
            let max_y = f32::from(self.scroll_y.max_offset().y).max(0.0);
            let scroll_top = (-f32::from(self.scroll_y.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &ranges,
                scroll_top,
                f32::from(line_height),
                None,
                None,
            );
            let sticky_overlay = if scopes.is_empty() {
                None
            } else {
                let tokens = tokens(&self.content, &self.language);
                let font = window.text_style().font();
                self.render_sticky_scopes(
                    &scopes,
                    &ranges,
                    &tokens,
                    &refs,
                    viewport_gutter_width(ranges.len()),
                    false,
                    self.scroll.offset().x,
                    &font,
                    font_size,
                    line_height,
                    colors,
                    false,
                    window,
                    cx,
                )
            };
            return div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .when(self.inline_preview.is_none(), |card| {
                    card.rounded(px(9.)).border_1()
                })
                .border_color(rgb(colors.border))
                .overflow_hidden()
                .bg(rgb(colors.surface))
                .children(self.show_header.then_some(head))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(
                            div()
                                .id("code-card-vertical-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_y)
                                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                                .child(source),
                        )
                        .children(sticky_overlay),
                )
                .children(completion_popup)
                .children(context_menu);
        }
        div()
            .w_full()
            .max_w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(self.inline_preview.is_none(), |card| {
                card.rounded(px(9.)).border_1()
            })
            .border_color(rgb(colors.border))
            .overflow_hidden()
            .bg(rgb(colors.surface))
            .children(self.show_header.then_some(head))
            .child(source)
            .children(completion_popup)
            .children(context_menu)
    }
}

impl Focusable for CodeCard {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_reference_colors_preserve_syntax_utf8_and_ime_underlines() {
        let source = "\"中文{{chat_id}}{{missing}}后缀\"";
        let resolver: TextReferenceResolver = Rc::new(|expression| {
            if expression == "{{chat_id}}" {
                Ok("chat-123".into())
            } else {
                Err("未定义变量".into())
            }
        });
        let refs = references(source, &resolver);
        for theme in [ThemePreset::Moonstone, ThemePreset::DarkObsidian] {
            let original = TextRun {
                len: source.len(),
                color: gpui::rgb_to_hsla(rgb(0xaabbcc)),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let runs = reference_runs(vec![original.clone()], 0, &refs, theme);
            assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), source.len());
            assert_eq!(runs.len(), 4);
            assert_eq!(runs[0].len, "\"中文".len());
            assert_eq!(runs[0].color, original.color);
            assert_eq!(runs[3].color, original.color);
            for (run, warning) in [(&runs[1], false), (&runs[2], true)] {
                let (foreground, background) = reference_colors(theme, warning);
                assert_eq!(run.color, gpui::rgb_to_hsla(rgb(foreground)));
                assert_eq!(
                    run.background_color,
                    Some(gpui::rgb_to_hsla(rgb(background)))
                );
                assert!(run.underline.is_some());
            }
        }
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn read_only_preview_links_activate_on_click_but_not_selection(cx: &mut gpui::TestAppContext) {
        let (editor, window) = cx.add_window_view(|_, cx| {
            let mut editor = CodeCard::new(cx, "text", "")
                .rich_text("前 [src/main.rs (line 42)](src/main.rs#L42) 后")
                .read_only(true);
            editor.set_preview_links(true, cx);
            editor
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&editor, move |_, _, event: &CodeCardEvent, _| {
                if let CodeCardEvent::LinkActivated(url) = event {
                    received.borrow_mut().push(url.clone());
                }
            })
            .detach();
        });
        window.run_until_parked();
        let at = |offset: usize, window: &mut gpui::VisualTestContext| {
            editor.read_with(window, |editor, _| {
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| offset >= *start && offset <= *start + line.len())
                    .unwrap();
                point(
                    bounds.left() + line.x_for_index(offset - start),
                    bounds.center().y,
                )
            })
        };
        let offset = editor.read_with(window, |editor, _| editor.content.find("src/").unwrap());
        let from = at(offset + 1, window);
        let to = at(offset + 5, window);
        window.simulate_click(from, Default::default());
        assert_eq!(events.borrow().as_slice(), &["src/main.rs#L42"]);
        window.simulate_mouse_down(from, MouseButton::Left, Default::default());
        window.simulate_mouse_move(to, MouseButton::Left, Default::default());
        window.simulate_mouse_up(to, MouseButton::Left, Default::default());
        assert_eq!(events.borrow().len(), 1);
        let icon = editor.read_with(window, |editor, _| {
            // The reserved icon spaces live outside the link mark.
            let rich = editor.rich.as_ref().unwrap();
            let (range, url) = rich.file_links().next().unwrap();
            assert_eq!(file_link_icon(url), super::super::Icon::Rust);
            assert_eq!(
                rich.copy_text(0..editor.content().len()),
                "前 src/main.rs (line 42) 后"
            );
            let (start, line, bounds) = &editor.last_lines[0];
            link_icon_bounds(
                line,
                range.start - start,
                rich.icon_slot(range.start),
                bounds.origin,
                bounds.size.height,
            )
            .unwrap()
            .center()
        });
        window.simulate_click(icon, Default::default());
        assert_eq!(events.borrow().as_slice(), &["src/main.rs#L42"; 2]);
    }

    #[gpui::test]
    fn read_only_code_card_hugs_content_instead_of_editor_minimum(cx: &mut gpui::TestAppContext) {
        struct Host(Entity<CodeCard>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).flex().flex_col().child(self.0.clone())
            }
        }
        // Body height = 13px top/bottom padding + one 21px row per source line.
        let one_line = px(26.) + px(LINE_HEIGHT);
        let body_height = |lines: usize| one_line + px(LINE_HEIGHT * (lines as f32 - 1.));
        for (content, lines, read_only) in [
            ("6a57e7e..2d6a26f  main -> main", 1, true),
            ("a\nb\nc\nd", 4, true),
            ("6a57e7e..2d6a26f  main -> main", 1, false),
        ] {
            let editor = cx.new(|cx| {
                let card = CodeCard::new(cx, "text", content).show_header(false);
                if read_only {
                    card.read_only(true)
                } else {
                    card
                }
            });
            let (_, window) = cx.add_window_view(|_, _| Host(editor));
            window.run_until_parked();
            let body = window
                .debug_bounds("code-card-source")
                .expect("code card body bounds")
                .size
                .height;
            // Editable cards keep the 89px editor minimum; previews hug content.
            let expected = if read_only {
                body_height(lines)
            } else {
                px(89.).max(body_height(lines))
            };
            assert!(
                (body - expected).abs() < px(0.5),
                "read_only={read_only} lines={lines}: body height {body:?}, expected {expected:?}"
            );
        }
    }

    #[gpui::test]
    fn template_references_resolve_refresh_and_preserve_editing_and_copy(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(500.)).h(px(180.)).child(self.0.clone())
            }
        }
        let source = "{\n  \"中文\": \"{{chat_id}}\",\n  \"other\": \"{{missing}}\"\n}";
        let selector: &'static str = Box::leak(
            format!("code-reference-{}", source.find("{{chat_id}}").unwrap()).into_boxed_str(),
        );
        for viewport in [false, true] {
            let editor = cx.new(|cx| {
                let mut editor = CodeCard::new(cx, "json", source).show_header(false);
                if viewport {
                    editor = editor.read_only(true).viewport();
                }
                editor.set_reference_resolver(
                    Some(Rc::new(|expression| match expression {
                        "{{chat_id}}" => Ok("chat-123".into()),
                        _ => Err("未定义变量".into()),
                    })),
                    cx,
                );
                editor
            });
            let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
            let reference = window.debug_bounds(selector).unwrap();
            editor.update(window, |editor, _| {
                let refs = editor.resolved_references();
                assert_eq!(refs[0].value, Ok("chat-123".into()));
                assert!(refs[1].value.is_err());
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| {
                        refs[0].range.start >= *start && refs[0].range.end <= *start + line.len()
                    })
                    .unwrap();
                assert!(
                    (reference.left()
                        - (bounds.left() + line.x_for_index(refs[0].range.start - start)))
                    .abs()
                        < px(1.),
                    "reference hover bounds follow the source glyphs"
                );
            });
            window.simulate_click(reference.center(), gpui::Modifiers::default());
            window.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                source
            );
            if !viewport {
                window.simulate_input("改");
                editor.read_with(window, |editor, _| assert_eq!(editor.content(), "改"));
                window.simulate_keystrokes("ctrl-z");
            }
            editor.update(window, |editor, cx| {
                editor.set_reference_resolver(Some(Rc::new(|_| Ok("chat-456".into()))), cx);
            });
            window.run_until_parked();
            editor.update(window, |editor, cx| {
                assert_eq!(editor.content(), source);
                assert_eq!(editor.resolved_references()[0].value, Ok("chat-456".into()));
                editor.set_content("前缀 {{unfinished", cx);
            });
            window.run_until_parked();
            editor.update(window, |editor, cx| {
                assert!(editor.resolved_references()[0].value.is_err());
                editor.set_reference_resolver(None, cx);
                assert!(editor.resolved_references().is_empty());
            });
        }
    }

    #[gpui::test]
    fn shared_prose_editor_keeps_geometry_for_each_window(cx: &mut gpui::TestAppContext) {
        struct View {
            editor: Entity<CodeCard>,
            width: f32,
        }
        impl Render for View {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(self.width))
                    .h(px(250.))
                    .child(self.editor.clone())
            }
        }
        let (view, window) = cx.add_window_view(|_, cx| View {
            editor: cx.new(|cx| {
                CodeCard::new(cx, "text", "长段落 shared content ".repeat(50)).prose(true)
            }),
            width: 420.,
        });
        let editor = view.read_with(window, |view, _| view.editor.clone());
        let shared = editor.clone();
        let other = window.update(|_, cx| {
            cx.open_window(gpui::WindowOptions::default(), |_, cx| {
                cx.new(|_| View {
                    editor: shared,
                    width: 220.,
                })
            })
            .unwrap()
        });
        window.run_until_parked();
        for _ in 0..3 {
            editor.update(window, |_, cx| cx.notify());
            window.run_until_parked();
        }
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.window_layouts.len(), 1);
            let other_width = editor.window_layouts.values().next().unwrap().wrap_width;
            assert!(other_width > px(0.));
            assert_ne!(editor.wrap_width, other_width);
            assert_eq!(editor.content(), "长段落 shared content ".repeat(50));
        });
        other
            .update(window, |_, window, _| window.remove_window())
            .unwrap();
    }

    #[gpui::test]
    fn clipboard_shortcuts_support_cmd_and_ctrl(cx: &mut gpui::TestAppContext) {
        cx.update(bind_code_card_keys);
        let source = "curl https://example.test \\\r\n  --data '中文'";
        let normalized = source.replace("\r\n", "\n");
        for modifier in ["cmd", "ctrl"] {
            let (editor, window) =
                cx.add_window_view(|_, cx| CodeCard::new(cx, "bash", "original"));
            window.update(|window, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(source.into()));
                window.focus(&editor.read(cx).focus_handle(cx), cx);
            });
            window.simulate_keystrokes(&format!("{modifier}-a {modifier}-v"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
            window.simulate_keystrokes(&format!("{modifier}-z"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), "original"));
            window.simulate_keystrokes(&format!("{modifier}-shift-z"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
            window.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".into()));
            });
            window.simulate_keystrokes(&format!("{modifier}-a {modifier}-c"));
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                normalized
            );
            window.simulate_keystrokes(&format!("{modifier}-x"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), ""));
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                normalized
            );
            window.simulate_keystrokes(&format!("{modifier}-v"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
        }
    }

    #[gpui::test]
    fn double_click_selects_and_copies_words_in_editable_and_readonly_cards(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        let source =
            "{\n  \"chat_id_list\": [\"chat_example_001\"],\n  \"label\": \"中文 👨‍👩‍👧‍👦\"\n}\n\n";
        for (readonly, viewport) in [(false, false), (true, false), (true, true)] {
            let (editor, window) = cx.add_window_view(|_, cx| {
                let editor = CodeCard::new(cx, "json", source).read_only(readonly);
                if viewport { editor.viewport() } else { editor }
            });
            let position_at = |offset, window: &mut gpui::VisualTestContext| {
                editor.update(window, |editor, _| {
                    let (start, line, bounds) = editor
                        .last_lines
                        .iter()
                        .find(|(start, line, _)| *start <= offset && offset <= start + line.len())
                        .unwrap();
                    point(
                        bounds.left() + line.x_for_index(offset - start),
                        bounds.center().y,
                    )
                })
            };
            for (offset, expected) in [
                (source.find("chat_id_list").unwrap() + 4, "chat_id_list"),
                (
                    source.find("chat_example_001").unwrap() + 6,
                    "chat_example_001",
                ),
                (source.find("中文").unwrap(), "中"),
                (source.find("👨").unwrap(), "👨‍👩‍👧‍👦"),
                (source.find('"').unwrap(), "\""),
                (3, "  "),
                (1, "{"), // Clicking at a line's end must not select the newline.
                (source.len(), ""),
            ] {
                let position = position_at(offset, window);
                window.simulate_event(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                });
                // Small pointer motion before release must preserve the whole word.
                window.simulate_mouse_move(position, MouseButton::Left, gpui::Modifiers::default());
                window.simulate_mouse_up(position, MouseButton::Left, gpui::Modifiers::default());
                editor.update(window, |editor, _| {
                    assert_eq!(&editor.content[editor.selected_range.clone()], expected);
                    assert!(!editor.selection_reversed);
                    assert_eq!(editor.content(), source);
                    assert!(editor.history.is_empty());
                });
                if !expected.is_empty() {
                    window.simulate_keystrokes("cmd-c");
                    assert_eq!(
                        window.read_from_clipboard().unwrap().text().unwrap(),
                        expected
                    );
                }
            }

            let offset = source.find("chat_id_list").unwrap();
            let from = position_at(offset + 1, window);
            let to = position_at(offset + 5, window);
            window.simulate_mouse_down(from, MouseButton::Left, gpui::Modifiers::default());
            window.simulate_mouse_move(to, MouseButton::Left, gpui::Modifiers::default());
            window.simulate_mouse_up(to, MouseButton::Left, gpui::Modifiers::default());
            editor.update(window, |editor, _| {
                assert_eq!(editor.selected_range, offset + 1..offset + 5);
            });
            let to = position_at(offset + 7, window);
            window.simulate_click(
                to,
                gpui::Modifiers {
                    shift: true,
                    ..Default::default()
                },
            );
            editor.update(window, |editor, _| {
                assert_eq!(editor.selected_range, offset + 1..offset + 7);
            });
        }
    }

    #[gpui::test]
    fn template_completion_in_json_preserves_suffix_and_undo(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| bind_code_card_keys(cx));
        let (editor, window) = cx.add_window_view(|_, cx| {
            let mut editor = CodeCard::new(cx, "json", r#"{"token":"{{to}}"}"#);
            editor.set_completions(vec![TextCompletion::new("token", "环境变量")], cx);
            editor
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.move_to(r#"{"token":"{{to"#.len(), cx);
                window.focus(&editor.focus_handle, cx);
            });
        });
        assert!(window.debug_bounds("template-completion-menu").is_some());
        window.simulate_keystrokes("enter");
        editor.update(window, |editor, _| {
            assert_eq!(editor.content(), r#"{"token":"{{token}}"}"#)
        });
        window.simulate_keystrokes("cmd-z");
        editor.update(window, |editor, _| {
            assert_eq!(editor.content(), r#"{"token":"{{to}}"}"#)
        });
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("template-completion-menu").is_none());
    }

    #[gpui::test]
    fn viewport_search_reveals_distant_unicode_matches_without_changing_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let content = format!(
            "let visible = Rust 关键词\n{}{}关键词 RUST",
            "plain\n".repeat(500),
            "x".repeat(300)
        );
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "text", content.clone())
                .read_only(true)
                .viewport()
        });
        window.simulate_resize(gpui::size(px(640.), px(400.)));
        editor.update(window, |editor, cx| {
            editor.set_search_query("关键词", cx);
            assert!(editor.reveal_search_match(0, cx));
        });
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.scroll.offset().x, px(0.));
        });
        editor.update(window, |editor, cx| {
            editor.set_search_query("关键词", cx);
            assert_eq!(editor.search_match_count(), 2);
            assert!(editor.reveal_search_match(1, cx));
            assert!(!editor.reveal_search_match(2, cx));
        });
        window.run_until_parked();
        editor.update(window, |editor, cx| {
            assert!(editor.viewport_scroll.0.borrow().base_handle.offset().y < px(-1000.));
            assert!(editor.scroll.offset().x < px(-1000.));
            assert_eq!(editor.selected_range, content.len()..content.len());
            assert_eq!(editor.content(), content);
            editor.set_search_query("rust", cx);
            assert_eq!(editor.search_match_count(), 2);
            assert!(editor.active_search_match.is_none());
            editor.set_content("RUST 新响应", cx);
            assert_eq!(editor.search_match_count(), 1);
            editor.set_search_query("", cx);
            assert_eq!(editor.search_match_count(), 0);
        });
    }
    #[test]
    fn html_highlights_multiline_markup_raw_text_and_preserves_unicode() {
        let source = "<!-- 注释\n中文 -->\n<DIV data-name=\"多行\n属性 >\">雾 &amp; 夜</DIV><style>p { color: #fff; margin: 12px; }</style><script>const text = '<div>'; // 中文\n</script>";
        let ranges = tokens(source, "HTML");
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Comment && source[r.clone()].contains("注释\n中文"))
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::String && &source[r.clone()] == "\"多行\n属性 >\"")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "data-name")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "color")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "const")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::String && &source[r.clone()] == "'<div>'")
        );
        let mut end = 0;
        for (r, _) in ranges {
            assert_eq!(r.start, end);
            assert!(source.is_char_boundary(r.end));
            end = r.end;
        }
        assert_eq!(end, source.len());
        for source in [
            "<div title=\"未完成",
            "<!-- 未完成",
            "<style>p { color: red",
            "中文 &amp; <",
            "<script>let a = '</scripture>'; </script>",
        ] {
            let mut end = 0;
            for (r, _) in tokens(source, "html") {
                assert_eq!(r.start, end);
                assert!(r.end > r.start && source.is_char_boundary(r.end));
                end = r.end;
            }
            assert_eq!(end, source.len());
        }
    }

    #[gpui::test]
    fn json_folding_clicks_preserve_source_copy_and_reveal_search_hits(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(500.)).h(px(300.)).child(self.0.clone())
            }
        }
        let source = r#"{
  "items": [
    {
      "name": "needle 中文"
    },
    {
      "id": 2
    }
  ],
  "count": 2
}"#
        .to_owned();
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", source.clone())
                .read_only(true)
                .show_header(false)
                .viewport()
                .json_folding(true)
        });
        let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
        let item = window.debug_bounds("json-fold-3").unwrap();
        window.simulate_click(item.center(), gpui::Modifiers::default());
        editor.update(window, |editor, _| {
            assert!(editor.collapsed_json.contains(&2));
            assert_eq!(
                editor.viewport_cache.as_ref().unwrap().visible,
                vec![0, 1, 2, 5, 6, 7, 8, 9, 10]
            );
            assert_eq!(editor.content(), source);
        });
        let items = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(items.center(), gpui::Modifiers::default());
        editor.update(window, |editor, _| {
            assert_eq!(
                editor.viewport_cache.as_ref().unwrap().visible,
                vec![0, 1, 9, 10]
            )
        });
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("cmd-a cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            source
        );
        editor.update(window, |editor, cx| {
            editor.set_search_query("needle", cx);
            assert_eq!(editor.search_match_count(), 1);
            assert!(editor.reveal_search_match(0, cx));
            assert!(editor.collapsed_json.is_empty());
        });
        editor.update(window, |editor, _| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 11)
        });
        let item = window.debug_bounds("json-fold-3").unwrap();
        window.simulate_click(item.center(), gpui::Modifiers::default());
        editor.update(window, |editor, cx| editor.set_json_folding(false, cx));
        assert!(window.debug_bounds("json-fold-3").is_none());
        editor.update(window, |editor, cx| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 11);
            editor.set_json_folding(true, cx);
        });
        editor.update(window, |editor, cx| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 9);
            editor.set_content(
                "{\n  \"new\": []\n}"
                    .replace("\\n", "\n")
                    .replace("\\\"", "\""),
                cx,
            );
        });
        editor.update(window, |editor, _| {
            assert!(editor.collapsed_json.is_empty());
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 3);
        });
    }

    #[gpui::test]
    fn json_folding_copy_expands_collapsed_block(cx: &mut gpui::TestAppContext) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(640.)).h(px(320.)).child(self.0.clone())
            }
        }
        let source =
            "{\n  \"rule\": {\n    \"id\": 1,\n    \"name\": \"alpha\"\n  },\n  \"ok\": true\n}";
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", source)
                .read_only(true)
                .show_header(false)
                .viewport()
                .json_folding(true)
        });
        let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
        let fold = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(fold.center(), gpui::Modifiers::default());
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        // Selecting a collapsed line through its opening `{` copies the entire folded block.
        editor.update(window, |editor, cx| {
            let ranges = &editor.viewport_cache.as_ref().unwrap().ranges;
            let key_start = source.find("\"rule\"").unwrap();
            editor.selected_range = key_start..ranges[1].end;
            cx.notify();
        });
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "\"rule\": {\n    \"id\": 1,\n    \"name\": \"alpha\"\n  },"
        );
        // Selecting only `"rule"` without the `{` still copies just `"rule"`.
        editor.update(window, |editor, cx| {
            let key_start = source.find("\"rule\"").unwrap();
            editor.selected_range = key_start..key_start + "\"rule\"".len();
            cx.notify();
        });
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "\"rule\""
        );
    }

    #[gpui::test]
    fn readonly_viewport_renders_tabs_without_changing_source_offsets(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = "\t \t中文\n        中文";
        let (editor, window) =
            cx.add_window_view(|_, cx| CodeCard::new(cx, "go", source).read_only(true).viewport());
        editor.read_with(window, |editor, _| {
            let cache = editor.viewport_cache.as_ref().unwrap();
            let tabs = &cache.lines[&0];
            let spaces = &cache.lines[&1];
            assert!(tabs.x_for_index(1) > tabs.x_for_index(0));
            assert_eq!(tabs.x_for_index(3), spaces.x_for_index(8));
            assert_eq!(tabs.closest_index_for_x(tabs.x_for_index(3)), 3);
            assert_eq!(tabs.len(), "\t \t中文".len());
            assert_eq!(editor.content(), source);
        });
    }

    #[gpui::test]
    fn large_readonly_viewport_shapes_visible_rows_and_scrolls(cx: &mut gpui::TestAppContext) {
        // Four/five digit line numbers need their own width rather than wrapping
        // inside the fixed gutter used by short editable snippets.
        assert_eq!(viewport_gutter_width(6749), px(52.));
        assert_eq!(viewport_gutter_width(20_001), px(60.));
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(400.)).h(px(160.)).child(self.0.clone())
            }
        }
        let source = (0..20_000)
            .map(|i| format!("<div class=\"row\" data-index=\"{i}\">中文 &amp; content</div>\n"))
            .collect::<String>();
        let started = std::time::Instant::now();
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| {
                CodeCard::new(cx, "html", source)
                    .read_only(true)
                    .show_header(false)
                    .viewport()
            });
            editor = Some(input.clone());
            Viewer(input)
        });
        let editor = editor.unwrap();
        editor.update(window, |input, _| {
            let cache = input.viewport_cache.as_ref().unwrap();
            assert_eq!(cache.ranges.len(), 20_001);
            assert!(cache.lines.len() < 40, "shaped {} rows", cache.lines.len());
            assert!(input.line_cache.is_none());
            eprintln!(
                "1.2 MiB HTML first layout: {:?}, {} shaped rows",
                started.elapsed(),
                cache.lines.len()
            );
        });
        let bounds = editor.update(window, |input, _| {
            input.viewport_scroll.0.borrow().base_handle.bounds()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
            ..Default::default()
        });
        window.run_until_parked();
        editor.update(window, |input, cx| {
            assert!(input.viewport_scroll.0.borrow().base_handle.offset().y < px(0.));
            assert!(input.last_lines.iter().any(|(start, _, _)| *start > 0));
            let revision = input.layout_revision;
            let content = input.content.clone();
            input.set_content(content, cx);
            input.set_language("html", cx);
            assert_eq!(input.layout_revision, revision);
            assert!(input.history.is_empty());
            assert!(input.viewport_cache.as_ref().unwrap().lines.len() < 80);
        });
        let before_y = editor.read_with(window, |input, _| {
            input.viewport_scroll.0.borrow().base_handle.offset().y
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(-150.), px(-80.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        editor.update(window, |input, _| {
            assert!(input.scroll.offset().x < px(0.));
            assert_eq!(
                input.viewport_scroll.0.borrow().base_handle.offset().y,
                before_y
            );
        });
        let selection = editor.read_with(window, |editor, _| editor.selected_range.clone());
        editor.update(window, |editor, cx| editor.reveal_line(10_000, cx));
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.viewport_scroll.0.borrow().base_handle.offset().y < px(-10_000.));
            assert_eq!(editor.selected_range, selection);
        });
        editor.update(window, |editor, cx| {
            editor.set_selected_lines(Some((10, 25)), cx);
        });
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.selected_lines(), Some((10, 25)));
            assert_eq!(editor.selected_line(), Some(10));
            assert!(!editor.is_line_selected(9));
            assert!(editor.is_line_selected(10));
            assert!(editor.is_line_selected(18));
            assert!(editor.is_line_selected(25));
            assert!(!editor.is_line_selected(26));
        });
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(120, 135, cx);
        });
        editor.read_with(window, |editor, _| {
            assert!(editor.pending_reveal.is_some());
        });
    }

    #[gpui::test]
    fn viewport_wheel_at_vertical_edges_reaches_parent_scroll(cx: &mut gpui::TestAppContext) {
        struct Nested {
            editor: Entity<CodeCard>,
            scroll: ScrollHandle,
        }
        impl Render for Nested {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("outer-scroll")
                    .h(px(300.))
                    .w(px(400.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().h(px(500.)).flex_shrink_0())
                            .child(div().h(px(180.)).flex_shrink_0().child(self.editor.clone()))
                            .child(div().h(px(500.)).flex_shrink_0()),
                    )
            }
        }
        let (host, window) = cx.add_window_view(|_, cx| Nested {
            editor: cx.new(|cx| {
                CodeCard::new(cx, "javascript", "const value = 1;\n".repeat(9))
                    .show_header(false)
                    .read_only(true)
                    .viewport()
            }),
            scroll: ScrollHandle::new(),
        });
        host.update(window, |host, cx| {
            host.scroll.set_offset(point(px(0.), px(-450.)));
            cx.notify();
        });
        window.run_until_parked();
        let editor = host.read_with(window, |host, _| host.editor.clone());
        let initial = host.read_with(window, |host, _| host.scroll.offset().y);
        let viewport = editor.read_with(window, |editor, _| {
            editor.viewport_scroll.0.borrow().base_handle.bounds()
        });
        for _ in 0..3 {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: viewport.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..Default::default()
            });
            window.run_until_parked();
        }
        assert!(
            host.read_with(window, |host, _| host.scroll.offset().y) < initial - px(10.),
            "an exhausted code viewport must not trap the parent scroll"
        );
    }

    #[gpui::test]
    fn short_json_long_line_scrolls_with_shift_wheel_and_draggable_bar(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<CodeCard>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).h(px(200.)).child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                CodeCard::new(
                    cx,
                    "json",
                    format!(
                        "{{\n  \"message\": \"{}TAIL\"\n}}",
                        "long error message ".repeat(80)
                    ),
                )
                .read_only(true)
                .show_header(false)
                .viewport()
            }))
        });
        let editor = preview.read_with(window, |preview, _| preview.0.clone());
        let rail = window
            .debug_bounds("code-card-horizontal-scrollbar")
            .unwrap();
        let viewport = editor.read_with(window, |editor, _| {
            editor.viewport_scroll.0.borrow().base_handle.bounds()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.scroll.offset().x < px(0.))
        });
        for (start, end, right) in [
            (rail.left() + px(3.), rail.right() + px(100.), true),
            (rail.right() - px(3.), rail.left() - px(100.), false),
        ] {
            window.simulate_mouse_move(point(start, rail.center().y), None, Default::default());
            window.simulate_event(MouseDownEvent {
                position: point(start, rail.center().y),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            let target = point(end, rail.center().y + px(50.));
            window.simulate_event(MouseMoveEvent {
                position: target,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            });
            window.simulate_event(MouseUpEvent {
                position: target,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            editor.read_with(window, |editor, _| {
                assert!(editor.scrollbar_drag.get().is_none());
                if right {
                    assert!(editor.scroll.offset().x < px(-1000.));
                } else {
                    assert_eq!(editor.scroll.offset().x, px(0.));
                }
            });
        }
    }

    #[gpui::test]
    fn viewport_vertical_scrollbar_drags_to_both_ends_without_selecting_text(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<CodeCard>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(480.)).h(px(240.)).child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                CodeCard::new(
                    cx,
                    "rust",
                    (0..1000)
                        .map(|i| format!("let value_{i} = {i};\n"))
                        .collect::<String>(),
                )
                .read_only(true)
                .show_header(false)
                .viewport()
            }))
        });
        window.run_until_parked();
        let editor = preview.read_with(window, |preview, _| preview.0.clone());
        let rail = window.debug_bounds("code-card-vertical-scrollbar").unwrap();
        assert_eq!(rail.size.width, px(12.));
        for (start, end, bottom) in [
            (rail.top() + px(4.), rail.bottom() + px(100.), true),
            (rail.bottom() - px(4.), rail.top() - px(100.), false),
        ] {
            let from = point(rail.center().x, start);
            let to = point(rail.center().x + px(50.), end);
            window.simulate_mouse_down(from, MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, MouseButton::Left, Default::default());
            window.run_until_parked();
            editor.read_with(window, |editor, _| {
                let scroll = editor.viewport_scroll.0.borrow().base_handle.clone();
                assert!(editor.vertical_scrollbar_drag.get().is_none());
                assert!(!editor.is_selecting && editor.selected_range.is_empty());
                assert_eq!(editor.scroll.offset().x, px(0.));
                if bottom {
                    assert!(scroll.offset().y <= -scroll.max_offset().y + px(1.));
                    assert!(editor.last_lines.iter().any(|(line, _, _)| *line >= 990));
                } else {
                    assert_eq!(scroll.offset().y, px(0.));
                }
            });
        }
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn heading_line_height_grows_with_the_font_size(cx: &mut gpui::TestAppContext) {
        struct Heading(Entity<CodeCard>);
        impl Render for Heading {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(320.))
                    .text_size(px(28.))
                    .line_height(px(24.))
                    .child(self.0.clone())
            }
        }
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| CodeCard::new(cx, "text", "").rich_text("gpui-glint 标题"));
            editor = Some(input.clone());
            Heading(input)
        });
        editor.unwrap().update(window, |editor, _| {
            assert!(!editor.last_lines.is_empty());
            for (_, _, bounds) in &editor.last_lines {
                assert!(
                    bounds.size.height >= px(39.),
                    "heading line bounds: {bounds:?}"
                );
            }
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn prose_wraps_to_its_own_viewport_instead_of_the_window(cx: &mut gpui::TestAppContext) {
        struct NarrowEditor(Entity<CodeCard>);
        impl Render for NarrowEditor {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).child(self.0.clone())
            }
        }
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| {
                CodeCard::new(cx, "text", "").rich_text(&"中文正文和 **粗体关键词** ".repeat(30))
            });
            editor = Some(input.clone());
            NarrowEditor(input)
        });
        editor.unwrap().update(window, |editor, _| {
            let viewport = editor.scroll.bounds().size.width;
            assert!(viewport <= px(320.));
            assert_eq!(editor.wrap_width, viewport);
            assert!(editor.line_cache.as_ref().unwrap().width <= viewport + px(1.));
        });
    }

    #[gpui::test]
    fn long_code_scrolls_inside_a_narrow_card(cx: &mut gpui::TestAppContext) {
        struct NarrowEditor(Entity<CodeCard>, ScrollHandle);
        impl Render for NarrowEditor {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("document-scroll-test")
                    .w(px(320.))
                    .h(px(180.))
                    .overflow_y_scroll()
                    .track_scroll(&self.1)
                    .child(self.0.clone())
                    .child(div().h(px(1000.)))
            }
        }
        let mut editor = None;
        let parent_scroll = ScrollHandle::new();
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| CodeCard::new(cx, "rust", &"long_identifier ".repeat(30)));
            editor = Some(input.clone());
            NarrowEditor(input, parent_scroll.clone())
        });
        let editor = editor.unwrap();
        let position = editor.update(window, |editor, _| {
            let bounds = editor.scroll.bounds();
            assert!(bounds.size.width <= px(320.));
            assert!(editor.line_cache.as_ref().unwrap().width > bounds.size.width);
            bounds.center()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-200.), px(-50.))),
            touch_phase: gpui::TouchPhase::Started,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        editor.update(window, |editor, _| {
            assert!(editor.scroll.offset().x < px(0.));
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        // A later vertical-dominant event cannot switch the horizontal gesture.
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-1.), px(-100.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let x = editor.update(window, |editor, _| editor.scroll.offset().x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-50.), px(-30.))),
            touch_phase: gpui::TouchPhase::Ended,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let ended_x = editor.update(window, |editor, _| editor.scroll.offset().x);
        assert!(ended_x < x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-50.), px(-30.))),
            touch_phase: gpui::TouchPhase::Started,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        // Repeated horizontal gestures, including at the end, never leak vertically.
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-100000.), px(-20.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let x = editor.update(window, |editor, _| editor.scroll.offset().x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-10.), px(-40.))),
            touch_phase: gpui::TouchPhase::Started,
            ..Default::default()
        });
        assert!(parent_scroll.offset().y < px(0.));
        editor.update(window, |editor, _| assert_eq!(editor.scroll.offset().x, x));
    }

    #[gpui::test]
    #[ignore = "Changes the application-wide code font; run in isolation"]
    fn changing_code_font_invalidates_viewport_layout_cache(cx: &mut gpui::TestAppContext) {
        let (card, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", "fn main() {}\n")
                .read_only(true)
                .viewport()
        });
        window.run_until_parked();
        let original = crate::code_font::family();
        crate::code_font::set_family(Some("Consolas"));
        window.update(|_, cx| cx.refresh_windows());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert_eq!(
                card.viewport_cache
                    .as_ref()
                    .unwrap()
                    .key
                    .font
                    .family
                    .as_ref(),
                "Consolas"
            );
        });
        crate::code_font::set_family(Some(&original));
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn line_cache_reuses_layout_but_refreshes_for_formatting_content_and_width(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "text", "")
                .rich_text("文字关键词和 **粗体**")
                .prose(true)
        });
        let cached = editor.update(window, |editor, cx| {
            let cached = editor.line_cache.as_ref().unwrap().lines.clone();
            editor.set_search_query("关键词", cx);
            cached
        });
        window.run_until_parked();
        editor.update(window, |editor, cx| {
            assert!(Rc::ptr_eq(
                &cached,
                &editor.line_cache.as_ref().unwrap().lines
            ));
            assert_eq!(editor.search_cache.as_ref().unwrap().2.len(), 1);
            editor
                .rich
                .as_mut()
                .unwrap()
                .toggle(0..6, Some(Format::Italic));
            editor.changed(cx);
        });
        window.run_until_parked();
        let formatted = editor.update(window, |editor, cx| {
            assert!(!Rc::ptr_eq(
                &cached,
                &editor.line_cache.as_ref().unwrap().lines
            ));
            let formatted = editor.line_cache.as_ref().unwrap().lines.clone();
            editor.set_content("改过的关键词", cx);
            formatted
        });
        window.run_until_parked();
        editor.update(window, |editor, _| {
            assert!(!Rc::ptr_eq(
                &formatted,
                &editor.line_cache.as_ref().unwrap().lines
            ));
        });
        window.simulate_resize(size(px(500.), px(400.)));
        window.run_until_parked();
        editor.update(window, |editor, _| {
            assert_eq!(
                editor.line_cache.as_ref().unwrap().key.wrap_width,
                editor.wrap_width
            );
        });
    }

    #[test]
    fn midnight_separates_rust_fields_from_calls_and_ranges() {
        let source = "session.images.push(item); start..end";
        let colors = CodeColors::DARK_MIDNIGHT;
        let spans = rust_tokens(source);
        let color_at = |word: &str| {
            let offset = source.find(word).unwrap();
            spans
                .iter()
                .find(|(r, _)| r.contains(&offset))
                .unwrap()
                .1
                .color(colors)
        };
        assert_eq!(color_at("images"), 0xffbdc8);
        assert_eq!(color_at("push"), colors.key);
        assert_eq!(color_at("end"), colors.text);
        assert_eq!(
            TokenKind::Field.color(CodeColors::LIGHT),
            CodeColors::LIGHT.text
        );
    }

    #[test]
    fn rust_highlights_literals_lifetimes_macros_and_nested_comments() {
        let source = "pub fn render<'a>(value: &'a str) -> Option<u32> {\n /* outer /* 中文 */ end */\n let text = br##\"raw \\\" 中文\ntext\"##; let ch = '\\u{4e2d}';\n println!(\"{}\", text); let n = 0xff_u32; let range = 1..=3;\n let r#type = '中'; // comment\n}";
        let ranges = tokens(source, "Rust");
        for (text, kind) in [
            ("pub", TokenKind::Keyword),
            ("fn", TokenKind::Keyword),
            ("render", TokenKind::Function),
            ("'a", TokenKind::Type),
            ("str", TokenKind::Type),
            ("Option", TokenKind::Type),
            ("/* outer /* 中文 */ end */", TokenKind::Comment),
            ("br##\"raw \\\" 中文\ntext\"##", TokenKind::String),
            ("'\\u{4e2d}'", TokenKind::String),
            ("'中'", TokenKind::String),
            ("println", TokenKind::Function),
            ("0xff_u32", TokenKind::Number),
            ("1", TokenKind::Number),
            ("3", TokenKind::Number),
            ("// comment", TokenKind::Comment),
        ] {
            assert!(
                ranges
                    .iter()
                    .any(|(range, actual)| &source[range.clone()] == text && *actual == kind),
                "missing {text:?}: {ranges:?}"
            );
        }
        assert!(ranges.iter().any(
            |(range, kind)| source[range.clone()].contains("..=") && *kind == TokenKind::Plain
        ));
        assert_eq!(ranges, tokens(source, "rs"));
        let mut end = 0;
        for (range, _) in ranges {
            assert_eq!(range.start, end);
            assert!(source.is_char_boundary(range.end));
            end = range.end;
        }
        assert_eq!(end, source.len());
    }

    #[test]
    fn rust_incomplete_source_stays_highlightable_while_typing() {
        for source in [
            "/* 未完成 /* 嵌套 */",
            "r###\"未完成",
            "b\"未完成\\",
            "'",
            "'static",
            "r#type",
            "'\\u{",
            "c\"文本\"",
            "1.5e-3f64",
        ] {
            let ranges = tokens(source, "rust");
            assert_eq!(ranges.first().unwrap().0.start, 0);
            assert_eq!(ranges.last().unwrap().0.end, source.len());
            for (range, _) in &ranges {
                assert!(source.get(range.clone()).is_some());
            }
        }
    }

    #[test]
    fn json_keys_escapes_numbers_and_unicode() {
        let source = r#"{"名字":"a\"b", "enabled":true,"limit":-2.5e+3,"empty":null}"#;
        let ranges = tokens(source, "json");
        assert_eq!(
            ranges
                .iter()
                .map(|(r, _)| &source[r.clone()])
                .collect::<String>(),
            source
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "\"名字\"" && *k == TokenKind::Key)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "-2.5e+3" && *k == TokenKind::Number)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == r#""a\"b""# && *k == TokenKind::String)
        );
    }

    #[test]
    fn go_multiline_comments_and_raw_strings() {
        let source = "/* 中文\ncomment */\nfunc Run() {\n  text := `hello\nworld` // done\n}";
        let ranges = tokens(source, "go");
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "/* 中文\ncomment */"
                    && *k == TokenKind::Comment)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "`hello\nworld`" && *k == TokenKind::String)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "Run" && *k == TokenKind::Function)
        );
    }

    #[test]
    fn jetbrains_dark_separates_keywords_functions_types_fields_and_numbers() {
        let source = "pub fn render(item: Option<u32>) { item.value; 42 }";
        let colors = CodeColors::JETBRAINS_DARK;
        let spans = rust_tokens(source);
        let color_at = |word: &str| {
            let offset = source.find(word).unwrap();
            spans
                .iter()
                .find(|(r, _)| r.contains(&offset))
                .unwrap()
                .1
                .color(colors)
        };
        assert_eq!(color_at("pub"), 0xcf8e6d);
        assert_eq!(color_at("fn"), 0xcf8e6d);
        assert_eq!(color_at("render"), crate::theme::jetbrains::FUNCTION);
        assert_eq!(color_at("Option"), colors.type_name);
        assert_eq!(color_at("value"), crate::theme::jetbrains::FIELD);
        assert_eq!(color_at("42"), colors.number);
    }

    #[test]
    fn unknown_language_is_plain_text() {
        assert_eq!(
            tokens("<div>中文</div>", "unknown"),
            vec![(0.."<div>中文</div>".len(), TokenKind::Plain)]
        );
    }

    #[test]
    fn ime_offsets_are_relative_to_composition() {
        assert_eq!(utf16_range("中😀文", &(1..3)), 3..7);
    }

    #[gpui::test]
    fn language_dropdown_switches_language_and_emits_event(cx: &mut gpui::TestAppContext) {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = events.clone();
        let (editor, window) = cx.add_window_view(|_, cx| CodeCard::new(cx, "go", "{\"a\":1}"));
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&editor, move |_, _, event: &CodeCardEvent, _| {
                if let CodeCardEvent::LanguageChanged(lang) = event {
                    recorded.borrow_mut().push(lang.to_string());
                }
            })
            .detach();
        });
        window.simulate_resize(size(px(640.), px(400.)));
        window.run_until_parked();
        let trigger = window
            .debug_bounds("code-card-language-trigger")
            .expect("language trigger");
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let option = window
            .debug_bounds("code-card-language-option:json")
            .expect("json option in language menu");
        window.simulate_click(option.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.language.as_ref(), "json");
            assert!(!editor.language_menu_open);
        });
        assert_eq!(events.borrow().as_slice(), &["json"]);
    }

    #[cfg(feature = "markdown")]
    #[test]
    fn link_tooltip_strips_windows_verbatim_prefix() {
        let root = std::path::Path::new(r"\\?\D:\Workspace\IM");
        assert_eq!(
            link_tooltip_label(
                "admin/internal/service/service_handle_user_status_delete.go#L114",
                Some(root),
                &[],
            ),
            r"D:\Workspace\IM\admin\internal\service\service_handle_user_status_delete.go（第 114 行）"
        );
        assert_eq!(
            link_tooltip_label(r"\\?\D:\Workspace\IM\main.go#L10", None, &[]),
            r"D:\Workspace\IM\main.go（第 10 行）"
        );
        assert_eq!(
            link_tooltip_label(r"\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
        assert_eq!(
            link_tooltip_label(r"file://\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
        assert_eq!(
            link_tooltip_label(r"file:///\\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
    }

    #[cfg(feature = "markdown")]
    #[test]
    fn link_tooltip_resolves_relative_links_against_fallback_roots() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agentspace");
        let sibling = dir.path().join("qn-auto");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(sibling.join("docs")).unwrap();
        let target = sibling.join("docs/todo.md");
        std::fs::write(&target, "todo").unwrap();

        let expected = format!("{}（第 12 行）", crate::paths::display_path(&target));
        assert_eq!(
            link_tooltip_label("docs/todo.md#L12", Some(&home), &[sibling]),
            expected
        );
    }

    #[test]
    fn sticky_scopes_pins_enclosing_blocks_when_scrolled() {
        let source = "\
impl Workbench {
    pub fn oauth_before_send(&mut self) -> bool {
        self.sending = Some(spawn(|| {
            match result {
                Ok(v) => {
                    let a = 1;
                    let b = 2;
                    let c = 3;
                    let d = 4;
                    let e = 5;
                    let f = 6;
                    println!(\"{v} {a} {b} {c} {d} {e} {f}\");
                }
                Err(e) => {
                    println!(\"{e}\");
                }
            }
        }));
        true
    }
}
";
        let mut ranges = Vec::new();
        let mut start = 0usize;
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                ranges.push(start..idx);
                start = idx + 1;
            }
        }
        assert!(
            CodeCard::sticky_scopes_for_scroll(source, &ranges, 0.0, 20.0, None, None).is_empty()
        );
        let scopes = CodeCard::sticky_scopes_for_scroll(
            source,
            &ranges,
            20.0 * 5.2,
            20.0,
            None,
            None,
        );
        assert_eq!(scopes, vec![0, 1, 2, 3, 4]);
    }

    #[gpui::test]
    fn editable_viewport_accepts_text_input_after_scrolling(cx: &mut gpui::TestAppContext) {
        let source = (1..=80)
            .map(|n| format!("let line_{n} = {n};"))
            .collect::<Vec<_>>()
            .join("\n");
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(false)
                .viewport()
        });
        window.simulate_resize(size(px(600.), px(240.)));
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(60, 60, cx);
        });
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        window.run_until_parked();
        window.simulate_input("abc");
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.content().contains("abc"));
        });
    }

    #[gpui::test]
    fn sticky_scope_line_numbers_align_with_folded_gutter(cx: &mut gpui::TestAppContext) {
        let mut lines = vec!["fn outer() {".to_owned()];
        for i in 1..=40 {
            lines.push(format!("    let item_{i} = {i};"));
        }
        lines.push("}".to_owned());
        let source = lines.join("\n");
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(true)
                .viewport()
                .json_folding(true)
        });
        window.simulate_resize(size(px(600.), px(200.)));
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(15, 15, cx);
        });
        window.run_until_parked();
        editor.update(window, |_, cx| cx.notify());
        window.run_until_parked();
        let sticky_num = window
            .debug_bounds("code-sticky-line-number:0")
            .expect("sticky line number should be rendered");
        let body_num = window
            .debug_bounds("code-line-number:20")
            .expect("body line number should be rendered");
        assert_eq!(sticky_num.right(), body_num.right());
    }

    #[gpui::test]
    fn fold_pill_click_expands_collapsed_block(cx: &mut gpui::TestAppContext) {
        let source = "fn demo() {\n    let a = 1;\n    let b = 2;\n}\n";
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(true)
                .viewport()
                .json_folding(true)
        });
        window.simulate_resize(size(px(600.), px(200.)));
        window.run_until_parked();
        let fold_btn = window
            .debug_bounds("json-fold-1")
            .expect("fold toggle should be rendered");
        window.simulate_click(fold_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.collapsed_json.contains(&0));
        });
        let pill = window
            .debug_bounds("code-fold-pill-1")
            .expect("collapsed fold pill should be rendered");
        window.simulate_click(pill.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.collapsed_json.is_empty());
        });
        assert!(window.debug_bounds("code-fold-pill-1").is_none());
    }

    #[gpui::test]
    fn soft_wrap_viewport_wraps_long_lines_and_copies_original_text(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct NarrowHost(Entity<CodeCard>);
        impl Render for NarrowHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(280.)).h(px(220.)).child(self.0.clone())
            }
        }
        let long_line = format!("let message = \"{}\";", "segment_token ".repeat(20));
        let source = format!("{long_line}\nlet short = 1;");
        let (host, window) = cx.add_window_view(|_, cx| {
            NarrowHost(cx.new(|cx| {
                CodeCard::new(cx, "rust", source.clone())
                    .show_header(false)
                    .read_only(true)
                    .viewport()
                    .soft_wrap(true)
            }))
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("code-card-horizontal-scrollbar")
                .is_none()
        );
        let editor = host.read_with(window, |host, _| host.0.clone());
        let line0_bounds = editor.read_with(window, |editor, _| {
            let cache = editor.viewport_cache.as_ref().unwrap();
            let total = cache.row_offsets.last().copied().unwrap_or(0.);
            assert!(
                total > 2. * LINE_HEIGHT,
                "wrapped height {total} should exceed 2 single lines"
            );
            editor.last_lines[0].2
        });
        assert!(line0_bounds.size.height > px(LINE_HEIGHT));
        let start = point(line0_bounds.left() + px(12.), line0_bounds.top() + px(10.));
        let end = point(
            line0_bounds.left() + px(160.),
            line0_bounds.top() + px(LINE_HEIGHT * 1.5),
        );
        window.simulate_mouse_down(start, MouseButton::Left, Default::default());
        window.simulate_mouse_move(end, MouseButton::Left, Default::default());
        window.simulate_mouse_up(end, MouseButton::Left, Default::default());
        window.run_until_parked();
        window.simulate_keystrokes("cmd-c");
        let copied = window.read_from_clipboard().unwrap().text().unwrap();
        assert!(!copied.contains('\n'), "soft wrap must not add newlines: {copied:?}");
        assert!(
            copied.contains("segment_token"),
            "expected copied text to include wrapped token, got {copied:?}"
        );
    }

    #[gpui::test]
    fn soft_wrap_viewport_reveals_distant_line_on_initial_render(
        cx: &mut gpui::TestAppContext,
    ) {
        struct NarrowHost(Entity<CodeCard>);
        impl Render for NarrowHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(300.)).h(px(240.)).child(self.0.clone())
            }
        }
        let target_line = 320usize;
        let source = (1..=400)
            .map(|line| {
                if line == target_line {
                    format!("func TargetLine{line}() {{ return {line} }}")
                } else {
                    format!(
                        "func WrappedLine{line}(ctx context.Context, req *appV3.GetEnableAppRobotByMidsRequest) (*appV3.GetEnableAppRobotByMidsResponse, error) {{ return nil, nil }}"
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (host, window) = cx.add_window_view(|_, cx| {
            NarrowHost(cx.new(|cx| {
                let mut card = CodeCard::new(cx, "go", source.clone())
                    .show_header(false)
                    .read_only(true)
                    .track_selected_line(true)
                    .viewport()
                    .soft_wrap(true);
                card.reveal_line(target_line, cx);
                card
            }))
        });
        window.run_until_parked();
        let editor = host.read_with(window, |host, _| host.0.clone());
        editor.read_with(window, |editor, _| {
            assert!(
                editor.pending_reveal.is_none(),
                "pending_reveal should be consumed after viewport bounds are measured"
            );
            let viewport = editor.scroll_y.bounds();
            let target_offset = editor.source_line_start(target_line);
            let target_bounds = editor
                .last_lines
                .iter()
                .find(|(start, _, _)| *start == target_offset)
                .map(|(_, _, bounds)| *bounds)
                .expect("target line should be mounted in the visible viewport");
            assert!(
                target_bounds.top() >= viewport.top() - px(LINE_HEIGHT)
                    && target_bounds.bottom() <= viewport.bottom() + px(LINE_HEIGHT),
                "expected target line {target_line} ({target_bounds:?}) to be visible inside viewport ({viewport:?})"
            );
        });
    }

    #[test]
    fn symbol_occurrence_highlight_matches_whole_word_references() {
        let code =
            "queryReq := build(req)\npage, err := decode(queryReq)\nqueryReqId := queryReq.ID\n";
        let first = code.find("queryReq").unwrap();
        let sel = first..(first + "queryReq".len());

        // Explicit identifier selection highlights all whole-word occurrences, skipping substrings like queryReqId.
        let sym = active_symbol_for_occurrences(code, &sel).unwrap();
        assert_eq!(sym, "queryReq");
        let hits = find_identifier_occurrences(code, sym);
        assert_eq!(hits.len(), 3);
        for range in &hits {
            assert_eq!(&code[range.clone()], "queryReq");
        }

        // Partial substring selection inside an identifier should not trigger.
        let partial = (first + 1)..(first + 4);
        assert!(active_symbol_for_occurrences(code, &partial).is_none());

        // Caret placed inside an identifier (without selection) also highlights usages.
        let caret = (first + 2)..(first + 2);
        assert_eq!(active_symbol_for_occurrences(code, &caret), Some("queryReq"));

        // Untouched 0..0 caret does not highlight on initial open.
        assert!(active_symbol_for_occurrences(code, &(0..0)).is_none());

        // Unique identifier (only 1 occurrence) returns no highlights.
        assert!(find_identifier_occurrences(code, "queryReqId").is_empty());
    }

    #[test]
    fn bracket_matching_and_auto_close_helpers_work() {
        let src = "fn demo(a: Vec<i32>) { let x = [1, (2 + 3)]; }";
        let open_paren = src.find('(').unwrap();
        let close_paren = src.find(')').unwrap();
        assert_eq!(find_matching_bracket(src, open_paren), Some((open_paren, close_paren)));
        assert_eq!(find_matching_bracket(src, close_paren + 1), Some((open_paren, close_paren)));

        let open_brace = src.find('{').unwrap();
        let close_brace = src.rfind('}').unwrap();
        assert_eq!(find_matching_bracket(src, open_brace), Some((open_brace, close_brace)));

        assert_eq!(auto_closing_pair("fn f", 4, "("), Some(")"));
        assert_eq!(auto_closing_pair("foo bar", 3, "\""), None);
        assert_eq!(auto_closing_pair("let s = ", 8, "\""), Some("\""));
        assert!(is_empty_auto_pair("()", 1));
        assert!(is_empty_auto_pair("[]", 1));
        assert!(!is_empty_auto_pair("(a)", 1));
    }

    #[gpui::test]
    fn code_card_replace_and_multi_cursor_select_next_occurrence(cx: &mut gpui::TestAppContext) {
        let card = cx.new(|cx| {
            CodeCard::new(cx, "rust", "let item = 1;\nlet next = item + item;\n")
                .read_only(false)
        });
        card.update(cx, |card, cx| {
            card.set_search_query("item", cx);
            assert_eq!(card.search_match_count(), 3);
            assert!(card.replace_active_search_match("value", cx));
            assert_eq!(card.content(), "let value = 1;\nlet next = item + item;\n");
            assert_eq!(card.replace_all_search_matches("count", cx), 2);
            assert_eq!(card.content(), "let value = 1;\nlet next = count + count;\n");

            // Select next occurrence twice on `count` and edit both simultaneously.
            let first = card.content().find("count").unwrap();
            card.selected_range = first..first;
            assert!(card.select_next_occurrence(cx));
            assert_eq!(&card.content()[card.selected_range.clone()], "count");
            assert!(card.select_next_occurrence(cx));
            assert_eq!(card.extra_selections.len(), 1);
            card.apply_multi_cursor_edit(Some("total"), cx);
            assert_eq!(card.content(), "let value = 1;\nlet next = total + total;\n");
        });
    }

    #[gpui::test]
    fn code_card_diagnostics_semantic_occurrences_and_completion(cx: &mut gpui::TestAppContext) {
        let card = cx.new(|cx| {
            CodeCard::new(cx, "rust", "let count = 1;\nlet out = cou\n").read_only(false)
        });
        card.update(cx, |card, cx| {
            let content = card.content().to_string();
            card.set_diagnostics(
                &content,
                vec![CodeDiagnostic {
                    range: 25..28,
                    severity: CodeDiagnosticSeverity::Error,
                    message: "cannot find value `cou`".into(),
                }],
                cx,
            );
            assert!(card.diagnostics.is_some());

            // Semantic occurrences override lexical matching for the active range.
            card.selected_range = 4..9;
            card.set_semantic_occurrences(&content, 4..9, vec![4..9], cx);
            assert_eq!(card.cached_symbol_occurrences(cx).as_ref(), &[4..9]);

            // Insert completion replaces partial identifier prefix `cou`.
            card.selected_range = 28..28;
            assert!(card.insert_completion("count", cx));
            assert_eq!(card.content(), "let count = 1;\nlet out = count\n");
        });
    }

    #[test]
    fn shared_click_selection_helpers_cover_word_line_and_drag_extension() {
        let line = "    external_status_bar: bool,";
        let word_off = line.find("status").unwrap();
        let word = line_click_selection(line, word_off, ClickSelectionMode::Word);
        assert_eq!(&line[word.clone()], "external_status_bar");
        assert_eq!(
            line_click_selection(line, word_off, ClickSelectionMode::Line),
            0..line.len()
        );
        let bool_off = line.find("bool").unwrap();
        let bool_word = line_click_selection(line, bool_off, ClickSelectionMode::Word);
        let (extended_right, rev_right) = extend_click_selection(word.clone(), bool_word);
        assert_eq!(&line[extended_right], "external_status_bar: bool");
        assert!(!rev_right);
        let lead = line_click_selection(line, 1, ClickSelectionMode::Word);
        let (extended_left, rev_left) = extend_click_selection(word, lead);
        assert_eq!(&line[extended_left], "    external_status_bar");
        assert!(rev_left);

        let doc = "alpha beta\ngamma delta\n";
        let line0 = text_click_selection(doc, 2, ClickSelectionMode::Line);
        assert_eq!(&doc[line0.clone()], "alpha beta\n");
        let line1 = text_click_selection(doc, 14, ClickSelectionMode::Line);
        assert_eq!(&doc[line1.clone()], "gamma delta\n");
        let (two_lines, rev) = extend_click_selection(line0, line1);
        assert_eq!(&doc[two_lines], "alpha beta\ngamma delta\n");
        assert!(!rev);
    }

    #[gpui::test]
    fn code_card_double_and_triple_click_support_drag_extension(cx: &mut gpui::TestAppContext) {
        let source = "let external_status_bar = true;\nlet next_document_id = 0;\n";
        let (editor, window) = cx.add_window_view(|_, cx| CodeCard::new(cx, "rust", source));
        window.simulate_resize(size(px(800.), px(300.)));
        window.run_until_parked();

        let position_at = |offset: usize, window: &mut gpui::VisualTestContext| {
            editor.read_with(window, |editor, _| {
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| offset >= *start && offset <= *start + line.len())
                    .expect("line for offset");
                point(
                    bounds.left() + line.x_for_index(offset - *start) + px(1.),
                    bounds.center().y,
                )
            })
        };

        // Double-click `external_status_bar` and drag onto `true` -> extends by word.
        let p_word = position_at(source.find("status").unwrap(), window);
        let p_true = position_at(source.find("true").unwrap() + 1, window);
        window.simulate_event(MouseDownEvent {
            position: p_word,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        window.simulate_mouse_move(p_true, MouseButton::Left, gpui::Modifiers::default());
        window.simulate_mouse_up(p_true, MouseButton::Left, gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(
                &editor.content[editor.selected_range.clone()],
                "external_status_bar = true"
            );
        });

        // Triple-click line 0 -> selects whole line 0; drag to line 1 -> selects both lines.
        let p_line0 = position_at(4, window);
        let p_line1 = position_at(source.find("next_document_id").unwrap(), window);
        window.simulate_event(MouseDownEvent {
            position: p_line0,
            button: MouseButton::Left,
            click_count: 3,
            ..Default::default()
        });
        editor.read_with(window, |editor, _| {
            assert_eq!(
                &editor.content[editor.selected_range.clone()],
                "let external_status_bar = true;\n"
            );
        });
        window.simulate_mouse_move(p_line1, MouseButton::Left, gpui::Modifiers::default());
        window.simulate_mouse_up(p_line1, MouseButton::Left, gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(&editor.content[editor.selected_range.clone()], source);
        });
    }
}
