//! Reusable read-only file/directory preview. The host supplies data and performs I/O.
#[cfg(feature = "markdown")]
use super::DocumentEditor;
use super::{
    CodeCard, CodeCardEvent, CodeSelection, Icon, IconButton, Popover, SegmentOption,
    SegmentedControl, Skeleton, TextEntry, context_menu_surface_with_preferences,
};
use crate::paths::display_path;
use crate::theme::ThemePreset;
use gpui::{
    AppContext, Context, Entity, EventEmitter, Render, SharedString, Window, div, prelude::*, px,
    rgb,
};

fn file_or_folder_icon(directory: bool, name: &str) -> super::IconSvg {
    let icon = if directory {
        Icon::Folder
    } else {
        Icon::for_file_name(name)
    }
    .render(15.);
    if !directory {
        if let Some(color) = Icon::color_for_file_name(name) {
            return icon.text_color(rgb(color));
        }
    }
    icon
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreadcrumbSegment {
    pub name: String,
    pub path: String,
    pub dir_path: String,
    pub is_file: bool,
}

pub fn split_breadcrumbs(full_path: &str, is_leaf_file: bool) -> Vec<BreadcrumbSegment> {
    let trimmed = full_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let (prefix, path_part) = if let Some(rest) = trimmed.strip_prefix("ssh://") {
        if let Some(slash_idx) = rest.find('/') {
            (format!("ssh://{}", &rest[..slash_idx]), &rest[slash_idx..])
        } else {
            (format!("ssh://{rest}"), "")
        }
    } else {
        (String::new(), trimmed)
    };

    if path_part.is_empty() {
        if !prefix.is_empty() {
            return vec![BreadcrumbSegment {
                name: prefix.clone(),
                path: prefix.clone(),
                dir_path: prefix,
                is_file: false,
            }];
        }
        return Vec::new();
    }

    let p = std::path::Path::new(path_part);
    let mut prefix_str = prefix;
    let mut has_root = false;
    let mut normal_names = Vec::new();

    for comp in p.components() {
        match comp {
            std::path::Component::Prefix(pfx) => {
                prefix_str = pfx.as_os_str().to_string_lossy().into_owned();
            }
            std::path::Component::RootDir => {
                has_root = true;
            }
            std::path::Component::Normal(name) => {
                normal_names.push(name.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }

    let sep = if !prefix_str.is_empty() && !prefix_str.starts_with("ssh://") {
        '\\'
    } else {
        '/'
    };

    if normal_names.is_empty() {
        let display = if has_root {
            if prefix_str.is_empty() {
                "/".to_owned()
            } else if prefix_str.ends_with('/') || prefix_str.ends_with('\\') {
                prefix_str
            } else {
                format!("{prefix_str}{sep}")
            }
        } else {
            prefix_str
        };
        return vec![BreadcrumbSegment {
            name: display.clone(),
            path: display.clone(),
            dir_path: display,
            is_file: false,
        }];
    }

    let skip_first = has_root
        && normal_names.len() >= 2
        && (normal_names[0].eq_ignore_ascii_case("users")
            || normal_names[0].eq_ignore_ascii_case("home"));

    let mut segments = Vec::new();
    let mut current_path = if has_root {
        if prefix_str.is_empty() {
            "/".to_owned()
        } else if prefix_str.ends_with('/') || prefix_str.ends_with('\\') {
            prefix_str.clone()
        } else {
            format!("{prefix_str}{sep}")
        }
    } else if !prefix_str.is_empty() {
        format!("{prefix_str}{sep}")
    } else {
        String::new()
    };

    let total = normal_names.len();
    for (i, name) in normal_names.into_iter().enumerate() {
        let is_last = i + 1 == total;
        let is_file = is_last && is_leaf_file;

        if current_path.is_empty()
            || current_path == "/"
            || current_path.ends_with('/')
            || current_path.ends_with('\\')
        {
            current_path.push_str(&name);
        } else {
            current_path.push(sep);
            current_path.push_str(&name);
        }

        if i == 0 && skip_first {
            continue;
        }

        let dir_path = if is_file {
            std::path::Path::new(&current_path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ".".to_owned())
        } else {
            current_path.clone()
        };

        segments.push(BreadcrumbSegment {
            name,
            path: current_path.clone(),
            dir_path,
            is_file,
        });
    }

    segments
}

pub const ELLIPSIS_BREADCRUMB_INDEX: usize = usize::MAX;

pub fn calculate_visible_breadcrumb_start(
    segments: &[BreadcrumbSegment],
    available_width: f32,
) -> usize {
    if segments.len() <= 1 {
        return 0;
    }

    let estimate_item_width = |seg: &BreadcrumbSegment| -> f32 {
        let mut text_w = 0.0;
        for ch in seg.name.chars() {
            if ch.is_ascii() {
                text_w += 7.0;
            } else {
                text_w += 13.0;
            }
        }
        let icon_w = if seg.is_file { 17.0 } else { 0.0 };
        // chevron (12) + padding (8) + gap (4) + icon + text
        24.0 + icon_w + text_w
    };

    let total_width: f32 = segments.iter().map(estimate_item_width).sum();
    if total_width <= available_width {
        return 0;
    }

    let ellipsis_width = 34.0;
    let space = (available_width - ellipsis_width).max(60.0);

    let last_idx = segments.len() - 1;
    let mut used = estimate_item_width(&segments[last_idx]);
    let mut start_idx = last_idx;

    while start_idx > 0 {
        let prev_idx = start_idx - 1;
        let w = estimate_item_width(&segments[prev_idx]);
        if used + w <= space {
            used += w;
            start_idx = prev_idx;
        } else {
            break;
        }
    }

    start_idx
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeGitStatus {
    Ignored,
    Untracked,
    Added,
    Renamed,
    Modified,
    Deleted,
    Conflict,
}

impl TreeGitStatus {
    pub fn priority(self) -> u8 {
        match self {
            Self::Ignored => 0,
            Self::Deleted => 1,
            Self::Untracked => 2,
            Self::Added => 3,
            Self::Renamed => 4,
            Self::Modified => 5,
            Self::Conflict => 6,
        }
    }

    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Ignored => None,
            Self::Untracked => Some("U"),
            Self::Added => Some("A"),
            Self::Renamed => Some("R"),
            Self::Modified => Some("M"),
            Self::Deleted => Some("D"),
            Self::Conflict => Some("!"),
        }
    }

    pub fn color(self, theme: ThemePreset) -> Option<u32> {
        match self {
            Self::Ignored => None,
            Self::Modified | Self::Renamed => Some(theme.palette().accent),
            Self::Added | Self::Untracked => {
                Some(if theme.is_dark() { 0x34d399 } else { 0x16833a })
            }
            Self::Deleted | Self::Conflict => {
                Some(if theme.is_dark() { 0xff6961 } else { 0xd9342b })
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct FilePreviewEntry {
    pub name: String,
    pub path: String,
    pub directory: bool,
    pub previewable: bool,
}
#[derive(Clone, Debug)]
pub enum FilePreviewEvent {
    FormatRequested {
        path: String,
        editor: Entity<CodeCard>,
    },
    OpenRequested(String),
    DirectoryRequested {
        path: String,
        request: u64,
    },
    CloseRequested,
    ExpandedChanged(bool),
    QuoteRequested {
        path: String,
        selection: CodeSelection,
    },
    HistoryRequested {
        path: String,
    },
    RevealInProject {
        path: String,
    },
    SaveRequested {
        path: String,
        content: String,
    },
    #[cfg(feature = "markdown")]
    ContentWidthChanged(super::document::DocumentContentWidth),
    #[cfg(feature = "markdown")]
    TocStyleChanged(super::document::DocumentTocStyle),
}
enum Page {
    Loading,
    Error(String),
    Fallback(Entity<super::FileFallback>),
    Directory(Vec<FilePreviewEntry>),
    File(Option<Entity<CodeCard>>),
    Image(std::sync::Arc<gpui::Image>),
    #[cfg(target_os = "macos")]
    Photo(Entity<super::apple_preview::PhotoPreview>),
    #[cfg(target_os = "macos")]
    Pdf(Entity<super::apple_preview::PdfPreview>),
}
#[derive(Clone, Copy)]
struct FolderFoldAnimation {
    opening: bool,
    generation: usize,
}

#[derive(Default)]
struct FolderNode {
    expanded: bool,
    entries: Option<Vec<FilePreviewEntry>>,
    loading: Option<u64>,
    error: Option<String>,
}

struct TreeContextMenu {
    path: String,
    name: String,
    directory: bool,
    previewable: bool,
    window: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    focus: gpui::FocusHandle,
}

pub struct FilePreview {
    header_accessory: Option<gpui::AnyView>,
    quote_label: Option<SharedString>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    html: Option<String>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    browser: Option<Result<Entity<super::WebView>, String>>,
    active: bool,
    expanded: bool,
    standalone: bool,
    content_only: bool,
    editable: bool,
    external_formatter: Option<bool>,
    symbol_handler: Option<super::code_card::SymbolHandler>,
    history_action: bool,
    reveal_in_project_action: bool,
    saved_content: String,
    navigation: Option<(String, Vec<FilePreviewEntry>)>,
    navigation_scroll: gpui::UniformListScrollHandle,
    hovered_nav: Option<String>,
    tree_menu: Option<TreeContextMenu>,
    folders: std::collections::HashMap<String, FolderNode>,
    folder_animations: std::collections::HashMap<String, (FolderFoldAnimation, gpui::Task<()>)>,
    git_statuses: std::collections::HashMap<String, TreeGitStatus>,
    next_request: u64,
    open_breadcrumb: Option<usize>,
    breadcrumb_scroll: gpui::ScrollHandle,
    breadcrumb_width: Option<f32>,
    path: String,
    parent: Option<String>,
    page: Page,
    loading_path: Option<String>,
    source_language: String,
    markdown_available: bool,
    #[cfg(feature = "markdown")]
    markdown_task: Option<gpui::Task<()>>,
    theme: ThemePreset,
    #[cfg(feature = "markdown")]
    markdown: Option<Entity<DocumentEditor>>,
    markdown_preview: bool,
    #[cfg(feature = "markdown")]
    toc_style: super::document::DocumentTocStyle,
    #[cfg(feature = "markdown")]
    content_width: super::document::DocumentContentWidth,
    scroll: gpui::ScrollHandle,
    search: Entity<TextEntry>,
    replace: Entity<TextEntry>,
    search_match: Option<(usize, usize)>,
    search_open: bool,
    replace_open: bool,
    pending_search: Option<(String, Option<usize>)>,
    pending_line: Option<(usize, usize)>,
    pending_column: Option<usize>,
    _search_subscription: gpui::Subscription,
    subscriptions: Vec<gpui::Subscription>,
}
impl EventEmitter<FilePreviewEvent> for FilePreview {}
impl FilePreview {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索代码", "").font_size(12.));
        let replace = cx.new(|cx| TextEntry::new(cx, "替换为", "").font_size(12.));
        let search_subscription = cx.observe(&search, |this, search, cx| {
            let Page::File(Some(editor)) = &this.page else {
                return;
            };
            let query = search.read(cx).value().to_owned();
            if editor.read(cx).search_query() == query {
                return;
            }
            this.search_match = editor.update(cx, |editor, cx| {
                editor.set_search_query(query, cx);
                let count = editor.search_match_count();
                editor.reveal_search_match(0, cx).then_some((0, count))
            });
            cx.notify();
        });
        Self {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            browser: None,
            active: false,
            header_accessory: None,
            quote_label: None,
            expanded: false,
            standalone: false,
            content_only: false,
            editable: false,
            external_formatter: None,
            symbol_handler: None,
            history_action: false,
            reveal_in_project_action: false,
            saved_content: String::new(),
            navigation: None,
            navigation_scroll: Default::default(),
            hovered_nav: None,
            tree_menu: None,
            folders: Default::default(),
            folder_animations: Default::default(),
            git_statuses: Default::default(),
            next_request: 0,
            open_breadcrumb: None,
            breadcrumb_scroll: gpui::ScrollHandle::new(),
            breadcrumb_width: None,
            path: String::new(),
            parent: None,
            page: Page::Loading,
            loading_path: None,
            source_language: String::new(),
            markdown_available: false,
            #[cfg(feature = "markdown")]
            markdown_task: None,
            theme: ThemePreset::default(),
            #[cfg(feature = "markdown")]
            markdown: None,
            markdown_preview: false,
            #[cfg(feature = "markdown")]
            toc_style: super::document::DocumentTocStyle::default(),
            #[cfg(feature = "markdown")]
            content_width: super::document::DocumentContentWidth::default(),
            scroll: Default::default(),
            search,
            replace,
            search_match: None,
            search_open: false,
            replace_open: false,
            pending_search: None,
            pending_line: None,
            pending_column: None,
            _search_subscription: search_subscription,
            subscriptions: Vec::new(),
        }
    }

    /// Label used for the action that emits a selected source excerpt.
    pub fn quote_label(mut self, label: impl Into<SharedString>) -> Self {
        self.quote_label = Some(label.into());
        self
    }

    pub fn on_symbol(
        mut self,
        handler: impl Fn(super::SymbolAction, SharedString, usize, &mut gpui::App) + 'static,
    ) -> Self {
        self.symbol_handler = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    pub fn set_external_formatter(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        self.external_formatter = enabled;
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| {
                editor.external_formatter = enabled;
                cx.notify();
            });
        }
    }

    /// Offer a "查看文件改动历史" action in file content and tree context menus.
    pub fn history_action(mut self, enabled: bool) -> Self {
        self.history_action = enabled;
        self
    }

    /// Offer a "转到项目" action in file content and tree context menus.
    pub fn reveal_in_project_action(mut self, enabled: bool) -> Self {
        self.reveal_in_project_action = enabled;
        self
    }

    pub fn is_dirty(&self, cx: &gpui::App) -> bool {
        if !self.editable {
            return false;
        }
        matches!(&self.page, Page::File(Some(editor)) if editor.read(cx).content() != self.saved_content)
    }

    pub fn mark_saved(&mut self, content: &str, cx: &mut Context<Self>) {
        self.saved_content = content.to_owned();
        cx.notify();
    }

    pub fn saved_content(&self) -> Option<&str> {
        (self.loading_path.is_none() && matches!(self.page, Page::File(_)))
            .then_some(self.saved_content.as_str())
    }

    /// Reload clean file content from disk without clobbering unsaved edits or
    /// replacing the active editor entity.
    pub fn reload_file_if_clean(&mut self, text: String, cx: &mut Context<Self>) -> bool {
        if self.loading_path.is_some()
            || !matches!(self.page, Page::File(_))
            || self.is_dirty(cx)
            || self.saved_content == text
        {
            return false;
        }
        self.saved_content = text.clone();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.html.is_some() {
            self.html = Some(text.clone());
            self.browser = None;
        }
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
            self.markdown = None;
        }
        if let Page::File(Some(editor)) = &self.page {
            let reloaded = editor.update(cx, |editor, cx| editor.reload_content(text, cx));
            if reloaded && self.search_match.is_some() {
                let query = self.search.read(cx).value().to_string();
                self.search_match = if query.is_empty() {
                    None
                } else {
                    editor.update(cx, |editor, cx| {
                        editor.set_search_query(query, cx);
                        let count = editor.search_match_count();
                        (count > 0).then_some((0, count))
                    })
                };
            }
        }
        if self.markdown_preview {
            self.set_rendered_preview(true, cx);
        }
        cx.notify();
        true
    }

    pub fn request_save(&self, cx: &mut Context<Self>) {
        if !self.editable || self.loading_path.is_some() {
            return;
        }
        if let Page::File(Some(editor)) = &self.page {
            cx.emit(FilePreviewEvent::SaveRequested {
                path: self.path.clone(),
                content: editor.read(cx).content().to_owned(),
            });
        }
    }
    fn clear_html(&mut self) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            self.html = None;
            self.browser = None;
        }
    }
    /// Hide native child views when the host removes the preview from its layout.
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(Ok(browser)) = &self.browser {
            browser.update(cx, |view, cx| {
                let _ = view.set_visible(active && self.markdown_preview, cx);
            });
        }
        let _ = cx;
    }
    fn has_rendered_preview(&self) -> bool {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.html.is_some() {
            return true;
        }
        self.markdown_available
    }
    /// Synchronize the host layout with the preview's expand/collapse button.
    /// Optional host control shown alongside the path in the fixed header.
    pub fn set_header_accessory(
        &mut self,
        accessory: Option<gpui::AnyView>,
        cx: &mut Context<Self>,
    ) {
        if self.header_accessory.as_ref().map(|view| view.entity_id())
            != accessory.as_ref().map(|view| view.entity_id())
        {
            self.header_accessory = accessory;
            cx.notify();
        }
    }

    pub fn open_breadcrumb(&self) -> Option<usize> {
        self.open_breadcrumb
    }

    pub fn set_open_breadcrumb(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        if self.open_breadcrumb != idx {
            self.open_breadcrumb = idx;
            cx.notify();
        }
    }

    /// Synchronize an explorer's selected row without replacing its directory data,
    /// expanding ancestor directories and scrolling the selected file into view.
    pub fn set_selected_path(&mut self, path: String, cx: &mut Context<Self>) {
        let normalized = crate::paths::display_path(&path);
        let target = if self.navigation.as_ref().is_some_and(|(root, _)| {
            !root.starts_with(r"\\?\") && path.starts_with(r"\\?\")
        }) {
            normalized
        } else {
            path
        };
        let changed = self.path != target;
        self.path = target;
        if changed {
            self.open_breadcrumb = None;
        }
        let expanded_any = self.reveal_selected_in_tree(cx);
        if changed || expanded_any {
            cx.notify();
        }
    }

    fn reveal_selected_in_tree(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((root_path, root_entries)) = self.navigation.clone() else {
            return false;
        };
        let rel = crate::paths::display_relative_path(
            &self.path,
            Some(std::path::Path::new(&root_path)),
        );
        if rel == crate::paths::display_path(&self.path) {
            return false;
        }
        let segments: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            return false;
        }
        let same_name = |a: &str, b: &str| {
            if cfg!(windows) {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        let mut current_entries = root_entries.clone();
        let mut expanded_any = false;
        for (idx, seg) in segments.iter().enumerate() {
            let is_leaf = idx + 1 == segments.len();
            if is_leaf {
                if let Some(entry) = current_entries
                    .iter()
                    .find(|entry| same_name(&entry.name, seg))
                    && self.path != entry.path
                {
                    self.path = entry.path.clone();
                    expanded_any = true;
                }
                break;
            }
            let Some(dir_entry) = current_entries
                .iter()
                .find(|entry| entry.directory && same_name(&entry.name, seg))
                .cloned()
            else {
                break;
            };
            let dir_path = dir_entry.path;
            let next_entries = {
                let node = self.folders.entry(dir_path.clone()).or_default();
                if !node.expanded {
                    node.expanded = true;
                    expanded_any = true;
                }
                if node.entries.is_none() {
                    if let Some(entries) = Self::read_local_directory_entries(&dir_path) {
                        node.entries = Some(entries);
                        expanded_any = true;
                    } else if node.loading.is_none() {
                        self.next_request += 1;
                        node.loading = Some(self.next_request);
                        node.error = None;
                        cx.emit(FilePreviewEvent::DirectoryRequested {
                            path: dir_path.clone(),
                            request: self.next_request,
                        });
                    }
                }
                node.entries.clone()
            };
            let Some(entries) = next_entries else {
                break;
            };
            current_entries = entries;
        }
        let mut rows = Vec::new();
        self.tree_rows(&root_entries, 0, &mut rows);
        if let Some(index) = rows.iter().position(|(entry, _)| entry.path == self.path) {
            self.navigation_scroll
                .scroll_to_item(index, gpui::ScrollStrategy::Center);
        }
        expanded_any
    }

    /// Render a document pane without the directory navigation owned by its host.
    pub fn set_content_only(&mut self, content_only: bool, cx: &mut Context<Self>) {
        if self.content_only != content_only {
            self.content_only = content_only;
            cx.notify();
        }
    }

    /// Full-page hosts own navigation and do not need sidebar expand/close controls.
    pub fn set_standalone(&mut self, standalone: bool, cx: &mut Context<Self>) {
        if self.standalone != standalone {
            self.standalone = standalone;
            cx.notify();
        }
    }

    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.breadcrumb_width = None;
            cx.notify();
        }
    }
    #[cfg(feature = "markdown")]
    pub fn set_toc_style(
        &mut self,
        style: super::document::DocumentTocStyle,
        cx: &mut Context<Self>,
    ) {
        if self.toc_style != style {
            self.toc_style = style;
            if let Some(markdown) = &self.markdown {
                markdown.update(cx, |view, cx| view.set_toc_style(style, cx));
            }
            cx.notify();
        }
    }

    #[cfg(feature = "markdown")]
    pub fn set_content_width(
        &mut self,
        width: super::document::DocumentContentWidth,
        cx: &mut Context<Self>,
    ) {
        if self.content_width != width {
            self.content_width = width;
            if let Some(markdown) = &self.markdown {
                markdown.update(cx, |view, cx| view.set_content_width(width, cx));
            }
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            if let Page::Fallback(view) = &self.page {
                view.update(cx, |view, cx| view.set_theme(theme, cx));
            }
            self.search
                .update(cx, |entry, cx| entry.set_theme(theme, cx));
            if let Page::File(Some(editor)) = &self.page {
                editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
            }
            #[cfg(target_os = "macos")]
            match &self.page {
                Page::Photo(preview) => preview.update(cx, |view, cx| view.theme(theme, cx)),
                Page::Pdf(preview) => preview.update(cx, |view, cx| view.theme(theme, cx)),
                _ => (),
            }
            #[cfg(feature = "markdown")]
            if let Some(markdown) = &self.markdown {
                markdown.update(cx, |view, cx| view.set_theme(theme, cx));
            }
            cx.notify();
        }
    }
    pub fn set_git_statuses(
        &mut self,
        statuses: std::collections::HashMap<String, TreeGitStatus>,
        cx: &mut Context<Self>,
    ) {
        if self.git_statuses != statuses {
            self.git_statuses = statuses;
            cx.notify();
        }
    }
    pub fn set_loading(&mut self, path: String, cx: &mut Context<Self>) {
        self.begin_loading(path, cx);
        self.show_loading(cx);
    }

    /// Keep the current body visible while a replacement begins loading.
    pub fn begin_loading(&mut self, path: String, cx: &mut Context<Self>) -> bool {
        self.pending_line = None;
        self.pending_column = None;
        self.open_breadcrumb = None;
        self.tree_menu = None;
        if self
            .navigation
            .as_ref()
            .is_some_and(|(root, _)| !std::path::Path::new(&path).starts_with(root))
        {
            self.navigation = None;
            self.folders.clear();
            self.navigation_scroll = Default::default();
        }
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
        }
        self.loading_path = Some(path);
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.markdown_preview && self.browser.is_some() {
            self.show_loading(cx);
            return false;
        }
        let can_hold = match &self.page {
            Page::File(_) | Page::Image(_) => true,
            #[cfg(target_os = "macos")]
            Page::Photo(_) | Page::Pdf(_) => true,
            _ => false,
        };
        #[cfg(feature = "markdown")]
        let has_markdown_view = self.markdown.is_some();
        #[cfg(not(feature = "markdown"))]
        let has_markdown_view = false;
        if can_hold && (!self.markdown_preview || has_markdown_view) {
            cx.notify();
            true
        } else {
            self.show_loading(cx);
            false
        }
    }

    pub fn show_loading(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.loading_path.take() else {
            return;
        };
        self.path = path;
        self.clear_html();
        self.page = Page::Loading;
        self.markdown_available = false;
        #[cfg(feature = "markdown")]
        {
            self.markdown = None;
        }
        self.markdown_preview = false;
        self.subscriptions.clear();
        self.parent = None;
        cx.notify();
    }
    pub fn set_error(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(path) = self.loading_path.take() {
            self.path = path;
            self.parent = None;
        }
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
            self.markdown = None;
        }
        self.markdown_available = false;
        self.clear_html();
        self.open_breadcrumb = None;
        self.page = Page::Error(message);
        self.markdown_preview = false;
        cx.notify();
    }
    /// Display an image supplied by the host, without performing file I/O.
    pub fn set_image(
        &mut self,
        path: String,
        parent: Option<String>,
        image: std::sync::Arc<gpui::Image>,
        cx: &mut Context<Self>,
    ) {
        self.set_media_page(path, parent, Page::Image(image), cx);
    }

    #[cfg(target_os = "macos")]
    pub fn set_photo(
        &mut self,
        path: String,
        parent: Option<String>,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        self.set_photo_source(
            path,
            parent,
            crate::apple::raster::Source::Bytes(bytes.into()),
            cx,
        );
    }

    #[cfg(target_os = "macos")]
    pub fn set_local_photo(
        &mut self,
        path: std::path::PathBuf,
        parent: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.set_photo_source(
            path.to_string_lossy().into_owned(),
            parent,
            crate::apple::raster::Source::Local(path),
            cx,
        );
    }

    #[cfg(target_os = "macos")]
    fn set_photo_source(
        &mut self,
        path: String,
        parent: Option<String>,
        source: crate::apple::raster::Source,
        cx: &mut Context<Self>,
    ) {
        let photo = cx.new(|cx| super::apple_preview::PhotoPreview::new(source, self.theme, cx));
        self.set_media_page(path, parent, Page::Photo(photo), cx);
    }

    #[cfg(target_os = "macos")]
    pub fn set_pdf(
        &mut self,
        path: String,
        parent: Option<String>,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        self.set_pdf_source(
            path,
            parent,
            crate::apple::raster::Source::Bytes(bytes.into()),
            cx,
        );
    }

    #[cfg(target_os = "macos")]
    pub fn set_local_pdf(
        &mut self,
        path: std::path::PathBuf,
        parent: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.set_pdf_source(
            path.to_string_lossy().into_owned(),
            parent,
            crate::apple::raster::Source::Local(path),
            cx,
        );
    }

    #[cfg(target_os = "macos")]
    fn set_pdf_source(
        &mut self,
        path: String,
        parent: Option<String>,
        source: crate::apple::raster::Source,
        cx: &mut Context<Self>,
    ) {
        let pdf = cx.new(|cx| super::apple_preview::PdfPreview::new(source, self.theme, cx));
        self.set_media_page(path, parent, Page::Pdf(pdf), cx);
    }

    pub fn set_fallback(
        &mut self,
        path: String,
        parent: Option<String>,
        mut fallback: super::FileFallback,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|cx| {
            fallback.set_theme(self.theme, cx);
            fallback
        });
        self.set_media_page(path, parent, Page::Fallback(view), cx);
    }

    fn set_media_page(
        &mut self,
        path: String,
        parent: Option<String>,
        page: Page,
        cx: &mut Context<Self>,
    ) {
        self.loading_path = None;
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
            self.markdown = None;
        }
        self.markdown_available = false;
        if parent.is_none() {
            self.navigation = None;
        }
        self.path = path;
        self.open_breadcrumb = None;
        self.parent = parent;
        self.markdown_preview = false;
        self.subscriptions.clear();
        self.clear_html();
        self.page = page;
        cx.notify();
    }
    /// Forward per-line hover notes (such as git blame) to the open file.
    pub fn set_line_annotations(
        &mut self,
        content: &str,
        lines: Vec<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| {
                editor.set_line_annotations(content, lines, cx)
            });
        }
    }

    /// Forward LSP diagnostics to the open code editor.
    pub fn set_diagnostics(
        &mut self,
        content: &str,
        items: Vec<super::CodeDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| editor.set_diagnostics(content, items, cx));
        }
    }

    /// Forward LSP semantic `documentHighlight` ranges to the open code editor.
    pub fn set_semantic_occurrences(
        &mut self,
        content: &str,
        selection: std::ops::Range<usize>,
        ranges: Vec<std::ops::Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| {
                editor.set_semantic_occurrences(content, selection, ranges, cx)
            });
        }
    }

    pub fn clear_semantic_occurrences(&mut self, cx: &mut Context<Self>) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| editor.clear_semantic_occurrences(cx));
        }
    }

    pub fn current_content(&self, cx: &gpui::App) -> SharedString {
        if let Page::File(Some(editor)) = &self.page {
            editor.read(cx).content().to_owned().into()
        } else {
            self.saved_content.clone().into()
        }
    }

    pub fn cursor_offset(&self, cx: &gpui::App) -> Option<usize> {
        if let Page::File(Some(editor)) = &self.page {
            Some(editor.read(cx).cursor_offset())
        } else {
            None
        }
    }

    pub fn selection_range(&self, cx: &gpui::App) -> Option<std::ops::Range<usize>> {
        if let Page::File(Some(editor)) = &self.page {
            Some(editor.read(cx).selection_range())
        } else {
            None
        }
    }

    pub fn insert_completion(&mut self, insert_text: &str, cx: &mut Context<Self>) -> bool {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| editor.insert_completion(insert_text, cx))
        } else {
            false
        }
    }

    pub fn set_file(
        &mut self,
        path: String,
        parent: Option<String>,
        language: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.set_file_mode(path, parent, language, text, false, cx);
    }

    pub fn set_file_mode(
        &mut self,
        path: String,
        parent: Option<String>,
        language: String,
        text: String,
        rendered: bool,
        cx: &mut Context<Self>,
    ) {
        self.loading_path = None;
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
        }
        self.open_breadcrumb = None;
        let language = crate::syntax::global()
            .language_for_path(&path)
            .unwrap_or_else(|| match Icon::for_file_name(&path) {
                Icon::Docker => "dockerfile".to_owned(),
                Icon::Makefile => "makefile".to_owned(),
                _ => language,
            });
        if parent.is_none() {
            self.navigation = None;
        }
        self.clear_html();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if matches!(Icon::for_language(&language), Icon::Html)
            || matches!(Icon::for_file_name(&path), Icon::Html)
        {
            self.html = Some(text.clone());
        }
        #[cfg(feature = "markdown")]
        {
            self.markdown_available =
                matches!(language.to_ascii_lowercase().as_str(), "md" | "markdown")
                    || std::path::Path::new(&path)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                        });
            self.markdown = None;
        }
        #[cfg(not(feature = "markdown"))]
        {
            self.markdown_available = false;
        }
        self.markdown_preview = false;
        self.saved_content = text;
        self.source_language = language;
        self.path = path;
        self.parent = parent;
        self.subscriptions.clear();
        self.page = Page::File(None);
        self.search_match = None;
        self.search.update(cx, |entry, cx| entry.set_value("", cx));
        self.set_rendered_preview(
            rendered && self.pending_line.is_none() && self.pending_search.is_none(),
            cx,
        );
        if let Some((start, end)) = self.pending_line.take() {
            if let Some(column) = self.pending_column.take() {
                self.restore_position(start, column, cx);
            } else {
                self.reveal_line_range(start, end, cx);
            }
        }
        if let Some((query, line)) = self.pending_search.take() {
            self.set_document_search(query, line, cx);
        }
    }

    fn ensure_source_editor(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::File(None)) {
            return;
        }
        let language = self.source_language.clone();
        let text = self.saved_content.clone();
        let editable = self.editable;
        let history_action = self.history_action;
        let reveal_in_project_action = self.reveal_in_project_action;
        let editor = cx.new(|cx| {
            let mut editor = CodeCard::new(cx, language, text)
                .read_only(!editable)
                .quote_context(true)
                .track_selected_line(true)
                .json_folding(true)
                .format_action(editable)
                .history_action(history_action || reveal_in_project_action)
                .show_header(false)
                .viewport()
                .soft_wrap(true)
                .theme(self.theme);
            editor.external_formatter = self.external_formatter;
            editor.symbol_handler = self.symbol_handler.clone();
            match &self.quote_label {
                Some(label) => editor.quote_label(label.clone()),
                None => editor,
            }
        });
        self.subscriptions.push(cx.subscribe(
            &editor,
            |this, editor, event: &CodeCardEvent, cx| match event {
                CodeCardEvent::FormatRequested if this.editable => {
                    cx.emit(FilePreviewEvent::FormatRequested {
                        path: this.path.clone(),
                        editor,
                    })
                }
                CodeCardEvent::QuoteRequested => this.quote(cx),
                CodeCardEvent::HistoryRequested if !this.path.is_empty() => {
                    if this.history_action {
                        cx.emit(FilePreviewEvent::HistoryRequested {
                            path: this.path.clone(),
                        });
                    }
                    if this.reveal_in_project_action {
                        cx.emit(FilePreviewEvent::RevealInProject {
                            path: this.path.clone(),
                        });
                    }
                }
                CodeCardEvent::Changed(_) if this.editable => cx.notify(),
                _ => {}
            },
        ));
        self.page = Page::File(Some(editor));
    }
    fn step_search(&mut self, previous: bool, cx: &mut Context<Self>) {
        let (Page::File(Some(editor)), Some((current, count))) = (&self.page, self.search_match)
        else {
            return;
        };
        let next = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        editor.update(cx, |editor, cx| editor.reveal_search_match(next, cx));
        self.search_match = Some((next, count));
        cx.notify();
    }

    /// Import a project text-search query, including when the file is still loading.
    pub fn set_document_search(
        &mut self,
        query: String,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.search_open = !query.is_empty();
        self.search
            .update(cx, |search, cx| search.set_value(query.clone(), cx));
        if self.loading_path.is_some() {
            self.pending_search = Some((query, line));
            return;
        }
        if matches!(self.page, Page::File(_)) {
            self.set_rendered_preview(false, cx);
        }
        if let Page::File(Some(editor)) = &self.page {
            self.search_match = editor.update(cx, |editor, cx| {
                editor.set_search_query(query, cx);
                let count = editor.search_match_count();
                let active = editor.reveal_search_at_line(line.unwrap_or(1), cx);
                active.map(|index| (index, count))
            });
        } else {
            self.pending_search = Some((query, line));
        }
        cx.notify();
    }

    /// Controls that a document host can place beside its file tabs.
    pub fn document_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .when(
                self.expanded && !self.markdown_preview && matches!(self.page, Page::File(_)),
                |row| {
                    if self.content_only {
                        row.child(
                            IconButton::new(Icon::Search, "搜索文件内容")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "file-preview-search-trigger".into())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.search_open = !this.search_open;
                                    if this.search_open {
                                        use gpui::Focusable;
                                        window.focus(&this.search.focus_handle(cx), cx);
                                    } else {
                                        window.blur();
                                    }
                                    cx.notify();
                                })),
                        )
                    } else {
                        row.child(self.search_controls(cx))
                    }
                },
            )
            .when(self.has_rendered_preview(), |row| {
                let entity = cx.entity();
                row.child(
                    SegmentedControl::new([SegmentOption::new("源码"), SegmentOption::new("预览")])
                        .selected(usize::from(self.markdown_preview))
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.set_rendered_preview(index == 1, cx);
                            });
                        })
                        .render(),
                )
            })
    }

    fn replace_current(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Page::File(Some(editor)) = &self.page else {
            return;
        };
        let replacement = self.replace.read(cx).value().to_owned();
        let replaced = editor.update(cx, |editor, cx| {
            let ok = editor.replace_active_search_match(&replacement, cx);
            let count = editor.search_match_count();
            let active = (count > 0).then_some((0, count));
            (ok, active)
        });
        if replaced.0 {
            self.search_match = replaced.1;
            cx.notify();
        }
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Page::File(Some(editor)) = &self.page else {
            return;
        };
        let replacement = self.replace.read(cx).value().to_owned();
        let count = editor.update(cx, |editor, cx| {
            editor.replace_all_search_matches(&replacement, cx)
        });
        if count > 0 {
            self.search_match = None;
            cx.notify();
        }
    }

    /// Open the in-file search bar (and optionally the replace row when editable).
    pub fn open_search_and_replace(
        &mut self,
        with_replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.markdown_preview || !matches!(self.page, Page::File(_)) {
            return;
        }
        self.search_open = true;
        if with_replace && self.editable {
            self.replace_open = true;
        }
        use gpui::Focusable;
        if with_replace && self.editable && !self.search.read(cx).value().is_empty() {
            window.focus(&self.replace.focus_handle(cx), cx);
        } else {
            window.focus(&self.search.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn search_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let status = self.search_match.map_or_else(
            || "无匹配".to_owned(),
            |(index, count)| format!("{} / {count}", index + 1),
        );
        div()
            .debug_selector(|| "file-preview-search".into())
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("file-preview-search-input")
                    .w(px(180.))
                    .h(px(28.))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && this.content_only {
                            this.search_open = false;
                            this.replace_open = false;
                            window.blur();
                            cx.stop_propagation();
                            cx.notify();
                        } else if event.keystroke.key == "enter" {
                            this.step_search(event.keystroke.modifiers.shift, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.search.clone()),
            )
            .when(!self.search.read(cx).value().is_empty(), |row| {
                row.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(status),
                )
            })
            .when(self.search_match.is_some(), |row| {
                row.children(
                    [
                        (Icon::ChevronUp, "上一个匹配", true),
                        (Icon::ChevronDown, "下一个匹配", false),
                    ]
                    .map(|(icon, label, previous)| {
                        IconButton::new(icon, label)
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.step_search(previous, cx)),
                            )
                    }),
                )
            })
            .when(self.editable, |row| {
                row.child(
                    div()
                        .id("file-preview-toggle-replace")
                        .px_2()
                        .py(px(3.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(if self.replace_open { p.accent } else { p.text_muted }))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.replace_open = !this.replace_open;
                            if this.replace_open {
                                use gpui::Focusable;
                                window.focus(&this.replace.focus_handle(cx), cx);
                            }
                            cx.notify();
                        }))
                        .child("替换"),
                )
            })
    }

    fn replace_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let has_match = self.search_match.is_some();
        div()
            .debug_selector(|| "file-preview-replace".into())
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("file-preview-replace-input")
                    .w(px(180.))
                    .h(px(28.))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && this.content_only {
                            this.search_open = false;
                            this.replace_open = false;
                            window.blur();
                            cx.stop_propagation();
                            cx.notify();
                        } else if event.keystroke.key == "enter" {
                            if event.keystroke.modifiers.control || event.keystroke.modifiers.platform
                            {
                                this.replace_all(cx);
                            } else {
                                this.replace_current(cx);
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.replace.clone()),
            )
            .child(
                div()
                    .id("file-preview-replace-one")
                    .px_2()
                    .py(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(if has_match { p.text } else { p.text_muted }))
                    .when(has_match, |btn| {
                        btn.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, _, cx| this.replace_current(cx)))
                    })
                    .child("替换"),
            )
            .child(
                div()
                    .id("file-preview-replace-all")
                    .px_2()
                    .py(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(if has_match { p.text } else { p.text_muted }))
                    .when(has_match, |btn| {
                        btn.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, _, cx| this.replace_all(cx)))
                    })
                    .child("全部替换"),
            )
    }
    fn quote(&self, cx: &mut Context<Self>) {
        if self.loading_path.is_some() {
            return;
        }
        if let Page::File(Some(editor)) = &self.page {
            if let Some(selection) = editor.read(cx).selected_excerpt() {
                cx.emit(FilePreviewEvent::QuoteRequested {
                    path: self.path.clone(),
                    selection,
                });
            } else if self.editable && !self.path.is_empty() {
                cx.emit(FilePreviewEvent::QuoteRequested {
                    path: self.path.clone(),
                    selection: CodeSelection {
                        text: String::new(),
                        start_line: 1,
                        end_line: 1,
                    },
                });
            }
        }
    }
    /// Select the rendered view when the current file supports it.
    pub fn set_rendered_preview(&mut self, preview: bool, cx: &mut Context<Self>) {
        if self.loading_path.is_some() {
            return;
        }
        self.markdown_preview = preview && self.has_rendered_preview();
        if self.markdown_preview {
            #[cfg(feature = "markdown")]
            if self.markdown_available && self.markdown.is_none() && self.markdown_task.is_none() {
                let source = self.saved_content.clone();
                self.markdown_task = Some(cx.spawn(async move |weak, cx| {
                    let parsed = cx
                        .background_executor()
                        .spawn(async move { super::document::PreparedFilePreview::parse(&source) })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(task) = this.markdown_task.take() {
                            task.detach();
                        }
                        let toc_style = this.toc_style;
                        let content_width = this.content_width;
                        let editor = cx.new(|cx| {
                            DocumentEditor::file_preview(cx, parsed)
                                .toc_style(toc_style)
                                .content_width(content_width)
                                .theme(this.theme)
                        });
                        let sub = cx.subscribe(
                            &editor,
                            |this, _, event: &super::document::DocumentEvent, cx| match event {
                                super::document::DocumentEvent::ContentWidthChanged(width) => {
                                    this.content_width = *width;
                                    cx.emit(FilePreviewEvent::ContentWidthChanged(*width));
                                }
                                super::document::DocumentEvent::TocStyleChanged(style) => {
                                    this.toc_style = *style;
                                    cx.emit(FilePreviewEvent::TocStyleChanged(*style));
                                }
                                _ => {}
                            },
                        );
                        this.subscriptions.push(sub);
                        this.markdown = Some(editor);
                        cx.notify();
                    });
                }));
            }
        } else {
            #[cfg(feature = "markdown")]
            {
                self.markdown_task = None;
            }
            self.ensure_source_editor(cx);
        }
        cx.notify();
    }
    pub fn navigation_position(&self, cx: &gpui::App) -> (usize, usize) {
        if let Some((line, _)) = self.pending_line {
            return (line, self.pending_column.unwrap_or(0));
        }
        match &self.page {
            Page::File(Some(editor)) => editor.read(cx).navigation_position(),
            _ => (1, 0),
        }
    }

    pub fn restore_position(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        if self.loading_path.is_some() || matches!(self.page, Page::Loading) {
            self.pending_line = Some((line, line));
            self.pending_column = Some(column);
        } else if matches!(self.page, Page::File(_)) {
            self.set_rendered_preview(false, cx);
            if let Page::File(Some(editor)) = &self.page {
                editor.update(cx, |editor, cx| editor.restore_position(line, column, cx));
            }
        }
    }

    pub fn reveal_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.reveal_line_range(line, line, cx);
    }

    pub fn reveal_line_range(
        &mut self,
        start_line: usize,
        end_line: usize,
        cx: &mut Context<Self>,
    ) {
        self.pending_column = None;
        let range = if start_line <= end_line {
            (start_line, end_line)
        } else {
            (end_line, start_line)
        };
        if self.loading_path.is_some() {
            self.pending_line = Some(range);
            return;
        }
        if matches!(self.page, Page::File(_)) {
            self.set_rendered_preview(false, cx);
        }
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| {
                editor.reveal_line_range(range.0, range.1, cx)
            });
            cx.notify();
        } else if matches!(self.page, Page::Loading) {
            self.pending_line = Some(range);
        }
    }

    /// Source snapshot and byte offset of a Go identifier under the pointer.
    pub fn go_source_at(
        &self,
        position: gpui::Point<gpui::Pixels>,
        cx: &gpui::App,
    ) -> Option<(String, SharedString, usize)> {
        let Page::File(Some(editor)) = &self.page else {
            return None;
        };
        if self.loading_path.is_some() {
            return None;
        }
        let (source, offset) = editor.read(cx).identifier_source_at(position)?;
        Some((self.path.clone(), source, offset))
    }

    /// Decorate a source range without changing the selection or search results.
    pub fn set_source_underline(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| editor.set_source_underline(range, cx));
        }
    }
    fn entry_git_visual(
        &self,
        entry: &FilePreviewEntry,
        sticky: bool,
    ) -> (bool, u32, Option<gpui::AnyElement>) {
        let p = self.theme.palette();
        let git_status = self.git_statuses.get(&entry.path).copied();
        let is_ignored = git_status == Some(TreeGitStatus::Ignored) || entry.name == ".git";
        let dimmed = if self.git_statuses.is_empty() {
            entry.name.starts_with('.') && entry.path != self.path
        } else {
            is_ignored && entry.path != self.path
        };
        let status_color = git_status.and_then(|status| status.color(self.theme));
        let text_color = status_color.unwrap_or_else(|| {
            if is_ignored || (!entry.directory && !entry.previewable) {
                p.text_muted
            } else {
                p.text
            }
        });
        let trailing = status_color.and_then(|color| {
            let path = entry.path.clone();
            if entry.directory {
                let mut dot = div()
                    .size(px(6.))
                    .rounded_full()
                    .flex_shrink_0()
                    .mr_1()
                    .bg(rgb(color));
                if !sticky && !path.is_empty() {
                    dot = dot.debug_selector(move || format!("preview-git-status:{path}"));
                }
                Some(dot.into_any_element())
            } else {
                let badge = git_status?.badge()?;
                let mut label = div()
                    .flex_shrink_0()
                    .pr_1()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(color))
                    .child(badge);
                if !sticky && !path.is_empty() {
                    label = label.debug_selector(move || format!("preview-git-status:{path}"));
                }
                Some(label.into_any_element())
            }
        });
        (dimmed, text_color, trailing)
    }

    fn directory_list(
        &self,
        entries: &[FilePreviewEntry],
        scroll: &gpui::ScrollHandle,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let mut list = div()
            .id("file-preview-directory")
            .h_full()
            .px(px(6.))
            .py_1()
            .overflow_y_scroll()
            .track_scroll(scroll);
        if entries.is_empty() {
            list = list.child(div().p_4().text_color(rgb(p.text_muted)).child("空目录"));
        }
        for entry in entries {
            let path = entry.path.clone();
            let (dimmed, text_color, trailing) = self.entry_git_visual(entry, false);
            list = list.child(
                div()
                    .id(SharedString::from(format!("preview-entry:{path}")))
                    .debug_selector(move || format!("preview-entry:{path}"))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .when(entry.path == self.path, |row| row.bg(rgb(p.accent_tint)))
                    .px_3()
                    .when(dimmed, |row| row.opacity(0.55))
                    .text_color(rgb(text_color))
                    .child(file_or_folder_icon(entry.directory, &entry.name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(entry.name.clone()),
                    )
                    .children(trailing)
                    .when(entry.directory || entry.previewable, |row| {
                        let path = entry.path.clone();
                        row.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(FilePreviewEvent::OpenRequested(path.clone()))
                            }))
                    }),
            );
        }
        list
    }

    pub fn navigation_path(&self) -> Option<&str> {
        let parent = std::path::Path::new(&self.path).parent()?.to_str()?;
        self.has_navigation_for(parent).then_some(parent)
    }

    pub fn has_navigation_for(&self, directory: &str) -> bool {
        self.navigation
            .as_ref()
            .is_some_and(|(root, _)| root == directory)
            || self
                .folders
                .get(directory)
                .is_some_and(|node| node.entries.is_some())
    }

    fn start_folder_animation(&mut self, path: String, opening: bool, cx: &mut Context<Self>) {
        const DURATION: std::time::Duration = std::time::Duration::from_millis(160);
        let generation = self
            .folder_animations
            .get(&path)
            .map_or(0, |(anim, _)| anim.generation)
            .wrapping_add(1);
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .folder_animations
                    .get(&key)
                    .is_some_and(|(anim, _)| anim.generation == generation)
                {
                    this.folder_animations.remove(&key);
                    cx.notify();
                }
            });
        });
        self.folder_animations.insert(
            path,
            (
                FolderFoldAnimation {
                    opening,
                    generation,
                },
                task,
            ),
        );
    }

    fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let opening = {
            let node = self.folders.entry(path.clone()).or_default();
            node.expanded = !node.expanded;
            if node.expanded && node.entries.is_none() {
                if let Some(entries) = Self::read_local_directory_entries(&path) {
                    node.entries = Some(entries);
                } else if node.loading.is_none() {
                    self.next_request += 1;
                    node.loading = Some(self.next_request);
                    node.error = None;
                    cx.emit(FilePreviewEvent::DirectoryRequested {
                        path: path.clone(),
                        request: self.next_request,
                    });
                }
            }
            node.expanded
        };
        self.start_folder_animation(path, opening, cx);
        cx.notify();
    }

    pub fn cancel_directory_requests(&mut self, cx: &mut Context<Self>) {
        for node in self.folders.values_mut() {
            if node.loading.take().is_some() {
                node.expanded = false;
            }
        }
        cx.notify();
    }

    pub fn set_directory_children(
        &mut self,
        path: String,
        request: u64,
        result: Result<(Vec<FilePreviewEntry>, bool), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self
            .folders
            .get_mut(&path)
            .filter(|node| node.loading == Some(request))
        else {
            return;
        };
        node.loading = None;
        match result {
            Ok((mut entries, truncated)) => {
                Self::append_truncation(&mut entries, truncated);
                node.entries = Some(entries);
                node.error = None;
            }
            Err(error) => node.error = Some(error),
        }
        cx.notify();
    }

    /// Returns currently expanded, non-loading subdirectories so background
    /// filesystem refreshes only re-read visible folders.
    pub fn expanded_directory_paths(&self) -> Vec<String> {
        self.folders
            .iter()
            .filter(|(_, node)| node.expanded && node.loading.is_none())
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Silently refreshes the root directory and any expanded subdirectories
    /// without resetting scroll position, showing a loading spinner, or
    /// collapsing open folders.
    pub fn apply_directory_refresh(
        &mut self,
        root_path: &str,
        mut root_entries: Vec<FilePreviewEntry>,
        root_truncated: bool,
        refreshed_folders: Vec<(String, Option<(Vec<FilePreviewEntry>, bool)>)>,
        cx: &mut Context<Self>,
    ) {
        if self.path != root_path {
            return;
        }
        Self::append_truncation(&mut root_entries, root_truncated);
        self.navigation = Some((root_path.to_owned(), root_entries.clone()));
        if matches!(self.page, Page::Directory(_)) {
            self.page = Page::Directory(root_entries);
        }
        for (dir_path, result) in refreshed_folders {
            match result {
                Some((mut entries, truncated)) => {
                    if let Some(node) = self.folders.get_mut(&dir_path)
                        && node.loading.is_none()
                    {
                        Self::append_truncation(&mut entries, truncated);
                        node.entries = Some(entries);
                        node.error = None;
                    }
                }
                None => {
                    self.folders.remove(&dir_path);
                }
            }
        }
        // Invalidate cached entries for collapsed folders so they reload fresh when next opened.
        for node in self.folders.values_mut() {
            if !node.expanded && node.loading.is_none() {
                node.entries = None;
            }
        }
        cx.notify();
    }

    fn append_truncation(entries: &mut Vec<FilePreviewEntry>, truncated: bool) {
        if truncated {
            entries.push(FilePreviewEntry {
                name: "仅显示前 1000 项".into(),
                path: String::new(),
                directory: false,
                previewable: false,
            });
        }
    }

    fn tree_rows(
        &self,
        entries: &[FilePreviewEntry],
        depth: usize,
        rows: &mut Vec<(FilePreviewEntry, usize)>,
    ) {
        let mut animated = Vec::new();
        self.tree_rows_animated(entries, depth, None, &mut animated);
        rows.extend(animated.into_iter().map(|(entry, depth, _)| (entry, depth)));
    }

    fn tree_rows_animated(
        &self,
        entries: &[FilePreviewEntry],
        depth: usize,
        active_anim: Option<FolderFoldAnimation>,
        rows: &mut Vec<(FilePreviewEntry, usize, Option<FolderFoldAnimation>)>,
    ) {
        if depth >= 64 {
            return;
        }
        for entry in entries {
            rows.push((entry.clone(), depth, active_anim));
            let closing = self
                .folder_animations
                .get(&entry.path)
                .is_some_and(|(anim, _)| !anim.opening);
            if let Some(node) = self
                .folders
                .get(&entry.path)
                .filter(|node| entry.directory && (node.expanded || closing))
            {
                let child_anim = self
                    .folder_animations
                    .get(&entry.path)
                    .map(|(anim, _)| *anim)
                    .or(active_anim);
                if let Some(entries) = &node.entries {
                    if entries.is_empty() {
                        rows.push((
                            FilePreviewEntry {
                                name: "空目录".into(),
                                path: String::new(),
                                directory: false,
                                previewable: false,
                            },
                            depth + 1,
                            child_anim,
                        ));
                    } else {
                        self.tree_rows_animated(entries, depth + 1, child_anim, rows);
                    }
                } else {
                    rows.push((
                        FilePreviewEntry {
                            name: node
                                .error
                                .as_ref()
                                .map(|error| format!("读取失败：{error}（收起后展开重试）"))
                                .unwrap_or_else(|| "正在读取…".into()),
                            path: String::new(),
                            directory: false,
                            previewable: false,
                        },
                        depth + 1,
                        child_anim,
                    ));
                }
            }
        }
    }

    fn sticky_tree_ancestors(
        rows: &[(FilePreviewEntry, usize)],
        scroll_top: f32,
    ) -> Vec<(FilePreviewEntry, usize)> {
        const ROW_HEIGHT: f32 = 26.;
        const MAX_STICKY_DEPTH: usize = 5;
        if scroll_top <= 0.5 || rows.is_empty() {
            return Vec::new();
        }
        let max_row = rows.len() - 1;
        let ancestors_at = |probe: usize| -> Vec<usize> {
            let mut chain = Vec::new();
            let mut needed_depth = rows[probe].1;
            for idx in (0..probe).rev() {
                if needed_depth == 0 {
                    break;
                }
                let (ref entry, depth) = rows[idx];
                if entry.directory && depth < needed_depth {
                    chain.push(idx);
                    needed_depth = depth;
                }
            }
            chain.reverse();
            if chain.len() > MAX_STICKY_DEPTH {
                chain.truncate(MAX_STICKY_DEPTH);
            }
            chain
        };
        let base_probe = ((scroll_top / ROW_HEIGHT).floor() as usize).min(max_row);
        let mut ancestors = ancestors_at(base_probe);
        while !ancestors.is_empty() {
            let probe = (((scroll_top + ancestors.len() as f32 * ROW_HEIGHT) / ROW_HEIGHT).floor()
                as usize)
                .min(max_row);
            let next = ancestors_at(probe);
            let prev_len = ancestors.len();
            ancestors.retain(|idx| next.contains(idx));
            if ancestors.len() == prev_len {
                break;
            }
        }
        ancestors
            .into_iter()
            .filter_map(|idx| rows.get(idx).cloned())
            .collect()
    }

    fn render_tree_row(
        &self,
        entry: FilePreviewEntry,
        depth: usize,
        expanded: bool,
        sticky: bool,
        row_anim: Option<FolderFoldAnimation>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = self.theme.palette();
        let path = entry.path.clone();
        let id_prefix = if sticky { "tree-sticky" } else { "tree-entry" };
        let anim_key = if entry.path.is_empty() {
            format!("{id_prefix}:{depth}:{}", entry.name)
        } else {
            format!("{id_prefix}:{}", entry.path)
        };

        let (dimmed, text_color, trailing) = self.entry_git_visual(&entry, sticky);
        let row = div()
            .id(SharedString::from(format!("{id_prefix}:{path}")))
            .debug_selector(move || {
                if sticky {
                    format!("preview-sticky-entry:{path}")
                } else {
                    format!("preview-entry:{path}")
                }
            })
            .h(px(26.))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .pl(px(8. + depth as f32 * 16.))
            .pr_2()
            .py_1()
            .rounded(px(6.))
            .when(entry.path == self.path, |row| row.bg(rgb(p.accent_tint)))
            .when(dimmed, |row| row.opacity(0.55))
            .when(
                entry.path != self.path
                    && (self.hovered_nav.as_deref() == Some(entry.path.as_str())
                        || self
                            .tree_menu
                            .as_ref()
                            .is_some_and(|menu| menu.path == entry.path))
                    && (entry.directory || entry.previewable || !entry.path.is_empty()),
                |row| row.bg(rgb(p.surface_subtle)),
            )
            .text_color(rgb(text_color))
            .child(
                div()
                    .w(px(14.))
                    .flex_shrink_0()
                    .when(entry.directory, |row| {
                        row.child(Icon::disclosure(12., expanded))
                    }),
            )
            .child(file_or_folder_icon(entry.directory, &entry.name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .children(trailing)
            .when(entry.directory || entry.previewable, |row| {
                let path = entry.path.clone();
                let hover_path = entry.path.clone();
                row.cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        let prev = this.hovered_nav.clone();
                        if *hovered {
                            this.hovered_nav = Some(hover_path.clone());
                        } else if this.hovered_nav.as_deref() == Some(hover_path.as_str()) {
                            this.hovered_nav = None;
                        }
                        if prev != this.hovered_nav {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if entry.directory {
                            this.toggle_folder(path.clone(), cx);
                        } else {
                            cx.emit(FilePreviewEvent::OpenRequested(path.clone()));
                        }
                    }))
            })
            .when(!entry.path.is_empty(), |row| {
                let right_path = entry.path.clone();
                let right_name = entry.name.clone();
                let is_directory = entry.directory;
                let is_previewable = entry.previewable;
                row.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        let state = TreeContextMenu {
                            path: right_path.clone(),
                            name: right_name.clone(),
                            directory: is_directory,
                            previewable: is_previewable,
                            window: window.window_handle().window_id(),
                            position: event.position,
                            focus,
                        };
                        let items = this.tree_menu_entries(&state, cx);
                        this.tree_menu =
                            (!super::open_context_popup(items, event.position, window, cx))
                                .then_some(state);
                        cx.notify();
                    }),
                )
            });
        if let Some(anim) = row_anim.filter(|_| !sticky) {
            use gpui::AnimationExt as _;
            return row
                .with_animation(
                    SharedString::from(format!(
                        "file-tree-row-{}-{}:{anim_key}",
                        if anim.opening { "enter" } else { "exit" },
                        anim.generation
                    )),
                    gpui::Animation::new(std::time::Duration::from_millis(160))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        let opacity = if anim.opening { t } else { 1. - t };
                        el.opacity(opacity)
                    },
                )
                .into_any_element();
        }
        row.into_any_element()
    }

    fn relative_tree_path(&self, path: &str) -> Option<String> {
        let (root, _) = self.navigation.as_ref()?;
        let relative = std::path::Path::new(path)
            .strip_prefix(std::path::Path::new(root))
            .ok()?
            .to_string_lossy()
            .into_owned();
        (!relative.is_empty() && relative != path).then_some(relative)
    }

    fn tree_menu_entries(
        &self,
        state: &TreeContextMenu,
        cx: &Context<Self>,
    ) -> Vec<super::PopupMenuEntry> {
        use super::{PopupMenuAction, PopupMenuEntry};

        let path = state.path.clone();
        let name = state.name.clone();
        let relative_path = self.relative_tree_path(&path);
        let expanded = state.directory && self.folders.get(&path).is_some_and(|node| node.expanded);
        let mut items = Vec::new();
        if state.directory {
            let toggle_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-toggle-dir",
                    if expanded {
                        "收起目录"
                    } else {
                        "展开目录"
                    },
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        this.toggle_folder(toggle_path.clone(), cx);
                    },
                )
                .into(),
            );
        } else if state.previewable {
            let open_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-open-file",
                    "打开文件",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::OpenRequested(open_path.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.reveal_in_project_action {
            let reveal_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal-in-project",
                    "转到项目",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::RevealInProject {
                            path: reveal_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.history_action {
            let history_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-file-history",
                    "查看文件改动历史",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::HistoryRequested {
                            path: history_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let copy_path = path.clone();
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-path",
                if state.directory {
                    "复制目录路径"
                } else {
                    "复制文件路径"
                },
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if let Some(rel) = relative_path {
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-copy-relative",
                    "复制相对路径",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(rel.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-name",
                "复制名称",
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(name.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if !path.starts_with("ssh://") {
            items.push(PopupMenuEntry::Separator);
            let reveal_label = if cfg!(target_os = "macos") {
                "在访达中显示"
            } else {
                "在文件管理器中显示"
            };
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal",
                    reveal_label,
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        #[cfg(target_os = "macos")]
                        let _ = std::process::Command::new("open")
                            .arg("-R")
                            .arg(&path)
                            .spawn();
                        #[cfg(target_os = "windows")]
                        let _ = std::process::Command::new("explorer")
                            .arg(format!("/select,{path}"))
                            .spawn();
                        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                        if let Some(parent) = std::path::Path::new(&path).parent() {
                            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                        }
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        items
    }

    fn tree_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.tree_menu.as_ref()?;
        if state.window != window.window_handle().window_id() {
            return None;
        }
        let menu =
            context_menu_surface_with_preferences("file-preview-tree-menu", self.theme, 212., cx)
                .debug_selector(|| "file-preview-tree-menu".into())
                .track_focus(&state.focus)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tree_menu = None;
                    cx.notify();
                }))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.tree_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .children(
                    self.tree_menu_entries(state, cx)
                        .into_iter()
                        .map(|entry| entry.render(self.theme)),
                );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(40)
            .into_any_element(),
        )
    }

    fn navigation_tree(
        &self,
        entries: &[FilePreviewEntry],
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let mut rows = Vec::new();
        self.tree_rows_animated(entries, 0, None, &mut rows);
        if rows.is_empty() {
            return div()
                .id("file-preview-tree")
                .h_full()
                .child(div().p_4().child("空目录"));
        }
        let plain_rows = rows
            .iter()
            .map(|(entry, depth, _)| (entry.clone(), *depth))
            .collect::<Vec<_>>();
        let base = &self.navigation_scroll.0.borrow().base_handle;
        let max_y = f32::from(base.max_offset().y).max(0.0);
        let scroll_top = (-f32::from(base.offset().y)).clamp(0.0, max_y);
        let sticky_rows = Self::sticky_tree_ancestors(&plain_rows, scroll_top);
        let rows = std::rc::Rc::new(rows);
        let count = rows.len();
        div()
            .id("file-preview-tree")
            .relative()
            .h_full()
            .min_h_0()
            .px(px(6.))
            .py_1()
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                gpui::uniform_list(
                    "file-preview-tree-rows",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| {
                                let (entry, depth, row_anim) = rows[index].clone();
                                let expanded = this
                                    .folders
                                    .get(&entry.path)
                                    .is_some_and(|node| node.expanded);
                                this.render_tree_row(entry, depth, expanded, false, row_anim, cx)
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h_full()
                .w_full()
                .track_scroll(&self.navigation_scroll),
            )
            .when(!sticky_rows.is_empty(), |tree| {
                let sticky_items = sticky_rows
                    .into_iter()
                    .map(|(entry, depth)| {
                        let expanded = self
                            .folders
                            .get(&entry.path)
                            .is_some_and(|node| node.expanded);
                        self.render_tree_row(entry, depth, expanded, true, None, cx)
                    })
                    .collect::<Vec<_>>();
                tree.child(
                    div()
                        .debug_selector(|| "file-preview-tree-sticky".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .px(px(6.))
                        .bg(rgb(p.panel))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .shadow_sm()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .children(sticky_items),
                )
            })
    }

    /// Retain the folder independently of the currently previewed file.
    pub fn set_navigation(
        &mut self,
        path: String,
        mut entries: Vec<FilePreviewEntry>,
        truncated: bool,
        cx: &mut Context<Self>,
    ) {
        Self::append_truncation(&mut entries, truncated);
        if let Some((root, _)) = &self.navigation {
            if root != &path && std::path::Path::new(&path).starts_with(root) {
                let node = self.folders.entry(path).or_default();
                node.entries = Some(entries);
                node.expanded = true;
                cx.notify();
                return;
            }
            if root != &path {
                self.folders.clear();
                self.navigation_scroll = Default::default();
            }
        } else {
            self.folders.clear();
            self.navigation_scroll = Default::default();
        }
        self.navigation = Some((path, entries));
        cx.notify();
    }

    pub fn set_directory(
        &mut self,
        path: String,
        parent: Option<String>,
        entries: Vec<FilePreviewEntry>,
        cx: &mut Context<Self>,
    ) {
        self.loading_path = None;
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
            self.markdown = None;
        }
        self.markdown_available = false;
        self.set_navigation(path.clone(), entries.clone(), false, cx);
        self.path = path;
        self.open_breadcrumb = None;
        self.parent = parent;
        self.clear_html();
        self.page = Page::Directory(entries);
        self.markdown_preview = false;
        self.subscriptions.clear();
        self.scroll = Default::default();
        cx.notify();
    }

    fn read_local_directory_entries(dir_path: &str) -> Option<Vec<FilePreviewEntry>> {
        let p = std::path::Path::new(dir_path);
        if !p.is_dir() {
            return None;
        }
        let read_dir = std::fs::read_dir(p).ok()?;
        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if name == ".DS_Store" || name == ".git" {
                continue;
            }
            let item_path = item.path();
            let is_dir = item_path.is_dir();
            entries.push(FilePreviewEntry {
                name,
                path: item_path.to_string_lossy().into_owned(),
                directory: is_dir,
                previewable: true,
            });
        }
        entries.sort_by(|a, b| match (a.directory, b.directory) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });
        Some(entries)
    }

    fn request_directory_if_needed(&mut self, dir_path: &str, cx: &mut Context<Self>) {
        if self
            .navigation
            .as_ref()
            .is_some_and(|(root, _)| root == dir_path)
        {
            return;
        }
        let node = self.folders.entry(dir_path.to_owned()).or_default();
        if node.entries.is_some() {
            return;
        }
        if let Some(entries) = Self::read_local_directory_entries(dir_path) {
            node.entries = Some(entries);
            return;
        }
        if node.loading.is_none() {
            self.next_request += 1;
            node.loading = Some(self.next_request);
            node.error = None;
            cx.emit(FilePreviewEvent::DirectoryRequested {
                path: dir_path.to_owned(),
                request: self.next_request,
            });
        }
    }

    fn breadcrumb_dropdown(
        &self,
        idx: usize,
        seg: &BreadcrumbSegment,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme.palette();
        let folder_name = std::path::Path::new(&seg.dir_path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if seg.dir_path.is_empty() || seg.dir_path == "/" {
                    "根目录".to_owned()
                } else {
                    seg.name.clone()
                }
            });

        let dir_path_clone = seg.dir_path.clone();
        let header = div()
            .id("breadcrumb-dropdown-header")
            .debug_selector(|| "breadcrumb-dropdown-header".into())
            .flex()
            .items_center()
            .gap_2()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .cursor_pointer()
            .hover(|el| el.bg(rgb(p.workspace)))
            .child(Icon::Folder.render(13.).text_color(rgb(p.text_muted)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .child(folder_name),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_breadcrumb = None;
                cx.emit(FilePreviewEvent::OpenRequested(dir_path_clone.clone()));
            }));

        let cached_entries = if let Some((root, entries)) = &self.navigation {
            if root == &seg.dir_path {
                Some(entries.clone())
            } else {
                None
            }
        } else {
            None
        };

        let node = self.folders.get(&seg.dir_path);
        let entries = cached_entries
            .or_else(|| node.and_then(|n| n.entries.clone()))
            .or_else(|| Self::read_local_directory_entries(&seg.dir_path));

        let is_loading = node.is_some_and(|n| n.loading.is_some()) && entries.is_none();
        let error_msg = node.and_then(|n| n.error.clone());

        let body: gpui::AnyElement = if is_loading {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(Icon::Spinner.render(12.).text_color(rgb(p.text_muted)))
                .child("正在加载…")
                .into_any_element()
        } else if let Some(err) = error_msg {
            div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(0xef4444))
                .child(err)
                .into_any_element()
        } else if let Some(entries) = entries {
            if entries.is_empty() {
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("空目录")
                    .into_any_element()
            } else {
                let mut rows = Vec::new();
                self.tree_rows(&entries, 0, &mut rows);

                let current_path = self.path.clone();
                let mut list = div()
                    .id(SharedString::from(format!("breadcrumb-entries-list-{idx}")))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .max_h(px(260.))
                    .overflow_y_scroll();

                for (entry, depth) in rows {
                    let entry_path = entry.path.clone();
                    let is_active = !entry.path.is_empty() && entry.path == current_path;
                    let is_placeholder = entry.path.is_empty();

                    let is_folder_expanded = if entry.directory {
                        self.folders.get(&entry.path).is_some_and(|n| n.expanded)
                    } else {
                        false
                    };

                    let icon = if entry.directory {
                        if is_folder_expanded {
                            Icon::FolderOpen
                                .render(13.)
                                .text_color(rgb(p.text_muted))
                                .into_any_element()
                        } else {
                            Icon::Folder
                                .render(13.)
                                .text_color(rgb(p.text_muted))
                                .into_any_element()
                        }
                    } else if is_placeholder {
                        div().w(px(13.)).into_any_element()
                    } else {
                        let file_icon = Icon::for_file_name(&entry.name);
                        let icon_color = Icon::color_for_file_name(&entry.name);
                        let svg = file_icon.render(13.);
                        if let Some(c) = icon_color {
                            svg.text_color(rgb(c))
                        } else {
                            svg.text_color(rgb(p.text))
                        }
                        .into_any_element()
                    };

                    let entry_click_path = entry.path.clone();
                    let is_dir = entry.directory;

                    let mut entry_row = div()
                        .id(SharedString::from(format!(
                            "breadcrumb-entry-{}-{}",
                            depth,
                            if entry.path.is_empty() {
                                &entry.name
                            } else {
                                &entry.path
                            }
                        )))
                        .debug_selector(move || format!("breadcrumb-entry:{}", entry_path))
                        .relative()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl(px(8. + depth as f32 * 16.))
                        .pr(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .when(
                            is_active || (is_dir && is_folder_expanded && depth == 0),
                            |el| el.bg(rgb(p.surface_subtle)),
                        )
                        .hover(|el| el.bg(rgb(p.surface_subtle)))
                        .when(!is_placeholder, |el| el.cursor_pointer());

                    for d in 1..=depth {
                        entry_row = entry_row.child(
                            div()
                                .absolute()
                                .left(px(8. + (d - 1) as f32 * 16. + 6.))
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(rgb(p.border)),
                        );
                    }

                    entry_row = entry_row.child(icon).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(if is_active {
                                rgb(p.accent)
                            } else if is_placeholder {
                                rgb(p.text_muted)
                            } else {
                                rgb(p.text)
                            })
                            .child(entry.name),
                    );

                    if is_dir {
                        entry_row = entry_row.on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_folder(entry_click_path.clone(), cx);
                        }));
                    } else if !is_placeholder {
                        entry_row = entry_row.on_click(cx.listener(move |this, _, _, cx| {
                            this.open_breadcrumb = None;
                            cx.emit(FilePreviewEvent::OpenRequested(entry_click_path.clone()));
                        }));
                    }

                    list = list.child(entry_row);
                }
                list.into_any_element()
            }
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(Icon::Spinner.render(12.).text_color(rgb(p.text_muted)))
                .child("正在加载…")
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(header)
            .child(div().h(px(1.)).bg(rgb(p.border)).my(px(2.)))
            .child(body)
    }

    fn breadcrumb_ellipsis_dropdown(
        &self,
        hidden_segments: &[BreadcrumbSegment],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = self.theme.palette();
        let weak = cx.entity().downgrade();

        let mut list = div()
            .id("breadcrumb-ellipsis-list")
            .flex()
            .flex_col()
            .gap(px(1.))
            .w_full()
            .max_h(px(280.))
            .overflow_y_scroll()
            .child(
                div()
                    .px_2()
                    .py(px(3.))
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(p.text_muted))
                    .child("上层路径"),
            )
            .child(div().h(px(1.)).bg(rgb(p.border)).my(px(2.)));

        for seg in hidden_segments {
            let seg_clone = seg.clone();
            let weak_click = weak.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "breadcrumb-ellipsis-item-{}",
                        seg.name
                    )))
                    .debug_selector(move || format!("breadcrumb-ellipsis-item:{}", seg_clone.name))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .hover(|el| el.bg(rgb(p.surface_subtle)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.text_muted))
                            .child(Icon::Folder.render(13.)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(seg.name.clone()))
                    .on_click({
                        let seg_dir_path = seg.dir_path.clone();
                        move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = weak_click.update(cx, |this, cx| {
                                this.open_breadcrumb = None;
                                cx.emit(FilePreviewEvent::OpenRequested(seg_dir_path.clone()));
                            });
                        }
                    }),
            );
        }

        list.into_any_element()
    }

    fn render_breadcrumbs(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let is_leaf_file = match &self.page {
            Page::Directory(_) => false,
            Page::File(_) | Page::Image(_) => true,
            #[cfg(target_os = "macos")]
            Page::Photo(_) | Page::Pdf(_) => true,
            _ => !std::path::Path::new(&self.path).is_dir(),
        };

        let path = self.loading_path.as_deref().unwrap_or(&self.path);
        let segments = split_breadcrumbs(path, is_leaf_file);
        let p = self.theme.palette();

        let available_width =
            self.breadcrumb_width
                .unwrap_or(if self.expanded { 1200.0 } else { 260.0 });
        let start_idx = calculate_visible_breadcrumb_start(&segments, available_width);

        let weak = cx.entity().downgrade();
        let scroll_handle = self.breadcrumb_scroll.clone();

        let mut row = div()
            .on_children_prepainted(move |_, _, cx| {
                let width = f32::from(scroll_handle.bounds().size.width);
                if width > 0.0 {
                    let _ = weak.update(cx, |this, cx| {
                        if this
                            .breadcrumb_width
                            .map_or(true, |w| (w - width).abs() >= 8.0)
                        {
                            this.breadcrumb_width = Some(width);
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    });
                }
            })
            .id("breadcrumb-segments-bar")
            .track_scroll(&self.breadcrumb_scroll)
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .overflow_x_hidden();

        if start_idx > 0 {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::ChevronRight.render(10.)),
            );

            let is_ellipsis_open = self.open_breadcrumb == Some(ELLIPSIS_BREADCRUMB_INDEX);
            let ellipsis_trigger = div()
                .id("breadcrumb-seg-ellipsis")
                .debug_selector(|| "breadcrumb-seg:ellipsis".into())
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(5.))
                .py(px(2.))
                .rounded(px(4.))
                .text_size(px(12.))
                .text_color(if is_ellipsis_open {
                    rgb(p.accent)
                } else {
                    rgb(p.text_muted)
                })
                .hover(|el| el.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .child("…");

            let weak_ell = cx.entity().downgrade();
            let ellipsis_content = if is_ellipsis_open {
                let hidden_segments = segments[0..start_idx].to_vec();
                self.breadcrumb_ellipsis_dropdown(&hidden_segments, cx)
            } else {
                div().into_any_element()
            };
            let ellipsis_popover = Popover::new(
                "breadcrumb-popover-ellipsis",
                ellipsis_trigger,
                ellipsis_content,
            )
            .open(is_ellipsis_open)
            .align_left()
            .width(220.)
            .trigger_height(24.)
            .gap(4.)
            .padding(6.)
            .theme(self.theme)
            .on_open_change(move |open, _window, cx| {
                let _ = weak_ell.update(cx, |this, cx| {
                    if open {
                        this.open_breadcrumb = Some(ELLIPSIS_BREADCRUMB_INDEX);
                    } else if this.open_breadcrumb == Some(ELLIPSIS_BREADCRUMB_INDEX) {
                        this.open_breadcrumb = None;
                    }
                    cx.notify();
                });
            });

            row = row.child(ellipsis_popover);
        }

        for idx in start_idx..segments.len() {
            let seg = &segments[idx];
            let is_last = idx == segments.len() - 1;
            row = row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::ChevronRight.render(10.)),
            );

            let is_open = self.open_breadcrumb == Some(idx);
            let seg_clone = seg.clone();
            let seg_dir_path = seg.dir_path.clone();

            let trigger_btn = div()
                .id(SharedString::from(format!("breadcrumb-seg-{idx}")))
                .debug_selector(move || format!("breadcrumb-seg:{}", seg_clone.name))
                .cursor_pointer()
                .when(!is_last, |el| el.flex_shrink_0())
                .when(is_last, |el| el.flex_shrink_1().min_w_0())
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .py(px(2.))
                .rounded(px(4.))
                .text_size(px(12.))
                .text_color(if is_open { rgb(p.accent) } else { rgb(p.text) })
                .hover(|el| el.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .when(seg.is_file, |el| {
                    let file_icon = Icon::for_file_name(&seg.name);
                    let icon_color = Icon::color_for_file_name(&seg.name);
                    let svg = file_icon.render(13.);
                    let svg = if let Some(color) = icon_color {
                        svg.text_color(rgb(color))
                    } else {
                        svg.text_color(rgb(p.text))
                    };
                    el.child(svg)
                })
                .child(
                    div()
                        .when(!is_last, |el| el.whitespace_nowrap())
                        .when(is_last, |el| el.min_w_0().truncate())
                        .child(seg.name.clone()),
                );

            let weak = cx.entity().downgrade();
            let dropdown_content = if is_open {
                self.breadcrumb_dropdown(idx, seg, cx).into_any_element()
            } else {
                div().into_any_element()
            };
            let popover = Popover::new(
                SharedString::from(format!("breadcrumb-popover-{idx}")),
                trigger_btn,
                dropdown_content,
            )
            .open(is_open)
            .align_left()
            .width(240.)
            .trigger_height(24.)
            .gap(4.)
            .padding(6.)
            .theme(self.theme)
            .on_open_change(move |open, _window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if open {
                        this.open_breadcrumb = Some(idx);
                        this.request_directory_if_needed(&seg_dir_path, cx);
                    } else if this.open_breadcrumb == Some(idx) {
                        this.open_breadcrumb = None;
                    }
                    cx.notify();
                });
            });

            row = row.child(popover);
        }

        row
    }
}
impl Render for FilePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            if self.markdown_preview
                && self.browser.is_none()
                && let Some(html) = &self.html
            {
                self.browser = Some(super::WebView::interactive_html_entity(html, window, cx));
            }
            self.set_active(true, cx);
        }
        let _ = window;
        let p = self.theme.palette();
        let mut body = div().flex_1().min_h_0().min_w_0().w_full();
        body = match &self.page {
            #[cfg(target_os = "macos")]
            Page::Photo(view) => body.flex().child(view.clone()),
            #[cfg(target_os = "macos")]
            Page::Pdf(view) => body.flex().child(view.clone()),
            Page::Image(image) => body.flex().p_4().child(
                gpui::img(image.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            ),
            #[cfg(feature = "markdown")]
            Page::File(_) if self.markdown_preview && self.markdown.is_some() => {
                body.flex().child(self.markdown.as_ref().unwrap().clone())
            }
            Page::File(Some(editor)) if !self.markdown_preview || !self.markdown_available => {
                body.flex().child(editor.clone())
            }
            Page::Loading | Page::File(_) => body.child(
                div()
                    .p_4()
                    .debug_selector(|| "file-preview-loading-skeleton".into())
                    .child(
                        Skeleton::new("file-preview-loading")
                            .lines(12)
                            .height(12.)
                            .gap(14.)
                            .theme(self.theme),
                    ),
            ),
            Page::Fallback(view) => body.flex().child(view.clone()),
            Page::Error(message) => body.child(
                div()
                    .p_4()
                    .text_color(rgb(p.text_muted))
                    .child(message.clone()),
            ),
            Page::Directory(entries) => {
                let list = if self.expanded {
                    self.navigation_tree(entries, cx)
                } else {
                    self.directory_list(entries, &self.scroll, cx)
                };
                body.child(list)
            }
        };
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.markdown_preview
            && let Some(browser) = &self.browser
        {
            body = match browser {
                Ok(browser) => div().flex_1().min_h_0().min_w_0().child(browser.clone()),
                Err(error) => div()
                    .flex_1()
                    .p_4()
                    .child(format!("HTML 预览失败：{error}")),
            };
        }
        if self.loading_path.is_some() {
            body = body.relative().child(div().absolute().inset_0().occlude());
        }
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .when(!self.content_only, |root| {
                root.child(
                    div()
                        .debug_selector(|| "file-preview-header".into())
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .when(!self.standalone, |row| {
                            row.child(self.render_breadcrumbs(cx))
                        })
                        .when(self.standalone, |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_size(px(12.))
                                    .child(if matches!(self.page, Page::Directory(_)) {
                                        "项目文件".to_owned()
                                    } else {
                                        let path =
                                            self.loading_path.as_deref().unwrap_or(&self.path);
                                        std::path::Path::new(path)
                                            .file_name()
                                            .map(|name| name.to_string_lossy().into_owned())
                                            .unwrap_or_default()
                                    }),
                            )
                        })
                        .children(self.header_accessory.clone())
                        .child(self.document_controls(cx))
                        .when(!self.standalone, |row| {
                            row.child(
                                IconButton::new(
                                    if self.expanded {
                                        Icon::Collapse
                                    } else {
                                        Icon::Expand
                                    },
                                    if self.expanded {
                                        "恢复侧栏预览"
                                    } else {
                                        "展开预览"
                                    },
                                )
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "file-preview-expand".into())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        cx.emit(FilePreviewEvent::ExpandedChanged(!this.expanded));
                                    },
                                )),
                            )
                        })
                        .when(!self.standalone, |row| {
                            row.child(
                                IconButton::new(Icon::Close, "关闭预览")
                                    .plain()
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(FilePreviewEvent::CloseRequested)
                                    })),
                            )
                        }),
                )
            })
            .child({
                let mut content = div().flex_1().min_h_0().min_w_0().flex();
                if self.expanded && !self.content_only && !matches!(self.page, Page::Directory(_)) {
                    if let Some((path, entries)) = &self.navigation {
                        content = content.child(
                            div()
                                .id("file-preview-navigation")
                                .debug_selector(|| "file-preview-navigation".into())
                                .w(px(260.))
                                .max_w(gpui::relative(0.4))
                                .h_full()
                                .flex_shrink_0()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .border_r_1()
                                .border_color(rgb(p.border))
                                .child(div().px_4().py_2().text_size(px(12.)).truncate().child(
                                    if self.standalone {
                                        "项目文件".to_owned()
                                    } else {
                                        display_path(path)
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .child(self.navigation_tree(entries, cx)),
                                ),
                        );
                    }
                }
                content.child(
                    div()
                        .flex_1()
                        .w(px(0.))
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .child(body),
                )
            })
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let primary =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                if this.editable
                    && primary
                    && event.keystroke.key.eq_ignore_ascii_case("s")
                {
                    this.request_save(cx);
                    cx.stop_propagation();
                } else if primary
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.alt
                    && event.keystroke.key.eq_ignore_ascii_case("f")
                {
                    this.open_search_and_replace(false, window, cx);
                    cx.stop_propagation();
                } else if this.editable
                    && primary
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.alt
                    && event.keystroke.key.eq_ignore_ascii_case("h")
                {
                    this.open_search_and_replace(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .children(self.tree_context_menu(window, cx))
            .when(
                self.content_only
                    && self.search_open
                    && !self.markdown_preview
                    && matches!(self.page, Page::File(_)),
                |root| {
                    root.child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .right(px(12.))
                            .debug_selector(|| "file-preview-search-capsule".into())
                            .occlude()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_3()
                            .py_1()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.panel))
                            .shadow_md()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(self.search_controls(cx))
                                    .child(
                                        IconButton::new(Icon::Close, "关闭搜索")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.search_open = false;
                                                this.replace_open = false;
                                                window.blur();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when(self.editable && self.replace_open, |capsule| {
                                capsule.child(self.replace_controls(cx))
                            }),
                    )
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Focusable;
    use std::{cell::RefCell, rc::Rc};
    #[gpui::test]
    fn large_directory_builds_only_visible_rows(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        view.update(window, |view, cx| {
            view.set_expanded(true, cx);
            view.set_directory(
                "/project".into(),
                None,
                (0..1000)
                    .map(|index| FilePreviewEntry {
                        name: format!("file-{index}.rs"),
                        path: format!("/project/file-{index}.rs"),
                        directory: false,
                        previewable: true,
                    })
                    .collect(),
                cx,
            );
        });
        assert!(
            window
                .debug_bounds("preview-entry:/project/file-0.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-entry:/project/file-999.rs")
                .is_none()
        );
    }

    #[gpui::test]
    fn project_query_survives_async_file_loading(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        view.update(window, |view, cx| {
            view.set_content_only(true, cx);
            view.set_loading("main.rs".into(), cx);
            view.set_document_search("测试".into(), Some(2), cx);
            view.set_file(
                "main.rs".into(),
                None,
                "rust".into(),
                "// header\n// 测试\n".into(),
                cx,
            );
        });
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert_eq!(view.search.read(cx).value(), "测试");
            assert!(view.search_open);
            let Page::File(Some(editor)) = &view.page else {
                panic!("file expected")
            };
            assert_eq!(editor.read(cx).search_query(), "测试");
            assert_eq!(view.search_match, Some((0, 1)));
        });
    }

    struct SearchHost(Entity<FilePreview>);
    impl Render for SearchHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let controls = self.0.update(cx, |view, cx| view.document_controls(cx));
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(controls)
                .child(div().flex_1().min_h_0().child(self.0.clone()))
        }
    }

    #[gpui::test]
    fn document_search_opens_focused_capsule_and_escape_closes_it(cx: &mut gpui::TestAppContext) {
        let (_host, window) = cx.add_window_view(|_, cx| {
            SearchHost(cx.new(|cx| {
                let mut view = FilePreview::new(cx);
                view.set_content_only(true, cx);
                view.set_expanded(true, cx);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                view
            }))
        });
        assert!(window.debug_bounds("file-preview-search-capsule").is_none());
        let trigger = window.debug_bounds("file-preview-search-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("file-preview-search-capsule").is_some());
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("file-preview-search-capsule").is_none());
    }

    #[gpui::test]
    fn hosted_document_omits_header_and_sidebar_keeps_it(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        assert!(window.debug_bounds("file-preview-header").is_some());
        view.update(window, |view, cx| {
            view.set_standalone(true, cx);
            view.set_content_only(true, cx);
        });
        assert!(window.debug_bounds("file-preview-header").is_none());
        view.update(window, |view, cx| view.set_content_only(false, cx));
        assert!(window.debug_bounds("file-preview-header").is_some());
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    #[gpui::test]
    fn html_preview_is_available_without_creating_native_view_until_selected(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file(
                    "/project/index.HTML".into(),
                    None,
                    "text".into(),
                    "<h1>Hello</h1>".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert_eq!(view.html.as_deref(), Some("<h1>Hello</h1>"));
                assert!(view.browser.is_none());
                assert!(!view.markdown_preview);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                assert!(!view.has_rendered_preview());
                assert!(view.html.is_none());
            });
        });
    }
    #[gpui::test]
    fn tree_reuses_children_retries_errors_and_ignores_cancelled_requests(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_directory(
                    "/project".into(),
                    None,
                    vec![FilePreviewEntry {
                        name: "src".into(),
                        path: "/project/src".into(),
                        directory: true,
                        previewable: true,
                    }],
                    cx,
                );
                view.toggle_folder("/project/src".into(), cx);
                let first = view.next_request;
                view.set_directory_children(
                    "/project/src".into(),
                    first + 1,
                    Ok((vec![], false)),
                    cx,
                );
                assert!(view.folders["/project/src"].entries.is_none());
                view.set_directory_children(
                    "/project/src".into(),
                    first,
                    Err("读取失败".into()),
                    cx,
                );
                assert!(view.folders["/project/src"].error.is_some());
                view.toggle_folder("/project/src".into(), cx);
                view.toggle_folder("/project/src".into(), cx);
                let second = view.next_request;
                assert!(second > first);
                view.cancel_directory_requests(cx);
                view.set_directory_children("/project/src".into(), second, Ok((vec![], false)), cx);
                assert!(view.folders["/project/src"].entries.is_none());
                view.toggle_folder("/project/src".into(), cx);
                let third = view.next_request;
                view.set_directory_children("/project/src".into(), third, Ok((vec![], false)), cx);
                assert!(view.folders["/project/src"].entries.is_some());
                view.toggle_folder("/project/src".into(), cx);
                view.toggle_folder("/project/src".into(), cx);
                assert_eq!(
                    view.next_request, third,
                    "cached children must not request another read"
                );
            });
        });
    }

    #[gpui::test]
    fn expand_button_requests_host_layout_changes(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let received = requests.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, view, event: &FilePreviewEvent, cx| {
                if let FilePreviewEvent::ExpandedChanged(expanded) = event {
                    received.borrow_mut().push(*expanded);
                    view.update(cx, |view, cx| view.set_expanded(*expanded, cx));
                }
            })
            .detach();
        });
        for _ in 0..2 {
            window.run_until_parked();
            let button = window.debug_bounds("file-preview-expand").unwrap();
            window.simulate_click(button.center(), Default::default());
        }
        window.run_until_parked();
        assert_eq!(*requests.borrow(), vec![true, false]);
    }
    #[gpui::test]
    fn expanded_source_search_steps_through_matches_and_resets_for_a_new_file(
        cx: &mut gpui::TestAppContext,
    ) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                "main.go".into(),
                None,
                "go".into(),
                "needle\nNeedle".into(),
                cx,
            );
            preview
        });
        assert!(window.debug_bounds("file-preview-search").is_none());
        let entry = view.update(window, |view, cx| {
            view.set_expanded(true, cx);
            view.search.clone()
        });
        assert!(window.debug_bounds("file-preview-search").is_some());
        window.update(|window, cx| window.focus(&entry.focus_handle(cx), cx));
        entry.update(window, |entry, cx| entry.set_value("needle", cx));
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((0, 2))
        );
        window.simulate_keystrokes("enter");
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((1, 2))
        );
        window.simulate_keystrokes("shift-enter");
        assert_eq!(
            view.read_with(window, |view, _| view.search_match),
            Some((0, 2))
        );
        view.update(window, |view, cx| {
            view.set_file("other.go".into(), None, "go".into(), "needle".into(), cx);
            assert!(view.search.read(cx).value().is_empty());
            assert!(view.search_match.is_none());
        });
    }

    #[gpui::test]
    fn loading_keeps_the_old_body_and_applies_queued_line_to_the_new_file(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file("first.txt".into(), None, "text".into(), "first".into(), cx);
                assert!(view.begin_loading("second.txt".into(), cx));
                let Page::File(Some(editor)) = &view.page else {
                    panic!("old body disappeared")
                };
                assert_eq!(editor.read(cx).content(), "first");
                view.reveal_line(2, cx);
                view.show_loading(cx);
                assert!(matches!(view.page, Page::Loading));
                view.set_file(
                    "second.txt".into(),
                    None,
                    "text".into(),
                    "new\nsecond".into(),
                    cx,
                );
                let Page::File(Some(editor)) = &view.page else {
                    panic!("source missing")
                };
                assert_eq!(editor.read(cx).selected_line(), Some(2));
            });
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn rendered_markdown_loads_without_a_source_editor(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        view.update(window, |view, cx| {
            view.set_file_mode(
                "readme.md".into(),
                None,
                "markdown".into(),
                "# Readme".into(),
                true,
                cx,
            );
            assert!(matches!(view.page, Page::File(None)));
        });
        window.run_until_parked();
        view.update(window, |view, cx| {
            let markdown = view
                .markdown
                .as_ref()
                .expect("background preview should finish");
            assert!(markdown.read(cx).is_preview());
            assert!(matches!(view.page, Page::File(None)));
            view.set_rendered_preview(false, cx);
            assert!(matches!(view.page, Page::File(Some(_))));
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn markdown_preview_is_read_only_and_resets_for_other_files(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let view = cx.new(FilePreview::new);
            view.update(cx, |view, cx| {
                view.set_file(
                    "/project/README.MD".into(),
                    None,
                    "text".into(),
                    "# Title\n\n**Hello**".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert!(view.markdown.is_none());
                assert!(!view.markdown_preview);
                view.set_rendered_preview(true, cx);
                assert!(view.markdown_task.is_some());
                view.reveal_line(2, cx);
                assert!(!view.markdown_preview);
                view.set_theme(ThemePreset::default(), cx);
                view.set_file(
                    "/project/main.rs".into(),
                    None,
                    "rust".into(),
                    "fn main() {}".into(),
                    cx,
                );
                assert!(view.markdown.is_none());
                assert!(!view.markdown_preview);
                view.set_file(
                    "/project/notes".into(),
                    None,
                    "markdown".into(),
                    "# Notes".into(),
                    cx,
                );
                assert!(view.has_rendered_preview());
                assert!(view.markdown.is_none());
                view.set_loading("/project".into(), cx);
                assert!(!view.has_rendered_preview());
            });
        });
    }
    #[gpui::test]
    fn file_preview_quotes_exact_source_lines_and_remains_read_only(cx: &mut gpui::TestAppContext) {
        cx.update(super::super::bind_code_card_keys);
        let content = "alpha\n中文 beta\nlast\n";
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut view = FilePreview::new(cx);
            view.set_file(
                "/project/source.rs".into(),
                Some("/project".into()),
                "rust".into(),
                content.into(),
                cx,
            );
            view
        });
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::QuoteRequested { path, selection } = event {
                    received
                        .borrow_mut()
                        .push((path.clone(), selection.clone()));
                }
            })
            .detach();
        });
        window.run_until_parked();
        let editor = view.read_with(window, |view, _| match &view.page {
            Page::File(Some(editor)) => editor.clone(),
            _ => panic!(),
        });
        window.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
        window.simulate_keystrokes("cmd-a");
        window.run_until_parked();
        assert!(window.debug_bounds("quote-preview-selection").is_none());
        window.simulate_mouse_down(
            gpui::point(px(80.), px(55.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let quote = window.debug_bounds("code-card-quote").unwrap();
        window.simulate_click(quote.center(), Default::default());
        window.run_until_parked();
        assert_eq!(events.borrow().len(), 1);
        window.simulate_keystrokes("cmd-shift-l");
        window.run_until_parked();
        assert_eq!(events.borrow().len(), 2);
        let (path, selection) = events.borrow()[0].clone();
        assert_eq!(path, "/project/source.rs");
        assert_eq!((selection.start_line, selection.end_line), (1, 3));
        assert_eq!(selection.text, content);
        window.simulate_input("cannot edit");
        editor.read_with(window, |editor, _| assert_eq!(editor.content(), content));
    }

    #[test]
    fn split_breadcrumbs_handles_various_paths() {
        let segs = split_breadcrumbs(
            "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs",
            true,
        );
        assert_eq!(segs.len(), 6);
        assert_eq!(segs[0].name, "ygy");
        assert_eq!(segs[0].path, "/Users/ygy");
        assert_eq!(segs[0].dir_path, "/Users/ygy");
        assert!(!segs[0].is_file);

        assert_eq!(segs[1].name, "Workspace");
        assert_eq!(segs[2].name, "gpui-glint");
        assert_eq!(segs[3].name, "src");
        assert_eq!(segs[4].name, "components");
        assert_eq!(
            segs[4].dir_path,
            "/Users/ygy/Workspace/gpui-glint/src/components"
        );
        assert!(!segs[4].is_file);

        assert_eq!(segs[5].name, "icon.rs");
        assert_eq!(
            segs[5].path,
            "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs"
        );
        assert_eq!(
            segs[5].dir_path,
            "/Users/ygy/Workspace/gpui-glint/src/components"
        );
        assert!(segs[5].is_file);

        // Directory leaf
        let dir_segs = split_breadcrumbs("/Users/ygy/Workspace/gpui-glint/src/components", false);
        assert_eq!(dir_segs.len(), 5);
        assert_eq!(dir_segs.last().unwrap().name, "components");
        assert!(!dir_segs.last().unwrap().is_file);

        // Linux home
        let linux_segs = split_breadcrumbs("/home/ubuntu/project/main.py", true);
        assert_eq!(linux_segs[0].name, "ubuntu");
        assert_eq!(linux_segs.last().unwrap().name, "main.py");
        assert!(linux_segs.last().unwrap().is_file);

        // Relative path
        let rel_segs = split_breadcrumbs("crates/glint-agent/src/lib.rs", true);
        assert_eq!(rel_segs.len(), 4);
        assert_eq!(rel_segs[0].name, "crates");
        assert_eq!(rel_segs.last().unwrap().name, "lib.rs");

        // SSH URI
        let ssh_segs = split_breadcrumbs("ssh://user@host/home/user/app/index.js", true);
        assert_eq!(ssh_segs[0].name, "user");
        assert_eq!(ssh_segs.last().unwrap().name, "index.js");
        assert_eq!(
            ssh_segs.last().unwrap().dir_path,
            "ssh://user@host/home/user/app"
        );

        #[cfg(windows)]
        {
            let win_verbatim = split_breadcrumbs(
                r"\\?\D:\Workspace\IM\kim\internal\logic\app_message.go",
                true,
            );
            assert_eq!(win_verbatim[0].name, "Workspace");
            assert_eq!(win_verbatim[1].name, "IM");
            assert_eq!(win_verbatim[1].dir_path, r"\\?\D:\Workspace\IM");
            assert_eq!(
                win_verbatim.last().unwrap().dir_path,
                r"\\?\D:\Workspace\IM\kim\internal\logic"
            );

            let dir = tempfile::tempdir().unwrap();
            let nested = dir.path().join("Workspace").join("IM");
            std::fs::create_dir_all(&nested).unwrap();
            let file = nested.join("app_message.go");
            std::fs::write(&file, "package logic\n").unwrap();
            let canonical = file.canonicalize().unwrap();
            let segs = split_breadcrumbs(&canonical.to_string_lossy(), true);
            let im_seg = segs.iter().find(|s| s.name == "IM").unwrap();
            let entries = FilePreview::read_local_directory_entries(&im_seg.dir_path)
                .expect("Windows verbatim breadcrumb dir_path must be readable");
            assert!(entries.iter().any(|e| e.name == "app_message.go"));
        }
    }

    #[gpui::test]
    fn breadcrumbs_sidebar_navigation_and_popover_entry_click(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs".into(),
                Some("/Users/ygy/Workspace/gpui-glint/src/components".into()),
                "rust".into(),
                "pub struct Icon;".into(),
                cx,
            );
            // Preload folder entries for components
            let entries = vec![
                FilePreviewEntry {
                    name: "code_card".into(),
                    path: "/Users/ygy/Workspace/gpui-glint/src/components/code_card".into(),
                    directory: true,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "code_font.rs".into(),
                    path: "/Users/ygy/Workspace/gpui-glint/src/components/code_font.rs".into(),
                    directory: false,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "icon.rs".into(),
                    path: "/Users/ygy/Workspace/gpui-glint/src/components/icon.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.folders.insert(
                "/Users/ygy/Workspace/gpui-glint/src/components".into(),
                FolderNode {
                    expanded: false,
                    entries: Some(entries),
                    loading: None,
                    error: None,
                },
            );
            preview.folders.insert(
                "/Users/ygy/Workspace/gpui-glint/src/components/code_card".into(),
                FolderNode {
                    expanded: false,
                    entries: Some(vec![
                        FilePreviewEntry {
                            name: "source_syntax.rs".into(),
                            path: "/Users/ygy/Workspace/gpui-glint/src/components/code_card/source_syntax.rs".into(),
                            directory: false,
                            previewable: true,
                        },
                    ]),
                    loading: None,
                    error: None,
                },
            );
            preview
        });
        window.simulate_resize(gpui::size(px(600.), px(400.)));

        let opened = Rc::new(RefCell::new(Vec::new()));
        let received = opened.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::OpenRequested(path) = event {
                    received.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        window.run_until_parked();

        // Check breadcrumb segments are rendered
        assert!(window.debug_bounds("breadcrumb-seg:components").is_some());
        assert!(window.debug_bounds("breadcrumb-seg:icon.rs").is_some());

        // Open breadcrumb popover for "components"
        view.update(window, |preview, cx| {
            preview.set_open_breadcrumb(Some(4), cx); // segment 4 is "components"
        });
        window.run_until_parked();

        // Check header and entries inside popover dropdown are rendered
        assert!(window.debug_bounds("breadcrumb-dropdown-header").is_some());
        assert!(
            window
                .debug_bounds(
                    "breadcrumb-entry:/Users/ygy/Workspace/gpui-glint/src/components/code_card"
                )
                .is_some()
        );
        // source_syntax.rs should not be visible yet because code_card is collapsed
        assert!(window.debug_bounds("breadcrumb-entry:/Users/ygy/Workspace/gpui-glint/src/components/code_card/source_syntax.rs").is_none());

        // Click code_card directory to expand it
        let dir_bounds = window
            .debug_bounds(
                "breadcrumb-entry:/Users/ygy/Workspace/gpui-glint/src/components/code_card",
            )
            .unwrap();
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();

        // Now source_syntax.rs should be visible inside the tree! Popover must stay open!
        assert_eq!(view.read_with(window, |p, _| p.open_breadcrumb()), Some(4));
        assert!(window.debug_bounds("breadcrumb-entry:/Users/ygy/Workspace/gpui-glint/src/components/code_card/source_syntax.rs").is_some());

        // Click nested entry "source_syntax.rs"
        let child_bounds = window.debug_bounds("breadcrumb-entry:/Users/ygy/Workspace/gpui-glint/src/components/code_card/source_syntax.rs").unwrap();
        window.simulate_click(child_bounds.center(), Default::default());
        window.run_until_parked();

        // Verify OpenRequested was emitted for the nested child and popover closed
        assert_eq!(
            *opened.borrow(),
            vec![
                "/Users/ygy/Workspace/gpui-glint/src/components/code_card/source_syntax.rs"
                    .to_owned()
            ]
        );
        assert_eq!(view.read_with(window, |p, _| p.open_breadcrumb()), None);
    }

    #[test]
    fn calculate_visible_breadcrumb_start_prioritizes_leaf_and_hides_root() {
        let segs = split_breadcrumbs(
            "/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src/edits_ui.rs",
            true,
        );
        assert_eq!(segs.len(), 7);
        assert_eq!(segs.last().unwrap().name, "edits_ui.rs");

        // When ample width (e.g. 1000px): all 7 items shown from index 0
        let start_wide = calculate_visible_breadcrumb_start(&segs, 1000.0);
        assert_eq!(start_wide, 0);

        // When narrow sidebar width (e.g. 240px, like in sidebar): root paths hidden, leaf edits_ui.rs visible
        let start_narrow = calculate_visible_breadcrumb_start(&segs, 240.0);
        assert!(start_narrow > 0);
        assert!(start_narrow < segs.len());
        // Leaf segment (index 6) is always included!
        assert!(segs[start_narrow..].iter().any(|s| s.name == "edits_ui.rs"));
        // Root segments (like "ygy", "Workspace") are hidden!
        assert!(!segs[start_narrow..].iter().any(|s| s.name == "ygy"));

        // When very tight (e.g. 80px): only leaf item shown
        let start_tiny = calculate_visible_breadcrumb_start(&segs, 80.0);
        assert_eq!(start_tiny, segs.len() - 1);
        assert_eq!(segs[start_tiny].name, "edits_ui.rs");
    }

    #[gpui::test]
    fn breadcrumbs_narrow_width_hides_root_paths_and_shows_leaf_with_ellipsis_popover(
        cx: &mut gpui::TestAppContext,
    ) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx);
            preview.set_file(
                "/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src/edits_ui.rs".into(),
                Some("/Users/ygy/Workspace/gpui-glint/crates/glint-agent/src".into()),
                "rust".into(),
                "pub struct State;".into(),
                cx,
            );
            // Simulate narrow width of 240px
            preview.breadcrumb_width = Some(240.0);
            preview
        });
        window.simulate_resize(gpui::size(px(340.), px(400.)));

        let opened = Rc::new(RefCell::new(Vec::new()));
        let received = opened.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::OpenRequested(path) = event {
                    received.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        window.run_until_parked();

        // Leaf file edits_ui.rs MUST be visible
        assert!(window.debug_bounds("breadcrumb-seg:edits_ui.rs").is_some());
        // Ellipsis button MUST be visible
        assert!(window.debug_bounds("breadcrumb-seg:ellipsis").is_some());
        // Root item "ygy" MUST be hidden from the main bar
        assert!(window.debug_bounds("breadcrumb-seg:ygy").is_none());

        // Open ellipsis popover
        view.update(window, |preview, cx| {
            preview.set_open_breadcrumb(Some(ELLIPSIS_BREADCRUMB_INDEX), cx);
        });
        window.run_until_parked();

        // Hidden root item "ygy" should now be in the ellipsis dropdown
        assert!(
            window
                .debug_bounds("breadcrumb-ellipsis-item:ygy")
                .is_some()
        );

        // Click "ygy" in the ellipsis dropdown
        let ygy_bounds = window.debug_bounds("breadcrumb-ellipsis-item:ygy").unwrap();
        window.simulate_click(ygy_bounds.center(), Default::default());
        window.run_until_parked();

        // Verify OpenRequested was emitted for /Users/ygy and popover closed
        assert_eq!(*opened.borrow(), vec!["/Users/ygy".to_owned()]);
        assert_eq!(view.read_with(window, |p, _| p.open_breadcrumb()), None);
    }

    #[test]
    fn sticky_tree_ancestors_pins_parent_folders_when_scrolled() {
        let entry = |name: &str, directory: bool| FilePreviewEntry {
            name: name.into(),
            path: format!("/repo/{name}"),
            directory,
            previewable: !directory,
        };
        let rows = vec![
            (entry("crates", true), 0),
            (entry("glint-api", true), 1),
            (entry("src", true), 2),
            (entry("a.rs", false), 3),
            (entry("b.rs", false), 3),
            (entry("c.rs", false), 3),
        ];
        assert!(FilePreview::sticky_tree_ancestors(&rows, 0.0).is_empty());
        let sticky = FilePreview::sticky_tree_ancestors(&rows, 26.0 * 3.5);
        let names = sticky
            .into_iter()
            .map(|(e, d)| (e.name, d))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                ("crates".to_owned(), 0),
                ("glint-api".to_owned(), 1),
                ("src".to_owned(), 2),
            ]
        );
    }

    #[gpui::test]
    fn tree_context_menu_copies_full_and_relative_paths(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("file-preview-tree-menu").is_some());

        let copy_rel = window.debug_bounds("tree-menu-copy-relative").unwrap();
        window.simulate_click(copy_rel.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "main.rs"
        );
        assert!(window.debug_bounds("file-preview-tree-menu").is_none());

        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let copy_path = window.debug_bounds("tree-menu-copy-path").unwrap();
        window.simulate_click(copy_path.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "/repo/src"
        );
    }

    #[gpui::test]
    fn tree_renders_git_status_badges_dots_and_ignored_entries(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "target".into(),
                    path: "/repo/target".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "new.rs".into(),
                    path: "/repo/new.rs".into(),
                    directory: false,
                    previewable: true,
                },
                FilePreviewEntry {
                    name: "clean.rs".into(),
                    path: "/repo/clean.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            let mut statuses = std::collections::HashMap::new();
            statuses.insert("/repo/src".to_owned(), TreeGitStatus::Modified);
            statuses.insert("/repo/target".to_owned(), TreeGitStatus::Ignored);
            statuses.insert("/repo/main.rs".to_owned(), TreeGitStatus::Modified);
            statuses.insert("/repo/new.rs".to_owned(), TreeGitStatus::Untracked);
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
            preview.set_git_statuses(statuses, cx);
        });
        window.run_until_parked();

        assert!(
            window
                .debug_bounds("preview-git-status:/repo/src")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/main.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/new.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/target")
                .is_none()
        );
        assert!(
            window
                .debug_bounds("preview-git-status:/repo/clean.rs")
                .is_none()
        );
    }

    #[gpui::test]
    fn tree_and_file_context_menus_emit_file_history_when_enabled(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| FilePreview::new(cx).history_action(true));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        let requested = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = requested.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::HistoryRequested { path } = event {
                    sink.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        // Directory context menu should not offer file history.
        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-menu-file-history").is_none());
        window.simulate_keystrokes("escape");
        window.run_until_parked();

        // File entry in tree should offer file history and emit HistoryRequested.
        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let history_item = window.debug_bounds("tree-menu-file-history").unwrap();
        window.simulate_click(history_item.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*requested.borrow(), vec!["/repo/main.rs".to_owned()]);

        // File content context menu should also offer file history and emit HistoryRequested.
        view.update(window, |preview, cx| {
            preview.navigation = None;
            preview.set_standalone(true, cx);
            preview.set_content_only(true, cx);
            preview.set_file(
                "/repo/src/lib.rs".into(),
                Some("/repo/src".into()),
                "rust".into(),
                "fn main() {}\n".into(),
                cx,
            );
        });
        window.run_until_parked();
        window.simulate_mouse_down(
            gpui::point(px(120.), px(60.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let editor_history = window.debug_bounds("code-card-history").unwrap();
        window.simulate_click(editor_history.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *requested.borrow(),
            vec!["/repo/main.rs".to_owned(), "/repo/src/lib.rs".to_owned()]
        );
    }

    #[gpui::test]
    fn tree_context_menu_emits_reveal_in_project_for_files_only(cx: &mut gpui::TestAppContext) {
        let (view, window) =
            cx.add_window_view(|_, cx| FilePreview::new(cx).reveal_in_project_action(true));
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        let revealed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = revealed.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&view, move |_, _, event: &FilePreviewEvent, _| {
                if let FilePreviewEvent::RevealInProject { path } = event {
                    sink.borrow_mut().push(path.clone());
                }
            })
            .detach();
        });

        view.update(window, |preview, cx| {
            let entries = vec![
                FilePreviewEntry {
                    name: "src".into(),
                    path: "/repo/src".into(),
                    directory: true,
                    previewable: false,
                },
                FilePreviewEntry {
                    name: "main.rs".into(),
                    path: "/repo/main.rs".into(),
                    directory: false,
                    previewable: true,
                },
            ];
            preview.set_expanded(true, cx);
            preview.set_navigation("/repo".into(), entries.clone(), false, cx);
            preview.set_directory("/repo".into(), None, entries, cx);
        });
        window.run_until_parked();

        let dir_bounds = window.debug_bounds("preview-entry:/repo/src").unwrap();
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-menu-reveal-in-project").is_none());
        window.simulate_keystrokes("escape");
        window.run_until_parked();

        let file_bounds = window.debug_bounds("preview-entry:/repo/main.rs").unwrap();
        window.simulate_mouse_down(
            file_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let reveal_item = window.debug_bounds("tree-menu-reveal-in-project").unwrap();
        window.simulate_click(reveal_item.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*revealed.borrow(), vec!["/repo/main.rs".to_owned()]);
    }

    #[gpui::test]
    fn file_preview_soft_wraps_long_source_lines_without_horizontal_scrollbar(
        cx: &mut gpui::TestAppContext,
    ) {
        struct NarrowPreview(Entity<FilePreview>);
        impl Render for NarrowPreview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).h(px(260.)).child(self.0.clone())
            }
        }
        let (host, window) = cx.add_window_view(|_, cx| {
            let view = cx.new(|cx| {
                let mut preview = FilePreview::new(cx);
                preview.set_content_only(true, cx);
                preview.set_file(
                    "/repo/main.rs".into(),
                    None,
                    "rust".into(),
                    format!("let value = \"{}\";\n", "alpha_beta_gamma ".repeat(20)),
                    cx,
                );
                preview
            });
            NarrowPreview(view)
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("code-card-horizontal-scrollbar")
                .is_none()
        );
        let editor = host.read_with(window, |host, cx| {
            let Page::File(Some(editor)) = &host.0.read(cx).page else {
                panic!("source editor expected");
            };
            editor.clone()
        });
        let num_bounds = window.debug_bounds("code-line-number:0").unwrap();
        editor.read_with(window, |editor, _| {
            assert!(editor.wrapped_line_height_for_test(0).unwrap() > px(25.));
            assert!(num_bounds.size.height < px(25.));
        });
    }

    #[gpui::test]
    fn file_preview_reloads_clean_file_and_preserves_dirty_edits(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut preview = FilePreview::new(cx).editable(true);
            preview.set_content_only(true, cx);
            preview.set_file(
                "/repo/api.xidl".into(),
                None,
                "xidl".into(),
                "line 1\nline 2\n".into(),
                cx,
            );
            preview
        });
        window.run_until_parked();

        // Clean file reloads external disk changes without marking dirty.
        let reloaded = view.update(window, |preview, cx| {
            preview.reload_file_if_clean("line 1\nline 2\nline 3\n".into(), cx)
        });
        assert!(reloaded);
        view.read_with(window, |preview, cx| {
            assert!(!preview.is_dirty(cx));
            assert_eq!(preview.saved_content(), Some("line 1\nline 2\nline 3\n"));
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            assert_eq!(editor.read(cx).content(), "line 1\nline 2\nline 3\n");
        });

        // Dirty file with unsaved user edits is never overwritten by external reload.
        view.update(window, |preview, cx| {
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            editor.update(cx, |editor, cx| {
                editor.set_content("unsaved user edit\n", cx);
            });
        });
        let reloaded = view.update(window, |preview, cx| {
            preview.reload_file_if_clean("external agent edit\n".into(), cx)
        });
        assert!(!reloaded);
        view.read_with(window, |preview, cx| {
            assert!(preview.is_dirty(cx));
            let Page::File(Some(editor)) = &preview.page else {
                panic!("source editor expected");
            };
            assert_eq!(editor.read(cx).content(), "unsaved user edit\n");
        });
    }
}
