//! Standalone L2 workspace import/export dialog (`WorkspaceTransferDialog`).
//!
//! Renders the section checklist, archive metadata, and import name input
//! without referencing `Workbench` or `storage::Store`. All file picking,
//! archive building, and workspace import/export orchestration is handled by
//! `workspace_host.rs` in response to `WorkspaceTransferEvent`.

use super::workspace_transfer::{Archive, Contents, Section};
use super::*;
use gpui::EventEmitter;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Import,
    Export,
}

pub(crate) struct TransferDialogState {
    pub(crate) mode: Mode,
    pub(crate) selected: Contents,
    pub(crate) archive: Option<Arc<Archive>>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) error: Option<String>,
}

pub(crate) enum WorkspaceTransferEvent {
    ChooseArchive,
    Export {
        selected: Contents,
    },
    Import {
        archive: Arc<Archive>,
        selected: Contents,
        name: String,
    },
    Close,
}

pub(crate) struct WorkspaceTransferDialog {
    theme: ThemePreset,
    current_label: String,
    pub(crate) dialog: Option<TransferDialogState>,
    pub(crate) transfer_name: Entity<TextEntry>,
    pub(crate) busy: bool,
}

impl EventEmitter<WorkspaceTransferEvent> for WorkspaceTransferDialog {}

impl WorkspaceTransferDialog {
    pub(crate) fn new(theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        let transfer_name = cx.new(|cx| {
            TextEntry::new(cx, "导入后的工作区名称".to_owned(), String::new())
                .font_size(12.)
                .theme(theme)
        });
        Self {
            theme,
            current_label: "工作区".into(),
            dialog: None,
            transfer_name,
            busy: false,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.transfer_name
            .update(cx, |entry, cx| entry.set_theme(theme, cx));
        cx.notify();
    }

    pub(crate) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(crate) fn open(
        &mut self,
        mode: Mode,
        current_label: String,
        cx: &mut Context<Self>,
    ) {
        self.current_label = current_label;
        self.dialog = Some(TransferDialogState {
            mode,
            selected: Contents::all(),
            archive: None,
            path: None,
            error: None,
        });
        self.transfer_name
            .update(cx, |entry, cx| entry.set_value("", cx));
        cx.notify();
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.dialog = None;
        cx.notify();
    }

    pub(crate) fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if busy && let Some(dialog) = &mut self.dialog {
            dialog.error = None;
        }
        cx.notify();
    }

    pub(crate) fn set_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.dialog {
            dialog.error = Some(error);
        }
        cx.notify();
    }

    pub(crate) fn clear_archive_with_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.dialog {
            dialog.archive = None;
            dialog.path = None;
            dialog.error = Some(error);
        }
        cx.notify();
    }

    pub(crate) fn set_loaded_import(
        &mut self,
        path: PathBuf,
        archive: Archive,
        suggested_name: String,
        cx: &mut Context<Self>,
    ) {
        self.transfer_name
            .update(cx, |entry, cx| entry.set_value(suggested_name, cx));
        if let Some(dialog) = &mut self.dialog {
            dialog.selected = archive.contents.clone();
            dialog.archive = Some(Arc::new(archive));
            dialog.path = Some(path);
            dialog.error = None;
        }
        cx.notify();
    }
}

impl Render for WorkspaceTransferDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(dialog) = self.dialog.as_ref() else {
            return div().into_any_element();
        };
        let importing = dialog.mode == Mode::Import;
        let busy = self.busy;
        let available = dialog
            .archive
            .as_ref()
            .map(|a| a.contents.clone())
            .unwrap_or_else(Contents::all);
        let effective = dialog.selected.effective();
        let p = self.theme.palette();
        let mut form = div()
            .id("workspace-transfer-dialog")
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if importing {
            form = form.child(
                Button::new(if busy {
                    "正在读取…"
                } else {
                    "选择迁移文件…"
                })
                .kind(ButtonKind::Plain)
                .theme(self.theme)
                .render()
                .debug_selector(|| "choose-workspace-archive".into())
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(WorkspaceTransferEvent::ChooseArchive);
                })),
            );
            if let Some(path) = &dialog.path {
                form = form.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(gpui_glint::paths::display_path(path)),
                );
            }
            if let Some(archive) = &dialog.archive {
                form = form
                    .child(div().text_size(px(11.)).child(archive.summary()))
                    .child(div().child("新工作区名称"))
                    .child(self.transfer_name.clone());
            }
        }
        let mut options = div()
            .id("workspace-transfer-options")
            .max_h(px(300.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3();
        for section in Section::ALL {
            let enabled = !busy
                && available.has(section)
                && (!section.requires_requests() || dialog.selected.has(Section::Requests));
            let owner = cx.weak_entity();
            let mut checkbox = Checkbox::new(section.label())
                .checked(effective.has(section) && available.has(section))
                .theme(self.theme);
            if enabled {
                checkbox = checkbox.on_change(move |checked, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if let Some(dialog) = &mut this.dialog {
                            dialog.selected.set(section, checked);
                            dialog.error = None;
                        }
                        cx.notify();
                    });
                });
            }
            options = options.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(!enabled, |el| el.opacity(0.45))
                    .child(
                        checkbox
                            .render()
                            .debug_selector(move || format!("transfer-section-{section:?}")),
                    )
                    .child(
                        div()
                            .pl_5()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(if available.has(section) {
                                section.description()
                            } else {
                                "迁移文件未包含此项"
                            }),
                    ),
            );
        }
        let all = effective == available.effective();
        form = form
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child("选择迁移内容")
                    .child(
                        Button::new(if all { "取消全选" } else { "全选" })
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "transfer-select-all".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.busy
                                    && let Some(dialog) = &mut this.dialog
                                {
                                    dialog.selected = if all {
                                        Contents::default()
                                    } else {
                                        available.clone()
                                    };
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(options)
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(
                        "文件保留请求与环境中的 Token、密钥原值。OAuth 系统凭据、已安装插件和本机 CA 证书不随工作区迁移；集合设置与变量会保留必要的目录结构。",
                    ),
            );
        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        gpui_glint::components::FormDialog::new(
            "workspace-transfer-modal",
            if importing {
                "导入工作区"
            } else {
                "导出工作区"
            },
        )
        .subtitle(if importing {
            "导入为新的工作区，保留现有工作区；完成后自动切换。".to_owned()
        } else {
            format!("导出当前工作区：{}", self.current_label)
        })
        .content_debug_selector("workspace-transfer-dialog")
        .theme(self.theme)
        .width(640.)
        .priority(130)
        .dismissible(!busy)
        .focus_handles(if importing && dialog.archive.is_some() {
            vec![self.transfer_name.read(cx).focus_handle(cx)]
        } else {
            vec![]
        })
        .child(form)
        .error(dialog.error.clone())
        .submit_label(if busy {
            "处理中…"
        } else if importing {
            "导入并切换"
        } else {
            "导出文件…"
        })
        .submit_disabled(busy || effective.0.is_empty() || (importing && dialog.archive.is_none()))
        .cancel_debug_selector("cancel-workspace-transfer")
        .submit_debug_selector("submit-workspace-transfer")
        .on_cancel(move |_, cx| {
            let _ = weak_cancel.update(cx, |this, cx| {
                if !this.busy {
                    this.dialog = None;
                    cx.emit(WorkspaceTransferEvent::Close);
                    cx.notify();
                }
            });
        })
        .on_submit(move |_, cx| {
            let _ = weak_submit.update(cx, |this, cx| {
                if this.busy {
                    return;
                }
                let Some(dialog) = &this.dialog else {
                    return;
                };
                let selected = dialog.selected.clone();
                if importing {
                    let Some(archive) = dialog.archive.clone() else {
                        this.set_error("请先选择迁移文件".into(), cx);
                        return;
                    };
                    let name = this.transfer_name.read(cx).value().to_owned();
                    cx.emit(WorkspaceTransferEvent::Import {
                        archive,
                        selected,
                        name,
                    });
                } else {
                    cx.emit(WorkspaceTransferEvent::Export { selected });
                }
            });
        })
        .render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(window: &mut gpui::VisualTestContext, selector: &'static str) {
        let bounds = window.debug_bounds(selector).unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
    }
    #[gpui::test]
    fn dialogs_export_live_drafts_and_import_into_an_isolated_workspace(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&database).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |e, cx| e.set_value("迁移项目", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.group_edit = Some(GroupEdit::CreateEnvironment);
            host.group_name.update(cx, |e, cx| e.set_value("beta", cx));
            host.save_group(cx);
            host.add_variable(cx);
            let row = host.variables.read(cx).rows[1][0].clone();
            row.name.update(cx, |e, cx| e.set_value("secret", cx));
            row.value
                .update(cx, |e, cx| e.set_value("unsaved environment value", cx));
            host.body
                .update(cx, |e, cx| e.set_content("unsaved migration body", cx));
            host
        });
        click(window, "workspace-switcher");
        click(window, "open-workspace-export");
        assert!(window.debug_bounds("workspace-transfer-dialog").is_some());
        host.read_with(window, |host, cx| {
            assert_eq!(
                host.workspace_transfer
                    .read(cx)
                    .dialog
                    .as_ref()
                    .unwrap()
                    .selected,
                Contents::all()
            )
        });
        click(window, "transfer-select-all");
        host.read_with(window, |host, cx| {
            assert!(
                host.workspace_transfer
                    .read(cx)
                    .dialog
                    .as_ref()
                    .unwrap()
                    .selected
                    .0
                    .is_empty()
            )
        });
        click(window, "transfer-select-all");
        let archive = host.update(window, |host, cx| {
            host.workspace_archive(Contents::all(), cx).unwrap()
        });
        assert_eq!(
            archive.data.requests[0].draft.body,
            "unsaved migration body"
        );
        assert_eq!(
            archive.data.variables[1].variables[0].value,
            "unsaved environment value"
        );
        let file = directory.path().join("workspace.glint-workspace.json");
        archive.write(&file).unwrap();
        click(window, "cancel-workspace-transfer");
        for query in ["导出当前工作区", "导入工作区"] {
            window.update(|window, cx| host.update(cx, |host, cx| host.open_commands(window, cx)));
            host.update(window, |host, cx| {
                host.commands
                    .update(cx, |palette, cx| palette.set_query(query, cx));
            });
            window.simulate_keystrokes("enter");
            assert!(window.debug_bounds("workspace-transfer-dialog").is_some());
            host.read_with(window, |host, cx| {
                assert!(
                    host.workspace_transfer
                        .read(cx)
                        .dialog
                        .as_ref()
                        .unwrap()
                        .mode
                        == if query.starts_with("导出") {
                            Mode::Export
                        } else {
                            Mode::Import
                        }
                )
            });
            if query.starts_with("导出") {
                click(window, "cancel-workspace-transfer");
            }
        }
        let loaded = Archive::read(&file).unwrap();
        host.update(window, |host, cx| {
            host.set_workspace_import(file, loaded, cx);
            // Test that replacing a live workspace is rejected without creating one.
            host.ws.active = true;
            let (archive, selected, name) = {
                let transfer = host.workspace_transfer.read(cx);
                let dialog = transfer.dialog.as_ref().unwrap();
                (
                    dialog.archive.clone().unwrap(),
                    dialog.selected.clone(),
                    transfer.transfer_name.read(cx).value().to_owned(),
                )
            };
            host.import_workspace_archive(archive, selected, name, cx);
            assert_eq!(host.workspace.storage.workspaces().unwrap().len(), 1);
            assert!(
                host.workspace_transfer
                    .read(cx)
                    .dialog
                    .as_ref()
                    .unwrap()
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("先结束")
            );
            host.ws.active = false;
            assert_ne!(
                host.workspace_transfer
                    .read(cx)
                    .transfer_name
                    .read(cx)
                    .value(),
                host.workspace_label(cx)
            );
        });
        click(window, "transfer-section-Requests");
        host.read_with(window, |host, cx| {
            let selected = host
                .workspace_transfer
                .read(cx)
                .dialog
                .as_ref()
                .unwrap()
                .selected
                .effective();
            assert!(!selected.has(Section::Versions) && !selected.has(Section::History));
        });
        click(window, "transfer-section-Requests");
        click(window, "submit-workspace-transfer");
        host.read_with(window, |host, cx| {
            assert_ne!(host.workspace.storage.workspace_id, "default");
            assert!(!host.workspace_transfer.read(cx).is_open());
            assert_eq!(host.snapshot(cx).body, "unsaved migration body");
            assert_eq!(
                host.workspace.environments[1].variables.variables[0].value,
                "unsaved environment value"
            );
        });
        host.update(window, |host, cx| {
            host.switch_workspace("default", cx).unwrap()
        });
        host.read_with(window, |host, cx| {
            assert_eq!(host.snapshot(cx).body, "unsaved migration body")
        });
        assert_eq!(
            storage::Store::open(&database)
                .unwrap()
                .workspaces()
                .unwrap()
                .len(),
            2
        );
    }
}
