use super::conflict_row::{conflict_row_bg, render_conflict_marker_bar};
use super::*;

impl CodeCard {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_viewport_wrapped(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
        font: gpui::Font,
        font_size: Pixels,
        gutter_width: Pixels,
        folding: bool,
        annotations: Option<Rc<Vec<SharedString>>>,
        annotation_targets: Option<Rc<Vec<Option<SharedString>>>>,
        refs: &[TextReference],
        reference_theme: ThemePreset,
        search_matches: &[Range<usize>],
        occurrence_matches: &[Range<usize>],
        pending_reveal: Option<(Range<usize>, usize)>,
    ) -> gpui::Div {
        let dark = reference_theme.is_dark();
        let resolved_font = window.text_system().resolve_font(&font);
        let advance = window
            .text_system()
            .advance(resolved_font, font_size, '0')
            .map_or(px(8.), |advance| advance.width);
        let viewport_width = self.scroll_y.bounds().size.width;
        let wrap_width = (viewport_width > px(0.))
            .then(|| (viewport_width - gutter_width - px(16.)).max(px(60.)));
        let content = self.content.clone();
        let marked_range = self.marked_range.clone();
        let input = cx.entity();

        {
            let cache = self.viewport_cache.as_mut().unwrap();
            cache.sync_wrapped_offsets(&content, advance, wrap_width);
        }

        let vh = f32::from(self.scroll_y.bounds().size.height);
        let compute_reveal_scroll = |cache: &mut ViewportCache,
                                     hit: &Range<usize>,
                                     index: usize,
                                     window: &Window|
         -> f32 {
            let vis_idx = cache.visible.binary_search(&index).unwrap_or(0);
            let line = cache.ensure_line(
                index,
                &content,
                marked_range.as_ref(),
                refs,
                reference_theme,
                &font,
                font_size,
                colors,
                wrap_width,
                window,
            );
            let range_start = cache.ranges[index].start;
            let pos =
                line.position_for_index(hit.start.saturating_sub(range_start), px(LINE_HEIGHT));
            let row_top = cache.row_offsets.get(vis_idx).copied().unwrap_or(0.);
            let total = cache.row_offsets.last().copied().unwrap_or(0.);
            let target_y = row_top + f32::from(pos.y);
            (target_y + LINE_HEIGHT * 0.5 - vh * 0.5).clamp(0., (total - vh).max(0.))
        };

        let mut reveal_target = None;
        if let Some((hit, index)) = pending_reveal {
            if wrap_width.is_none() || vh <= 0. {
                // Viewport bounds are not measured yet on the first layout pass;
                // retain pending_reveal until wrap_width and height are known.
                self.pending_reveal = Some(hit);
            } else {
                let desired = {
                    let cache = self.viewport_cache.as_mut().unwrap();
                    compute_reveal_scroll(cache, &hit, index, window)
                };
                self.scroll_y.set_offset(point(px(0.), px(-desired)));
                reveal_target = Some((hit, index));
            }
        }

        let visible_range = |offsets: &[f32], scroll_top: f32, height: f32, len: usize| {
            let start = offsets
                .partition_point(|offset| *offset < scroll_top)
                .saturating_sub(8)
                .min(len);
            let end = (offsets.partition_point(|offset| *offset <= scroll_top + height) + 8)
                .min(len);
            start..end
        };

        let mut scroll_top = (-f32::from(self.scroll_y.offset().y)).max(0.);
        let viewport_h = f32::from(self.scroll_y.bounds().size.height).max(24. * LINE_HEIGHT);
        let mut visible = {
            let cache = self.viewport_cache.as_ref().unwrap();
            visible_range(&cache.row_offsets, scroll_top, viewport_h, cache.visible.len())
        };

        if let Some(wrap_width) = wrap_width {
            let cache = self.viewport_cache.as_mut().unwrap();
            if cache.lines.len() > 512 {
                let retain_visible = &cache.visible[visible.clone()];
                cache.lines.retain(|idx, _| retain_visible.contains(idx));
            }
            for _ in 0..2 {
                let mut changed = false;
                for vis_idx in visible.clone() {
                    let index = cache.visible[vis_idx];
                    let prev = cache.visual_lines_for(index, advance, Some(wrap_width));
                    let line = cache.ensure_line(
                        index,
                        &content,
                        marked_range.as_ref(),
                        refs,
                        reference_theme,
                        &font,
                        font_size,
                        colors,
                        Some(wrap_width),
                        window,
                    );
                    let actual = line.visual_lines();
                    if actual != prev {
                        cache.measured_visual_lines.insert(index, actual);
                        changed = true;
                    } else {
                        cache.measured_visual_lines.entry(index).or_insert(actual);
                    }
                }
                if !changed {
                    break;
                }
                cache.rebuild_row_offsets(advance, Some(wrap_width));
                if let Some((ref hit, index)) = reveal_target {
                    let desired = compute_reveal_scroll(cache, hit, index, window);
                    self.scroll_y.set_offset(point(px(0.), px(-desired)));
                    scroll_top = desired;
                }
                visible = visible_range(
                    &cache.row_offsets,
                    scroll_top,
                    viewport_h,
                    cache.visible.len(),
                );
            }
        }

        let sticky_overlay = {
            let cache = self.viewport_cache.as_ref().unwrap();
            let max_y = f32::from(self.scroll_y.max_offset().y).max(0.0);
            let sticky_top = (-f32::from(self.scroll_y.offset().y)).clamp(0.0, max_y);
            let scopes = Self::sticky_scopes_for_scroll(
                &self.content,
                &cache.ranges,
                sticky_top,
                LINE_HEIGHT,
                folding.then_some(cache.visible.as_slice()),
                Some(&cache.row_offsets),
            );
            self.render_sticky_scopes(
                &scopes,
                &cache.ranges,
                &cache.tokens,
                refs,
                gutter_width,
                folding,
                px(0.),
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
        let conflict_total = inline_conflicts.as_ref().map_or(0, |c| c.len());

        let (top_spacer, bottom_spacer, row_items) = {
            let cache = self.viewport_cache.as_mut().unwrap();
            let top = cache.row_offsets.get(visible.start).copied().unwrap_or(0.);
            let bottom = cache.row_offsets.last().copied().unwrap_or(0.)
                - cache.row_offsets.get(visible.end).copied().unwrap_or(0.);
            let mut items = Vec::with_capacity(visible.len());
            for vis_idx in visible.clone() {
                let index = cache.visible[vis_idx];
                let row_height = (cache.row_offsets.get(vis_idx + 1).copied().unwrap_or(LINE_HEIGHT)
                    - cache.row_offsets.get(vis_idx).copied().unwrap_or(0.))
                .max(LINE_HEIGHT);
                let line = cache.ensure_line(
                    index,
                    &content,
                    marked_range.as_ref(),
                    refs,
                    reference_theme,
                    &font,
                    font_size,
                    colors,
                    wrap_width,
                    window,
                );
                let fold = if folding {
                    cache.folds.as_ref().and_then(|folds| folds.get(&index))
                } else {
                    None
                };
                let collapsed = fold.is_some() && self.collapsed_json.contains(&index);
                let fold_close = if collapsed {
                    fold.map(|fold| {
                        content[fold.close_offset..cache.ranges[fold.end_line].end].to_owned()
                    })
                } else {
                    None
                };
                let range = cache.ranges[index].clone();
                items.push((index, row_height, range, line, fold.is_some(), collapsed, fold_close));
            }
            (top, bottom.max(0.), items)
        };

        let selected_lines = self.selected_lines;
        let mut rows_container = div().w_full().flex_shrink_0().flex().flex_col();
        rows_container = rows_container.child(div().h(px(top_spacer)).flex_shrink_0());
        for (index, row_height, range, line, has_fold, collapsed, fold_close) in row_items {
            let start = range.start;
            let end = start + line.len();
            let selected =
                selected_lines.is_some_and(|(s, e)| s <= index + 1 && index + 1 <= e);
            let reference_tooltips = Self::reference_tooltips(
                &content,
                reference_theme,
                refs,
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
                .h(px(row_height))
                .flex_shrink_0()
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
            row = row.child(
                div()
                    .w(gutter_width)
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_start()
                    .font_family(crate::code_font::family())
                    .overflow_hidden()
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
                            .w_full()
                            .h(px(LINE_HEIGHT))
                            .flex()
                            .items_center()
                            .pr(px(if folding { 5. } else { 9. }))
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
                                        .when(has_fold, |button| {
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
                    ),
            );
            if let Some(role @ (_, s, m, e, _, _)) = conflict_role
                && (index == s || index == m || index == e)
            {
                let bar =
                    render_conflict_marker_bar(index, role, conflict_total, dark, colors, cx);
                rows_container = rows_container.child(row.child(bar));
                continue;
            }
            let code_line_width = wrap_width.unwrap_or(line.width);
            let end_pos = line.position_for_index(line.len(), px(LINE_HEIGHT));
            let row = row.child(
                div().flex_1().min_w_0().h_full().overflow_hidden().px(px(8.)).child(
                    div()
                        .relative()
                        .w_full()
                        .h_full()
                        .child(CodeLine {
                            input: input.clone(),
                            start,
                            width: code_line_width,
                            line,
                            line_height: px(LINE_HEIGHT),
                            search_matches: overlapping_ranges(search_matches, start, end),
                            occurrence_matches: overlapping_ranges(
                                occurrence_matches,
                                start,
                                end,
                            ),
                        })
                        .children(fold_close.map(|close_text| {
                            div()
                                .absolute()
                                .left(end_pos.x + px(6.))
                                .top(end_pos.y)
                                .h(px(LINE_HEIGHT))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .id(("fold-pill", index))
                                        .debug_selector(move || {
                                            format!("code-fold-pill-{}", index + 1)
                                        })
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
                                                .border_color(rgb(colors.key).opacity(0.45))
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
                                    let accent = crate::theme::resolve_theme(self.theme, cx).tokens().accent;
                                    let row_note = div()
                                        .id(("code-line-annotation-wrap", index))
                                        .absolute()
                                        .right_0()
                                        .top_0()
                                        .h(px(LINE_HEIGHT))
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .text_size(px(11.))
                                        .italic()
                                        .text_color(rgb(colors.comment).opacity(0.68))
                                        .invisible()
                                        .group_hover(format!("code-row-{index}"), |style| {
                                            style.visible()
                                        })
                                        .child(note.clone());
                                    if let Some(target) = target {
                                        row_note
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(rgb(accent)).underline())
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.emit(CodeCardEvent::LineAnnotationClicked {
                                                    line: index,
                                                    target: target.clone(),
                                                });
                                            }))
                                            .into_any_element()
                                    } else {
                                        row_note.into_any_element()
                                    }
                                }),
                        )
                        .children(reference_tooltips),
                ),
            );
            rows_container = rows_container.child(row);
        }
        rows_container = rows_container.child(div().h(px(bottom_spacer)).flex_shrink_0());

        let paint_offset = self.scroll_y.offset();
        let card = cx.entity();
        let scroll_view = div()
            .on_children_prepainted(move |_, _, cx| {
                card.update(cx, |this, cx| {
                    let size = this.scroll_y.bounds().size;
                    if this.scroll_y.offset() != paint_offset
                        || (size.width - this.wrap_width).abs() > px(0.5)
                        || (this.pending_reveal.is_some()
                            && size.width > px(0.)
                            && size.height > px(0.))
                    {
                        this.wrap_width = size.width;
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("code-card-wrapped-viewport")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_y)
            .child(rows_container);

        div()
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
                            .child(scroll_view)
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
                                                move |event: &gpui::ScrollWheelEvent,
                                                      phase,
                                                      window,
                                                      cx| {
                                                    if phase == gpui::DispatchPhase::Capture
                                                        && hitbox.should_handle_scroll(window)
                                                    {
                                                        let consumed = entity
                                                            .update(cx, |this, cx| {
                                                                this.viewport_wheel(
                                                                    event, window, cx,
                                                                )
                                                            })
                                                            .unwrap_or(false);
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
    }
}
