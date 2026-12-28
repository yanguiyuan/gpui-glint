//! Document tab activation, closing, and tab context-menu actions for ProjectFiles.

use super::*;

impl ProjectFiles {
    pub(super) fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tab_menu = None;
        self.clear_definition_hover(cx);
        self.definition_task = None;
        self.definition_error = None;
        self.active = Some(index);
        self.format_task = None;
        self.warm_definitions(cx);
        if matches!(self.documents[index].view, DocumentView::File(_)) {
            let path = self.documents[index].path.clone();
            self.recent_files.retain(|p| p != &path);
            self.recent_files.insert(0, path.clone());
            if self.recent_files.len() > 40 {
                self.recent_files.truncate(40);
            }
            self.tree.update(cx, |view, cx| {
                view.set_selected_path(path, cx)
            });
        }
        self.update_active_previews(cx);
        cx.notify();
    }

    pub(super) fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        self.close_documents(|candidate| candidate == index, index, cx);
    }

    pub(super) fn close_documents(
        &mut self,
        mut should_close: impl FnMut(usize) -> bool,
        fallback: usize,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        self.clear_definition_hover(cx);
        let selected_id = self.active.map(|index| self.documents[index].id);
        let mut index = 0;
        self.documents.retain(|document| {
            let close = should_close(index);
            index += 1;
            if close && let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| view.set_active(false, cx));
            }
            !close
        });
        self.active = selected_id.and_then(|id| {
            let last = self.documents.len().checked_sub(1)?;
            Some(
                self.documents
                    .iter()
                    .position(|doc| doc.id == id)
                    .unwrap_or(fallback.min(last)),
            )
        });
        if let Some(index) = self.active {
            self.activate(index, cx);
        }
        cx.notify();
    }

    pub(super) fn close_tabs_around(&mut self, tab: u64, mode: CloseTabs, cx: &mut Context<Self>) {
        let Some(anchor) = self
            .documents
            .iter()
            .position(|document| document.id == tab)
        else {
            return;
        };
        let fallback = match mode {
            CloseTabs::Others | CloseTabs::Left => 0,
            CloseTabs::Right => anchor,
        };
        self.close_documents(
            |index| match mode {
                CloseTabs::Others => index != anchor,
                CloseTabs::Left => index < anchor,
                CloseTabs::Right => index > anchor,
            },
            fallback,
            cx,
        );
    }

    pub(super) fn tab_menu_entries(&self, tab: u64, cx: &Context<Self>) -> Option<Vec<PopupMenuEntry>> {
        let anchor = self
            .documents
            .iter()
            .position(|document| document.id == tab)?;
        let features = crate::settings::active_feature_toggles(cx);
        let mut entries: Vec<PopupMenuEntry> = Vec::new();
        if features.split_editor && matches!(self.documents[anchor].view, DocumentView::File(_)) {
            let split_path = self.documents[anchor].path.clone();
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-split-right",
                    "向右拆分",
                    cx,
                    move |this, _, cx| {
                        this.split_file_right(split_path.clone(), cx);
                    },
                )
                .into(),
            );
        }
        if features.ai_editor_actions && self.bridge.is_some() {
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-send-to-chat",
                    "发送到对话",
                    cx,
                    move |this, _, cx| {
                        this.send_document_tab_to_chat(tab, cx);
                    },
                )
                .into(),
            );
            entries.push(PopupMenuEntry::Separator);
        }
        if matches!(self.documents[anchor].view, DocumentView::File(_)) {
            let blame_on = self.p2.blame_enabled;
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-symbol-outline",
                    "符号大纲",
                    cx,
                    |this, window, cx| {
                        this.open_symbol_outline_picker(window, cx);
                    },
                )
                .detail("Ctrl+F12")
                .into(),
            );
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-blame-toggle",
                    "行内 Git Blame",
                    cx,
                    |this, _, cx| {
                        this.toggle_git_blame(cx);
                    },
                )
                .checked(blame_on)
                .into(),
            );
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-local-history",
                    "本地历史",
                    cx,
                    |this, _, cx| {
                        this.toggle_local_history_panel(cx);
                    },
                )
                .checked(self.branch_history.history_panel_open)
                .into(),
            );
            entries.push(PopupMenuEntry::Separator);
        }
        entries.extend(
            [
                (
                    "project-tab-close-others",
                    "关闭其他标签页",
                    CloseTabs::Others,
                    self.documents.len() > 1,
                ),
                (
                    "project-tab-close-left",
                    "关闭左侧标签页",
                    CloseTabs::Left,
                    anchor > 0,
                ),
                (
                    "project-tab-close-right",
                    "关闭右侧标签页",
                    CloseTabs::Right,
                    anchor + 1 < self.documents.len(),
                ),
            ]
            .into_iter()
            .map(|(id, label, mode, enabled)| {
                PopupMenuAction::in_context(id, label, cx, move |this, _, cx| {
                    this.close_tabs_around(tab, mode, cx);
                })
                .enabled(enabled)
                .into()
            }),
        );
        Some(entries)
    }

    pub(super) fn send_document_tab_to_chat(&self, tab: u64, cx: &mut Context<Self>) {
        let Some(bridge) = self.bridge.clone() else {
            return;
        };
        let Some(document) = self.documents.iter().find(|doc| doc.id == tab) else {
            return;
        };
        let display_path =
            gpui_glint::paths::display_relative_path(&document.path, self.root.as_deref());
        let (label, content) = match &document.view {
            DocumentView::File(_) => {
                let name = Path::new(&document.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.txt")
                    .to_owned();
                let body = std::fs::read_to_string(&document.path)
                    .ok()
                    .filter(|s| s.len() <= 64 * 1024)
                    .map(|s| format!("文件：{display_path}\n\n```\n{s}\n```"))
                    .unwrap_or_else(|| format!("文件：{display_path}"));
                (name, body)
            }
            DocumentView::Diff(diff) => {
                let name = Path::new(&diff.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("diff")
                    .to_owned();
                let body = format!("变更对比（{}）：{display_path}", diff.commit);
                (format!("{name}.diff"), body)
            }
            DocumentView::Conflict { .. } => {
                let name = Path::new(&document.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("conflict")
                    .to_owned();
                (name, format!("合并冲突文件：{display_path}"))
            }
        };
        cx.defer(move |cx| {
            bridge.send_context_to_chat(label, content, cx);
        });
    }

    pub(super) fn editor_tools_menu_entries(&self, cx: &Context<Self>) -> Vec<PopupMenuEntry> {
        let (errs, warns) = self.lsp_ui.diagnostics.counts();
        let problems_label = if errs > 0 || warns > 0 {
            format!("问题面板 ({errs}/{warns})")
        } else {
            "问题面板".to_owned()
        };
        let test_count = self
            .active_file_tests(cx)
            .map(|(_, t)| t.len())
            .unwrap_or(0);
        let test_label = if test_count > 0 {
            format!("单测运行器 ({test_count})")
        } else {
            "单测运行器".to_owned()
        };
        let split_enabled = crate::settings::active_feature_toggles(cx).split_editor;
        let split_active = self.split_pane.is_some();
        let active_path_for_split = self
            .active
            .and_then(|idx| self.documents.get(idx))
            .map(|doc| doc.path.clone());

        let mut entries: Vec<PopupMenuEntry> = vec![
            PopupMenuAction::in_context(
                "editor-tool-symbol-outline",
                "符号大纲",
                cx,
                |this, window, cx| {
                    this.open_symbol_outline_picker(window, cx);
                },
            )
            .detail("Ctrl+F12")
            .into(),
            PopupMenuAction::in_context(
                "editor-tool-problems",
                problems_label,
                cx,
                |this, _, cx| {
                    this.lsp_ui.problems_open = !this.lsp_ui.problems_open;
                    cx.notify();
                },
            )
            .checked(self.lsp_ui.problems_open)
            .into(),
            PopupMenuAction::in_context(
                "editor-tool-tests",
                test_label,
                cx,
                |this, _, cx| {
                    this.p2.test_panel_open = !this.p2.test_panel_open;
                    cx.notify();
                },
            )
            .checked(self.p2.test_panel_open)
            .into(),
            PopupMenuAction::in_context(
                "editor-tool-blame",
                "行内 Git Blame",
                cx,
                |this, _, cx| {
                    this.toggle_git_blame(cx);
                },
            )
            .checked(self.p2.blame_enabled)
            .into(),
            PopupMenuEntry::Separator,
            PopupMenuAction::in_context(
                "editor-tool-branch",
                "分支管理",
                cx,
                |this, _, cx| {
                    this.toggle_branch_panel(cx);
                },
            )
            .checked(self.branch_history.branch_panel_open)
            .into(),
            PopupMenuAction::in_context(
                "editor-tool-local-history",
                "本地历史 (Local History)",
                cx,
                |this, _, cx| {
                    this.toggle_local_history_panel(cx);
                },
            )
            .checked(self.branch_history.history_panel_open)
            .into(),
        ];
        if split_enabled {
            entries.push(PopupMenuEntry::Separator);
            let label = if split_active {
                "关闭右侧分屏"
            } else {
                "向右拆分编辑器"
            };
            entries.push(
                PopupMenuAction::in_context("editor-tool-split", label, cx, move |this, _, cx| {
                    if this.split_pane.is_some() {
                        this.close_split_pane(cx);
                    } else if let Some(path) = active_path_for_split.clone() {
                        this.split_file_right(path, cx);
                    }
                })
                .enabled(split_active || self.active.is_some())
                .into(),
            );
        }
        entries
    }

    pub(super) fn editor_tools_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let (position, focus) = self.editor_tools_menu.as_ref()?;
        let items = self.editor_tools_menu_entries(cx);
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "project-editor-tools-overlay",
            self.theme,
            224.,
            cx,
        )
        .track_focus(focus)
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.editor_tools_menu = None;
            cx.notify();
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                this.editor_tools_menu = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .children(items.into_iter().map(|entry| entry.render(self.theme)));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(*position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    pub(super) fn tab_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.tab_menu.as_ref()?;
        if state.window != window.window_handle().window_id() {
            return None;
        }
        let items = self.tab_menu_entries(state.tab, cx)?;
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "project-document-tab-menu",
            self.theme,
            196.,
            cx,
        )
        .track_focus(&state.focus)
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.tab_menu = None;
            cx.notify();
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                this.tab_menu = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .children(items.into_iter().map(|entry| entry.render(self.theme)));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

}
