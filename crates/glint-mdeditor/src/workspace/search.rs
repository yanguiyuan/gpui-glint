use super::*;

impl MarkdownWorkspace {
    pub(super) fn active_doc_query(&self, cx: &gpui::App) -> String {
        if self.doc_search_open {
            self.doc_search.read(cx).value().to_owned()
        } else {
            self.search_query.clone()
        }
    }

    pub(super) fn sync_doc_search(&mut self, reveal_first: bool, cx: &mut Context<Self>) {
        let query = self.active_doc_query(cx);
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            self.doc_search_match = None;
            return;
        };
        let editor = doc.editor.clone();
        let source = doc.source.clone();
        let split_preview = doc.split_preview.clone();
        let mode = doc.mode;
        editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
        source.update(cx, |source, cx| source.set_search_query(query.clone(), cx));
        if let Some(preview) = split_preview {
            preview.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
        }
        if query.is_empty() {
            self.doc_search_match = None;
        } else if mode != EditorMode::Visual {
            self.doc_search_match = source.update(cx, |source, cx| {
                let count = source.search_match_count();
                if count == 0 {
                    None
                } else if reveal_first {
                    source.reveal_search_match(0, cx).then_some((0, count))
                } else {
                    Some((0, count))
                }
            });
        } else {
            self.doc_search_match = editor.update(cx, |editor, cx| {
                let count = editor.search_match_count();
                if count == 0 {
                    None
                } else if reveal_first {
                    editor.reveal_search_match(0, cx).then_some((0, count))
                } else {
                    Some((0, count))
                }
            });
        }
        cx.notify();
    }

    pub(super) fn step_doc_search(&mut self, previous: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let Some((current, count)) = self.doc_search_match else {
            return;
        };
        if count == 0 {
            return;
        }
        let next = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        if doc.mode != EditorMode::Visual {
            doc.source
                .update(cx, |source, cx| source.reveal_search_match(next, cx));
        } else {
            doc.editor
                .update(cx, |editor, cx| editor.reveal_search_match(next, cx));
        }
        self.doc_search_match = Some((next, count));
        cx.notify();
    }

    pub(super) fn open_doc_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.is_none() {
            return;
        }
        self.doc_search_open = true;
        let focus = self.doc_search.focus_handle(cx);
        window.focus(&focus, cx);
        self.sync_doc_search(true, cx);
    }

    pub(super) fn close_doc_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.doc_search_open = false;
        self.doc_search_match = None;
        self.sync_doc_search(false, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn refresh_search(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        self.search_matches.clear();
        let query = self.search_query.to_lowercase();
        if query.is_empty() {
            return;
        }
        let paths = self.recent.clone();
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let matches = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .filter(|path| {
                            storage::title(path).to_lowercase().contains(&query)
                                || fs::read_to_string(path)
                                    .is_ok_and(|s| s.to_lowercase().contains(&query))
                        })
                        .collect::<HashSet<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.search_matches = matches;
                cx.notify();
            });
        }));
    }
}
