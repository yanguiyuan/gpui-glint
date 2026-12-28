use super::*;

impl EntityInputHandler for PromptEditor {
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
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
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
        cx.notify();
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
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        )
        .into();
        self.marked_range =
            (!new_text.is_empty()).then_some(range.start..range.start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .map(|new_range| new_range.start + range.start..new_range.end + range.start)
            .unwrap_or_else(|| {
                let cursor = range.start + new_text.len();
                cursor..cursor
            });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // The IME may ask for the caret rect before the first paint, so shape
        // fresh lines instead of trusting the cache.
        let line_height = self.line_height();
        let lines = self.shaped_lines(window);
        let caret = self.caret_point(&lines, line_height);
        Some(Bounds::from_corners(
            point(bounds.left() + caret.x, bounds.top() + caret.y),
            point(
                bounds.left() + caret.x + px(2.),
                bounds.top() + caret.y + line_height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.offset_to_utf16(self.index_for_mouse_position(point)))
    }
}

struct PromptEditorElement {
    input: Entity<PromptEditor>,
}

struct PromptEditorPrepaint {
    lines: Vec<EditorLine>,
    placeholder: Option<gpui::ShapedLine>,
    cursor: Option<gpui::PaintQuad>,
    selections: Vec<gpui::PaintQuad>,
    references: Vec<gpui::PaintQuad>,
    icons: Vec<(Bounds<Pixels>, crate::components::Icon, u32)>,
    hitboxes: Vec<(Bounds<Pixels>, SharedString)>,
}

impl IntoElement for PromptEditorElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PromptEditorElement {
    type RequestLayoutState = ();
    type PrepaintState = PromptEditorPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let input = self.input.read(cx);
        let cached_rows = PromptEditor::total_rows(&input.lines);
        let logical_rows = input.content.split('\n').count();
        let rows = cached_rows.max(logical_rows).max(input.min_rows);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (rows as f32 * input.line_height()).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let theme = crate::theme::resolve_theme(input.theme, cx);
        let line_height = input.line_height();
        let font_size = px(input.font_size);
        let focused = input.focus_handle.is_focused(window);
        let style = window.text_style();
        let base_color = style.color;
        let placeholder_color = rgb(theme.tokens().text_muted);
        let selection_color = if focused {
            rgb(theme.tokens().accent)
        } else {
            rgb(theme.tokens().border_subtle)
        };

        let mut lines = Vec::new();
        let mut selections = Vec::new();
        let mut reference_backgrounds = Vec::new();
        let mut reference_hitboxes = Vec::new();
        let mut reference_icons = Vec::new();
        let references: Vec<_> = input
            .reference_styles
            .iter()
            .flat_map(|(token, icon, color)| {
                input
                    .content
                    .match_indices(token.as_ref())
                    .filter(|(start, _)| {
                        (*start == 0
                            || input.content[..*start]
                                .chars()
                                .next_back()
                                .is_some_and(char::is_whitespace))
                            && input.content[*start + token.len()..]
                                .chars()
                                .next()
                                .is_none_or(|c| c.is_whitespace() || ",，。;；)]}".contains(c))
                    })
                    .map(move |(start, _)| (start..start + token.len(), *icon, *color))
            })
            .collect();
        let mut placeholder = None;
        let cursor = if input.content.is_empty() {
            let run = TextRun {
                letter_spacing: None,
                len: input.placeholder.len(),
                font: style.font(),
                color: gpui::rgb_to_hsla(placeholder_color),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                window
                    .text_system()
                    .shape_line(input.placeholder.clone(), font_size, &[run], None);
            placeholder = Some(line);
            focused.then(|| {
                fill(
                    Bounds::new(
                        point(bounds.left(), bounds.top()),
                        size(px(1.5), line_height),
                    ),
                    rgb(theme.tokens().accent),
                )
            })
        } else {
            let selected = input.selected_range.clone();
            let marked = input.marked_range.clone();
            let mut mentions =
                mention_ranges(&input.content, &input.highlights, theme.tokens().accent);
            for (range, _, color) in &references {
                mentions.retain(|(old, _)| old.end <= range.start || old.start >= range.end);
                mentions.push((range.clone(), *color));
            }
            let mut rows_above = 0usize;
            let wrap_width = bounds.size.width.max(px(1.));
            let mut line_start = 0usize;
            for piece in input.content.split('\n') {
                let start = line_start;
                line_start += piece.len() + 1;
                let piece_len = piece.len();
                let mut boundaries = vec![0, piece_len];
                for (range, _, _) in &references {
                    if range.start >= start && range.start < start + piece_len {
                        boundaries.push(range.start - start);
                        boundaries.push(range.start - start + 1);
                    }
                }
                boundaries.extend(mentions.iter().flat_map(|(range, _)| {
                    [
                        range.start.saturating_sub(start).min(piece_len),
                        range.end.saturating_sub(start).min(piece_len),
                    ]
                }));
                if focused {
                    boundaries.extend([
                        selected.start.saturating_sub(start).min(piece_len),
                        selected.end.saturating_sub(start).min(piece_len),
                    ]);
                    if let Some(marked_range) = &marked {
                        boundaries.extend([
                            marked_range.start.saturating_sub(start).min(piece_len),
                            marked_range.end.saturating_sub(start).min(piece_len),
                        ]);
                    }
                }
                boundaries.sort_unstable();
                boundaries.dedup();
                let runs: Vec<TextRun> = boundaries
                    .windows(2)
                    .map(|window_range| {
                        let run_start = start + window_range[0];
                        let is_selected =
                            focused && run_start >= selected.start && run_start < selected.end;
                        let mention_color = mentions
                            .iter()
                            .find(|(range, _)| run_start >= range.start && run_start < range.end)
                            .map(|(_, color)| *color);
                        let color = if references
                            .iter()
                            .any(|(range, _, _)| run_start == range.start)
                        {
                            gpui::rgb_to_hsla(gpui::rgba(0x00000000))
                        } else if is_selected {
                            gpui::rgb_to_hsla(rgb(0xffffff))
                        } else if let Some(mention) = mention_color {
                            gpui::rgb_to_hsla(rgb(mention))
                        } else {
                            base_color
                        };
                        let composing = marked.as_ref().is_some_and(|marked_range| {
                            run_start >= marked_range.start && run_start < marked_range.end
                        });
                        TextRun {
                            letter_spacing: None,
                            len: window_range[1] - window_range[0],
                            font: style.font(),
                            color,
                            underline: composing.then_some(UnderlineStyle {
                                color: Some(color),
                                thickness: px(1.),
                                wavy: false,
                            }),
                            background_color: None,
                            strikethrough: None,
                        }
                    })
                    .collect();
                let runs = if runs.is_empty() {
                    vec![TextRun {
                        letter_spacing: None,
                        len: 0,
                        font: style.font(),
                        color: base_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }]
                } else {
                    runs
                };
                if let Ok(wrapped_lines) = window.text_system().shape_text(
                    piece.to_string(),
                    font_size,
                    &runs,
                    Some(wrap_width),
                    None,
                ) {
                    for wrapped in wrapped_lines {
                        lines.push(EditorLine { start, wrapped });
                    }
                }
            }

            let mut row_offset = 0usize;
            for line in &lines {
                for (range, icon, color) in &references {
                    let from = range.start.max(line.start);
                    let to = range.end.min(line.start + line.wrapped.len());
                    if from >= to {
                        continue;
                    }
                    let first = line
                        .wrapped
                        .position_for_index(from - line.start, line_height)
                        .unwrap_or(point(px(0.), px(0.)));
                    let last = line
                        .wrapped
                        .position_for_index(to - line.start, line_height)
                        .unwrap_or(first);
                    let first_row = (first.y / line_height) as usize;
                    let last_row = (last.y / line_height) as usize;
                    for row in first_row..=last_row {
                        let left = if row == first_row { first.x } else { px(0.) };
                        let right = if row == last_row {
                            last.x
                        } else {
                            line.wrapped
                                .unwrapped_layout
                                .x_for_index(PromptEditor::row_end_index(line, row))
                                - line
                                    .wrapped
                                    .unwrapped_layout
                                    .x_for_index(PromptEditor::row_start_index(line, row))
                        };
                        if right > left {
                            reference_hitboxes.push((
                                Bounds::new(
                                    point(
                                        bounds.left() + left - px(1.),
                                        bounds.top()
                                            + (row_offset + row) as f32 * line_height
                                            + px(1.),
                                    ),
                                    size(right - left + px(2.), line_height - px(2.)),
                                ),
                                SharedString::from(input.content[range.clone()].to_owned()),
                            ));
                            reference_backgrounds.push(
                                fill(
                                    Bounds::new(
                                        point(
                                            bounds.left() + left - px(1.),
                                            bounds.top()
                                                + (row_offset + row) as f32 * line_height
                                                + px(1.),
                                        ),
                                        size(right - left + px(2.), line_height - px(2.)),
                                    ),
                                    gpui::rgba((*color << 8) | 0x18),
                                )
                                .corner_radii(px(4.)),
                            );
                        }
                    }
                    if from == range.start {
                        let icon_size = px(11.);
                        reference_icons.push((
                            Bounds::new(
                                point(
                                    bounds.left() + first.x,
                                    bounds.top()
                                        + row_offset as f32 * line_height
                                        + first.y
                                        + (line_height - icon_size) / 2.,
                                ),
                                size(icon_size, icon_size),
                            ),
                            *icon,
                            *color,
                        ));
                    }
                }
                row_offset += line.wrapped.wrap_boundaries.len() + 1;
            }

            if focused && !input.selected_range.is_empty() {
                for line in lines.iter() {
                    let rows = line.wrapped.wrap_boundaries.len() + 1;
                    let start_byte = line.start;
                    let end_byte = line.start + line.wrapped.len();
                    let selection_start = selected.start.clamp(start_byte, end_byte);
                    let selection_end = selected.end.clamp(start_byte, end_byte);
                    if selection_start < selection_end {
                        let local_start = selection_start - start_byte;
                        let local_end = selection_end - start_byte;
                        let layout: &LineLayout = &line.wrapped.unwrapped_layout;
                        let first = line
                            .wrapped
                            .position_for_index(local_start, line_height)
                            .unwrap_or(point(px(0.), px(0.)));
                        let last = line
                            .wrapped
                            .position_for_index(local_end, line_height)
                            .unwrap_or(point(px(0.), px(0.)));
                        let first_row = (first.y / line_height) as usize;
                        let last_row = (last.y / line_height) as usize;
                        for row in first_row..=last_row {
                            let row_left = if row == first_row { first.x } else { px(0.) };
                            let row_right = if row == last_row {
                                last.x
                            } else {
                                let row_start_byte = PromptEditor::row_start_index(line, row);
                                let row_end_byte = PromptEditor::row_end_index(line, row);
                                layout.x_for_index(row_end_byte)
                                    - layout.x_for_index(row_start_byte)
                            };
                            if row_right > row_left {
                                let y = bounds.top() + ((rows_above + row) as f32) * line_height;
                                selections.push(fill(
                                    Bounds::new(
                                        point(bounds.left() + row_left, y),
                                        size(row_right - row_left, line_height),
                                    ),
                                    selection_color,
                                ));
                            }
                        }
                    }
                    rows_above += rows;
                }
            }

            if focused && input.selected_range.is_empty() {
                let caret = input.caret_point(&lines, line_height);
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + caret.x, bounds.top() + caret.y),
                        size(px(1.5), line_height),
                    ),
                    rgb(theme.tokens().accent),
                ))
            } else {
                None
            }
        };

        PromptEditorPrepaint {
            lines,
            placeholder,
            cursor,
            selections,
            references: reference_backgrounds,
            icons: reference_icons,
            hitboxes: reference_hitboxes,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for background in prepaint.references.drain(..) {
            window.paint_quad(background);
        }
        for selection in prepaint.selections.drain(..) {
            window.paint_quad(selection);
        }
        let line_height = self.input.read(cx).line_height();
        if let Some(placeholder) = prepaint.placeholder.take() {
            placeholder
                .paint(
                    bounds.origin,
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
        }
        let mut rows_above = 0usize;
        for line in &prepaint.lines {
            let origin = point(
                bounds.left(),
                bounds.top() + (rows_above as f32) * line_height,
            );
            line.wrapped
                .paint(origin, line_height, TextAlign::Left, None, window, cx)
                .ok();
            rows_above += line.wrapped.wrap_boundaries.len() + 1;
        }
        for (bounds, icon, color) in prepaint.icons.drain(..) {
            let _ = window.paint_svg(
                bounds,
                format!("glint-ui/icons/{}.svg", icon.name()).into(),
                None,
                gpui::TransformationMatrix::unit(),
                gpui::rgb_to_hsla(rgb(color)),
                cx,
            );
        }
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let lines = std::mem::take(&mut prepaint.lines);
        let hitboxes = std::mem::take(&mut prepaint.hitboxes);
        self.input.update(cx, |input, _cx| {
            input.last_bounds = Some(bounds);
            input.lines = lines;
            input.reference_hitboxes = hitboxes;
        });
    }
}

impl Render for PromptEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::prelude::FluentBuilder;
        let popup = self
            .hovered_reference
            .as_ref()
            .filter(|_| self.reference_popover_open)
            .and_then(|(token, bounds)| {
                self.reference_previews
                    .iter()
                    .find(|r| r.token == token.as_ref())
                    .map(|r| (r.clone(), *bounds))
            });
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(120., 420.);
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let context_menu = self.context_menu_view(window, cx);
        div()
            .id("prompt-editor")
            .flex_1()
            .min_w_0()
            .flex()
            .key_context("GlassPromptEditor")
            .track_focus(&self.focus_handle)
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.context_menu.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if !hovered {
                    this.delay_close_reference_preview(cx);
                }
            }))
            .line_height(px(self.font_size * 1.5))
            .text_size(px(self.font_size))
            .text_color(rgb(theme.tokens().text))
            .child(PromptEditorElement { input: cx.entity() })
            .when_some(popup, |root, (reference, bounds)| {
                root.child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(point(bounds.left(), bounds.top() - px(8.)))
                            .anchor(gpui::Anchor::BottomLeft)
                            .snap_to_window_with_margin(px(12.))
                            .child(
                                div()
                                    .id("reference-hover-popover")
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                                    .on_hover(cx.listener(|this, hovered, _, cx| {
                                        this.reference_popover_hovered = *hovered;
                                        if *hovered {
                                            this.reference_close_task = None;
                                        } else {
                                            this.delay_close_reference_preview(cx);
                                        }
                                    }))
                                    .child(crate::components::reference_preview::reference_preview(
                                        &reference, theme, width,
                                    )),
                            ),
                    )
                    .with_priority(90),
                )
            })
            .children(context_menu)
    }
}
