use super::*;

impl DocumentEditor {
    pub(super) fn load(&mut self, source: &str) {
        self.blocks = md::split(source)
            .into_iter()
            .map(|markdown| {
                let id = self.next_id;
                self.next_id += 1;
                DocumentBlock { id, markdown }
            })
            .collect();
    }
    pub(super) fn remember(&mut self) {
        self.history.push(self.blocks.clone());
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        self.future.clear();
        self.edit_group = None;
    }
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(DocumentEvent::Changed(self.markdown().into()));
        cx.notify();
    }
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.history.pop() {
            self.future
                .push(std::mem::replace(&mut self.blocks, previous));
            self.restore(cx);
        }
    }
    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.blocks, next));
            self.restore(cx);
        }
    }
    pub(super) fn restore(&mut self, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.views.clear();
        self.active = None;
        self.source_mode = None;
        self.menu = None;
        self.slash = None;
        self.edit_group = None;
        self.pending_focus = None;
        self.pending_leaf = None;
        self.focus_root = true;
        self.ensure_views(cx);
        self.changed(cx);
    }
    pub(super) fn index(&self, id: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }
    /// Commit the active block and dismiss editing controls.
    pub fn finish_editing(&mut self, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.close_commands(cx);
        let mut blocks = Vec::new();
        let mut normalized = false;
        for block in self.blocks.clone() {
            let pieces = md::split(&block.markdown);
            normalized |= pieces.len() > 1;
            for (index, markdown) in pieces.into_iter().enumerate() {
                let id = if index == 0 {
                    block.id
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    id
                };
                blocks.push(DocumentBlock { id, markdown });
            }
        }
        if normalized {
            self.remember();
            self.blocks = blocks;
            self.changed(cx);
        }
        self.active = None;
        self.menu = None;
        self.source_mode = None;
        self.edit_group = None;
        self.shared_caret.borrow_mut().reset();
        self.views.clear();
        self.focus_root = true;
        cx.notify();
    }
    pub(super) fn close_commands(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.slash.take()
            && let Some(view) = self.views.get(&id)
        {
            view.source
                .update(cx, |editor, cx| editor.set_command_mode(false, cx));
            for editor in &view.inline {
                editor.update(cx, |editor, cx| editor.set_command_mode(false, cx));
            }
        }
    }
    pub(super) fn activate(&mut self, id: u64, cx: &mut Context<Self>) {
        self.close_commands(cx);
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = None;
        self.menu = None;
        self.edit_group = None;
        cx.notify();
    }
    pub(super) fn source_changed(&mut self, id: u64, value: &str, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        let Some(i) = self.index(id) else { return };
        let old = &self.blocks[i].markdown;
        let next =
            if self.blocks[i].kind() == DocumentBlockKind::Code && self.source_mode != Some(id) {
                let (lang, _) = md::code(old);
                md::fence(&lang, value)
            } else {
                value.to_owned()
            };
        if *old == next {
            return;
        }
        if self.edit_group != Some(id) {
            self.remember();
            self.edit_group = Some(id);
        }
        self.blocks[i].markdown = next;
        let slash = value.starts_with('/')
            && !value.contains('\n')
            && self.blocks[i].kind() != DocumentBlockKind::Code;
        self.slash = slash.then_some(id);
        self.slash_index = 0;
        if let Some(view) = self.views.get(&id) {
            view.source
                .update(cx, |e, cx| e.set_command_mode(slash, cx));
        }
        self.changed(cx);
    }
    pub(super) fn source_language_changed(&mut self, id: u64, language: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        if self.blocks[i].kind() != DocumentBlockKind::Code || self.source_mode == Some(id) {
            return;
        }
        let (old_lang, body) = md::code(&self.blocks[i].markdown);
        if old_lang == language {
            return;
        }
        self.remember();
        self.edit_group = None;
        self.blocks[i].markdown = md::fence(language, &body);
        self.changed(cx);
    }
    pub(super) fn source_event(&mut self, id: u64, event: &CodeCardEvent, cx: &mut Context<Self>) {
        match event {
            CodeCardEvent::QuoteRequested
            | CodeCardEvent::CustomActionRequested(_)
            | CodeCardEvent::HistoryRequested
            | CodeCardEvent::FormatRequested
            | CodeCardEvent::SyncScrollToggled(_) => {}
            CodeCardEvent::LinkActivated(url) => {
                if self.preview && self.preview_links {
                    cx.emit(DocumentEvent::LinkActivated(url.clone()));
                }
            }
            CodeCardEvent::SelectionStarted {
                editor,
                offset,
                extend,
            } => {
                self.start_selection(*editor, *offset, *extend, cx);
            }
            CodeCardEvent::Focused => {
                if self.active != Some(id) {
                    self.close_commands(cx);
                    self.edit_group = None;
                }
                self.active = Some(id);
                cx.notify();
            }
            CodeCardEvent::FormatApplied => self.edit_group = None,
            CodeCardEvent::Changed(value) => self.source_changed(id, value, cx),
            CodeCardEvent::LanguageChanged(language) => {
                self.source_language_changed(id, language, cx)
            }
            CodeCardEvent::ContinueAfter => self.insert_after(id, "", cx),
            CodeCardEvent::UndoRequested => self.undo(cx),
            CodeCardEvent::RedoRequested => self.redo(cx),
            CodeCardEvent::Split { before, after } => {
                if let Some(i) = self.index(id) {
                    let is_paragraph_edit = self.source_mode != Some(id)
                        && (self.blocks[i].kind() == DocumentBlockKind::Paragraph
                            || self
                                .views
                                .get(&id)
                                .is_some_and(|v| v.block_kind == DocumentBlockKind::Paragraph));
                    if is_paragraph_edit
                        && let Some(shortcut) = match_enter_markdown_shortcut(before, after)
                    {
                        self.apply_markdown_shortcut(id, i, shortcut, cx);
                    } else if self.blocks[i].kind() == DocumentBlockKind::List
                        && self.source_mode != Some(id)
                        && let Some((markdown, leaf)) = continue_list_item(&before, &after)
                    {
                        self.remember();
                        self.blocks[i].markdown = markdown;
                        self.views.remove(&id);
                        self.ensure_views(cx);
                        self.active = Some(id);
                        self.pending_focus = Some(id);
                        self.pending_leaf = Some(leaf);
                        if let Some(editor) =
                            self.views.get(&id).and_then(|view| view.inline.get(leaf))
                        {
                            editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                        }
                        self.changed(cx);
                    } else {
                        self.remember();
                        self.blocks[i].markdown = before.clone();
                        self.views.remove(&id);
                        self.insert_at(i + 1, after.clone(), cx);
                    }
                }
            }
            CodeCardEvent::MergePrevious => self.merge_previous(id, cx),
            CodeCardEvent::CommandKey(key) => {
                if key.as_ref() == "escape" {
                    self.close_commands(cx);
                    self.menu = None;
                    self.active = None;
                    self.focus_root = true;
                    cx.notify();
                    return;
                }
                let commands = self.commands();
                if commands.is_empty() {
                    return;
                }
                match key.as_ref() {
                    "up" => self.slash_index = self.slash_index.saturating_sub(1),
                    "down" => self.slash_index = (self.slash_index + 1).min(commands.len() - 1),
                    "enter" => {
                        if let Some(id) = self.slash {
                            self.convert(
                                id,
                                commands[self.slash_index.min(commands.len() - 1)],
                                cx,
                            );
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }
            CodeCardEvent::LineAnnotationClicked { .. } => {}
        }
    }
    pub(super) fn apply_markdown_shortcut(
        &mut self,
        id: u64,
        i: usize,
        shortcut: MarkdownShortcut,
        cx: &mut Context<Self>,
    ) {
        self.remember();
        self.edit_group = None;
        self.slash = None;
        self.menu = None;
        match shortcut {
            MarkdownShortcut::Convert {
                markdown,
                focus_leaf,
                cursor,
            } => {
                self.blocks[i].markdown = markdown;
                self.views.remove(&id);
                self.ensure_views(cx);
                self.active = Some(id);
                self.pending_focus = Some(id);
                self.pending_leaf = focus_leaf;
                if let Some(pos) = cursor
                    && let Some(view) = self.views.get(&id)
                {
                    let editor = if view.mode.1 {
                        focus_leaf.and_then(|cell| view.cell_editors.get(cell))
                    } else {
                        focus_leaf
                            .and_then(|leaf| view.inline.get(leaf))
                            .or_else(|| view.inline.first())
                            .or(Some(&view.source))
                    };
                    if let Some(editor) = editor {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(pos, cx));
                    }
                }
                self.changed(cx);
            }
            MarkdownShortcut::ConvertAndInsertAfter {
                markdown,
                next_markdown,
            } => {
                self.blocks[i].markdown = markdown;
                self.views.remove(&id);
                self.insert_at(i + 1, next_markdown, cx);
            }
        }
    }
    pub(super) fn insert_at(&mut self, index: usize, markdown: String, cx: &mut Context<Self>) {
        let id = self.next_id;
        self.next_id += 1;
        self.blocks
            .insert(index.min(self.blocks.len()), DocumentBlock { id, markdown });
        self.slash = None;
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = None;
        self.ensure_views(cx);
        self.changed(cx);
    }
    pub(super) fn insert_after(&mut self, id: u64, markdown: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            self.insert_at(i + 1, markdown.to_owned(), cx);
        }
    }
    pub(super) fn merge_previous(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            if self.source_mode != Some(id) {
                if matches!(self.blocks[i].kind(), DocumentBlockKind::Heading(_))
                    && let Some(unwrapped) = unwrap_heading_markdown(&self.blocks[i].markdown)
                {
                    self.remember();
                    self.edit_group = None;
                    self.blocks[i].markdown = unwrapped;
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.activate(id, cx);
                    if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.first())
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                if self.blocks[i].kind() == DocumentBlockKind::Quote
                    && self.blocks[i].markdown.trim() == ">"
                {
                    self.remember();
                    self.edit_group = None;
                    self.blocks[i].markdown.clear();
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.activate(id, cx);
                    self.changed(cx);
                    return;
                }
            }
            if i == 0 {
                return;
            }
            if matches!(
                self.blocks[i - 1].kind(),
                DocumentBlockKind::Code | DocumentBlockKind::Table
            ) {
                return;
            }
            self.remember();
            let b = self.blocks.remove(i);
            let previous = self.blocks[i - 1].id;
            self.blocks[i - 1].markdown.push_str(&b.markdown);
            self.views.remove(&id);
            self.views.remove(&previous);
            self.ensure_views(cx);
            self.activate(previous, cx);
            self.changed(cx);
        }
    }
    pub(super) fn convert(&mut self, id: u64, command: Command, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            let source = self.blocks[i].markdown.trim();
            let plain = if source.starts_with('/') {
                ""
            } else {
                source
                    .trim_start_matches('#')
                    .trim_start_matches('>')
                    .trim()
            };
            self.blocks[i].markdown = match command {
                Command::Paragraph => plain.to_owned(),
                Command::H1 => format!("# {}", if plain.is_empty() { "标题" } else { plain }),
                Command::H2 => format!("## {}", if plain.is_empty() { "标题" } else { plain }),
                Command::H3 => format!("### {}", if plain.is_empty() { "标题" } else { plain }),
                Command::Quote => format!(
                    "> {}",
                    if plain.is_empty() {
                        "引用内容"
                    } else {
                        plain
                    }
                ),
                _ => command.sample().to_owned(),
            };
            self.views.remove(&id);
            self.source_mode = None;
            self.slash = None;
            self.menu = None;
            self.block_menu_submenu = None;
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
        }
    }

    pub(super) fn convert_heading_level(&mut self, id: u64, level: u8, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            let source = self.blocks[i].markdown.trim();
            let plain = if source.starts_with('/') {
                ""
            } else {
                source
                    .trim_start_matches('#')
                    .trim_start_matches('>')
                    .trim()
            };
            self.blocks[i].markdown = if level == 0 {
                plain.to_owned()
            } else {
                let hashes = "#".repeat(level.clamp(1, 6) as usize);
                format!("{hashes} {}", if plain.is_empty() { "标题" } else { plain })
            };
            self.views.remove(&id);
            self.source_mode = None;
            self.slash = None;
            self.menu = None;
            self.block_menu_submenu = None;
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
        }
    }

    pub(super) fn insert_block_command(&mut self, after_id: u64, command: Command, cx: &mut Context<Self>) {
        let sample = match command {
            Command::Paragraph => "",
            _ => command.sample(),
        };
        self.menu = None;
        self.block_menu_submenu = None;
        self.insert_after(after_id, sample, cx);
    }
    pub fn move_block(&mut self, id: u64, before: Option<u64>, cx: &mut Context<Self>) {
        let Some(from) = self.index(id) else { return };
        let target = before
            .and_then(|id| self.index(id))
            .unwrap_or(self.blocks.len());
        if target == from || target == from + 1 {
            return;
        }
        self.remember();
        let block = self.blocks.remove(from);
        self.blocks
            .insert(if from < target { target - 1 } else { target }, block);
        self.menu = None;
        self.focus_root = true;
        self.changed(cx);
    }
    pub(super) fn block_action(&mut self, id: u64, action: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        match action {
            "edit" => self.activate(id, cx),
            "source" => {
                self.source_mode = Some(id);
                self.views.remove(&id);
                self.ensure_views(cx);
                self.activate(id, cx);
            }
            "copy" => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.blocks[i].markdown.clone()))
            }
            "duplicate" => {
                let source = self.blocks[i].markdown.clone();
                self.insert_after(id, &source, cx);
            }
            "delete" => {
                self.remember();
                self.blocks.remove(i);
                self.views.remove(&id);
                if self.blocks.is_empty() {
                    self.insert_at(0, String::new(), cx);
                }
                self.active = None;
                self.changed(cx);
            }
            "up" => {
                if i > 0 {
                    self.move_block(id, Some(self.blocks[i - 1].id), cx);
                }
            }
            "down" => {
                if i + 1 < self.blocks.len() {
                    self.move_block(id, self.blocks.get(i + 2).map(|b| b.id), cx);
                }
            }
            _ => {}
        }
        self.menu = None;
        cx.notify();
    }
    pub(super) fn commands(&self) -> Vec<Command> {
        let query = self
            .slash
            .and_then(|id| self.index(id))
            .map(|i| {
                self.blocks[i]
                    .markdown
                    .trim_start_matches('/')
                    .to_lowercase()
            })
            .unwrap_or_default();
        Command::ALL
            .iter()
            .copied()
            .filter(|c| c.label().contains(&query) || c.keyword().contains(&query))
            .collect()
    }
}
