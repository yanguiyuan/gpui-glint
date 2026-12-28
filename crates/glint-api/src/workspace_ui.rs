//! Standalone L2 workspace management dialog (`WorkspaceDialog`).
//!
//! Renders the workspace list, create/rename form, delete confirmation, and
//! transfer entry buttons without referencing `Workbench`. All host lifecycle
//! mutations (switching, creating, renaming, deleting, opening transfer) are
//! emitted up via `WorkspaceDialogEvent`.

use super::*;
use gpui::EventEmitter;

pub(crate) enum WorkspaceDialogEvent {
    Switch(String),
    Submit { name: String, edit: Option<String> },
    ConfirmDelete(String),
    OpenTransfer(workspace_transfer_ui::Mode),
    Close,
}

pub(crate) struct WorkspaceDialog {
    theme: ThemePreset,
    current_id: String,
    pub(crate) list: Vec<storage::WorkspaceInfo>,
    pub(crate) show: bool,
    pub(crate) name_input: Entity<TextEntry>,
    pub(crate) edit: Option<String>,
    pub(crate) delete: Option<String>,
    pub(crate) error: Option<String>,
    pending_focus_input: bool,
}

impl EventEmitter<WorkspaceDialogEvent> for WorkspaceDialog {}

impl WorkspaceDialog {
    pub(crate) fn new(
        current_id: String,
        list: Vec<storage::WorkspaceInfo>,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            TextEntry::new(cx, "工作区名称".to_owned(), String::new())
                .font_size(12.)
                .theme(theme)
        });
        Self {
            theme,
            current_id,
            list,
            show: false,
            name_input,
            edit: None,
            delete: None,
            error: None,
            pending_focus_input: false,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.name_input
            .update(cx, |entry, cx| entry.set_theme(theme, cx));
        cx.notify();
    }

    pub(crate) fn is_open(&self) -> bool {
        self.show
    }

    pub(crate) fn current_label(&self) -> String {
        self.list
            .iter()
            .find(|w| w.id == self.current_id)
            .map(|w| w.name.clone())
            .unwrap_or_else(|| "工作区".into())
    }

    pub(crate) fn open(
        &mut self,
        current_id: String,
        list: Result<Vec<storage::WorkspaceInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        self.current_id = current_id;
        match list {
            Ok(list) => {
                self.list = list;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        self.show = true;
        self.edit = None;
        self.delete = None;
        self.name_input
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.pending_focus_input = true;
        cx.notify();
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.show = false;
        self.pending_focus_input = false;
        cx.notify();
    }

    pub(crate) fn sync_list(
        &mut self,
        current_id: String,
        list: Vec<storage::WorkspaceInfo>,
        clear_edit: bool,
        clear_delete: bool,
        cx: &mut Context<Self>,
    ) {
        self.current_id = current_id;
        self.list = list;
        if clear_edit {
            self.edit = None;
            self.name_input
                .update(cx, |entry, cx| entry.set_value("", cx));
        }
        if clear_delete {
            self.delete = None;
        }
        cx.notify();
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn is_name_focused(&self, window: &Window, cx: &App) -> bool {
        self.name_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }

    pub(crate) fn trigger_submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().to_owned();
        let edit = self.edit.clone();
        cx.emit(WorkspaceDialogEvent::Submit { name, edit });
    }
}

impl Render for WorkspaceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.show {
            return div().into_any_element();
        }
        if self.pending_focus_input {
            self.pending_focus_input = false;
            window.focus(&self.name_input.read(cx).focus_handle(cx), cx);
        }
        let p = self.theme.palette();
        let mut list = div()
            .id("workspace-list")
            .max_h(px(260.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        for workspace in &self.list {
            let id = workspace.id.clone();
            let edit_id = id.clone();
            let delete_id = id.clone();
            let name = workspace.name.clone();
            let selected = id == self.current_id;
            let mut row = div()
                .id(format!("workspace-row-{id}"))
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .bg(rgb(if selected { p.accent_tint } else { p.panel }))
                .child(
                    div()
                        .id(format!("switch-{id}"))
                        .debug_selector({
                            let id = id.clone();
                            move || format!("switch-{id}")
                        })
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(div().text_size(px(12.)).truncate().child(name.clone()))
                        .when(selected || workspace.id == "default", |row| {
                            row.child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if selected && workspace.id == "default" {
                                        "当前 · 默认工作区"
                                    } else if selected {
                                        "当前工作区"
                                    } else {
                                        "默认工作区"
                                    }),
                            )
                        })
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(WorkspaceDialogEvent::Switch(id.clone()));
                        })),
                )
                .child(
                    Button::new("重命名")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .debug_selector({
                            let id = edit_id.clone();
                            move || format!("rename-workspace-{id}")
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit = Some(edit_id.clone());
                            this.delete = None;
                            this.error = None;
                            this.name_input
                                .update(cx, |e, cx| e.set_value(name.clone(), cx));
                            window.focus(&this.name_input.read(cx).focus_handle(cx), cx);
                            cx.notify();
                        })),
                );
            row = row.child(
                Button::new("删除")
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .when(self.list.len() <= 1, |button| button.disabled())
                    .render()
                    .debug_selector({
                        let id = delete_id.clone();
                        move || format!("delete-workspace-{id}")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.list.len() <= 1 {
                            return;
                        }
                        this.delete = Some(delete_id.clone());
                        this.error = None;
                        cx.notify();
                    })),
            );
            list = list.child(row);
        }
        let mut form = div()
            .id("workspace-dialog")
            .debug_selector(|| "workspace-dialog".into())
            .flex()
            .flex_col()
            .gap_4()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("工作区"),
                    )
                    .child(
                        Button::new("关闭")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show = false;
                                cx.emit(WorkspaceDialogEvent::Close);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("按项目隔离请求、环境、版本与历史，切换前自动保存。"),
            )
            .child(list);
        form = form.child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("导入工作区")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "open-workspace-import".into())
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(WorkspaceDialogEvent::OpenTransfer(
                                workspace_transfer_ui::Mode::Import,
                            ));
                        })),
                )
                .child(
                    Button::new("导出当前工作区")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "open-workspace-export".into())
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(WorkspaceDialogEvent::OpenTransfer(
                                workspace_transfer_ui::Mode::Export,
                            ));
                        })),
                ),
        );
        if let Some(id) = self.delete.clone() {
            let name = self
                .list
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.name.as_str())
                .unwrap_or("");
            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(rgb(p.panel))
                    .rounded(px(8.))
                    .child(format!(
                        "删除“{name}”及其中所有请求、环境和历史？此操作无法撤销。"
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("确认删除")
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "confirm-delete-workspace".into())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkspaceDialogEvent::ConfirmDelete(id.clone()));
                                    })),
                            )
                            .child(
                                Button::new("取消")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "cancel-delete-workspace".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        form = form
            .child(
                div()
                    .text_size(px(12.))
                    .child(if self.edit.is_some() {
                        "重命名工作区"
                    } else {
                        "新建工作区"
                    }),
            )
            .child(self.name_input.clone());
        if let Some(error) = &self.error {
            form = form.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(error.clone()),
            );
        }
        form = form.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .when(self.edit.is_some(), |row| {
                    row.child(
                        Button::new("取消重命名")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edit = None;
                                this.name_input
                                    .update(cx, |e, cx| e.set_value("", cx));
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new(if self.edit.is_some() {
                        "保存名称"
                    } else {
                        "创建并切换"
                    })
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "submit-workspace".into())
                    .on_click(cx.listener(|this, _, _, cx| this.trigger_submit(cx))),
                ),
        );
        Dialog::new("workspace_ui-modal", form)
            .focus_handles([self.name_input.read(cx).focus_handle(cx)])
            .theme(self.theme)
            .width(520.)
            .priority(120)
            .on_close(cx.listener(|this, _, _, cx| {
                this.show = false;
                cx.emit(WorkspaceDialogEvent::Close);
                cx.notify();
            }))
            .render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn switcher_creates_isolates_and_restores_unsaved_request_drafts(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |e, cx| e.set_value("原项目", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.body
                .update(cx, |e, cx| e.set_content("unsaved body", cx));
            host
        });
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("workspace-dialog").is_some());
        host.update(window, |host, cx| {
            let input = host.workspaces.read(cx).name_input.clone();
            input.update(cx, |e, cx| e.set_value("项目 B", cx));
        });
        let submit = window.debug_bounds("submit-workspace").unwrap();
        window.simulate_click(submit.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("workspace-dialog").is_none());
        let (second_id, second_namespace) = host.update(window, |host, cx| {
            assert!(host.workspace.is_empty());
            assert!(host.workspace.collections.is_empty());
            assert_eq!(host.workspace.environment_names(), ["不使用环境"]);
            assert_eq!(host.workspace_label(cx), "项目 B");
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |e, cx| e.set_value("另一个项目", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.body.update(cx, |e, cx| e.set_content("B body", cx));
            (
                host.workspace.storage.workspace_id.clone(),
                host.oauth_namespace.clone(),
            )
        });
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let original = window.debug_bounds("switch-default").unwrap();
        window.simulate_click(original.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspace_id, "default");
            assert_eq!(host.workspace.collections[0].collection, "原项目");
            assert_eq!(host.snapshot(cx).body, "unsaved body");
            assert_ne!(host.oauth_namespace, second_namespace);
            // A live transport must prevent replacement of its workspace/editor state.
            host.ws.active = true;
        });
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let second = window
            .debug_bounds(Box::leak(format!("switch-{second_id}").into_boxed_str()))
            .unwrap();
        window.simulate_click(second.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspace_id, "default");
            assert!(
                host.workspaces
                    .read(cx)
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("先结束")
            );
            assert!(host.workspaces.read(cx).show);
            host.ws.active = false;
        });
        let second = window
            .debug_bounds(Box::leak(format!("switch-{second_id}").into_boxed_str()))
            .unwrap();
        window.simulate_click(second.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspace_id, second_id);
            assert_eq!(host.snapshot(cx).body, "B body");
            assert_eq!(host.workspace.collections[0].collection, "另一个项目");
        });
        let mut reopened = storage::Store::open(&path).unwrap();
        assert_eq!(reopened.workspace_id, second_id);
        assert_eq!(reopened.load().unwrap().requests[0].draft.body, "B body");
    }

    #[gpui::test]
    fn hidden_environment_drafts_validate_atomically_and_save_all_environments(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        host.update(cx, |host, cx| {
            for name in ["A", "B"] {
                let mut variables = EnvironmentVariables::default();
                variables.save(None, "host", "original", false).unwrap();
                host.workspace
                    .environments
                    .push(crate::workspace_service::EnvironmentEntry {
                        name: name.into(),
                        variables,
                    });
            }
            host.reset_variable_rows(cx);
            let row1 = host.variables.read(cx).rows[1][0].clone();
            let row2 = host.variables.read(cx).rows[2][0].clone();
            row1.value.update(cx, |e, cx| e.set_value("edited A", cx));
            row2.name.update(cx, |e, cx| e.set_value("", cx));
            row2.value.update(cx, |e, cx| e.set_value("edited B", cx));
            assert!(host.page != crate::Page::Environments);
            assert!(host.save_workspace_environment_drafts(cx).is_err());
            assert_eq!(host.variables.read(cx).editing_environment_index(), 0);
            assert_eq!(
                host.workspace.environments[1].variables.variables[0].value,
                "original"
            );
            row2.name.update(cx, |e, cx| e.set_value("host", cx));
            host.save_workspace_environment_drafts(cx).unwrap();
            assert!(!host.has_unsaved_environment(cx));
            assert_eq!(
                host.workspace.environments[1].variables.variables[0].value,
                "edited A"
            );
            assert_eq!(
                host.workspace.environments[2].variables.variables[0].value,
                "edited B"
            );
            host.persist(cx);
            assert!(host.workspace.storage_error.is_none());
        });
        let data = storage::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(data.variables[1].variables[0].value, "edited A");
        assert_eq!(data.variables[2].variables[0].value, "edited B");
    }

    #[gpui::test]
    fn save_failure_keeps_current_workspace_and_does_not_create_another(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("test.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(window,|host,cx| {
            host.workspace.storage_dirty=true;
            host.persist(cx);
            host.workspace.storage.connection.execute_batch("CREATE TRIGGER reject_workspace_save BEFORE UPDATE ON workspace BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
            host.workspace
                .environments
                .push(crate::workspace_service::EnvironmentEntry {
                    name: "unsaved".into(),
                    variables: EnvironmentVariables::default(),
                });
            host.reset_variable_rows(cx);
            host.workspace.storage_dirty=true;
        });
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let input = host.workspaces.read(cx).name_input.clone();
            input.update(cx, |e, cx| e.set_value("B", cx));
        });
        let submit = window.debug_bounds("submit-workspace").unwrap();
        window.simulate_click(submit.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspace_id, "default");
            assert_eq!(host.workspace.storage.workspaces().unwrap().len(), 1);
            assert!(
                host.workspaces
                    .read(cx)
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("保存失败")
            );
            assert!(host.workspace.storage_dirty);
        });
    }

    #[gpui::test]
    fn workspace_management_renames_and_confirms_deletion(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::Store::open(&dir.path().join("test.sqlite3")).unwrap();
        let other_id = store.create_workspace("临时工作区").unwrap();
        let (host, window) = cx.add_window_view(|_, cx| Workbench::with_store(store, cx));
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let rename = window.debug_bounds("rename-workspace-default").unwrap();
        window.simulate_click(rename.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let input = host.workspaces.read(cx).name_input.clone();
            input.update(cx, |e, cx| e.set_value("我的项目", cx));
        });
        let submit = window.debug_bounds("submit-workspace").unwrap();
        window.simulate_click(submit.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace_label(cx), "我的项目")
        });
        let rename = window
            .debug_bounds(Box::leak(
                format!("rename-workspace-{other_id}").into_boxed_str(),
            ))
            .unwrap();
        window.simulate_click(rename.center(), gpui::Modifiers::default());
        let delete = window
            .debug_bounds(Box::leak(
                format!("delete-workspace-{other_id}").into_boxed_str(),
            ))
            .unwrap();
        window.simulate_click(delete.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspaces().unwrap().len(), 2);
            assert_eq!(
                host.workspaces.read(cx).delete.as_deref(),
                Some(other_id.as_str())
            );
        });
        let confirm = window.debug_bounds("confirm-delete-workspace").unwrap();
        window.simulate_click(confirm.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspaces().unwrap().len(), 1);
            let dialog = host.workspaces.read(cx);
            assert!(dialog.edit.is_none());
            assert!(dialog.delete.is_none());
            assert!(dialog.error.is_none());
        });
    }

    #[gpui::test]
    fn deleting_current_default_requires_confirmation_and_preserves_last_workspace(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let mut store = storage::Store::open(&path).unwrap();
        let other_id = store.create_workspace("保留工作区").unwrap();
        let (host, window) = cx.add_window_view(|_, cx| Workbench::with_store(store, cx));
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        for confirm in [false, true] {
            let delete = window.debug_bounds("delete-workspace-default").unwrap();
            window.simulate_click(delete.center(), gpui::Modifiers::default());
            host.update(window, |h, _| {
                assert_eq!(h.workspace.storage.workspace_id, "default");
                assert_eq!(h.workspace.storage.workspaces().unwrap().len(), 2);
            });
            let action = window
                .debug_bounds(if confirm {
                    "confirm-delete-workspace"
                } else {
                    "cancel-delete-workspace"
                })
                .unwrap();
            window.simulate_click(action.center(), gpui::Modifiers::default());
        }
        host.update(window, |h, cx| {
            assert_eq!(h.workspace.storage.workspace_id, other_id);
            let dialog = h.workspaces.read(cx);
            assert_eq!(dialog.list.len(), 1);
            assert!(dialog.error.is_none());
            assert!(dialog.delete.is_none());
        });
        let selector: &'static str =
            Box::leak(format!("delete-workspace-{other_id}").into_boxed_str());
        let delete = window.debug_bounds(selector).unwrap();
        window.simulate_click(delete.center(), gpui::Modifiers::default());
        host.update(window, |h, cx| {
            assert!(h.workspaces.read(cx).delete.is_none());
            // Also reject a stale confirmation and a direct storage call.
            assert!(h.workspace.storage.delete_workspace(&other_id).is_err());
            h.workspaces.update(cx, |d, cx| {
                d.delete = Some(other_id.clone());
                cx.notify();
            });
        });
        let confirm = window.debug_bounds("confirm-delete-workspace").unwrap();
        window.simulate_click(confirm.center(), gpui::Modifiers::default());
        host.update(window, |h, cx| {
            assert!(
                h.workspaces
                    .read(cx)
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("至少保留一个工作区")
            );
            assert_eq!(h.workspace.storage.workspaces().unwrap().len(), 1);
        });
        let reopened = storage::Store::open(&path).unwrap();
        assert_eq!(reopened.workspace_id, other_id);
        assert_eq!(reopened.workspaces().unwrap().len(), 1);
        assert!(
            reopened
                .workspaces()
                .unwrap()
                .iter()
                .all(|w| w.id != "default")
        );
    }

    #[gpui::test]
    fn invalid_names_and_escape_keep_workspace_unchanged(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(
                storage::Store::open(&dir.path().join("test.sqlite3")).unwrap(),
                cx,
            )
        });
        let trigger = window.debug_bounds("workspace-switcher").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        let submit = window.debug_bounds("submit-workspace").unwrap();
        window.simulate_click(submit.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.workspace.storage.workspace_id, "default");
            assert!(host.workspaces.read(cx).error.is_some());
            assert_eq!(host.workspaces.read(cx).list.len(), 1);
        });
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("workspace-dialog").is_none());
    }
}
