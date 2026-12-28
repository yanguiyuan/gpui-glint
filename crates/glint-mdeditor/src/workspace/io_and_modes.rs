use super::*;

impl MarkdownWorkspace {
    pub(super) fn open_local_documents(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("打开本地 Markdown 文件（原地编辑）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            if !path.extension().is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("md")
                                    || ext.eq_ignore_ascii_case("markdown")
                            }) {
                                this.notice = "请选择 .md 或 .markdown 格式的文档".into();
                                continue;
                            }
                            this.open_external(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("打开文件选择器失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_documents(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("导入 Markdown 文档（保留原文件）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            if !path.extension().is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("md")
                                    || ext.eq_ignore_ascii_case("markdown")
                            }) {
                                this.notice = "请选择 .md 或 .markdown 格式的文档".into();
                                continue;
                            }
                            let result = fs::read_to_string(&path).and_then(|source| {
                                storage::create(&this.root, &storage::title(&path), &source)
                            });
                            match result {
                                Ok(copy) => {
                                    this.open_path(copy, cx);
                                    this.notice = "已导入副本，原文件保留".into();
                                }
                                Err(error) => {
                                    this.notice = format!("导入 {} 失败：{error}", path.display())
                                }
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("打开文件选择器失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_document(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let name = doc.path.file_name().unwrap().to_string_lossy().into_owned();
        let content = doc.markdown.clone();
        let picker = cx.prompt_for_new_path(&self.root, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(path))) => {
                        if this.documents.iter().any(|d| d.path == path) {
                            this.notice = "请选择文档库以外的位置或其他文件名导出".into();
                        } else {
                            this.notice = match storage::atomic_write(&path, &content) {
                                Ok(()) => format!("已导出到 {}", path.display()),
                                Err(error) => format!("导出失败：{error}"),
                            };
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("导出失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_html_document(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let title = storage::title(&doc.path);
        let html_name = format!("{title}.html");
        let html = DocumentEditor::export_standalone_html(&title, &doc.markdown);
        let picker = cx.prompt_for_new_path(&self.root, Some(&html_name));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(path))) => match storage::atomic_write(&path, &html) {
                        Ok(()) => {
                            let display = path.display().to_string();
                            this.notice = format!("已导出 HTML 到 {display}");
                            this.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("已导出 HTML")
                                        .kind(ToastKind::Success)
                                        .description(display),
                                    cx,
                                );
                            });
                        }
                        Err(error) => {
                            this.notice = format!("导出 HTML 失败：{error}");
                            this.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("导出 HTML 失败")
                                        .kind(ToastKind::Error)
                                        .description(error.to_string()),
                                    cx,
                                );
                            });
                        }
                    },
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("导出 HTML 失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_dropped_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut opened = 0usize;
        for path in paths {
            if path.is_file()
                && path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                })
            {
                self.open_external(path.clone(), cx);
                opened += 1;
            }
        }
        if opened == 0 {
            self.notice = "请拖入 .md 或 .markdown 格式的文档".into();
            self.toasts.update(cx, |host, cx| {
                host.push(
                    Toast::new("无法打开拖入的文件")
                        .kind(ToastKind::Warning)
                        .description("仅支持 .md 或 .markdown 文件"),
                    cx,
                );
            });
            cx.notify();
        }
    }

    pub(super) fn sync_split_scroll(&mut self, doc_id: u64, from_source: bool, cx: &mut Context<Self>) {
        if !self.split_sync_scroll || self.active != Some(doc_id) {
            return;
        }
        let Some(doc) = self.documents.iter().find(|d| d.id == doc_id) else {
            return;
        };
        if doc.mode != EditorMode::Split {
            return;
        }
        let Some(preview) = doc.split_preview.clone() else {
            return;
        };
        let source = doc.source.clone();
        let src_ratio = source.read(cx).scroll_ratio_y();
        let prev_ratio = preview.read(cx).scroll_ratio_y();
        let src_headings = source_heading_ratios(&doc.markdown);
        let prev_headings = preview.read(cx).heading_anchor_ratios();
        let anchors: Vec<(f32, f32)> = if !src_headings.is_empty()
            && src_headings.len() == prev_headings.len()
        {
            src_headings
                .into_iter()
                .zip(prev_headings.into_iter().map(|(_, r)| r))
                .collect()
        } else {
            Vec::new()
        };
        if self.split_sync_doc_id.get() != Some(doc_id) {
            self.split_sync_doc_id.set(Some(doc_id));
            self.split_last_source_ratio.set(src_ratio);
            self.split_last_preview_ratio.set(prev_ratio);
        }
        if from_source {
            if (src_ratio - self.split_last_source_ratio.get()).abs() <= 0.001 {
                return;
            }
            self.split_last_source_ratio.set(src_ratio);
            let target = interpolate_anchor_ratio(src_ratio, &anchors, true);
            let actual = preview.update(cx, |editor, cx| {
                editor.set_scroll_ratio_y(target, cx);
                editor.scroll_ratio_y()
            });
            self.split_last_preview_ratio.set(actual);
        } else {
            if (prev_ratio - self.split_last_preview_ratio.get()).abs() <= 0.001 {
                return;
            }
            self.split_last_preview_ratio.set(prev_ratio);
            let target = interpolate_anchor_ratio(prev_ratio, &anchors, false);
            let actual = source.update(cx, |source, cx| {
                source.set_scroll_ratio_y(target, cx);
                source.scroll_ratio_y()
            });
            self.split_last_source_ratio.set(actual);
        }
    }

    pub fn set_split_sync_scroll(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.split_sync_scroll == enabled {
            return;
        }
        self.split_sync_scroll = enabled;
        for doc in &self.documents {
            if doc.mode == EditorMode::Split {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(Some(enabled), cx);
                });
                if let Some(preview) = &doc.split_preview {
                    preview.update(cx, |editor, cx| {
                        editor.set_split_sync_scroll(Some(enabled), cx);
                    });
                }
            }
        }
        if enabled
            && let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active)
            && doc.mode == EditorMode::Split
            && let Some(preview) = &doc.split_preview
        {
            let ratio = doc.source.read(cx).scroll_ratio_y();
            let actual = preview.update(cx, |editor, cx| {
                editor.set_scroll_ratio_y(ratio, cx);
                editor.scroll_ratio_y()
            });
            self.split_sync_doc_id.set(Some(doc.id));
            self.split_last_source_ratio.set(ratio);
            self.split_last_preview_ratio.set(actual);
        }
        self.toasts.update(cx, |host, cx| {
            host.push(
                Toast::new(if enabled {
                    "已开启分屏同步滚动"
                } else {
                    "已关闭分屏同步滚动"
                }),
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn set_editor_mode(&mut self, mode: EditorMode, cx: &mut Context<Self>) {
        let theme = self.theme;
        let query = self.active_doc_query(cx);
        let sync_scroll = self.split_sync_scroll;
        let mut new_split_preview: Option<(u64, Entity<DocumentEditor>)> = None;
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            if doc.mode == mode {
                return;
            }
            if doc.mode == EditorMode::Visual {
                if doc.source.read(cx).content() != doc.markdown {
                    doc.source.update(cx, |source, cx| {
                        source.sync_content(doc.markdown.clone(), cx)
                    });
                }
            } else if mode == EditorMode::Visual && doc.editor.read(cx).markdown() != doc.markdown {
                doc.editor
                    .update(cx, |editor, cx| editor.set_markdown(&doc.markdown, cx));
            }
            if mode == EditorMode::Split {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(Some(sync_scroll), cx);
                });
                if let Some(preview) = &doc.split_preview {
                    preview.update(cx, |editor, cx| {
                        editor.sync_preview_markdown(&doc.markdown, cx);
                        editor.set_theme(theme, cx);
                        editor.set_search_query(query, cx);
                        editor.set_split_sync_scroll(Some(sync_scroll), cx);
                    });
                } else {
                    let markdown = doc.markdown.clone();
                    let send_enabled = self.send_to_agent.is_some();
                    let preview = cx.new(|cx| {
                        let mut editor =
                            DocumentEditor::virtualized_preview(cx, &markdown).theme(theme);
                        editor.set_preview(false, cx);
                        editor.set_split_sync_scroll(Some(sync_scroll), cx);
                        editor.set_send_to_agent_enabled(send_enabled, cx);
                        if !query.is_empty() {
                            editor.set_search_query(query, cx);
                        }
                        editor
                    });
                    new_split_preview = Some((doc.id, preview.clone()));
                    doc.split_preview = Some(preview);
                }
            } else {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(None, cx);
                });
            }
            doc.mode = mode;
        }
        if let Some((doc_id, preview)) = new_split_preview {
            let preview_subscription = cx.subscribe(&preview, move |this, _, event, cx| match event {
                DocumentEvent::Changed(content) => {
                    this.changed_from_split_preview(doc_id, content.to_string(), cx);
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
                _ => {}
            });
            let preview_observer = cx.observe(&preview, move |this, _, cx| {
                this.sync_split_scroll(doc_id, false, cx);
            });
            if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                doc._subscriptions.push(preview_subscription);
                doc._subscriptions.push(preview_observer);
            }
        }
        self.split_sync_doc_id.set(None);
        cx.notify();
    }

    pub(super) fn set_editor_mode_and_focus(
        &mut self,
        mode: EditorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_editor_mode(mode, cx);
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
            if doc.mode == EditorMode::Visual {
                doc.editor.update(cx, |editor, cx| editor.focus(window, cx));
            } else {
                let focus = doc.source.focus_handle(cx);
                window.focus(&focus, cx);
            }
        }
    }

    pub(super) fn toggle_source_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self
            .documents
            .iter()
            .find(|d| Some(d.id) == self.active)
            .map(|doc| match doc.mode {
                EditorMode::Visual => EditorMode::Source,
                EditorMode::Source => EditorMode::Split,
                EditorMode::Split => EditorMode::Visual,
            });
        if let Some(mode) = next {
            self.set_editor_mode_and_focus(mode, window, cx);
        }
    }

    pub(super) fn menu_action(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            "新建文档" => {
                self.create_document(cx);
                self.focus_active_title(window, cx);
            }
            "打开 Markdown…" => self.open_local_documents(cx),
            "导入副本到工作区…" => self.import_documents(cx),
            "打开文档库" => cx.reveal_path(&self.root),
            "设为 .md 默认打开方式" => {
                if let Some(handler) = self.register_default_app.clone() {
                    match handler(window, cx) {
                        Ok(msg) => {
                            self.notice = msg.clone();
                            self.toasts.update(cx, |host, cx| {
                                host.push(Toast::new(msg).kind(ToastKind::Success), cx);
                            });
                        }
                        Err(err) => {
                            self.notice = err.clone();
                            self.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("关联失败")
                                        .kind(ToastKind::Error)
                                        .description(err),
                                    cx,
                                );
                            });
                        }
                    }
                }
            }
            "从磁盘重新加载" => {
                if let Some(id) = self.active {
                    self.reload_document(id, cx);
                }
            }
            "导出 Markdown…" => self.export_document(cx),
            "导出为 HTML…" => self.export_html_document(cx),
            "关闭文档" => {
                if let Some(id) = self.active {
                    self.close_document(id, cx);
                }
            }
            "保存" => {
                if let Some(id) = self.active {
                    self.save(id);
                }
            }
            "复制 Markdown" => {
                if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(doc.markdown.clone()));
                    self.notice = "已复制 Markdown".into();
                }
            }
            _ => {
                if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
                    doc.editor.update(cx, |editor, cx| match action {
                        "撤销" => editor.undo(cx),
                        "重做" => editor.redo(cx),
                        "完成编辑" => editor.finish_editing(cx),
                        "预览" | "返回编辑" => editor.set_preview(!editor.is_preview(), cx),
                        _ => {}
                    });
                }
            }
        }
        cx.notify();
    }
}
