use super::*;

impl DocumentEditor {
    /// Read-only, content-sized Markdown for chat messages and other host scroll views.
    /// Hides document chrome and leaves scrolling to the parent.
    pub fn embedded_preview(mut self) -> Self {
        self.embedded_preview = true;
        self.preview = true;
        self.content_width = DocumentContentWidth::Full;
        self.status_bar_visible = false;
        self.toc_collapsed = true;
        self.rounded_corners = false;
        self
    }

    /// Enable LinkActivated events for links in read-only preview text.
    pub fn activate_preview_links(mut self, enabled: bool) -> Self {
        self.preview_links = enabled;
        self
    }

    /// Enable inline website favicon slots before HTTP(S) links in rendered Markdown.
    pub fn web_link_icons(mut self, enabled: bool) -> Self {
        if self.web_link_icons != enabled {
            self.web_link_icons = enabled;
            // `DocumentEditor::new` builds initial block views before builder flags run.
            self.views.clear();
        }
        self
    }

    /// Register a callback invoked by actionable buttons inside structured cards.
    pub fn on_card_action(
        mut self,
        handler: impl Fn(DocumentCardAction, &mut gpui::App) + 'static,
    ) -> Self {
        self.card_action = Some(Rc::new(handler));
        self
    }

    pub(super) fn emit_card_action(&self, action: DocumentCardAction, cx: &mut gpui::App) {
        if let Some(handler) = &self.card_action {
            handler(action, cx);
        } else if let DocumentCardAction::InsertMarkdown(md) = action {
            cx.write_to_clipboard(ClipboardItem::new_string(md.to_string()));
        }
    }

    /// Project root used to expand relative link destinations in hover tooltips.
    pub fn link_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.link_root = root;
        self
    }

    /// Fallback roots searched when a relative link does not exist under `link_root`.
    pub fn link_fallback_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.link_fallback_roots = roots;
        self
    }

    pub fn set_link_fallback_roots(
        &mut self,
        roots: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.link_fallback_roots == roots {
            return;
        }
        self.link_fallback_roots = roots.clone();
        for view in self.views.values() {
            for editor in view.inline.iter().chain(&view.cell_editors) {
                editor.update(cx, |editor, cx| {
                    editor.set_link_fallback_roots(roots.clone(), cx);
                });
            }
        }
        cx.notify();
    }

    /// Read-only bounded Markdown with its own virtualized scroll viewport.
    pub fn scrollable_preview(mut self) -> Self {
        self.preview = true;
        self.scrollable_preview = true;
        self.status_bar_visible = false;
        self.toc_collapsed = true;
        self.rounded_corners = false;
        self
    }

    /// Keep a scrolling preview pinned to its newest line while content streams
    /// in. Readers who scroll away stay detached until they return to the end.
    pub fn follow_preview_tail(mut self) -> Self {
        self.follow_tail = true;
        self
    }

    /// The scroll handle of the preview viewport. Hosts use it to inspect or
    /// restore the reader's position without owning the document layout.
    pub fn preview_scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Enable or disable tail following on a mounted preview. Enabling from the
    /// end pins to the newest line on the next layout; disabling keeps the
    /// current scroll position.
    pub fn set_follow_preview_tail(&mut self, follow: bool, cx: &mut Context<Self>) {
        if self.follow_tail != follow {
            self.follow_tail = follow;
            self.tail_follow_pending = follow && self.scroll_at_end();
            cx.notify();
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }
    /// Current keyword used to decorate document text, without modifying Markdown.
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Highlight all case-insensitive matches in the title and document text.
    /// An empty query clears decoration. Does not emit Changed or alter undo history.
    pub fn set_search_query(&mut self, query: impl Into<SharedString>, cx: &mut Context<Self>) {
        let query = query.into();
        if self.search_query == query {
            return;
        }
        self.search_query = query.clone();
        self.title_input
            .update(cx, |input, cx| input.set_search_query(query.clone(), cx));
        for view in self.views.values() {
            for editor in std::iter::once(&view.source)
                .chain(&view.inline)
                .chain(&view.cell_editors)
            {
                editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
            }
        }
        cx.notify();
    }

    /// Total case-insensitive matches of the current `search_query` across title and blocks.
    pub fn search_match_count(&self) -> usize {
        if self.search_query.is_empty() {
            return 0;
        }
        let title_matches = self.title.as_deref().map_or(0, |t| {
            crate::components::search_highlight::match_ranges(t, &self.search_query).len()
        });
        let block_matches: usize = self
            .blocks
            .iter()
            .map(|b| crate::components::search_highlight::match_ranges(&b.markdown, &self.search_query).len())
            .sum();
        title_matches + block_matches
    }

    /// Scroll the document viewport to the zero-based `index` match of `search_query`.
    pub fn reveal_search_match(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.search_query.is_empty() {
            return false;
        }
        let mut cursor = 0usize;
        if let Some(title) = self.title.as_deref() {
            let count = crate::components::search_highlight::match_ranges(title, &self.search_query).len();
            if index < cursor + count {
                self.scroll.scroll_to_item(0);
                cx.notify();
                return true;
            }
            cursor += count;
        }
        let title_offset = usize::from(self.title.is_some());
        for (block_idx, block) in self.blocks.iter().enumerate() {
            let count =
                crate::components::search_highlight::match_ranges(&block.markdown, &self.search_query).len();
            if index < cursor + count {
                self.reveal_block = Some(block.id);
                self.scroll.scroll_to_item(block_idx + title_offset);
                cx.notify();
                return true;
            }
            cursor += count;
        }
        false
    }

    /// Controls whether the editor clips its outer corners to a rounded shape.
    pub fn rounded_corners(mut self, rounded: bool) -> Self {
        self.rounded_corners = rounded;
        self
    }
    /// Controls whether the document table of contents starts collapsed.
    pub fn toc_collapsed(mut self, collapsed: bool) -> Self {
        self.toc_collapsed = collapsed;
        self
    }
    /// Sets the presentation mode of the document table of contents.
    pub fn toc_style(mut self, style: DocumentTocStyle) -> Self {
        self.toc_style = style;
        self
    }
    /// Updates the presentation mode of the document table of contents.
    pub fn set_toc_style(&mut self, style: DocumentTocStyle, cx: &mut Context<Self>) {
        if self.toc_style != style {
            self.toc_style = style;
            self.toc_hovered = false;
            self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
            cx.notify();
        }
    }
    /// Returns the active presentation mode of the document table of contents.
    pub fn toc_style_mode(&self) -> DocumentTocStyle {
        self.toc_style
    }
    /// Sets the maximum reading width preset for document content.
    pub fn content_width(mut self, width: DocumentContentWidth) -> Self {
        self.content_width = width;
        self
    }
    /// Updates the maximum reading width preset for document content.
    pub fn set_content_width(&mut self, width: DocumentContentWidth, cx: &mut Context<Self>) {
        if self.content_width != width {
            self.content_width = width;
            if let Some(list) = &self.file_preview_list {
                list.clone().with_uniform_item_height(px(52.));
            }
            cx.notify();
        }
    }
    /// Returns the active maximum reading width preset.
    pub fn content_width_mode(&self) -> DocumentContentWidth {
        self.content_width
    }
    /// Controls the block-count and keyboard-hint bar below the document.
    pub fn status_bar_visible(mut self, visible: bool) -> Self {
        self.status_bar_visible = visible;
        self
    }
    /// Shows or hides the block-count and keyboard-hint bar below the document.
    pub fn set_status_bar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.status_bar_visible != visible {
            self.status_bar_visible = visible;
            cx.notify();
        }
    }
    /// Sets an optional application message in the document status bar.
    pub fn set_status_message(
        &mut self,
        message: Option<impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        let message = message.map(Into::into);
        if self.status_message != message {
            self.status_message = message;
            cx.notify();
        }
    }
    /// Adds a title above the body, outside the Markdown block model.
    pub fn title(mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        self.set_title(title, cx);
        self
    }

    pub fn document_title(&self) -> Option<&SharedString> {
        self.title.as_ref()
    }

    /// Programmatic updates do not emit TitleChanged.
    pub fn set_title(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        let title = title.into();
        self.title = Some(title.clone());
        if self.title_input.read(cx).value() != title.as_ref() {
            self.title_input
                .update(cx, |input, cx| input.set_value(title, cx));
        }
        cx.notify();
    }
    /// Controls whether the document title bar can be edited to rename the file.
    pub fn title_editable(mut self, editable: bool) -> Self {
        self.title_editable = editable;
        self
    }

    /// Focuses the document editor body.
    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    /// Focuses the document title input when an editable title bar is shown.
    pub fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.is_some() && self.title_editable && !self.preview {
            window.focus(&self.title_input.focus_handle(cx), cx);
        }
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == Some(theme) && self.applied_theme == Some(theme) {
            return;
        }
        self.theme = Some(theme);
        self.sync_child_themes(cx);
        cx.notify();
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() || self.applied_theme.is_some() {
            self.sync_child_themes(cx);
            cx.notify();
        }
    }
    pub(super) fn resolved_theme(&self, cx: &gpui::App) -> ThemePreset {
        crate::theme::resolve_theme(self.theme, cx)
    }
    pub(super) fn sync_child_themes(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        macro_rules! sync_ent {
            ($ent:expr) => {
                match theme {
                    Some(t) => $ent.update(cx, |v, cx| v.set_theme(t, cx)),
                    None => $ent.update(cx, |v, cx| v.clear_theme(cx)),
                }
            };
        }
        sync_ent!(self.title_input);
        for view in self.views.values() {
            sync_ent!(view.source);
            for editor in view.inline.iter().chain(&view.cell_editors) {
                sync_ent!(editor);
            }
            if let Some(table) = &view.table {
                sync_ent!(table);
            }
            #[cfg(feature = "mermaid")]
            if let Some(diagram) = &view.mermaid {
                sync_ent!(diagram);
            }
            if let Some(metric) = &view.metric {
                sync_ent!(metric);
            }
            if let Some(timeline) = &view.timeline {
                sync_ent!(timeline);
            }
            if let Some(chart) = &view.chart {
                sync_ent!(chart);
            }
            if let Some(extra) = &view.extra {
                match theme {
                    Some(t) => extra.set_theme(t, cx),
                    None => extra.clear_theme(cx),
                }
            }
        }
        #[cfg(feature = "mermaid")]
        for diagram in self.embedded_mermaids.borrow().values() {
            sync_ent!(diagram);
        }
        for metric in self.embedded_metrics.borrow().values() {
            sync_ent!(metric);
        }
        for timeline in self.embedded_timelines.borrow().values() {
            sync_ent!(timeline);
        }
        for chart in self.embedded_charts.borrow().values() {
            sync_ent!(chart);
        }
        let extras: Vec<_> = self
            .embedded_extras
            .borrow()
            .values()
            .map(ExtraCard::clone_handle)
            .collect();
        for extra in extras {
            match theme {
                Some(t) => extra.set_theme(t, cx),
                None => extra.clear_theme(cx),
            }
        }
        for code in self.embedded_codes.borrow().values() {
            sync_ent!(code);
        }
        self.applied_theme = theme;
    }
    /// Whether the document is currently in read-only preview mode.
    pub fn is_preview(&self) -> bool {
        self.preview
    }

    /// Switch editing mode without adding application controls to the editor.
    pub fn set_preview(&mut self, preview: bool, cx: &mut Context<Self>) {
        if self.preview != preview {
            self.finish_editing(cx);
            self.preview = preview;
            cx.notify();
        }
    }

    pub fn character_count(&self) -> usize {
        self.character_count
    }

    pub fn blocks(&self) -> &[DocumentBlock] {
        &self.blocks
    }
    pub fn markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    /// Replace a loaded document and clear its local history.
    pub fn set_markdown(&mut self, markdown: impl AsRef<str>, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.load(markdown.as_ref());
        self.views.clear();
        self.history.clear();
        self.future.clear();
        self.active = None;
        self.source_mode = None;
        self.menu = None;
        self.slash = None;
        self.edit_group = None;
        match self.theme {
            Some(t) => self.title_input.update(cx, |input, cx| input.set_theme(t, cx)),
            None => self.title_input.update(cx, |input, cx| input.clear_theme(cx)),
        }
        self.ensure_views(cx);
        cx.notify();
    }
}
