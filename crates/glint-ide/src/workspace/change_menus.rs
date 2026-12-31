//! Working-tree change context menus and confirmation dialogs for ProjectFiles.

use super::*;

impl ProjectFiles {
    pub(super) fn open_change_file_menu(
        &mut self,
        path: PathBuf,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.as_ref() else {
            return;
        };
        let label = self
            .changes_by_root
            .get(root)
            .and_then(|state| state.snapshot.as_ref())
            .and_then(|snapshot| snapshot.source(&path))
            .map(|source| source.label.clone())
            .unwrap_or_else(|| gpui_glint::paths::display_relative_path(&path, Some(root)));
        self.open_change_menu(path, label, false, position, cx);
    }

    pub(super) fn open_change_directory_menu(
        &mut self,
        directory: String,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.as_ref() else {
            return;
        };
        let path = root.join(&directory);
        self.open_change_menu(path, directory, true, position, cx);
    }

    pub(super) fn open_change_menu(
        &mut self,
        path: PathBuf,
        label: String,
        directory: bool,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.change_menu = Some(ChangeContextMenu {
            path,
            label,
            directory,
            position,
            focus: cx.focus_handle(),
            focused: std::cell::Cell::new(false),
        });
        cx.notify();
    }

    pub(super) fn change_menu_entries(
        &self,
        path: &Path,
        label: &str,
        directory: bool,
        cx: &Context<Self>,
    ) -> Vec<PopupMenuEntry> {
        let discard_target = self.root.clone().and_then(|root| {
            let snapshot = self
                .changes_by_root
                .get(&root)
                .and_then(|state| state.snapshot.as_ref())?;
            if directory {
                let sources = snapshot.directory_sources(label);
                (!sources.is_empty()).then(|| GitChangeFileAction::DiscardDirectory {
                    root,
                    directory: label.to_owned(),
                    sources,
                })
            } else {
                let source = snapshot.source(path)?.clone();
                if source.status == crate::workspace_diff::FileStatus::Untracked {
                    Some(GitChangeFileAction::DeleteUntracked(source))
                } else {
                    Some(GitChangeFileAction::DiscardTracked(source))
                }
            }
        });
        build_change_menu_entries(
            ChangeMenuIds::PROJECT,
            path,
            label,
            directory,
            discard_target,
            |this: &mut Self| this.change_menu = None,
            |this: &mut Self, action, window, cx| {
                this.change_menu = None;
                this.change_action = Some(action);
                this.change_action_focus = vec![cx.focus_handle(), cx.focus_handle()];
                window.focus(&this.change_action_focus[0], cx);
                cx.notify();
            },
            cx,
        )
    }

    pub(super) fn change_context_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.change_menu.as_ref()?;
        if !state.focused.replace(true) {
            window.focus(&state.focus, cx);
        }
        let items = self.change_menu_entries(&state.path, &state.label, state.directory, cx);
        Some(render_change_context_menu(
            ChangeMenuIds::PROJECT.menu,
            self.theme(cx),
            state.position,
            &state.focus,
            items,
            |this: &mut Self| this.change_menu = None,
            cx,
        ))
    }

    pub(super) fn change_action_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let action = self.change_action.as_ref()?;
        Some(build_change_action_confirm_dialog(
            ChangeMenuIds::PROJECT,
            self.theme(cx),
            action,
            &self.change_action_focus,
            |this: &mut Self, _, cx| {
                this.change_action = None;
                cx.notify();
            },
            |this: &mut Self, _, cx| {
                this.confirm_change_action(cx);
            },
            cx,
        ))
    }

    pub(super) fn confirm_change_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.change_action.take() else {
            return;
        };
        if self.change_action_task.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let label = action.label();
        let work = cx.background_executor().spawn(async move { action.execute() });
        self.change_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.change_action_task = None;
                if this.root.as_ref() == Some(&root) {
                    match result {
                        Ok(()) => {
                            this.commit_state.update(cx, |state, cx| {
                                state.notify_workspace_changed(
                                    root.clone(),
                                    ChangeOrigin::Project,
                                    cx,
                                );
                            });
                            this.refresh_changes(cx);
                        }
                        Err(error) => {
                            this.commit_state.update(cx, |state, cx| {
                                state.set_notice(root.clone(), format!("{label}失败：{error}"), cx);
                            });
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

}
