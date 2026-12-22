//! Thin GPUI drawer & wiring layer for [`glint_ide::notifications::NotificationStore`],
//! [`glint_ide::windows_defender`], and [`glint_ide::lsp_installer`].

use super::*;
use glint_ide::{
    lsp_installer::{install_language_server, install_spec_for_binary, is_missing_server_error},
    notifications::{NotificationAction, NotificationLevel, NotificationStore},
    windows_defender::{
        DefenderStatus, add_project_exclusion_elevated, check_project_exclusion, dismiss_path,
        is_dismissed,
    },
};
use std::collections::HashMap;

pub(super) use glint_ide::notifications::NotificationLevel as ProjectNotificationLevel;

#[derive(Default)]
pub(super) struct NotificationCenterState {
    pub store: NotificationStore,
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

impl ProjectFiles {
    pub(super) fn toggle_notifications_drawer(&mut self, cx: &mut Context<Self>) {
        self.notifications.store.open = !self.notifications.store.open;
        if self.notifications.store.open {
            self.notifications.store.mark_all_read();
            self.lsp_ui.problems_open = false;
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
                cx.notify();
            });
        }));
    }

    fn dismiss_defender_prompt(&mut self, id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let _ = dismiss_path(&path);
        self.notifications.store.dismiss(id);
        cx.notify();
    }

    /// Inspect running/failed language servers and push actionable notifications for failures.
    pub(crate) fn sync_lsp_notifications(&mut self, cx: &mut Context<Self>) {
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
        cx.notify();

        let effective_path = crate::user_path::env_value().to_os_string();
        let work = cx.background_executor().spawn({
            let spec = spec.clone();
            async move { install_language_server(&spec, Some(effective_path.as_os_str())) }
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
                cx.notify();
            });
        });
        self.notifications.lsp_install_tasks.insert(insert_key, task);
    }

    pub(super) fn restart_language_server(&mut self, extension: &str, cx: &mut Context<Self>) {
        self.servers.remove(extension);
        if let Some(root) = self.root.clone() {
            self.notifications
                .reported_lsp_failures
                .remove(&(root, extension.to_owned()));
        }
        self.lsp_ui.last_diag_revisions.remove(extension);
        self.warm_definitions(cx);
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

    pub(super) fn render_notifications_drawer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.notifications.store.open {
            return None;
        }
        let p = self.theme.tokens();
        let islands = self.theme.is_jetbrains_islands();
        let has_items = !self.notifications.store.items.is_empty();
        let can_check_defender = cfg!(windows)
            && self
                .root
                .as_deref()
                .is_some_and(|root| !ssh_project::is_remote(root));

        let mut list = div()
            .flex_1()
            .min_h_0()
            .id("project-notifications-scroll")
            .overflow_y_scroll()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2();

        if !has_items {
            list = list.child(
                div()
                    .py_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("暂无通知")
                    .when(can_check_defender, |el| {
                        el.child(
                            div()
                                .id("notifications-empty-check-defender")
                                .px_2p5()
                                .py_1()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(rgb(p.accent))
                                .border_1()
                                .border_color(rgb(p.border))
                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(root) = this.root.clone() {
                                        this.check_windows_defender_for_root(root, true, cx);
                                    }
                                }))
                                .child("检测 Windows Defender 排除项"),
                        )
                    }),
            );
        } else {
            for item in &self.notifications.store.items {
                let (icon, icon_color) = if item.busy {
                    (Icon::Spinner, p.accent)
                } else {
                    match item.level {
                        NotificationLevel::Info => (Icon::Bell, p.accent),
                        NotificationLevel::Success => (Icon::CheckCircle, 0x22c55eu32),
                        NotificationLevel::Warning => (Icon::Shield, 0xf59e0bu32),
                        NotificationLevel::Error => (Icon::Close, 0xef4444u32),
                    }
                };
                let item_id = item.id;
                let mut actions_row = div().flex().items_center().flex_wrap().gap_3().pt_1();
                let show_actions = !item.busy && !item.actions.is_empty();
                if show_actions {
                    for (action_idx, action) in item.actions.iter().enumerate() {
                        let action_clone = action.clone();
                        let label = action.label();
                        let is_secondary = action.is_secondary();
                        actions_row = actions_row.child(
                            div()
                                .id(gpui::SharedString::from(format!(
                                    "notif-action-{item_id}-{action_idx}"
                                )))
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(rgb(if is_secondary {
                                    p.text_secondary
                                } else {
                                    p.accent
                                }))
                                .hover(|s| s.bg(rgb(p.surface_hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.execute_notification_action(
                                        item_id,
                                        action_clone.clone(),
                                        cx,
                                    );
                                }))
                                .child(label),
                        );
                    }
                }

                list = list.child(
                    div()
                        .id(gpui::SharedString::from(format!("notif-card-{item_id}")))
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(rgb(p.surface_subtle))
                        .border_1()
                        .border_color(rgb(p.border_subtle))
                        .flex()
                        .items_start()
                        .gap_2p5()
                        .child(
                            div()
                                .pt(px(2.))
                                .flex_shrink_0()
                                .child(icon.render(14.).text_color(rgb(icon_color))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(12.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(rgb(p.text))
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(rgb(p.text_muted))
                                                        .child(item.timestamp.clone()),
                                                )
                                                .when(!item.busy, |el| {
                                                    el.child(
                                                        div()
                                                            .id(gpui::SharedString::from(format!(
                                                                "notif-dismiss-{item_id}"
                                                            )))
                                                            .p(px(2.))
                                                            .rounded(px(4.))
                                                            .cursor_pointer()
                                                            .text_color(rgb(p.text_muted))
                                                            .hover(|s| {
                                                                s.bg(rgb(p.surface_hover))
                                                                    .text_color(rgb(p.text))
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.notifications
                                                                        .store
                                                                        .dismiss(item_id);
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(Icon::Close.render(11.)),
                                                    )
                                                }),
                                        ),
                                )
                                .when(!item.detail.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(p.text_secondary))
                                            .child(item.detail.clone()),
                                    )
                                })
                                .when(show_actions, |el| el.child(actions_row)),
                        ),
                );
            }
        }

        Some(
            div()
                .relative()
                .flex_shrink_0()
                .h(px(240.))
                .flex()
                .flex_col()
                .when(islands, |el| {
                    el.mt(px(6.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(gpui::rgba(self.theme.glass_line()))
                        .bg(rgb(p.panel))
                        .overflow_hidden()
                })
                .when(!islands, |el| {
                    el.bg(rgb(p.surface))
                        .border_t_1()
                        .border_color(rgb(p.border))
                })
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
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text))
                                        .child("通知"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child("时间线"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .when(can_check_defender, |el| {
                                    el.child(
                                        div()
                                            .id("project-notifications-check-defender")
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_secondary))
                                            .hover(|s| {
                                                s.bg(rgb(p.surface_subtle))
                                                    .text_color(rgb(p.text))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(root) = this.root.clone() {
                                                    this.check_windows_defender_for_root(
                                                        root, true, cx,
                                                    );
                                                }
                                            }))
                                            .child("检测 Defender"),
                                    )
                                })
                                .when(has_items, |el| {
                                    el.child(
                                        div()
                                            .id("project-notifications-clear")
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.accent))
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.notifications.store.clear_all();
                                                cx.notify();
                                            }))
                                            .child("全部清除"),
                                    )
                                })
                                .child(
                                    div()
                                        .id("project-notifications-close")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .hover(|s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.notifications.store.open = false;
                                            cx.notify();
                                        }))
                                        .child("关闭"),
                                ),
                        ),
                )
                .child(list)
                .when(islands, |el| {
                    el.child(gpui_glint::components::island_corners(self.theme))
                }),
        )
    }
}
