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
use super::rich_text::{Format, RichText, file_link_color, is_web_link};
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
    LineAnnotationClicked {
        line: usize,
        target: SharedString,
    },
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
    line_annotation_targets: Option<(SharedString, Rc<Vec<Option<SharedString>>>)>,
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
    web_link_icons: bool,
    #[cfg(feature = "markdown")]
    link_editor: Option<Entity<CodeCard>>,
    /// Project root used to expand relative link destinations in tooltips.
    #[cfg(feature = "markdown")]
    link_root: Option<std::path::PathBuf>,
    #[cfg(feature = "markdown")]
    link_fallback_roots: Vec<std::path::PathBuf>,
    #[cfg(feature = "markdown")]
    link_tooltip_cache: std::cell::RefCell<std::collections::HashMap<String, String>>,
    json_valid_cache: std::cell::RefCell<Option<(SharedString, bool)>>,
    wrap_width: Pixels,
    document_managed: bool,
    command_mode: bool,
    block_editing: bool,
    conflict_highlights: bool,
    caret_motion: std::cell::RefCell<CaretMotion>,
    shared_caret: Option<Rc<std::cell::RefCell<CaretMotion>>>,
    dark_override: Option<bool>,
    theme: Option<ThemePreset>,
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
            line_annotation_targets: None,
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
            web_link_icons: false,
            #[cfg(feature = "markdown")]
            link_editor: None,
            #[cfg(feature = "markdown")]
            link_root: None,
            #[cfg(feature = "markdown")]
            link_fallback_roots: Vec::new(),
            #[cfg(feature = "markdown")]
            link_tooltip_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            json_valid_cache: std::cell::RefCell::new(None),
            wrap_width: px(0.),
            document_managed: false,
            command_mode: false,
            block_editing: false,
            conflict_highlights: false,
            caret_motion: std::cell::RefCell::new(CaretMotion::new()),
            shared_caret: None,
            dark_override: None,
            theme: None,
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

}

impl EventEmitter<CodeCardEvent> for CodeCard {}

const LINE_HEIGHT: f32 = 21.;

/// Semantic syntax colors, shared by the source and the showcase legend.

mod caret;
mod context_menu;
mod editing;
mod editor_api;
mod highlight;
mod input_handler;
mod references_and_search;
mod viewport_cache;

pub(crate) use caret::{CaretKey, CaretMotion};
use viewport_cache::{LineCache, ViewportCache, reference_runs, token_slice};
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
