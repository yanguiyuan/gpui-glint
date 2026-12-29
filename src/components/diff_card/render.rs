use super::*;

impl Render for DiffCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection_focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let theme = crate::theme::resolve_theme(self.theme, cx);
        if self
            .last_theme
            .replace(theme)
            .is_some_and(|prev| prev != theme)
        {
            self.runs.clear();
            self.shaped_lines.clear();
            self.measured_visual_lines.clear();
            self.wrap_width_px = 0;
        }
        let p = theme.palette();
        let colors = CodeColors::for_theme(theme);
        let diff_colors = DiffColors::for_theme(theme);
        let (adds, dels) = self.stats();

        let header = div()
            .id("glass-diff-card-header")
            .debug_selector(|| "diff-card-header".into())
            .w_full()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(9.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_body(cx)))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::for_language(&self.language).render(15.)),
            )
            .child(
                div()
                    .id("diff-card-title")
                    .debug_selector(|| "diff-card-title".into())
                    .flex_shrink_0()
                    .text_size(px(13.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.name.clone())
                    .when(self.title_clickable, |title| {
                        title
                            .cursor_pointer()
                            .hover(|title| title.text_color(rgb(p.accent)))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(DiffCardEvent::TitleClicked);
                            }))
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(p.text_muted))
                    .child(crate::paths::display_path(self.path.as_ref())),
            )
            .child(div().flex_1())
            .when(self.whitespace_changed_pairs() > 0, |header| {
                header.child(
                    div()
                        .id("diff-card-whitespace-toggle")
                        .debug_selector(|| "diff-card-whitespace-toggle".into())
                        .flex_shrink_0()
                        .h(px(22.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(11.))
                        .border_1()
                        .border_color(rgb(if self.hide_whitespace {
                            p.accent
                        } else {
                            p.border
                        }))
                        .text_size(px(11.))
                        .text_color(rgb(if self.hide_whitespace {
                            p.accent
                        } else {
                            p.text_muted
                        }))
                        .cursor_pointer()
                        .hover(|style| style.text_color(rgb(p.accent)))
                        .child(if self.hide_whitespace {
                            format!("显示空白 {}", self.whitespace_changed_pairs())
                        } else {
                            format!("隐藏空白 {}", self.whitespace_changed_pairs())
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_hide_whitespace(!this.hide_whitespace, cx);
                        })),
                )
            })
            .child(
                div()
                    .id("diff-card-wrap-toggle")
                    .debug_selector(|| "diff-card-wrap-toggle".into())
                    .flex_shrink_0()
                    .h(px(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(if self.soft_wrap {
                        p.accent
                    } else {
                        p.border
                    }))
                    .text_size(px(11.))
                    .text_color(rgb(if self.soft_wrap {
                        p.accent
                    } else {
                        p.text_muted
                    }))
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(p.accent)))
                    .child("折行")
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_soft_wrap(!this.soft_wrap, cx);
                    })),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(rgb(diff_colors.added_marker))
                    .child(format!("+{adds}")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(rgb(diff_colors.deleted_marker))
                    .child(format!("-{dels}")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::disclosure(13., self.body_visible)),
            );

        let embedded_full_bleed =
            self.fill_height && !self.header_visible && !self.bridge_topbar_visible;
        let mut root = div()
            .id("glass-diff-card")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(!embedded_full_bleed, |root| {
                root.rounded(px(9.))
                    .border_1()
                    .border_color(rgb(colors.border))
            })
            .bg(rgb(colors.surface))
            .overflow_hidden()
            .font_family(crate::code_font::family())
            .text_size(px(13.))
            .when(self.header_visible, |root| root.child(header))
            .when(self.fill_height, |root| root.flex_1().min_h_0());

        if self.body_visible {
            let effective_side_by_side = self.diff_style == DiffStyle::Split || self.side_by_side;
            let mut code_font = window.text_style().font();
            code_font.family = crate::code_font::family();
            let font = window.text_system().resolve_font(&code_font);
            let advance = window
                .text_system()
                .advance(font, px(13.), '0')
                .map_or(px(8.), |advance| advance.width);
            let text_extent = if self.diff_style == DiffStyle::Bridge {
                ((self.viewport_width - px(bridge::BRIDGE_GUTTER_WIDTH)) / 2.
                    - px(bridge::BRIDGE_NUMBER_WIDTH + 16.))
                .max(px(1.))
            } else {
                ((self.viewport_width - px(12.)) / if effective_side_by_side { 2. } else { 1. }
                    - px(if effective_side_by_side { 50. } else { 94. }))
                .max(px(1.))
            };
            let maximum = if !self.soft_wrap && self.viewport_width > px(0.) {
                ((advance * self.max_columns as f32).max(self.measured_width.get()) + px(16.)
                    - text_extent)
                    .max(px(0.))
            } else {
                px(0.)
            };
            self.horizontal_scroll.set_offset(gpui::point(
                self.horizontal_scroll.offset().x.clamp(-maximum, px(0.)),
                px(0.),
            ));
            if self.diff_style == DiffStyle::Bridge {
                let bridge_body = self.render_bridge_body(
                    window,
                    cx,
                    selection_focus,
                    colors,
                    diff_colors,
                    advance,
                    maximum,
                );
                return root.child(bridge_body);
            }
            if effective_side_by_side {
                root = root.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(div().flex_1().min_w_0().px_3().py_2().child("修改前"))
                        .child(div().flex_1().min_w_0().px_3().py_2().child("修改后")),
                );
            } else {
                let mut headings = div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .pl(px(6.))
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted));
                for label in ["旧行", "新行"] {
                    headings = headings.child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .pr(px(10.))
                            .text_align(TextAlign::Right)
                            .child(label),
                    );
                }
                root = root.child(headings);
            }
            let wrap_width = self.wrap_width(effective_side_by_side);
            let wrap_px = wrap_width.map_or(0, |w| f32::from(w).floor() as u32);
            if self.wrap_width_px != wrap_px || self.rows.is_none() {
                if self.wrap_width_px != wrap_px {
                    self.wrap_width_px = wrap_px;
                    self.shaped_lines.clear();
                    self.measured_visual_lines.clear();
                }
                self.rebuild_row_offsets(advance, wrap_width);
            }
            let (rows, mut visible) = self.visible_rows();
            if self.soft_wrap
                && let Some(wrap_width) = wrap_width
            {
                for _ in 0..2 {
                    let mut changed = false;
                    for row in rows[visible.clone()].iter() {
                        match *row {
                            Row::Line(index) | Row::Whitespace(_, index) => {
                                changed |= self.shape_diff_row_line(
                                    index,
                                    theme,
                                    colors,
                                    diff_colors,
                                    wrap_width,
                                    advance,
                                    window,
                                );
                            }
                            Row::Pair(left, right) => {
                                if let Some(index) = left {
                                    changed |= self.shape_diff_row_line(
                                        index,
                                        theme,
                                        colors,
                                        diff_colors,
                                        wrap_width,
                                        advance,
                                        window,
                                    );
                                }
                                if let Some(index) = right {
                                    changed |= self.shape_diff_row_line(
                                        index,
                                        theme,
                                        colors,
                                        diff_colors,
                                        wrap_width,
                                        advance,
                                        window,
                                    );
                                }
                            }
                            Row::Hunk { .. } => {}
                        }
                    }
                    if !changed {
                        break;
                    }
                    self.rebuild_row_offsets(advance, Some(wrap_width));
                    visible = self.visible_rows().1;
                }
            }
            let hits = DiffTextHits::default();
            let down_hits = hits.clone();
            let move_hits = hits.clone();
            let body = div()
                .track_focus(&selection_focus)
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    this.handle_selection_key_down(event, cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.handle_selection_mouse_down(
                            &down_hits,
                            event,
                            &selection_focus,
                            window,
                            cx,
                        );
                    }),
                )
                .on_mouse_move(
                    cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                        this.handle_selection_mouse_move(&move_hits, event, cx);
                    }),
                )
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, _| this.finish_selection()),
                )
                .on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, _| this.finish_selection()),
                );
            let paint_offset = self.scroll.offset();
            let card = cx.entity();
            let mut body = body
                .on_children_prepainted(move |_, _, cx| {
                    card.update(cx, |this, cx| {
                        let width = this.scroll.bounds().size.width;
                        if this.scroll.offset() != paint_offset || this.viewport_width != width {
                            this.viewport_width = width;
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    });
                })
                .id("glass-diff-card-body")
                .debug_selector(|| "glass-diff-card-body".into())
                .w_full()
                .pr(px(12.))
                .when(self.fill_height, |body| body.flex_1().min_h_0())
                .when(!self.fill_height, |body| {
                    body.max_h(px(if effective_side_by_side {
                        (f32::from(window.viewport_size().height) - 220.).max(240.)
                    } else {
                        24. * LINE_HEIGHT
                    }))
                })
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .chain_scroll_y(&self.scroll)
                .flex()
                .flex_col();
            // Handle horizontal input inside the vertical scroll viewport, so
            // Shift+wheel is consumed before GPUI applies its vertical delta.
            let soft_wrap = self.soft_wrap;
            let mut content = div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .on_scroll_wheel(cx.listener(
                    move |this, event: &gpui::ScrollWheelEvent, _, cx| {
                        if soft_wrap {
                            return;
                        }
                        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
                        if event.modifiers.shift || delta.x != px(0.) {
                            let horizontal = if event.modifiers.shift && delta.x == px(0.) {
                                delta.y
                            } else {
                                delta.x
                            };
                            let offset = this.horizontal_scroll.offset();
                            this.horizontal_scroll.set_offset(gpui::point(
                                (offset.x + horizontal).clamp(-maximum, px(0.)),
                                px(0.),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }
                    },
                ));
            let top = self.row_offsets.get(visible.start).copied().unwrap_or(0.);
            content = content.child(div().h(px(top)).flex_shrink_0());
            // Bound cached syntax runs as well as live UI elements.
            if self.runs.len() > 512 {
                self.runs.retain(|index, _| {
                    rows[visible.clone()].iter().any(|row| match row {
                        Row::Line(i) => i == index,
                        Row::Whitespace(_, i) => i == index,
                        Row::Pair(left, right) => {
                            left.as_ref() == Some(index) || right.as_ref() == Some(index)
                        }
                        Row::Hunk { .. } => false,
                    })
                });
            }
            if self.shaped_lines.len() > 512 {
                self.shaped_lines.retain(|index, _| {
                    rows[visible.clone()].iter().any(|row| match row {
                        Row::Line(i) => i == index,
                        Row::Whitespace(_, i) => i == index,
                        Row::Pair(left, right) => {
                            left.as_ref() == Some(index) || right.as_ref() == Some(index)
                        }
                        Row::Hunk { .. } => false,
                    })
                });
            }
            let mut hunk_pill_rows: HashMap<usize, DiffHunkAction> = HashMap::new();
            if !self.hunk_actions.is_empty() {
                let mut claimed = HashSet::new();
                for (r_idx, row) in rows.iter().enumerate() {
                    let (old_line, new_line, is_changed) = match *row {
                        Row::Line(idx) => {
                            let l = &self.lines[idx];
                            (l.old_number, l.new_number, l.kind != DiffLineKind::Context)
                        }
                        Row::Pair(left, right) => {
                            let old_l = left.and_then(|i| self.lines[i].old_number);
                            let new_l = right.and_then(|i| self.lines[i].new_number);
                            let changed = left.is_some_and(|i| {
                                self.lines[i].kind != DiffLineKind::Context
                            }) || right.is_some_and(|i| {
                                self.lines[i].kind != DiffLineKind::Context
                            });
                            (old_l, new_l, changed)
                        }
                        Row::Whitespace(_, _) | Row::Hunk { .. } => (None, None, false),
                    };
                    if is_changed
                        && let Some(action) = self.hunk_action_for_lines(old_line, new_line)
                        && claimed.insert(action.index)
                    {
                        hunk_pill_rows.insert(r_idx, action.clone());
                    }
                }
            }
            for (row_index, row) in (visible.clone()).zip(rows[visible.clone()].iter().cloned()) {
                let row_height = (self
                    .row_offsets
                    .get(row_index + 1)
                    .copied()
                    .unwrap_or(LINE_HEIGHT)
                    - self.row_offsets.get(row_index).copied().unwrap_or(0.))
                .max(LINE_HEIGHT);
                match row {
                    Row::Pair(left, right) => {
                        let left = self.split_cell(
                            left,
                            (row_index, true),
                            row_height,
                            wrap_width,
                            &hits,
                            colors,
                            diff_colors,
                            theme,
                            window,
                            cx,
                        );
                        let right_new_line =
                            right.and_then(|i| self.lines.get(i).and_then(|l| l.new_number));
                        let right = self.split_cell(
                            right,
                            (row_index, false),
                            row_height,
                            wrap_width,
                            &hits,
                            colors,
                            diff_colors,
                            theme,
                            window,
                            cx,
                        );
                        let mut pair_row = div()
                            .relative()
                            .w_full()
                            .h(px(row_height))
                            .flex_shrink_0()
                            .flex()
                            .child(left.border_r_1().border_color(rgb(p.border)))
                            .child(right);
                        if let Some(action) = hunk_pill_rows.get(&row_index) {
                            pair_row = pair_row.child(
                                self.render_hunk_action_pill(action, "split", cx)
                                    .absolute()
                                    .right(px(12.))
                                    .top(px(1.)),
                            );
                        }
                        content = content.child(pair_row);
                        if let Some(nl) = right_new_line
                            && self.expanded_annotation_line == Some(nl)
                            && let Some(popover) = self.render_annotation_popover(nl, "split", cx)
                        {
                            content = content.child(div().px_4().py_1p5().child(popover));
                        }
                    }
                    Row::Line(index) | Row::Whitespace(_, index) => {
                        let line = &self.lines[index];
                        let new_number = line.new_number;
                        let whitespace_only = self.whitespace_pairs.contains(&index);
                        let hidden_whitespace = whitespace_only && self.hide_whitespace;
                        let tint = if hidden_whitespace {
                            None
                        } else if whitespace_only {
                            Some(rgb(diff_colors.whitespace_row))
                        } else {
                            match line.kind {
                                DiffLineKind::Context => None,
                                DiffLineKind::Added => Some(rgb(diff_colors.added_row)),
                                DiffLineKind::Deleted => Some(rgb(diff_colors.deleted_row)),
                            }
                        };
                        let old_number = match row {
                            Row::Whitespace(old, _) => self.lines[old].old_number,
                            _ => line.old_number,
                        };
                        let marker = match line.kind {
                            _ if hidden_whitespace => None,
                            DiffLineKind::Added => Some(if whitespace_only {
                                diff_colors.whitespace_marker
                            } else {
                                diff_colors.added_marker
                            }),
                            DiffLineKind::Deleted => Some(if whitespace_only {
                                diff_colors.whitespace_marker
                            } else {
                                diff_colors.deleted_marker
                            }),
                            DiffLineKind::Context => None,
                        };
                        let (display_text, mut runs) =
                            self.line_display_and_runs(index, colors, diff_colors);
                        if let Some(nl) = new_number
                            && let Some(color) = self.annotation_line_color(nl, theme)
                        {
                            runs = super::line_annotations::apply_annotation_wavy_underline(
                                &display_text,
                                runs,
                                color,
                            );
                        }
                        let shaped = wrap_width.map(|width| {
                            self.ensure_shaped_line(index, &display_text, &runs, Some(width), window)
                        });
                        let mut row = div()
                            .w_full()
                            .h(px(row_height))
                            .flex_shrink_0()
                            .flex()
                            .when_some(tint, |row: gpui::Div, tint| row.bg(tint));
                        if let Some(color) = marker {
                            let bar = div()
                                .w(px(6.))
                                .h_full()
                                .flex_shrink_0()
                                .border_l_3()
                                .border_color(rgb(color));
                            row = row.child(bar);
                        } else {
                            row = row.child(div().w(px(6.)).h_full().flex_shrink_0());
                        }
                        for number in [old_number, new_number] {
                            row = row.child(
                                div()
                                    .w(px(44.))
                                    .flex_shrink_0()
                                    .pr(px(10.))
                                    .text_align(TextAlign::Right)
                                    .text_size(px(12.))
                                    .line_height(px(LINE_HEIGHT))
                                    .text_color(rgb(diff_colors.number))
                                    .child(number.map(|n| n.to_string()).unwrap_or_default()),
                            );
                        }
                        if !self.line_annotations.is_empty() {
                            row = row.child(
                                self.render_annotation_gutter_slot(new_number, "unified", cx),
                            );
                        }
                        row = row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .when(self.soft_wrap, |d| d.pr(px(8.)))
                                .cursor(gpui::CursorStyle::IBeam)
                                .line_height(px(LINE_HEIGHT))
                                .child(DiffLineElement {
                                    runs,
                                    selection: self
                                        .line_selection(&hits, row_index, false, index, colors),
                                    text: display_text,
                                    shaped,
                                    horizontal: (!self.soft_wrap)
                                        .then(|| self.horizontal_scroll.clone()),
                                    measurement: (!self.soft_wrap)
                                        .then(|| (self.measured_width.clone(), cx.entity_id())),
                                }),
                        );
                        let mut row = row.relative();
                        if let Some(action) = hunk_pill_rows.get(&row_index) {
                            row = row.child(
                                self.render_hunk_action_pill(action, "unified", cx)
                                    .absolute()
                                    .right(px(12.))
                                    .top(px(1.)),
                            );
                        }
                        content = content.child(row);
                        if let Some(nl) = new_number
                            && self.expanded_annotation_line == Some(nl)
                            && let Some(popover) = self.render_annotation_popover(nl, "unified", cx)
                        {
                            content = content.child(div().px_4().py_1p5().child(popover));
                        }
                    }
                    Row::Hunk {
                        id,
                        count,
                        first,
                        whitespace_count,
                    } => {
                        let _ = first;
                        let all_label = if whitespace_count > 0 {
                            format!("+{count} lines ({whitespace_count} whitespace-only)")
                        } else {
                            format!("+{count} more lines")
                        };
                        let expand_all_pill = div()
                            .id(SharedString::from(format!("glass-diff-hunk-{id}")))
                            .debug_selector(move || format!("glass-diff-hunk-{id}"))
                            .h(px(24.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(diff_colors.expander_border))
                            .bg(rgb(p.surface))
                            .text_size(px(11.))
                            .font_family(".SystemUIFont")
                            .text_color(rgb(p.text_muted))
                            .hover(|style| {
                                style
                                    .bg(rgb(p.surface_subtle))
                                    .text_color(rgb(p.text))
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.expand_hunk_all(id, cx);
                            }))
                            .child(all_label);
                        let mut bar = div()
                            .my(px(2.))
                            .h(px(42.))
                            .flex_shrink_0()
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .border_t_1()
                            .border_b_1()
                            .border_color(rgb(diff_colors.expander_border))
                            .bg(rgb(diff_colors.expander_bg))
                            .child(expand_all_pill);
                        if count > CONTEXT_STEP {
                            let step = CONTEXT_STEP;
                            let step_btn = |kind: &'static str, down: bool| {
                                div()
                                    .id(SharedString::from(format!(
                                        "glass-diff-hunk-{id}-{kind}"
                                    )))
                                    .debug_selector(move || {
                                        format!("glass-diff-hunk-{id}-{kind}")
                                    })
                                    .h(px(18.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(diff_colors.expander_border))
                                    .bg(rgb(p.surface))
                                    .text_size(px(10.))
                                    .font_family(".SystemUIFont")
                                    .text_color(rgb(p.text_muted))
                                    .hover(|style| {
                                        style
                                            .bg(rgb(p.surface_subtle))
                                            .text_color(rgb(p.text))
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if down {
                                            this.expand_hunk_top(id, step, cx);
                                        } else {
                                            this.expand_hunk_bottom(id, step, cx);
                                        }
                                    }))
                                    .child(format!("+{step}"))
                            };
                            bar = bar.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(step_btn("top", true))
                                    .child(step_btn("bottom", false)),
                            );
                        }
                        content = content.child(bar);
                    }
                }
            }
            let bottom = self.row_offsets.last().copied().unwrap_or(0.)
                - self.row_offsets.get(visible.end).copied().unwrap_or(0.);
            content = content.child(div().h(px(bottom.max(0.))).flex_shrink_0());
            body = body.child(content);
            root = root
                .child(
                    div()
                        .relative()
                        .w_full()
                        .when(self.fill_height, |viewport| {
                            viewport.flex_1().min_h_0().flex().flex_col()
                        })
                        .child(body)
                        .child(
                            Scrollbar::vertical(&self.scroll, &self.vertical_bar)
                                .theme(theme)
                                .render()
                                .debug_selector(|| "diff-card-vertical-scrollbar".into())
                                .absolute()
                                .right_0()
                                .top_0(),
                        ),
                )
                .when(!self.soft_wrap, |root| {
                    root.child(
                        Scrollbar::horizontal(&self.horizontal_scroll, &self.horizontal_bar)
                            .theme(theme)
                            .range(maximum, text_extent)
                            .render()
                            .debug_selector(|| "diff-card-horizontal-scrollbar".into()),
                    )
                });
        }
        root
    }
}

/// Builds paint runs for one diff row: syntax colors underneath, word-level
/// background tints on top. Runs are contiguous and cover the whole text.
pub(super) fn line_runs(
    text: &str,
    language: &str,
    colors: CodeColors,
    word_ranges: Option<&[Range<usize>]>,
    word_bg: Option<u32>,
) -> Vec<TextRun> {
    let syntax = crate::components::code_card::highlight_runs(text, language, colors);
    let mut boundaries: Vec<usize> = syntax
        .iter()
        .flat_map(|(range, _)| [range.start, range.end])
        .collect();
    if let Some(words) = word_ranges {
        boundaries.extend(words.iter().flat_map(|range| [range.start, range.end]));
    }
    boundaries.push(0);
    boundaries.push(text.len());
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut syntax_index = 0;
    let mut word_index = 0;
    let words = word_ranges.unwrap_or_default();
    let mut runs: Vec<TextRun> = boundaries
        .windows(2)
        .map(|pair| {
            let start = pair[0];
            while syntax_index < syntax.len() && syntax[syntax_index].0.end <= start {
                syntax_index += 1;
            }
            while word_index < words.len() && words[word_index].end <= start {
                word_index += 1;
            }
            let color = syntax
                .get(syntax_index)
                .filter(|(range, _)| range.start <= start && start < range.end)
                .map(|(_, color)| *color)
                .unwrap_or(colors.text);
            let tinted = word_bg.is_some()
                && words
                    .get(word_index)
                    .is_some_and(|range| range.start <= start && start < range.end);
            TextRun {
                letter_spacing: None,
                len: pair[1] - start,
                font: window_font(),
                color: gpui::rgb_to_hsla(rgb(color)),
                background_color: tinted.then(|| gpui::rgb_to_hsla(rgb(word_bg.unwrap()))),
                underline: None,
                strikethrough: None,
            }
        })
        .collect();
    if runs.is_empty() {
        runs.push(TextRun {
            letter_spacing: None,
            len: 0,
            font: window_font(),
            color: gpui::rgb_to_hsla(rgb(colors.text)),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    runs
}

/// True when two replaced lines differ only in whitespace: the non-whitespace
/// token sequence is identical but the raw text is not. Used to de-emphasize
/// formatting churn such as realigned `=` columns.
pub(super) fn is_whitespace_only_change(old: &str, new: &str) -> bool {
    old != new && old.split_whitespace().eq(new.split_whitespace())
}

/// Makes whitespace visible on de-emphasized rows so the exact spacing change
/// can be spotted at a glance: spaces render as `·`, tabs as `→`.
pub(super) fn visualize_whitespace(text: &str) -> SharedString {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            ' ' => out.push('·'),
            '\t' => out.push('→'),
            other if other.is_whitespace() => out.push('·'),
            other => out.push(other),
        }
    }
    out.into()
}

/// One muted run covering the whole (already visualized) line; de-emphasized
/// rows deliberately skip syntax and word coloring.
pub(super) fn dim_runs(text: &str, color: u32) -> Vec<TextRun> {
    vec![TextRun {
        letter_spacing: None,
        len: text.len(),
        font: window_font(),
        color: gpui::rgb_to_hsla(rgb(color)),
        background_color: None,
        underline: None,
        strikethrough: None,
    }]
}

// The selected code font is inherited from the card root at paint time.
pub(super) fn window_font() -> gpui::Font {
    gpui::font(".SystemUIFont")
}

pub(super) fn hit_diff_text(
    hits: &DiffTextHits,
    position: Point<Pixels>,
    old_column: Option<bool>,
) -> Option<(bool, DiffCursor, SharedString)> {
    let hits = hits.borrow();
    let (&(row, old), hit) = hits
        .iter()
        .filter(|((_, old), hit)| {
            old_column.map_or_else(|| hit.bounds.contains(&position), |column| *old == column)
        })
        .min_by(|(_, first), (_, second)| {
            let distance = |hit: &DiffTextHit| {
                if position.y < hit.bounds.top() {
                    f32::from(hit.bounds.top() - position.y)
                } else if position.y > hit.bounds.bottom() {
                    f32::from(position.y - hit.bounds.bottom())
                } else {
                    0.
                }
            };
            distance(first).total_cmp(&distance(second))
        })?;
    let offset = hit.shape.closest_index_for_position(
        gpui::point(position.x - hit.origin_x, position.y - hit.bounds.top()),
        px(LINE_HEIGHT),
    );
    Some((
        old,
        (row, offset_in(&hit.display, &hit.source, offset)),
        hit.source.clone(),
    ))
}

pub(super) struct DiffLineSelection {
    pub(super) hits: DiffTextHits,
    pub(super) key: (usize, bool),
    pub(super) source: SharedString,
    pub(super) range: Option<Range<usize>>,
    pub(super) color: u32,
}

/// Paints one highlighted code line, including per-run background tints.
pub(super) struct DiffLineElement {
    pub(super) selection: Option<DiffLineSelection>,
    pub(super) text: SharedString,
    pub(super) runs: Vec<TextRun>,
    pub(super) shaped: Option<Rc<EditorLine>>,
    pub(super) horizontal: Option<ScrollHandle>,
    pub(super) measurement: Option<(Rc<std::cell::Cell<Pixels>>, gpui::EntityId)>,
}

pub(super) struct DiffLinePrepaint {
    pub(super) line: Option<Rc<EditorLine>>,
}

impl IntoElement for DiffLineElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for DiffLineElement {
    type RequestLayoutState = ();
    type PrepaintState = DiffLinePrepaint;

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
        let mut style = Style::default();
        style.size.height = self
            .shaped
            .as_ref()
            .map_or(px(LINE_HEIGHT), |line| line.wrapped_height(px(LINE_HEIGHT)))
            .into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let line = if let Some(line) = self.shaped.clone() {
            line
        } else {
            let style = window.text_style();
            let mut runs = self.runs.clone();
            for run in &mut runs {
                run.font = style.font();
            }
            Rc::new(EditorLine::shape(
                window,
                false,
                self.text.clone(),
                style.font_size.to_pixels(window.rem_size()),
                &runs,
                None,
            ))
        };
        if let Some((hint, owner)) = &self.measurement {
            let width = line.x_for_index(line.len());
            if width > hint.get() {
                hint.set(width);
                let owner = *owner;
                cx.defer(move |cx| cx.notify(owner));
            }
        }
        DiffLinePrepaint { line: Some(line) }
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
        if let Some(line) = prepaint.line.take() {
            let origin = gpui::point(
                bounds.origin.x
                    + self
                        .horizontal
                        .as_ref()
                        .map_or(px(0.), |scroll| scroll.offset().x),
                bounds.origin.y,
            );
            line.paint_background(origin, px(LINE_HEIGHT), window, cx);
            if let Some(selection) = &self.selection {
                selection.hits.borrow_mut().insert(
                    selection.key,
                    DiffTextHit {
                        bounds,
                        origin_x: origin.x,
                        shape: line.clone(),
                        display: self.text.clone(),
                        source: selection.source.clone(),
                    },
                );
                if let Some(range) = &selection.range {
                    let start = offset_in(&selection.source, &self.text, range.start);
                    let end = offset_in(&selection.source, &self.text, range.end);
                    for rect in line.selection_rects(start..end, origin, px(LINE_HEIGHT), false) {
                        window.paint_quad(gpui::fill(rect, rgb(selection.color)));
                    }
                }
            }
            line.paint(origin, px(LINE_HEIGHT), window, cx);
        }
    }
}
