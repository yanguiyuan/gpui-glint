//! L1 host coordination between `ProjectFiles` (LSP server lifecycle & polling)
//! and the standalone L2 `crate::lsp_ui::LspView` entity.

use super::*;
use crate::lsp::{
    DiagnosticItem, DiagnosticsStore, HoverDocBlock, WorkspaceEdit, apply_workspace_edit,
    diagnostics_at_offset, to_code_diagnostics,
};
use crate::lsp_ui::{LspEvent, LspInfoPopup, LspSymbol, infer_language_from_path};

/// Host-owned LSP runtime state (server polling, revision tracking, active RPC tasks,
/// and the status-bar servers menu toggle). All interactive LSP UI lives in `LspView`.
#[derive(Default)]
pub(super) struct LspHostState {
    pub last_diag_revisions: std::collections::BTreeMap<String, u64>,
    pub last_server_states: std::collections::BTreeMap<String, ProcessState>,
    pub servers_menu_open: bool,
    pub lsp_task: Option<Task<()>>,
    pub highlight_task: Option<Task<()>>,
    pub diag_poll_task: Option<Task<()>>,
}

impl LspHostState {
    pub fn clear_all(&mut self) {
        self.servers_menu_open = false;
        self.last_diag_revisions.clear();
        self.last_server_states.clear();
        self.lsp_task = None;
        self.highlight_task = None;
        self.diag_poll_task = None;
    }
}

impl ProjectFiles {
    /// Handle upward events emitted by the standalone L2 [`LspView`] entity.
    pub(super) fn handle_lsp_event(&mut self, event: &LspEvent, cx: &mut Context<Self>) {
        match event {
            LspEvent::OpenLocation { path, line } => {
                let origin = self.location(cx);
                self.jump_from(origin, path.clone(), Some(*line), cx);
            }
            LspEvent::JumpToDefinition(symbol) => {
                self.jump_to_symbol(symbol.clone(), cx);
            }
            LspEvent::FindReferences(symbol) => {
                self.find_references(symbol.clone(), cx);
            }
            LspEvent::RequestCodeActions(symbol) => {
                self.request_code_actions(symbol.clone(), cx);
            }
            LspEvent::RequestHoverDoc {
                symbol,
                anchor,
                auto_triggered,
            } => {
                self.request_hover_doc_internal(symbol.clone(), Some(*anchor), *auto_triggered, cx);
            }
            LspEvent::ApplyCodeAction { title, edit } => {
                self.apply_code_action(title, edit.as_ref(), cx);
            }
            LspEvent::SubmitRename {
                path,
                source,
                offset,
                new_name,
            } => {
                self.submit_rename(path.clone(), source.clone(), *offset, new_name.clone(), cx);
            }
        }
    }

    /// Ensure a lightweight background poller syncs live `publishDiagnostics` from active LSP servers.
    pub(super) fn ensure_diagnostics_poller(&mut self, cx: &mut Context<Self>) {
        if !crate::settings::active_feature_toggles(cx).lsp_enabled || self.servers.is_empty() {
            self.lsp_host.diag_poll_task = None;
            return;
        }
        if self.lsp_host.diag_poll_task.is_some() {
            return;
        }
        self.lsp_host.diag_poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !crate::settings::active_feature_toggles(cx).lsp_enabled
                            || this.servers.is_empty()
                        {
                            this.lsp_host.diag_poll_task = None;
                            return false;
                        }
                        this.sync_diagnostics_from_servers(cx);
                        this.sync_lsp_notifications(cx);
                        this.sync_server_states(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(super) fn sync_diagnostics_from_servers(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        for (key, server) in &self.servers {
            let rev = server.diagnostics_revision();
            if self.lsp_host.last_diag_revisions.get(key).copied() != Some(rev) {
                self.lsp_host.last_diag_revisions.insert(key.clone(), rev);
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let mut merged = DiagnosticsStore::default();
        for server in self.servers.values() {
            for (path, items) in server.diagnostics_snapshot() {
                merged.set_file_diagnostics(path, items);
            }
        }
        self.lsp_view
            .update(cx, |view, cx| view.set_diagnostics(merged, cx));
        self.push_diagnostics_to_active_editor(cx);
        cx.notify();
    }

    pub(super) fn sync_server_states(&mut self, cx: &mut Context<Self>) {
        let mut current = std::collections::BTreeMap::new();
        for (ext, session) in &self.servers {
            current.insert(ext.clone(), session.process_state());
        }
        if current != self.lsp_host.last_server_states {
            self.lsp_host.last_server_states = current;
            cx.notify();
        }
    }

    pub(super) fn push_diagnostics_to_active_editor(&self, cx: &mut Context<Self>) {
        let Some(index) = self.active else { return };
        let Some(document) = self.documents.get(index) else {
            return;
        };
        let DocumentView::File(preview) = &document.view else {
            return;
        };
        let canonical = std::fs::canonicalize(&document.path)
            .unwrap_or_else(|_| PathBuf::from(&document.path));
        let items: Vec<DiagnosticItem> = self
            .lsp_view
            .read(cx)
            .diagnostics_for_file(&canonical)
            .to_vec();
        let source = preview.read(cx).current_content(cx).to_string();
        let code_diags = to_code_diagnostics(&source, &items);
        preview.update(cx, |view, cx| view.set_diagnostics(&source, code_diags, cx));
    }

    fn active_file_cursor_symbol(&self, cx: &App) -> Option<LspSymbol> {
        let index = self.active?;
        let document = self.documents.get(index)?;
        let DocumentView::File(view) = &document.view else {
            return None;
        };
        let offset = view.read(cx).cursor_offset(cx)?;
        let source = view.read(cx).current_content(cx);
        Some(Self::symbol(view.clone(), document.path.clone(), source, offset))
    }

    pub(super) fn trigger_lsp_action_at_cursor(
        &mut self,
        action: gpui_glint::components::SymbolAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(symbol) = self.active_file_cursor_symbol(cx) else {
            return;
        };
        self.handle_symbol_action(action, symbol, window, cx);
    }

    pub(super) fn handle_symbol_action(
        &mut self,
        action: gpui_glint::components::SymbolAction,
        symbol: LspSymbol,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        use gpui_glint::components::SymbolAction;
        match action {
            SymbolAction::Definition => self.jump_to_symbol(symbol, cx),
            SymbolAction::References => self.find_references(symbol, cx),
            SymbolAction::Implementation => self.jump_to_implementation(symbol, cx),
            SymbolAction::CallHierarchy => self.find_incoming_calls(symbol, cx),
            SymbolAction::Hover => self.request_hover_doc(symbol, cx),
            SymbolAction::SignatureHelp => self.request_signature_help(symbol, cx),
            SymbolAction::Completion => self.request_completion(symbol, cx),
            SymbolAction::Rename => {
                self.definition_error = None;
                self.lsp_host.servers_menu_open = false;
                self.lsp_view
                    .update(cx, |view, cx| view.open_rename_modal(symbol, window, cx));
            }
            SymbolAction::CodeAction => self.request_code_actions(symbol, cx),
        }
    }

    fn server_for_symbol(&mut self, path: &str, cx: &App) -> Result<&GoDefinitions, String> {
        if !crate::settings::active_feature_toggles(cx).lsp_enabled {
            return Err("LSP 语言服务已在设置中关闭".to_owned());
        }
        let server = self
            .tools
            .server(Path::new(path))
            .ok_or_else(|| "当前文件类型未配置 LSP 语言服务".to_owned())?;
        self.definitions(server, Path::new(path))
    }

    fn jump_to_implementation(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        let origin = self.location(cx);
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.implementation(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.definition_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.definition_task = None;
                        match result {
                            Ok((target_path, line)) => {
                                this.jump_from(origin, target_path, Some(line), cx);
                            }
                            Err(err) => this.definition_error = Some(err),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.definition_error = Some(err);
                cx.notify();
            }
        }
    }

    fn find_incoming_calls(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        let Some(root) = self.root.clone() else {
            return;
        };
        let label = format!(
            "调用层级: {}",
            symbol
                .source
                .get(symbol.range.clone())
                .unwrap_or("symbol")
        );
        let job = self
            .server_for_symbol(&symbol.path, cx)
            .and_then(|lsp| {
                lsp.incoming_calls(
                    symbol.path.clone(),
                    symbol.source.clone(),
                    symbol.range.start,
                    root,
                )
            })
            .ok();
        self.show_references(label, job, cx);
    }

    fn diagnostics_at_position(
        &self,
        position: gpui::Point<gpui::Pixels>,
        cx: &App,
    ) -> Option<(String, Range<usize>, Vec<DiagnosticItem>)> {
        let index = self.active?;
        let DocumentView::File(view) = &self.documents.get(index)?.view else {
            return None;
        };
        let (path, source, offset) = view.read(cx).go_source_at(position, cx)?;
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| PathBuf::from(&path));
        let items = self.lsp_view.read(cx).diagnostics_for_file(&canonical);
        if items.is_empty() {
            return None;
        }
        let (range, matched) = diagnostics_at_offset(source.as_ref(), items, offset)?;
        Some((path, range, matched))
    }

    pub(super) fn schedule_mouse_hover_doc(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !crate::settings::active_feature_toggles(cx).lsp_enabled
            || modifiers.control
            || modifiers.platform
            || modifiers.alt
            || modifiers.shift
        {
            self.lsp_view
                .update(cx, |view, cx| view.cancel_hover(false, cx));
            return;
        }
        if self.lsp_view.read(cx).is_blocking_auto_hover() {
            return;
        }
        let diag_hit = self.diagnostics_at_position(position, cx);
        let symbol = self.go_symbol_at(position, cx);
        self.lsp_view.update(cx, |view, cx| {
            view.schedule_hover(position, diag_hit, symbol, cx);
        });
    }

    pub(super) fn cancel_mouse_hover_doc(
        &mut self,
        dismiss_auto_popup: bool,
        cx: &mut Context<Self>,
    ) {
        self.lsp_view
            .update(cx, |view, cx| view.cancel_hover(dismiss_auto_popup, cx));
    }

    fn request_hover_doc(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        let anchor = self
            .last_mouse_position
            .map(|pos| gpui::point(pos.x, pos.y + px(18.)));
        self.request_hover_doc_internal(symbol, anchor, false, cx);
    }

    fn request_hover_doc_internal(
        &mut self,
        symbol: LspSymbol,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        auto_triggered: bool,
        cx: &mut Context<Self>,
    ) {
        if !auto_triggered {
            self.definition_error = None;
            self.lsp_host.servers_menu_open = false;
            self.lsp_view.update(cx, |view, cx| view.clear_overlays(cx));
            self.refresh_semantic_highlights(&symbol, cx);
        }
        let fallback_lang = infer_language_from_path(&symbol.path).to_owned();
        let symbol_for_popup = symbol.clone();
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.hover(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_host.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_host.lsp_task = None;
                        match result {
                            Ok(Some(info)) => {
                                let has_structured = info.signature_code.is_some()
                                    || !info.doc_blocks.is_empty()
                                    || !info.links.is_empty();
                                let existing_diagnostics = if auto_triggered {
                                    this.lsp_view.read(cx).auto_triggered_diagnostics()
                                } else {
                                    Vec::new()
                                };
                                let title = if existing_diagnostics.is_empty() {
                                    "类型文档".to_owned()
                                } else {
                                    "问题 · 类型文档".to_owned()
                                };
                                let popup = LspInfoPopup {
                                    title,
                                    package: info.package,
                                    signature_lang: info.signature_lang.or(Some(fallback_lang)),
                                    signature_code: info.signature_code,
                                    diagnostics: existing_diagnostics,
                                    doc_blocks: info.doc_blocks,
                                    links: info.links,
                                    fallback_body: (!has_structured).then_some(info.contents),
                                    anchor,
                                    symbol: Some(symbol_for_popup),
                                    auto_triggered,
                                };
                                this.lsp_view
                                    .update(cx, |view, cx| view.show_info_popup(popup, cx));
                            }
                            Ok(None) => {
                                if !auto_triggered {
                                    this.definition_error =
                                        Some("当前位置暂无类型文档".to_owned());
                                }
                            }
                            Err(err) => {
                                if !auto_triggered {
                                    this.definition_error = Some(err);
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                if !auto_triggered {
                    self.definition_error = Some(err);
                    cx.notify();
                }
            }
        }
    }

    fn request_signature_help(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_host.servers_menu_open = false;
        self.lsp_view.update(cx, |view, cx| view.clear_overlays(cx));
        let anchor = self
            .last_mouse_position
            .map(|pos| gpui::point(pos.x, pos.y + px(18.)));
        let fallback_lang = infer_language_from_path(&symbol.path).to_owned();
        let symbol_for_popup = symbol.clone();
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.signature_help(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_host.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_host.lsp_task = None;
                        match result {
                            Ok(Some(sig)) => {
                                let mut doc_blocks = Vec::new();
                                if let Some(idx) = sig.active_parameter {
                                    doc_blocks.push(HoverDocBlock::Paragraph(format!(
                                        "当前参数位置：第 `{}` 个参数",
                                        idx + 1
                                    )));
                                }
                                if let Some(doc) = sig.documentation {
                                    let parsed =
                                        crate::lsp::intelligence::parse_hover_markdown(&doc);
                                    doc_blocks.extend(parsed.doc_blocks);
                                }
                                let popup = LspInfoPopup {
                                    title: "函数签名提示".to_owned(),
                                    package: None,
                                    signature_lang: Some(fallback_lang),
                                    signature_code: Some(sig.label),
                                    diagnostics: Vec::new(),
                                    doc_blocks,
                                    links: Vec::new(),
                                    fallback_body: None,
                                    anchor,
                                    symbol: Some(symbol_for_popup),
                                    auto_triggered: false,
                                };
                                this.lsp_view
                                    .update(cx, |view, cx| view.show_info_popup(popup, cx));
                            }
                            Ok(None) => {
                                this.definition_error =
                                    Some("当前位置无函数签名提示".to_owned());
                            }
                            Err(err) => this.definition_error = Some(err),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.definition_error = Some(err);
                cx.notify();
            }
        }
    }

    fn request_completion(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_host.servers_menu_open = false;
        self.lsp_view.update(cx, |view, cx| view.clear_overlays(cx));
        let preview = symbol.view.clone();
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.completion(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_host.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_host.lsp_task = None;
                        match result {
                            Ok(items) if !items.is_empty() => {
                                this.lsp_view.update(cx, |view, cx| {
                                    view.show_completion_popup(preview, items, cx);
                                });
                            }
                            Ok(_) => {
                                this.definition_error =
                                    Some("当前位置暂无语义补全项".to_owned());
                            }
                            Err(err) => this.definition_error = Some(err),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.definition_error = Some(err);
                cx.notify();
            }
        }
    }

    pub(super) fn refresh_semantic_highlights(&mut self, symbol: &LspSymbol, cx: &mut Context<Self>) {
        let Ok(lsp) = self.server_for_symbol(&symbol.path, cx) else {
            return;
        };
        let Ok(job) = lsp.document_highlight(
            symbol.path.clone(),
            symbol.source.clone(),
            symbol.range.start,
        ) else {
            return;
        };
        let preview = symbol.view.clone();
        let source = symbol.source.clone();
        let selection = preview
            .read(cx)
            .selection_range(cx)
            .unwrap_or_else(|| symbol.range.clone());
        self.lsp_host.highlight_task = Some(cx.spawn(async move |this, cx| {
            let result = job.result().await;
            let _ = this.update(cx, |this, cx| {
                this.lsp_host.highlight_task = None;
                if let Ok(ranges) = result
                    && !ranges.is_empty()
                {
                    preview.update(cx, |view, cx| {
                        view.set_semantic_occurrences(&source, selection, ranges, cx);
                    });
                }
            });
        }));
    }

    fn request_code_actions(&mut self, symbol: LspSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_host.servers_menu_open = false;
        self.lsp_view.update(cx, |view, cx| view.clear_overlays(cx));
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.code_actions(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_host.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_host.lsp_task = None;
                        match result {
                            Ok(items) if !items.is_empty() => {
                                this.lsp_view.update(cx, |view, cx| {
                                    view.show_code_action_popup(items, cx);
                                });
                            }
                            Ok(_) => {
                                this.definition_error =
                                    Some("当前位置无可用 Quick Fix".to_owned());
                            }
                            Err(err) => this.definition_error = Some(err),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.definition_error = Some(err);
                cx.notify();
            }
        }
    }

    fn apply_code_action(
        &mut self,
        title: &str,
        edit: Option<&WorkspaceEdit>,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = edit {
            match apply_workspace_edit(edit) {
                Ok((files, edits)) => {
                    self.reload_open_clean_files(cx);
                    self.definition_error =
                        Some(format!("已应用「{title}」：{files} 个文件 {edits} 处修改"));
                }
                Err(err) => self.definition_error = Some(err),
            }
        } else {
            self.definition_error =
                Some(format!("「{title}」需要命令执行，暂仅支持直接编辑类修复"));
        }
        cx.notify();
    }

    fn submit_rename(
        &mut self,
        path: String,
        source: SharedString,
        offset: usize,
        new_name: String,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .server_for_symbol(&path, cx)
            .and_then(|lsp| lsp.rename(path, source, offset, new_name));
        match result {
            Ok(job) => {
                self.lsp_host.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_host.lsp_task = None;
                        match result {
                            Ok(edit) if !edit.is_empty() => match apply_workspace_edit(&edit) {
                                Ok((files, edits)) => {
                                    this.lsp_view
                                        .update(cx, |view, cx| view.close_rename_modal(cx));
                                    this.reload_open_clean_files(cx);
                                    this.definition_error = Some(format!(
                                        "重命名完成：已更新 {files} 个文件共 {edits} 处引用"
                                    ));
                                }
                                Err(err) => {
                                    this.lsp_view
                                        .update(cx, |view, cx| view.set_rename_error(err, cx));
                                }
                            },
                            Ok(_) => {
                                this.lsp_view.update(cx, |view, cx| {
                                    view.set_rename_error(
                                        "语言服务器未返回可重命名的引用".to_owned(),
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                this.lsp_view
                                    .update(cx, |view, cx| view.set_rename_error(err, cx));
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.lsp_view
                    .update(cx, |view, cx| view.set_rename_error(err, cx));
                cx.notify();
            }
        }
    }
}
