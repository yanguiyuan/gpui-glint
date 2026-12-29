use super::*;

impl ProjectFiles {
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.definition_task = None;
        self.clear_definition_hover(cx);
        self.definition_error = None;
        self.servers.clear();
        self.warm_definitions(cx);
        self.directories.clear();
        let path = if ssh_project::is_remote(&root) {
            match ssh_project::Remote::from_path(&root) {
                Ok(remote) => remote.directory,
                Err(_) => return,
            }
        } else {
            root.to_string_lossy().into_owned()
        };
        self.tree.update(cx, |view, cx| {
            view.cancel_directory_requests(cx);
            view.set_theme(self.theme, cx);
            view.set_loading(path.clone(), cx);
        });
        self.refresh_tree_git_status(cx);
        self.reload_open_documents(cx);
        let target = Target {
            root: Some(root.clone()),
            path,
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                this.tree.update(cx, |view, cx| match result {
                    Ok((path, parent, Loaded::Directory(entries, _))) => {
                        view.set_directory(path, parent, entries, cx)
                    }
                    Err(error) => view.set_error(error, cx),
                    _ => view.set_error("项目目录不可用".into(), cx),
                });
                if let Some(index) = this
                    .active
                    .filter(|index| matches!(this.documents[*index].view, DocumentView::File(_)))
                {
                    this.tree.update(cx, |view, cx| {
                        view.set_selected_path(this.documents[index].path.clone(), cx)
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn load_status_breadcrumb_directory(&mut self, dir_path: String, cx: &mut Context<Self>) {
        let resolved = self.resolve_preview_path(&dir_path);
        let target = Target {
            root: self.root.clone(),
            path: resolved,
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        cx.spawn(async move |weak, cx| {
            let result = work.await.and_then(|(_, _, data)| match data {
                Loaded::Directory(entries, _) => Ok(entries),
                _ => Err("目录不可用".into()),
            });
            let _ = weak.update(cx, |this, cx| {
                this.status_breadcrumb.update(cx, |breadcrumb, cx| match result {
                    Ok(entries) => breadcrumb.set_directory_entries(dir_path, entries, cx),
                    Err(error) => breadcrumb.set_directory_error(dir_path, error, cx),
                });
            });
        })
        .detach();
    }

    pub(super) fn expand(&mut self, path: String, request: u64, cx: &mut Context<Self>) {
        self.refresh_tree_git_status(cx);
        let target = Target {
            root: self.root.clone(),
            path: path.clone(),
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await.and_then(|(_, _, data)| match data {
                Loaded::Directory(entries, truncated) => Ok((entries, truncated)),
                _ => Err("目录不可用".into()),
            });
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.directories.remove(&request) {
                    task.detach();
                }
                this.tree.update(cx, |view, cx| {
                    view.set_directory_children(path, request, result, cx)
                });
            });
        });
        self.directories.insert(request, task);
    }

    pub(super) fn format_file(
        &mut self,
        path: &str,
        editor: &Entity<gpui_glint::components::CodeCard>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root))
        else {
            return;
        };
        let Some(command) = self.tools.formatter(Path::new(path)) else {
            return;
        };
        let source = editor.read(cx).content().to_owned();
        let editor = editor.downgrade();
        let job = crate::async_job::Job::start(language_tools::format(
            command.to_vec(),
            root,
            path.to_owned(),
            source.clone(),
        ));
        self.definition_error = None;
        self.format_task = Some(cx.spawn(async move |weak, cx| {
            let result = match job {
                Ok(job) => job.result().await,
                Err(error) => Err(error),
            };
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.format_task.take() {
                    task.detach();
                }
                match result {
                    Ok(text) => {
                        let _ = editor.update(cx, |editor, cx| {
                            if editor.content() == source {
                                editor.apply_formatted(text, cx);
                            } else {
                                this.definition_error = Some("内容已修改，已忽略格式化结果".into());
                            }
                        });
                    }
                    Err(error) => this.definition_error = Some(format!("格式化失败：{error}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn open(&mut self, path: String, cx: &mut Context<Self>) {
        self.open_at(path, None, cx);
    }

    pub fn set_diff_style(
        &mut self,
        style: gpui_glint::components::DiffStyle,
        cx: &mut Context<Self>,
    ) {
        if self.diff_style != style {
            self.diff_style = style;
            for document in &self.documents {
                match &document.view {
                    DocumentView::Diff(diff) => {
                        if let Some(card) = &diff.card {
                            card.update(cx, |card, cx| card.set_diff_style(style, cx));
                        }
                    }
                    DocumentView::Commit(view) => {
                        view.update(cx, |view, cx| view.set_diff_style(style, cx));
                    }
                    _ => {}
                }
            }
            cx.notify();
        }
    }

    pub fn set_toc_style(
        &mut self,
        style: gpui_glint::components::DocumentTocStyle,
        cx: &mut Context<Self>,
    ) {
        if self.toc_style != style {
            self.toc_style = style;
            for document in &self.documents {
                if let DocumentView::File(view) = &document.view {
                    view.update(cx, |view, cx| view.set_toc_style(style, cx));
                }
            }
            cx.notify();
        }
    }

    pub fn set_md_content_width(
        &mut self,
        width: gpui_glint::components::DocumentContentWidth,
        cx: &mut Context<Self>,
    ) {
        if self.md_content_width != width {
            self.md_content_width = width;
            for document in &self.documents {
                if let DocumentView::File(view) = &document.view {
                    view.update(cx, |view, cx| view.set_content_width(width, cx));
                }
            }
            cx.notify();
        }
    }

    pub fn open_search_result(
        &mut self,
        path: String,
        line: Option<usize>,
        query: String,
        cx: &mut Context<Self>,
    ) {
        self.open_at(path, line, cx);
        if let Some(index) = self.active
            && let DocumentView::File(view) = &self.documents[index].view
        {
            view.update(cx, |view, cx| view.set_document_search(query, line, cx));
        }
    }

    pub(super) fn location(&self, cx: &App) -> Option<Location> {
        let document = self.documents.get(self.active?)?;
        let DocumentView::File(view) = &document.view else {
            return None;
        };
        let (line, column) = view.read(cx).navigation_position(cx);
        Some(Location {
            path: document.path.clone(),
            line,
            column,
        })
    }

    pub fn navigate_history(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(current) = self.location(cx) else {
            return;
        };
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        while let Some(target) = from.pop() {
            if target == current {
                continue;
            }
            to.push(current);
            self.restore_location(target, cx);
            break;
        }
    }

    pub(super) fn restore_location(&mut self, target: Location, cx: &mut Context<Self>) {
        self.show_file(target.path, None, cx);
        if let Some(index) = self.active
            && let DocumentView::File(view) = &self.documents[index].view
        {
            view.update(cx, |view, cx| {
                view.restore_position(target.line, target.column, cx)
            });
        }
    }

    pub fn open_reference(
        &mut self,
        path: String,
        line: usize,
        column: usize,
        cx: &mut Context<Self>,
    ) {
        let target = Location { path, line, column };
        if let Some(origin) = self.location(cx)
            && origin != target
        {
            self.record_origin(origin);
        }
        self.restore_location(target, cx);
    }

    pub fn open_at(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        self.open_at_range(path, line, None, cx);
    }

    pub fn open_at_range(
        &mut self,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.jump_from_range(self.location(cx), path, line, end_line, cx);
    }

    /// Public entry point for external modules (e.g., Code Review) to open a file
    /// and reveal a 1-indexed line number in the Projects editor.
    pub fn open_file_at_line(
        &mut self,
        path: impl Into<String>,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let raw = path.into();
        let resolved = if Path::new(&raw).is_absolute() || raw.starts_with("ssh://") {
            raw
        } else {
            self.resolve_preview_path(&raw)
        };
        self.jump_from(self.location(cx), resolved, Some(line.max(1)), cx);
    }

    pub(super) fn jump_from(
        &mut self,
        origin: Option<Location>,
        path: String,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.jump_from_range(origin, path, line, None, cx);
    }

    pub(super) fn jump_from_range(
        &mut self,
        origin: Option<Location>,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(origin) = origin
            && (origin.path != path || line.is_some_and(|line| line != origin.line))
        {
            self.record_origin(origin);
        }
        self.show_file_range(path, line, end_line, cx);
    }

    pub(super) fn record_origin(&mut self, origin: Location) {
        self.forward.clear();
        if self.back.last() != Some(&origin) {
            self.back.push(origin);
            if self.back.len() > 200 {
                self.back.remove(0);
            }
        }
    }

    pub(super) fn show_file(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        self.show_file_range(path, line, None, cx);
    }

    pub(super) fn show_file_range(
        &mut self,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let same_path = |existing: &str| {
            if existing == path {
                return true;
            }
            if cfg!(windows) {
                existing.replace('/', "\\").eq_ignore_ascii_case(&path.replace('/', "\\"))
            } else {
                false
            }
        };
        if let Some(index) = self.documents.iter().position(|document| {
            same_path(&document.path) && matches!(document.view, DocumentView::File(_))
        }) {
            self.activate(index, cx);
            if let Some(line) = line
                && let DocumentView::File(view) = &self.documents[index].view
            {
                view.update(cx, |view, cx| {
                    view.reveal_line_range(line, end_line.unwrap_or(line), cx)
                });
            }
            return;
        }
        let owner = cx.weak_entity();
        let local = self
            .root()
            .is_some_and(|root| !ssh_project::is_remote(root));
        let extra_actions = self.extra_context_actions.clone();
        let view = cx.new(|cx| {
            let preview = FilePreview::new(cx)
                .editable(true)
                .history_action(true)
                .quote_label("交给 Agent 修改")
                .extra_context_actions(extra_actions);
            if !local {
                return preview;
            }
            let preview_id = cx.entity_id();
            preview.on_symbol(move |action, source, offset, cx| {
                let owner = owner.clone();
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |files, cx| {
                        let Some(index) = files.active else { return };
                        let document = &files.documents[index];
                        let DocumentView::File(view) = &document.view else {
                            return;
                        };
                        if view.entity_id() != preview_id {
                            return;
                        }
                        let symbol =
                            Self::symbol(view.clone(), document.path.clone(), source, offset);
                        files.handle_symbol_action(action, symbol, None, cx);
                    });
                });
            })
        });
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, preview, event: &FilePreviewEvent, cx| {
            match event {
                FilePreviewEvent::QuoteRequested { path, selection } => {
                    if let Some(project) = &this.root
                        && let Some(index) = this.active
                        && matches!(&this.documents[index].view, DocumentView::File(view) if *view == preview)
                    {
                        cx.emit(ProjectExcerpt {
                            project: project.clone(),
                            path: path.clone(),
                            selection: selection.clone(),
                        });
                    }
                }
                FilePreviewEvent::CustomActionRequested {
                    action_id,
                    path,
                    selection,
                } => {
                    if let Some(project) = &this.root
                        && let Some(index) = this.active
                        && matches!(&this.documents[index].view, DocumentView::File(view) if *view == preview)
                    {
                        cx.emit(ProjectEditorAction {
                            action_id: action_id.to_string(),
                            project: project.clone(),
                            path: path.clone(),
                            selection: selection.clone(),
                        });
                    }
                }
                FilePreviewEvent::HistoryRequested { path } => {
                    this.show_file_history(path.clone(), cx);
                }
                FilePreviewEvent::FormatRequested { path, editor } => {
                    this.format_file(path, editor, cx);
                }
                FilePreviewEvent::SaveRequested { path, content } => {
                    let save_path = std::path::PathBuf::from(path);
                    this.record_local_history_save(&save_path, content);
                    let content = content.clone();
                    let preview_weak = preview.downgrade();
                    let work = cx.background_executor().spawn(async move {
                        std::fs::write(&save_path, content.as_bytes()).map_err(|e| e.to_string())?;
                        Ok::<_, String>(content)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(saved) = work.await {
                            let _ = preview_weak.update(cx, |v, cx| v.mark_saved(&saved, cx));
                            let _ = weak.update(cx, |this, cx| this.refresh_changes(cx));
                        }
                    })
                    .detach();
                }
                FilePreviewEvent::ContentWidthChanged(width) => {
                    let width = *width;
                    this.set_md_content_width(width, cx);
                    if let Some(bridge) = this.bridge.clone() {
                        cx.defer(move |cx| bridge.on_content_width_changed(width, cx));
                    }
                }
                FilePreviewEvent::TocStyleChanged(style) => {
                    let style = *style;
                    this.set_toc_style(style, cx);
                    if let Some(bridge) = this.bridge.clone() {
                        cx.defer(move |cx| bridge.on_toc_style_changed(style, cx));
                    }
                }
                FilePreviewEvent::LineAnnotationClicked { target, .. } => {
                    this.open_commit_tab(target.to_string(), cx);
                }
                _ => {}
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.set_external_formatter(self.external_formatter(&path), cx);
            view.set_theme(self.theme, cx);
            view.set_toc_style(self.toc_style, cx);
            view.set_content_width(self.md_content_width, cx);
            view.set_loading(path.clone(), cx);
            view.set_standalone(true, cx);
            view.set_content_only(true, cx);
            view.set_expanded(true, cx);
            if let Some(line) = line {
                view.reveal_line_range(line, end_line.unwrap_or(line), cx);
            }
        });
        self.refresh_tree_git_status(cx);
        let target = Target {
            root: self.root.clone(),
            path: path.clone(),
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        let document_view = view.downgrade();
        let blame_root = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root));
        let task = cx.spawn(async move |_, cx| {
            let result = work.await;
            let _ = document_view.update(cx, |view, cx| match result {
                Ok((path, parent, Loaded::Fallback(source, binary))) => {
                    view.set_fallback(path, parent, source.fallback(binary), cx)
                }
                Ok((path, parent, Loaded::File(content))) => {
                    let language = std::path::Path::new(&path)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("text")
                        .to_owned();
                    let blame_target = (!path.is_empty()).then(|| (path.clone(), content.clone()));
                    view.set_file(path, parent, language, content, cx);
                    if let Some((path, content)) = blame_target
                        && let Some(root) = blame_root.clone()
                        && let Ok(job) =
                            crate::async_job::Job::start(
                                async move { git_project::blame(&root, &path).await },
                            )
                    {
                        let weak = cx.weak_entity();
                        cx.spawn(async move |_, cx| {
                            if let Ok(entries) = job.result().await {
                                let notes: Vec<SharedString> =
                                    entries.iter().map(|e| e.text.clone().into()).collect();
                                let targets: Vec<Option<SharedString>> = entries
                                    .into_iter()
                                    .map(|e| e.commit.map(Into::into))
                                    .collect();
                                let _ = weak.update(cx, |view, cx| {
                                    view.set_line_annotations(&content, notes, cx);
                                    view.set_line_annotation_targets(&content, targets, cx);
                                });
                            }
                        })
                        .detach();
                    }
                }
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Photo(bytes))) => view.set_photo(path, parent, bytes, cx),
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Pdf(bytes))) => view.set_pdf(path, parent, bytes, cx),
                #[cfg(target_os = "macos")]
                Ok((_, parent, Loaded::LocalPhoto(path))) => view.set_local_photo(path, parent, cx),
                #[cfg(target_os = "macos")]
                Ok((_, parent, Loaded::LocalPdf(path))) => view.set_local_pdf(path, parent, cx),
                Ok((path, parent, Loaded::Image(bytes))) => view.set_image(
                    path,
                    parent,
                    std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)),
                    cx,
                ),
                Err(error) => view.set_error(error, cx),
                _ => view.set_error("请从目录树选择文件".into(), cx),
            });
        });
        self.next_document_id += 1;
        self.documents.push(Document {
            id: self.next_document_id,
            path,
            view: DocumentView::File(view),
            _task: Some(task),
        });
        self.activate(self.documents.len() - 1, cx);
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if !visible {
            self.tab_menu = None;
            self.change_menu = None;
            self.explorer_resize = None;
            self.clear_definition_hover(cx);
            self.definition_task = None;
            self.definition_error = None;
        }
        self.update_active_previews(cx);
        self.sync_changes_watcher(cx);
        if visible {
            self.reload_open_documents(cx);
            if self.mode == ExplorerMode::Tree {
                self.refresh_tree_silent(cx);
            } else {
                self.tree_refresh_pending = true;
            }
            if self.mode == ExplorerMode::Changes {
                self.refresh_changes_inner(true, cx);
            } else {
                self.refresh_tree_git_status(cx);
            }
        }
    }

    pub(super) fn update_active_previews(&self, cx: &mut Context<Self>) {
        for (index, document) in self.documents.iter().enumerate() {
            if let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| {
                    view.set_active(self.visible && self.active == Some(index), cx)
                });
            }
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.tree.update(cx, |view, cx| view.set_theme(theme, cx));
        self.lsp_view
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.status_breadcrumb
            .update(cx, |b, cx| b.set_theme(theme, cx));
        self.search
            .input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        if let Some(graph) = &self.graph {
            graph.update(cx, |graph, cx| graph.set_theme(theme, cx));
        }
        if let Some(changes) = &self.changes {
            changes.update(cx, |changes, cx| changes.set_theme(theme, cx));
        }
        for document in &self.documents {
            match &document.view {
                DocumentView::File(view) => view.update(cx, |view, cx| view.set_theme(theme, cx)),
                DocumentView::Diff(diff) => {
                    if let Some(view) = &diff.fallback {
                        view.update(cx, |view, cx| view.set_theme(theme, cx));
                    }
                    if let Some(card) = &diff.card {
                        card.update(cx, |card, cx| card.set_theme(theme, cx));
                    }
                }
                DocumentView::Commit(view) => {
                    view.update(cx, |view, cx| view.set_theme(theme, cx));
                }
                DocumentView::Conflict { editor, .. } => {
                    if let Some(editor) = editor {
                        editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
                    }
                }
            }
        }
        cx.notify();
    }
}
