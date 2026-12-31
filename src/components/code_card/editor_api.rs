use super::*;

impl CodeCard {
    #[cfg(feature = "markdown")]
    pub(crate) fn web_link_icons(mut self, enabled: bool) -> Self {
        self.web_link_icons = enabled;
        self
    }

    #[cfg(all(test, feature = "markdown"))]
    pub(crate) fn web_link_icon_slot_for_test(&self, url: &str) -> Option<(bool, bool, usize)> {
        let rich = self.rich.as_ref()?;
        let (range, _) = rich.web_links().find(|(_, link)| *link == url)?;
        Some((
            self.web_link_icons,
            rich.has_web_link_icons(),
            rich.icon_slot(range.start),
        ))
    }

    #[cfg(feature = "markdown")]
    pub(crate) fn rich_text(mut self, markdown: &str) -> Self {
        let rich = RichText::parse_with_web_link_icons(markdown, self.web_link_icons);
        self.content = rich.text.clone().into();
        self.selected_range = self.content.len()..self.content.len();
        self.rich = Some(rich);
        self.prose = true;
        self
    }

    /// Project root used to expand relative link destinations for tooltips.
    #[cfg(feature = "markdown")]
    pub(crate) fn link_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.link_root = root;
        self
    }

    /// Fallback roots searched when a relative link does not exist under `link_root`.
    #[cfg(feature = "markdown")]
    pub(crate) fn link_fallback_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.link_fallback_roots = roots;
        self
    }

    #[cfg(feature = "markdown")]
    pub(crate) fn set_link_fallback_roots(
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
    pub(crate) fn sync_rich_text(&mut self, markdown: &str, cx: &mut Context<Self>) {
        let rich = RichText::parse_with_web_link_icons(markdown, self.web_link_icons);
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
    pub(super) fn apply_format(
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
    pub(super) fn rich_bold(&mut self, _: &RichBold, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown")]
        self.apply_format(Some(Format::Bold), window, cx);
        #[cfg(not(feature = "markdown"))]
        let _ = (window, cx);
    }
    pub(super) fn rich_italic(&mut self, _: &RichItalic, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn is_line_selected(&self, line: usize) -> bool {
        self.selected_lines
            .is_some_and(|(start, end)| start <= line && line <= end)
    }

    pub(super) fn source_line_count(&self) -> usize {
        self.source_ranges().map_or_else(
            || 1 + self.content.bytes().filter(|&b| b == b'\n').count(),
            |ranges| ranges.len().max(1),
        )
    }

    pub(super) fn normalize_line_range(&self, start: usize, end: usize) -> Option<(usize, usize)> {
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

    pub(super) fn source_ranges(&self) -> Option<&[Range<usize>]> {
        self.viewport_cache
            .as_ref()
            .filter(|cache| cache.key.content == self.content)
            .map(|cache| cache.ranges.as_slice())
    }

    pub(super) fn source_line_at_offset(&self, offset: usize) -> usize {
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

    pub(crate) fn restore_position(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        self.reveal_line(line, cx);
        let start = self.source_line_start(line);
        let rest = &self.content[start..];
        let end = rest.find('\n').unwrap_or(rest.len());
        let offset = start + rest.floor_char_boundary(column.min(end));
        self.move_to(offset, cx);
        self.pending_reveal = Some(offset..offset);
    }

    pub(super) fn source_line_start(&self, line: usize) -> usize {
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

    pub(super) fn active_vertical_scroll(&self) -> ScrollHandle {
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

    /// Optional per-line click targets (e.g. commit hashes for inline git blame).
    /// When `Some(target)` is present for a line, its annotation becomes clickable and emits
    /// [`CodeCardEvent::LineAnnotationClicked`].
    pub fn set_line_annotation_targets(
        &mut self,
        content: &str,
        targets: Vec<Option<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            if self.line_annotation_targets.take().is_some() {
                cx.notify();
            }
            return;
        }
        self.line_annotation_targets = Some((content.to_owned().into(), Rc::new(targets)));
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

    pub(super) fn can_format(&self) -> bool {
        self.format_action
            && !self.read_only
            && self
                .external_formatter
                .unwrap_or_else(|| crate::components::code_format::supported(&self.language))
    }

    pub(super) fn format_document(&mut self, cx: &mut Context<Self>) {
        self.context_menu = None;
        if self.external_formatter == Some(true) {
            cx.emit(CodeCardEvent::FormatRequested);
        } else if self.can_format()
            && let Some(formatted) = crate::components::code_format::format(&self.language, &self.content)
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
        self.theme = Some(theme);
        self.dark_override = None;
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        let changed = self.theme != Some(theme) || self.dark_override.is_some();
        self.theme = Some(theme);
        self.dark_override = None;
        #[cfg(feature = "markdown")]
        if let Some(editor) = &self.link_editor {
            editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
        }
        if changed {
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        let changed = self.theme.take().is_some() | self.dark_override.take().is_some();
        #[cfg(feature = "markdown")]
        if let Some(editor) = &self.link_editor {
            editor.update(cx, |editor, cx| editor.clear_theme(cx));
        }
        if changed {
            cx.notify();
        }
    }

    /// Overrides the code editor appearance independently of a surface preset.
    pub fn dark(mut self, value: bool) -> Self {
        self.dark_override = Some(value);
        self
    }

    pub fn set_dark(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.dark_override != Some(value) {
            self.dark_override = Some(value);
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
    pub(crate) fn set_cursor_position(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.move_to(offset.min(self.content.len()), cx);
    }

    #[cfg(feature = "markdown")]
    pub(crate) fn set_document_selection(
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
    pub(crate) fn identifier_source_at(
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
    pub(crate) fn set_source_underline(
        &mut self,
        range: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.source_underline != range {
            self.source_underline = range;
            cx.notify();
        }
    }
    pub(crate) fn mouse_text_hit(&self, position: gpui::Point<Pixels>) -> Option<(f32, usize)> {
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
        if !self.is_json() {
            return None;
        }
        if let Some((cached, valid)) = self.json_valid_cache.borrow().as_ref()
            && std::ptr::eq(cached.as_ptr(), self.content.as_ptr())
            && cached.len() == self.content.len()
        {
            return Some(*valid);
        }
        let valid = crate::components::json_folding::is_valid_json(&self.content);
        *self.json_valid_cache.borrow_mut() = Some((self.content.clone(), valid));
        Some(valid)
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

    pub(super) fn is_json(&self) -> bool {
        self.language.eq_ignore_ascii_case("json")
    }

    /// JSON folds by structure, Markdown by heading, other source by indentation.
    pub(super) fn is_foldable(&self) -> bool {
        let mut buf = [0u8; 16];
        !matches!(
            crate::ascii::lower_stack(&self.language, &mut buf),
            Some("" | "text" | "txt" | "plain" | "plaintext")
        )
    }
}
