//! L1 host coordinator for workspace switching, lifecycle, and archive transfer.

use super::workspace_transfer::{Archive, Contents, Section};
use super::*;
use std::{path::PathBuf, sync::Arc};

impl ApiView {
    pub fn active_workspace_id(&self) -> &str {
        &self.workspace.storage.workspace_id
    }

    /// Run the host preflight before selecting a different store on disk.
    pub fn set_workspace_guard(&mut self, guard: impl Fn(&App) -> Result<(), String> + 'static) {
        self.host_policy.workspace_guard = Some(Box::new(guard));
    }

    pub(super) fn workspace_label(&self, cx: &App) -> String {
        self.workspaces.read(cx).current_label()
    }

    pub(super) fn workspace_trigger(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let show = self.workspaces.read(cx).is_open();
        let label = self.workspace_label(cx);
        div()
            .id("workspace-switcher")
            .debug_selector(|| "workspace-switcher".into())
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .max_w(px(180.))
            .flex_shrink_0()
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(self.theme(cx).palette().accent_tint)))
            .child(div().min_w_0().truncate().child(label))
            .child(Icon::disclosure(12., show).flex_shrink_0())
            .on_click(cx.listener(|this, _, _, cx| {
                let current_id = this.workspace.storage.workspace_id.clone();
                let list = this.workspace.storage.workspaces();
                this.workspaces
                    .update(cx, |dialog, cx| dialog.open(current_id, list, cx));
                cx.notify();
            }))
    }

    pub(super) fn workspace_switch_ready(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(guard) = &self.host_policy.workspace_guard {
            guard(cx)?;
        }
        if self.workspace_transfer_task.is_some() {
            return Err("工作区导入或导出完成后可切换工作区".into());
        }
        self.flush_request_editors(cx);
        if self.request_editors.values().any(|shared| shared.running) {
            return Err("请先结束独立窗口中的请求或 WebSocket 连接，再切换工作区".into());
        }
        if self
            .background_tasks
            .ws_background
            .values()
            .any(|state| state.active || state.connected)
            || self.sending.is_some()
            || self.ws.read(cx).is_busy()
            || self.oauth.read(cx).is_busy()
        {
            return Err("请先结束当前请求、WebSocket 连接或授权，再切换工作区".into());
        }
        if self.plugin_workspace.read(cx).is_registry_running() {
            return Err("插件操作完成后可切换工作区".into());
        }
        if self.proxy.read(cx).certificate_busy() {
            return Err("代理证书操作完成后可切换工作区".into());
        }
        if self.directory_settings.is_some()
            || self.group_edit.is_some()
            || self.editing_request_name
        {
            return Err("请先完成或关闭当前编辑，再切换工作区".into());
        }
        let proxies = self.proxy_drafts(cx)?;
        if self.has_unsaved_environment(cx) {
            self.save_workspace_environment_drafts(cx)?;
        }
        if self.workspace.proxies != proxies {
            self.workspace.proxies = proxies;
            self.workspace.storage_dirty = true;
        }
        self.persist(cx);
        if let Some(error) = &self.workspace.storage_error {
            return Err(format!("当前工作区保存失败：{error}"));
        }
        Ok(())
    }

    pub(super) fn switch_workspace(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.switch_workspace_with_settings(id, false, cx)
    }

    pub(super) fn switch_workspace_with_settings(
        &mut self,
        id: &str,
        restore_settings: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if id == self.workspace.storage.workspace_id {
            self.workspaces.update(cx, |dialog, cx| dialog.close(cx));
            self.pending_focus_root = true;
            cx.notify();
            return Ok(());
        }
        self.workspace_switch_ready(cx)?;
        let (store, data) = self.workspace.storage.prepare_workspace(id)?;
        store.select_workspace()?;
        let mut next = Self::with_workspace_vault(store, data, Some(self.vault.clone()), cx);
        // Keep application-level services alive; request/editor entities belong to the workspace.
        std::mem::swap(&mut next.host_policy, &mut self.host_policy);
        next.host_shell = self.host_shell.clone();
        next.mcp_server.server = self.mcp_server.server.take();
        next.mcp_server.task = self.mcp_server.task.take();
        next.mcp_server.server_error = self.mcp_server.server_error.take();
        next.mcp_server.extra_handlers = self.mcp_server.extra_handlers.clone();
        let status = mcp_history_ui::HostStatus {
            connected: next.mcp_server.server.is_some(),
            server_error: next.mcp_server.server_error.clone(),
        };
        next.mcp_history
            .update(cx, |view, cx| view.set_host_status(status, cx));
        next.attach_update_panel(self.update.clone(), cx);
        if restore_settings {
            let restored = next.workspace.update_source.clone();
            next.update
                .update(cx, |panel, cx| panel.reset_for_restore(restored, cx));
        } else {
            next.workspace.update_source = self.workspace.update_source.clone();
        }
        next.sidebar_width = self.sidebar_width;
        next.show_activity = self.show_activity;
        next.preferred_light_theme = self.preferred_light_theme;
        next.preferred_dark_theme = self.preferred_dark_theme;
        next.workspace.storage_dirty = true;
        next.pending_focus_root = true;
        self.proxy.update(cx, |view, cx| view.stop_all_services(cx));
        *self = next;
        self.persist(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn submit_workspace(
        &mut self,
        name: String,
        edit: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let result = if let Some(id) = edit {
            self.workspace
                .storage
                .rename_workspace(&id, &name)
                .and_then(|_| {
                    let list = self.workspace.storage.workspaces()?;
                    let current_id = self.workspace.storage.workspace_id.clone();
                    self.workspaces.update(cx, |dialog, cx| {
                        dialog.sync_list(current_id, list, true, false, cx);
                    });
                    Ok(())
                })
        } else {
            self.workspace_switch_ready(cx)
                .and_then(|_| self.workspace.storage.create_workspace(&name))
                .and_then(|id| self.switch_workspace(&id, cx))
        };
        self.workspaces
            .update(cx, |dialog, cx| dialog.set_error(result.err(), cx));
        cx.notify();
    }

    pub(super) fn confirm_workspace_deletion(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let list = self.workspace.storage.workspaces()?;
        if list.len() <= 1 {
            return Err("至少保留一个工作区，无法删除最后一个工作区".into());
        }
        if !list.iter().any(|w| w.id == id) {
            return Err("工作区不存在".into());
        }
        let reopen = id == self.workspace.storage.workspace_id;
        if reopen {
            let next = list.iter().find(|w| w.id != id).unwrap();
            self.switch_workspace(&next.id, cx)?;
        }
        self.workspace.storage.delete_workspace(id)?;
        let updated_list = self.workspace.storage.workspaces()?;
        let current_id = self.workspace.storage.workspace_id.clone();
        if reopen {
            self.workspaces.update(cx, |dialog, cx| {
                dialog.open(current_id, Ok(updated_list), cx);
            });
        } else {
            let clear_edit = self.workspaces.read(cx).edit.as_deref() == Some(id);
            self.workspaces.update(cx, |dialog, cx| {
                dialog.sync_list(current_id, updated_list, clear_edit, true, cx);
            });
        }
        self.notice = "已删除工作区".into();
        Ok(())
    }

    pub(super) fn prepare_workspace_transfer(
        &mut self,
        mode: workspace_transfer_ui::Mode,
        cx: &mut Context<Self>,
    ) {
        if self.request_binding.is_some() || self.workspace_transfer_task.is_some() {
            return;
        }
        self.workspaces.update(cx, |dialog, cx| dialog.close(cx));
        let label = self.workspace_label(cx);
        self.workspace_transfer
            .update(cx, |dialog, cx| dialog.open(mode, label, cx));
        self.pending_focus_root = true;
        cx.notify();
    }

    pub(super) fn workspace_archive(
        &mut self,
        selected: Contents,
        cx: &mut Context<Self>,
    ) -> Result<Archive, String> {
        if self.directory_settings.is_some()
            || self.group_edit.is_some()
            || self.editing_request_name
        {
            return Err("请先完成当前集合、目录或请求名称的编辑，再导出".into());
        }
        // Include unsaved request editors, environment rows and proxy forms.
        self.flush_request_editors(cx);
        let proxies = self.proxy_drafts(cx)?;
        if self.has_unsaved_environment(cx) {
            self.save_workspace_environment_drafts(cx)?;
        }
        if self.workspace.proxies != proxies {
            self.workspace.proxies = proxies;
            self.workspace.storage_dirty = true;
        }
        self.persist(cx);
        if let Some(error) = &self.workspace.storage_error {
            return Err(format!("当前工作区保存失败：{error}"));
        }
        let data = self.workspace.storage.load()?;
        let calls = if selected.has(Section::McpHistory) {
            self.workspace.storage.export_mcp_calls()?
        } else {
            vec![]
        };
        Archive::new(self.workspace_label(cx), &data, selected, calls)
    }

    pub(super) fn choose_workspace_archive(&mut self, cx: &mut Context<Self>) {
        if self.workspace_transfer_task.is_some() {
            return;
        }
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 Glint API 工作区迁移文件".into()),
        });
        self.workspace_transfer
            .update(cx, |dialog, cx| dialog.set_busy(true, cx));
        self.workspace_transfer_task = Some(cx.spawn(async move |this, cx| {
            let result = async {
                let paths = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                let input = path.clone();
                let archive = cx
                    .background_executor()
                    .spawn(async move { Archive::read(&input) })
                    .await?;
                Ok::<_, String>(Some((path, archive)))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.workspace_transfer_task = None;
                this.workspace_transfer
                    .update(cx, |dialog, cx| dialog.set_busy(false, cx));
                match result {
                    Ok(Some((path, archive))) => this.set_workspace_import(path, archive, cx),
                    Ok(None) => {}
                    Err(error) => {
                        this.workspace_transfer.update(cx, |dialog, cx| {
                            dialog.clear_archive_with_error(error, cx);
                        });
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn set_workspace_import(
        &mut self,
        path: PathBuf,
        archive: Archive,
        cx: &mut Context<Self>,
    ) {
        let base: String = archive.name.trim().chars().take(48).collect();
        let base = if base.is_empty() {
            "导入的工作区".to_owned()
        } else {
            base
        };
        let mut name = base.clone();
        let mut suffix = 1;
        let workspaces = match self.workspace.storage.workspaces() {
            Ok(workspaces) => workspaces,
            Err(error) => {
                self.workspace_transfer
                    .update(cx, |dialog, cx| dialog.set_error(error, cx));
                return;
            }
        };
        while workspaces.iter().any(|workspace| workspace.name == name) {
            name = format!("{base}（导入 {suffix}）");
            suffix += 1;
        }
        self.workspace_transfer.update(cx, |dialog, cx| {
            dialog.set_loaded_import(path, archive, name, cx);
        });
    }

    pub(super) fn export_workspace_archive(&mut self, selected: Contents, cx: &mut Context<Self>) {
        if self.workspace_transfer_task.is_some() {
            return;
        }
        let archive = match self.workspace_archive(selected, cx) {
            Ok(archive) => archive,
            Err(error) => {
                self.workspace_transfer
                    .update(cx, |dialog, cx| dialog.set_error(error, cx));
                return;
            }
        };
        let safe_name: String = archive
            .name
            .chars()
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let filename = format!(
            "{}.glint-workspace.json",
            safe_name.trim().trim_end_matches('.')
        );
        let directory = gpui_glint::paths::home_dir().unwrap_or_default();
        let picker = cx.prompt_for_new_path(&directory, Some(&filename));
        self.workspace_transfer
            .update(cx, |dialog, cx| dialog.set_busy(true, cx));
        self.workspace_transfer_task = Some(cx.spawn(async move |this, cx| {
            let result = async {
                let path = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = path else {
                    return Ok(None);
                };
                let output = path.clone();
                cx.background_executor()
                    .spawn(async move { archive.write(&output) })
                    .await?;
                Ok::<_, String>(Some(path))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.workspace_transfer_task = None;
                this.workspace_transfer
                    .update(cx, |dialog, cx| dialog.set_busy(false, cx));
                match result {
                    Ok(Some(path)) => {
                        this.workspace_transfer
                            .update(cx, |dialog, cx| dialog.close(cx));
                        this.notice =
                            format!("工作区已导出至 {}", gpui_glint::paths::display_path(&path));
                        this.toasts.update(cx, |host, cx| {
                            host.push(Toast::new("工作区导出成功").kind(ToastKind::Success), cx)
                        });
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.workspace_transfer
                            .update(cx, |dialog, cx| dialog.set_error(error, cx));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn import_workspace_archive(
        &mut self,
        archive: Arc<Archive>,
        selected: Contents,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_transfer_task.is_some() {
            return;
        }
        let result = (|| {
            // Validate before saving/switching; import is one SQLite transaction.
            let mut chosen = archive.selected(&selected)?;
            if selected.has(Section::Preferences) {
                if self.update.read(cx).is_busy_or_ready() {
                    return Err(
                        "请先完成或取消应用更新，再导入工作区设置；也可取消勾选工作区设置".into(),
                    );
                }
                if let Some(source) = &mut chosen.data.update_source {
                    source.validate()?;
                    if let Some(previous) =
                        self.workspace.update_source.as_ref().filter(|old| {
                            old.url == source.url && old.public_key == source.public_key
                        })
                    {
                        source.minimum_sequence =
                            source.minimum_sequence.max(previous.minimum_sequence);
                    }
                }
            }
            self.workspace.storage.workspace_name(&name, "")?;
            self.workspace_switch_ready(cx)?;
            let id = self
                .workspace
                .storage
                .import_archive(&name, &chosen, &chosen.contents)?;
            if let Err(error) =
                self.switch_workspace_with_settings(&id, selected.has(Section::Preferences), cx)
            {
                self.workspace.storage.delete_workspace(&id)?;
                return Err(error);
            }
            Ok::<_, String>(())
        })();
        match result {
            Ok(()) => {
                self.notice = format!("已导入并切换到工作区“{name}”");
                self.toasts.update(cx, |host, cx| {
                    host.push(Toast::new("工作区导入成功").kind(ToastKind::Success), cx)
                });
            }
            Err(error) => {
                self.workspace_transfer
                    .update(cx, |dialog, cx| dialog.set_error(error, cx));
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn workspace_preflight_preserves_store_and_survives_replacement(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let (api, window) = cx.add_window_view(|_, cx| {
            ApiView::with_store(
                storage::Store::open(&directory.path().join("switch.sqlite3")).unwrap(),
                cx,
            )
        });
        api.update(window, |api, cx| {
            let previous = api.active_workspace_id().to_owned();
            let other = api.workspace.storage.create_workspace("Second").unwrap();
            let blocked = std::rc::Rc::new(std::cell::Cell::new(true));
            let guard = blocked.clone();
            api.set_workspace_guard(move |_| {
                if guard.get() {
                    Err("dirty".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(api.switch_workspace(&other, cx).unwrap_err(), "dirty");
            assert_eq!(api.active_workspace_id(), previous);
            blocked.set(false);
            api.switch_workspace(&other, cx).unwrap();
            assert_eq!(api.active_workspace_id(), other);
            blocked.set(true);
            assert_eq!(api.switch_workspace(&previous, cx).unwrap_err(), "dirty");
            assert_eq!(api.active_workspace_id(), other);
        });
    }
}
