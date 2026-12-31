use super::*;

impl CodeCard {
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
    pub(super) fn toggle_json_fold(&mut self, line: usize, cx: &mut Context<Self>) {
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

    pub(super) fn resolved_references(&mut self) -> Rc<Vec<TextReference>> {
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

    pub(super) fn effective_theme(&self, cx: &gpui::App) -> ThemePreset {
        let base = crate::theme::resolve_theme(self.theme, cx);
        match self.dark_override {
            None => base,
            Some(true) => {
                if base.is_dark() {
                    base
                } else {
                    ThemePreset::DarkObsidian
                }
            }
            Some(false) => {
                if !base.is_dark() {
                    base
                } else {
                    ThemePreset::Moonstone
                }
            }
        }
    }

    pub(super) fn effective_dark(&self, cx: &gpui::App) -> bool {
        self.effective_theme(cx).is_dark()
    }

    pub(super) fn reference_theme(&self, cx: &gpui::App) -> ThemePreset {
        self.effective_theme(cx)
    }

    pub(super) fn reference_tooltips(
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
                    crate::components::Tooltip::new(div().size_full(), label)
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
    pub(super) fn link_tooltips(
        &self,
        rich: &crate::components::rich_text::RichText,
        source_line: (usize, &EditorLine),
        inset: Pixels,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let (start, line) = source_line;
        let end = start + line.len();
        let label_color = self.effective_theme(cx);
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
                let overlay = crate::components::Tooltip::new(div().size_full(), label)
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

    pub(super) fn handle_completion_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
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
    pub(super) fn choose_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn completion_key(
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
    pub(crate) fn wrapped_line_height_for_test(&self, index: usize) -> Option<Pixels> {
        self.last_lines
            .get(index)
            .map(|(_, _, bounds)| bounds.size.height)
    }

    #[cfg(all(test, feature = "markdown"))]
    pub(crate) fn measured_widths(&self) -> (Pixels, Pixels, Pixels) {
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

    pub(super) fn cached_search_matches(&mut self) -> Rc<Vec<Range<usize>>> {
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
                Rc::new(crate::components::search_highlight::match_ranges(
                    &self.content,
                    &self.search_query,
                )),
            ));
        }
        self.search_cache.as_ref().unwrap().2.clone()
    }

    pub(super) fn cached_symbol_occurrences(&mut self, cx: &App) -> Rc<Vec<Range<usize>>> {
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
        self.reveal_search_at_offset(offset, cx)
    }

    #[cfg(test)]
    pub(crate) fn set_selection_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.selected_range = range;
        self.selection_reversed = false;
        cx.notify();
    }

    /// Locate the first match at or after a byte offset in the current content.
    pub fn reveal_search_at_offset(
        &mut self,
        offset: usize,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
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
        self.pending_reveal = Some(range.clone());
        if self.json_folding
            && let Some(cache) = &self.viewport_cache
            && let Some(folds) = &cache.folds
        {
            let line_index = cache
                .ranges
                .partition_point(|line| line.start <= range.start)
                .saturating_sub(1);
            let before = self.collapsed_json.len();
            self.collapsed_json.retain(|start| {
                !folds
                    .get(start)
                    .is_some_and(|fold| *start < line_index && line_index <= fold.end_line)
            });
            if before != self.collapsed_json.len() {
                self.fold_revision = self.fold_revision.wrapping_add(1);
            }
        }
        cx.notify();
        true
    }
}
