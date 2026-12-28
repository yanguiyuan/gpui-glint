use super::*;

impl MarkdownWorkspace {
    pub(super) fn apply_disk_change(
        &mut self,
        doc_id: u64,
        mtime: SystemTime,
        disk_content: String,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.documents.iter().position(|d| d.id == doc_id) else {
            return;
        };
        let path = self.documents[index].path.clone();
        self.modified.insert(path.clone(), mtime);
        if self.documents[index].markdown == disk_content {
            return;
        }
        let is_clean = self.documents[index].autosave.is_none()
            && self.documents[index]
                .persistence
                .is_clean(&self.documents[index].markdown);
        if !is_clean {
            if !self.documents[index].disk_conflict {
                self.documents[index].disk_conflict = true;
                self.notice = "磁盘文件已更新，请重新加载".into();
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("磁盘文件已更新")
                            .kind(ToastKind::Warning)
                            .description("当前有未保存改动，可点击顶部「重新加载」同步磁盘版本"),
                        cx,
                    );
                });
                cx.notify();
            }
            return;
        }
        let (line_count, char_count) = markdown_stats(&disk_content);
        let doc = &mut self.documents[index];
        let mode = doc.mode;
        let saved_ratio = match mode {
            EditorMode::Visual => doc.editor.read(cx).scroll_ratio_y(),
            EditorMode::Source | EditorMode::Split => doc.source.read(cx).scroll_ratio_y(),
        };
        doc.persistence = Arc::new(storage::SaveSession::new(disk_content.clone()));
        doc.markdown = disk_content.clone();
        doc.line_count = line_count;
        doc.char_count = char_count;
        doc.disk_conflict = false;
        let editor = doc.editor.clone();
        let source = doc.source.clone();
        let split_preview = doc.split_preview.clone();
        editor.update(cx, |ed, cx| {
            ed.set_markdown(&disk_content, cx);
            if mode == EditorMode::Visual {
                ed.set_scroll_ratio_y(saved_ratio, cx);
            }
        });
        if mode != EditorMode::Visual {
            source.update(cx, |src, cx| {
                src.sync_content(disk_content.clone(), cx);
                src.set_scroll_ratio_y(saved_ratio, cx);
            });
        }
        if let Some(preview) = split_preview {
            preview.update(cx, |ed, cx| {
                ed.sync_preview_markdown(&disk_content, cx);
                if mode == EditorMode::Split {
                    ed.set_scroll_ratio_y(saved_ratio, cx);
                }
            });
        }
        self.notice = "已自动同步磁盘变更".into();
        cx.notify();
    }

    pub(super) fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(doc) = self.documents.iter().find(|d| d.path == path) {
            self.active = Some(doc.id);
            self.pending_reveal_tab.set(Some(doc.id));
        } else {
            let markdown = match fs::read_to_string(&path) {
                Ok(source) => source,
                Err(error) => {
                    self.notice = format!("打开失败：{error}");
                    cx.notify();
                    return;
                }
            };
            let (saved, markdown) = match storage::read_recovery(&path) {
                Ok(Some((saved, source))) if source != markdown => {
                    self.notice = "已恢复未保存改动。可尝试保存，或导出到其他位置".into();
                    (saved, source)
                }
                Ok(_) => (markdown.clone(), markdown),
                Err(error) => {
                    self.notice = format!("读取恢复记录失败：{error}");
                    (markdown.clone(), markdown)
                }
            };
            let id = self.next_id;
            self.next_id += 1;
            let title_editable = path.starts_with(&self.root);
            let editor = cx.new(|cx| {
                DocumentEditor::new(cx, &markdown)
                    .theme(self.theme)
                    .status_bar_visible(false)
                    .rounded_corners(false)
                    .toc_collapsed(true)
                    .toc_style(self.toc_style)
                    .content_width(self.content_width)
                    .title_editable(title_editable)
                    .title(storage::title(&path), cx)
            });
            let source = cx.new(|cx| {
                CodeCard::new(cx, "markdown", "")
                    .show_header(false)
                    .viewport()
                    .theme(self.theme)
            });
            let query = self.search.read(cx).value().trim().to_owned();
            let send_enabled = self.send_to_agent.is_some();
            editor.update(cx, |editor, cx| {
                editor.set_search_query(query.clone(), cx);
                editor.set_send_to_agent_enabled(send_enabled, cx);
            });
            source.update(cx, |source, cx| source.set_search_query(query, cx));
            let visual_subscription =
                cx.subscribe(&editor, move |this, _, event, cx| match event {
                    DocumentEvent::Changed(content) => this.changed(id, content.to_string(), cx),
                    DocumentEvent::TitleChanged(title) => {
                        let title = title.to_string();
                        let timer = cx
                            .background_executor()
                            .timer(std::time::Duration::from_millis(500));
                        let task = cx.spawn(async move |this, cx| {
                            timer.await;
                            let _ = this.update(cx, |this, cx| this.rename_title(id, &title, cx));
                        });
                        if let Some(doc) = this.documents.iter_mut().find(|doc| doc.id == id) {
                            doc.title_rename = Some(task);
                        }
                    }
                    DocumentEvent::Mermaid(event) => {
                        let toast = match event {
                            gpui_glint::components::MermaidEvent::SourceCopied(_) => {
                                Toast::new("已复制源码").kind(ToastKind::Success)
                            }
                            gpui_glint::components::MermaidEvent::PngExported(path) => {
                                Toast::new("已导出 PNG")
                                    .kind(ToastKind::Success)
                                    .description(path.display().to_string())
                            }
                            gpui_glint::components::MermaidEvent::ExportFailed(error) => {
                                Toast::new("导出失败")
                                    .kind(ToastKind::Error)
                                    .description(error.clone())
                            }
                        };
                        this.toasts.update(cx, |host, cx| {
                            host.push(toast, cx);
                        });
                    }
                    DocumentEvent::LinkActivated(url) => {
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                        }
                    }
                    DocumentEvent::ContentWidthChanged(width) => {
                        this.set_host_content_width(*width, cx);
                    }
                    DocumentEvent::TocStyleChanged(style) => {
                        this.set_host_toc_style(*style, cx);
                    }
                    DocumentEvent::SyncScrollToggled(enabled) => {
                        this.set_split_sync_scroll(*enabled, cx);
                    }
                    DocumentEvent::SectionCopied(title) => {
                        this.notice = format!("已复制本节：{title}");
                        this.toasts.update(cx, |host, cx| {
                            host.push(
                                Toast::new("已复制本节 Markdown")
                                    .kind(ToastKind::Success)
                                    .description(title.clone()),
                                cx,
                            );
                        });
                        cx.notify();
                    }
                    DocumentEvent::SendToAgent { title, content } => {
                        this.pending_agent_send = Some((title.to_string(), content.to_string()));
                        cx.notify();
                    }
                });
            let source_subscription = cx.subscribe(&source, move |this, _, event, cx| match event {
                CodeCardEvent::Changed(content) => {
                    this.changed(id, content.to_string(), cx);
                }
                CodeCardEvent::SyncScrollToggled(enabled) => {
                    this.set_split_sync_scroll(*enabled, cx);
                }
                _ => {}
            });
            let source_observer = cx.observe(&source, move |this, _, cx| {
                this.sync_split_scroll(id, true, cx);
            });
            let (line_count, char_count) = markdown_stats(&markdown);
            self.documents.push(OpenDoc {
                id,
                path: path.clone(),
                persistence: Arc::new(storage::SaveSession::new(saved)),
                autosave: None,
                preview_sync: None,
                markdown,
                line_count,
                char_count,
                editor,
                source,
                split_preview: None,
                mode: EditorMode::Visual,
                disk_conflict: false,
                _subscriptions: vec![visual_subscription, source_subscription, source_observer],
                title_rename: None,
            });
            self.refresh_modified(&path);
            self.touch_recent(path);
            self.active = Some(id);
            self.pending_reveal_tab.set(Some(id));
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    /// Opens a markdown file from anywhere on disk (the CLI path argument).
    /// Files outside the library stay outside it: they open in place and are
    /// not listed in the sidebar.
    pub(super) fn open_external(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // Keep the user's spelling of the path for display; resolve only to
        // verify the file exists.
        let exists = path
            .canonicalize()
            .map(|resolved| resolved.is_file())
            .unwrap_or(false);
        if !exists {
            self.notice = format!("无法打开 {}：文件不存在", path.display());
            cx.notify();
            return;
        }
        self.open_path(path, cx);
    }

    pub(super) fn changed(&mut self, id: u64, content: String, cx: &mut Context<Self>) {
        self.apply_document_change(id, content, true, false, cx);
    }

    pub(super) fn changed_from_split_preview(&mut self, id: u64, content: String, cx: &mut Context<Self>) {
        self.apply_document_change(id, content, false, true, cx);
    }

    pub(super) fn apply_document_change(
        &mut self,
        id: u64,
        content: String,
        sync_split_preview: bool,
        sync_source: bool,
        cx: &mut Context<Self>,
    ) {
        let mut live_preview = None;
        let mut live_source = None;
        let debounce_preview = content.len() >= 4096;
        let (line_count, char_count) = markdown_stats(&content);
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            if doc.markdown == content {
                return;
            }
            doc.markdown = content.clone();
            doc.line_count = line_count;
            doc.char_count = char_count;
            if sync_source {
                doc.preview_sync = None;
                live_source = Some(doc.source.clone());
            } else if sync_split_preview && doc.mode == EditorMode::Split {
                if debounce_preview {
                    doc.preview_sync = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(120))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(doc) = this.documents.iter().find(|d| d.id == id)
                                && doc.mode == EditorMode::Split
                                && let Some(preview) = &doc.split_preview
                            {
                                let markdown = doc.markdown.clone();
                                preview.update(cx, |editor, cx| {
                                    editor.sync_preview_markdown(&markdown, cx);
                                });
                            }
                        });
                    }));
                } else {
                    doc.preview_sync = None;
                    live_preview = doc.split_preview.clone();
                }
            }
            let revision = doc.persistence.advance();
            let persistence = doc.persistence.clone();
            let path = doc.path.clone();
            doc.autosave = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                let Ok(Some(source)) = this.update(cx, |this, _| {
                    this.documents
                        .iter()
                        .find(|doc| doc.id == id)
                        .map(|doc| doc.markdown.clone())
                }) else {
                    return;
                };
                let saved_path = path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { persistence.save(&path, &source, revision) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(true) => {
                            this.refresh_modified(&saved_path);
                            if let Some(doc) = this.documents.iter_mut().find(|d| d.id == id) {
                                doc.disk_conflict = false;
                            }
                            this.notice = "已保存到本机".into();
                        }
                        Ok(false) => return,
                        Err(error) => {
                            if let Some(doc) = this.documents.iter_mut().find(|d| d.id == id) {
                                doc.disk_conflict = true;
                            }
                            this.notice = format!("保存失败，改动仍在当前标签中：{error}")
                        }
                    }
                    cx.notify();
                });
            }));
        }
        if let Some(source) = live_source {
            source.update(cx, |editor, cx| editor.sync_content(content.clone(), cx));
        }
        if let Some(preview) = live_preview {
            preview.update(cx, |editor, cx| editor.sync_preview_markdown(&content, cx));
        }
        cx.notify();
    }

    // Explicit save/close/quit must flush the latest snapshot before proceeding.
    pub(super) fn save(&mut self, id: u64) -> bool {
        let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) else {
            return true;
        };
        doc.autosave = None;
        let revision = doc.persistence.advance();
        let path = doc.path.clone();
        match doc.persistence.save(&doc.path, &doc.markdown, revision) {
            Ok(_) => {
                doc.disk_conflict = false;
                self.refresh_modified(&path);
                self.notice = "已保存到本机".into();
                true
            }
            Err(error) => {
                doc.disk_conflict = true;
                self.notice = format!("保存失败，改动仍在当前标签中：{error}");
                false
            }
        }
    }

    pub(super) fn create_document(&mut self, cx: &mut Context<Self>) {
        match storage::create(&self.root, "未命名文档", "") {
            Ok(path) => {
                self.open_path(path, cx);
            }
            Err(error) => {
                self.notice = format!("新建失败：{error}");
                cx.notify();
            }
        }
    }

    pub(super) fn delete_document(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !path.starts_with(&self.root) {
            self.remove_from_recent(path, cx);
            return;
        }
        if let Err(error) = storage::delete(path) {
            let message = format!("删除失败：{error}");
            self.notice = message.clone();
            self.toasts.update(cx, |host, cx| {
                host.push(
                    Toast::new("删除失败")
                        .kind(ToastKind::Error)
                        .description(error.to_string()),
                    cx,
                );
            });
            cx.notify();
            return;
        }
        if let Some(index) = self.documents.iter().position(|d| d.path == path) {
            let removed = self.documents.remove(index);
            if self.active == Some(removed.id) {
                self.active = self
                    .documents
                    .get(index.min(self.documents.len().saturating_sub(1)))
                    .map(|d| d.id);
            }
        }
        self.recent.retain(|p| p != path);
        self.pinned.retain(|p| p != path);
        self.modified.remove(path);
        self.refresh_search(cx);
        self.persist_session_async(cx);
        self.notice = "已删除文档".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已删除文档").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    pub(super) fn remove_from_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(id) = self.documents.iter().find(|d| d.path == path).map(|d| d.id) {
            self.close_document(id, cx);
        }
        self.recent.retain(|p| p != path);
        self.pinned.retain(|p| p != path);
        self.modified.remove(path);
        self.refresh_search(cx);
        self.persist_session_async(cx);
        self.notice = "已从最近列表移除".into();
        cx.notify();
    }

    pub(super) fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(index) = self.pinned.iter().position(|p| p == path) {
            self.pinned.remove(index);
            self.notice = "已取消置顶".into();
        } else {
            self.pinned.insert(0, path.to_path_buf());
            self.notice = "已置顶文档".into();
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    pub(super) fn reload_document(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == id) else {
            return;
        };
        let path = self.documents[index].path.clone();
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) => {
                self.notice = format!("重新加载失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("重新加载失败")
                            .kind(ToastKind::Error)
                            .description(error.to_string()),
                        cx,
                    );
                });
                cx.notify();
                return;
            }
        };
        storage::clear_recovery(&path);
        let (line_count, char_count) = markdown_stats(&source);
        let doc = &mut self.documents[index];
        doc.autosave = None;
        doc.preview_sync = None;
        doc.persistence = Arc::new(storage::SaveSession::new(source.clone()));
        doc.markdown = source.clone();
        doc.line_count = line_count;
        doc.char_count = char_count;
        doc.disk_conflict = false;
        doc.editor
            .update(cx, |editor, cx| editor.set_markdown(&source, cx));
        doc.source
            .update(cx, |card, cx| card.sync_content(source.clone(), cx));
        if let Some(preview) = &doc.split_preview {
            preview.update(cx, |editor, cx| editor.sync_preview_markdown(&source, cx));
        }
        self.refresh_modified(&path);
        self.refresh_search(cx);
        self.notice = "已从磁盘重新加载".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已从磁盘重新加载").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    pub(super) fn focus_active_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active)
            && doc.mode == EditorMode::Visual
        {
            doc.editor
                .update(cx, |editor, cx| editor.focus_title(window, cx));
        }
    }

    pub(super) fn refresh_modified(&mut self, path: &Path) {
        match fs::metadata(path).and_then(|meta| meta.modified()) {
            Ok(time) => {
                self.modified.insert(path.to_path_buf(), time);
            }
            Err(_) => {
                self.modified.remove(path);
            }
        }
    }

    pub(super) fn document_markdown(&self, path: &Path) -> Result<String, String> {
        if let Some(doc) = self.documents.iter().find(|d| d.path == path) {
            return Ok(doc.markdown.clone());
        }
        fs::read_to_string(path).map_err(|error| error.to_string())
    }

    pub(super) fn copy_document_markdown(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.document_markdown(path) {
            Ok(content) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(content));
                self.notice = "已复制 Markdown".into();
                self.toasts.update(cx, |host, cx| {
                    host.push(Toast::new("已复制 Markdown").kind(ToastKind::Success), cx);
                });
            }
            Err(error) => {
                self.notice = format!("复制失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("复制失败")
                            .kind(ToastKind::Error)
                            .description(error),
                        cx,
                    );
                });
            }
        }
        cx.notify();
    }

    pub(super) fn copy_document_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            path.to_string_lossy().into_owned(),
        ));
        self.notice = "已复制路径".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已复制路径").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    pub(super) fn send_path_to_agent(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handler) = self.send_to_agent.clone() else {
            return;
        };
        match self.document_markdown(path) {
            Ok(content) => {
                let title = storage::title(path);
                window.defer(cx, move |window, cx| handler(title, content, window, cx));
            }
            Err(error) => {
                self.notice = format!("读取文档失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("读取文档失败")
                            .kind(ToastKind::Error)
                            .description(error),
                        cx,
                    );
                });
                cx.notify();
            }
        }
    }

    pub(super) fn rename_document_at(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path(path, cx);
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            doc.mode = EditorMode::Visual;
            doc.editor
                .update(cx, |editor, cx| editor.focus_title(window, cx));
        }
        cx.notify();
    }

    pub(super) fn rename_title(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        if !self.save(id) {
            cx.notify();
            return;
        }
        let mut renamed_paths = None;
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            if !doc.path.starts_with(&self.root) {
                return;
            }
            match storage::rename(&doc.path, name) {
                Ok(path) => {
                    let old_path = doc.path.clone();
                    if let Some(recent) = self.recent.iter_mut().find(|recent| **recent == doc.path)
                    {
                        *recent = path.clone();
                    }
                    if let Some(pinned) = self.pinned.iter_mut().find(|pinned| **pinned == doc.path)
                    {
                        *pinned = path.clone();
                    }
                    doc.path = path.clone();
                    doc.editor.update(cx, |editor, cx| {
                        editor.set_title(storage::title(&doc.path), cx)
                    });
                    renamed_paths = Some((old_path, path));
                    self.notice = "文档已重命名".into();
                }
                Err(error) => {
                    self.notice = format!("重命名失败：{error}");
                    doc.editor.update(cx, |editor, cx| {
                        editor.set_title(storage::title(&doc.path), cx)
                    });
                    self.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("重命名失败")
                                .kind(ToastKind::Error)
                                .description(error.to_string()),
                            cx,
                        );
                    });
                }
            }
        }
        if let Some((old_path, new_path)) = renamed_paths {
            self.modified.remove(&old_path);
            self.refresh_modified(&new_path);
        }
        self.refresh_search(cx);
        self.persist_session();
        cx.notify();
    }
}
