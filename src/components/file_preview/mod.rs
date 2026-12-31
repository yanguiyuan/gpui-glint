//! Reusable read-only file/directory preview. The host supplies data and performs I/O.
mod breadcrumbs;
mod pages;
mod render;
mod search;
#[cfg(test)]
mod search_selection_tests;
#[cfg(test)]
mod tests;
mod tree;

pub(crate) use breadcrumbs::file_or_folder_icon;
pub use breadcrumbs::{
    BreadcrumbSegment, ELLIPSIS_BREADCRUMB_INDEX, TreeGitStatus,
    calculate_visible_breadcrumb_start, split_breadcrumbs,
};
#[cfg(feature = "markdown")]
use super::DocumentEditor;
use super::{
    CodeCard, CodeSelection, Icon, IconButton, Skeleton, TextEntry,
    context_menu_surface_with_preferences,
};
use crate::paths::display_path;
use crate::theme::ThemePreset;
use gpui::{
    AppContext, Context, Entity, EventEmitter, Render, SharedString, Window, div, prelude::*, px,
    rgb,
};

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
}
