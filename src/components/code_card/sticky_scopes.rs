use super::*;

impl CodeCard {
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
    pub(super) fn render_sticky_scopes(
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
        let reference_theme = self.reference_theme(cx);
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

}
