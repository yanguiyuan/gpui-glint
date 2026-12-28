use super::*;

impl DocumentEditor {
    pub(super) fn rich(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::AnyElement {
        self.rich_leaf(nodes, false, cx)
    }
    pub(super) fn highlighted_text(
        &self,
        text: impl Into<SharedString>,
        cx: &gpui::App,
    ) -> StyledText {
        let text = text.into();
        let highlights = crate::components::search_highlight::apply_styles(
            &text,
            vec![(0..text.len(), HighlightStyle::default())],
            &self.search_query,
            self.resolved_theme(cx).is_dark(),
        );
        StyledText::new(text).with_highlights(highlights)
    }
    pub(super) fn rich_leaf(
        &self,
        nodes: &[Node],
        empty_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // Task markers are drawn by the enclosing list's marker column.
        let task = matches!(nodes.first(), Some(Node::Task(_)));
        let nodes = if task { &nodes[1..] } else { nodes };
        if let Some(id) = self.rendering_block
            && !self.render_static_rich.get()
            && self.source_mode != Some(id)
            && let Some(view) = self.views.get(&id)
        {
            let index = self.leaf_cursor.get();
            if let Some(editor) = view.inline.get(index) {
                if nodes.is_empty() && !task && !empty_item {
                    return div().into_any_element();
                }
                self.leaf_cursor.set(index + 1);
                if (self.preview || self.active != Some(id)) && nodes_contain_math(nodes) {
                    // Render inline `$...$` formulas through the static `inline()` path
                    // so `format_math_inline` formats LaTeX instead of showing raw source.
                } else {
                    editor.update(cx, |editor, cx| {
                        editor.set_read_only(self.preview, cx);
                        editor.set_preview_links(self.preview && self.preview_links, cx);
                    });
                    return editor.clone().into_any_element();
                }
            }
        }
        if nodes.is_empty() {
            return div().into_any_element();
        }
        let mut text = String::new();
        let mut highlights = Vec::new();
        let mut links = Vec::new();
        let theme = self.resolved_theme(cx);
        inline(
            nodes,
            &mut text,
            &mut highlights,
            &mut links,
            HighlightStyle::default(),
            theme,
        );
        let highlights = crate::components::search_highlight::apply_styles(
            &text,
            highlights,
            &self.search_query,
            theme.is_dark(),
        );
        let entity = cx.entity();
        let base_id = self
            .rendering_block
            .unwrap_or(0)
            .wrapping_mul(1024)
            .wrapping_add(self.leaf_cursor.get() as u64);
        if !text.contains('\n') {
            let styled = StyledText::new(text).with_highlights(highlights);
            let ranges = links.iter().map(|(range, _)| range.clone()).collect();
            return InteractiveText::new(("document-inline", base_id), styled)
                .on_click(ranges, move |index, _, cx| {
                    if let Some((_, url)) = links.get(index) {
                        entity.update(cx, |_, cx| {
                            cx.emit(DocumentEvent::LinkActivated(url.clone().into()))
                        });
                        cx.stop_propagation();
                    }
                })
                .into_any_element();
        }
        // Split soft-break lines into separate flex rows so GPUI measures wrapped
        // multi-line paragraphs accurately inside `gpui::list` without overlapping
        // subsequent blocks.
        let mut column = div().w_full().min_w_0().flex().flex_col();
        let mut offset = 0usize;
        for (line_idx, segment) in text.split('\n').enumerate() {
            let line_start = offset;
            let line_end = line_start + segment.len();
            offset = line_end + 1;
            if segment.is_empty() {
                column = column.child(div().h(px(24.)));
                continue;
            }
            let line_highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = highlights
                .iter()
                .filter_map(|(range, style)| {
                    let s = range.start.max(line_start);
                    let e = range.end.min(line_end);
                    (s < e).then_some(((s - line_start)..(e - line_start), *style))
                })
                .collect();
            let line_links: Vec<(std::ops::Range<usize>, String)> = links
                .iter()
                .filter_map(|(range, url)| {
                    let s = range.start.max(line_start);
                    let e = range.end.min(line_end);
                    (s < e).then_some(((s - line_start)..(e - line_start), url.clone()))
                })
                .collect();
            let ranges = line_links.iter().map(|(r, _)| r.clone()).collect();
            let styled = StyledText::new(segment.to_owned()).with_highlights(line_highlights);
            let entity = entity.clone();
            let line_id = base_id.wrapping_mul(64).wrapping_add(line_idx as u64);
            column = column.child(
                div().w_full().min_w_0().child(
                    InteractiveText::new(("document-inline-line", line_id), styled).on_click(
                        ranges,
                        move |index, _, cx| {
                            if let Some((_, url)) = line_links.get(index) {
                                entity.update(cx, |_, cx| {
                                    cx.emit(DocumentEvent::LinkActivated(url.clone().into()))
                                });
                                cx.stop_propagation();
                            }
                        },
                    ),
                ),
            );
        }
        column.into_any_element()
    }
    pub(super) fn cached_math_block(&self, expr: &str, theme: ThemePreset) -> gpui::Div {
        let ast = {
            let mut cache = self.math_ast_cache.borrow_mut();
            if let Some(ast) = cache.get(expr) {
                ast.clone()
            } else {
                if cache.len() >= 256 {
                    cache.clear();
                }
                let parsed: Rc<[MathNode]> = parse_math(expr).into();
                cache.insert(expr.to_owned(), parsed.clone());
                parsed
            }
        };
        render_math_ast(&ast, theme)
    }
    pub(super) fn next_fenced_key(&self) -> (u64, usize) {
        let ord = self.fenced_cursor.get();
        self.fenced_cursor.set(ord + 1);
        (self.rendering_block.unwrap_or(0), ord)
    }
    pub(super) fn cached_extract_callout(
        &self,
        children: &[Node],
    ) -> Option<Rc<(crate::components::CalloutHeader, Vec<Node>, Vec<(String, String)>)>> {
        if let Some(block_id) = self.rendering_block
            && self.fenced_cursor.get() == 0
        {
            let mut cache = self.callout_cache.borrow_mut();
            if let Some(entry) = cache.get(&block_id) {
                return entry.clone();
            }
            let parsed = extract_callout(children).map(Rc::new);
            cache.insert(block_id, parsed.clone());
            return parsed;
        }
        extract_callout(children).map(Rc::new)
    }
    pub(super) fn render_callout_block(
        &self,
        header: crate::components::CalloutHeader,
        raw_children: &[Node],
        body_nodes: Vec<Node>,
        evidence: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.resolved_theme(cx);
        let t = theme.tokens();
        let (accent, _, default_border) = header.kind.colors(theme);
        let is_evidence = header.kind == crate::components::CalloutKind::Evidence;
        let bg = if is_evidence {
            rgba((t.text << 8) | if theme.is_dark() { 0x10 } else { 0x08 })
        } else {
            rgba((accent << 8) | if theme.is_dark() { 0x1c } else { 0x10 })
        };
        let border = if is_evidence {
            rgba((default_border << 8) | 0xff)
        } else {
            rgba((accent << 8) | if theme.is_dark() { 0x38 } else { 0x33 })
        };
        let divider_border = rgba((accent << 8) | 0x26);
        let toggle_key = format!(
            "{}:{}:{}",
            self.rendering_block.unwrap_or(0),
            header.kind.default_title(),
            header.title
        );
        let is_collapsed = match header.collapsible {
            Some(default_collapsed) => self
                .collapsed_callouts
                .get(&toggle_key)
                .copied()
                .unwrap_or(default_collapsed),
            None => false,
        };
        let has_body = !body_nodes.is_empty();
        let has_evidence = !evidence.is_empty();

        let mut header_row = div()
            .id(SharedString::from(format!("callout-hdr-{toggle_key}")))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(header.kind.icon().render(15.).text_color(rgb(accent)))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(accent))
                            .child(header.title.clone()),
                    ),
            );

        if header.collapsible.is_some() {
            let key = toggle_key.clone();
            let default_collapsed = header.collapsible.unwrap_or(false);
            let chevron = if is_collapsed {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            };
            header_row = header_row
                .cursor_pointer()
                .child(chevron.render(14.).text_color(rgb(accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let current = this
                        .collapsed_callouts
                        .get(&key)
                        .copied()
                        .unwrap_or(default_collapsed);
                    this.collapsed_callouts.insert(key.clone(), !current);
                    cx.notify();
                }));
        }

        let mut card = div()
            .relative()
            .overflow_hidden()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .pl(px(18.))
            .pr_4()
            .py_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .bottom(px(8.))
                    .left(px(6.))
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgb(accent)),
            )
            .child(header_row);

        let is_editing =
            !self.preview && self.active.is_some() && self.active == self.rendering_block;
        if is_editing {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_color(rgb(t.text))
                    .child(self.render_nodes(raw_children, cx)),
            );
        } else if !is_collapsed && has_body {
            let prev = self.render_static_rich.replace(true);
            let rendered_body = self.render_nodes(&body_nodes, cx);
            self.render_static_rich.set(prev);
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_color(rgb(t.text))
                    .child(rendered_body),
            );
        }

        if !is_editing && !is_collapsed && has_evidence {
            let mut chips = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .when(has_body, |el| {
                    el.pt_2().border_t_1().border_color(divider_border)
                });
            for (idx, (label, url)) in evidence.into_iter().enumerate() {
                let target_url: SharedString = url.into();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("callout-ev-{toggle_key}-{idx}")))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .bg(rgb(theme.palette().surface))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(accent)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(DocumentEvent::LinkActivated(target_url.clone()));
                        }))
                        .child(Icon::Link.render(11.).text_color(rgb(t.text_muted)))
                        .child(
                            div()
                                .max_w(px(260.))
                                .truncate()
                                .font_family(crate::code_font::family())
                                .text_size(px(11.))
                                .text_color(rgb(t.text_secondary))
                                .child(label),
                        ),
                );
            }
            card = card.child(chips);
        }

        card
    }
}
