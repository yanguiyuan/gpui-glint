//! L2 Feature View for LSP interactive UI:
//! - Floating hover documentation, diagnostics preview & signature help (`info_popup`)
//! - Semantic completion picker, Quick Fix picker & cross-file Rename modal (`popups`)
//! - Bottom Problems drawer (`LspProblemsPanel`, paired thin entity observing `LspView`)
//!
//! Strictly unidirectional data flow:
//! - Host (`ProjectFiles`) owns LSP server processes and pushes snapshots/results down via
//!   `set_*` / `show_*` / `schedule_hover`.
//! - `LspView` emits user intents up via [`LspEvent`], with zero references to `ProjectFiles`.

mod info_popup;
mod popups;
mod problems_panel;
mod rename_dialog;
#[cfg(test)]
mod tests;

pub use info_popup::infer_language_from_path;
pub use rename_dialog::{LspRenameDialog, LspRenameDialogEvent};

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, SharedString,
    Subscription, Task, Window, div, px,
};
use gpui_glint::components::FilePreview;
use gpui_glint::theme::ThemePreset;

use crate::lsp::{
    CodeActionEntry, CompletionEntry, DiagnosticItem, DiagnosticsStore, HoverDocBlock, HoverLink,
    WorkspaceEdit,
};

/// A resolved symbol span inside an open file preview, passed between host and `LspView`.
#[derive(Clone)]
pub struct LspSymbol {
    pub view: Entity<FilePreview>,
    pub path: String,
    pub source: SharedString,
    pub range: Range<usize>,
}

/// Content model for the floating hover / diagnostics / signature-help card.
pub struct LspInfoPopup {
    pub title: String,
    pub package: Option<String>,
    pub signature_lang: Option<String>,
    pub signature_code: Option<String>,
    pub diagnostics: Vec<DiagnosticItem>,
    pub doc_blocks: Vec<HoverDocBlock>,
    pub links: Vec<HoverLink>,
    pub fallback_body: Option<String>,
    pub anchor: Option<gpui::Point<gpui::Pixels>>,
    pub symbol: Option<LspSymbol>,
    pub auto_triggered: bool,
}

pub(super) struct CompletionPopup {
    pub preview: Entity<FilePreview>,
    pub items: Vec<CompletionEntry>,
}

pub(super) struct CodeActionPopup {
    pub items: Vec<CodeActionEntry>,
}

/// Upward events emitted by [`LspView`] for the host workspace to fulfill.
pub enum LspEvent {
    OpenLocation {
        path: String,
        line: usize,
    },
    JumpToDefinition(LspSymbol),
    FindReferences(LspSymbol),
    RequestCodeActions(LspSymbol),
    RequestHoverDoc {
        symbol: LspSymbol,
        anchor: gpui::Point<gpui::Pixels>,
        auto_triggered: bool,
    },
    ApplyCodeAction {
        title: String,
        edit: Option<WorkspaceEdit>,
    },
    SubmitRename {
        path: String,
        source: SharedString,
        offset: usize,
        new_name: String,
    },
}

/// Standalone L2 entity owning all LSP UI state and rendering floating overlays.
pub struct LspView {
    pub(super) theme: ThemePreset,
    pub(super) root: Option<PathBuf>,
    pub(super) diagnostics: DiagnosticsStore,
    pub(super) problems_open: bool,
    pub(super) info_popup: Option<LspInfoPopup>,
    pub(super) info_popup_hovered: bool,
    pub(super) completion_popup: Option<CompletionPopup>,
    pub(super) code_action_popup: Option<CodeActionPopup>,
    pub(super) rename_dialog: Option<Entity<LspRenameDialog>>,
    _rename_subscription: Option<Subscription>,
    pub(super) hover_debounce_task: Option<Task<()>>,
    pub(super) hovered_symbol_key: Option<(String, Range<usize>)>,
}

impl EventEmitter<LspEvent> for LspView {}

impl LspView {
    pub fn new(theme: ThemePreset) -> Self {
        Self {
            theme,
            root: None,
            diagnostics: DiagnosticsStore::default(),
            problems_open: false,
            info_popup: None,
            info_popup_hovered: false,
            completion_popup: None,
            code_action_popup: None,
            rename_dialog: None,
            _rename_subscription: None,
            hover_debounce_task: None,
            hovered_symbol_key: None,
        }
    }

    // --- Push-down setters ---

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        if let Some(dialog) = &self.rename_dialog {
            dialog.update(cx, |dialog, cx| dialog.set_theme(theme, cx));
        }
        cx.notify();
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.root == root {
            return;
        }
        self.root = root;
        cx.notify();
    }

    pub fn set_diagnostics(&mut self, diagnostics: DiagnosticsStore, cx: &mut Context<Self>) {
        self.diagnostics = diagnostics;
        cx.notify();
    }

    pub fn clear_diagnostics(&mut self, cx: &mut Context<Self>) {
        self.diagnostics.clear();
        cx.notify();
    }

    pub fn set_problems_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.problems_open == open {
            return;
        }
        self.problems_open = open;
        cx.notify();
    }

    pub fn toggle_problems(&mut self, cx: &mut Context<Self>) {
        self.problems_open = !self.problems_open;
        cx.notify();
    }

    pub fn show_info_popup(&mut self, popup: LspInfoPopup, cx: &mut Context<Self>) {
        self.completion_popup = None;
        self.code_action_popup = None;
        self.rename_dialog = None;
        self._rename_subscription = None;
        self.info_popup = Some(popup);
        cx.notify();
    }

    pub fn show_completion_popup(
        &mut self,
        preview: Entity<FilePreview>,
        items: Vec<CompletionEntry>,
        cx: &mut Context<Self>,
    ) {
        self.clear_overlays_inner();
        self.completion_popup = Some(CompletionPopup { preview, items });
        cx.notify();
    }

    pub fn show_code_action_popup(
        &mut self,
        items: Vec<CodeActionEntry>,
        cx: &mut Context<Self>,
    ) {
        self.clear_overlays_inner();
        self.code_action_popup = Some(CodeActionPopup { items });
        cx.notify();
    }

    pub fn open_rename_modal(
        &mut self,
        symbol: LspSymbol,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.clear_overlays_inner();
        let theme = self.theme;
        let dialog = cx.new(|cx| LspRenameDialog::new(symbol, theme, window, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &LspRenameDialogEvent, cx| match event {
            LspRenameDialogEvent::Submit {
                path,
                source,
                offset,
                new_name,
            } => {
                cx.emit(LspEvent::SubmitRename {
                    path: path.clone(),
                    source: source.clone(),
                    offset: *offset,
                    new_name: new_name.clone(),
                });
            }
            LspRenameDialogEvent::Cancel => {
                this.rename_dialog = None;
                this._rename_subscription = None;
                cx.notify();
            }
        });
        self.rename_dialog = Some(dialog);
        self._rename_subscription = Some(sub);
        cx.notify();
    }

    pub fn set_rename_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &self.rename_dialog {
            dialog.update(cx, |dialog, cx| dialog.set_error(error, cx));
        }
    }

    pub fn close_rename_modal(&mut self, cx: &mut Context<Self>) {
        if self.rename_dialog.take().is_some() {
            self._rename_subscription = None;
            cx.notify();
        }
    }

    pub fn clear_overlays(&mut self, cx: &mut Context<Self>) {
        self.clear_overlays_inner();
        cx.notify();
    }

    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.clear_overlays_inner();
        self.diagnostics.clear();
        cx.notify();
    }

    fn clear_overlays_inner(&mut self) {
        self.info_popup = None;
        self.info_popup_hovered = false;
        self.hover_debounce_task = None;
        self.hovered_symbol_key = None;
        self.completion_popup = None;
        self.code_action_popup = None;
        self.rename_dialog = None;
        self._rename_subscription = None;
    }

    /// Schedule or dismiss an auto-triggered hover card based on the pointer's current hit.
    pub fn schedule_hover(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        diag_hit: Option<(String, Range<usize>, Vec<DiagnosticItem>)>,
        symbol: Option<LspSymbol>,
        cx: &mut Context<Self>,
    ) {
        if self.is_blocking_auto_hover() {
            return;
        }
        let key = if let Some((path, range, _)) = &diag_hit {
            (path.clone(), range.clone())
        } else if let Some(sym) = &symbol {
            (sym.path.clone(), sym.range.clone())
        } else {
            self.hover_debounce_task = None;
            self.hovered_symbol_key = None;
            if self.info_popup.as_ref().is_some_and(|p| p.auto_triggered) {
                // Brief grace period so the user can move the pointer into the popup card.
                self.hover_debounce_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(240))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.info_popup_hovered
                            && this.info_popup.as_ref().is_some_and(|p| p.auto_triggered)
                        {
                            this.info_popup = None;
                            cx.notify();
                        }
                    });
                }));
            }
            return;
        };
        if self.hovered_symbol_key.as_ref() == Some(&key) {
            return;
        }
        self.hovered_symbol_key = Some(key.clone());
        let anchor = gpui::point(position.x, position.y + px(18.));
        let delay_ms = if diag_hit.is_some() { 220 } else { 450 };
        let diags = diag_hit.map(|(_, _, items)| items).unwrap_or_default();
        self.hover_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.hovered_symbol_key.as_ref() != Some(&key) || this.info_popup_hovered {
                    return;
                }
                if !diags.is_empty() {
                    this.info_popup = Some(LspInfoPopup {
                        title: "问题详情".to_owned(),
                        package: None,
                        signature_lang: None,
                        signature_code: None,
                        diagnostics: diags,
                        doc_blocks: Vec::new(),
                        links: Vec::new(),
                        fallback_body: None,
                        anchor: Some(anchor),
                        symbol: symbol.clone(),
                        auto_triggered: true,
                    });
                    cx.notify();
                    if let Some(sym) = symbol {
                        cx.emit(LspEvent::RequestHoverDoc {
                            symbol: sym,
                            anchor,
                            auto_triggered: true,
                        });
                    }
                } else if let Some(sym) = symbol {
                    cx.emit(LspEvent::RequestHoverDoc {
                        symbol: sym,
                        anchor,
                        auto_triggered: true,
                    });
                }
            });
        }));
    }

    pub fn cancel_hover(&mut self, dismiss_auto_popup: bool, cx: &mut Context<Self>) {
        self.hover_debounce_task = None;
        self.hovered_symbol_key = None;
        if dismiss_auto_popup
            && !self.info_popup_hovered
            && self.info_popup.as_ref().is_some_and(|p| p.auto_triggered)
        {
            self.info_popup = None;
            cx.notify();
        }
    }

    // --- Read-only queries ---

    pub fn diagnostic_counts(&self) -> (usize, usize) {
        self.diagnostics.counts()
    }

    pub fn diagnostics_for_file(&self, canonical_path: &PathBuf) -> &[DiagnosticItem] {
        self.diagnostics.for_file(canonical_path)
    }

    pub fn is_problems_open(&self) -> bool {
        self.problems_open
    }

    pub fn has_active_overlay(&self) -> bool {
        self.info_popup.is_some()
            || self.completion_popup.is_some()
            || self.code_action_popup.is_some()
            || self.rename_dialog.is_some()
    }

    pub fn is_blocking_auto_hover(&self) -> bool {
        self.info_popup_hovered
            || self.completion_popup.is_some()
            || self.code_action_popup.is_some()
            || self.rename_dialog.is_some()
    }

    /// Diagnostics currently shown in an auto-triggered hover card, preserved when hover docs arrive.
    pub fn auto_triggered_diagnostics(&self) -> Vec<DiagnosticItem> {
        self.info_popup
            .as_ref()
            .filter(|p| p.auto_triggered)
            .map(|p| p.diagnostics.clone())
            .unwrap_or_default()
    }
}

impl Render for LspView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(dialog) = &self.rename_dialog {
            return dialog.clone().into_any_element();
        }
        if self.code_action_popup.is_some() {
            return self.render_code_action_popup(cx);
        }
        if self.completion_popup.is_some() {
            return self.render_completion_popup(cx);
        }
        if self.info_popup.is_some() {
            return self.render_info_popup(cx);
        }
        div().into_any_element()
    }
}

/// Paired thin entity for mounting the bottom Problems drawer in a separate layout slot.
/// All state lives in [`LspView`]; this wrapper observes `LspView` and delegates rendering.
pub struct LspProblemsPanel {
    view: Entity<LspView>,
    _subscription: Subscription,
}

impl LspProblemsPanel {
    pub fn new(view: Entity<LspView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _subscription: subscription,
        }
    }
}

impl Render for LspProblemsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.render_problems_panel(cx))
    }
}
