mod conflict_row;
mod wrapped;

use self::conflict_row::{conflict_row_bg, render_conflict_marker_bar};
use super::*;

impl CodeCard {
    pub(super) fn attach_editing_actions(&self, card: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        card.on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::soft_newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::continue_after))
    }

    pub(super) fn render_viewport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
    ) -> gpui::Div {
        let refs = self.resolved_references();
        let reference_theme = self.reference_theme(cx);
        let dark = reference_theme.is_dark();
        let mut font = window.text_style().font();
        font.family = crate::code_font::family();
        let font_size = px(13.);
        let key = LineCacheKey {
            code_font: crate::code_font::family(),
            content: self.content.clone(),
            revision: self.layout_revision,
            language: self.language.clone(),
            font: font.clone(),
            color: window.text_style().color,
            font_size,
            wrap_width: px(0.),
            dark,
            theme: reference_theme,
            prose: false,
            inherit_style: false,
            rich: false,
            marked: None,
            syntax_revision: crate::syntax::revision(),
        };
        if self
            .viewport_cache
            .as_ref()
            .is_none_or(|cache| cache.key != key)
        {
            let reset_scroll = self
                .viewport_cache
                .as_ref()
                .is_none_or(|cache| self.read_only && cache.key.content != key.content);
            if self
                .viewport_cache
                .as_ref()
                .is_some_and(|cache| cache.key.content != key.content)
            {
                // Line numbers shifted; stale folds would hide the wrong lines.
                self.collapsed_json.clear();
            }
            let mut offset = 0;
            let ranges = self
                .content
                .split('\n')
                .map(|line| {
                    let range = offset..offset + line.len();
                    offset += line.len() + 1;
                    range
                })
                .collect();
            self.viewport_cache = Some(ViewportCache {
                key,
                ranges,
                line_columns: Vec::new(),
                folds: None,
                visible: vec![],
                fold_revision: u64::MAX,
                row_offsets: Vec::new(),
                measured_visual_lines: HashMap::new(),
                wrap_width_px: 0,
                offsets_wrap_px: u32::MAX,
                offsets_fold_revision: u64::MAX,
                tokens: tokens(&self.content, &self.language),
                inline_conflicts: None,
                lines: HashMap::new(),
                width: px(0.),
            });
            if reset_scroll {
                self.collapsed_json.clear();
                self.viewport_scroll
                    .scroll_to_item(0, gpui::ScrollStrategy::Top);
                self.scroll.set_offset(point(px(0.), px(0.)));
                self.scroll_y.set_offset(point(px(0.), px(0.)));
            }
        }
        self.last_lines.clear();
        let folding = self.json_folding && self.is_foldable();
        let annotations = self
            .line_annotations
            .as_ref()
            .filter(|(content, _)| *content == self.content)
            .map(|(_, lines)| lines.clone());
        let annotation_targets = self
            .line_annotation_targets
            .as_ref()
            .filter(|(content, _)| *content == self.content)
            .map(|(_, targets)| targets.clone());
        let is_json = self.is_json();
        let is_markdown = self.language.eq_ignore_ascii_case("md")
            || self.language.eq_ignore_ascii_case("markdown");
        let cache = self.viewport_cache.as_mut().unwrap();
        if folding && cache.folds.is_none() {
            cache.folds = Some(if is_json {
                crate::components::json_folding::folds(&self.content)
            } else if is_markdown {
                crate::components::json_folding::markdown_folds(&self.content)
            } else {
                crate::components::json_folding::indent_folds(&self.content)
            });
        }
        let pending_reveal = self.pending_reveal.take().map(|hit| {
            let index = cache
                .ranges
                .partition_point(|line| line.start <= hit.start)
                .saturating_sub(1);
            if folding && let Some(folds) = &cache.folds {
                let before = self.collapsed_json.len();
                self.collapsed_json.retain(|start| {
                    !folds
                        .get(start)
                        .is_some_and(|fold| *start < index && index <= fold.end_line)
                });
                if before != self.collapsed_json.len() {
                    self.fold_revision = self.fold_revision.wrapping_add(1);
                }
            }
            (hit, index)
        });
        if cache.fold_revision != self.fold_revision {
            cache.visible = if folding {
                crate::components::json_folding::visible_lines(
                    cache.ranges.len(),
                    cache.folds.as_ref().unwrap(),
                    &self.collapsed_json,
                )
            } else {
                (0..cache.ranges.len()).collect()
            };
            cache.fold_revision = self.fold_revision;
        }
        let source_count = cache.ranges.len();
        let count = cache.visible.len();
        let gutter_width =
            viewport_gutter_width(source_count) + if folding { px(16.) } else { px(0.) };
        let search_matches = self.cached_search_matches();
        let occurrence_matches = self.cached_symbol_occurrences(cx);
        if self.soft_wrap {
            return self.render_viewport_wrapped(
                window,
                cx,
                colors,
                font,
                font_size,
                gutter_width,
                folding,
                annotations,
                annotation_targets,
                &refs,
                reference_theme,
                &search_matches,
                &occurrence_matches,
                pending_reveal,
            );
        }
        if let Some((hit, index)) = pending_reveal {
            let cache = self.viewport_cache.as_mut().unwrap();
            let range = cache.ranges[index].clone();
            let text: SharedString = self.content[range.clone()].to_owned().into();
            let runs = [TextRun {
                len: text.len(),
                font: font.clone(),
                color: gpui::rgb_to_hsla(rgb(colors.text)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            }];
            let line = EditorLine::shape(window, false, text, font_size, &runs, None);
            cache.width = cache.width.max(line.width);
            let start = line.x_for_index(hit.start - range.start);
            let end = line.x_for_index(hit.end.min(range.end) - range.start);
            let viewport_width = self
                .viewport_scroll
                .0
                .borrow()
                .base_handle
                .bounds()
                .size
                .width
                - gutter_width;
            let offset = self.scroll.offset();
            let left = -offset.x - px(8.);
            let right = left + viewport_width;
            let next_x = if hit.is_empty() {
                px(0.)
            } else if viewport_width <= px(0.) || (start >= left && end <= right) {
                offset.x
            } else if start < left || end - start >= viewport_width {
                -start
            } else {
                (viewport_width - px(8.) - end).min(px(0.))
            };
            if next_x != offset.x {
                self.scroll.set_offset(point(next_x, offset.y));
            }
            self.viewport_scroll.scroll_to_item(
                cache.visible.binary_search(&index).unwrap_or(0),
                gpui::ScrollStrategy::Center,
            );
        }
        let sticky_overlay = {
            let cache = self.viewport_cache.as_ref().unwrap();
            let base = &self.viewport_scroll.0.borrow().base_handle;
            let max_y = f32::from(base.max_offset().y).max(0.0);
            let scroll_top = (-f32::from(base.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &cache.ranges,
                scroll_top,
                LINE_HEIGHT,
                folding.then_some(cache.visible.as_slice()),
                None,
            );
            self.render_sticky_scopes(
                &scopes,
                &cache.ranges,
                &cache.tokens,
                &refs,
                gutter_width,
                folding,
                self.scroll.offset().x,
                &font,
                font_size,
                px(LINE_HEIGHT),
                colors,
                true,
                window,
                cx,
            )
        };
        let inline_conflicts = if self.conflict_highlights {
            let content = self.content.clone();
            self.viewport_cache
                .as_mut()
                .map(|cache| cache.ensure_inline_conflicts(&content))
        } else {
            None
        };
        let list = gpui::uniform_list(
            "code-card-viewport-lines",
            count,
            cx.processor(move |this, indexes: Range<usize>, window, cx| {
                this.activate_window(window, cx);
                let content = this.content.clone();
                let input = cx.entity();
                let offset = this.scroll.offset().x;
                let selected_lines = this.selected_lines;
                let conflict_total = inline_conflicts.as_ref().map_or(0, |c| c.len());
                let cache = this.viewport_cache.as_mut().unwrap();
                // Bound shaped glyph memory while retaining the document/token index.
                if cache.lines.len() > 512 {
                    cache.lines.clear();
                }
                indexes
                    .map(|visible_index| {
                        let index = cache.visible[visible_index];
                        let selected = selected_lines
                            .is_some_and(|(start, end)| start <= index + 1 && index + 1 <= end);
                        let fold = if folding {
                            cache.folds.as_ref().and_then(|folds| folds.get(&index))
                        } else {
                            None
                        };
                        let collapsed = fold.is_some() && this.collapsed_json.contains(&index);
                        let fold_close = if collapsed {
                            fold.map(|fold| {
                                content[fold.close_offset..cache.ranges[fold.end_line].end]
                                    .to_owned()
                            })
                        } else {
                            None
                        };
                        let range = cache.ranges[index].clone();
                        let start = range.start;
                        let line = cache
                            .lines
                            .entry(index)
                            .or_insert_with(|| {
                                let runs = token_slice(&cache.tokens, range.clone())
                                    .iter()
                                    .filter_map(|(token, kind)| {
                                        let from = token.start.max(range.start);
                                        let to = token.end.min(range.end);
                                        (from < to).then(|| TextRun {
                                            letter_spacing: None,
                                            len: to - from,
                                            font: font.clone(),
                                            color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                                            background_color: None,
                                            underline: this
                                                .marked_range
                                                .as_ref()
                                                .filter(|marked| {
                                                    marked.start < to && marked.end > from
                                                })
                                                .map(|_| UnderlineStyle {
                                                    color: Some(gpui::rgb_to_hsla(
                                                        rgb(colors.text),
                                                    )),
                                                    thickness: px(1.),
                                                    wavy: false,
                                                }),
                                            strikethrough: None,
                                        })
                                    })
                                    .collect::<Vec<_>>();
                                let runs = reference_runs(runs, start, &refs, reference_theme);
                                EditorLine::shape(
                                    window,
                                    false,
                                    content[range].to_owned().into(),
                                    font_size,
                                    &runs,
                                    None,
                                )
                            })
                            .clone();
                        let row_width = line.width
                            + if fold_close.is_some() {
                                px(80.)
                            } else {
                                px(0.)
                            };
                        cache.width = cache.width.max(row_width);
                        let end = start + line.len();
                        let reference_tooltips = Self::reference_tooltips(
                            &content,
                            reference_theme,
                            &refs,
                            (start, &line),
                            px(0.),
                            px(LINE_HEIGHT),
                            cx,
                        );
                        let conflict_role = inline_conflicts.as_deref().and_then(|conflicts| {
                            ViewportCache::conflict_role_for_line(conflicts, index)
                        });
                        let row_bg = conflict_row_bg(index, conflict_role, dark);
                        let mut row = div()
                            .w_full()
                            .h(px(LINE_HEIGHT))
                            .flex()
                            .group(format!("code-row-{index}"))
                            .when_some(row_bg, |row, bg_color| row.bg(bg_color))
                            .when(row_bg.is_none() && selected, |row| {
                                row.bg(rgb(colors.key).opacity(0.09))
                            });
                        if let Some((h, s, m, _, _, _)) = &conflict_role {
                            if index == *s + 1 {
                                let h = *h;
                                row = row.debug_selector(move || format!("merge-side:{h}:0"));
                            } else if index == *m + 1 {
                                let h = *h;
                                row = row.debug_selector(move || format!("merge-side:{h}:1"));
                            }
                        }
                        let row = row.child(
                            div()
                                .w(gutter_width)
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_family(crate::code_font::family())
                                .overflow_hidden()
                                .pr(px(if folding { 5. } else { 9. }))
                                .border_r_1()
                                .border_color(rgb(colors.border))
                                .when(colors == CodeColors::JETBRAINS_DARK, |gutter| {
                                    gutter.text_color(rgb(0x585c65))
                                })
                                .when(selected, |gutter| {
                                    gutter
                                        .border_color(rgb(colors.key))
                                        .text_color(rgb(colors.key))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .text_right()
                                        .debug_selector(move || format!("code-line-number:{index}"))
                                        .child((index + 1).to_string()),
                                )
                                .when(folding, |gutter| {
                                    gutter.child(
                                        div()
                                            .id(("json-fold", index))
                                            .w(px(16.))
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(fold.is_some(), |button| {
                                                button
                                                    .debug_selector(move || {
                                                        format!("json-fold-{}", index + 1).into()
                                                    })
                                                    .cursor(gpui::CursorStyle::PointingHand)
                                                    .child(if collapsed { "▸" } else { "▾" })
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_json_fold(index, cx);
                                                    }))
                                            }),
                                    )
                                }),
                        );
                        if let Some(role @ (_, s, m, e, _, _)) = conflict_role
                            && (index == s || index == m || index == e)
                        {
                            let bar = render_conflict_marker_bar(
                                index,
                                role,
                                conflict_total,
                                dark,
                                colors,
                                cx,
                            );
                            return row.child(bar).into_any_element();
                        }
                        row.child(
                            div().flex_1().min_w_0().h_full().overflow_hidden().child(
                                div()
                                    .relative()
                                    .ml(px(8.) + offset)
                                    .w(row_width + px(18.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .child(
                                        div().flex_shrink_0().child(CodeLine {
                                            input: input.clone(),
                                            start,
                                            width: line.width,
                                            line,
                                            line_height: px(LINE_HEIGHT),
                                            search_matches: overlapping_ranges(
                                                &search_matches,
                                                start,
                                                end,
                                            ),
                                            occurrence_matches: overlapping_ranges(
                                                &occurrence_matches,
                                                start,
                                                end,
                                            ),
                                        }),
                                    )
                                    .children(fold_close.map(|close_text| {
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .id(("fold-pill", index))
                                                    .debug_selector(move || {
                                                        format!("code-fold-pill-{}", index + 1)
                                                    })
                                                    .ml(px(6.))
                                                    .px(px(6.))
                                                    .h(px(15.))
                                                    .rounded(px(4.))
                                                    .bg(rgb(colors.head))
                                                    .border_1()
                                                    .border_color(rgb(colors.border).opacity(0.7))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(12.))
                                                    .line_height(px(12.))
                                                    .text_color(rgb(colors.comment))
                                                    .cursor(gpui::CursorStyle::PointingHand)
                                                    .hover(|pill| {
                                                        pill.bg(rgb(colors.key).opacity(0.18))
                                                            .border_color(
                                                                rgb(colors.key).opacity(0.45),
                                                            )
                                                            .text_color(rgb(colors.text))
                                                    })
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_json_fold(index, cx);
                                                    }))
                                                    .child("···"),
                                            )
                                            .when(!close_text.is_empty(), |wrap| {
                                                wrap.child(
                                                    div()
                                                        .ml(px(6.))
                                                        .whitespace_nowrap()
                                                        .text_color(rgb(colors.comment))
                                                        .child(close_text),
                                                )
                                            })
                                    }))
                                    .children(
                                        annotations
                                            .as_ref()
                                            .and_then(|lines| lines.get(index))
                                            .filter(|note| !note.is_empty())
                                            .map(|note| {
                                                let target = annotation_targets
                                                    .as_ref()
                                                    .and_then(|targets| targets.get(index))
                                                    .and_then(|t| t.clone());
                                                let accent = crate::theme::resolve_theme(this.theme, cx).tokens().accent;
                                                let row_note = div()
                                                    .id(("code-line-annotation", index))
                                                    .ml(px(32.))
                                                    .flex_shrink_0()
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.))
                                                    .italic()
                                                    .text_color(rgb(colors.comment).opacity(0.68))
                                                    .invisible()
                                                    .group_hover(
                                                        format!("code-row-{index}"),
                                                        |style| style.visible(),
                                                    )
                                                    .child(note.clone());
                                                if let Some(target) = target {
                                                    row_note
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.text_color(rgb(accent)).underline()
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| {
                                                                cx.stop_propagation();
                                                            },
                                                        )
                                                        .on_click(cx.listener(
                                                            move |_, _, _, cx| {
                                                                cx.stop_propagation();
                                                                cx.emit(
                                                                    CodeCardEvent::LineAnnotationClicked {
                                                                        line: index,
                                                                        target: target.clone(),
                                                                    },
                                                                );
                                                            },
                                                        ))
                                                        .into_any_element()
                                                } else {
                                                    row_note.into_any_element()
                                                }
                                            }),
                                    )
                                    .children(reference_tooltips),
                            ),
                        )
                        .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.viewport_scroll);
        let paint_viewport_offset = self.viewport_scroll.0.borrow().base_handle.offset();
        let card_for_scroll = cx.entity();
        div()
            .on_children_prepainted(move |_, _, cx| {
                card_for_scroll.update(cx, |this, cx| {
                    if this.viewport_scroll.0.borrow().base_handle.offset()
                        != paint_viewport_offset
                    {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .key_context("GlassCodeCard")
            .track_focus(&self.focus_handle)
            .text_size(font_size)
            .line_height(px(LINE_HEIGHT))
            .text_color(rgb(colors.comment))
            .bg(rgb(colors.surface))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(self.hovered_preview_link, |source| source.cursor_pointer())
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::expand_selection))
            .on_action(cx.listener(Self::shrink_selection))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::quote_selection))
            .when(!self.read_only, |card| {
                self.attach_editing_actions(card, cx)
            })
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
            .children(self.show_header.then(|| {
                div()
                    .h(px(35.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(colors.head))
                    .child(self.language.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(list)
                            .children(sticky_overlay)
                            .child(
                                gpui::canvas(
                                    |bounds, window, _| {
                                        window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
                                    },
                                    {
                                        let entity = cx.entity().downgrade();
                                        let strong = cx.entity();
                                        let focus = self.focus_handle.clone();
                                        let read_only = self.read_only;
                                        move |bounds, hitbox: gpui::Hitbox, window, cx| {
                                            if !read_only {
                                                window.handle_input(
                                                    &focus,
                                                    ElementInputHandler::new(
                                                        bounds,
                                                        strong.clone(),
                                                    ),
                                                    cx,
                                                );
                                            }
                                            window.on_mouse_event(
                                    move |event: &gpui::ScrollWheelEvent, phase, window, cx| {
                                        if phase == gpui::DispatchPhase::Capture
                                            && hitbox.should_handle_scroll(window)
                                        {
                                            let consumed = entity
                                                .update(cx, |this, cx| {
                                                    this.viewport_wheel(event, window, cx)
                                                })
                                                .unwrap_or(false);
                                            // Once the inner viewport is pinned at the edge
                                            // the same wheel must reach the conversation.
                                            if consumed {
                                                cx.stop_propagation();
                                            }
                                        }
                                    },
                                );
                                        }
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            ),
                    )
                    .child(self.viewport_scrollbar(true, cx)),
            )
            .child(
                div()
                    .pr(px(12.))
                    .child(self.viewport_horizontal_scrollbar(cx)),
            )
    }

}
