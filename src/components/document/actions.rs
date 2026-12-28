use super::*;

impl DocumentEditor {
    pub(super) fn text_editors(&self) -> Vec<TextEditor> {
        let mut editors = Vec::new();
        for block in &self.blocks {
            let Some(view) = self.views.get(&block.id) else {
                continue;
            };
            if view.mode.1 {
                editors.extend(view.cell_editors.iter().enumerate().map(|(index, editor)| {
                    TextEditor {
                        block: block.id,
                        part: TextPart::Cell(index),
                        editor: editor.clone(),
                    }
                }));
            } else if self.source_mode == Some(block.id) || view.mode.0 {
                editors.push(TextEditor {
                    block: block.id,
                    part: if view.mode.0 {
                        TextPart::Code
                    } else {
                        TextPart::Source
                    },
                    editor: view.source.clone(),
                });
            } else {
                editors.extend(
                    view.inline
                        .iter()
                        .enumerate()
                        .map(|(index, editor)| TextEditor {
                            block: block.id,
                            part: TextPart::Inline(index),
                            editor: editor.clone(),
                        }),
                );
            }
        }
        editors
    }
    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.take().is_none() {
            return;
        }
        for target in self.text_editors() {
            target
                .editor
                .update(cx, |editor, cx| editor.set_document_selection(None, cx));
        }
        cx.notify();
    }
    pub(super) fn start_selection(
        &mut self,
        editor_id: gpui::EntityId,
        offset: usize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if self.preview {
            return;
        }
        let Some(target) = self
            .text_editors()
            .into_iter()
            .find(|target| target.editor.entity_id() == editor_id)
        else {
            return;
        };
        let point = TextPoint {
            block: target.block,
            part: target.part,
            offset,
        };
        let anchor = if extend {
            self.selection.map(|s| s.anchor).unwrap_or(point)
        } else {
            point
        };
        self.clear_selection(cx);
        self.selection = Some(DocumentSelection {
            anchor,
            head: point,
            dragging: true,
        });
        self.paint_selection(cx);
    }
    pub(super) fn ordered_selection(&self) -> Option<(TextPoint, TextPoint)> {
        let selection = self.selection?;
        if selection.anchor.block == selection.head.block
            && selection.anchor.part == selection.head.part
        {
            return None;
        }
        let editors = self.text_editors();
        let anchor = editors.iter().position(|e| e.matches(selection.anchor))?;
        let head = editors.iter().position(|e| e.matches(selection.head))?;
        Some(if anchor < head {
            (selection.anchor, selection.head)
        } else {
            (selection.head, selection.anchor)
        })
    }
    pub(super) fn paint_selection(&self, cx: &mut Context<Self>) {
        let editors = self.text_editors();
        let ordered = self.ordered_selection();
        let bounds = ordered.and_then(|(start, end)| {
            Some((
                editors.iter().position(|e| e.matches(start))?,
                editors.iter().position(|e| e.matches(end))?,
                start,
                end,
            ))
        });
        for (index, target) in editors.iter().enumerate() {
            let range = bounds.and_then(|(first, last, start, end)| {
                (first..=last).contains(&index).then(|| {
                    let length = target.editor.read(cx).content().len();
                    (if index == first {
                        start.offset.min(length)
                    } else {
                        0
                    })..(if index == last {
                        end.offset.min(length)
                    } else {
                        length
                    })
                })
            });
            target
                .editor
                .update(cx, |editor, cx| editor.set_document_selection(range, cx));
        }
    }
    pub(super) fn selection_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview || !self.selection.is_some_and(|s| s.dragging) {
            return;
        }
        let hit =
            self.text_editors()
                .into_iter()
                .filter(|target| self.rendered_blocks.contains(&target.block))
                .filter_map(|target| {
                    target.editor.read(cx).mouse_text_hit(event.position).map(
                        |(distance, offset)| {
                            (
                                distance,
                                TextPoint {
                                    block: target.block,
                                    part: target.part,
                                    offset,
                                },
                            )
                        },
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, point)) = hit else { return };
        if let Some(selection) = &mut self.selection {
            selection.head = point;
        }
        self.paint_selection(cx);
        if self.ordered_selection().is_some() {
            window.focus(&self.focus, cx);
            self.close_commands(cx);
        } else if let Some(target) = self.text_editors().iter().find(|t| t.matches(point)) {
            window.focus(&target.editor.focus_handle(cx), cx);
        }
        cx.notify();
    }
    pub(super) fn selection_up(
        &mut self,
        _: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = &mut self.selection {
            selection.dragging = false;
        }
        if self.ordered_selection().is_some() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub(super) fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        let Some((start, end)) = self.ordered_selection() else {
            return;
        };
        let Some((blocks, caret)) = delete_text_selection(&self.blocks, start, end) else {
            return;
        };
        self.remember();
        self.clear_selection(cx);
        self.blocks = blocks;
        self.views.clear();
        self.menu = None;
        self.slash = None;
        self.ensure_views(cx);
        if let Some(point) = caret {
            self.active = Some(point.block);
            if let Some(target) = self
                .text_editors()
                .into_iter()
                .find(|target| target.matches(point))
            {
                target.editor.update(cx, |editor, cx| {
                    editor.set_cursor_position(point.offset, cx)
                });
                self.pending_focus = None;
                self.pending_leaf = None;
                self.focus_root = false;
                window.focus(&target.editor.focus_handle(cx), cx);
            }
        } else {
            self.active = None;
            self.focus_root = true;
        }
        self.changed(cx);
    }
    pub(super) fn selection_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ordered_selection().is_none() {
            return;
        }
        if matches!(event.keystroke.key.as_str(), "backspace" | "delete") {
            self.delete_selection(window, cx);
            cx.stop_propagation();
        } else if event.keystroke.modifiers.platform
            && matches!(event.keystroke.key.as_str(), "c" | "x")
        {
            let (start, end) = self.ordered_selection().unwrap();
            let editors = self.text_editors();
            let first = editors.iter().position(|e| e.matches(start)).unwrap();
            let last = editors.iter().position(|e| e.matches(end)).unwrap();
            let text = editors[first..=last]
                .iter()
                .enumerate()
                .map(|(index, target)| {
                    let content = target.editor.read(cx).content();
                    let a = if index == 0 { start.offset } else { 0 };
                    let b = if index == last - first {
                        end.offset
                    } else {
                        content.len()
                    };
                    content.get(a..b).unwrap_or("").to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            if event.keystroke.key == "x" {
                self.delete_selection(window, cx);
            }
            cx.stop_propagation();
        } else if event.keystroke.key == "escape" {
            let head = self.selection.unwrap().head;
            self.clear_selection(cx);
            if let Some(target) = self
                .text_editors()
                .into_iter()
                .find(|target| target.matches(head))
            {
                target
                    .editor
                    .update(cx, |editor, cx| editor.set_cursor_position(head.offset, cx));
                window.focus(&target.editor.focus_handle(cx), cx);
            }
            cx.stop_propagation();
        }
    }
    /// Empty items become paragraph blocks; other items join the previous leaf.
    pub(super) fn join_list_item(&mut self, id: u64, leaf_index: usize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        let markdown = self.blocks[i].markdown.clone();
        let leaves = block_leaves(&markdown);
        let Some(leaf) = leaves.get(leaf_index) else {
            return false;
        };
        let Some((line_start, _)) = list_item_line(&markdown, leaf.range.start) else {
            return false;
        };
        if let Some((before, after)) = empty_item_paragraph(&markdown, leaf_index) {
            self.remember();
            let mut replacement = Vec::new();
            if !before.is_empty() {
                replacement.push(DocumentBlock {
                    id: self.next_id,
                    markdown: before,
                });
                self.next_id += 1;
            }
            replacement.push(DocumentBlock {
                id,
                markdown: String::new(),
            });
            if !after.is_empty() {
                replacement.push(DocumentBlock {
                    id: self.next_id,
                    markdown: after,
                });
                self.next_id += 1;
            }
            self.blocks.splice(i..=i, replacement);
            self.views.remove(&id);
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
            return true;
        }
        if line_start == 0 || leaf_index == 0 {
            return false;
        }
        let previous = &leaves[leaf_index - 1];
        // Only join adjacent simple items. Preserve multiline/nested structure.
        if markdown[previous.range.end..line_start].trim() != "" {
            return true;
        }
        let focus = leaf_index - 1;
        let cursor = rich_text::RichText::parse(&previous.source).text.len();
        self.remember();
        self.blocks[i]
            .markdown
            .replace_range(previous.range.end..leaf.range.start, "");
        self.views.remove(&id);
        self.ensure_views(cx);
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = Some(focus);
        if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.get(focus)) {
            editor.update(cx, |editor, cx| editor.set_cursor_position(cursor, cx));
        }
        self.changed(cx);
        true
    }
    /// Flip the Nth `- [ ]` / `- [x]` marker of a block between checked states.
    pub(super) fn toggle_task(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        let Some(mark) = find_task_mark(&self.blocks[i].markdown, index) else {
            return;
        };
        self.remember();
        let next = &mut self.blocks[i].markdown;
        next.replace_range(
            mark..mark + 1,
            if &next[mark..mark + 1] == " " {
                "x"
            } else {
                " "
            },
        );
        self.changed(cx);
    }
    pub(super) fn task_control(
        &self,
        id: Option<u64>,
        done: bool,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let control = checkbox_control_themed(done, false, self.theme).mt(px(4.));
        if let Some(id) = id {
            control
                .id(SharedString::from(format!("document-task-{id}-{index}")))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_task(id, index, cx)))
                .into_any_element()
        } else {
            control.into_any_element()
        }
    }
    pub(super) fn rich(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::AnyElement {
        self.rich_leaf(nodes, false, cx)
    }
    pub(super) fn highlighted_text(&self, text: impl Into<SharedString>) -> StyledText {
        let text = text.into();
        let highlights = crate::components::search_highlight::apply_styles(
            &text,
            vec![(0..text.len(), HighlightStyle::default())],
            &self.search_query,
            self.theme.is_dark(),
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
        inline(
            nodes,
            &mut text,
            &mut highlights,
            &mut links,
            HighlightStyle::default(),
            self.theme,
        );
        let highlights = crate::components::search_highlight::apply_styles(
            &text,
            highlights,
            &self.search_query,
            self.theme.is_dark(),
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
        let theme = self.theme;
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
    pub(super) fn render_nodes(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::Div {
        self.render_nodes_in_list_item(nodes, false, cx)
    }

    pub(super) fn render_nodes_in_list_item(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Debug builds have large GPUI element temporaries. Check before entering
        // the large recursive frame, even for ordinary multi-level skill lists.
        stacker::maybe_grow(512 * 1024, 2 * 1024 * 1024, || {
            self.render_nodes_inner(nodes, ordered_item, cx)
        })
    }

    #[inline(never)]
    pub(super) fn render_nodes_inner(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme;
        let mut output = div().w_full().min_w_0().flex().flex_col().gap(px(10.));
        let mut index = 0;
        while let Some(node) = nodes.get(index) {
            if is_inline(node) {
                let start = index;
                while nodes.get(index).is_some_and(is_inline) {
                    index += 1;
                }
                output = output.child(div().w_full().child(self.rich(&nodes[start..index], cx)));
                continue;
            }
            index += 1;
            let element = match node {
                Node::Rule => div().h(px(1.)).my_3().bg(rgba(0x78788025)),
                Node::Element(tag, children) => match tag {
                    Tag::Heading { level, .. } => {
                        let heading_block_id = self.rendering_block;
                        let fold_info = heading_block_id.and_then(|block_id| {
                            let idx = self.index(block_id)?;
                            let child_count = self.heading_child_count(idx);
                            (child_count > 0).then_some((
                                block_id,
                                self.collapsed_headings.contains(&block_id),
                                child_count,
                            ))
                        });
                        let collapsed_state = fold_info.is_some_and(|(_, c, _)| c);
                        let (font_size, line_h): (f32, f32) = if collapsed_state {
                            match *level as u8 {
                                1 => (20., 28.),
                                2 => (16., 24.),
                                3 => (14.5, 22.),
                                _ => (14., 20.),
                            }
                        } else {
                            match *level as u8 {
                                1 => (28., 40.),
                                2 => (22., 32.),
                                3 => (18., 26.),
                                _ => (15., 24.),
                            }
                        };
                        let icon_top_offset = ((line_h - 22.) / 2.).max(0.);
                        let heading = div()
                            .when(!collapsed_state, |el| el.pt(px(8.)))
                            .line_height(px(line_h))
                            .text_size(px(font_size))
                            .font_weight(if collapsed_state {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::BOLD
                            });
                        let p = theme.palette();
                        let t = theme.tokens();
                        let is_row_hovered =
                            heading_block_id.is_some_and(|id| self.hovered == Some(id));
                        let heading_group: Option<SharedString> = heading_block_id
                            .map(|id| SharedString::from(format!("heading-row-{id}")));
                        let show_actions = !self.embedded_preview && heading_block_id.is_some();
                        let send_enabled = self.send_to_agent_enabled;
                        let action_bar = show_actions.then(|| {
                            let block_id = heading_block_id.unwrap();
                            let action_group = heading_group.clone().unwrap();
                            div()
                                .flex_shrink_0()
                                .mt(px(icon_top_offset))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .opacity(if is_row_hovered { 1.0 } else { 0.0 })
                                .group_hover(action_group, |s| s.opacity(1.0))
                                .child(
                                    div()
                                        .id(("heading-copy-section", block_id as usize))
                                        .debug_selector(move || {
                                            format!("heading-copy-section-{block_id}")
                                        })
                                        .size(px(22.))
                                        .rounded(px(4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(rgb(p.text_muted))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(idx) = this.index(block_id)
                                                && let Some((title, section)) =
                                                    this.section_markdown(idx)
                                            {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(section),
                                                );
                                                cx.emit(DocumentEvent::SectionCopied(
                                                    title.into(),
                                                ));
                                            }
                                        }))
                                        .child(Icon::Copy.render(12.)),
                                )
                                .when(send_enabled, |bar| {
                                    bar.child(
                                        div()
                                            .id(("heading-send-agent", block_id as usize))
                                            .debug_selector(move || {
                                                format!("heading-send-agent-{block_id}")
                                            })
                                            .size(px(22.))
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                                            })
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                |_, _, cx| {
                                                    cx.stop_propagation();
                                                },
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(idx) = this.index(block_id)
                                                    && let Some((title, section)) =
                                                        this.section_markdown(idx)
                                                {
                                                    cx.emit(DocumentEvent::SendToAgent {
                                                        title: title.into(),
                                                        content: section.into(),
                                                    });
                                                }
                                            }))
                                            .child(Icon::Sparkles.render(12.)),
                                    )
                                })
                        });
                        if let Some((block_id, collapsed, child_count)) = fold_info {
                            let gutter_fold = !self.embedded_preview;
                            let row_group = heading_group.clone().unwrap();
                            let fold_group = row_group.clone();
                            let fold_btn = div()
                                .id(("heading-fold", block_id as usize))
                                .debug_selector(move || format!("heading-fold-{block_id}"))
                                .when(gutter_fold, |btn| {
                                    btn.absolute()
                                        .left(px(-26.))
                                        .top(px(8. + icon_top_offset))
                                })
                                .when(!gutter_fold, |btn| btn.mt(px(icon_top_offset)))
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .opacity(if collapsed || is_row_hovered {
                                    1.0
                                } else {
                                    0.0
                                })
                                .group_hover(fold_group, |s| s.opacity(1.0))
                                .text_color(rgb(p.text_muted))
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(rgb(if collapsed {
                                        p.surface
                                    } else {
                                        p.surface_subtle
                                    }))
                                    .text_color(rgb(p.text))
                                })
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_heading_collapse(block_id, cx);
                                }))
                                .child(
                                    if collapsed {
                                        Icon::ChevronRight
                                    } else {
                                        Icon::ChevronDown
                                    }
                                    .render(14.),
                                );
                            div().w_full().min_w_0().child(
                                heading
                                    .id(("heading-row", block_id as usize))
                                    .group(row_group)
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap_2()
                                    .when(collapsed, |row| {
                                        row.px_3()
                                            .py_2()
                                            .rounded(px(8.))
                                        .bg(rgb(p.surface_subtle))
                                        .border_1()
                                        .border_color(rgb(t.border_subtle))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.accent_tint)).border_color(rgb(p.border))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_heading_collapse(block_id, cx);
                                        }))
                                    })
                                    .child(fold_btn)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.rich_leaf(children, !self.preview, cx)),
                                    )
                                    .when(collapsed, |row| {
                                        row.child(
                                            div()
                                                .id(("heading-fold-badge", block_id as usize))
                                                .mt(px(icon_top_offset))
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(px(999.))
                                                .bg(rgb(p.surface))
                                                .border_1()
                                                .border_color(rgb(t.border_subtle))
                                                .text_size(px(11.))
                                                .line_height(px(16.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(rgb(p.text_muted))
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.border_color(rgb(p.border))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    |_, _, cx| {
                                                        cx.stop_propagation();
                                                    },
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_heading_collapse(block_id, cx);
                                                }))
                                                .child(format!("已折叠 {child_count} 项")),
                                        )
                                    })
                                    .children(action_bar),
                            )
                        } else if let Some(actions) = action_bar {
                            heading
                                .when_some(heading_group, |h, g| h.group(g))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.rich_leaf(children, !self.preview, cx)),
                                )
                                .child(actions)
                        } else {
                            heading.child(self.rich_leaf(children, !self.preview, cx))
                        }
                    }
                    Tag::BlockQuote(_) => {
                        if let Some(callout) = self.cached_extract_callout(children) {
                            let (header, body_nodes, evidence) = callout.as_ref().clone();
                            self.render_callout_block(header, children, body_nodes, evidence, cx)
                        } else {
                            div()
                                .pl_4()
                                .py_3()
                                .pr_3()
                                .border_l_2()
                                .border_color(rgb(theme.tokens().border_strong))
                                .rounded_r(px(8.))
                                .bg(rgb(if theme.is_dark() {
                                    theme.palette().panel
                                } else {
                                    theme.palette().surface_subtle
                                }))
                                .child(if children.is_empty() && !self.preview {
                                    div().w_full().child(self.rich_leaf(children, true, cx))
                                } else {
                                    self.render_nodes(children, cx)
                                })
                        }
                    }
                    Tag::List(start) => {
                        let mut list = div().flex().flex_col().gap_1();
                        for (index, item) in children.iter().enumerate() {
                            let task = item_task(item);
                            let task_index = task.is_some().then(|| {
                                let i = self.task_cursor.get();
                                self.task_cursor.set(i + 1);
                                i
                            });
                            let content = if let Node::Element(Tag::Item, children) = item {
                                if children.is_empty() {
                                    div().w_full().child(self.rich_leaf(children, true, cx))
                                } else {
                                    self.render_nodes_in_list_item(children, start.is_some(), cx)
                                }
                            } else {
                                self.render_nodes(std::slice::from_ref(item), cx)
                            };
                            let marker = match (task, task_index) {
                                (Some(done), Some(task_index)) => {
                                    self.task_control(self.rendering_block, done, task_index, cx)
                                }
                                _ => match start {
                                    Some(s) => div()
                                        .child(format!("{}.", s + index as u64))
                                        .into_any_element(),
                                    None => div()
                                        .size(px(5.))
                                        .rounded_full()
                                        .bg(rgb(theme.palette().text))
                                        .into_any_element(),
                                },
                            };
                            list = list.child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-marker".into()
                                                } else {
                                                    "list-bullet-marker".into()
                                                }
                                            })
                                            .w(px(20.))
                                            .h(px(24.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_start()
                                            .child(marker),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-content".into()
                                                } else {
                                                    "list-bullet-content".into()
                                                }
                                            })
                                            .flex_1()
                                            .w(px(0.))
                                            .min_w_0()
                                            .child(content),
                                    ),
                            );
                        }
                        // Unordered continuations beneath a numbered item share
                        // its marker column; Markdown nesting remains unchanged.
                        if ordered_item && start.is_none() {
                            list.ml(px(-26.))
                        } else {
                            list
                        }
                    }
                    Tag::Paragraph
                        if children.len() == 1
                            && matches!(&children[0], Node::DisplayMath(_))
                            && (self.preview
                                || self.active.is_none()
                                || self.active != self.rendering_block) =>
                    {
                        let Node::DisplayMath(expr) = &children[0] else {
                            unreachable!()
                        };
                        self.cached_math_block(expr, theme)
                    }
                    Tag::Paragraph
                        if children
                            .iter()
                            .any(|node| matches!(node, Node::Element(Tag::Image { .. }, _))) =>
                    {
                        self.render_nodes(children, cx)
                    }
                    Tag::Paragraph
                    | Tag::Item
                    | Tag::DefinitionListTitle
                    | Tag::DefinitionListDefinition => {
                        div().w_full().min_w_0().child(self.rich(children, cx))
                    }
                    Tag::Image {
                        dest_url, title, ..
                    } => div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            img(dest_url.to_string())
                                .max_w_full()
                                .max_h(px(360.))
                                .object_fit(gpui::ObjectFit::Contain),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme.tokens().text_muted))
                                .child(self.highlighted_text(if title.is_empty() {
                                    plain(children)
                                } else {
                                    title.to_string()
                                })),
                        ),
                    Tag::Table(alignment) => {
                        let text_rows = children
                            .iter()
                            .filter_map(|row| match row {
                                Node::Element(Tag::TableHead | Tag::TableRow, cells) => Some(
                                    cells
                                        .iter()
                                        .map(|cell| {
                                            let nodes = if let Node::Element(
                                                Tag::TableCell,
                                                nodes,
                                            ) = cell
                                            {
                                                nodes.as_slice()
                                            } else {
                                                std::slice::from_ref(cell)
                                            };
                                            plain(nodes)
                                        })
                                        .collect::<Vec<_>>(),
                                ),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        let layouts = table_column_layouts(&text_rows);
                        let mut table = div()
                            .w_full()
                            .min_w_0()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(theme.tokens().border_subtle))
                            .overflow_hidden();
                        for row in children {
                            if let Node::Element(row_tag, cells) = row {
                                let header = matches!(row_tag, Tag::TableHead);
                                let mut line = div().flex().bg(rgb(if header {
                                    theme.tokens().surface_hover
                                } else {
                                    theme.palette().surface
                                }));
                                for (col, cell) in cells.iter().enumerate() {
                                    let (width, flex_grow) =
                                        layouts.get(col).copied().unwrap_or((185., 1.));
                                    let mut item = div().min_w_0();
                                    item = if flex_grow > 0. {
                                        item.flex_grow(flex_grow)
                                            .flex_shrink_1()
                                            .flex_basis(gpui::relative(0.))
                                    } else {
                                        item.flex_grow_0().flex_shrink_1().flex_basis(px(width))
                                    };
                                    item = item
                                        .p_2()
                                        .border_r_1()
                                        .border_b_1()
                                        .border_color(rgb(theme.tokens().surface_muted))
                                        .text_size(px(12.));
                                    if header {
                                        item = item.font_weight(FontWeight::SEMIBOLD);
                                    }
                                    if alignment.get(col) == Some(&Alignment::Right) {
                                        item = item.text_right();
                                    }
                                    let nodes = if let Node::Element(Tag::TableCell, nodes) = cell {
                                        nodes.as_slice()
                                    } else {
                                        std::slice::from_ref(cell)
                                    };
                                    line = line.child(item.child(self.rich(nodes, cx)));
                                }
                                table = table.child(line);
                            }
                        }
                        table
                    }
                    #[cfg(feature = "mermaid")]
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("mermaid")) =>
                    {
                        let source = plain(children);
                        let mut diagrams = self.embedded_mermaids.borrow_mut();
                        let diagram = diagrams
                            .entry(source.clone())
                            .or_insert_with(|| {
                                let diagram =
                                    cx.new(|_| MermaidDiagram::new(source).theme(self.theme));
                                cx.subscribe(&diagram, |_, _, event: &MermaidEvent, cx| {
                                    cx.emit(DocumentEvent::Mermaid(event.clone()));
                                })
                                .detach();
                                diagram
                            })
                            .clone();
                        diagram.update(cx, |diagram, cx| diagram.set_theme(self.theme, cx));
                        div().child(diagram)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("metric")
                                    || s.eq_ignore_ascii_case("metrics")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_metrics
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let metric = cx.new(|_| MetricGrid::new(&source).theme(self.theme));
                                cx.subscribe(&metric, |this, _, event: &MetricEvent, cx| {
                                    let MetricEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                metric
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("timeline")) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_timelines
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|_| TimelineCard::new(&source).theme(self.theme))
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("chart")
                                    || s.eq_ignore_ascii_case("charts")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_charts
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let chart = cx.new(|_| ChartCard::new(&source).theme(self.theme));
                                cx.subscribe(&chart, |this, _, event: &ChartEvent, cx| {
                                    let ChartEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                chart
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .and_then(ExtraCardKind::from_language)
                            .is_some() =>
                    {
                        let lang = info.split_whitespace().next().unwrap_or_default();
                        let kind = ExtraCardKind::from_language(lang).unwrap();
                        let source = plain(children);
                        let cache_key = self.next_fenced_key();
                        let needs_replace = self
                            .embedded_extras
                            .borrow()
                            .get(&cache_key)
                            .is_some_and(|card| card.kind() != kind);
                        if needs_replace {
                            self.embedded_extras.borrow_mut().remove(&cache_key);
                        }
                        let card = self
                            .embedded_extras
                            .borrow_mut()
                            .entry(cache_key)
                            .or_insert_with(|| match kind {
                                ExtraCardKind::Tabs => {
                                    ExtraCard::Tabs(cx.new(|_| TabsCard::new(&source).theme(self.theme)))
                                }
                                ExtraCardKind::FileTree => {
                                    let tree =
                                        cx.new(|_| FileTreeCard::new(&source).theme(self.theme));
                                    cx.subscribe(&tree, |_, _, event: &FileTreeEvent, cx| {
                                        let FileTreeEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::FileTree(tree)
                                }
                                ExtraCardKind::Steps => {
                                    let steps =
                                        cx.new(|_| StepsCard::new(&source).theme(self.theme));
                                    cx.subscribe(&steps, |this, _, event: &StepsEvent, cx| {
                                        let StepsEvent::RunCommand(cmd) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::RunCommand(cmd.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Steps(steps)
                                }
                                ExtraCardKind::Kv => {
                                    ExtraCard::Kv(cx.new(|_| KvCard::new(&source).theme(self.theme)))
                                }
                                ExtraCardKind::Http => {
                                    let http = cx.new(|_| HttpCard::new(&source).theme(self.theme));
                                    cx.subscribe(&http, |this, _, event: &HttpEvent, cx| {
                                        let HttpEvent::OpenWorkbench { method, url, body } = event;
                                        this.emit_card_action(
                                            DocumentCardAction::OpenHttpRequest {
                                                method: method.clone(),
                                                url: url.clone(),
                                                body: body.clone(),
                                            },
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Http(http)
                                }
                                ExtraCardKind::Compare => {
                                    let compare =
                                        cx.new(|_| CompareCard::new(&source).theme(self.theme));
                                    cx.subscribe(&compare, |this, _, event: &CompareEvent, cx| {
                                        let CompareEvent::Adopt(name) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(
                                                format!("我采纳「{name}」，请按该方案继续推进。")
                                                    .into(),
                                            ),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Compare(compare)
                                }
                                ExtraCardKind::Review => {
                                    let review =
                                        cx.new(|_| ReviewCard::new(&source).theme(self.theme));
                                    cx.subscribe(&review, |this, _, event: &ReviewEvent, cx| {
                                        match event {
                                            ReviewEvent::OpenPath(path) => {
                                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                            }
                                            ReviewEvent::Submit(md) => {
                                                this.emit_card_action(
                                                    DocumentCardAction::SubmitMessage(md.clone()),
                                                    cx,
                                                );
                                            }
                                        }
                                    })
                                    .detach();
                                    ExtraCard::Review(review)
                                }
                                ExtraCardKind::Heatmap => ExtraCard::Heatmap(
                                    cx.new(|_| HeatmapCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Funnel => ExtraCard::Funnel(
                                    cx.new(|_| FunnelCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Log => {
                                    let log = cx.new(|_| LogCard::new(&source).theme(self.theme));
                                    cx.subscribe(&log, |_, _, event: &LogEvent, cx| {
                                        let LogEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::Log(log)
                                }
                                ExtraCardKind::Schema => ExtraCard::Schema(
                                    cx.new(|_| SchemaCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Calc => ExtraCard::Calc(
                                    cx.new(|_| CalcCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Form => {
                                    let form = cx.new(|_| FormCard::new(&source).theme(self.theme));
                                    cx.subscribe(&form, |this, _, event: &FormEvent, cx| {
                                        let FormEvent::Submit(md) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(md.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Form(form)
                                }
                                ExtraCardKind::Kanban => ExtraCard::Kanban(
                                    cx.new(|_| KanbanCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(
                                    cx.new(|_| BeforeAfterCard::new(&source).theme(self.theme)),
                                ),
                            })
                            .clone_handle();
                        card.set_source(&source, cx);
                        card.set_theme(self.theme, cx);
                        div().child(card.into_any_element())
                    }
                    Tag::CodeBlock(kind) => {
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split_whitespace()
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("text"),
                            CodeBlockKind::Indented => "text",
                        };
                        let raw = plain(children);
                        let source = raw
                            .strip_suffix("\r\n")
                            .or_else(|| raw.strip_suffix('\n'))
                            .unwrap_or(&raw)
                            .to_owned();
                        let key = self.next_fenced_key();
                        let card = self
                            .embedded_codes
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|cx| {
                                    CodeCard::new(cx, language.to_owned(), source.clone())
                                        .read_only(true)
                                        .theme(self.theme)
                                })
                            })
                            .clone();
                        card.update(cx, |card, cx| {
                            card.set_language(language.to_owned(), cx);
                            card.reload_content(source, cx);
                            card.set_theme(self.theme, cx);
                        });
                        div().child(card)
                    }
                    Tag::FootnoteDefinition(label) => div()
                        .text_size(px(12.))
                        .child(self.highlighted_text(format!("[{label}] {}", plain(children)))),
                    Tag::MetadataBlock(_) => {
                        let raw = plain(children);
                        let p = theme.palette();
                        let t = theme.tokens();
                        let mut rows: Vec<(String, String)> = Vec::new();
                        for line in raw.lines() {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if !line.starts_with(char::is_whitespace)
                                && let Some((k, v)) = line.split_once(':')
                            {
                                let key = k.trim();
                                if !key.is_empty() {
                                    rows.push((key.to_owned(), v.trim().to_owned()));
                                    continue;
                                }
                            }
                            if let Some((_, last_val)) = rows.last_mut() {
                                if !last_val.is_empty() {
                                    last_val.push('\n');
                                }
                                last_val.push_str(trimmed);
                            } else {
                                rows.push((String::new(), trimmed.to_owned()));
                            }
                        }
                        let mut card = div()
                            .w_full()
                            .min_w_0()
                            .px_3()
                            .py_2p5()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_muted))
                                    .child("文档属性"),
                            );
                        if rows.is_empty() {
                            card = card.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .font_family(crate::code_font::family())
                                    .text_color(rgb(p.text_muted))
                                    .child(raw.trim().to_owned()),
                            );
                        } else {
                            for (key, value) in rows {
                                card = card.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_start()
                                        .gap_3()
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .when(!key.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .w(px(136.))
                                                    .flex_shrink_0()
                                                    .font_family(crate::code_font::family())
                                                    .text_color(rgb(p.text_muted))
                                                    .child(self.highlighted_text(key)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(rgb(p.text))
                                                .child(self.highlighted_text(value)),
                                        ),
                                );
                            }
                        }
                        card
                    }
                    _ => self.render_nodes(children, cx),
                },
                Node::DisplayMath(expr)
                    if self.preview
                        || self.active.is_none()
                        || self.active != self.rendering_block =>
                {
                    self.cached_math_block(expr, theme)
                }
                _ => div().child(self.rich(std::slice::from_ref(node), cx)),
            };
            output = output.child(element);
        }
        output
    }
    pub(super) fn popup(&self, id: u64, slash: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let p = theme.palette();
        if slash {
            let mut popup = div()
                .id(("document-popup", id as usize))
                .debug_selector(|| "document-block-popup".into())
                .w(px(230.))
                .max_h(px(460.))
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(theme.tokens().border_subtle))
                .bg(rgb(p.surface))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    this.block_menu_submenu = None;
                    this.close_commands(cx);
                    cx.notify();
                }));
            popup = popup.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(rgb(theme.tokens().text_muted))
                    .child("插入块 · ↑↓ 选择 · Enter 确认"),
            );
            let commands = self.commands();
            if commands.is_empty() {
                popup = popup.child(div().p_2().child("没有匹配的块"));
            }
            for (index, command) in commands.into_iter().enumerate() {
                popup = popup.child(
                    div()
                        .id(("slash-command", index))
                        .debug_selector(move || format!("document-slash-command-{index}"))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(if index == self.slash_index {
                            rgba(0x007aff16)
                        } else {
                            rgba(0xffffff00)
                        })
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(0x007aff16)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        }))
                        .child(command.icon().render(14.))
                        .child(command.label()),
                );
            }
            return div().child(popup);
        }

        let block_kind = self.index(id).map(|i| self.blocks[i].kind());
        let is_table = block_kind == Some(DocumentBlockKind::Table);
        let active_submenu = self.block_menu_submenu;
        let reduce_motion = cx.reduce_motion();
        let submenu_mouse_down: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>> =
            Rc::new(Cell::new(None));
        let shortcut_mod = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };

        let mut submenu_panel: Option<gpui::AnyElement> = match active_submenu {
            Some(BlockMenuSubmenu::Paragraph) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-paragraph-panel",
                    theme,
                    184.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for (level, label) in [
                    (1u8, "一级标题"),
                    (2, "二级标题"),
                    (3, "三级标题"),
                    (4, "四级标题"),
                    (5, "五级标题"),
                    (6, "六级标题"),
                ] {
                    let checked = block_kind == Some(DocumentBlockKind::Heading(level));
                    let item_id = format!("document-block-heading-{level}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        crate::components::menu_check_item(
                            SharedString::from(item_id),
                            label,
                            Some(SharedString::from(format!("{shortcut_mod}{level}"))),
                            checked,
                            false,
                            theme,
                        )
                        .debug_selector(move || debug_id.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert_heading_level(id, level, cx);
                        })),
                    );
                }
                panel = panel
                    .child(crate::components::menu_separator(theme))
                    .child(
                        crate::components::menu_check_item(
                            "document-block-heading-0",
                            "段落",
                            Some(SharedString::from(format!("{shortcut_mod}0"))),
                            block_kind == Some(DocumentBlockKind::Paragraph),
                            false,
                            theme,
                        )
                        .debug_selector(|| "document-block-heading-0".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert_heading_level(id, 0, cx);
                        })),
                    );
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-paragraph-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Convert) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-convert-panel",
                    theme,
                    168.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::CORE_CONVERT {
                    let checked = match command {
                        Command::Quote => block_kind == Some(DocumentBlockKind::Quote),
                        Command::Bullet | Command::Ordered | Command::Task => {
                            block_kind == Some(DocumentBlockKind::List)
                        }
                        Command::Code => block_kind == Some(DocumentBlockKind::Code),
                        Command::Table => block_kind == Some(DocumentBlockKind::Table),
                        Command::Divider => block_kind == Some(DocumentBlockKind::Divider),
                        _ => false,
                    };
                    let item_id = format!("document-block-convert-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        crate::components::menu_check_item(
                            SharedString::from(item_id),
                            command.label(),
                            None,
                            checked,
                            false,
                            theme,
                        )
                        .debug_selector(move || debug_id.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        })),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-convert-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Cards) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-cards-panel",
                    theme,
                    176.,
                    cx,
                )
                .debug_selector(|| "document-block-submenu-cards-panel".into())
                .max_h(px(340.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::CARD_CONVERT {
                    let item_id = format!("document-block-card-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.convert(id, command, cx);
                            }))
                            .child(command.icon().render(13.))
                            .child(command.label()),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-cards-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Insert) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-insert-panel",
                    theme,
                    164.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::QUICK_INSERT {
                    let item_id = format!("document-block-insert-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.insert_block_command(id, command, cx);
                            }))
                            .child(command.icon().render(13.))
                            .child(command.label()),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-insert-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Table) if is_table => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-table-panel",
                    theme,
                    144.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for (action, label) in [("row", "新增行"), ("column", "新增列")] {
                    let item_id = format!("document-block-table-{action}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.table_action(id, action, cx);
                                this.menu = None;
                                this.block_menu_submenu = None;
                            }))
                            .child(label),
                    );
                }
                panel = panel.child(crate::components::menu_separator(theme));
                for (action, label) in [("remove-row", "删除末行"), ("remove-column", "删除末列")] {
                    let item_id = format!("document-block-table-{action}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens().danger_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.table_action(id, action, cx);
                                this.menu = None;
                                this.block_menu_submenu = None;
                            }))
                            .child(label),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-table-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            _ => None,
        };

        let mut primary = crate::components::context_menu_surface_with_preferences(
            ("document-popup", id as usize),
            theme,
            208.,
            cx,
        )
        .debug_selector(|| "document-block-popup".into())
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        );

        for (action, label, icon) in [
            ("edit", "编辑块", Icon::Pencil),
            ("source", "编辑 Markdown 源码", Icon::Code),
            ("copy", "复制块", Icon::Copy),
            ("duplicate", "创建副本", Icon::Copy),
            ("up", "上移", Icon::ArrowUp),
            ("down", "下移", Icon::ChevronDown),
        ] {
            primary = primary.child(
                div()
                    .id(action)
                    .debug_selector(move || format!("document-block-action-{action}"))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && this.block_menu_submenu.is_some() {
                            this.block_menu_submenu = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.block_menu_submenu = None;
                        this.block_action(id, action, cx);
                    }))
                    .child(icon.render(14.))
                    .child(label),
            );
        }

        primary = primary.child(crate::components::menu_separator(theme));

        let mut make_trigger_row =
            |trigger_id: &'static str, label: &'static str, icon: Icon, target: BlockMenuSubmenu| {
                let open = active_submenu == Some(target);
                let trigger = crate::components::menu_submenu_trigger(
                    trigger_id,
                    label,
                    Some(icon),
                    open,
                    theme,
                )
                .debug_selector(move || trigger_id.into())
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.block_menu_submenu != Some(target) {
                        this.block_menu_submenu = Some(target);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.block_menu_submenu = if this.block_menu_submenu == Some(target) {
                        None
                    } else {
                        Some(target)
                    };
                    cx.notify();
                }));
                let row_submenu = if open { submenu_panel.take() } else { None };
                div()
                    .relative()
                    .w_full()
                    .child(trigger)
                    .children(row_submenu)
            };

        primary = primary
            .child(make_trigger_row(
                "document-block-submenu-paragraph",
                "段落",
                Icon::Text,
                BlockMenuSubmenu::Paragraph,
            ))
            .child(make_trigger_row(
                "document-block-submenu-convert",
                "转换为",
                Icon::Shuffle,
                BlockMenuSubmenu::Convert,
            ))
            .child(make_trigger_row(
                "document-block-submenu-cards",
                "扩展卡片",
                Icon::Puzzle,
                BlockMenuSubmenu::Cards,
            ))
            .child(make_trigger_row(
                "document-block-submenu-insert",
                "插入",
                Icon::Plus,
                BlockMenuSubmenu::Insert,
            ));

        if is_table {
            primary = primary.child(make_trigger_row(
                "document-block-submenu-table",
                "表格",
                Icon::Table,
                BlockMenuSubmenu::Table,
            ));
        }

        primary = primary
            .child(crate::components::menu_separator(theme))
            .child(
                div()
                    .id("delete")
                    .debug_selector(|| "document-block-action-delete".into())
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(theme.tokens().danger_hover))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && this.block_menu_submenu.is_some() {
                            this.block_menu_submenu = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.block_menu_submenu = None;
                        this.block_action(id, "delete", cx);
                    }))
                    .child(Icon::Trash.render(14.))
                    .child("删除块"),
            );

        div()
            .on_mouse_down_out(cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if submenu_mouse_down
                    .get()
                    .is_some_and(|bounds| bounds.contains(&event.position))
                {
                    return;
                }
                this.menu = None;
                this.block_menu_submenu = None;
                cx.notify();
            }))
            .child(primary)
    }
}
/// Fragments at a visible text offset. `body` omits the suffix block marker so
/// two text blocks can join while retaining the first block's structure.
pub(super) struct TextFragment {
    markdown: String,
    body: String,
    boundary: String,
    text: Option<rich_text::RichText>,
    quote_prefix: String,
}
pub(super) fn text_fragment(
    block: &DocumentBlock,
    point: TextPoint,
    before: bool,
    references: &str,
) -> Option<TextFragment> {
    let fragment = match point.part {
        TextPart::Inline(index) => {
            let leaves = block_leaves(&block.markdown);
            let empty = rich_text::Leaf {
                range: 0..0,
                source: String::new(),
            };
            let leaf = leaves
                .get(index)
                .or_else(|| (index == 0 && block.markdown.is_empty()).then_some(&empty))?;
            let text = rich_text::RichText::parse(&format!("{}\n\n{references}", leaf.source));
            if !text.text.is_char_boundary(point.offset) {
                return None;
            }
            let part = text.slice_markdown(if before {
                0..point.offset
            } else {
                point.offset..text.text.len()
            });
            let line_start = block.markdown[..leaf.range.start]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            let line_prefix = &block.markdown[line_start..leaf.range.start];
            let quote_prefix = line_prefix
                .chars()
                .take_while(|c| *c == '>' || c.is_whitespace())
                .collect::<String>();
            let part = if quote_prefix.contains('>') {
                part.replace('\n', &format!("\n{quote_prefix}"))
            } else {
                part
            };
            if before {
                let prefix = if point.offset == 0 {
                    if index == 0 {
                        ""
                    } else if let Some((start, _)) =
                        list_item_line(&block.markdown, leaf.range.start)
                    {
                        block.markdown[..start].trim_end_matches('\n')
                    } else {
                        &block.markdown[..leaf.range.start]
                    }
                } else {
                    &block.markdown[..leaf.range.start]
                };
                let markdown = format!("{prefix}{part}");
                TextFragment {
                    body: markdown.clone(),
                    markdown,
                    boundary: part,
                    text: Some(text),
                    quote_prefix,
                }
            } else {
                let tail = &block.markdown[leaf.range.end..];
                let body = format!("{part}{tail}");
                let markdown = if point.offset == text.text.len() {
                    tail.trim_start_matches('\n').to_owned()
                } else {
                    let line_start = block.markdown[..leaf.range.start]
                        .rfind('\n')
                        .map_or(0, |i| i + 1);
                    format!("{}{body}", &block.markdown[line_start..leaf.range.start])
                };
                TextFragment {
                    markdown,
                    body,
                    boundary: part,
                    text: Some(text),
                    quote_prefix,
                }
            }
        }
        TextPart::Source | TextPart::Code => {
            let code = point.part == TextPart::Code;
            let (language, content) = if code {
                md::code(&block.markdown)
            } else {
                (String::new(), block.markdown.clone())
            };
            if !content.is_char_boundary(point.offset) {
                return None;
            }
            let body = if before {
                &content[..point.offset]
            } else {
                &content[point.offset..]
            }
            .to_owned();
            let markdown = if code && !body.is_empty() {
                md::fence(&language, &body)
            } else {
                body.clone()
            };
            TextFragment {
                markdown,
                body,
                boundary: String::new(),
                text: None,
                quote_prefix: String::new(),
            }
        }
        TextPart::Cell(index) => {
            let mut table = md::table(&block.markdown);
            let count = table.cells.iter().map(Vec::len).sum::<usize>();
            if index >= count {
                return None;
            }
            for (current, cell) in table.cells.iter_mut().flatten().enumerate() {
                if current == index {
                    let text = rich_text::RichText::parse(&format!("{cell}\n\n{references}"));
                    if !text.text.is_char_boundary(point.offset) {
                        return None;
                    }
                    *cell = text.slice_markdown(if before {
                        0..point.offset
                    } else {
                        point.offset..text.text.len()
                    });
                } else if (before && current > index) || (!before && current < index) {
                    cell.clear();
                }
            }
            let markdown = if table.cells.iter().flatten().all(String::is_empty) {
                String::new()
            } else {
                table.markdown()
            };
            TextFragment {
                body: markdown.clone(),
                markdown,
                boundary: String::new(),
                text: None,
                quote_prefix: String::new(),
            }
        }
    };
    Some(fragment)
}
pub(super) fn delete_text_selection(
    blocks: &[DocumentBlock],
    start: TextPoint,
    end: TextPoint,
) -> Option<(Vec<DocumentBlock>, Option<TextPoint>)> {
    let first = blocks.iter().position(|block| block.id == start.block)?;
    let last = blocks.iter().position(|block| block.id == end.block)?;
    if first > last {
        return None;
    }
    let references = md::references(
        &blocks
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
    );
    let prefix = text_fragment(&blocks[first], start, true, &references)?;
    let suffix = text_fragment(&blocks[last], end, false, &references)?;
    let mut replacement = Vec::new();
    let mut caret = None;
    if first == last
        && let (TextPart::Cell(a), TextPart::Cell(b)) = (start.part, end.part)
    {
        if a > b {
            return None;
        }
        let mut table = md::table(&blocks[first].markdown);
        for (index, cell) in table.cells.iter_mut().flatten().enumerate() {
            if !(a..=b).contains(&index) {
                continue;
            }
            let text = rich_text::RichText::parse(&format!("{cell}\n\n{references}"));
            *cell = if index == a {
                text.slice_markdown(0..start.offset)
            } else if index == b {
                text.slice_markdown(end.offset..text.text.len())
            } else {
                String::new()
            };
        }
        replacement.push(DocumentBlock {
            id: start.block,
            markdown: table.markdown(),
        });
        caret = Some(start);
    } else if matches!(
        (start.part, end.part),
        (TextPart::Inline(_), TextPart::Inline(_))
    ) && (first == last
        || matches!(
            (blocks[first].kind(), blocks[last].kind()),
            (
                DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_),
                DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
            ) | (DocumentBlockKind::List, DocumentBlockKind::List)
        ))
    {
        let (markdown, point) = if prefix.markdown.is_empty() {
            (
                suffix.markdown,
                TextPoint {
                    block: start.block,
                    part: TextPart::Inline(0),
                    offset: 0,
                },
            )
        } else {
            let mut joined = prefix.text.as_ref()?.join_markdown(
                start.offset,
                suffix.text.as_ref()?,
                end.offset,
            );
            if prefix.quote_prefix.contains('>') {
                joined = joined.replace('\n', &format!("\n{}", prefix.quote_prefix));
            }
            let before = prefix.markdown.strip_suffix(&prefix.boundary)?;
            let after = suffix.body.strip_prefix(&suffix.boundary)?;
            (format!("{before}{joined}{after}"), start)
        };
        if !markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: start.block,
                markdown,
            });
            caret = Some(point);
        }
    } else {
        if !prefix.markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: start.block,
                markdown: prefix.markdown,
            });
            caret = Some(start);
        }
        if !suffix.markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: end.block,
                markdown: suffix.markdown,
            });
            if caret.is_none() {
                caret = Some(TextPoint {
                    offset: 0,
                    part: match end.part {
                        TextPart::Inline(_) => TextPart::Inline(0),
                        part => part,
                    },
                    ..end
                });
            }
        }
    }
    if replacement.is_empty() {
        replacement.push(DocumentBlock {
            id: start.block,
            markdown: String::new(),
        });
        caret = Some(TextPoint {
            block: start.block,
            part: TextPart::Inline(0),
            offset: 0,
        });
    }
    let mut result = blocks.to_vec();
    result.splice(first..=last, replacement);
    if let Some(point) = &mut caret
        && let TextPart::Inline(index) = point.part
        && let Some(block) = result.iter().find(|b| b.id == point.block)
    {
        let leaves = block_leaves(&block.markdown);
        if index >= leaves.len() && !leaves.is_empty() {
            point.part = TextPart::Inline(leaves.len() - 1);
            point.offset = rich_text::RichText::parse(&leaves.last()?.source)
                .text
                .len();
        }
    }
    Some((result, caret))
}
/// Whether a list item holds a task marker, and if so whether it is checked.
pub(super) fn item_task(item: &Node) -> Option<bool> {
    let Node::Element(Tag::Item, children) = item else {
        return None;
    };
    for node in children {
        match node {
            Node::Task(done) => return Some(*done),
            Node::Element(Tag::Paragraph, paragraph) => {
                if let Some(Node::Task(done)) =
                    paragraph.iter().find(|n| matches!(n, Node::Task(_)))
                {
                    return Some(*done);
                }
            }
            _ => {}
        }
    }
    None
}
/// Byte offset within `line` where a list item's text starts, or None when the
/// line is not a list item.
pub(super) fn item_marker_end(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let item = rest.strip_prefix(['-', '*', '+']).and_then(|r| {
        if r.is_empty() {
            Some(r)
        } else {
            r.strip_prefix(' ')
        }
    });
    let item = match item {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = if tail.is_empty() {
                tail
            } else {
                tail.strip_prefix(' ')?
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            tail
        }
    };
    let task = item
        .strip_prefix("[ ]")
        .or_else(|| item.strip_prefix("[x]"))
        .or_else(|| item.strip_prefix("[X]"))
        .filter(|after| after.is_empty() || after.starts_with(' '));
    let text = match task {
        Some(after) => after.strip_prefix(' ').unwrap_or(after),
        None => item,
    };
    Some(line.len() - text.len())
}
/// The line of the list item whose text starts at `text_start`.
pub(super) fn list_item_line(markdown: &str, text_start: usize) -> Option<(usize, usize)> {
    let line_start = markdown[..text_start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = markdown[line_start..]
        .find('\n')
        .map_or(markdown.len(), |i| line_start + i);
    let marker_end = item_marker_end(&markdown[line_start..line_end])?;
    (marker_end == text_start - line_start).then_some((line_start, line_end))
}
/// leaves() plus zero-width spans inside bare list items, so empty items stay
/// leaves() plus zero-width spans inside bare list items, empty headings, and
/// empty blockquotes so freshly converted blocks stay editable with a stable leaf index.
pub(super) fn block_leaves(markdown: &str) -> Vec<rich_text::Leaf> {
    let mut leaves = rich_text::leaves(markdown);
    let insert_empty_leaf = |leaves: &mut Vec<rich_text::Leaf>, at: usize| {
        if !leaves
            .iter()
            .any(|l| l.range.start == at || l.range.contains(&at))
        {
            let position = leaves.iter().take_while(|l| l.range.start < at).count();
            leaves.insert(
                position,
                rich_text::Leaf {
                    range: at..at,
                    source: String::new(),
                },
            );
        }
    };
    for (event, range) in Parser::new_ext(markdown, md::options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Item) => {
                let offset = range.start;
                let line = markdown[offset..].split('\n').next().unwrap_or("");
                if let Some(marker_end) = item_marker_end(line)
                    && line[marker_end..].trim().is_empty()
                {
                    insert_empty_leaf(&mut leaves, offset + marker_end);
                }
            }
            Event::Start(Tag::Heading { .. }) => {
                let has_leaf = leaves
                    .iter()
                    .any(|l| l.range.start >= range.start && l.range.end <= range.end);
                if !has_leaf {
                    let slice = &markdown[range.clone()];
                    let trimmed = slice.trim_start_matches(' ');
                    let leading = slice.len() - trimmed.len();
                    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
                    let after_hashes = leading + hashes;
                    let at = if slice.as_bytes().get(after_hashes) == Some(&b' ') {
                        range.start + after_hashes + 1
                    } else {
                        range.start + after_hashes
                    };
                    insert_empty_leaf(&mut leaves, at.min(markdown.len()));
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let has_leaf = leaves
                    .iter()
                    .any(|l| l.range.start >= range.start && l.range.end <= range.end);
                if !has_leaf {
                    let slice = &markdown[range.clone()];
                    let trimmed = slice.trim_start_matches(' ');
                    let leading = slice.len() - trimmed.len();
                    if trimmed.starts_with('>') {
                        let after_gt = leading + 1;
                        let at = if slice.as_bytes().get(after_gt) == Some(&b' ') {
                            range.start + after_gt + 1
                        } else {
                            range.start + after_gt
                        };
                        insert_empty_leaf(&mut leaves, at.min(markdown.len()));
                    }
                }
            }
            _ => {}
        }
    }
    leaves
}

/// Unescape punctuation that `RichText::markdown()` backslash-escapes when
/// serializing plain typed text. Double backslashes collapse to one literal
/// backslash so an explicitly typed `\#` stays `\#` and does not trigger a
/// Markdown block shortcut.
pub(super) fn unescape_rich_markdown(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && matches!(
                next,
                '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>' | '#' | '!'
            )
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strip `plain_prefix` from `markdown` while decoding `RichText::markdown()`
/// backslash escapes, returning the remaining raw markdown slice verbatim.
pub(super) fn strip_unescaped_prefix<'a>(markdown: &'a str, plain_prefix: &str) -> Option<&'a str> {
    let mut want = plain_prefix.chars();
    let mut byte_pos = 0;
    let mut iter = markdown.char_indices().peekable();
    while let Some(expected) = want.next() {
        let (idx, ch) = iter.next()?;
        let decoded = if ch == '\\'
            && let Some(&(_, next)) = iter.peek()
            && matches!(
                next,
                '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>' | '#' | '!'
            ) {
            let (next_idx, next_ch) = iter.next()?;
            byte_pos = next_idx + next_ch.len_utf8();
            next_ch
        } else {
            byte_pos = idx + ch.len_utf8();
            ch
        };
        if decoded != expected {
            return None;
        }
    }
    Some(&markdown[byte_pos..])
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum MarkdownShortcut {
    /// Replace the current block's markdown and keep focus inside it.
    Convert {
        markdown: String,
        focus_leaf: Option<usize>,
        cursor: Option<usize>,
    },
    /// Replace the current block's markdown and insert a new block right after it.
    ConvertAndInsertAfter {
        markdown: String,
        next_markdown: String,
    },
}

/// Typora-style block conversion when pressing Enter in a Paragraph block:
/// - ```` ```lang ```` / `~~~lang` -> fenced code block
/// - `#`..`######` (alone or with text) -> ATX heading
/// - `---` / `***` / `___` -> divider + new paragraph
/// - `- [ ]` / `- [x]` / `- [X]` (and `*`/`+`) -> task list
/// - `-` / `*` / `+` -> unordered list
/// - `1.` -> ordered list
/// - `>` -> blockquote
/// - `| col1 | col2 |` -> GFM table
pub(super) fn match_enter_markdown_shortcut(
    before: &str,
    after: &str,
) -> Option<MarkdownShortcut> {
    if before.contains('\n') {
        return None;
    }
    let raw_before = unescape_rich_markdown(before);
    let trimmed_start = raw_before.trim_start_matches(' ');
    let leading_spaces = raw_before.len() - trimmed_start.len();
    if leading_spaces > 3 || trimmed_start.is_empty() {
        return None;
    }
    let lead_prefix = &raw_before[..leading_spaces];

    // 1. Fenced code block: ```[lang] or ~~~[lang]
    if let Some(fence_char) = trimmed_start
        .chars()
        .next()
        .filter(|&c| c == '`' || c == '~')
    {
        let fence_len = trimmed_start
            .chars()
            .take_while(|&c| c == fence_char)
            .count();
        if fence_len >= 3 {
            let info = trimmed_start[fence_len..].trim();
            let valid_info = !info.contains(char::is_whitespace)
                && (fence_char != '`' || !info.contains('`'));
            if valid_info {
                let body = if after.is_empty() {
                    String::new()
                } else {
                    unescape_rich_markdown(after.trim_start_matches('\n'))
                };
                return Some(MarkdownShortcut::Convert {
                    markdown: md::fence(info, &body),
                    focus_leaf: None,
                    cursor: Some(0),
                });
            }
        }
    }

    // 2. ATX Heading: # .. ######
    let hashes = trimmed_start.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed_start[hashes..];
        if rest.is_empty() || rest.starts_with(' ') {
            let prefix = "#".repeat(hashes);
            if rest.trim().is_empty() {
                let tail = after.trim_start();
                return Some(MarkdownShortcut::Convert {
                    markdown: format!("{prefix} {tail}"),
                    focus_leaf: Some(0),
                    cursor: Some(0),
                });
            }
            let plain_marker = format!("{lead_prefix}{prefix} ");
            let body = strip_unescaped_prefix(before, &plain_marker)
                .map(str::trim_start)
                .unwrap_or_else(|| rest.trim_start());
            return Some(MarkdownShortcut::ConvertAndInsertAfter {
                markdown: format!("{prefix} {body}"),
                next_markdown: after.to_owned(),
            });
        }
    }

    // 3. Divider: ---, ***, ___
    let rule = trimmed_start.trim_end();
    if rule.len() >= 3
        && let Some(first) = rule.chars().next()
        && matches!(first, '-' | '*' | '_')
        && rule.chars().all(|c| c == first)
    {
        return Some(MarkdownShortcut::ConvertAndInsertAfter {
            markdown: rule.to_owned(),
            next_markdown: after.to_owned(),
        });
    }

    // 4. Task list: - [ ], - [x], - [X] (and *, +)
    if let Some(marker) = trimmed_start
        .chars()
        .next()
        .filter(|&c| matches!(c, '-' | '*' | '+'))
    {
        let after_marker = &trimmed_start[1..];
        if let Some(after_space) = after_marker.strip_prefix(' ') {
            for (tag, mark) in [("[ ]", ' '), ("[x]", 'x'), ("[X]", 'x')] {
                if let Some(rest) = after_space.strip_prefix(tag)
                    && (rest.is_empty() || rest.starts_with(' '))
                {
                    if rest.trim().is_empty() {
                        let tail = after.trim_start();
                        return Some(MarkdownShortcut::Convert {
                            markdown: format!("{marker} [{mark}] {tail}"),
                            focus_leaf: Some(0),
                            cursor: Some(0),
                        });
                    }
                    let plain_marker = format!("{lead_prefix}{marker} {tag} ");
                    let body = strip_unescaped_prefix(before, &plain_marker)
                        .map(str::trim_start)
                        .unwrap_or_else(|| rest.trim_start());
                    return Some(MarkdownShortcut::Convert {
                        markdown: format!("{marker} [{mark}] {body}\n{marker} [ ] {after}"),
                        focus_leaf: Some(1),
                        cursor: Some(0),
                    });
                }
            }
        }

        // 5. Unordered list: -, *, + (alone or followed by space)
        if after_marker.is_empty() || after_marker.starts_with(' ') {
            if after_marker.trim().is_empty() {
                let tail = after.trim_start();
                return Some(MarkdownShortcut::Convert {
                    markdown: format!("{marker} {tail}"),
                    focus_leaf: Some(0),
                    cursor: Some(0),
                });
            }
            let plain_marker = format!("{lead_prefix}{marker} ");
            let body = strip_unescaped_prefix(before, &plain_marker)
                .map(str::trim_start)
                .unwrap_or_else(|| after_marker.trim_start());
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{marker} {body}\n{marker} {after}"),
                focus_leaf: Some(1),
                cursor: Some(0),
            });
        }
    }

    // 6. Ordered list: 1. (alone or followed by space)
    if let Some((digits, rest)) = trimmed_start.split_once('.')
        && !digits.is_empty()
        && digits.len() <= 9
        && digits.chars().all(|c| c.is_ascii_digit())
        && (rest.is_empty() || rest.starts_with(' '))
        && let Ok(n) = digits.parse::<u64>()
    {
        if rest.trim().is_empty() {
            let tail = after.trim_start();
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{n}. {tail}"),
                focus_leaf: Some(0),
                cursor: Some(0),
            });
        }
        let plain_marker = format!("{lead_prefix}{digits}. ");
        let body = strip_unescaped_prefix(before, &plain_marker)
            .map(str::trim_start)
            .unwrap_or_else(|| rest.trim_start());
        let next_n = n.saturating_add(1);
        return Some(MarkdownShortcut::Convert {
            markdown: format!("{n}. {body}\n{next_n}. {after}"),
            focus_leaf: Some(1),
            cursor: Some(0),
        });
    }

    // 7. Blockquote: > (alone or followed by space)
    if let Some(rest) = trimmed_start.strip_prefix('>')
        && (rest.is_empty() || rest.starts_with(' '))
    {
        if rest.trim().is_empty() {
            let tail = after.trim_start();
            return Some(MarkdownShortcut::Convert {
                markdown: format!("> {tail}"),
                focus_leaf: Some(0),
                cursor: Some(0),
            });
        }
        let plain_marker = format!("{lead_prefix}> ");
        let body = strip_unescaped_prefix(before, &plain_marker)
            .map(str::trim_start)
            .unwrap_or_else(|| rest.trim_start());
        return Some(MarkdownShortcut::ConvertAndInsertAfter {
            markdown: format!("> {body}"),
            next_markdown: after.to_owned(),
        });
    }

    // 8. Table header shortcut: | col1 | col2 |
    let trimmed = trimmed_start.trim_end();
    if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 3 {
        let cols: Vec<&str> = trimmed[1..trimmed.len() - 1]
            .split('|')
            .map(str::trim)
            .collect();
        if cols.len() >= 2 && cols.iter().any(|c| !c.is_empty()) {
            let header = format!("| {} |", cols.join(" | "));
            let sep = format!("| {} |", vec!["---"; cols.len()].join(" | "));
            let empty_row = format!("| {} |", vec![""; cols.len()].join(" | "));
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{header}\n{sep}\n{empty_row}"),
                focus_leaf: Some(cols.len()),
                cursor: Some(0),
            });
        }
    }

    None
}

/// Typora-style live block conversion when typing Space after a block prefix
/// at the start of a Paragraph block:
/// - `# ` .. `###### ` -> Heading(1..6)
/// - `> ` -> Blockquote
/// - `- [ ] ` / `- [x] ` / `- [X] ` (and `*`/`+`) -> Task list
/// - `- ` / `* ` / `+ ` -> Unordered list
/// - `1. ` -> Ordered list
pub(super) fn match_space_markdown_shortcut(markdown: &str) -> Option<String> {
    if markdown.contains('\n') {
        return None;
    }
    let raw = unescape_rich_markdown(markdown);
    let trimmed_start = raw.trim_start_matches(' ');
    let leading_spaces = raw.len() - trimmed_start.len();
    if leading_spaces > 3 || trimmed_start.is_empty() {
        return None;
    }
    let lead_prefix = &raw[..leading_spaces];

    // ATX Headings: `# ` .. `###### `
    let hashes = trimmed_start.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed_start.as_bytes().get(hashes) == Some(&b' ') {
        let prefix = "#".repeat(hashes);
        let plain_marker = format!("{lead_prefix}{prefix} ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{prefix} {tail}"));
    }

    // Blockquote: `> `
    if trimmed_start.starts_with("> ") {
        let plain_marker = format!("{lead_prefix}> ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("> {tail}"));
    }

    // Task list & unordered list: `- [ ] `, `- `, `* `, `+ `
    if let Some(marker) = trimmed_start
        .chars()
        .next()
        .filter(|&c| matches!(c, '-' | '*' | '+'))
        && let Some(after_space) = trimmed_start[1..].strip_prefix(' ')
    {
        for (tag, mark) in [("[ ] ", ' '), ("[x] ", 'x'), ("[X] ", 'x')] {
            if after_space.starts_with(tag) {
                let plain_marker = format!("{lead_prefix}{marker} {tag}");
                let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
                return Some(format!("{marker} [{mark}] {tail}"));
            }
        }
        let plain_marker = format!("{lead_prefix}{marker} ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{marker} {tail}"));
    }

    // Ordered list: `1. `
    if let Some((digits, rest)) = trimmed_start.split_once(". ")
        && !digits.is_empty()
        && digits.len() <= 9
        && digits.chars().all(|c| c.is_ascii_digit())
    {
        let _ = rest;
        let plain_marker = format!("{lead_prefix}{digits}. ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{digits}. {tail}"));
    }

    None
}

/// Convert `[ ] ` / `[x] ` / `[X] ` typed at the start of an unordered list item
/// into an actual GFM task list item.
pub(super) fn match_list_item_task_shortcut(
    line_prefix: &str,
    leaf_markdown: &str,
) -> Option<String> {
    let trimmed = line_prefix.trim_start();
    let is_plain_bullet = matches!(trimmed, "- " | "* " | "+ ");
    if !is_plain_bullet {
        return None;
    }
    for (tag, mark) in [("[ ] ", ' '), ("[x] ", 'x'), ("[X] ", 'x')] {
        if let Some(tail) = strip_unescaped_prefix(leaf_markdown, tag) {
            return Some(format!("[{mark}] {tail}"));
        }
    }
    None
}

/// Strip the leading ATX heading marker (`# `..`###### `) so Backspace at the
/// start of a heading reverts it to a plain paragraph.
pub(super) fn unwrap_heading_markdown(markdown: &str) -> Option<String> {
    let trimmed = markdown.trim_start_matches(' ');
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if rest.is_empty() {
        return Some(String::new());
    }
    rest.strip_prefix(' ').map(str::to_owned)
}
/// Keep the surrounding list fragments and turn the empty item into its own block.
pub(super) fn empty_item_paragraph(markdown: &str, leaf_index: usize) -> Option<(String, String)> {
    let leaves = block_leaves(markdown);
    let leaf = leaves.get(leaf_index)?;
    let (start, end) = list_item_line(markdown, leaf.range.start)?;
    if !leaf.source.is_empty() || !markdown[leaf.range.start..end].trim().is_empty() {
        return None;
    }
    Some((
        markdown[..start].trim_end_matches('\n').to_owned(),
        markdown[end..].trim_start_matches('\n').to_owned(),
    ))
}
/// Enter inside a list item: extend the list with a new item (unchecked for
/// tasks) that carries the text after the caret. Returns the new markdown plus
/// the new item's leaf index.
pub(super) fn continue_list_item(before: &str, after: &str) -> Option<(String, usize)> {
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];
    let indent = &line[..line.len() - line.trim_start().len()];
    let rest = &line[line.len() - line.trim_start().len()..];
    let mut number = None;
    let item = match rest
        .strip_prefix(['-', '*', '+'])
        .and_then(|r| r.strip_prefix(' '))
    {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = tail.strip_prefix(' ')?;
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            number = Some(digits.parse::<u64>().ok()?.checked_add(1)?);
            tail
        }
    };
    let task = item.starts_with("[ ]") || item.starts_with("[x]") || item.starts_with("[X]");
    let marker = match number {
        Some(n) => format!("{n}. "),
        None => format!("{} ", &rest[..1]),
    };
    let marker = if task {
        format!("{marker}[ ] ")
    } else {
        marker
    };
    let leaf = block_leaves(before).len();
    Some((format!("{before}\n{indent}{marker}{after}"), leaf))
}
/// Byte offset of the character inside the brackets of the Nth task marker.
pub(super) fn find_task_mark(source: &str, target: usize) -> Option<usize> {
    Parser::new_ext(source, md::options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::TaskListMarker(_)).then_some(range.start + 1)
        })
        .nth(target)
}

pub(super) fn is_inline(node: &Node) -> bool {
    match node {
        Node::Rule => false,
        Node::Element(tag, _) => matches!(
            tag,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. }
        ),
        _ => true,
    }
}
#[cfg(feature = "mermaid")]
pub(super) fn collect_mermaid_sources(nodes: &[Node], sources: &mut HashSet<String>) {
    collect_fenced_sources(nodes, &["mermaid"], sources);
}
pub(super) fn collect_fenced_sources(nodes: &[Node], languages: &[&str], sources: &mut HashSet<String>) {
    for node in nodes {
        if let Node::Element(tag, children) = node {
            if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = tag
                && info.split_whitespace().next().is_some_and(|s| {
                    languages.iter().any(|lang| s.eq_ignore_ascii_case(lang))
                })
            {
                sources.insert(plain(children));
            } else {
                collect_fenced_sources(children, languages, sources);
            }
        }
    }
}
pub(super) fn extract_callout(
    children: &[Node],
) -> Option<(crate::components::CalloutHeader, Vec<Node>, Vec<(String, String)>)> {
    let first = children.first()?;
    let Node::Element(Tag::Paragraph, para_nodes) = first else {
        return None;
    };

    // pulldown-cmark splits punctuation like `[`, `!`, `]` into separate Text events,
    // so collect consecutive leading Text nodes up to the first newline or HardBreak.
    let mut first_line = String::new();
    let mut consumed = 0usize;
    let mut leftover_after_break: Option<String> = None;

    for (idx, node) in para_nodes.iter().enumerate() {
        match node {
            Node::Text(text) => {
                if let Some(nl) = text.find('\n') {
                    first_line.push_str(&text[..nl]);
                    consumed = idx + 1;
                    let after = &text[nl + 1..];
                    if !after.is_empty() {
                        leftover_after_break = Some(after.to_owned());
                    }
                    break;
                }
                first_line.push_str(text);
                consumed = idx + 1;
            }
            Node::Break => {
                consumed = idx + 1;
                break;
            }
            _ => break,
        }
    }

    let header = parse_callout_marker(&first_line)?;

    let mut remaining_para = Vec::new();
    if let Some(after) = leftover_after_break {
        remaining_para.push(Node::Text(after));
    }
    remaining_para.extend(para_nodes[consumed..].iter().cloned());

    let mut body = Vec::new();
    if !remaining_para.is_empty() {
        body.push(Node::Element(Tag::Paragraph, remaining_para));
    }
    body.extend(children[1..].iter().cloned());

    let mut evidence = Vec::new();
    if let Some(Node::Element(Tag::List(None), items)) = body.last()
        && !items.is_empty()
    {
        let mut extracted = Vec::new();
        let mut all_links = true;
        for item in items {
            if let Node::Element(Tag::Item, item_nodes) = item {
                let inner = if item_nodes.len() == 1
                    && let Node::Element(Tag::Paragraph, p_nodes) = &item_nodes[0]
                {
                    p_nodes.as_slice()
                } else {
                    item_nodes.as_slice()
                };
                if inner.len() == 1
                    && let Node::Element(Tag::Link { dest_url, .. }, link_children) = &inner[0]
                {
                    let label = plain(link_children);
                    extracted.push((
                        if label.is_empty() {
                            dest_url.to_string()
                        } else {
                            label
                        },
                        dest_url.to_string(),
                    ));
                    continue;
                }
            }
            all_links = false;
            break;
        }
        if all_links && !extracted.is_empty() {
            evidence = extracted;
            body.pop();
        }
    }

    Some((header, body, evidence))
}
pub(super) fn nodes_contain_math(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Math(_) => true,
        Node::Element(_, children) => nodes_contain_math(children),
        _ => false,
    })
}

pub(super) fn plain(nodes: &[Node]) -> String {
    let mut text = String::new();
    inline(
        nodes,
        &mut text,
        &mut Vec::new(),
        &mut Vec::new(),
        HighlightStyle::default(),
        ThemePreset::default(),
    );
    text
}

pub(super) fn is_wide_display_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2014
            | 0x2600..=0x27BF
            | 0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x1F000..=0x1FAFF
    )
}

pub(super) fn estimate_inline_text_width(text: &str, font_size: f32) -> f32 {
    text.lines()
        .map(|line| {
            line.chars()
                .take(256)
                .map(|ch| {
                    if matches!(ch, ' ' | '.' | ',' | ':' | ';' | '!' | '|' | '\'') {
                        font_size * 0.38
                    } else if is_wide_display_char(ch) {
                        font_size * 1.08
                    } else if !ch.is_ascii() {
                        font_size * 0.75
                    } else {
                        font_size * 0.62
                    }
                })
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max)
}

pub(super) fn cell_display_text(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.bytes().any(|b| {
        matches!(
            b,
            b'*' | b'_' | b'`' | b'[' | b']' | b'<' | b'~' | b'\\' | b'!' | b'&' | b'$' | b'^'
        )
    }) {
        std::borrow::Cow::Owned(rich_text::RichText::parse(raw).text)
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Computes `(min_width, flex_grow)` per Markdown table column so compact
/// columns (checkboxes, IDs, numbers) stay tight while prose columns share space.
pub(super) fn table_column_layouts(rows: &[Vec<String>]) -> Vec<(f32, f32)> {
    const MIN_COL_WIDTH: f32 = 56.0;
    const SHORT_COL_THRESHOLD: f32 = 136.0;
    const FLEX_MIN_FLOOR: f32 = 120.0;
    const FLEX_MIN_CEIL: f32 = 220.0;
    const MAX_FLEX_WEIGHT: f32 = 480.0;
    const CELL_HORIZONTAL_PADDING: f32 = 32.0;
    const HEADER_FONT_PX: f32 = 12.5;
    const BODY_FONT_PX: f32 = 13.0;
    const MAX_SAMPLED_ROWS: usize = 200;

    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        return Vec::new();
    }

    let mut natural_widths = Vec::with_capacity(col_count);
    let mut layouts = Vec::with_capacity(col_count);

    for col in 0..col_count {
        let header_w = rows
            .first()
            .and_then(|row| row.get(col))
            .map_or(0.0, |cell| {
                estimate_inline_text_width(&cell_display_text(cell), HEADER_FONT_PX)
            })
            + CELL_HORIZONTAL_PADDING;
        let body_w = rows
            .iter()
            .skip(1)
            .take(MAX_SAMPLED_ROWS)
            .filter_map(|row| row.get(col))
            .map(|cell| {
                estimate_inline_text_width(&cell_display_text(cell), BODY_FONT_PX)
                    + CELL_HORIZONTAL_PADDING
            })
            .fold(0.0f32, f32::max);
        let natural_w = header_w.max(body_w).max(MIN_COL_WIDTH);
        natural_widths.push(natural_w);

        if natural_w > SHORT_COL_THRESHOLD {
            let min_width = header_w
                .clamp(FLEX_MIN_FLOOR, FLEX_MIN_CEIL)
                .min(natural_w)
                .ceil();
            layouts.push((min_width, natural_w.min(MAX_FLEX_WEIGHT)));
        } else {
            layouts.push((natural_w.ceil(), 0.0));
        }
    }

    if !layouts.iter().any(|&(_, flex)| flex > 0.0) {
        let min_w = natural_widths.iter().copied().fold(f32::INFINITY, f32::min);
        let max_w = natural_widths.iter().copied().fold(0.0f32, f32::max);
        if col_count > 1 && max_w >= min_w * 1.6 {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                if natural_w >= max_w * 0.7 {
                    layout.1 = natural_w;
                }
            }
        } else {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                layout.1 = natural_w;
            }
        }
    }

    layouts
}
