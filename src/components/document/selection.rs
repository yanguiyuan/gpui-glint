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
        let control = checkbox_control_themed(done, false, self.resolved_theme(cx)).mt(px(4.));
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
