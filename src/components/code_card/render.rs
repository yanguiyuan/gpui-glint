use super::*;

impl Render for CodeCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activate_window(window, cx);
        let theme = self.effective_theme(cx);
        let dark = theme.is_dark();
        let colors = CodeColors::for_theme(theme);
        let context_menu = self.context_menu_view(window, cx);
        if self.viewport && !self.prose {
            return self
                .render_viewport(window, cx, colors)
                .children(context_menu);
        }
        let refs = self.resolved_references();
        let focused = self.focus_handle.is_focused(window);
        #[cfg(feature = "markdown")]
        let rich_mode = self.rich.is_some();
        #[cfg(not(feature = "markdown"))]
        let rich_mode = false;
        let inherit_style = rich_mode || self.inherit_style;
        let font_size = if inherit_style {
            window.text_style().font_size.to_pixels(window.rem_size())
        } else {
            px(if self.prose { 14. } else { 13. })
        };
        let line_height = if inherit_style {
            // A heading can inherit the paragraph's fixed line height while
            // overriding its font size. Leave room for ascenders/descenders.
            window
                .text_style()
                .line_height_in_pixels(window.rem_size())
                .max(font_size * 1.4)
        } else {
            px(LINE_HEIGHT)
        };
        #[cfg(feature = "markdown")]
        let anchor = self
            .last_lines
            .iter()
            .find(|(start, line, _)| {
                *start <= self.selected_range.start
                    && self.selected_range.start <= *start + line.len()
            })
            .map(|(start, line, bounds)| {
                point(
                    bounds.left() + line.x_for_index(self.selected_range.start - *start),
                    bounds.top() - px(36.),
                )
            });
        let completion_popup = if focused && !self.read_only {
            self.completions
                .active(
                    &self.content,
                    &self.selected_range,
                    self.marked_range.is_some(),
                )
                .and_then(|active| {
                    self.last_lines
                        .iter()
                        .rev()
                        .find(|(start, _, _)| *start <= self.selected_range.end)
                        .map(|(start, line, bounds)| {
                            let position = point(
                                bounds.left()
                                    + line.x_for_index(
                                        (self.selected_range.end - *start).min(line.len()),
                                    ),
                                bounds.bottom() + px(4.),
                            );
                            let owner = cx.entity().downgrade();
                            let dismiss_owner = owner.clone();
                            completion_menu(
                                active,
                                self.completions.selected,
                                position,
                                theme,
                                move |index, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.choose_completion(index, window, cx)
                                    });
                                },
                                move |_, cx| {
                                    let _ = dismiss_owner.update(cx, |this, cx| {
                                        this.completions.dismiss();
                                        cx.notify();
                                    });
                                },
                            )
                        })
                })
        } else {
            None
        };
        self.last_lines.clear();
        let mut font = window.text_style().font();
        if !self.prose {
            font.family = crate::code_font::family();
        }
        let key = LineCacheKey {
            code_font: crate::code_font::family(),
            content: self.content.clone(),
            revision: self.layout_revision,
            language: self.language.clone(),
            font: font.clone(),
            color: window.text_style().color,
            font_size,
            wrap_width: self.wrap_width,
            dark,
            theme,
            prose: self.prose,
            inherit_style: self.inherit_style,
            rich: rich_mode,
            marked: self.marked_range.clone(),
            syntax_revision: crate::syntax::revision(),
        };
        if !self
            .line_cache
            .as_ref()
            .is_some_and(|cache| cache.key == key)
        {
            #[cfg(feature = "markdown")]
            let has_rich = self.rich.is_some();
            #[cfg(not(feature = "markdown"))]
            let has_rich = false;
            let all_tokens = if has_rich || self.inherit_style {
                Vec::new()
            } else {
                tokens(&self.content, &self.language)
            };
            let mut shaped = Vec::new();
            let mut width = px(0.);
            let mut start = 0;
            let prose_width =
                (self.wrap_width - px(if inherit_style { 0. } else { 30. })).max(px(1.));
            let prose_width = if self.wrap_width > px(0.) {
                prose_width
            } else {
                px(560.)
            };
            let mut segments: Vec<(String, bool, Option<EditorLine>)> = Vec::new();
            #[cfg(feature = "markdown")]
            let mut wrap_start = 0;
            for logical in self.content.split('\n') {
                let mut seg_start = 0;
                let mut pre_shaped = None;
                if self.prose && !logical.is_empty() {
                    let run = TextRun {
                        letter_spacing: None,
                        len: logical.len(),
                        font: font.clone(),
                        color: gpui::rgb_to_hsla(rgb(colors.text)),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    #[cfg(feature = "markdown")]
                    let measure_runs = self
                        .rich
                        .as_ref()
                        .map(|rich| {
                            rich.runs(
                                wrap_start..wrap_start + logical.len(),
                                &font,
                                window.text_style().color,
                                dark,
                            )
                        })
                        .unwrap_or_else(|| vec![run]);
                    #[cfg(not(feature = "markdown"))]
                    let measure_runs = vec![run];
                    let measured = EditorLine::shape(
                        window,
                        rich_mode,
                        logical.to_owned().into(),
                        font_size,
                        &measure_runs,
                        None,
                    );
                    if measured.width <= prose_width {
                        if has_rich {
                            pre_shaped = Some(measured);
                        }
                    } else {
                        let mut row_x = px(0.);
                        while measured.width - row_x > prose_width && seg_start < logical.len() {
                            let min_step = logical[seg_start..].chars().next().unwrap().len_utf8();
                            let mut cut = measured
                                .closest_index_for_x(row_x + prose_width)
                                .max(seg_start + min_step)
                                .min(logical.len());
                            while !logical.is_char_boundary(cut) {
                                cut -= 1;
                            }
                            // closest_index can choose the glyph just past the right edge.
                            // Move back to a boundary that actually fits before splitting the line.
                            while cut > seg_start + min_step
                                && measured.x_for_index(cut) - row_x > prose_width
                            {
                                cut = logical[..cut].char_indices().last().unwrap().0;
                            }
                            if let Some(space) = logical[seg_start..cut].rfind(' ')
                                && space > (cut - seg_start) / 2
                            {
                                cut = seg_start + space + 1;
                            }
                            #[cfg(feature = "markdown")]
                            if let Some(rich) = &self.rich {
                                let row_start = wrap_start + seg_start;
                                let wrap_at = wrap_start + cut;
                                // Keep the icon's spaces on the same row as the label.
                                for (range, _) in rich.file_links() {
                                    let slot_start = range.start - rich.icon_slot(range.start);
                                    if row_start < slot_start
                                        && slot_start < wrap_at
                                        && wrap_at <= range.start
                                    {
                                        cut = slot_start - wrap_start;
                                        break;
                                    }
                                }
                            }
                            segments.push((logical[seg_start..cut].to_owned(), false, None));
                            seg_start = cut;
                            row_x = measured.x_for_index(cut);
                        }
                    }
                }
                let tail = &logical[seg_start..];
                segments.push((tail.to_owned(), true, pre_shaped));
                #[cfg(feature = "markdown")]
                {
                    wrap_start += logical.len() + 1;
                }
            }
            for (text, newline, pre_shaped) in segments {
                let text = text.as_str();
                let end = start + text.len();
                let line = if let Some(line) = pre_shaped {
                    line
                } else {
                    #[cfg(feature = "markdown")]
                    let runs = if let Some(rich) = &self.rich {
                        rich.runs(start..end, &font, window.text_style().color, dark)
                    } else if self.inherit_style {
                        let runs = if start < end {
                            vec![TextRun {
                                letter_spacing: None,
                                len: end - start,
                                font: font.clone(),
                                color: window.text_style().color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }]
                        } else {
                            Vec::new()
                        };
                        reference_runs(runs, start, &refs, self.reference_theme(cx))
                    } else {
                        let runs: Vec<TextRun> = token_slice(&all_tokens, start..end)
                            .iter()
                            .filter_map(|(range, kind)| {
                                let from = range.start.max(start);
                                let to = range.end.min(end);
                                (from < to).then(|| TextRun {
                                    letter_spacing: None,
                                    len: to - from,
                                    font: font.clone(),
                                    color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                                    background_color: None,
                                    underline: self
                                        .marked_range
                                        .as_ref()
                                        .filter(|marked| marked.start < to && marked.end > from)
                                        .map(|_| UnderlineStyle {
                                            color: Some(gpui::rgb_to_hsla(rgb(colors.text))),
                                            thickness: px(1.),
                                            wavy: false,
                                        }),
                                    strikethrough: None,
                                })
                            })
                            .collect();
                        reference_runs(runs, start, &refs, self.reference_theme(cx))
                    };
                    #[cfg(not(feature = "markdown"))]
                    let runs = if self.inherit_style {
                        let runs = if start < end {
                            vec![TextRun {
                                letter_spacing: None,
                                len: end - start,
                                font: font.clone(),
                                color: window.text_style().color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }]
                        } else {
                            Vec::new()
                        };
                        reference_runs(runs, start, &refs, self.reference_theme(cx))
                    } else {
                        let runs: Vec<TextRun> = token_slice(&all_tokens, start..end)
                            .iter()
                            .filter_map(|(range, kind)| {
                                let from = range.start.max(start);
                                let to = range.end.min(end);
                                (from < to).then(|| TextRun {
                                    letter_spacing: None,
                                    len: to - from,
                                    font: font.clone(),
                                    color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                                    background_color: None,
                                    underline: self
                                        .marked_range
                                        .as_ref()
                                        .filter(|marked| marked.start < to && marked.end > from)
                                        .map(|_| UnderlineStyle {
                                            color: Some(gpui::rgb_to_hsla(rgb(colors.text))),
                                            thickness: px(1.),
                                            wavy: false,
                                        }),
                                    strikethrough: None,
                                })
                            })
                            .collect();
                        reference_runs(runs, start, &refs, self.reference_theme(cx))
                    };
                    EditorLine::shape(
                        window,
                        rich_mode,
                        text.to_owned().into(),
                        font_size,
                        &runs,
                        None,
                    )
                };
                width = width.max(line.width);
                shaped.push((start, line));
                start = end + usize::from(newline);
            }
            self.line_cache = Some(LineCache {
                key,
                lines: Rc::new(shaped),
                width,
            });
        }
        let cached = self.line_cache.as_ref().unwrap();
        let shaped = cached.lines.clone();
        let width = cached.width;
        let cursor_x = shaped
            .iter()
            .find(|(start, line)| {
                self.cursor_offset() >= *start && self.cursor_offset() <= *start + line.len()
            })
            .map_or(px(0.), |(start, line)| {
                line.x_for_index(self.cursor_offset() - *start)
            });
        let search_matches = self.cached_search_matches();
        let occurrence_matches = self.cached_symbol_occurrences(cx);
        if self.reveal_cursor && focused && self.scroll.bounds().size.width > px(0.) {
            let viewport = self.scroll.bounds().size.width;
            let offset = self.scroll.offset().x;
            let visible = cursor_x + px(8.) + offset;
            let next = if visible < px(8.) {
                -cursor_x
            } else if visible > viewport - px(18.) {
                viewport - px(26.) - cursor_x
            } else {
                offset
            };
            self.scroll.set_offset(point(next.min(px(0.)), px(0.)));
            self.reveal_cursor = false;
        }
        let mut gutter = div()
            .w(px(if self.inline_preview.is_some() {
                64.
            } else {
                42.
            }))
            .flex_shrink_0()
            .py(px(if inherit_style || self.inline_preview.is_some() {
                0.
            } else if self.prose {
                3.
            } else {
                13.
            }))
            .flex()
            .flex_col();
        let mut lines = div()
            .min_w_full()
            .w(width + px(if inherit_style { 0. } else { 26. }))
            .flex_shrink_0()
            .py(px(if inherit_style || self.inline_preview.is_some() {
                0.
            } else if self.prose {
                3.
            } else {
                13.
            }))
            .flex()
            .flex_col();
        let mut source_line = 1;
        for (index, (start, line)) in shaped.iter().cloned().enumerate() {
            if start > 0 && self.content.as_bytes()[start - 1] == b'\n' {
                source_line += 1;
            }
            let selected = self.is_line_selected(source_line);
            let current = focused
                && self.selected_range.is_empty()
                && self.document_selection.is_none()
                && self.cursor_offset() >= start
                && self.cursor_offset() <= start + line.len();
            let background = if let Some((_, Some(color))) = self.inline_preview {
                color
            } else if self.prose {
                if dark {
                    colors.surface
                } else {
                    0xffffff
                }
            } else if current {
                colors.selection
            } else {
                colors.surface
            };
            // Keep the caret row subtler than a text selection in both themes.
            let background = if selected {
                rgb(colors.key).opacity(0.09)
            } else {
                rgb(background).opacity(if current && !self.prose { 0.35 } else { 1. })
            };
            gutter = gutter.child(
                div()
                    .h(px(LINE_HEIGHT))
                    .pr(px(9.))
                    .text_right()
                    .border_r_1()
                    .border_color(rgb(colors.border))
                    .bg(background)
                    .when(selected, |gutter| {
                        gutter
                            .border_color(rgb(colors.key))
                            .text_color(rgb(colors.key))
                    })
                    .child((index + self.inline_preview.map_or(1, |(first, _)| first)).to_string()),
            );
            let mut row = div()
                .relative()
                .min_w_full()
                .h(line_height)
                .pl(px(if inherit_style { 0. } else { 8. }))
                .pr(px(if inherit_style { 0. } else { 18. }));
            if !inherit_style || selected {
                row = row.bg(background);
            }
            let reference_tooltips = Self::reference_tooltips(
                &self.content,
                self.reference_theme(cx),
                &refs,
                (start, &line),
                px(if inherit_style { 0. } else { 8. }),
                line_height,
                cx,
            );
            #[cfg(feature = "markdown")]
            let link_tooltips = self
                .rich
                .as_ref()
                .map(|rich| {
                    self.link_tooltips(
                        rich,
                        (start, &line),
                        px(if inherit_style { 0. } else { 8. }),
                        line_height,
                        cx,
                    )
                })
                .unwrap_or_default();
            #[cfg(not(feature = "markdown"))]
            let link_tooltips: Vec<gpui::AnyElement> = Vec::new();
            lines = lines.child(
                row.children(reference_tooltips)
                    .children(link_tooltips)
                    .child(CodeLine {
                        search_matches: overlapping_ranges(
                            &search_matches,
                            start,
                            start + line.len(),
                        ),
                        occurrence_matches: overlapping_ranges(
                            &occurrence_matches,
                            start,
                            start + line.len(),
                        ),
                        input: cx.entity(),
                        start,
                        line,
                        width,
                        line_height,
                    }),
            );
        }
        let json_valid = self.json_valid();
        let can_format = json_valid == Some(true) && !self.read_only;
        let active_language = if self.language.is_empty() {
            SharedString::from("text")
        } else {
            self.language.clone()
        };
        let language_chip = if self.read_only {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    crate::components::Icon::for_language(&self.language)
                        .render(13.)
                        .text_color(rgb(colors.comment)),
                )
                .child(active_language)
                .into_any_element()
        } else {
            const PRESET_LANGUAGES: [&str; 15] = [
                "text",
                "go",
                "json",
                "rust",
                "typescript",
                "javascript",
                "python",
                "sql",
                "bash",
                "yaml",
                "toml",
                "html",
                "css",
                "markdown",
                "mermaid",
            ];
            let theme = self.effective_theme(cx);
            let p = theme.palette();
            let trigger = div()
                .id("code-card-language-trigger")
                .debug_selector(|| "code-card-language-trigger".into())
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(if dark { 0xffffff14 } else { 0x0000000a })))
                .child(
                    crate::components::Icon::for_language(&self.language)
                        .render(13.)
                        .text_color(rgb(colors.comment)),
                )
                .child(active_language.clone())
                .child(
                    crate::components::Icon::ChevronDown
                        .render(10.)
                        .text_color(rgb(colors.comment)),
                );
            let menu_content =
                if self.language_menu_open {
                    let mut options: Vec<SharedString> = PRESET_LANGUAGES
                        .iter()
                        .map(|&name| SharedString::from(name))
                        .collect();
                    if !options
                        .iter()
                        .any(|option| option.eq_ignore_ascii_case(active_language.as_ref()))
                    {
                        options.insert(0, active_language.clone());
                    }
                    div()
                        .id("code-card-language-menu")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(options.into_iter().map(|lang| {
                            let selected = lang.eq_ignore_ascii_case(active_language.as_ref());
                            let option_lang = lang.clone();
                            let selector = format!("code-card-language-option:{lang}");
                            div()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .px(px(8.))
                                .py(px(5.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .cursor_pointer()
                                .text_color(rgb(if selected { p.accent } else { p.text }))
                                .bg(if selected {
                                    rgb(p.accent_tint)
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.language_menu_open = false;
                                    this.set_language(option_lang.clone(), cx);
                                    cx.emit(CodeCardEvent::LanguageChanged(this.language.clone()));
                                    cx.notify();
                                }))
                                .child(crate::components::Icon::for_language(&lang).render(13.).text_color(
                                    rgb(if selected { p.accent } else { p.text_muted }),
                                ))
                                .child(div().flex_1().child(lang))
                                .when(selected, |row| {
                                    row.child(
                                        crate::components::Icon::CheckCircle
                                            .render(11.)
                                            .text_color(rgb(p.accent)),
                                    )
                                })
                        }))
                        .into_any_element()
                } else {
                    div().into_any_element()
                };
            let weak = cx.entity().downgrade();
            crate::components::Popover::new("code-card-language-popover", trigger, menu_content)
                .open(self.language_menu_open)
                .align_left()
                .width(168.)
                .trigger_height(22.)
                .gap(4.)
                .padding(4.)
                .theme(theme)
                .on_open_change(move |open, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.language_menu_open = open;
                        cx.notify();
                    });
                })
                .into_any_element()
        };
        let mut head = div()
            .h(px(35.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.head))
            .text_size(px(10.))
            .text_color(rgb(colors.comment))
            .child(language_chip)
            .child(div().flex_1());
        if let Some(valid) = json_valid {
            head = head.child(
                div()
                    .text_color(rgb(if valid { 0x34c759 } else { 0xff3b30 }))
                    .child(if valid {
                        "✓ 有效 JSON"
                    } else {
                        "请检查 JSON 格式"
                    }),
            );
            let mut button = div()
                .id("format-json")
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(11.))
                .text_color(rgb(if can_format { 0x007aff } else { colors.comment }))
                .child("格式化");
            if can_format {
                button = button
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(0x007aff14)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.format_json(cx);
                    }));
            }
            head = head.child(button);
        }
        let mut source = div()
            .id("code-card-source")
            // Expose the body bounds to tests through `Window::debug_bounds`.
            .debug_selector(|| "code-card-source".into())
            .capture_key_down(cx.listener(Self::completion_key))
            .key_context("GlassCodeCard")
            .track_focus(&self.focus_handle)
            .tab_index(0)
            .min_w_0()
            .w_full()
            .text_size(font_size)
            .line_height(line_height)
            .text_color(rgb(colors.comment))
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(Self::rich_bold))
            .on_action(cx.listener(Self::rich_italic))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::quote_selection))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    if this.context_menu.take().is_some() {
                        cx.stop_propagation();
                        cx.notify();
                    } else if !this.extra_selections.is_empty() {
                        this.extra_selections.clear();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }
                let select_next = (key.eq_ignore_ascii_case("j")
                    && event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform)
                    || (key.eq_ignore_ascii_case("d")
                        && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.shift);
                if select_next && this.select_next_occurrence(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::soft_newline))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.document_managed {
                    cx.emit(CodeCardEvent::CommandKey("escape".into()));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::continue_after))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(self.hovered_preview_link, |source| source.cursor_pointer())
            // Static previews hug their content. Only editable cards reserve the
            // editor minimum, so a one-line read-only block like a chat code
            // snippet does not render with an empty half-card below the text.
            .min_h(if rich_mode || self.read_only {
                line_height
            } else {
                px(if self.prose { 27. } else { 89. })
            })
            .flex();
        if !self.prose {
            source = source.child(gutter);
        }
        source = source.child(
            div()
                .id("code-card-horizontal-scroll")
                .w(px(0.))
                .min_w_0()
                .flex_1()
                .overflow_x_hidden()
                .track_scroll(&self.scroll)
                .on_scroll_wheel(cx.listener(Self::scroll_wheel))
                .child(lines),
        );
        if self.prose {
            #[cfg(feature = "markdown")]
            let mut container = div()
                .relative()
                .w_full()
                .max_w_full()
                .min_w_0()
                .child(source);
            #[cfg(not(feature = "markdown"))]
            let container = div()
                .relative()
                .w_full()
                .max_w_full()
                .min_w_0()
                .child(source);
            #[cfg(feature = "markdown")]
            if rich_mode
                && self.document_selection.is_none()
                && !self.read_only
                && !self.is_selecting
                && !self.selected_range.is_empty()
                && (focused || self.link_editor.is_some())
                && let Some(anchor) = anchor
            {
                let mut toolbar = div()
                    .id("rich-format-toolbar")
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .rounded(px(7.))
                    .bg(rgb(colors.surface))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .shadow_md()
                    .text_size(px(12.))
                    .text_color(rgb(colors.text))
                    .font_weight(gpui::FontWeight::NORMAL)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    );
                for (label, format) in [
                    ("B", Some(Format::Bold)),
                    ("I", Some(Format::Italic)),
                    ("S", Some(Format::Strike)),
                    ("</>", Some(Format::Code)),
                    ("清除", None),
                ] {
                    toolbar = toolbar.child(
                        div()
                            .id(label)
                            .px_2()
                            .py_1()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0x007aff12)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.apply_format(format.clone(), window, cx);
                            }))
                            .child(label),
                    );
                }
                toolbar = toolbar.child(
                    div()
                        .id("rich-link")
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .child("链接")
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            let is_dark = this.effective_dark(cx);
                            let field = cx.new(|cx| {
                                CodeCard::new(cx, "text", "https://")
                                    .prose(true)
                                    .dark(is_dark)
                            });
                            window.focus(&field.focus_handle(cx), cx);
                            this.link_editor = Some(field);
                            cx.notify();
                        })),
                );
                if let Some(field) = &self.link_editor {
                    toolbar = toolbar.child(div().w(px(180.)).child(field.clone())).child(
                        div()
                            .id("apply-rich-link")
                            .px_2()
                            .cursor_pointer()
                            .child("应用")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                let url = this
                                    .link_editor
                                    .as_ref()
                                    .map(|field| field.read(cx).content().to_owned())
                                    .unwrap_or_default();
                                if !url.trim().is_empty() {
                                    this.apply_format(
                                        Some(Format::Link(url.trim().to_owned())),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    );
                }
                container = container.child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(anchor)
                            .snap_to_window()
                            .child(toolbar),
                    )
                    .with_priority(40),
                );
            }
            return container.children(completion_popup).children(context_menu);
        }
        if self.viewport && !self.prose {
            let mut ranges = Vec::new();
            let mut start = 0usize;
            for (idx, byte) in self.content.bytes().enumerate() {
                if byte == b'\n' {
                    ranges.push(start..idx);
                    start = idx + 1;
                }
            }
            if start <= self.content.len() {
                ranges.push(start..self.content.len());
            }
            let max_y = f32::from(self.scroll_y.max_offset().y).max(0.0);
            let scroll_top = (-f32::from(self.scroll_y.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &ranges,
                scroll_top,
                f32::from(line_height),
                None,
                None,
            );
            let sticky_overlay = if scopes.is_empty() {
                None
            } else {
                let tokens = tokens(&self.content, &self.language);
                let font = window.text_style().font();
                self.render_sticky_scopes(
                    &scopes,
                    &ranges,
                    &tokens,
                    &refs,
                    viewport_gutter_width(ranges.len()),
                    false,
                    self.scroll.offset().x,
                    &font,
                    font_size,
                    line_height,
                    colors,
                    false,
                    window,
                    cx,
                )
            };
            return div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .when(self.inline_preview.is_none(), |card| {
                    card.rounded(px(9.)).border_1()
                })
                .border_color(rgb(colors.border))
                .overflow_hidden()
                .bg(rgb(colors.surface))
                .children(self.show_header.then_some(head))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(
                            div()
                                .id("code-card-vertical-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_y)
                                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                                .child(source),
                        )
                        .children(sticky_overlay),
                )
                .children(completion_popup)
                .children(context_menu);
        }
        div()
            .w_full()
            .max_w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(self.inline_preview.is_none(), |card| {
                card.rounded(px(9.)).border_1()
            })
            .border_color(rgb(colors.border))
            .overflow_hidden()
            .bg(rgb(colors.surface))
            .children(self.show_header.then_some(head))
            .child(source)
            .children(completion_popup)
            .children(context_menu)
    }
}

impl Focusable for CodeCard {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

