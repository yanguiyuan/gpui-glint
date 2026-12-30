//! Reusable read-only file/directory preview. The host supplies data and performs I/O.
mod render;
mod tree;
#[cfg(test)]
mod tests;

#[cfg(feature = "markdown")]
use super::DocumentEditor;
use super::{
    CodeCard, CodeCardEvent, CodeSelection, Icon, IconButton, SegmentOption,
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
    CustomActionRequested {
        action_id: SharedString,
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
    LineAnnotationClicked {
        path: String,
        line: usize,
        target: SharedString,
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
    extra_context_actions: Vec<super::EditorContextAction>,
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
    breadcrumb: Entity<super::PathBreadcrumb>,
    _breadcrumb_subscription: gpui::Subscription,
    path: String,
    parent: Option<String>,
    page: Page,
    loading_path: Option<String>,
    source_language: String,
    markdown_available: bool,
    #[cfg(feature = "markdown")]
    markdown_task: Option<gpui::Task<()>>,
    theme: Option<ThemePreset>,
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
    search_closing: bool,
    search_closing_had_replace: bool,
    search_anim_rev: u64,
    search_close_task: Option<gpui::Task<()>>,
    replace_open: bool,
    replace_closing: bool,
    replace_anim_rev: u64,
    replace_close_task: Option<gpui::Task<()>>,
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
        let breadcrumb = cx.new(|_| {
            super::PathBreadcrumb::new("")
                .leading_chevron(true)
                .default_width(260.0)
        });
        let breadcrumb_subscription = cx.subscribe(&breadcrumb, |this, _, event, cx| match event {
            super::PathBreadcrumbEvent::OpenPath(path) => {
                cx.emit(FilePreviewEvent::OpenRequested(path.clone()));
            }
            super::PathBreadcrumbEvent::DirectoryRequested(dir_path) => {
                this.request_directory_if_needed(dir_path, cx);
            }
        });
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
            extra_context_actions: Vec::new(),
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
            breadcrumb,
            _breadcrumb_subscription: breadcrumb_subscription,
            path: String::new(),
            parent: None,
            page: Page::Loading,
            loading_path: None,
            source_language: String::new(),
            markdown_available: false,
            #[cfg(feature = "markdown")]
            markdown_task: None,
            theme: None,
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
            search_closing: false,
            search_closing_had_replace: false,
            search_anim_rev: 0,
            search_close_task: None,
            replace_open: false,
            replace_closing: false,
            replace_anim_rev: 0,
            replace_close_task: None,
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

    pub fn extra_context_actions(mut self, actions: Vec<super::EditorContextAction>) -> Self {
        self.extra_context_actions = actions;
        self
    }

    pub fn set_extra_context_actions(
        &mut self,
        actions: Vec<super::EditorContextAction>,
        cx: &mut Context<Self>,
    ) {
        if self.extra_context_actions == actions {
            return;
        }
        self.extra_context_actions = actions.clone();
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| editor.set_extra_context_actions(actions, cx));
        }
        cx.notify();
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

    pub fn is_loading(&self) -> bool {
        self.loading_path.is_some() || matches!(self.page, Page::Loading)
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

    pub fn open_breadcrumb(&self, cx: &gpui::App) -> Option<usize> {
        self.breadcrumb.read(cx).open_breadcrumb()
    }

    pub fn set_open_breadcrumb(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        self.sync_breadcrumb_path(cx);
        self.breadcrumb
            .update(cx, |b, cx| b.set_open_breadcrumb(idx, cx));
    }

    fn sync_breadcrumb_path(&mut self, cx: &mut Context<Self>) {
        let is_leaf_file = match &self.page {
            Page::Directory(_) => false,
            Page::File(_) | Page::Image(_) => true,
            #[cfg(target_os = "macos")]
            Page::Photo(_) | Page::Pdf(_) => true,
            _ => !std::path::Path::new(&self.path).is_dir(),
        };
        let path = self.loading_path.as_deref().unwrap_or(&self.path).to_owned();
        self.breadcrumb
            .update(cx, |b, cx| b.set_path(path, is_leaf_file, cx));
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
            self.sync_breadcrumb_path(cx);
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
            self.breadcrumb.update(cx, |b, cx| {
                b.set_default_width(if expanded { 1200.0 } else { 260.0 }, cx);
            });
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
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.breadcrumb.update(cx, |b, cx| b.set_theme(theme, cx));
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
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            self.breadcrumb.update(cx, |b, cx| b.clear_theme(cx));
            if let Page::Fallback(view) = &self.page {
                view.update(cx, |view, cx| view.clear_theme(cx));
            }
            self.search.update(cx, |entry, cx| entry.clear_theme(cx));
            if let Page::File(Some(editor)) = &self.page {
                editor.update(cx, |editor, cx| editor.clear_theme(cx));
            }
            #[cfg(target_os = "macos")]
            match &self.page {
                Page::Photo(preview) => preview.update(cx, |view, cx| view.clear_theme(cx)),
                Page::Pdf(preview) => preview.update(cx, |view, cx| view.clear_theme(cx)),
                _ => (),
            }
            #[cfg(feature = "markdown")]
            if let Some(markdown) = &self.markdown {
                markdown.update(cx, |view, cx| view.clear_theme(cx));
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
        self.breadcrumb.update(cx, |b, cx| b.close_popover(cx));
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
        self.breadcrumb.update(cx, |b, cx| b.close_popover(cx));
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
            match self.theme {
                Some(t) => fallback.set_theme(t, cx),
                None => fallback.clear_theme(cx),
            }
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
        self.breadcrumb.update(cx, |b, cx| b.close_popover(cx));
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

    /// Forward per-line annotation click targets (such as commit hashes for git blame).
    pub fn set_line_annotation_targets(
        &mut self,
        content: &str,
        targets: Vec<Option<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        if let Page::File(Some(editor)) = &self.page {
            editor.update(cx, |editor, cx| {
                editor.set_line_annotation_targets(content, targets, cx)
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
        self.breadcrumb.update(cx, |b, cx| b.close_popover(cx));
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
            self.markdown_available = language.eq_ignore_ascii_case("md")
                || language.eq_ignore_ascii_case("markdown")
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
            let editor = CodeCard::new(cx, language, text)
                .read_only(!editable)
                .quote_context(true)
                .track_selected_line(true)
                .json_folding(true)
                .format_action(editable)
                .history_action(history_action || reveal_in_project_action)
                .show_header(false)
                .viewport()
                .soft_wrap(true);
            let mut editor = if let Some(t) = self.theme {
                editor.theme(t)
            } else {
                editor
            };
            editor.external_formatter = self.external_formatter;
            editor.symbol_handler = self.symbol_handler.clone();
            let editor = editor.extra_context_actions(self.extra_context_actions.clone());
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
                CodeCardEvent::CustomActionRequested(action_id) => {
                    this.emit_custom_action(action_id.clone(), cx)
                }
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
                CodeCardEvent::LineAnnotationClicked { line, target } => {
                    cx.emit(FilePreviewEvent::LineAnnotationClicked {
                        path: this.path.clone(),
                        line: *line,
                        target: target.clone(),
                    });
                }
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
        if !query.is_empty() {
            if !self.search_open {
                self.search_open = true;
                self.search_closing = false;
                self.search_closing_had_replace = false;
                self.search_close_task = None;
                self.search_anim_rev = self.search_anim_rev.wrapping_add(1);
            }
        } else {
            self.close_search(None, cx);
        }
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
                                .theme(crate::theme::resolve_theme(self.theme, cx))
                                .render()
                                .debug_selector(|| "file-preview-search-trigger".into())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.search_open {
                                        this.close_search(Some(window), cx);
                                    } else {
                                        this.open_search_and_replace(false, window, cx);
                                    }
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
                        .theme(crate::theme::resolve_theme(self.theme, cx))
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

    pub(super) const SEARCH_ENTER_DURATION: std::time::Duration =
        std::time::Duration::from_millis(160);
    pub(super) const SEARCH_LEAVE_DURATION: std::time::Duration =
        std::time::Duration::from_millis(130);
    pub(super) const REPLACE_ENTER_DURATION: std::time::Duration =
        std::time::Duration::from_millis(150);
    pub(super) const REPLACE_LEAVE_DURATION: std::time::Duration =
        std::time::Duration::from_millis(120);
    pub(super) const REPLACE_ROW_HEIGHT: f32 = 32.;

    pub(super) fn close_search(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        let had_replace = self.editable && self.replace_open;
        self.search_open = false;
        self.replace_open = false;
        self.replace_closing = false;
        self.replace_close_task = None;
        if self.content_only {
            self.search_closing = true;
            self.search_closing_had_replace = had_replace;
            self.search_close_task = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Self::SEARCH_LEAVE_DURATION)
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.search_closing = false;
                    this.search_closing_had_replace = false;
                    this.search_close_task = None;
                    cx.notify();
                });
            }));
        }
        if let Some(window) = window {
            window.blur();
        }
        cx.notify();
    }

    pub(super) fn set_replace_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if !self.replace_open {
                self.replace_open = true;
                self.replace_closing = false;
                self.replace_close_task = None;
                self.replace_anim_rev = self.replace_anim_rev.wrapping_add(1);
            }
        } else if self.replace_open {
            self.replace_open = false;
            if self.content_only && self.search_open {
                self.replace_closing = true;
                self.replace_close_task = Some(cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(Self::REPLACE_LEAVE_DURATION)
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.replace_closing = false;
                        this.replace_close_task = None;
                        cx.notify();
                    });
                }));
            }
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
        if !self.search_open {
            self.search_open = true;
            self.search_closing = false;
            self.search_closing_had_replace = false;
            self.search_close_task = None;
            self.search_anim_rev = self.search_anim_rev.wrapping_add(1);
        }
        if with_replace && self.editable {
            self.set_replace_open(true, cx);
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
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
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
                            this.close_search(Some(window), cx);
                            cx.stop_propagation();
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
                            .theme(theme)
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
                            let next = !this.replace_open;
                            this.set_replace_open(next, cx);
                            if next {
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
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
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
                            this.close_search(Some(window), cx);
                            cx.stop_propagation();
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

    fn emit_custom_action(&self, action_id: SharedString, cx: &mut Context<Self>) {
        if self.loading_path.is_some() {
            return;
        }
        if let Page::File(Some(editor)) = &self.page {
            let selection = editor.read(cx).selected_excerpt().unwrap_or(CodeSelection {
                text: String::new(),
                start_line: 1,
                end_line: 1,
            });
            cx.emit(FilePreviewEvent::CustomActionRequested {
                action_id,
                path: self.path.clone(),
                selection,
            });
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
                        let override_theme = this.theme;
                        let editor = cx.new(|cx| {
                            let ed = DocumentEditor::file_preview(cx, parsed)
                                .toc_style(toc_style)
                                .content_width(content_width);
                            if let Some(t) = override_theme {
                                ed.theme(t)
                            } else {
                                ed
                            }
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
}
