use super::{FilePreview, FilePreviewEvent, Page};
#[cfg(feature = "markdown")]
use crate::components::{DocumentEditor, document};
use crate::components::{CodeCard, CodeCardEvent, CodeDiagnostic, CodeSelection, FileFallback, Icon};
use gpui::{AppContext, Context, SharedString};

impl FilePreview {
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
        let photo = cx.new(|cx| crate::components::apple_preview::PhotoPreview::new(source, self.theme, cx));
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
        let pdf = cx.new(|cx| crate::components::apple_preview::PdfPreview::new(source, self.theme, cx));
        self.set_media_page(path, parent, Page::Pdf(pdf), cx);
    }

    pub fn set_fallback(
        &mut self,
        path: String,
        parent: Option<String>,
        mut fallback: FileFallback,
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
        items: Vec<CodeDiagnostic>,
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
    pub(super) fn quote(&self, cx: &mut Context<Self>) {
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

    pub(super) fn emit_custom_action(&self, action_id: SharedString, cx: &mut Context<Self>) {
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
                        .spawn(async move { document::PreparedFilePreview::parse(&source) })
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
                            |this, _, event: &document::DocumentEvent, cx| match event {
                                document::DocumentEvent::ContentWidthChanged(width) => {
                                    this.content_width = *width;
                                    cx.emit(FilePreviewEvent::ContentWidthChanged(*width));
                                }
                                document::DocumentEvent::TocStyleChanged(style) => {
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
