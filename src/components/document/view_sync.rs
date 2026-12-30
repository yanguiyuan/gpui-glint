use super::*;

impl DocumentEditor {
    /// Parsing depends on document text and reference definitions, never scroll position.
    pub(super) fn refresh_render_blocks(&mut self) {
        self.refresh_render_blocks_with(None);
    }

    pub(super) fn refresh_render_blocks_with(&mut self, precomputed_references: Option<String>) {
        let unchanged = self
            .blocks
            .iter()
            .map(|block| block.id)
            .eq(self.render_order.iter().copied())
            && self.blocks.iter().all(|block| {
                self.render_blocks
                    .get(&block.id)
                    .is_some_and(|cached| cached.markdown == block.markdown)
            });
        if unchanged {
            return;
        }
        let ids: HashSet<_> = self.blocks.iter().map(|block| block.id).collect();
        self.views.retain(|id, _| ids.contains(id));
        let order_changed = !self
            .blocks
            .iter()
            .map(|block| block.id)
            .eq(self.render_order.iter().copied());
        self.render_order = self.blocks.iter().map(|block| block.id).collect();
        let (references, char_count) = if let Some(references) = precomputed_references {
            let count = if self.preview {
                0
            } else {
                self.markdown()
                    .chars()
                    .filter(|ch| !ch.is_whitespace())
                    .count()
            };
            (references, count)
        } else {
            let markdown = self.markdown();
            let references = md::references(&markdown);
            let count = if self.preview {
                0
            } else {
                markdown.chars().filter(|ch| !ch.is_whitespace()).count()
            };
            (references, count)
        };
        let references_changed = references != self.render_references;
        if !self.embedded_preview && (order_changed || references_changed) {
            self.layout_measure_passes = 2;
        }
        self.character_count = char_count;
        self.render_blocks.retain(|id, _| ids.contains(id));
        for block in &self.blocks {
            if !references_changed
                && self
                    .render_blocks
                    .get(&block.id)
                    .is_some_and(|cached| cached.markdown == block.markdown)
            {
                continue;
            }
            self.render_blocks
                .insert(block.id, Rc::new(RenderBlock::parse(block, &references)));
            self.callout_cache.borrow_mut().remove(&block.id);
        }
        self.callout_cache
            .borrow_mut()
            .retain(|id, _| self.render_blocks.contains_key(id));
        self.render_references = references;
        #[cfg(feature = "mermaid")]
        if !self.embedded_mermaids.borrow().is_empty() {
            let mut sources = HashSet::new();
            for block in self.render_blocks.values() {
                collect_mermaid_sources(&block.nodes, &mut sources);
            }
            self.embedded_mermaids
                .borrow_mut()
                .retain(|source, _| sources.contains(source));
        }
        if !self.embedded_metrics.borrow().is_empty() {
            self.embedded_metrics
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_timelines.borrow().is_empty() {
            self.embedded_timelines
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_charts.borrow().is_empty() {
            self.embedded_charts
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_extras.borrow().is_empty() {
            self.embedded_extras
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_codes.borrow().is_empty() {
            self.embedded_codes
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
    }

    pub(super) fn block_needs_view(&self, block: &RenderBlock) -> bool {
        let id = block.id;
        let kind = block.kind();
        kind == DocumentBlockKind::Code
            || kind == DocumentBlockKind::Table
            || (self.active == Some(id) && !self.preview)
            || self.source_mode == Some(id)
            || self.pending_focus == Some(id)
            || block.markdown.is_empty()
    }

    pub(super) fn ensure_views(&mut self, cx: &mut Context<Self>) {
        self.refresh_render_blocks();
        let blocks: Vec<_> = self
            .blocks
            .iter()
            .map(|block| self.render_blocks[&block.id].clone())
            .collect();
        for (idx, block) in blocks.into_iter().enumerate() {
            if idx < 80 || self.block_needs_view(&block) {
                self.ensure_block_view(&block, cx);
            }
        }
    }

    pub(super) fn ensure_block_view(&mut self, block: &RenderBlock, cx: &mut Context<Self>) {
        let id = block.id;
        let code = block.kind() == DocumentBlockKind::Code && self.source_mode != Some(id);
        let table_mode = block.kind() == DocumentBlockKind::Table && self.source_mode != Some(id);
        if self
            .views
            .get(&id)
            .is_some_and(|view| view.mode == (code, table_mode))
        {
            return;
        }
        self.views.remove(&id);
        let (language, source) = if code {
            md::code(&block.markdown)
        } else {
            ("text".to_owned(), block.markdown.clone())
        };
        let editor = cx.new(|cx| {
            crate::components::document::with_opt_theme(CodeCard::new(cx, language, source), self.theme)
                .prose(!code)
                .document_managed(true)
                .shared_caret(self.shared_caret.clone())
                .block_editing(!code && !table_mode && self.source_mode != Some(id))
        });
        let sub = cx.subscribe(&editor, move |this, _, event, cx| {
            this.source_event(id, event, cx)
        });
        let mut view = BlockView {
            mode: (code, table_mode),
            block_kind: block.kind(),
            source: editor,
            table: None,
            #[cfg(feature = "mermaid")]
            mermaid: None,
            metric: None,
            timeline: None,
            chart: None,
            extra: None,
            inline: Vec::new(),
            cell_editors: Vec::new(),
            _subscriptions: vec![sub],
        };
        if !code && !table_mode && self.source_mode != Some(id) {
            let mut leaves = block_leaves(&block.markdown);
            if block.markdown.is_empty() {
                leaves.push(rich_text::Leaf {
                    range: 0..0,
                    source: String::new(),
                });
            }
            let references = &self.render_references;
            let split = (leaves.len() == 1
                && matches!(
                    block.kind(),
                    DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
                ))
                || block.kind() == DocumentBlockKind::List;
            for (index, leaf) in leaves.into_iter().enumerate() {
                let text = format!("{}\n\n{}", leaf.source, references);
                let editor = cx.new(|cx| {
                    crate::components::document::with_opt_theme(CodeCard::new(cx, "text", ""), self.theme)
                        .web_link_icons(self.web_link_icons)
                        .rich_text(&text)
                        .link_root(self.link_root.clone())
                        .link_fallback_roots(self.link_fallback_roots.clone())
                        .document_managed(true)
                        .shared_caret(self.shared_caret.clone())
                        .block_editing(split)
                });
                view._subscriptions
                    .push(cx.subscribe(&editor, move |this, _, event, cx| {
                        this.inline_event(id, index, event, cx)
                    }));
                view.inline.push(editor);
            }
        }
        if block.kind() == DocumentBlockKind::Table && self.source_mode != Some(id) {
            let data = md::table(&block.markdown);
            let layouts = table_column_layouts(&data.cells);
            let mut columns = Vec::new();
            let mut rows = Vec::new();
            for (col, name) in data.cells.first().into_iter().flatten().enumerate() {
                let header = cx.new(|cx| {
                    crate::components::document::with_opt_theme(CodeCard::new(cx, "text", ""), self.theme)
                        .web_link_icons(self.web_link_icons)
                        .rich_text(name)
                        .link_root(self.link_root.clone())
                        .link_fallback_roots(self.link_fallback_roots.clone())
                        .document_managed(true)
                        .shared_caret(self.shared_caret.clone())
                });
                let subscription = cx.subscribe(&header, move |this, _, event, cx| match event {
                    CodeCardEvent::Changed(value) => this.cell_changed(id, 0, col, value, cx),
                    CodeCardEvent::Focused
                    | CodeCardEvent::FormatApplied
                    | CodeCardEvent::LinkActivated(_) => this.source_event(id, event, cx),
                    CodeCardEvent::UndoRequested => this.undo(cx),
                    CodeCardEvent::RedoRequested => this.redo(cx),
                    CodeCardEvent::SelectionStarted { .. } => this.source_event(id, event, cx),
                    _ => {}
                });
                view._subscriptions.push(subscription);
                view.cell_editors.push(header.clone());
                let (width, flex_grow) = layouts.get(col).copied().unwrap_or((185., 1.));
                let mut column = TableColumn::new(name.clone(), width).control(header);
                if flex_grow > 0. {
                    column = column.flex_weight(flex_grow);
                }
                if data.alignment.get(col) == Some(&Alignment::Right) {
                    column = column.right();
                }
                columns.push(column);
            }
            for (row, cells) in data.cells.iter().skip(1).enumerate() {
                let mut values = Vec::new();
                for (col, value) in cells.iter().enumerate() {
                    let cell = cx.new(|cx| {
                        crate::components::document::with_opt_theme(CodeCard::new(cx, "text", ""), self.theme)
                            .web_link_icons(self.web_link_icons)
                            .rich_text(value)
                            .link_root(self.link_root.clone())
                            .link_fallback_roots(self.link_fallback_roots.clone())
                            .document_managed(true)
                            .shared_caret(self.shared_caret.clone())
                    });
                    let sub = cx.subscribe(&cell, move |this, _, event, cx| match event {
                        CodeCardEvent::Changed(value) => {
                            this.cell_changed(id, row + 1, col, value, cx)
                        }
                        CodeCardEvent::Focused
                        | CodeCardEvent::FormatApplied
                        | CodeCardEvent::LinkActivated(_) => this.source_event(id, event, cx),
                        CodeCardEvent::UndoRequested => this.undo(cx),
                        CodeCardEvent::RedoRequested => this.redo(cx),
                        CodeCardEvent::SelectionStarted { .. } => this.source_event(id, event, cx),
                        _ => {}
                    });
                    view._subscriptions.push(sub);
                    view.cell_editors.push(cell.clone());
                    values.push(TableCell::editor(cell));
                }
                rows.push(TableRow::new(format!("{id}-row-{row}"), values));
            }
            view.table = Some(cx.new(|cx| {
                crate::components::document::with_opt_theme(
                    DataTable::new(cx, columns, rows).document(),
                    self.theme,
                )
            }));
        }
        for editor in std::iter::once(&view.source)
            .chain(&view.inline)
            .chain(&view.cell_editors)
        {
            editor.update(cx, |editor, cx| {
                editor.set_search_query(self.search_query.clone(), cx)
            });
        }
        self.views.insert(id, view);
    }

    pub(super) fn inline_event(
        &mut self,
        id: u64,
        leaf_index: usize,
        event: &CodeCardEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeCardEvent::Changed(value) => {
                self.clear_selection(cx);
                let Some(i) = self.index(id) else { return };
                let is_paragraph_view = self.views.get(&id).is_some_and(|v| {
                    v.block_kind == DocumentBlockKind::Paragraph && v.inline.len() == 1
                });
                let range = if is_paragraph_view && leaf_index == 0 {
                    0..self.blocks[i].markdown.len()
                } else {
                    let leaves = block_leaves(&self.blocks[i].markdown);
                    leaves
                        .get(leaf_index)
                        .map(|leaf| leaf.range.clone())
                        .unwrap_or(0..0)
                };
                if self.edit_group != Some(id) {
                    self.remember();
                    self.edit_group = Some(id);
                }
                let line_prefix = self.blocks[i].markdown[..range.start]
                    .rsplit('\n')
                    .next()
                    .unwrap_or("")
                    .to_owned();
                let quote_prefix = line_prefix
                    .chars()
                    .take_while(|c| *c == '>' || c.is_whitespace())
                    .collect::<String>();
                let value = if quote_prefix.contains('>') {
                    value.replace('\n', &format!("\n{quote_prefix}"))
                } else {
                    value.to_string()
                };
                self.blocks[i].markdown.replace_range(range.clone(), &value);
                if is_paragraph_view
                    && leaf_index == 0
                    && self.source_mode != Some(id)
                    && let Some(converted) = match_space_markdown_shortcut(&self.blocks[i].markdown)
                {
                    self.edit_group = None;
                    self.slash = None;
                    self.menu = None;
                    self.blocks[i].markdown = converted;
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.active = Some(id);
                    self.pending_focus = Some(id);
                    self.pending_leaf = Some(0);
                    if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.first())
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                if self.blocks[i].kind() == DocumentBlockKind::List
                    && self.source_mode != Some(id)
                    && let Some(task_leaf) = match_list_item_task_shortcut(&line_prefix, &value)
                {
                    let end = (range.start + value.len()).min(self.blocks[i].markdown.len());
                    self.edit_group = None;
                    self.slash = None;
                    self.menu = None;
                    self.blocks[i]
                        .markdown
                        .replace_range(range.start..end, &task_leaf);
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.active = Some(id);
                    self.pending_focus = Some(id);
                    self.pending_leaf = Some(leaf_index);
                    if let Some(editor) = self
                        .views
                        .get(&id)
                        .and_then(|view| view.inline.get(leaf_index))
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                self.slash_index = 0;
                self.slash = (self.blocks[i].markdown.starts_with('/')
                    && !self.blocks[i].markdown.contains('\n'))
                .then_some(id);
                if let Some(view) = self.views.get(&id)
                    && let Some(editor) = view.inline.get(leaf_index)
                {
                    editor.update(cx, |editor, cx| {
                        editor.set_command_mode(self.slash == Some(id), cx)
                    });
                }
                self.changed(cx);
            }
            CodeCardEvent::Split { before, after } => {
                let Some(i) = self.index(id) else { return };
                let is_paragraph_view = self.views.get(&id).is_some_and(|v| {
                    v.block_kind == DocumentBlockKind::Paragraph && v.inline.len() == 1
                });
                let (prefix, suffix) = if is_paragraph_view && leaf_index == 0 {
                    (String::new(), String::new())
                } else {
                    match block_leaves(&self.blocks[i].markdown).get(leaf_index) {
                        Some(leaf) => (
                            self.blocks[i].markdown[..leaf.range.start].to_owned(),
                            self.blocks[i].markdown[leaf.range.end..].to_owned(),
                        ),
                        None => (String::new(), String::new()),
                    }
                };
                self.source_event(
                    id,
                    &CodeCardEvent::Split {
                        before: format!("{prefix}{before}"),
                        after: format!("{after}{suffix}"),
                    },
                    cx,
                );
            }
            CodeCardEvent::MergePrevious => {
                let list = self.index(id).is_some_and(|i| {
                    self.blocks[i].kind() == DocumentBlockKind::List && self.source_mode != Some(id)
                });
                if !list || !self.join_list_item(id, leaf_index, cx) {
                    self.source_event(id, event, cx);
                }
            }
            _ => self.source_event(id, event, cx),
        }
    }
    pub(super) fn cell_changed(
        &mut self,
        id: u64,
        row: usize,
        col: usize,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.clear_selection(cx);
        let Some(i) = self.index(id) else { return };
        let mut table = md::table(&self.blocks[i].markdown);
        let Some(cell) = table.cells.get_mut(row).and_then(|r| r.get_mut(col)) else {
            return;
        };
        if cell == value {
            return;
        }
        *cell = value.to_owned();
        if self.edit_group != Some(id) {
            self.remember();
            self.edit_group = Some(id);
        }
        self.blocks[i].markdown = table.markdown();
        self.changed(cx);
    }
    pub(super) fn table_action(&mut self, id: u64, action: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        let mut table = md::table(&self.blocks[i].markdown);
        self.remember();
        match action {
            "row" => table.cells.push(vec![String::new(); table.alignment.len()]),
            "column" => {
                table.alignment.push(Alignment::None);
                for row in &mut table.cells {
                    row.push(String::new());
                }
            }
            "remove-row" => {
                if table.cells.len() > 1 {
                    table.cells.pop();
                }
            }
            "remove-column" => {
                if table.alignment.len() > 1 {
                    table.alignment.pop();
                    for row in &mut table.cells {
                        row.pop();
                    }
                }
            }
            _ => {}
        }
        self.blocks[i].markdown = table.markdown();
        self.views.remove(&id);
        self.ensure_views(cx);
        self.changed(cx);
    }
}
