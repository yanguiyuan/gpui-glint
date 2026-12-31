use crate::workspace_diff;
use gpui::{AnyElement, Context, FocusHandle, Pixels, Point, Window, div, prelude::*, px};
use gpui_glint::{
    components::{PopupMenuAction, PopupMenuEntry},
    theme::ThemePreset,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub enum GitChangeFileAction {
    DeleteUntracked(workspace_diff::Source),
    DiscardTracked(workspace_diff::Source),
    DiscardDirectory {
        root: PathBuf,
        directory: String,
        sources: Vec<workspace_diff::Source>,
    },
}

impl GitChangeFileAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::DeleteUntracked(_) => "删除文件",
            Self::DiscardTracked(_) => "撤销更改",
            Self::DiscardDirectory { .. } => "撤销目录下更改",
        }
    }

    pub fn target_description(&self) -> String {
        match self {
            Self::DeleteUntracked(source) | Self::DiscardTracked(source) => source.label.clone(),
            Self::DiscardDirectory {
                directory, sources, ..
            } => format!("{directory}（共 {} 个文件）", sources.len()),
        }
    }

    pub fn warning_text(&self) -> &'static str {
        match self {
            Self::DeleteUntracked(_) => "文件将从磁盘永久删除，无法通过 Git 恢复。",
            Self::DiscardTracked(_) => {
                "将同时撤销此文件的已暂存和未暂存更改，恢复到 HEAD。新增文件将被删除，重命名将恢复原路径。此操作无法撤回。"
            }
            Self::DiscardDirectory { .. } => {
                "将同时撤销此目录下所有已暂存和未暂存更改，恢复到 HEAD；新增及未跟踪文件将被删除，重命名将恢复原路径。此操作无法撤回。"
            }
        }
    }

    pub fn execute(self) -> Result<(), String> {
        match self {
            Self::DeleteUntracked(source) => workspace_diff::delete_untracked(&source),
            Self::DiscardTracked(source) => workspace_diff::discard_tracked(&source),
            Self::DiscardDirectory {
                root,
                directory,
                sources,
            } => workspace_diff::discard_directory(&root, &directory, &sources),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ChangeMenuIds {
    pub copy_relative: &'static str,
    pub copy_absolute: &'static str,
    pub discard_directory: &'static str,
    pub delete_untracked: &'static str,
    pub discard_tracked: &'static str,
    pub menu: &'static str,
    pub dialog: &'static str,
    pub confirm_button: &'static str,
}

impl ChangeMenuIds {
    pub const PROJECT: Self = Self {
        copy_relative: "project-diff-copy-relative-path",
        copy_absolute: "project-diff-copy-absolute-path",
        discard_directory: "project-diff-discard-directory",
        delete_untracked: "project-diff-delete-untracked",
        discard_tracked: "project-diff-discard-tracked",
        menu: "project-change-context-menu",
        dialog: "project-change-action-dialog",
        confirm_button: "confirm-project-change-action",
    };

    pub const DIFF: Self = Self {
        copy_relative: "diff-copy-relative-path",
        copy_absolute: "diff-copy-absolute-path",
        discard_directory: "diff-discard-directory",
        delete_untracked: "diff-delete-untracked",
        discard_tracked: "diff-discard-tracked",
        menu: "diff-file-context-menu",
        dialog: "diff-file-action-dialog",
        confirm_button: "confirm-diff-file-action",
    };
}

/// Builds the shared context menu items for a changed file or directory.
pub fn build_change_menu_entries<V: 'static>(
    ids: ChangeMenuIds,
    path: &Path,
    label: &str,
    directory: bool,
    discard_target: Option<GitChangeFileAction>,
    on_close: impl Fn(&mut V) + Clone + 'static,
    on_request_action: impl Fn(&mut V, GitChangeFileAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Vec<PopupMenuEntry> {
    let absolute = gpui_glint::paths::display_path(path);
    let relative = label.to_owned();
    let close_rel = on_close.clone();
    let close_abs = on_close;
    let mut items = vec![
        PopupMenuAction::in_context(ids.copy_relative, "复制相对路径", cx, move |this, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(relative.clone()));
            close_rel(this);
            cx.notify();
        })
        .into(),
        PopupMenuAction::in_context(ids.copy_absolute, "复制绝对路径", cx, move |this, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(absolute.clone()));
            close_abs(this);
            cx.notify();
        })
        .into(),
    ];

    if let Some(action) = discard_target {
        let (id, item_label) = match (&action, directory) {
            (GitChangeFileAction::DiscardDirectory { .. }, _) => {
                (ids.discard_directory, "撤销目录下更改…")
            }
            (GitChangeFileAction::DeleteUntracked(_), _) => (ids.delete_untracked, "删除文件…"),
            (GitChangeFileAction::DiscardTracked(_), _) => (ids.discard_tracked, "撤销更改…"),
        };
        items.push(
            PopupMenuAction::in_context(id, item_label, cx, move |this, window, cx| {
                on_request_action(this, action.clone(), window, cx);
            })
            .into(),
        );
    }

    items
}

/// Renders the shared anchored context menu for a changed file or directory.
pub fn render_change_context_menu<V: 'static>(
    menu_id: &'static str,
    theme: ThemePreset,
    position: Point<Pixels>,
    focus: &FocusHandle,
    items: Vec<PopupMenuEntry>,
    on_close: impl Fn(&mut V) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let weak = cx.entity().downgrade();
    gpui_glint::components::ContextMenu::new(menu_id, position)
        .width(200.)
        .theme(theme)
        .priority(80)
        .focus_handle(focus.clone())
        .on_dismiss(move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                on_close(this);
                cx.notify();
            });
        })
        .children(items.into_iter().map(|entry| entry.render(theme)))
        .render(cx)
}

/// Builds the shared confirmation dialog for discarding changes or deleting untracked files.
pub fn build_change_action_confirm_dialog<V: 'static>(
    ids: ChangeMenuIds,
    theme: ThemePreset,
    action: &GitChangeFileAction,
    focus_handles: &[FocusHandle],
    on_cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    on_confirm: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let weak_cancel = cx.entity().downgrade();
    let weak_confirm = cx.entity().downgrade();
    let mut dialog = gpui_glint::components::ConfirmDialog::new(
        ids.dialog,
        format!("{}？", action.label()),
    )
    .detail(div().text_size(px(12.)).child(action.target_description()))
    .description(action.warning_text())
    .confirm_label(action.label())
    .confirm_debug_selector(ids.confirm_button)
    .width(460.)
    .theme(theme)
    .on_cancel(move |window, cx| {
        let _ = weak_cancel.update(cx, |this, cx| on_cancel(this, window, cx));
    })
    .on_confirm(move |window, cx| {
        let _ = weak_confirm.update(cx, |this, cx| on_confirm(this, window, cx));
    });
    if focus_handles.len() >= 2 {
        dialog = dialog.focus_handles(focus_handles[0].clone(), focus_handles[1].clone());
    }
    dialog.render()
}
