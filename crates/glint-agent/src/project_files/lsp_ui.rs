//! LSP P1 UI integration for `ProjectFiles`:
//! - Real-time diagnostics sync & Problems drawer
//! - Hover type documentation & SignatureHelp popup
//! - Semantic completion picker
//! - Semantic `documentHighlight` upgrade
//! - Cross-file Rename modal (F2), Quick Fix picker (Alt+Enter), Implementation jump & Call Hierarchy

use super::*;
use crate::lsp::{
    CodeActionEntry, CompletionEntry, DiagnosticSeverity, DiagnosticsStore, apply_workspace_edit,
    to_code_diagnostics,
};
use gpui_glint::components::TextEntry;

pub(super) struct LspInfoPopup {
    pub title: String,
    pub body: String,
}

pub(super) struct CompletionPopup {
    pub preview: Entity<FilePreview>,
    pub items: Vec<CompletionEntry>,
}

pub(super) struct CodeActionPopup {
    pub items: Vec<CodeActionEntry>,
}

pub(super) struct RenameModal {
    pub path: String,
    pub source: SharedString,
    pub offset: usize,
    pub input: Entity<TextEntry>,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct LspUiState {
    pub diagnostics: DiagnosticsStore,
    pub last_diag_revisions: std::collections::BTreeMap<String, u64>,
    pub problems_open: bool,
    pub info_popup: Option<LspInfoPopup>,
    pub completion_popup: Option<CompletionPopup>,
    pub code_action_popup: Option<CodeActionPopup>,
    pub rename_modal: Option<RenameModal>,
    pub lsp_task: Option<Task<()>>,
    pub highlight_task: Option<Task<()>>,
    pub diag_poll_task: Option<Task<()>>,
}

impl LspUiState {
    pub fn clear_overlays(&mut self) {
        self.info_popup = None;
        self.completion_popup = None;
        self.code_action_popup = None;
        self.rename_modal = None;
    }

    pub fn clear_all(&mut self) {
        self.clear_overlays();
        self.diagnostics.clear();
        self.last_diag_revisions.clear();
        self.lsp_task = None;
        self.highlight_task = None;
        self.diag_poll_task = None;
    }
}

impl ProjectFiles {
    /// Ensure a lightweight background poller syncs live `publishDiagnostics` from active LSP servers.
    pub(super) fn ensure_diagnostics_poller(&mut self, cx: &mut Context<Self>) {
        if !crate::workbench_settings::active_feature_toggles(cx).lsp_enabled
            || self.servers.is_empty()
        {
            self.lsp_ui.diag_poll_task = None;
            return;
        }
        if self.lsp_ui.diag_poll_task.is_some() {
            return;
        }
        self.lsp_ui.diag_poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !crate::workbench_settings::active_feature_toggles(cx).lsp_enabled
                            || this.servers.is_empty()
                        {
                            this.lsp_ui.diag_poll_task = None;
                            return false;
                        }
                        this.sync_diagnostics_from_servers(cx);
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
            if self.lsp_ui.last_diag_revisions.get(key).copied() != Some(rev) {
                self.lsp_ui.last_diag_revisions.insert(key.clone(), rev);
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
        self.lsp_ui.diagnostics = merged;
        self.push_diagnostics_to_active_editor(cx);
        cx.notify();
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
        let items = self.lsp_ui.diagnostics.for_file(&canonical);
        let source = preview.read(cx).current_content(cx).to_string();
        let code_diags = to_code_diagnostics(&source, items);
        preview.update(cx, |view, cx| view.set_diagnostics(&source, code_diags, cx));
    }

    fn active_file_cursor_symbol(&self, cx: &App) -> Option<GoSymbol> {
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
        symbol: GoSymbol,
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
            SymbolAction::Rename => self.open_rename_modal(symbol, window, cx),
            SymbolAction::CodeAction => self.request_code_actions(symbol, cx),
        }
    }

    fn server_for_symbol(&mut self, path: &str, cx: &App) -> Result<&GoDefinitions, String> {
        if !crate::workbench_settings::active_feature_toggles(cx).lsp_enabled {
            return Err("LSP 语言服务已在设置中关闭".to_owned());
        }
        let server = self
            .tools
            .server(Path::new(path))
            .ok_or_else(|| "当前文件类型未配置 LSP 语言服务".to_owned())?;
        self.definitions(server, Path::new(path))
    }

    fn jump_to_implementation(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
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

    fn find_incoming_calls(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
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

    fn request_hover_doc(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_ui.clear_overlays();
        // Also upgrade semantic highlights in parallel when inspecting a symbol.
        self.refresh_semantic_highlights(&symbol, cx);
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.hover(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_ui.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_ui.lsp_task = None;
                        match result {
                            Ok(Some(info)) => {
                                this.lsp_ui.info_popup = Some(LspInfoPopup {
                                    title: "类型文档 (Hover)".to_owned(),
                                    body: info.contents,
                                });
                            }
                            Ok(None) => {
                                this.definition_error = Some("当前位置暂无类型文档".to_owned());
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

    fn request_signature_help(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_ui.clear_overlays();
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.signature_help(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_ui.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_ui.lsp_task = None;
                        match result {
                            Ok(Some(sig)) => {
                                let mut body = sig.label;
                                if let Some(idx) = sig.active_parameter {
                                    body.push_str(&format!("\n\n当前参数索引：第 {} 个", idx + 1));
                                }
                                if let Some(doc) = sig.documentation {
                                    body.push_str("\n\n");
                                    body.push_str(&doc);
                                }
                                this.lsp_ui.info_popup = Some(LspInfoPopup {
                                    title: "函数签名提示".to_owned(),
                                    body,
                                });
                            }
                            Ok(None) => {
                                this.definition_error = Some("当前位置无函数签名提示".to_owned());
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

    fn request_completion(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_ui.clear_overlays();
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
                self.lsp_ui.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_ui.lsp_task = None;
                        match result {
                            Ok(items) if !items.is_empty() => {
                                this.lsp_ui.completion_popup =
                                    Some(CompletionPopup { preview, items });
                            }
                            Ok(_) => {
                                this.definition_error = Some("当前位置暂无语义补全项".to_owned());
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

    pub(super) fn refresh_semantic_highlights(&mut self, symbol: &GoSymbol, cx: &mut Context<Self>) {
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
        self.lsp_ui.highlight_task = Some(cx.spawn(async move |this, cx| {
            let result = job.result().await;
            let _ = this.update(cx, |this, cx| {
                this.lsp_ui.highlight_task = None;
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

    fn request_code_actions(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_error = None;
        self.lsp_ui.clear_overlays();
        let result = self.server_for_symbol(&symbol.path, cx).and_then(|lsp| {
            lsp.code_actions(
                symbol.path.clone(),
                symbol.source.clone(),
                symbol.range.start,
            )
        });
        match result {
            Ok(job) => {
                self.lsp_ui.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_ui.lsp_task = None;
                        match result {
                            Ok(items) if !items.is_empty() => {
                                this.lsp_ui.code_action_popup = Some(CodeActionPopup { items });
                            }
                            Ok(_) => {
                                this.definition_error = Some("当前位置无可用 Quick Fix".to_owned());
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

    fn open_rename_modal(
        &mut self,
        symbol: GoSymbol,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.definition_error = None;
        self.lsp_ui.clear_overlays();
        let initial =
            extract_identifier_at(&symbol.source, symbol.range.start).unwrap_or_default();
        let theme = self.theme;
        let input = cx.new(|cx| TextEntry::new(cx, "输入新的符号名称…", initial).theme(theme));
        if let Some(window) = window {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        self.lsp_ui.rename_modal = Some(RenameModal {
            path: symbol.path,
            source: symbol.source,
            offset: symbol.range.start,
            input,
            error: None,
        });
        cx.notify();
    }

    fn submit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.lsp_ui.rename_modal.as_mut() else {
            return;
        };
        let new_name = modal.input.read(cx).value().trim().to_owned();
        if new_name.is_empty() {
            modal.error = Some("请输入有效的符号名称".to_owned());
            cx.notify();
            return;
        }
        let path = modal.path.clone();
        let source = modal.source.clone();
        let offset = modal.offset;
        let result = self
            .server_for_symbol(&path, cx)
            .and_then(|lsp| lsp.rename(path, source, offset, new_name));
        match result {
            Ok(job) => {
                self.lsp_ui.lsp_task = Some(cx.spawn(async move |this, cx| {
                    let result = job.result().await;
                    let _ = this.update(cx, |this, cx| {
                        this.lsp_ui.lsp_task = None;
                        match result {
                            Ok(edit) if !edit.is_empty() => match apply_workspace_edit(&edit) {
                                Ok((files, edits)) => {
                                    this.lsp_ui.rename_modal = None;
                                    this.reload_open_clean_files(cx);
                                    this.definition_error = Some(format!(
                                        "重命名完成：已更新 {files} 个文件共 {edits} 处引用"
                                    ));
                                }
                                Err(err) => {
                                    if let Some(m) = this.lsp_ui.rename_modal.as_mut() {
                                        m.error = Some(err);
                                    }
                                }
                            },
                            Ok(_) => {
                                if let Some(m) = this.lsp_ui.rename_modal.as_mut() {
                                    m.error = Some("语言服务器未返回可重命名的引用".to_owned());
                                }
                            }
                            Err(err) => {
                                if let Some(m) = this.lsp_ui.rename_modal.as_mut() {
                                    m.error = Some(err);
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                if let Some(m) = self.lsp_ui.rename_modal.as_mut() {
                    m.error = Some(err);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn render_problems_drawer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.lsp_ui.problems_open {
            return None;
        }
        let p = self.theme.tokens();
        let (errors, warnings) = self.lsp_ui.diagnostics.counts();
        let entries = self.lsp_ui.diagnostics.all_entries();
        let root = self.root.clone();

        let mut list = div()
            .flex_1()
            .min_h_0()
            .id("project-problems-scroll")
            .overflow_y_scroll()
            .px_3()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1();

        if entries.is_empty() {
            list = list.child(
                div()
                    .py_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("当前工作区暂无 LSP 诊断问题。"),
            );
        } else {
            let mut row_idx = 0usize;
            for (path, items) in entries {
                let rel = gpui_glint::paths::display_relative_path(&path, root.as_deref());
                list = list.child(
                    div()
                        .pt_1()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(format!("{rel} ({})", items.len())),
                );
                for item in items {
                    let target_path = path.to_string_lossy().into_owned();
                    let target_line = item.line + 1;
                    let (badge, badge_color) = match item.severity {
                        DiagnosticSeverity::Error => ("ERR", 0xef4444u32),
                        DiagnosticSeverity::Warning => ("WARN", 0xf59e0bu32),
                        DiagnosticSeverity::Information => ("INFO", 0x3b82f6u32),
                        DiagnosticSeverity::Hint => ("HINT", 0x6b7280u32),
                    };
                    let id = format!("problem-item-{row_idx}");
                    row_idx += 1;
                    list = list.child(
                        div()
                            .id(gpui::SharedString::from(id))
                            .px_2()
                            .py(px(3.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let origin = this.location(cx);
                                this.jump_from(origin, target_path.clone(), Some(target_line), cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(badge_color))
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!("L{}:{}", item.line + 1, item.column + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text))
                                    .child(item.message.replace('\n', " ")),
                            ),
                    );
                }
            }
        }

        Some(
            div()
                .w_full()
                .h(px(190.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .bg(rgb(p.surface))
                .border_t_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(p.border_subtle))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("问题 (Problems)")
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(if errors > 0 {
                                            0xef4444
                                        } else {
                                            p.text_muted
                                        }))
                                        .child(format!("错误 {errors}")),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(if warnings > 0 {
                                            0xf59e0b
                                        } else {
                                            p.text_muted
                                        }))
                                        .child(format!("警告 {warnings}")),
                                ),
                        )
                        .child(
                            div()
                                .id("project-problems-close")
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.lsp_ui.problems_open = false;
                                    cx.notify();
                                }))
                                .child("关闭"),
                        ),
                )
                .child(list),
        )
    }

    pub(super) fn render_lsp_overlays(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut out = Vec::new();
        let p = self.theme.tokens();

        if let Some(info) = &self.lsp_ui.info_popup {
            out.push(
                div()
                    .absolute()
                    .top(px(46.))
                    .right(px(18.))
                    .w(px(440.))
                    .max_h(px(300.))
                    .rounded(px(10.))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(rgb(p.border_subtle))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child(info.title.clone()),
                            )
                            .child(
                                div()
                                    .id("lsp-info-close")
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.lsp_ui.info_popup = None;
                                        cx.notify();
                                    }))
                                    .child("关闭"),
                            ),
                    )
                    .child(
                        div()
                            .id("lsp-info-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_3()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(info.body.clone()),
                    )
                    .into_any_element(),
            );
        }

        if let Some(comp) = &self.lsp_ui.completion_popup {
            let preview = comp.preview.clone();
            let mut rows = div()
                .id("lsp-completion-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_1p5()
                .flex()
                .flex_col()
                .gap(px(2.));
            for (idx, item) in comp.items.iter().enumerate() {
                let insert_text = item.insert_text.clone();
                let preview = preview.clone();
                rows = rows.child(
                    div()
                        .id(gpui::SharedString::from(format!("lsp-comp-{idx}")))
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            preview.update(cx, |view, cx| {
                                view.insert_completion(&insert_text, cx);
                            });
                            this.lsp_ui.completion_popup = None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .px_1()
                                .rounded(px(4.))
                                .bg(rgb(p.surface_subtle))
                                .text_size(px(10.))
                                .text_color(rgb(p.accent))
                                .child(item.kind),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(item.label.clone()),
                        )
                        .when_some(item.detail.clone(), |row, detail| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(detail),
                            )
                        }),
                );
            }
            out.push(
                div()
                    .absolute()
                    .top(px(46.))
                    .right(px(18.))
                    .w(px(380.))
                    .max_h(px(280.))
                    .rounded(px(10.))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .py_1p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(rgb(p.border_subtle))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child(format!("语义补全 ({})", comp.items.len())),
                            )
                            .child(
                                div()
                                    .id("lsp-comp-close")
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.lsp_ui.completion_popup = None;
                                        cx.notify();
                                    }))
                                    .child("关闭"),
                            ),
                    )
                    .child(rows)
                    .into_any_element(),
            );
        }

        if let Some(actions) = &self.lsp_ui.code_action_popup {
            let mut rows = div()
                .id("lsp-code-action-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_1p5()
                .flex()
                .flex_col()
                .gap(px(2.));
            for (idx, action) in actions.items.iter().enumerate() {
                let edit = action.edit.clone();
                let title = action.title.clone();
                rows = rows.child(
                    div()
                        .id(gpui::SharedString::from(format!("lsp-action-{idx}")))
                        .px_2()
                        .py_1p5()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lsp_ui.code_action_popup = None;
                            if let Some(edit) = &edit {
                                match apply_workspace_edit(edit) {
                                    Ok((files, edits)) => {
                                        this.reload_open_clean_files(cx);
                                        this.definition_error = Some(format!(
                                            "已应用「{title}」：{files} 个文件 {edits} 处修改"
                                        ));
                                    }
                                    Err(err) => this.definition_error = Some(err),
                                }
                            } else {
                                this.definition_error =
                                    Some(format!("「{title}」需要命令执行，暂仅支持直接编辑类修复"));
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(action.title.clone()),
                        )
                        .when_some(action.kind.clone(), |row, kind| {
                            row.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(kind),
                            )
                        }),
                );
            }
            out.push(
                div()
                    .absolute()
                    .top(px(46.))
                    .right(px(18.))
                    .w(px(400.))
                    .max_h(px(260.))
                    .rounded(px(10.))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .py_1p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(rgb(p.border_subtle))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child("快速修复 (Quick Fix)"),
                            )
                            .child(
                                div()
                                    .id("lsp-action-close")
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.lsp_ui.code_action_popup = None;
                                        cx.notify();
                                    }))
                                    .child("关闭"),
                            ),
                    )
                    .child(rows)
                    .into_any_element(),
            );
        }

        if let Some(modal) = &self.lsp_ui.rename_modal {
            out.push(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x00000055))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                this.lsp_ui.rename_modal = None;
                                cx.stop_propagation();
                                cx.notify();
                            }
                            "enter" => {
                                this.submit_rename(cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(
                        div()
                            .w(px(380.))
                            .p_4()
                            .rounded(px(12.))
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child("跨文件重命名符号 (F2)"),
                            )
                            .child(modal.input.clone())
                            .when_some(modal.error.clone(), |col, err| {
                                col.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(0xef4444))
                                        .child(err),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        Button::new("取消")
                                            .size(ButtonSize::Small)
                                            .kind(ButtonKind::Ghost)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.lsp_ui.rename_modal = None;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("应用重命名")
                                            .size(ButtonSize::Small)
                                            .kind(ButtonKind::Tinted)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.submit_rename(cx);
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        out
    }
}

fn extract_identifier_at(source: &str, offset: usize) -> Option<String> {
    if source.is_empty() {
        return None;
    }
    let idx = offset.min(source.len());
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = source.as_bytes();
    let probe = if idx < bytes.len() && is_ident(bytes[idx]) {
        idx
    } else if idx > 0 && is_ident(bytes[idx - 1]) {
        idx - 1
    } else {
        return None;
    };
    let mut start = probe;
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = probe + 1;
    while end < bytes.len() && is_ident(bytes[end]) {
        end += 1;
    }
    source.get(start..end).map(ToOwned::to_owned)
}
