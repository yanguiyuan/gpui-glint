use super::*;

impl EntityInputHandler for CodeCard {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if range_utf16.is_none()
            && self.marked_range.is_none()
            && !self.extra_selections.is_empty()
        {
            self.apply_multi_cursor_edit(Some(new_text), cx);
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        if !self.prose
            && active_editor_settings(cx).auto_close_pairs
            && range_utf16.is_none()
            && self.marked_range.is_none()
        {
            // Skip over an already-present closing delimiter right after the caret.
            if range.is_empty()
                && is_closing_delimiter(new_text)
                && self.content[range.start..].starts_with(new_text)
            {
                let next = range.start + new_text.len();
                self.selected_range = next..next;
                self.selection_reversed = false;
                self.reveal_cursor = true;
                cx.notify();
                return;
            }
            // Wrap active selection with matching pair when typing an opening delimiter.
            if !range.is_empty()
                && let Some(close) = opening_pair_close(new_text)
            {
                self.remember();
                self.content = format!(
                    "{}{}{}{}{}",
                    &self.content[..range.start],
                    new_text,
                    &self.content[range.start..range.end],
                    close,
                    &self.content[range.end..]
                )
                .into();
                self.selected_range = (range.start + new_text.len())..(range.end + new_text.len());
                self.marked_range = None;
                self.selection_reversed = false;
                self.changed(cx);
                return;
            }
            // Auto-close empty pair when typing an opening delimiter before whitespace/closer/EOL.
            if range.is_empty()
                && let Some(close) = auto_closing_pair(&self.content, range.start, new_text)
            {
                self.remember();
                self.content = format!(
                    "{}{}{}{}",
                    &self.content[..range.start],
                    new_text,
                    close,
                    &self.content[range.end..]
                )
                .into();
                let cursor = range.start + new_text.len();
                self.selected_range = cursor..cursor;
                self.marked_range = None;
                self.selection_reversed = false;
                self.changed(cx);
                return;
            }
        }
        if self.marked_range.is_none() {
            self.remember();
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        )
        .into();
        let cursor = range.start + new_text.len();
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.selection_reversed = false;
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        if self.read_only {
            return;
        }
        if self.marked_range.is_none() {
            self.remember();
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        )
        .into();
        self.selection_reversed = false;
        self.marked_range =
            (!new_text.is_empty()).then_some(range.start..range.start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| utf16_range(new_text, range))
            .map(|new_range| new_range.start + range.start..new_range.end + range.start)
            .unwrap_or_else(|| {
                let cursor = range.start + new_text.len();
                cursor..cursor
            });
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.activate_window(window, _cx);
        let range = self.range_from_utf16(&range_utf16);
        let (start, line, bounds) = self
            .last_lines
            .iter()
            .rev()
            .find(|(start, _, _)| *start <= range.start)?;
        let start_pos = line.position_for_index(range.start - start, px(LINE_HEIGHT));
        let end_pos =
            line.position_for_index((range.end - start).min(line.len()), px(LINE_HEIGHT));
        Some(Bounds::from_corners(
            bounds.origin + start_pos,
            bounds.origin + point(end_pos.x, end_pos.y + px(LINE_HEIGHT)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.activate_window(window, _cx);
        Some(self.offset_to_utf16(self.index_for_mouse_position(point)))
    }
}
