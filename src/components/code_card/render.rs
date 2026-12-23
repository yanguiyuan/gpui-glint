use super::*;

impl CodeCard {
    pub(super) fn viewport_horizontal_scrollbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.viewport_scrollbar(false, cx)
    }

    pub(super) fn viewport_scrollbar(&self, vertical: bool, cx: &mut Context<Self>) -> gpui::Div {
        let entity = cx.entity();
        let scroll = if vertical {
            if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            }
        } else {
            self.scroll.clone()
        };
        let drag = if vertical {
            self.vertical_scrollbar_drag.clone()
        } else {
            self.scrollbar_drag.clone()
        };
        let dark = self.dark;
        let jetbrains_dark = self.effective_theme() == crate::theme::ThemePreset::JetBrainsDark;
        div()
            .when(vertical, |rail| rail.w(px(12.)).h_full())
            .when(!vertical, |rail| rail.h(px(12.)).w_full())
            .flex_shrink_0()
            .debug_selector(move || {
                if vertical {
                    "code-card-vertical-scrollbar"
                } else {
                    "code-card-horizontal-scrollbar"
                }
                .into()
            })
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        let maximum = if vertical {
                            scroll.max_offset().y
                        } else {
                            entity
                                .read(cx)
                                .viewport_cache
                                .as_ref()
                                .map_or(px(0.), |cache| {
                                    let gutter = viewport_gutter_width(cache.ranges.len())
                                        + if entity.read(cx).json_folding
                                            && entity.read(cx).is_foldable()
                                        {
                                            px(16.)
                                        } else {
                                            px(0.)
                                        };
                                    (cache.width + gutter + px(26.) - bounds.size.width).max(px(0.))
                                })
                        };
                        let extent = if vertical {
                            bounds.size.height
                        } else {
                            bounds.size.width
                        };
                        if maximum <= px(0.) || extent <= px(4.) {
                            return None;
                        }
                        let track = bounds.inset(px(2.));
                        let length = if vertical {
                            track.size.height
                        } else {
                            track.size.width
                        };
                        let width = (length * (extent / (extent + maximum)))
                            .max(px(24.))
                            .min(length);
                        let travel = length - width;
                        let offset = if vertical {
                            scroll.offset().y
                        } else {
                            scroll.offset().x
                        };
                        let position = travel * (-offset / maximum).clamp(0., 1.);
                        let thumb = if vertical {
                            Bounds::new(
                                point(bounds.left() + px(3.), track.top() + position),
                                size(px(6.), width),
                            )
                        } else {
                            Bounds::new(
                                point(track.left() + position, bounds.top() + px(3.)),
                                size(width, px(6.)),
                            )
                        };
                        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                        let mut ruler_ticks: Vec<(f32, u8)> = Vec::new();
                        if vertical && active_editor_settings(cx).overview_ruler {
                            let card = entity.read(cx);
                            let total_len = card.content.len().max(1) as f32;
                            if let Some((content, _, matches)) = &card.occurrence_cache
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 0));
                                    }
                                }
                            }
                            if let Some((content, query, matches)) = &card.search_cache
                                && content == &card.content
                                && query == &card.search_query
                                && !query.is_empty()
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 1));
                                    }
                                }
                            }
                            if let Some((content, diags)) = &card.diagnostics
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for diag in diags.iter() {
                                    let ratio = (diag.range.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    let kind = match diag.severity {
                                        CodeDiagnosticSeverity::Error => 2,
                                        CodeDiagnosticSeverity::Warning => 3,
                                        CodeDiagnosticSeverity::Info => 0,
                                    };
                                    if last_bucket != Some(bucket) || kind == 2 {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, kind));
                                    }
                                }
                            }
                        }
                        Some((hitbox, thumb, track, maximum, travel, scroll.clone(), ruler_ticks))
                    },
                    move |_, geometry, window, _| {
                        let Some((hitbox, thumb, track, maximum, travel, scroll, ruler_ticks)) =
                            geometry
                        else {
                            return;
                        };
                        for (ratio, kind) in ruler_ticks {
                            let y = track.top() + track.size.height * ratio;
                            let color = match kind {
                                2 => rgba(if dark { 0xf87171ee } else { 0xdc2626ee }),
                                3 => rgba(if dark { 0xfbbf24dd } else { 0xd97706dd }),
                                1 => rgba(if dark { 0xfbbf24cc } else { 0xd97706cc }),
                                _ => rgba(if dark { 0x60a5fabb } else { 0x2563ebaa }),
                            };
                            window.paint_quad(gpui::fill(
                                Bounds::new(point(track.left() + px(1.), y), size(px(6.), px(2.))),
                                color,
                            ));
                        }
                        window.paint_quad(gpui::quad(
                            thumb,
                            px(3.),
                            rgba(if jetbrains_dark {
                                0xffffff28
                            } else if dark {
                                0xffffff55
                            } else {
                                0x00000044
                            }),
                            px(0.),
                            rgba(0),
                            Default::default(),
                        ));
                        window.set_cursor_style(gpui::CursorStyle::Arrow, &hitbox);
                        let down_scroll = scroll.clone();
                        let down_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !hitbox.is_hovered(window)
                            {
                                return;
                            }
                            cx.stop_propagation();
                            window.prevent_default();
                            let grab = if thumb.contains(&event.position) {
                                if vertical {
                                    event.position.y - thumb.top()
                                } else {
                                    event.position.x - thumb.left()
                                }
                            } else {
                                if vertical {
                                    thumb.size.height / 2.
                                } else {
                                    thumb.size.width / 2.
                                }
                            };
                            down_drag.set(Some(grab));
                            Self::set_scrollbar_position(
                                &down_scroll,
                                if vertical {
                                    event.position.y - grab - track.top()
                                } else {
                                    event.position.x - grab - track.left()
                                },
                                travel,
                                maximum,
                                vertical,
                            );
                            window.refresh();
                        });
                        let move_scroll = scroll.clone();
                        let move_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            if let Some(grab) = move_drag.get() {
                                if !event.dragging() {
                                    move_drag.set(None);
                                } else {
                                    Self::set_scrollbar_position(
                                        &move_scroll,
                                        if vertical {
                                            event.position.y - grab - track.top()
                                        } else {
                                            event.position.x - grab - track.left()
                                        },
                                        travel,
                                        maximum,
                                        vertical,
                                    );
                                    cx.stop_propagation();
                                }
                                window.refresh();
                            }
                        });
                        let up_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && up_drag.take().is_some()
                            {
                                cx.stop_propagation();
                                window.refresh();
                            }
                        });
                    },
                )
                .size_full(),
            )
    }

    pub(super) fn set_scrollbar_position(
        scroll: &ScrollHandle,
        position: Pixels,
        travel: Pixels,
        maximum: Pixels,
        vertical: bool,
    ) {
        let ratio = if travel > px(0.) {
            (position / travel).clamp(0., 1.)
        } else {
            0.
        };
        let offset = scroll.offset();
        scroll.set_offset(if vertical {
            point(offset.x, -maximum * ratio)
        } else {
            point(-maximum * ratio, offset.y)
        });
    }

    /// Returns true when the viewport used the wheel delta itself, so the
    /// caller can keep the conversation from scrolling at the same time.
    pub(super) fn viewport_wheel(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.activate_window(window, cx);
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
        if event.modifiers.shift {
            if self.soft_wrap {
                return false;
            }
            let (width, gutter_width) =
                self.viewport_cache
                    .as_ref()
                    .map_or((px(0.), px(42.)), |cache| {
                        (
                            cache.width,
                            viewport_gutter_width(cache.ranges.len())
                                + if self.json_folding && self.is_foldable() {
                                    px(16.)
                                } else {
                                    px(0.)
                                },
                        )
                    });
            let bounds = self.viewport_scroll.0.borrow().base_handle.bounds();
            let max = (width + gutter_width + px(26.) - bounds.size.width).max(px(0.));
            let offset = self.scroll.offset();
            let horizontal = if event.modifiers.shift && delta.x == px(0.) {
                delta.y
            } else {
                delta.x
            };
            let next = (offset.x + horizontal).clamp(-max, px(0.));
            self.scroll.set_offset(point(next, px(0.)));
            if next != offset.x {
                cx.notify();
            }
            // Shift+wheel is horizontal intent for this card; never let it turn
            // into a vertical conversation scroll.
            true
        } else {
            let handle = if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            };
            let offset = handle.offset();
            let next = (offset.y + delta.y).clamp(-handle.max_offset().y, px(0.));
            if next != offset.y {
                handle.set_offset(point(offset.x, next));
                cx.notify();
                true
            } else {
                false
            }
        }
    }
    pub(super) fn sticky_line_indent(line: &str) -> usize {
        let mut indent = 0usize;
        for ch in line.chars() {
            match ch {
                ' ' => indent += 1,
                '\t' => indent += 4,
                _ => break,
            }
        }
        indent
    }

    pub(super) fn is_sticky_ignorable(trimmed: &str) -> bool {
        trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
            || trimmed.starts_with('#')
    }

    pub(super) fn is_sticky_scope_opener(trimmed: &str) -> bool {
        trimmed.ends_with('{') || trimmed.ends_with(':') || trimmed.ends_with("=>")
    }

    fn sticky_scope_lines(
        content: &str,
        ranges: &[Range<usize>],
        target_line: usize,
    ) -> Vec<usize> {
        const MAX_STICKY_SCOPES: usize = 5;
        if target_line == 0 || target_line >= ranges.len() {
            return Vec::new();
        }
        let mut min_indent = None;
        for idx in target_line..ranges.len() {
            let line = &content[ranges[idx].clone()];
            if !Self::is_sticky_ignorable(line.trim()) {
                min_indent = Some(Self::sticky_line_indent(line));
                break;
            }
        }
        let Some(mut min_indent) = min_indent else {
            return Vec::new();
        };
        let mut scopes = Vec::new();
        for idx in (0..target_line).rev() {
            let line = &content[ranges[idx].clone()];
            let trimmed = line.trim();
            if Self::is_sticky_ignorable(trimmed) {
                continue;
            }
            let indent = Self::sticky_line_indent(line);
            if indent < min_indent {
                min_indent = indent;
                if Self::is_sticky_scope_opener(trimmed) {
                    scopes.push(idx);
                }
                if indent == 0 {
                    break;
                }
            }
        }
        scopes.reverse();
        if scopes.len() > MAX_STICKY_SCOPES {
            scopes.drain(..scopes.len() - MAX_STICKY_SCOPES);
        }
        scopes
    }

    pub(super) fn sticky_scopes_for_scroll(
        content: &str,
        ranges: &[Range<usize>],
        scroll_top: f32,
        line_height: f32,
        visible: Option<&[usize]>,
        row_offsets: Option<&[f32]>,
    ) -> Vec<usize> {
        if scroll_top <= 0.5 || ranges.is_empty() || line_height <= 0. {
            return Vec::new();
        }
        let max_line = ranges.len() - 1;
        // Folded blocks hide rows, so a scroll row maps to a later source line.
        let source_line = |row: usize| match visible {
            Some(rows) if !rows.is_empty() => rows[row.min(rows.len() - 1)].min(max_line),
            _ => row.min(max_line),
        };
        let row_at_y = |y: f32| match row_offsets {
            Some(offsets) if offsets.len() >= 2 => offsets
                .partition_point(|offset| *offset <= y)
                .saturating_sub(1),
            _ => (y / line_height).floor() as usize,
        };
        let base_probe = source_line(row_at_y(scroll_top));
        let mut scopes = Self::sticky_scope_lines(content, ranges, base_probe);
        while !scopes.is_empty() {
            let probe = source_line(row_at_y(scroll_top + scopes.len() as f32 * line_height));
            let next = Self::sticky_scope_lines(content, ranges, probe);
            let prev_len = scopes.len();
            scopes.retain(|line| next.contains(line));
            if scopes.len() == prev_len {
                break;
            }
        }
        scopes
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sticky_scopes(
        &self,
        scopes: &[usize],
        ranges: &[Range<usize>],
        tokens: &[(Range<usize>, TokenKind)],
        refs: &[TextReference],
        gutter_width: Pixels,
        folding: bool,
        scroll_x: Pixels,
        font: &gpui::Font,
        font_size: Pixels,
        line_height: Pixels,
        colors: CodeColors,
        use_viewport_scroll: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if scopes.is_empty() {
            return None;
        }
        let gutter_pr = if folding { 5. } else { 9. };
        let reference_theme = self.reference_theme();
        let input = cx.entity();
        let rows = scopes
            .iter()
            .filter_map(|&index| {
                let range = ranges.get(index)?.clone();
                let start = range.start;
                let runs = token_slice(tokens, range.clone())
                    .iter()
                    .map(|(token, kind)| TextRun {
                        letter_spacing: None,
                        len: token.end.min(range.end) - token.start.max(range.start),
                        font: font.clone(),
                        color: gpui::rgb_to_hsla(rgb(kind.color(colors))),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    })
                    .collect::<Vec<_>>();
                let runs = reference_runs(runs, start, refs, reference_theme);
                let shaped = EditorLine::shape(
                    window,
                    false,
                    self.content[range].to_owned().into(),
                    font_size,
                    &runs,
                    None,
                );
                let line_number = (index + 1).to_string();
                let target_y = -(index as f32 * f32::from(line_height));
                Some(
                    div()
                        .id(SharedString::from(format!("code-sticky-line:{index}")))
                        .debug_selector(move || format!("code-sticky-line:{index}"))
                        .w_full()
                        .h(line_height)
                        .flex()
                        .cursor_pointer()
                        .hover(|row| row.bg(rgb(colors.head).opacity(0.45)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if use_viewport_scroll {
                                if this.soft_wrap {
                                    if let Some(cache) = &this.viewport_cache
                                        && let Ok(vis) = cache.visible.binary_search(&index)
                                        && let Some(&offset_y) = cache.row_offsets.get(vis)
                                    {
                                        let max_y =
                                            f32::from(this.scroll_y.max_offset().y).max(0.);
                                        let x = this.scroll_y.offset().x;
                                        this.scroll_y
                                            .set_offset(point(x, px(-offset_y.min(max_y))));
                                    }
                                } else {
                                    this.viewport_scroll
                                        .scroll_to_item(index, gpui::ScrollStrategy::Top);
                                }
                            } else {
                                let x = this.scroll_y.offset().x;
                                this.scroll_y.set_offset(point(x, px(target_y)));
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(gutter_width)
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_family(crate::code_font::family())
                                .overflow_hidden()
                                .pr(px(gutter_pr))
                                .border_r_1()
                                .border_color(rgb(colors.border))
                                .when(colors == CodeColors::JETBRAINS_DARK, |gutter| {
                                    gutter.text_color(rgb(0x585c65))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .text_right()
                                        .debug_selector(move || {
                                            format!("code-sticky-line-number:{index}")
                                        })
                                        .child(line_number),
                                )
                                .when(folding, |gutter| gutter.child(div().w(px(16.)).h_full())),
                        )
                        .child(
                            div().flex_1().min_w_0().h_full().overflow_hidden().child(
                                div()
                                    .relative()
                                    .ml(px(8.) + scroll_x)
                                    .w(shaped.width.max(px(1.)) + px(18.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .child(CodeLine {
                                        input: input.clone(),
                                        start,
                                        width: shaped.width,
                                        line: shaped,
                                        line_height,
                                        search_matches: Vec::new(),
                                        occurrence_matches: Vec::new(),
                                    }),
                            ),
                        )
                        .into_any_element(),
                )
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return None;
        }
        Some(
            div()
                .debug_selector(|| "code-card-sticky-scopes".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bg(rgb(colors.surface))
                .border_b_1()
                .border_color(rgb(colors.border))
                .shadow_sm()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    fn parse_inline_conflicts(
        content: &str,
        ranges: &[Range<usize>],
    ) -> Vec<(usize, usize, usize, String, String)> {
        let mut hunks = Vec::new();
        let mut start: Option<(usize, String)> = None;
        let mut mid: Option<usize> = None;
        for (line_idx, range) in ranges.iter().enumerate() {
            let line = content[range.clone()].trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("<<<<<<<") {
                start = Some((line_idx, rest.trim().to_owned()));
                mid = None;
            } else if start.is_some() && mid.is_none() && line.starts_with("=======") {
                mid = Some(line_idx);
            } else if let (Some((s, ours)), Some(m)) = (&start, mid)
                && let Some(rest) = line.strip_prefix(">>>>>>>")
            {
                hunks.push((*s, m, line_idx, ours.clone(), rest.trim().to_owned()));
                start = None;
                mid = None;
            }
        }
        hunks
    }

    fn resolve_inline_conflict(&mut self, hunk_index: usize, side: usize, cx: &mut Context<Self>) {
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
        let hunks = Self::parse_inline_conflicts(&self.content, &ranges);
        let Some((s, m, e, _, _)) = hunks
            .get(hunk_index)
            .map(|(s, m, e, _, _)| (*s, *m, *e, (), ()))
        else {
            return;
        };
        let replace_start = ranges[s].start;
        let replace_end = if e + 1 < ranges.len() {
            ranges[e + 1].start
        } else {
            self.content.len()
        };
        let ours_start = if s + 1 < ranges.len() {
            ranges[s + 1].start
        } else {
            ranges[m].start
        };
        let ours = &self.content[ours_start..ranges[m].start];
        let theirs_start = if m + 1 < ranges.len() {
            ranges[m + 1].start
        } else {
            ranges[e].start
        };
        let theirs = &self.content[theirs_start..ranges[e].start];
        let replacement = match side {
            0 => ours.to_owned(),
            1 => theirs.to_owned(),
            _ => format!("{ours}{theirs}"),
        };
        if !self.read_only {
            self.remember();
        }
        let mut next = String::with_capacity(self.content.len());
        next.push_str(&self.content[..replace_start]);
        next.push_str(&replacement);
        next.push_str(&self.content[replace_end..]);
        self.content = next.into();
        let cursor = (replace_start + replacement.len()).min(self.content.len());
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.changed(cx);
    }

    fn attach_editing_actions(&self, card: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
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

    fn render_viewport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
    ) -> gpui::Div {
        let refs = self.resolved_references();
        let reference_theme = self.reference_theme();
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
            dark: self.dark,
            theme: self.effective_theme(),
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
        let is_json = self.is_json();
        let is_markdown = matches!(
            self.language.to_ascii_lowercase().as_str(),
            "md" | "markdown"
        );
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
            let cache = self.viewport_cache.as_ref().unwrap();
            Self::parse_inline_conflicts(&self.content, &cache.ranges)
        } else {
            Vec::new()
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
                let conflict_total = inline_conflicts.len();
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
                        let conflict_role = inline_conflicts.iter().enumerate().find_map(
                            |(h, (s, m, e, ours_lbl, theirs_lbl))| {
                                if index < *s || index > *e {
                                    None
                                } else {
                                    Some((h, *s, *m, *e, ours_lbl.clone(), theirs_lbl.clone()))
                                }
                            },
                        );
                        let row_bg = match &conflict_role {
                            Some((_, s, m, e, _, _)) => {
                                if index == *s {
                                    Some(if this.dark {
                                        rgba(0x2563eb45)
                                    } else {
                                        rgb(0xc7dcff)
                                    })
                                } else if index > *s && index < *m {
                                    Some(if this.dark {
                                        rgba(0x2563eb1f)
                                    } else {
                                        rgb(0xeff5ff)
                                    })
                                } else if index == *m {
                                    Some(if this.dark {
                                        rgba(0x16a34a40)
                                    } else {
                                        rgb(0xccebd6)
                                    })
                                } else if index > *m && index < *e {
                                    Some(if this.dark {
                                        rgba(0x16a34a1c)
                                    } else {
                                        rgb(0xedf9f0)
                                    })
                                } else {
                                    Some(if this.dark {
                                        rgba(0x16a34a28)
                                    } else {
                                        rgb(0xdaf2e1)
                                    })
                                }
                            }
                            None => None,
                        };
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
                        if let Some((h, s, m, e, ours_lbl, theirs_lbl)) = conflict_role
                            && (index == s || index == m || index == e)
                        {
                            let accent_text = if this.dark { 0x93c5fd } else { 0x1d4ed8 };
                            let incoming_text = if this.dark { 0x86efac } else { 0x15803d };
                            let bar = if index == s {
                                let label = if ours_lbl.is_empty() {
                                    "当前".to_owned()
                                } else {
                                    format!("当前 · {ours_lbl}")
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_size(px(11.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(colors.text))
                                                    .child(label),
                                            )
                                            .children(
                                                [
                                                    ("采用当前", 0usize),
                                                    ("采用传入", 1usize),
                                                    ("保留两者", 2usize),
                                                ]
                                                .into_iter()
                                                .map(|(btn_label, side)| {
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "inline-merge-choice:{h}:{side}"
                                                        )))
                                                        .debug_selector(move || {
                                                            format!("merge-choice:{h}:{side}")
                                                        })
                                                        .cursor_pointer()
                                                        .text_color(rgb(accent_text))
                                                        .hover(|s| s.underline())
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.resolve_inline_conflict(
                                                                    h, side, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(btn_label)
                                                }),
                                            ),
                                    )
                                    .child(div().text_color(rgb(colors.comment)).child(format!(
                                        "{}/{}",
                                        h + 1,
                                        conflict_total
                                    )))
                            } else if index == m {
                                let label = if theirs_lbl.is_empty() {
                                    "传入".to_owned()
                                } else {
                                    format!("传入 · {theirs_lbl}")
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(incoming_text))
                                    .child(label)
                            } else {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .border_b_1()
                                    .border_color(rgb(incoming_text).opacity(0.4))
                            };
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
                                                div()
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
                                                    .child(note.clone())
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

    #[allow(clippy::too_many_arguments)]
    fn render_viewport_wrapped(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: CodeColors,
        font: gpui::Font,
        font_size: Pixels,
        gutter_width: Pixels,
        folding: bool,
        annotations: Option<Rc<Vec<SharedString>>>,
        refs: &[TextReference],
        reference_theme: ThemePreset,
        search_matches: &[Range<usize>],
        occurrence_matches: &[Range<usize>],
        pending_reveal: Option<(Range<usize>, usize)>,
    ) -> gpui::Div {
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
            let cache = self.viewport_cache.as_ref().unwrap();
            Self::parse_inline_conflicts(&self.content, &cache.ranges)
        } else {
            Vec::new()
        };
        let conflict_total = inline_conflicts.len();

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
            let conflict_role = inline_conflicts.iter().enumerate().find_map(
                |(h, (s, m, e, ours_lbl, theirs_lbl))| {
                    if index < *s || index > *e {
                        None
                    } else {
                        Some((h, *s, *m, *e, ours_lbl.clone(), theirs_lbl.clone()))
                    }
                },
            );
            let row_bg = match &conflict_role {
                Some((_, s, m, e, _, _)) => {
                    if index == *s {
                        Some(if self.dark {
                            rgba(0x2563eb45)
                        } else {
                            rgb(0xc7dcff)
                        })
                    } else if index > *s && index < *m {
                        Some(if self.dark {
                            rgba(0x2563eb1f)
                        } else {
                            rgb(0xeff5ff)
                        })
                    } else if index == *m {
                        Some(if self.dark {
                            rgba(0x16a34a40)
                        } else {
                            rgb(0xccebd6)
                        })
                    } else if index > *m && index < *e {
                        Some(if self.dark {
                            rgba(0x16a34a1c)
                        } else {
                            rgb(0xedf9f0)
                        })
                    } else {
                        Some(if self.dark {
                            rgba(0x16a34a28)
                        } else {
                            rgb(0xdaf2e1)
                        })
                    }
                }
                None => None,
            };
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
            if let Some((h, s, m, e, ours_lbl, theirs_lbl)) = conflict_role
                && (index == s || index == m || index == e)
            {
                let accent_text = if self.dark { 0x93c5fd } else { 0x1d4ed8 };
                let incoming_text = if self.dark { 0x86efac } else { 0x15803d };
                let bar = if index == s {
                    let label = if ours_lbl.is_empty() {
                        "当前".to_owned()
                    } else {
                        format!("当前 · {ours_lbl}")
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(11.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.text))
                                        .child(label),
                                )
                                .children(
                                    [
                                        ("采用当前", 0usize),
                                        ("采用传入", 1usize),
                                        ("保留两者", 2usize),
                                    ]
                                    .into_iter()
                                    .map(|(btn_label, side)| {
                                        div()
                                            .id(SharedString::from(format!(
                                                "inline-merge-choice:{h}:{side}"
                                            )))
                                            .debug_selector(move || {
                                                format!("merge-choice:{h}:{side}")
                                            })
                                            .cursor_pointer()
                                            .text_color(rgb(accent_text))
                                            .hover(|s| s.underline())
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.resolve_inline_conflict(h, side, cx);
                                            }))
                                            .child(btn_label)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .text_color(rgb(colors.comment))
                                .child(format!("{}/{}", h + 1, conflict_total)),
                        )
                } else if index == m {
                    let label = if theirs_lbl.is_empty() {
                        "传入".to_owned()
                    } else {
                        format!("传入 · {theirs_lbl}")
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(incoming_text))
                        .child(label)
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .border_b_1()
                        .border_color(rgb(incoming_text).opacity(0.4))
                };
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
                                    div()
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
                                        .child(note.clone())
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

impl Render for CodeCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activate_window(window, cx);
        let colors = CodeColors::for_theme(self.effective_theme());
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
                                self.effective_theme(),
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
            dark: self.dark,
            theme: self.effective_theme(),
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
                                self.dark,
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
                        rich.runs(start..end, &font, window.text_style().color, self.dark)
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
                        reference_runs(runs, start, &refs, self.reference_theme())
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
                        reference_runs(runs, start, &refs, self.reference_theme())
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
                        reference_runs(runs, start, &refs, self.reference_theme())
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
                        reference_runs(runs, start, &refs, self.reference_theme())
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
                if self.dark {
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
                self.reference_theme(),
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
            let theme = self.effective_theme();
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
                .hover(|style| style.bg(rgba(if self.dark { 0xffffff14 } else { 0x0000000a })))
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
                            let field = cx.new(|cx| {
                                CodeCard::new(cx, "text", "https://")
                                    .prose(true)
                                    .dark(this.dark)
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

