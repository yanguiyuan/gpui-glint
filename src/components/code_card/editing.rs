use super::*;

impl CodeCard {
    pub(super) fn remember(&mut self) {
        self.history.push(Snapshot {
            content: self.content.clone(),
            selection: self.selected_range.clone(),
        });
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        self.future.clear();
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn restore(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.content = snapshot.content;
        self.selected_range = snapshot.selection;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(cx);
    }

    pub(super) fn newline(&mut self, _: &Newline, _window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn soft_newline(&mut self, _: &SoftNewline, _: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let start = self.content[..cursor].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = self.content[start..cursor]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.replace_selection(&format!("\n{indent}"), cx);
    }

    pub(super) fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        if self.handle_completion_key("tab", cx) {
            return;
        }
        self.replace_selection("    ", cx);
    }

    pub(super) fn continue_after(&mut self, _: &Continue, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(CodeCardEvent::ContinueAfter);
    }

    pub(super) fn vertical(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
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

    pub(super) fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        if self.handle_completion_key("up", cx) {
            return;
        }
        self.vertical(false, false, cx);
    }
    pub(super) fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        if self.handle_completion_key("down", cx) {
            return;
        }
        self.vertical(true, false, cx);
    }
    pub(super) fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_window(window, cx);
        self.vertical(false, true, cx);
    }
    pub(super) fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn offset_from_utf16(&self, offset: usize) -> usize {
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

    pub(super) fn offset_to_utf16(&self, offset: usize) -> usize {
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

    pub(super) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub(super) fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    pub(super) fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    pub(super) fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.content.len())
    }

    pub(super) fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.navigation_anchor = None;
        self.extra_selections.clear();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reveal_cursor = true;
        cx.notify();
    }

    pub(super) fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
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

    pub(super) fn replace_selection(&mut self, text: &str, cx: &mut Context<Self>) {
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

    pub(super) fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, cx);
    }

    pub(super) fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, cx);
    }

    pub(super) fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    pub(super) fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    pub(super) fn expand_selection(&mut self, _: &ExpandSelection, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.selected_range.clone();
        let next = crate::components::selection_expand::expand(&self.content, current.clone());
        if next != current {
            self.selection_history.push(current);
            self.selected_range = next;
            self.selection_reversed = false;
            self.reveal_cursor = true;
            cx.notify();
        }
    }

    pub(super) fn shrink_selection(&mut self, _: &ShrinkSelection, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    pub(super) fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.content[..self.cursor_offset()]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        self.move_to(start, cx);
    }

    pub(super) fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn apply_multi_cursor_edit(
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

    pub(super) fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_selection("", cx);
    }

    pub(super) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_selection(&text.replace("\r\n", "\n"), cx);
        }
    }

    pub(super) fn copy_selection_range(&self) -> Range<usize> {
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

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace_selection("", cx);
        }
    }

    pub(super) fn on_mouse_down(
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

    pub(super) fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn link_url_at(&self, position: gpui::Point<Pixels>) -> Option<String> {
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
        for (range, url) in rich.icon_links() {
            let link = range.start;
            if link < *start || link >= end {
                continue;
            }
            let web = is_web_link(url);
            let Some(icon) = (if web {
                web_link_icon_bounds(
                    line,
                    link - *start,
                    rich.icon_slot(link),
                    bounds.origin,
                    bounds.size.height,
                )
            } else {
                link_icon_bounds(
                    line,
                    link - *start,
                    rich.icon_slot(link),
                    bounds.origin,
                    bounds.size.height,
                )
            }) else {
                continue;
            };
            if web {
                let left = icon.left() - bounds.left();
                let right = icon.right() - bounds.left();
                if x >= left && x <= right && position.y >= icon.top() && position.y <= icon.bottom()
                {
                    return Some(url.to_owned());
                }
            } else {
                // A circular hit area matches the drawn glyph inside the slot.
                let center = icon.center() - bounds.origin;
                let radius: f32 = (icon.size.width / 2.).into();
                let dx: f32 = (x - center.x).into();
                let dy: f32 = (position.y - bounds.top() - center.y).into();
                if dx * dx + dy * dy <= radius * radius {
                    return Some(url.to_owned());
                }
            }
        }
        None
    }

    pub(super) fn on_mouse_move(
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

    pub(super) fn index_for_mouse_position(&self, position: gpui::Point<Pixels>) -> usize {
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
