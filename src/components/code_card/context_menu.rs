use super::*;

impl CodeCard {
    pub(super) fn quote_selection(&mut self, _: &QuoteSelection, _: &mut Window, cx: &mut Context<Self>) {
        if self.quote_context && (!self.selected_range.is_empty() || !self.read_only) {
            self.context_menu = None;
            cx.emit(CodeCardEvent::QuoteRequested);
            cx.notify();
        }
    }

    /// Adds a quote action to the selection context menu; the host handles QuoteRequested.
    pub fn quote_context(mut self, enabled: bool) -> Self {
        self.quote_context = enabled;
        self
    }

    /// Set the menu label for the host's quote action.
    pub fn quote_label(mut self, label: impl Into<SharedString>) -> Self {
        self.quote_label = label.into();
        self
    }

    /// Attach plugin/host-contributed context menu actions shown below the quote action.
    pub fn extra_context_actions(mut self, actions: Vec<EditorContextAction>) -> Self {
        self.extra_context_actions = actions;
        self
    }

    /// Update extra context menu actions dynamically on a mounted `CodeCard`.
    pub fn set_extra_context_actions(
        &mut self,
        actions: Vec<EditorContextAction>,
        cx: &mut Context<Self>,
    ) {
        if self.extra_context_actions != actions {
            self.extra_context_actions = actions;
            cx.notify();
        }
    }

    pub(super) fn on_context_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Embedded hosts may provide a domain-specific context menu (e.g.
        // JSONPath picking). Intercept right-click only when opted in.
        if !self.quote_context && !self.history_action && self.split_sync_scroll.is_none() {
            return;
        }
        self.activate_window(window, cx);
        self.menu_symbol = self
            .symbol_handler
            .as_ref()
            .and_then(|_| self.identifier_source_at(event.position))
            .map(|(_, offset)| offset);
        let offset = self.index_for_mouse_position(event.position);
        if !self.selected_range.contains(&offset) {
            self.move_to(offset, cx);
        }
        let items = self.context_menu_entries(cx);
        self.context_menu = None;
        if !crate::components::open_context_popup(items, event.position, window, cx) {
            self.context_menu = Some((window.window_handle().window_id(), event.position));
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn apply_text_transform(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only || self.selected_range.is_empty() {
            return;
        }
        let range = self.selected_range.clone();
        let Some(selected) = self.content.get(range.clone()) else {
            return;
        };
        let Ok(formatted) = crate::text_transform::apply(id, selected) else {
            return;
        };
        if formatted == selected {
            return;
        }
        self.remember();
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            formatted,
            &self.content[range.end..]
        )
        .into();
        let end = range.start + formatted.len();
        self.selected_range = range.start..end;
        self.marked_range = None;
        self.changed(cx);
    }

    pub(super) fn context_menu_entries(&self, cx: &Context<Self>) -> Vec<crate::components::PopupMenuEntry> {
        use crate::components::{PopupMenuAction, PopupMenuEntry};

        let selected = !self.selected_range.is_empty();
        let mut items = vec![
            PopupMenuAction::in_context("code-card-copy", "复制", cx, |this, window, cx| {
                this.copy(&Copy, window, cx);
                this.context_menu = None;
                cx.notify();
            })
            .enabled(selected)
            .command_key('c')
            .into(),
        ];
        if self.quote_context {
            items.push(
                PopupMenuAction::in_context(
                    "code-card-quote",
                    self.quote_label.clone(),
                    cx,
                    |this, window, cx| this.quote_selection(&QuoteSelection, window, cx),
                )
                .enabled(selected || !self.read_only)
                .into(),
            );
            for action in &self.extra_context_actions {
                let action_id = action.id.clone();
                let menu_id = SharedString::from(format!("code-card-extra-{action_id}"));
                let enabled = !action.requires_selection || selected;
                items.push(
                    PopupMenuAction::in_context(menu_id, action.label.clone(), cx, move |this, _, cx| {
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::CustomActionRequested(action_id.clone()));
                        cx.notify();
                    })
                    .enabled(enabled)
                    .into(),
                );
            }
        }
        if let (Some(handler), Some(offset)) = (&self.symbol_handler, self.menu_symbol) {
            items.push(PopupMenuEntry::Separator);
            for (id, label, action) in [
                ("code-card-definition", "转到定义", SymbolAction::Definition),
                ("code-card-implementation", "转到实现", SymbolAction::Implementation),
                ("code-card-references", "查看引用", SymbolAction::References),
                ("code-card-call-hierarchy", "查看调用层级", SymbolAction::CallHierarchy),
                ("code-card-hover", "查看类型文档 (Ctrl+Q)", SymbolAction::Hover),
                ("code-card-signature", "查看函数签名 (Ctrl+P)", SymbolAction::SignatureHelp),
                ("code-card-completion", "语义补全 (Ctrl+Space)", SymbolAction::Completion),
                ("code-card-rename", "重命名符号 (F2)", SymbolAction::Rename),
                ("code-card-code-action", "快速修复 (Alt+Enter)", SymbolAction::CodeAction),
            ] {
                let handler = handler.clone();
                let source = self.content.clone();
                items.push(
                    PopupMenuAction::in_context(id, label, cx, move |this, _, cx| {
                        this.context_menu = None;
                        if this.content == source && source.is_char_boundary(offset) {
                            handler(action, source.clone(), offset, cx);
                        }
                        cx.notify();
                    })
                    .into(),
                );
            }
        }
        if self.can_format() {
            items.push(
                PopupMenuAction::in_context("code-card-format", "格式化", cx, |this, _, cx| {
                    this.format_document(cx);
                })
                .into(),
            );
        }
        if !self.read_only
            && selected
            && let Some(selected_text) = self.content.get(self.selected_range.clone())
        {
            let transforms = crate::text_transform::list_for_text(selected_text);
            if !transforms.is_empty() {
                items.push(PopupMenuEntry::Separator);
                for transform in transforms {
                    let transform_id = transform.id.clone();
                    let action_id = format!("code-card-transform-{}", transform.id);
                    items.push(
                        PopupMenuAction::in_context(
                            action_id,
                            transform.title,
                            cx,
                            move |this, _, cx| {
                                this.context_menu = None;
                                this.apply_text_transform(&transform_id, cx);
                            },
                        )
                        .into(),
                    );
                }
            }
        }
        items.extend([
            PopupMenuEntry::Separator,
            PopupMenuAction::in_context(
                "code-card-select-all",
                "全选",
                cx,
                |this, window, cx| {
                    this.select_all(&SelectAll, window, cx);
                    this.context_menu = None;
                    cx.notify();
                },
            )
            .command_key('a')
            .into(),
        ]);
        if self.history_action {
            items.extend([
                PopupMenuEntry::Separator,
                PopupMenuAction::in_context(
                    "code-card-history",
                    "查看文件改动历史",
                    cx,
                    |this, _, cx| {
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::HistoryRequested);
                        cx.notify();
                    },
                )
                .into(),
            ]);
        }
        if let Some(enabled) = self.split_sync_scroll {
            let label = if enabled {
                "✓ 同步滚动"
            } else {
                "同步滚动"
            };
            items.extend([
                PopupMenuEntry::Separator,
                PopupMenuAction::in_context(
                    "code-card-sync-scroll",
                    label,
                    cx,
                    move |this, _, cx| {
                        let next = !enabled;
                        this.split_sync_scroll = Some(next);
                        this.context_menu = None;
                        cx.emit(CodeCardEvent::SyncScrollToggled(next));
                        cx.notify();
                    },
                )
                .into(),
            ]);
        }
        items
    }

    pub(super) fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let (owner, position) = self.context_menu?;
        if owner != window.window_handle().window_id() {
            return None;
        }
        let theme = self.reference_theme(cx);
        let menu =
            crate::components::context_menu_surface_with_preferences("code-card-context-menu", theme, 220., cx)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }))
                .children(
                    self.context_menu_entries(cx)
                        .into_iter()
                        .map(|entry| entry.render(theme)),
                );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }
}
