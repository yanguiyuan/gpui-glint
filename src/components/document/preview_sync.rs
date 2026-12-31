use super::*;

impl DocumentEditor {
    /// Stream a read-only preview while keeping unchanged blocks and compatible
    /// text editors mounted. Full document replacement remains `set_markdown`.
    pub fn sync_preview_markdown(&mut self, markdown: impl AsRef<str>, cx: &mut Context<Self>) {
        if !self.preview {
            self.set_markdown(markdown, cx);
            return;
        }
        // Follow only from the previous layout's end: scrolling up detaches
        // until the reader returns to the newest line.
        if self.follow_tail && self.scroll_at_end() {
            self.tail_follow_pending = true;
        }
        let previous = std::mem::take(&mut self.blocks);
        let references = self.render_references.clone();
        let (next_sources, next_references) = md::split_with_references(markdown.as_ref());
        let prefix = previous
            .iter()
            .zip(&next_sources)
            .take_while(|(old, new)| old.markdown == **new)
            .count();
        let max_suffix = previous
            .len()
            .min(next_sources.len())
            .saturating_sub(prefix);
        let suffix = (0..max_suffix)
            .take_while(|offset| {
                previous[previous.len() - 1 - offset].markdown
                    == next_sources[next_sources.len() - 1 - offset]
            })
            .count();
        let mut changed = HashSet::new();
        let mut old_index_by_id = HashMap::new();
        for (idx, block) in previous.iter().enumerate() {
            old_index_by_id.insert(block.id, idx);
        }
        let next_len = next_sources.len();
        let prev_mid_end = previous.len() - suffix;
        self.blocks = next_sources
            .into_iter()
            .enumerate()
            .map(|(index, markdown)| {
                let id = if index < prefix {
                    previous[index].id
                } else if index >= next_len - suffix {
                    let tail_offset = next_len - index;
                    previous[previous.len() - tail_offset].id
                } else if index < prev_mid_end {
                    let id = previous[index].id;
                    if previous[index].markdown != markdown {
                        changed.insert(id);
                    }
                    id
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    changed.insert(id);
                    id
                };
                DocumentBlock { id, markdown }
            })
            .collect();
        self.refresh_render_blocks_with(Some(next_references));
        let references_changed = references != self.render_references;
        if references_changed {
            changed.extend(self.blocks.iter().map(|block| block.id));
        }
        if self.selection.is_some_and(|selection| {
            changed.contains(&selection.anchor.block)
                || changed.contains(&selection.head.block)
                || self.index(selection.anchor.block).is_none()
                || self.index(selection.head.block).is_none()
        }) {
            self.clear_selection(cx);
        }
        for block in &self.blocks {
            if !changed.contains(&block.id) {
                continue;
            }
            let Some(view) = self.views.get_mut(&block.id) else {
                continue;
            };
            let Some(&old_index) = old_index_by_id.get(&block.id) else {
                self.views.remove(&block.id);
                continue;
            };
            let old_block = &previous[old_index];
            let kind = block.kind();
            let same_kind = old_block.kind() == kind;
            #[cfg(feature = "mermaid")]
            let no_mermaid = view.mermaid.is_none();
            #[cfg(not(feature = "mermaid"))]
            let no_mermaid = true;
            if same_kind
                && kind == DocumentBlockKind::Code
                && md::code(&old_block.markdown).0 == md::code(&block.markdown).0
                && no_mermaid
            {
                let (_, source) = md::code(&block.markdown);
                view.source
                    .update(cx, |editor, cx| editor.sync_content(source, cx));
            } else if same_kind
                && matches!(
                    kind,
                    DocumentBlockKind::Paragraph
                        | DocumentBlockKind::Heading(_)
                        | DocumentBlockKind::List
                        | DocumentBlockKind::Quote
                )
            {
                let block_id = block.id;
                let mut leaves = block_leaves(&block.markdown);
                if block.markdown.is_empty() {
                    leaves.push(rich_text::Leaf {
                        range: 0..0,
                        source: String::new(),
                    });
                }
                if !self.preview {
                    view.source.update(cx, |editor, cx| {
                        editor.sync_content(block.markdown.clone(), cx)
                    });
                }
                let old_leaves = (!references_changed).then(|| block_leaves(&old_block.markdown));
                let existing = leaves.len().min(view.inline.len());
                for (leaf_index, (editor, leaf)) in
                    view.inline[..existing].iter().zip(&leaves[..existing]).enumerate()
                {
                    if let Some(old_leaves) = &old_leaves
                        && old_leaves.get(leaf_index).map(|old| old.source.as_str())
                            == Some(leaf.source.as_str())
                    {
                        continue;
                    }
                    let text = format!("{}\n\n{}", leaf.source, self.render_references);
                    editor.update(cx, |editor, cx| editor.sync_rich_text(&text, cx));
                }
                if leaves.len() > view.inline.len() {
                    let split = (leaves.len() == 1
                        && matches!(
                            kind,
                            DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
                        ))
                        || kind == DocumentBlockKind::List;
                    let references = &self.render_references;
                    let search_query = self.search_query.clone();
                    for (index, leaf) in leaves.into_iter().enumerate().skip(existing) {
                        let text = format!("{}\n\n{}", leaf.source, references);
                        let editor = cx.new(|cx| {
                            let mut editor = crate::components::document::with_opt_theme(CodeCard::new(cx, "text", ""), self.theme)
                                .web_link_icons(self.web_link_icons)
                                .rich_text(&text)
                                .link_root(self.link_root.clone())
                                .link_fallback_roots(self.link_fallback_roots.clone())
                                .document_managed(true)
                                .block_editing(split);
                            if !search_query.is_empty() {
                                editor.set_search_query(search_query.clone(), cx);
                            }
                            editor
                        });
                        view._subscriptions.push(
                            cx.subscribe(&editor, move |this, _, event, cx| {
                                this.inline_event(block_id, index, event, cx)
                            }),
                        );
                        view.inline.push(editor);
                    }
                } else if leaves.len() < view.inline.len() {
                    view.inline.truncate(leaves.len());
                    view._subscriptions.truncate(1 + leaves.len());
                }
            } else if same_kind && kind == DocumentBlockKind::Table {
                let block_id = block.id;
                let old_table = md::table(&old_block.markdown);
                let new_table = md::table(&block.markdown);
                let cols = new_table.cells.first().map_or(0, Vec::len);
                let old_cols = old_table.cells.first().map_or(0, Vec::len);
                let same_columns = cols > 0
                    && cols == old_cols
                    && old_table.alignment == new_table.alignment
                    && new_table.cells.iter().all(|row| row.len() == cols)
                    && view.cell_editors.len() >= cols
                    && view.cell_editors.len().is_multiple_of(cols);
                if same_columns && let Some(table_entity) = view.table.clone() {
                    if !self.preview {
                        view.source.update(cx, |editor, cx| {
                            editor.sync_content(block.markdown.clone(), cx)
                        });
                    }
                    let old_body_rows = (view.cell_editors.len() / cols).saturating_sub(1);
                    let new_body_rows = new_table.cells.len().saturating_sub(1);
                    let shared_cells = cols + old_body_rows.min(new_body_rows) * cols;
                    let mut any_cell_changed = false;
                    for ((editor, old_cell), new_cell) in view.cell_editors[..shared_cells]
                        .iter()
                        .zip(old_table.cells.iter().flatten())
                        .zip(new_table.cells.iter().flatten())
                    {
                        if old_cell != new_cell {
                            any_cell_changed = true;
                        }
                        if old_cell != new_cell || references != self.render_references {
                            editor.update(cx, |editor, cx| editor.sync_rich_text(new_cell, cx));
                        }
                    }
                    if new_body_rows != old_body_rows {
                        if new_body_rows > old_body_rows {
                            let search_query = self.search_query.clone();
                            for (row, cells) in new_table
                                .cells
                                .iter()
                                .skip(1)
                                .enumerate()
                                .skip(old_body_rows)
                            {
                                for (col, value) in cells.iter().enumerate() {
                                    let cell = cx.new(|cx| {
                                        let mut editor = crate::components::document::with_opt_theme(CodeCard::new(cx, "text", ""), self.theme)
                                            .web_link_icons(self.web_link_icons)
                                            .rich_text(value)
                                            .link_root(self.link_root.clone())
                                            .link_fallback_roots(self.link_fallback_roots.clone())
                                            .document_managed(true);
                                        if !search_query.is_empty() {
                                            editor.set_search_query(search_query.clone(), cx);
                                        }
                                        editor
                                    });
                                    let sub =
                                        cx.subscribe(
                                            &cell,
                                            move |this, _, event, cx| match event {
                                                CodeCardEvent::Changed(value) => this.cell_changed(
                                                    block_id,
                                                    row + 1,
                                                    col,
                                                    value,
                                                    cx,
                                                ),
                                                CodeCardEvent::Focused
                                                | CodeCardEvent::FormatApplied
                                                | CodeCardEvent::LinkActivated(_) => {
                                                    this.source_event(block_id, event, cx)
                                                }
                                                CodeCardEvent::UndoRequested => this.undo(cx),
                                                CodeCardEvent::RedoRequested => this.redo(cx),
                                                CodeCardEvent::SelectionStarted { .. } => {
                                                    this.source_event(block_id, event, cx)
                                                }
                                                _ => {}
                                            },
                                        );
                                    view._subscriptions.push(sub);
                                    view.cell_editors.push(cell);
                                }
                            }
                        } else {
                            let keep = cols + new_body_rows * cols;
                            view.cell_editors.truncate(keep);
                            view._subscriptions.truncate(1 + keep);
                        }
                        let rows = view.cell_editors[cols..]
                            .chunks(cols)
                            .enumerate()
                            .map(|(row, editors)| {
                                TableRow::new(
                                    format!("{block_id}-row-{row}"),
                                    editors.iter().cloned().map(TableCell::editor),
                                )
                            })
                            .collect::<Vec<_>>();
                        let layouts = table_column_layouts(&new_table.cells);
                        table_entity.update(cx, |table, cx| {
                            table.set_rows(rows, cx);
                            table.set_column_layouts(&layouts, cx);
                        });
                    } else if any_cell_changed {
                        let layouts = table_column_layouts(&new_table.cells);
                        table_entity.update(cx, |table, cx| table.set_column_layouts(&layouts, cx));
                    }
                } else {
                    self.views.remove(&block.id);
                }
            } else {
                self.views.remove(&block.id);
            }
        }
        if self.file_preview_list.is_some() {
            self.refresh_render_blocks();
            self.sync_file_preview_list_for_fold();
        } else {
            self.ensure_views(cx);
        }
        cx.notify();
    }

    /// True while the preview shows its last line; an unlaid-out preview counts
    /// as the end so a freshly opened stream starts pinned to the newest text.
    pub(super) fn scroll_at_end(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= px(2.)
    }
}
