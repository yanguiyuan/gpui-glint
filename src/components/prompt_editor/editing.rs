use super::*;

impl PromptEditor {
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

    pub(super) fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(true, window, cx);
    }

    pub(super) fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(false, window, cx);
    }

    pub(super) fn move_vertical(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.shaped_lines(window);
        if lines.is_empty() {
            return;
        }
        let line_height = self.line_height();
        let caret = self.caret_point(&lines, line_height);
        let target_y = if up {
            caret.y - line_height
        } else {
            caret.y + line_height
        };
        let rows_total = Self::total_rows(&lines) as f32 * line_height;
        if target_y < px(0.) {
            self.move_to(0, cx);
            return;
        }
        if target_y >= rows_total {
            self.move_to(self.content.len(), cx);
            return;
        }
        let mut rows_above = 0usize;
        for (index, line) in lines.iter().enumerate() {
            let rows = line.wrapped.wrap_boundaries.len() + 1;
            let top = (rows_above as f32) * line_height;
            let is_last = index == lines.len() - 1;
            if target_y < top + (rows as f32) * line_height || is_last {
                let local_y = target_y - top;
                let local = line
                    .wrapped
                    .closest_index_for_position(point(caret.x, local_y), line_height)
                    .unwrap_or_else(|closest| closest);
                self.move_to((line.start + local).min(self.content.len()), cx);
                return;
            }
            rows_above += rows;
        }
    }

    pub(super) fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    pub(super) fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.select_vertical(true, window, cx);
    }

    pub(super) fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.select_vertical(false, window, cx);
    }

    pub(super) fn select_vertical(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let anchor = self.cursor_offset();
        self.move_vertical(up, window, cx);
        if self.selected_range.is_empty() {
            self.selected_range = anchor..self.cursor_offset();
            self.selection_reversed = self.cursor_offset() < anchor;
            if self.selection_reversed {
                self.selected_range = self.cursor_offset()..anchor;
            }
            cx.notify();
        }
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    pub(super) fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.shaped_lines(window);
        let start = Self::locate(&lines, self.cursor_offset())
            .map(|(line, _, _)| line.start)
            .unwrap_or(0);
        self.move_to(start, cx);
    }

    pub(super) fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.shaped_lines(window);
        let end = Self::locate(&lines, self.cursor_offset())
            .map(|(line, _, _)| line.start + line.wrapped.len())
            .unwrap_or(self.content.len());
        self.move_to(end, cx);
    }

    pub(super) fn reference_token_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = self
            .reference_styles
            .iter()
            .flat_map(|(token, _, _)| {
                let token = token.as_ref();
                self.content
                    .match_indices(token)
                    .filter(move |(start, _)| {
                        (*start == 0
                            || self.content[..*start]
                                .chars()
                                .next_back()
                                .is_some_and(char::is_whitespace))
                            && self.content[*start + token.len()..]
                                .chars()
                                .next()
                                .is_none_or(|c| c.is_whitespace() || ",，。;；)]}".contains(c))
                    })
                    .map(move |(start, _)| start..start + token.len())
            })
            .collect();
        ranges.sort_by_key(|r| (r.start, r.end));
        ranges
    }

    pub(super) fn backspace_reference_range(&self, cursor: usize) -> Option<Range<usize>> {
        self.reference_token_ranges().into_iter().find_map(|range| {
            if range.start < cursor && cursor <= range.end {
                Some(range)
            } else if range.end + 1 == cursor
                && self.content.as_bytes().get(range.end) == Some(&b' ')
            {
                Some(range.start..cursor)
            } else {
                None
            }
        })
    }

    pub(super) fn delete_reference_range(&self, cursor: usize) -> Option<Range<usize>> {
        self.reference_token_ranges().into_iter().find_map(|range| {
            if range.start <= cursor && cursor < range.end {
                let end = if self.content.as_bytes().get(range.end) == Some(&b' ') {
                    range.end + 1
                } else {
                    range.end
                };
                Some(range.start..end)
            } else {
                None
            }
        })
    }

    pub(super) fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            if let Some(range) = self.backspace_reference_range(cursor) {
                self.selected_range = range;
                self.selection_reversed = false;
            } else {
                self.select_to(self.previous_boundary(cursor), cx);
            }
        }
        self.replace_selection("", cx);
    }

    pub(super) fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            if let Some(range) = self.delete_reference_range(cursor) {
                self.selected_range = range;
                self.selection_reversed = false;
            } else {
                self.select_to(self.next_boundary(cursor), cx);
            }
        }
        self.replace_selection("", cx);
    }

    pub(super) fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        self.replace_selection("\n", cx);
    }

    pub(super) fn paste(&mut self, _: &Paste, _window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(image) = macos_pasteboard::image_source(_window) {
            self.paste_images(async move { image.read() }, None, cx);
            return;
        }

        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let has_images = item.entries().iter().any(|entry| {
            matches!(
                entry,
                ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_)
            )
        });
        if !has_images {
            if let Some(text) = item.text() {
                self.paste_text(&text, cx);
            }
            return;
        }
        let fallback_text = item.text();
        self.paste_images(async move { clipboard_images(item) }, fallback_text, cx);
    }

    pub(super) fn paste_images(
        &mut self,
        read: impl Future<Output = Result<Vec<PastedImage>, String>> + Send + 'static,
        fallback_text: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let read = cx.background_executor().spawn(read);
        self.paste_task = Some(cx.spawn(async move |weak, cx| {
            let result = read.await;
            let _ = weak.update(cx, |this, cx| match result {
                Ok(images) if !images.is_empty() => cx.emit(PromptEditorEvent::ImagePasted(images)),
                Err(error) => cx.emit(PromptEditorEvent::PasteFailed(error.into())),
                _ => {
                    if let Some(text) = fallback_text {
                        this.paste_text(&text, cx);
                    }
                }
            });
        }));
    }

    pub(super) fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if !self.attach_long_pastes || (text.chars().count() <= 2000 && text.lines().count() <= 20)
        {
            self.replace_selection(&text, cx);
            return;
        }
        let mut number = 1;
        let reference = loop {
            let mut reference =
                crate::components::ComposerReference::pasted_text(format!("粘贴文本-{number}.txt"), &text);
            reference.token = reference.label();
            if !self.content.contains(&reference.token)
                && !self
                    .reference_previews
                    .iter()
                    .any(|r| r.token == reference.token)
            {
                break reference;
            }
            number += 1;
        };
        let prefix = if self.content[..self.selected_range.start]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace())
        {
            " "
        } else {
            ""
        };
        self.replace_selection(&format!("{prefix}{} ", reference.token), cx);
        self.reference_styles.push((
            reference.token.clone().into(),
            reference.icon(),
            crate::theme::resolve_theme(self.theme, cx).palette().accent,
        ));
        self.reference_previews.push(reference.clone());
        cx.emit(PromptEditorEvent::TextAttached(reference));
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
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
        self.context_menu = None;
        self.close_reference_preview(cx);
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        let offset = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    pub(super) fn apply_text_transform(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            return;
        }
        let range = self.selected_range.clone();
        let Some(selected) = self.content.get(range.clone()) else {
            return;
        };
        let Ok(formatted) = crate::text_transform::apply(id, selected) else {
            return;
        };
        if formatted == selected {
            return;
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            formatted,
            &self.content[range.end..]
        )
        .into();
        let end = range.start + formatted.len();
        self.selected_range = range.start..end;
        self.marked_range = None;
        self.selection_reversed = false;
        cx.notify();
    }

    pub(super) fn context_menu_entries(&self, cx: &Context<Self>) -> Vec<crate::components::PopupMenuEntry> {
        use crate::components::{PopupMenuAction, PopupMenuEntry};

        let selected = !self.selected_range.is_empty();
        let mut items: Vec<PopupMenuEntry> = vec![
            PopupMenuAction::in_context("prompt-editor-cut", "剪切", cx, |this, window, cx| {
                this.context_menu = None;
                this.cut(&Cut, window, cx);
            })
            .enabled(selected)
            .command_key('x')
            .into(),
            PopupMenuAction::in_context("prompt-editor-copy", "复制", cx, |this, window, cx| {
                this.context_menu = None;
                this.copy(&Copy, window, cx);
                cx.notify();
            })
            .enabled(selected)
            .command_key('c')
            .into(),
            PopupMenuAction::in_context("prompt-editor-paste", "粘贴", cx, |this, window, cx| {
                this.context_menu = None;
                this.paste(&Paste, window, cx);
            })
            .command_key('v')
            .into(),
            PopupMenuEntry::Separator,
            PopupMenuAction::in_context(
                "prompt-editor-select-all",
                "全选",
                cx,
                |this, window, cx| {
                    this.context_menu = None;
                    this.select_all(&SelectAll, window, cx);
                },
            )
            .command_key('a')
            .into(),
        ];
        if selected
            && let Some(selected_text) = self.content.get(self.selected_range.clone())
        {
            let transforms = crate::text_transform::list_for_text(selected_text);
            if !transforms.is_empty() {
                items.push(PopupMenuEntry::Separator);
                for transform in transforms {
                    let transform_id = transform.id.clone();
                    let action_id = format!("prompt-editor-transform-{}", transform.id);
                    items.push(
                        PopupMenuAction::in_context(
                            action_id,
                            transform.title,
                            cx,
                            move |this, _, cx| {
                                this.context_menu = None;
                                this.apply_text_transform(&transform_id, cx);
                            },
                        )
                        .into(),
                    );
                }
            }
        }
        items
    }

    pub(super) fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let (owner, position) = self.context_menu?;
        if owner != window.window_handle().window_id() {
            return None;
        }
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let menu = crate::components::context_menu_surface_with_preferences(
            "prompt-editor-context-menu",
            theme,
            240.,
            cx,
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.context_menu = None;
            cx.notify();
        }))
        .children(
            self.context_menu_entries(cx)
                .into_iter()
                .map(|entry| entry.render(theme)),
        );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    pub(super) fn on_context_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_reference_preview(cx);
        window.focus(&self.focus_handle, cx);
        let offset = self.index_for_mouse_position(event.position);
        if !self.selected_range.contains(&offset) {
            self.move_to(offset, cx);
        }
        let items = self.context_menu_entries(cx);
        self.context_menu = None;
        if !crate::components::open_context_popup(items, event.position, window, cx) {
            self.context_menu = Some((window.window_handle().window_id(), event.position));
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    pub(super) fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
            return;
        }
        if self.reference_popover_hovered {
            return;
        }
        let hit = self
            .reference_hitboxes
            .iter()
            .find(|(bounds, token)| {
                bounds.contains(&event.position)
                    && self
                        .reference_previews
                        .iter()
                        .any(|r| r.token == token.as_ref())
            })
            .cloned();
        let Some((bounds, token)) = hit else {
            self.delay_close_reference_preview(cx);
            return;
        };
        self.reference_close_task = None;
        if self
            .hovered_reference
            .as_ref()
            .is_some_and(|(old, _)| old == &token)
        {
            return;
        }
        self.hovered_reference = Some((token.clone(), bounds));
        self.reference_popover_open = false;
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(300));
        self.reference_hover_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .hovered_reference
                    .as_ref()
                    .is_some_and(|(old, _)| old == &token)
                {
                    this.reference_popover_open = true;
                    cx.emit(PromptEditorEvent::ReferenceHovered(token.clone()));
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}
