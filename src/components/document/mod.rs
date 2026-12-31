use super::document_markdown::{self as md, Node};
pub use super::document_markdown::{DocumentBlock, DocumentBlockKind};
use super::inputs::checkbox_control_themed;
use super::scroll_chain::ChainScroll;
use super::{
    BeforeAfterCard, CalcCard, ChartCard, ChartEvent, CodeCard, CodeCardEvent, CompareCard,
    CompareEvent, DataTable, FileTreeCard, FileTreeEvent, FormCard, FormEvent, FunnelCard,
    HeatmapCard, HttpCard, HttpEvent, Icon, KanbanCard, KvCard, LogCard, LogEvent, MathNode,
    MetricEvent, MetricGrid, ReviewCard, ReviewEvent, SchemaCard, StepsCard, StepsEvent, TableCell,
    TableColumn, TableRow, TabsCard, TimelineCard, format_math_inline, parse_callout_marker,
    parse_math, render_math_ast,
};
#[cfg(feature = "mermaid")]
use super::{MermaidDiagram, MermaidEvent};
use crate::theme::ThemePreset;
use gpui::{
    Animation, AnimationExt as _, AppContext, ClipboardItem, Context, Entity, EventEmitter,
    Focusable, FontStyle, FontWeight, HighlightStyle, InteractiveText, ScrollHandle, SharedString,
    StrikethroughStyle, StyledText, Subscription, UnderlineStyle, Window, deferred, div, img,
    prelude::*, px, rgb, rgba,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Parser, Tag};
gpui::actions!(glass_document, [DocumentUndo, DocumentRedo]);
/// Register once, in addition to (or instead of) bind_code_card_keys.
pub fn bind_document_editor_keys(cx: &mut gpui::App) {
    super::bind_code_card_keys(cx);
    super::bind_text_entry_keys(cx);
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-z", DocumentUndo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("cmd-shift-z", DocumentRedo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("ctrl-z", DocumentUndo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("ctrl-shift-z", DocumentRedo, Some("GlassDocumentEditor")),
    ]);
}
pub(super) trait ThemeBuilder: Sized {
    fn apply_theme(self, theme: ThemePreset) -> Self;
}

macro_rules! impl_theme_builder {
    ($($ty:ty),* $(,)?) => {
        $(
            impl ThemeBuilder for $ty {
                fn apply_theme(self, theme: ThemePreset) -> Self {
                    self.theme(theme)
                }
            }
        )*
    };
}

impl_theme_builder!(
    CodeCard,
    DataTable,
    MetricGrid,
    TimelineCard,
    ChartCard,
    TabsCard,
    FileTreeCard,
    StepsCard,
    KvCard,
    HttpCard,
    CompareCard,
    ReviewCard,
    HeatmapCard,
    FunnelCard,
    LogCard,
    SchemaCard,
    CalcCard,
    FormCard,
    KanbanCard,
    BeforeAfterCard,
);

#[cfg(feature = "mermaid")]
impl_theme_builder!(MermaidDiagram);

pub(super) fn with_opt_theme<T: ThemeBuilder>(widget: T, theme: Option<ThemePreset>) -> T {
    match theme {
        Some(t) => widget.apply_theme(t),
        None => widget,
    }
}

use super::rich_text;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    time::Duration,
};

#[derive(Clone, Debug)]
pub enum DocumentEvent {
    Changed(SharedString),
    /// User edits to the document title, which is separate from Markdown and blocks.
    TitleChanged(SharedString),
    LinkActivated(SharedString),
    ContentWidthChanged(DocumentContentWidth),
    TocStyleChanged(DocumentTocStyle),
    SyncScrollToggled(bool),
    SectionCopied(SharedString),
    SendToAgent {
        title: SharedString,
        content: SharedString,
    },
    #[cfg(feature = "mermaid")]
    Mermaid(MermaidEvent),
}

/// Actionable card callback payload invoked when a user clicks an action button
/// inside a structured display card (e.g. Run command, Adopt option, Submit review/form,
/// Open HTTP request in workbench, Insert chart/metric markdown).
#[derive(Clone, Debug)]
pub enum DocumentCardAction {
    SubmitMessage(SharedString),
    RunCommand(SharedString),
    OpenHttpRequest {
        method: SharedString,
        url: SharedString,
        body: Option<SharedString>,
    },
    InsertMarkdown(SharedString),
}

/// Reading width preset for rendered Markdown content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentContentWidth {
    #[default]
    Standard,
    Wide,
    Full,
}

impl DocumentContentWidth {
    pub const ALL: &'static [Self] = &[Self::Standard, Self::Wide, Self::Full];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "标准",
            Self::Wide => "较宽",
            Self::Full => "铺满",
        }
    }

    pub fn max_width(self) -> Option<f32> {
        match self {
            Self::Standard => Some(820.),
            Self::Wide => Some(1120.),
            Self::Full => None,
        }
    }
}

/// Presentation mode of the document table of contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentTocStyle {
    #[default]
    Classic,
    Floating,
}

impl DocumentTocStyle {
    pub const ALL: &'static [Self] = &[Self::Classic, Self::Floating];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "经典",
            Self::Floating => "悬浮",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewSubmenu {
    ContentWidth,
    TocStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockMenuSubmenu {
    Paragraph,
    Convert,
    Cards,
    Insert,
    Table,
}

struct BlockView {
    mode: (bool, bool),
    block_kind: DocumentBlockKind,
    source: Entity<CodeCard>,
    table: Option<Entity<DataTable>>,
    #[cfg(feature = "mermaid")]
    mermaid: Option<Entity<MermaidDiagram>>,
    metric: Option<Entity<MetricGrid>>,
    timeline: Option<Entity<TimelineCard>>,
    chart: Option<Entity<ChartCard>>,
    extra: Option<ExtraCard>,
    inline: Vec<Entity<CodeCard>>,
    cell_editors: Vec<Entity<CodeCard>>,
    _subscriptions: Vec<Subscription>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextPart {
    Inline(usize),
    Source,
    Code,
    Cell(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextPoint {
    block: u64,
    part: TextPart,
    offset: usize,
}
#[derive(Clone, Copy)]
struct DocumentSelection {
    anchor: TextPoint,
    head: TextPoint,
    dragging: bool,
}
struct TextEditor {
    block: u64,
    part: TextPart,
    editor: Entity<CodeCard>,
}
impl TextEditor {
    fn matches(&self, point: TextPoint) -> bool {
        self.block == point.block && self.part == point.part
    }
}
#[derive(Clone)]
struct BlockDrag {
    theme: ThemePreset,
    owner: gpui::EntityId,
    id: u64,
    label: SharedString,
}
impl Render for BlockDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .px_4()
            .py_2()
            .rounded(px(8.))
            .bg(rgb(theme.palette().surface))
            .shadow_lg()
            .text_size(px(13.))
            .child(self.label.clone())
    }
}
const FLOATING_TOC_RAIL_MAX_BARS: usize = 36;

fn normalize_single_line_label(raw: &str) -> SharedString {
    let mut out = String::with_capacity(raw.len());
    for part in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out.into()
}

fn floating_toc_rail_window(len: usize, active_ix: Option<usize>, max_bars: usize) -> Range<usize> {
    if len <= max_bars || max_bars == 0 {
        return 0..len;
    }
    let anchor = active_ix.unwrap_or(0).min(len - 1);
    let start = anchor.saturating_sub(max_bars / 2).min(len - max_bars);
    start..(start + max_bars)
}

struct RenderBlock {
    id: u64,
    markdown: String,
    kind: DocumentBlockKind,
    nodes: Vec<Node>,
    label: SharedString,
    code: Option<(String, String)>,
}
impl RenderBlock {
    fn parse(block: &DocumentBlock, references: &str) -> Self {
        let kind = block.kind();
        let nodes = md::nodes(&format!("{}\n\n{references}", block.markdown));
        let label = normalize_single_line_label(&plain(&nodes));
        let code = (kind == DocumentBlockKind::Code).then(|| md::code(&block.markdown));
        Self {
            id: block.id,
            markdown: block.markdown.clone(),
            kind,
            nodes,
            label,
            code,
        }
    }

    fn kind(&self) -> DocumentBlockKind {
        self.kind.clone()
    }
}

pub(super) struct PreparedFilePreview {
    blocks: Vec<DocumentBlock>,
    rendered: Vec<RenderBlock>,
    references: String,
}

impl PreparedFilePreview {
    pub(super) fn parse(source: &str) -> Self {
        let (split_blocks, references) = md::split_with_references(source);
        let blocks: Vec<_> = split_blocks
            .into_iter()
            .enumerate()
            .map(|(index, markdown)| DocumentBlock {
                id: index as u64 + 1,
                markdown,
            })
            .collect();
        let rendered = blocks
            .iter()
            .map(|block| RenderBlock::parse(block, &references))
            .collect();
        Self {
            blocks,
            rendered,
            references,
        }
    }
}

/// A native Markdown block editor. Source is owned here; persistence is handled
/// by subscribers to DocumentEvent::Changed. Register bind_document_editor_keys once.
pub struct DocumentEditor {
    embedded_preview: bool,
    /// Project root used to expand relative link destinations in tooltips.
    link_root: Option<std::path::PathBuf>,
    link_fallback_roots: Vec<std::path::PathBuf>,
    preview_links: bool,
    web_link_icons: bool,
    scrollable_preview: bool,
    file_preview_list: Option<gpui::ListState>,
    follow_tail: bool,
    tail_follow_pending: bool,
    render_blocks: HashMap<u64, Rc<RenderBlock>>,
    render_references: String,
    character_count: usize,
    layout_measure_passes: u8,
    layout_width: gpui::Pixels,
    rendered_blocks: HashSet<u64>,
    render_order: Vec<u64>,
    reveal_block: Option<u64>,
    search_query: SharedString,
    title: Option<SharedString>,
    title_editable: bool,
    title_input: Entity<super::TextEntry>,
    _title_subscription: Subscription,
    focus: gpui::FocusHandle,
    focus_root: bool,
    blocks: Vec<DocumentBlock>,
    next_id: u64,
    views: HashMap<u64, BlockView>,
    #[cfg(feature = "mermaid")]
    embedded_mermaids: RefCell<HashMap<String, Entity<MermaidDiagram>>>,
    embedded_metrics: RefCell<HashMap<(u64, usize), Entity<MetricGrid>>>,
    embedded_timelines: RefCell<HashMap<(u64, usize), Entity<TimelineCard>>>,
    embedded_charts: RefCell<HashMap<(u64, usize), Entity<ChartCard>>>,
    embedded_extras: RefCell<HashMap<(u64, usize), ExtraCard>>,
    embedded_codes: RefCell<HashMap<(u64, usize), Entity<CodeCard>>>,
    math_ast_cache: RefCell<HashMap<String, Rc<[MathNode]>>>,
    callout_cache:
        RefCell<HashMap<u64, Option<Rc<(super::CalloutHeader, Vec<Node>, Vec<(String, String)>)>>>>,
    collapsed_callouts: HashMap<String, bool>,
    card_action: Option<Rc<dyn Fn(DocumentCardAction, &mut gpui::App)>>,
    history: Vec<Vec<DocumentBlock>>,
    future: Vec<Vec<DocumentBlock>>,
    edit_group: Option<u64>,
    active: Option<u64>,
    hovered: Option<u64>,
    menu: Option<u64>,
    block_menu_submenu: Option<BlockMenuSubmenu>,
    slash: Option<u64>,
    slash_index: usize,
    pending_focus: Option<u64>,
    pending_leaf: Option<usize>,
    source_mode: Option<u64>,
    preview: bool,
    rounded_corners: bool,
    status_bar_visible: bool,
    status_message: Option<SharedString>,
    toc_collapsed: bool,
    toc_style: DocumentTocStyle,
    content_width: DocumentContentWidth,
    context_menu: Option<(gpui::Point<gpui::Pixels>, Option<PreviewSubmenu>)>,
    collapsed_headings: HashSet<u64>,
    split_sync_scroll: Option<bool>,
    send_to_agent_enabled: bool,
    toc_filter: Entity<super::TextEntry>,
    _toc_filter_subscription: Subscription,
    toc_hovered: bool,
    toc_pinned: bool,
    toc_anim_version: u64,
    theme: Option<ThemePreset>,
    applied_theme: Option<ThemePreset>,
    scroll: ScrollHandle,
    rendering_block: Option<u64>,
    leaf_cursor: Cell<usize>,
    fenced_cursor: Cell<usize>,
    render_static_rich: Cell<bool>,
    task_cursor: Cell<usize>,
    selection: Option<DocumentSelection>,
    shared_caret: Rc<RefCell<super::code_card::CaretMotion>>,
}
impl DocumentEditor {
    pub fn new(cx: &mut Context<Self>, markdown: impl AsRef<str>) -> Self {
        let mut this = Self::empty(cx);
        this.load(markdown.as_ref());
        this.ensure_views(cx);
        this
    }

    pub fn virtualized_preview(cx: &mut Context<Self>, markdown: impl AsRef<str>) -> Self {
        Self::file_preview(cx, PreparedFilePreview::parse(markdown.as_ref()))
    }

    pub(super) fn file_preview(cx: &mut Context<Self>, parsed: PreparedFilePreview) -> Self {
        let mut this = Self::empty(cx).scrollable_preview();
        let count = parsed.blocks.len();
        this.next_id = count as u64 + 1;
        this.render_order = parsed.blocks.iter().map(|block| block.id).collect();
        this.blocks = parsed.blocks;
        this.render_references = parsed.references;
        this.render_blocks = parsed
            .rendered
            .into_iter()
            .map(|block| (block.id, Rc::new(block)))
            .collect();
        let list = gpui::ListState::new(count, gpui::ListAlignment::Top, px(320.));
        let weak = cx.entity().downgrade();
        list.set_scroll_handler(move |event, _, cx| {
            let visible_start = event.visible_range.start;
            let visible_end = event.visible_range.end;
            let weak = weak.clone();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    let len = this.blocks.len();
                    let start = visible_start.saturating_sub(32).min(len);
                    let end = visible_end.saturating_add(32).min(len);
                    let keep = &this.blocks[start..end];
                    this.views.retain(|id, _| {
                        keep.first()
                            .zip(keep.last())
                            .is_some_and(|(first, last)| (first.id..=last.id).contains(id))
                    });
                    let scrolled_heading = this
                        .blocks
                        .iter()
                        .take(visible_start.saturating_add(1).min(len))
                        .rev()
                        .find(|b| matches!(b.kind(), DocumentBlockKind::Heading(_)))
                        .map(|b| b.id);
                    if this.reveal_block != scrolled_heading || this.split_sync_scroll.is_some() {
                        this.reveal_block = scrolled_heading;
                        cx.notify();
                    }
                });
            });
        });
        this.file_preview_list = Some(list);
        this
    }

    fn empty(cx: &mut Context<Self>) -> Self {
        let title_input = cx.new(|cx| super::TextEntry::new(cx, "未命名文档", "").font_size(28.));
        let title_subscription = cx.observe(&title_input, |this, input, cx| {
            let value: SharedString = input.read(cx).value().to_owned().into();
            if this.title.as_ref().is_some_and(|title| title != &value) {
                this.title = Some(value.clone());
                cx.emit(DocumentEvent::TitleChanged(value));
                cx.notify();
            }
        });
        let toc_filter = cx.new(|cx| super::TextEntry::new(cx, "筛选目录...", "").font_size(12.));
        let toc_filter_subscription = cx.observe(&toc_filter, |_, _, cx| cx.notify());
        Self {
            embedded_preview: false,
            preview_links: false,
            web_link_icons: false,
            scrollable_preview: false,
            file_preview_list: None,
            follow_tail: false,
            tail_follow_pending: false,
            render_blocks: HashMap::new(),
            render_references: String::new(),
            character_count: 0,
            layout_measure_passes: 2,
            layout_width: px(0.),
            rendered_blocks: HashSet::new(),
            render_order: Vec::new(),
            reveal_block: None,
            search_query: "".into(),
            title: None,
            title_input,
            _title_subscription: title_subscription,
            focus: cx.focus_handle(),
            focus_root: false,
            blocks: Vec::new(),
            next_id: 1,
            views: HashMap::new(),
            #[cfg(feature = "mermaid")]
            embedded_mermaids: RefCell::new(HashMap::new()),
            embedded_metrics: RefCell::new(HashMap::new()),
            embedded_timelines: RefCell::new(HashMap::new()),
            embedded_charts: RefCell::new(HashMap::new()),
            embedded_extras: RefCell::new(HashMap::new()),
            embedded_codes: RefCell::new(HashMap::new()),
            math_ast_cache: RefCell::new(HashMap::new()),
            callout_cache: RefCell::new(HashMap::new()),
            collapsed_callouts: HashMap::new(),
            card_action: None,
            history: Vec::new(),
            future: Vec::new(),
            edit_group: None,
            active: None,
            hovered: None,
            menu: None,
            block_menu_submenu: None,
            slash: None,
            slash_index: 0,
            pending_focus: None,
            pending_leaf: None,
            source_mode: None,
            preview: false,
            title_editable: true,
            link_root: None,
            link_fallback_roots: Vec::new(),
            rounded_corners: true,
            status_bar_visible: true,
            status_message: None,
            toc_collapsed: false,
            toc_style: DocumentTocStyle::Classic,
            content_width: DocumentContentWidth::Standard,
            context_menu: None,
            collapsed_headings: HashSet::new(),
            split_sync_scroll: None,
            send_to_agent_enabled: false,
            toc_filter,
            _toc_filter_subscription: toc_filter_subscription,
            toc_hovered: false,
            toc_pinned: false,
            toc_anim_version: 0,
            theme: None,
            applied_theme: None,
            scroll: ScrollHandle::new(),
            rendering_block: None,
            leaf_cursor: Cell::new(0),
            fenced_cursor: Cell::new(0),
            render_static_rich: Cell::new(false),
            task_cursor: Cell::new(0),
            selection: None,
            shared_caret: Rc::new(RefCell::new(super::code_card::CaretMotion::new())),
        }
    }
}

impl EventEmitter<DocumentEvent> for DocumentEditor {}

fn inline(
    nodes: &[Node],
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    links: &mut Vec<(Range<usize>, String)>,
    style: HighlightStyle,
    theme: ThemePreset,
) {
    for node in nodes {
        let start = text.len();
        let mut current = style;
        match node {
            Node::Text(value) => text.push_str(value),
            Node::Html(value) => {
                if matches!(value.trim(), "<br>" | "<br/>" | "<br />") {
                    text.push('\n');
                } else {
                    text.push_str(value);
                }
            }
            Node::Break => text.push('\n'),
            Node::Rule => {}
            Node::Task(done) => text.push_str(if *done { "☑ " } else { "☐ " }),
            Node::Code(value) => {
                text.push_str(value);
                current.background_color = Some(gpui::rgb_to_hsla(rgb(theme.palette().surface_subtle)));
                current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().text)));
            }
            Node::Math(value) | Node::DisplayMath(value) => {
                text.push_str(&format_math_inline(value));
                current.font_style = Some(FontStyle::Italic);
                current.background_color = Some(gpui::rgb_to_hsla(rgb(theme.palette().surface_subtle)));
                current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().text)));
            }
            Node::Footnote(label) => text.push_str(&format!("[{label}]")),
            Node::Element(tag, children) => {
                match tag {
                    Tag::Strong => current.font_weight = Some(FontWeight::BOLD),
                    Tag::Emphasis => current.font_style = Some(FontStyle::Italic),
                    Tag::Strikethrough => {
                        current.strikethrough = Some(StrikethroughStyle {
                            color: None,
                            thickness: px(1.),
                        })
                    }
                    Tag::Link { .. } => {
                        current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().accent)));
                        current.underline = Some(UnderlineStyle {
                            color: None,
                            thickness: px(1.),
                            wavy: false,
                        });
                    }
                    _ => {}
                }
                inline(children, text, highlights, links, current, theme);
                if let Tag::Link { dest_url, .. } = tag {
                    links.push((start..text.len(), dest_url.to_string()));
                }
                continue;
            }
        }
        if text.len() > start {
            highlights.push((start..text.len(), current));
        }
    }
}

mod block_editing;
mod block_render;
mod commands_and_cards;
mod headings_and_export;
mod markdown_helpers;
mod popup;
mod preview_menu;
mod preview_sync;
mod public_api;
mod render;
mod rich_inline;
mod rich_nodes;
mod selection;
#[cfg(test)]
mod tests;
mod toc;
mod view_sync;

use commands_and_cards::{Command, ExtraCard, ExtraCardKind};

use markdown_helpers::*;
#[cfg(test)]
use selection::delete_text_selection;
