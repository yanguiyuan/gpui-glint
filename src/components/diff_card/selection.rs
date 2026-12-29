use super::*;

impl DiffCard {
    pub(super) fn finish_selection(&mut self) {
        if let Some(selection) = &mut self.selection {
            selection.dragging = false;
        }
    }

    pub(super) fn handle_selection_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key == "c"
            && (key.modifiers.control || key.modifiers.platform)
            && !key.modifiers.alt
            && !key.modifiers.shift
            && let Some(text) = self.selected_text()
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            cx.stop_propagation();
        }
    }

    pub(super) fn handle_selection_mouse_down(
        &mut self,
        hits: &DiffTextHits,
        event: &gpui::MouseDownEvent,
        selection_focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = ClickSelectionMode::from_click_count(event.click_count);
        self.selection =
            hit_diff_text(hits, event.position, None).map(|(old, (row, offset), source)| {
                selection_focus.focus(window, cx);
                let unit = DiffSelection::unit_for(row, offset, &source, mode);
                if mode == ClickSelectionMode::Char
                    && event.modifiers.shift
                    && let Some(existing) = &self.selection
                    && existing.old == old
                {
                    DiffSelection {
                        old,
                        anchor: existing.anchor,
                        head: unit,
                        mode: ClickSelectionMode::Char,
                        dragging: true,
                    }
                } else {
                    DiffSelection {
                        old,
                        anchor: unit,
                        head: unit,
                        mode,
                        dragging: true,
                    }
                }
            });
        cx.notify();
    }

    pub(super) fn handle_selection_mouse_move(
        &mut self,
        hits: &DiffTextHits,
        event: &gpui::MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = &mut self.selection
            && selection.dragging
            && let Some((_, (row, offset), source)) =
                hit_diff_text(hits, event.position, Some(selection.old))
        {
            let unit = DiffSelection::unit_for(row, offset, &source, selection.mode);
            if selection.head != unit {
                selection.head = unit;
                cx.notify();
            }
        }
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let selection = self.selection.as_ref()?;
        if selection.is_empty() {
            return None;
        }
        let (start, end) = selection.span();
        if self.diff_style == DiffStyle::Bridge {
            let bridge = self.bridge.as_ref()?;
            let rows = if selection.old {
                &bridge.left_rows
            } else {
                &bridge.right_rows
            };
            let mut text = String::new();
            for (row_index, row) in (start.0..=end.0).zip(&rows[start.0..=end.0]) {
                let index = match row {
                    bridge::BridgeRow::Line { index, .. } => Some(*index),
                    bridge::BridgeRow::Whitespace { old, new } => {
                        Some(if selection.old { *old } else { *new })
                    }
                    bridge::BridgeRow::Fold { .. } => None,
                };
                if let Some(index) = index {
                    let source = &self.lines[index].text;
                    let range = selection.range(row_index, source.len())?;
                    if row_index != start.0 {
                        text.push('\n');
                    }
                    text.push_str(&source[range]);
                }
            }
            return Some(text);
        }
        let rows = self.rows.as_ref()?;
        let mut text = String::new();
        for (row_index, row) in (start.0..=end.0).zip(&rows[start.0..=end.0]) {
            let index = match row {
                Row::Line(index) | Row::Whitespace(_, index) => Some(*index),
                Row::Pair(old, new) => {
                    if selection.old {
                        *old
                    } else {
                        *new
                    }
                }
                Row::Hunk { .. } => None,
            };
            if let Some(index) = index {
                let source = &self.lines[index].text;
                let range = selection.range(row_index, source.len())?;
                if row_index != start.0 {
                    text.push('\n');
                }
                text.push_str(&source[range]);
            }
        }
        Some(text)
    }

    pub(super) fn line_selection(
        &self,
        hits: &DiffTextHits,
        row: usize,
        old: bool,
        index: usize,
        colors: CodeColors,
    ) -> Option<DiffLineSelection> {
        let source = self.lines[index].text.clone();
        let range = self
            .selection
            .as_ref()
            .filter(|selection| selection.old == old && !selection.is_empty())
            .and_then(|selection| selection.range(row, source.len()));
        Some(DiffLineSelection {
            hits: hits.clone(),
            key: (row, old),
            source,
            range,
            color: colors.selection,
        })
    }

    pub(super) fn shape_diff_row_line(
        &mut self,
        index: usize,
        theme: ThemePreset,
        colors: CodeColors,
        diff_colors: DiffColors,
        wrap_width: Pixels,
        advance: Pixels,
        window: &Window,
    ) -> bool {
        let prev = self.visual_lines_for(index, advance, Some(wrap_width));
        let (display_text, mut runs) = self.line_display_and_runs(index, colors, diff_colors);
        if self.lines[index].kind != DiffLineKind::Deleted
            && let Some(nl) = self.lines[index].new_number
            && let Some(color) = self.annotation_line_color(nl, theme)
        {
            runs = super::line_annotations::apply_annotation_wavy_underline(
                &display_text,
                runs,
                color,
            );
        }
        let shaped = self.ensure_shaped_line(index, &display_text, &runs, Some(wrap_width), window);
        let actual = shaped.visual_lines();
        if actual != prev {
            self.measured_visual_lines.insert(index, actual);
            true
        } else {
            self.measured_visual_lines.entry(index).or_insert(actual);
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn split_cell(
        &mut self,
        index: Option<usize>,
        location: (usize, bool),
        row_height: f32,
        wrap_width: Option<Pixels>,
        hits: &DiffTextHits,
        colors: CodeColors,
        palette: DiffColors,
        theme: ThemePreset,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let owner = cx.entity_id();
        let (row_index, old) = location;
        let mut cell = div()
            .flex_1()
            .min_w_0()
            .h(px(row_height))
            .flex()
            .overflow_hidden();
        let Some(index) = index else {
            let fill = if theme == ThemePreset::DarkMidnight {
                if old {
                    crate::theme::midnight::OPPOSITE_ADDITION
                } else {
                    crate::theme::midnight::OPPOSITE_DELETION
                }
            } else if theme == ThemePreset::JetBrainsDark {
                if old {
                    crate::theme::jetbrains::OPPOSITE_ADDITION
                } else {
                    crate::theme::jetbrains::OPPOSITE_DELETION
                }
            } else if theme == ThemePreset::JetBrainsLight {
                if old {
                    crate::theme::jetbrains::LIGHT_OPPOSITE_ADDITION
                } else {
                    crate::theme::jetbrains::LIGHT_OPPOSITE_DELETION
                }
            } else {
                palette.expander_bg
            };
            return cell.bg(rgb(fill));
        };
        let line = &self.lines[index];
        let old_number = line.old_number;
        let new_number = line.new_number;
        let whitespace_only = self.whitespace_pairs.contains(&index);
        let hidden_whitespace = whitespace_only && self.hide_whitespace;
        let background = if hidden_whitespace {
            None
        } else if whitespace_only {
            Some(palette.whitespace_row)
        } else {
            match line.kind {
                DiffLineKind::Deleted => Some(palette.deleted_row),
                DiffLineKind::Added => Some(palette.added_row),
                DiffLineKind::Context => None,
            }
        };
        let (display_text, mut runs) = self.line_display_and_runs(index, colors, palette);
        if !old
            && let Some(nl) = new_number
            && let Some(color) = self.annotation_line_color(nl, theme)
        {
            runs = super::line_annotations::apply_annotation_wavy_underline(
                &display_text,
                runs,
                color,
            );
        }
        let shaped = wrap_width
            .map(|width| self.ensure_shaped_line(index, &display_text, &runs, Some(width), window));
        cell = cell.when_some(background, |cell, background| cell.bg(rgb(background)));
        let mut cell = cell.child(
            div()
                .w(px(50.))
                .flex_shrink_0()
                .pr(px(10.))
                .text_align(TextAlign::Right)
                .text_size(px(12.))
                .line_height(px(LINE_HEIGHT))
                .text_color(rgb(palette.number))
                .child(
                    (if old { old_number } else { new_number })
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                ),
        );
        if !old && !self.line_annotations.is_empty() {
            cell = cell.child(self.render_annotation_gutter_slot(new_number, "split", cx));
        }
        cell.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .when(self.soft_wrap, |d| d.pr(px(8.)))
                .cursor(gpui::CursorStyle::IBeam)
                .line_height(px(LINE_HEIGHT))
                .child(DiffLineElement {
                    runs,
                    selection: self.line_selection(hits, row_index, old, index, colors),
                    text: display_text,
                    shaped,
                    horizontal: (!self.soft_wrap).then(|| self.horizontal_scroll.clone()),
                    measurement: (!self.soft_wrap).then(|| (self.measured_width.clone(), owner)),
                }),
        )
    }
}
