//! Thin GPUI drawer & wiring layer for [`crate::notifications::NotificationStore`],
//! [`crate::windows_defender`], and [`crate::lsp_installer`].

use super::*;
use crate::{
    lsp_installer::{install_language_server, install_spec_for_binary, is_missing_server_error},
    notifications::{NotificationAction, NotificationLevel, NotificationStore},
    windows_defender::{
        DefenderStatus, add_project_exclusion_elevated, check_project_exclusion, dismiss_path,
        is_dismissed,
    },
};
use std::collections::HashMap;

pub(super) use crate::notifications::NotificationLevel as ProjectNotificationLevel;

use gpui_glint::components::{
    NotificationActionItem, NotificationItem as UiNotificationItem,
    NotificationLevel as UiNotificationLevel, NotificationPanel, NotificationPanelConfig,
    NotificationPanelEvent, NotificationToolbarItem,
};

#[derive(Default)]
pub(super) struct NotificationCenterState {
    pub store: NotificationStore,
    panel: Option<Entity<NotificationPanel>>,
    defender_task: Option<Task<()>>,
    defender_checked_root: Option<PathBuf>,
    lsp_install_tasks: HashMap<String, Task<()>>,
    reported_lsp_failures: HashMap<(PathBuf, String), String>,
}

impl NotificationCenterState {
    pub fn open(&self) -> bool {
        self.store.open
    }

    pub fn unread_count(&self) -> usize {
        self.store.unread_count()
    }

    pub fn highest_unread_level(&self) -> Option<NotificationLevel> {
        self.store.highest_unread_level()
    }

    pub fn reset_lsp_tracking(&mut self) {
        self.reported_lsp_failures.clear();
    }
}

fn map_notification_level(level: NotificationLevel) -> UiNotificationLevel {
    match level {
        NotificationLevel::Info => UiNotificationLevel::Info,
        NotificationLevel::Success => UiNotificationLevel::Success,
        NotificationLevel::Warning => UiNotificationLevel::Warning,
        NotificationLevel::Error => UiNotificationLevel::Error,
    }
}

impl ProjectFiles {
    fn ensure_notification_panel(&mut self, cx: &mut Context<Self>) -> Entity<NotificationPanel> {
        if let Some(panel) = self.notifications.panel.clone() {
            return panel;
        }
        let host_weak = cx.entity().downgrade();
        let panel = cx.new(|cx| {
            let mut panel = NotificationPanel::with_config(
                NotificationPanelConfig {
                    title: "通知".into(),
                    subtitle: Some("时间线".into()),
                    background_visible: false,
                    clear_debug_selector: Some("project-notifications-clear".into()),
                    close_debug_selector: Some("project-notifications-close".into()),
                    ..Default::default()
                },
                cx,
            );
            if cfg!(windows) {
                let host_tb = host_weak.clone();
                panel.register_toolbar_item(
                    NotificationToolbarItem::custom("check-defender", move |theme, _, cx| {
                        let t = theme.tokens();
                        let host_click = host_tb.clone();
                        let visible = host_tb
                            .read_with(cx, |this, _| {
                                this.root
                                    .as_deref()
                                    .is_some_and(|root| !ssh_project::is_remote(root))
                            })
                            .unwrap_or(false);
                        if !visible {
                            return div().into_any_element();
                        }
                        div()
                            .id("project-notifications-check-defender")
                            .px_1p5()
                            .py(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_secondary))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                            .on_click(move |_, _, cx| {
                                let _ = host_click.update(cx, |this, cx| {
                                    if let Some(root) = this.root.clone() {
                                        this.check_windows_defender_for_root(root, true, cx);
                                    }
                                });
                            })
                            .child("检测 Defender")
                            .into_any_element()
                    })
                    .order(0),
                    cx,
                );
                let host_empty = host_weak.clone();
                panel.set_empty_action_builder(
                    Some(std::rc::Rc::new(move |theme, _, cx| {
                        let t = theme.tokens();
                        let visible = host_empty
                            .read_with(cx, |this, _| {
                                this.root
                                    .as_deref()
                                    .is_some_and(|root| !ssh_project::is_remote(root))
                            })
                            .unwrap_or(false);
                        if !visible {
                            return None;
                        }
                        let host_click = host_empty.clone();
                        Some(
                            div()
                                .id("notifications-empty-check-defender")
                                .px_2p5()
                                .py_1()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(rgb(t.accent))
                                .border_1()
                                .border_color(rgb(t.border))
                                .hover(|s| s.bg(rgb(t.surface_subtle)))
                                .on_click(move |_, _, cx| {
                                    let _ = host_click.update(cx, |this, cx| {
                                        if let Some(root) = this.root.clone() {
                                            this.check_windows_defender_for_root(root, true, cx);
                                        }
                                    });
                                })
                                .child("检测 Windows Defender 排除项")
                                .into_any_element(),
                        )
                    })),
                    cx,
                );
            }
            panel
        });
        cx.subscribe(&panel, |this, _, event: &NotificationPanelEvent, cx| match event {
            NotificationPanelEvent::ActionClicked {
                notification_id,
                action_id,
            } => {
                let action = action_id
                    .parse::<usize>()
                    .ok()
                    .and_then(|idx| {
                        this.notifications
                            .store
                            .items
                            .iter()
                            .find(|item| item.id == *notification_id)
                            .and_then(|item| item.actions.get(idx))
                            .cloned()
                    });
                if let Some(action) = action {
                    this.execute_notification_action(*notification_id, action, cx);
                }
            }
            NotificationPanelEvent::Dismissed { notification_id } => {
                this.notifications.store.dismiss(*notification_id);
                this.sync_notification_panel(cx);
                cx.notify();
            }
            NotificationPanelEvent::Cleared => {
                this.notifications.store.clear_all();
                this.sync_notification_panel(cx);
                cx.notify();
            }
            NotificationPanelEvent::CloseRequested => {
                this.notifications.store.open = false;
                cx.notify();
            }
            NotificationPanelEvent::UnreadChanged { .. } => {}
        })
        .detach();
        self.notifications.panel = Some(panel.clone());
        panel
    }

    pub(super) fn sync_notification_panel(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.notifications.panel.clone() else {
            return;
        };
        let items: Vec<UiNotificationItem> = self
            .notifications
            .store
            .items
            .iter()
            .map(|item| UiNotificationItem {
                id: item.id,
                key: item.key.clone(),
                level: map_notification_level(item.level),
                title: item.title.clone().into(),
                detail: item.detail.clone().into(),
                timestamp: item.timestamp.clone().into(),
                read: item.read,
                busy: item.busy,
                actions: item
                    .actions
                    .iter()
                    .enumerate()
                    .map(|(idx, action)| {
                        NotificationActionItem::new(idx.to_string(), action.label())
                            .secondary(action.is_secondary())
                    })
                    .collect(),
            })
            .collect();
        panel.update(cx, |p, cx| p.set_items(items, cx));
    }

    pub(super) fn toggle_notifications_drawer(&mut self, cx: &mut Context<Self>) {
        self.notifications.store.open = !self.notifications.store.open;
        if self.notifications.store.open {
            self.ensure_notification_panel(cx);
            self.notifications.store.mark_all_read();
            self.sync_notification_panel(cx);
            self.lsp_view
                .update(cx, |view, cx| view.set_problems_open(false, cx));
        }
        cx.notify();
    }

    /// Check Windows Defender real-time exclusion status for a local project root.
    pub(super) fn check_windows_defender_for_root(
        &mut self,
        root: PathBuf,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if ssh_project::is_remote(&root) {
            return;
        }
        if !force && self.notifications.defender_checked_root.as_ref() == Some(&root) {
            return;
        }
        self.notifications.defender_checked_root = Some(root.clone());

        let work = cx.background_executor().spawn({
            let root = root.clone();
            async move {
                if !force && is_dismissed(&root) {
                    return None;
                }
                Some(check_project_exclusion(&root))
            }
        });

        self.notifications.defender_task = Some(cx.spawn(async move |this, cx| {
            let Some(status) = work.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.notifications.defender_task = None;
                let key = Some(format!("defender:{}", root.to_string_lossy()));
                let display = gpui_glint::paths::display_path(&root);
                match status {
                    DefenderStatus::NeedsExclusion => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Warning,
                            "Windows Defender 正在扫描当前项目目录",
                            format!(
                                "将项目目录添加到 Windows Defender 实时保护排除项可显著提升编译与索引性能 · {display}"
                            ),
                            false,
                            vec![
                                NotificationAction::ExcludeWindowsDefender { path: root.clone() },
                                NotificationAction::DismissWindowsDefender { path: root.clone() },
                            ],
                        );
                        this.sync_notification_panel(cx);
                        cx.notify();
                    }
                    DefenderStatus::Excluded if force => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Info,
                            "当前项目已在 Windows Defender 排除列表中",
                            format!("该文件夹已从 Windows Defender 的实时保护中排除 · {display}"),
                            false,
                            Vec::new(),
                        );
                        this.sync_notification_panel(cx);
                        cx.notify();
                    }
                    DefenderStatus::NotApplicable if force => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Info,
                            "无需配置 Windows Defender 排除项",
                            "当前系统未启用 Windows Defender 实时保护或非 Windows 环境。"
                                .to_owned(),
                            false,
                            Vec::new(),
                        );
                        this.sync_notification_panel(cx);
                        cx.notify();
                    }
                    DefenderStatus::CheckFailed(err) if force => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Warning,
                            "无法检测 Windows Defender 排除项",
                            format!("{err} · 仍可尝试一键添加排除项"),
                            false,
                            vec![NotificationAction::ExcludeWindowsDefender { path: root.clone() }],
                        );
                        this.sync_notification_panel(cx);
                        cx.notify();
                    }
                    _ => {}
                }
            });
        }));
    }

    fn run_defender_exclude(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let key = Some(format!("defender:{}", path.to_string_lossy()));
        let display = gpui_glint::paths::display_path(&path);
        self.notifications.store.upsert(
            key.clone(),
            NotificationLevel::Info,
            "正在配置 Windows Defender 排除项…",
            format!("请在弹出的管理员授权窗口中点击「是」以排除 {display}"),
            true,
            Vec::new(),
        );
        self.sync_notification_panel(cx);
        cx.notify();

        let work = cx.background_executor().spawn({
            let path = path.clone();
            async move { add_project_exclusion_elevated(&path) }
        });

        self.notifications.defender_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.notifications.defender_task = None;
                match result {
                    Ok(()) => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Success,
                            "该文件夹已成功从 Windows Defender 的实时保护中排除。",
                            display,
                            false,
                            Vec::new(),
                        );
                    }
                    Err(err) => {
                        this.notifications.store.upsert(
                            key,
                            NotificationLevel::Error,
                            "Windows Defender 排除项设置失败",
                            format!("{err} · {display}"),
                            false,
                            vec![
                                NotificationAction::ExcludeWindowsDefender { path: path.clone() },
                                NotificationAction::DismissWindowsDefender { path: path.clone() },
                            ],
                        );
                    }
                }
                this.sync_notification_panel(cx);
                cx.notify();
            });
        }));
    }

    fn dismiss_defender_prompt(&mut self, id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let _ = dismiss_path(&path);
        self.notifications.store.dismiss(id);
        self.sync_notification_panel(cx);
        cx.notify();
    }

    /// Inspect running/failed language servers and push actionable notifications for failures.
    pub fn sync_lsp_notifications(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        let mut updates = Vec::new();
        for (ext, session) in &self.servers {
            let state = session.process_state();
            let track_key = (root.clone(), ext.clone());
            match state {
                ProcessState::Failed(error) => {
                    if self.notifications.reported_lsp_failures.get(&track_key) == Some(&error) {
                        continue;
                    }
                    self.notifications
                        .reported_lsp_failures
                        .insert(track_key, error.clone());
                    updates.push((
                        ext.clone(),
                        session.server.label().to_owned(),
                        session.server.binary().to_owned(),
                        Some(error),
                    ));
                }
                ProcessState::Running(_) => {
                    if self
                        .notifications
                        .reported_lsp_failures
                        .remove(&track_key)
                        .is_some()
                    {
                        updates.push((
                            ext.clone(),
                            session.server.label().to_owned(),
                            session.server.binary().to_owned(),
                            None,
                        ));
                    }
                }
                ProcessState::Starting | ProcessState::Finished => {}
            }
        }

        if updates.is_empty() {
            return;
        }
        let display_root = gpui_glint::paths::display_path(&root);
        for (ext, language, binary, maybe_error) in updates {
            let notif_key = Some(format!("lsp:{ext}:{}", root.to_string_lossy()));
            if let Some(error) = maybe_error {
                let mut actions = Vec::new();
                if install_spec_for_binary(&binary).is_some()
                    && (is_missing_server_error(&error)
                        || binary == "rust-analyzer"
                        || binary == "gopls")
                {
                    actions.push(NotificationAction::InstallLanguageServer {
                        extension: ext.clone(),
                        binary: binary.clone(),
                        language: language.clone(),
                    });
                }
                actions.push(NotificationAction::RetryLanguageServer { extension: ext });
                self.notifications.store.upsert(
                    notif_key,
                    NotificationLevel::Error,
                    format!("{language} 语言服务器 ({binary}) 不可用"),
                    format!("{error} · {display_root}"),
                    false,
                    actions,
                );
            } else {
                self.notifications.store.upsert(
                    notif_key,
                    NotificationLevel::Success,
                    format!("{language} 语言服务器 ({binary}) 已就绪"),
                    display_root.clone(),
                    false,
                    Vec::new(),
                );
            }
        }
        self.sync_notification_panel(cx);
        cx.notify();
    }

    fn run_lsp_install(
        &mut self,
        extension: String,
        binary: String,
        language: String,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = install_spec_for_binary(&binary) else {
            return;
        };
        if self.notifications.lsp_install_tasks.contains_key(&binary) {
            return;
        }
        let root_str = self
            .root
            .as_ref()
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_default();
        let notif_key = Some(format!("lsp:{extension}:{root_str}"));

        self.notifications.store.upsert(
            notif_key.clone(),
            NotificationLevel::Info,
            format!("正在安装 {language} 语言服务器 ({binary})…"),
            format!("执行 `{}`，请稍候", spec.display_command),
            true,
            Vec::new(),
        );
        self.sync_notification_panel(cx);
        cx.notify();

        let work = cx.background_executor().spawn({
            let spec = spec.clone();
            async move { install_language_server(&spec) }
        });

        let insert_key = binary.clone();
        let task_key = binary.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.notifications.lsp_install_tasks.remove(&task_key);
                match result {
                    Ok(summary) => {
                        this.notifications.store.upsert(
                            notif_key,
                            NotificationLevel::Success,
                            format!("{language} 语言服务器 ({binary}) 安装成功"),
                            format!("{summary}，正在自动启动语言服务…"),
                            false,
                            Vec::new(),
                        );
                        this.restart_language_server(&extension, cx);
                    }
                    Err(err) => {
                        this.notifications.store.upsert(
                            notif_key,
                            NotificationLevel::Error,
                            format!("{language} 语言服务器 ({binary}) 安装失败"),
                            err,
                            false,
                            vec![
                                NotificationAction::InstallLanguageServer {
                                    extension: extension.clone(),
                                    binary: binary.clone(),
                                    language: language.clone(),
                                },
                                NotificationAction::RetryLanguageServer {
                                    extension: extension.clone(),
                                },
                            ],
                        );
                    }
                }
                this.sync_notification_panel(cx);
                cx.notify();
            });
        });
        self.notifications.lsp_install_tasks.insert(insert_key, task);
    }

    pub(super) fn restart_language_server(&mut self, extension: &str, cx: &mut Context<Self>) {
        let removed_server = self
            .servers
            .remove(extension)
            .map(|session| session.server.clone());
        if let Some(root) = self.root.clone() {
            self.notifications
                .reported_lsp_failures
                .remove(&(root, extension.to_owned()));
        }
        self.lsp_host.last_diag_revisions.remove(extension);
        self.lsp_host.last_server_states.remove(extension);

        let target_server = removed_server.or_else(|| self.tools.server_for_extension(extension));
        if let Some(server) = target_server
            && self
                .root()
                .is_some_and(|root| !ssh_project::is_remote(root))
        {
            let first_file = self
                .active
                .and_then(|idx| self.documents.get(idx))
                .filter(|doc| {
                    matches!(doc.view, DocumentView::File(_))
                        && Path::new(&doc.path)
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
                })
                .or_else(|| {
                    self.documents.iter().find(|doc| {
                        matches!(doc.view, DocumentView::File(_))
                            && Path::new(&doc.path)
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
                    })
                })
                .map(|doc| PathBuf::from(&doc.path))
                .unwrap_or_default();
            let _ = self.definitions(server, &first_file);
            self.ensure_diagnostics_poller(cx);
            self.push_diagnostics_to_active_editor(cx);
            self.sync_lsp_notifications(cx);
            self.sync_server_states(cx);
        } else {
            self.warm_definitions(cx);
        }
        cx.notify();
    }

    pub(super) fn stop_language_server(&mut self, extension: &str, cx: &mut Context<Self>) {
        if self.servers.remove(extension).is_none() {
            return;
        }
        if let Some(root) = self.root.clone() {
            self.notifications
                .reported_lsp_failures
                .remove(&(root, extension.to_owned()));
        }
        self.lsp_host.last_diag_revisions.remove(extension);
        self.lsp_host.last_server_states.remove(extension);
        if self.servers.is_empty() {
            self.lsp_host.servers_menu_open = false;
            self.lsp_host.diag_poll_task = None;
            self.lsp_view
                .update(cx, |view, cx| view.clear_diagnostics(cx));
            self.push_diagnostics_to_active_editor(cx);
        }
        cx.notify();
    }

    pub(super) fn restart_all_language_servers(&mut self, cx: &mut Context<Self>) {
        let extensions: Vec<String> = self.servers.keys().cloned().collect();
        for ext in extensions {
            self.restart_language_server(&ext, cx);
        }
    }

    pub(super) fn stop_all_language_servers(&mut self, cx: &mut Context<Self>) {
        if self.servers.is_empty() {
            return;
        }
        self.servers.clear();
        if let Some(root) = self.root.clone() {
            self.notifications
                .reported_lsp_failures
                .retain(|(r, _), _| r != &root);
        }
        self.lsp_host.last_diag_revisions.clear();
        self.lsp_host.last_server_states.clear();
        self.lsp_host.servers_menu_open = false;
        self.lsp_host.diag_poll_task = None;
        self.lsp_view
            .update(cx, |view, cx| view.clear_diagnostics(cx));
        self.push_diagnostics_to_active_editor(cx);
        cx.notify();
    }

    fn execute_notification_action(
        &mut self,
        id: u64,
        action: NotificationAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            NotificationAction::ExcludeWindowsDefender { path } => {
                self.run_defender_exclude(path, cx);
            }
            NotificationAction::DismissWindowsDefender { path } => {
                self.dismiss_defender_prompt(id, path, cx);
            }
            NotificationAction::InstallLanguageServer {
                extension,
                binary,
                language,
            } => {
                self.run_lsp_install(extension, binary, language, cx);
            }
            NotificationAction::RetryLanguageServer { extension } => {
                self.restart_language_server(&extension, cx);
            }
        }
    }

    pub(super) fn render_notifications_drawer(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        if !self.notifications.store.open {
            return None;
        }
        let panel = self.notifications.panel.clone()?;
        let theme = self.theme(cx);
        let t = theme.tokens();
        let islands = theme.uses_floating_islands();
        Some(
            div()
                .id("project-notifications-drawer")
                .debug_selector(|| "project-notifications-drawer".into())
                .relative()
                .w_full()
                .h(px(240.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when(islands, |el| {
                    gpui_glint::components::ThemeSurfaceExt::island_surface(
                        el,
                        theme,
                        gpui_glint::components::IslandSurface::Panel,
                    )
                })
                .when(!islands, |el| {
                    el.bg(rgb(t.panel))
                        .border_t_1()
                        .border_color(rgb(t.border))
                })
                .child(div().flex_1().min_h_0().w_full().child(panel))
                .when(islands, |el| el.child(island_corners(theme))),
        )
    }
}
