use super::*;
use gpui_glint::components::{
    GroupListGroup, GroupListHeader, GroupListItem, MenuItem, PopupMenuAction, PopupMenuEntry,
    ProjectOption, ProjectSelector,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WorkspacePicker {
    ChatProject,
    BrowserProject,
    ComposerProject,
    ChatSession,
}

fn project_menu_action(
    id: &'static str,
    title: &'static str,
    icon: Icon,
    cx: &mut Context<AgentWorkspace>,
    handler: impl Fn(&mut AgentWorkspace, &mut Window, &mut Context<AgentWorkspace>) + 'static,
) -> PopupMenuEntry {
    PopupMenuAction::in_context(id, title, cx, handler)
        .icon(icon)
        .into()
}

impl AgentWorkspace {
    pub(super) fn remove_project_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.project_grouping.removing.as_ref().unwrap();
        let p = self.theme.palette();
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("移除项目？"),
            )
            .child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .bg(rgb(p.surface_subtle))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(project_grouping::project_label(&self.history, path))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(gpui_glint::paths::display_path(path)),
                    ),
            )
            .child("仅从项目列表移除，磁盘文件和历史会话会保留。再次打开此项目即可恢复。")
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("取消")
                            .kind(ButtonKind::Plain)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "cancel-remove-project".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.project_grouping.removing = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("移除项目")
                            .kind(ButtonKind::Danger)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "confirm-remove-project".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(path) = this.project_grouping.removing.take() {
                                    this.remove_project(path, cx);
                                }
                                cx.notify();
                            })),
                    ),
            );
        let weak = cx.entity().downgrade();
        gpui_glint::components::Dialog::new("remove-project-dialog", body)
            .width(480.)
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.project_grouping.removing = None;
                    cx.notify();
                });
            })
            .render()
    }

    pub(super) fn prune_missing_local_projects(&mut self, cx: &mut Context<Self>) -> bool {
        let missing: Vec<PathBuf> = self
            .history
            .projects
            .iter()
            .filter(|path| !ssh_project::is_remote(path) && !path.is_dir())
            .cloned()
            .collect();
        if missing.is_empty() {
            return false;
        }
        self.history
            .projects
            .retain(|path| !missing.contains(path));
        for path in &missing {
            self.history.removed_projects.insert(path.clone());
            if self.history.agentspace.as_ref() == Some(path) {
                self.history.agentspace = None;
            }
            self.close_project_workspace(path, cx);
        }
        if self
            .browser_project
            .as_ref()
            .is_some_and(|path| missing.contains(path))
        {
            self.browser_project = self.history.projects.first().cloned();
        }
        self.save(cx);
        true
    }

    pub(super) fn remove_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.history.projects.contains(&path) {
            return;
        }
        self.capture_draft(cx);
        self.history.projects.retain(|project| project != &path);
        self.history.removed_projects.insert(path.clone());
        self.close_project_workspace(&path, cx);
        if self.history.agentspace.as_ref() == Some(&path) {
            self.history.agentspace = None;
        }
        if self.history.active().project.as_ref() == Some(&path) {
            let next = self
                .history
                .sessions
                .iter()
                .find(|session| {
                    session
                        .project
                        .as_ref()
                        .is_some_and(|project| self.history.projects.contains(project))
                })
                .map(|session| session.id);
            if let Some(next) = next {
                self.switch(next, cx);
            } else {
                self.history
                    .new_session_for(self.history.projects.first().cloned());
                self.restore_draft(cx);
                self.open_conversation_at_latest();
            }
            self.edits_ui.open = false;
            self.file_preview.open = false;
            self.git_ui.open = false;
            self.terminal_ui.open = false;
            self.project_actions.panel = false;
        }
        self.workspace_picker = None;
        self.project_grouping.editing = None;
        self.git_ui.toasts.update(cx, |toasts, cx| {
            toasts.push(
                gpui_glint::components::Toast::new("已从列表移除项目")
                    .description("文件与历史会话已保留，再次打开项目即可恢复。"),
                cx,
            )
        });
        self.save(cx);
        cx.notify();
    }

    pub fn choose_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.page == crate::Page::Projects {
            let restored = self.history.removed_projects.remove(&path);
            let added = !self.history.projects.contains(&path);
            if added {
                self.history.projects.push(path.clone());
            }
            if added || !self.history.project_metadata.contains_key(&path) {
                self.refresh_project_metadata(vec![path.clone()], cx);
            }
            self.browser_project = Some(path);
            self.workspace_picker = None;
            if added || restored {
                self.save(cx);
            }
            self.open_browser_project(cx);
            return;
        }
        self.capture_draft(cx);
        self.history.removed_projects.remove(&path);
        if !self.history.projects.contains(&path) {
            self.history.projects.push(path.clone());
        }
        self.refresh_project_metadata(vec![path.clone()], cx);
        // Preserve older standalone conversations by migrating them into the
        // first project chosen after the project-only workflow is enabled.
        for session in &mut self.history.sessions {
            if session.project.is_none()
                && (!session.messages.is_empty()
                    || !session.draft.is_empty()
                    || !session.draft_images.is_empty())
            {
                session.project = Some(path.clone());
            }
        }
        let active = self.history.active;
        let running = self.session_busy(active);
        if self.history.active().messages.is_empty() && !running {
            self.history.active_mut().project = Some(path);
        } else if self.history.active().project.as_ref() != Some(&path) {
            self.history.new_session_for(Some(path));
        }
        self.restore_draft(cx);
        images::release_previews(self.image_views.borrow_mut().clear(), cx);
        self.workspace_picker = None;
        if matches!(self.page, crate::Page::Settings | crate::Page::Calendar) {
            self.page = crate::Page::Chat;
        }
        self.save(cx);
        cx.notify();
    }

    pub fn project_selector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.project_selector_at(WorkspacePicker::ComposerProject, cx)
    }

    pub(super) fn project_selector_at(
        &self,
        picker: WorkspacePicker,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected_project = if picker == WorkspacePicker::BrowserProject {
            self.browser_project.as_ref()
        } else {
            self.history.active().project.as_ref()
        };
        let label = selected_project
            .map(|path| project_grouping::project_label(&self.history, path))
            .unwrap_or_else(|| "选择项目".into());
        let icon = selected_project
            .map(|path| project_grouping::project_icon(&self.history, path))
            .unwrap_or(Icon::Folder);
        let (id, trigger_selector) = match picker {
            WorkspacePicker::ChatProject => ("chat-project-selector", "agent-topbar-project"),
            WorkspacePicker::BrowserProject => {
                ("browser-project-selector", "browser-topbar-project")
            }
            WorkspacePicker::ComposerProject => {
                ("composer-project-selector", "composer-project-trigger")
            }
            WorkspacePicker::ChatSession => unreachable!("session picker uses its own list"),
        };
        let query = if self.workspace_picker == Some(picker) {
            self.project_picker_search
                .read(cx)
                .value()
                .trim()
                .to_ascii_lowercase()
        } else {
            String::new()
        };
        let projects = if cfg!(target_os = "macos") || self.workspace_picker == Some(picker) {
            self.history
                .projects
                .iter()
                .filter_map(|path| {
                    let label = project_grouping::project_label(&self.history, path);
                    if !query.is_empty() {
                        let display = gpui_glint::paths::display_path(path).to_ascii_lowercase();
                        if !label.to_ascii_lowercase().contains(&query) && !display.contains(&query)
                        {
                            return None;
                        }
                    }
                    Some(ProjectOption {
                        path: path.clone(),
                        label,
                        icon: project_grouping::project_icon(&self.history, path),
                        selected: selected_project == Some(path),
                        default_space: self.history.agentspace.as_ref() == Some(path),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut actions = vec![
            project_menu_action(
                "picker-open-project",
                "打开本地项目…",
                Icon::FolderOpen,
                cx,
                |this, _, cx| {
                    this.workspace_picker = None;
                    this.open_project(cx);
                    cx.notify();
                },
            ),
            project_menu_action(
                "picker-open-ssh",
                "连接 SSH 项目…",
                Icon::Globe,
                cx,
                |this, window, cx| {
                    this.workspace_picker = None;
                    this.open_ssh_project(window, cx);
                },
            ),
        ];
        if let Some(path) = selected_project.cloned() {
            actions.push(project_menu_action(
                "picker-project-group",
                "项目分组…",
                Icon::Folders,
                cx,
                move |this, _, cx| this.edit_project_group(path.clone(), cx),
            ));
        }
        actions.extend([
            PopupMenuEntry::Separator,
            PopupMenuEntry::Heading("AgentSpace · 新会话默认目录".into()),
            project_menu_action(
                "picker-choose-agentspace",
                "选择默认目录…",
                Icon::Box,
                cx,
                |this, _, cx| {
                    this.workspace_picker = None;
                    this.pick_agentspace(cx);
                },
            ),
        ]);
        if let Some(path) = selected_project
            .filter(|path| {
                !ssh_project::is_remote(path) && self.history.agentspace.as_ref() != Some(*path)
            })
            .cloned()
        {
            actions.push(project_menu_action(
                "picker-set-agentspace",
                "将当前目录设为默认空间",
                Icon::Box,
                cx,
                move |this, _, cx| this.set_agentspace(path.clone(), cx),
            ));
        }
        if self.history.agentspace.is_some() {
            actions.push(project_menu_action(
                "picker-clear-agentspace",
                "取消默认空间",
                Icon::Close,
                cx,
                |this, _, cx| {
                    this.history.agentspace = None;
                    this.workspace_picker = None;
                    this.save(cx);
                    cx.notify();
                },
            ));
        }
        let weak = cx.entity().downgrade();
        let empty_label = if query.is_empty() {
            "暂无项目"
        } else {
            "未找到匹配项目"
        };
        let popover = ProjectSelector::new(id, trigger_selector, label, icon, projects, self.theme)
            .open(self.workspace_picker == Some(picker))
            .search(self.project_picker_search.clone())
            .empty_label(empty_label)
            .menu(actions, move |path, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if picker == WorkspacePicker::ChatProject {
                        this.switch_chat_project(path.to_owned(), cx);
                    } else {
                        this.choose_project(path.to_owned(), cx);
                    }
                });
            });
        self.picker_popover(picker, popover, cx)
    }

    fn switch_chat_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.workspace_picker = None;
        if self.resume_project_chat(&path, cx) {
            return;
        }
        if self.history.active().project.is_none() {
            self.choose_project(path, cx);
        } else {
            self.create_project_chat(path, cx);
        }
    }

    fn resume_project_chat(&mut self, path: &std::path::Path, cx: &mut Context<Self>) -> bool {
        if self.history.active().project.as_deref() == Some(path) {
            cx.notify();
            return true;
        }
        let session = self
            .history
            .sessions
            .iter()
            .filter(|session| session.project.as_deref() == Some(path))
            .max_by_key(|session| session.updated)
            .map(|session| session.id);
        if let Some(session) = session {
            self.switch(session, cx);
            true
        } else {
            false
        }
    }

    fn create_project_chat(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let previous = self.history.active;
        self.history.new_session_for(Some(path));
        let session = std::mem::replace(&mut self.history.active, previous);
        self.switch(session, cx);
        self.save(cx);
    }

    pub(super) fn ensure_project_agent_session(
        &mut self,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        if self.history.active().project.as_deref() == Some(path) {
            return;
        }
        let session = self
            .history
            .sessions
            .iter()
            .filter(|session| session.project.as_deref() == Some(path))
            .max_by_key(|session| session.updated)
            .map(|session| session.id);
        if let Some(session) = session {
            self.switch_session_in_place(session, cx);
        } else {
            self.new_project_agent_session(Some(path.to_path_buf()), cx);
        }
    }

    pub(super) fn new_project_agent_session(
        &mut self,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let previous = self.history.active;
        self.history.new_session_for(path);
        let session = std::mem::replace(&mut self.history.active, previous);
        self.switch_session_in_place(session, cx);
        self.save(cx);
    }

    pub(super) fn quote_project_excerpt(
        &mut self,
        excerpt: &project_files::ProjectExcerpt,
        cx: &mut Context<Self>,
    ) {
        if self.page != crate::Page::Projects {
            return;
        }
        self.ensure_project_agent_session(&excerpt.project, cx);
        self.layout.project_agent_open = true;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        let path = file_preview::reference_path(Some(&excerpt.project), &excerpt.path);
        self.quote_file_excerpt(&path, &excerpt.selection, cx);
    }

    pub(super) fn session_selector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let active = self.history.active();
        let open = self.workspace_picker == Some(WorkspacePicker::ChatSession);
        let trigger = div()
            .debug_selector(|| "agent-topbar-session".into())
            .h(px(28.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(6.))
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(div().max_w(px(200.)).truncate().child(active.title.clone()))
            .child(Icon::disclosure(12., open).text_color(rgb(p.text_muted)));
        let mut sessions = Vec::new();
        if open {
            sessions.extend(
                self.history
                    .sessions
                    .iter()
                    .filter(|session| session.project == active.project),
            );
            sessions.sort_by_key(|session| std::cmp::Reverse(session.updated));
        }
        let content = div()
            .id("session-picker-list")
            .max_h(px(280.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(sessions.into_iter().map(|session| {
                let id = session.id;
                let selector = format!("choose-session:{id}");
                MenuItem::new(SharedString::from(selector.clone()), session.title.clone())
                    .icon(if id == active.id {
                        Icon::CheckCircle
                    } else {
                        Icon::MessageCircle
                    })
                    .theme(self.theme)
                    .render()
                    .debug_selector(move || selector.clone())
                    .when(id == active.id, |row| row.bg(rgb(p.accent_tint)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.history.active != id {
                            if this.page == crate::Page::Projects {
                                this.switch_session_in_place(id, cx);
                            } else {
                                this.switch(id, cx);
                            }
                        } else {
                            this.workspace_picker = None;
                            cx.notify();
                        }
                    }))
            }));
        let popover = Popover::new("chat-session-selector", trigger, content)
            .open(open)
            .trigger_height(28.)
            .width(316.)
            .padding(6.)
            .theme(self.theme);
        self.picker_popover(WorkspacePicker::ChatSession, popover, cx)
    }

    fn picker_popover(
        &self,
        picker: WorkspacePicker,
        popover: Popover,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let is_project_picker = matches!(
            picker,
            WorkspacePicker::ChatProject
                | WorkspacePicker::BrowserProject
                | WorkspacePicker::ComposerProject
        );
        let popover = popover.on_open_change(move |open, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                if open {
                    if is_project_picker {
                        this.prune_missing_local_projects(cx);
                        this.project_picker_search
                            .update(cx, |entry, cx| entry.set_value("", cx));
                        window.focus(&this.project_picker_search.focus_handle(cx), cx);
                    }
                    this.workspace_picker = Some(picker);
                    this.git_ui.picker_open = false;
                } else if this.workspace_picker == Some(picker) {
                    if is_project_picker {
                        this.project_picker_search
                            .update(cx, |entry, cx| entry.set_value("", cx));
                    }
                    this.workspace_picker = None;
                }
                cx.notify();
            });
        });
        if picker == WorkspacePicker::ComposerProject {
            popover.above_trigger()
        } else {
            popover
        }
    }

    pub fn pick_context(&mut self, directories: bool, cx: &mut Context<Self>) {
        if self
            .history
            .active()
            .project
            .as_deref()
            .is_some_and(ssh_project::is_remote)
        {
            self.refresh_project_context(cx);
            self.composer
                .update(cx, |composer, cx| composer.open_context_panel(cx));
            return;
        }
        let session = self.history.active;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: Some(if directories {
                "添加目录".into()
            } else {
                "添加文件".into()
            }),
        });
        cx.spawn(async move |weak, cx| {
            let result = picker.await;
            let _ = weak.update(cx, |this, cx| {
                if this.history.active != session {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) => {
                        this.composer.update(cx, |composer, cx| {
                            for path in paths {
                                composer.add_reference(
                                    gpui_glint::components::ComposerReference::file(
                                        path.to_string_lossy().into_owned(),
                                        directories,
                                    ),
                                    cx,
                                );
                            }
                        });
                        this.capture_draft(cx);
                        this.save(cx);
                    }
                    Ok(Ok(None)) => {}
                    _ => this.provider_error = Some("无法选择文件或目录".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_agentspace(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match agentspace::configure(&path) {
            Ok(path) => {
                self.history.agentspace = Some(path.clone());
                self.choose_project(path, cx);
                self.git_ui.toasts.update(cx, |toasts, cx| toasts.push(
                    gpui_glint::components::Toast::new("已设置默认 AgentSpace")
                        .description("加号将默认使用此目录。在 agentspace.toml 中配置关联仓库，下次发送消息时生效。"), cx));
            }
            Err(error) => self.provider_error = Some(error),
        }
        cx.notify();
    }

    fn pick_agentspace(&mut self, cx: &mut Context<Self>) {
        self.pick_project_directory(true, cx);
    }

    pub fn open_project(&mut self, cx: &mut Context<Self>) {
        self.pick_project_directory(false, cx);
    }

    fn pick_project_directory(&mut self, agentspace: bool, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if agentspace {
                    "选择 AgentSpace 目录"
                } else {
                    "打开项目"
                }
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            let result = picker.await;
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            match path.canonicalize().and_then(|path| {
                                if path.is_dir() {
                                    Ok(PathBuf::from(gpui_glint::paths::display_path(&path)))
                                } else {
                                    Err(std::io::Error::other("not a directory"))
                                }
                            }) {
                                Ok(path) => {
                                    if agentspace {
                                        this.set_agentspace(path, cx);
                                    } else {
                                        this.choose_project(path, cx);
                                    }
                                }
                                Err(_) => this.provider_error = Some("无法打开项目目录".into()),
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.provider_error = Some("无法选择项目目录".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn session_row(session: &model::Session, running: bool, theme: ThemePreset) -> GroupListItem {
    let item = GroupListItem::new(session.id.to_string(), session.title.clone())
        .reserve_icon_space(true)
        .meta(session.updated.format("%H:%M").to_string())
        .action(Icon::Trash)
        .confirm_action("删除此会话？");
    if running {
        return item.icon(Icon::Spinner);
    }
    let status = match session.messages.last().filter(|m| m.role == Role::Notice) {
        Some(m) if m.text.starts_with("请求失败：") || m.text.starts_with("请求未启动：") => {
            Some("失败")
        }
        Some(m) if m.checkpoint => Some("可继续"),
        Some(m) if m.text == "已停止回复。" => Some("已停止"),
        _ => None,
    };
    let danger_color = theme.tokens().danger;
    match (status, session.queued.len()) {
        (None, 0) => item,
        (Some(status), 0) => {
            let item = item.meta(status);
            if status == "失败" {
                item.meta_color(danger_color)
            } else {
                item
            }
        }
        (None, count) => item.meta(format!("待发送 {count}")),
        (Some(status), count) => {
            let item = item.meta(format!("{status} · 待发送 {count}"));
            if status == "失败" {
                item.meta_color(danger_color)
            } else {
                item
            }
        }
    }
}

impl AgentWorkspace {
    pub(super) fn mark_session_attention(&self, groups: &mut [GroupListGroup]) {
        let tokens = self.theme.tokens();
        for group in groups {
            self.mark_session_attention(&mut group.children);
            for item in &mut group.items {
                if !matches!(item.icon, Some(Icon::Spinner)) {
                    continue;
                }
                let Ok(id) = Uuid::parse_str(&item.id) else {
                    continue;
                };
                let run = self.run(id);
                let (label, icon, color) = if run.waiting_for_approval() {
                    ("待批准", Icon::Shield, Some(tokens.warning))
                } else if run.waiting_for_answer() {
                    ("待回答", Icon::MessageCircle, Some(tokens.accent))
                } else if run.retry_status.is_some() {
                    ("重试中", Icon::Spinner, None)
                } else {
                    continue;
                };
                item.meta = Some(label.into());
                item.meta_color = color;
                item.icon = Some(icon);
            }
        }
    }
}

pub fn session_groups(
    history: &History,
    query: &str,
    running: impl IntoIterator<Item = Uuid>,
) -> Vec<GroupListGroup> {
    session_groups_with_partners(history, query, running, &[])
}

pub fn session_groups_with_partners(
    history: &History,
    query: &str,
    running: impl IntoIterator<Item = Uuid>,
    partners: &[partners::Partner],
) -> Vec<GroupListGroup> {
    session_groups_with_partners_themed(
        history,
        query,
        running,
        partners,
        ThemePreset::DEFAULT_LIGHT,
    )
}

pub fn session_groups_with_partners_themed(
    history: &History,
    query: &str,
    running: impl IntoIterator<Item = Uuid>,
    partners: &[partners::Partner],
    theme: ThemePreset,
) -> Vec<GroupListGroup> {
    if history.group_by_partner {
        return partner_session_groups(history, query, running, partners, theme);
    }
    let running: std::collections::HashSet<_> = running.into_iter().collect();
    let query = query.trim().to_lowercase();
    let mut sessions: Vec<_> = history
        .sessions
        .iter()
        .filter(|session| {
            query.is_empty()
                || session.title.to_lowercase().contains(&query)
                || session.project.as_ref().is_some_and(|path| {
                    project_grouping::project_label(history, path)
                        .to_lowercase()
                        .contains(&query)
                        || project_grouping::group_name(history, path)
                            .is_some_and(|name| name.to_lowercase().contains(&query))
                })
                || session
                    .messages
                    .iter()
                    .any(|message| message.text.to_lowercase().contains(&query))
        })
        .collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated));
    let mut groups: Vec<GroupListGroup> = Vec::new();
    if history.group_by_project {
        for path in &history.projects {
            let id = format!("project:{}", path.display());
            if groups.iter().any(|group| group.header.id.as_ref() == id) {
                continue;
            }
            groups.push(GroupListGroup::new(
                GroupListHeader::new(id, project_grouping::project_label(history, path))
                    .icon(project_grouping::project_icon(history, path))
                    .actions([Icon::Plus, Icon::More])
                    .menu([
                        ("设置分组".into(), Icon::Folders),
                        ("移除项目".into(), Icon::Trash),
                    ]),
            ));
        }
    }
    for session in sessions {
        let (id, label, icon) = if history.group_by_project {
            match &session.project {
                Some(path) if !history.removed_projects.contains(path) => (
                    format!("project:{}", path.display()),
                    project_grouping::project_label(history, path),
                    project_grouping::project_icon(history, path),
                ),
                _ => continue,
            }
        } else {
            let day = session.updated.format("%Y-%m-%d").to_string();
            let label = if session.updated.date_naive() == chrono::Local::now().date_naive() {
                "今天".into()
            } else {
                day.clone()
            };
            (format!("date:{day}"), label, Icon::Clock)
        };
        let index = groups
            .iter()
            .position(|group| group.header.id.as_ref() == id)
            .unwrap_or_else(|| {
                groups.push(GroupListGroup::new(
                    GroupListHeader::new(id, label).icon(icon),
                ));
                groups.len() - 1
            });
        groups[index]
            .items
            .push(session_row(session, running.contains(&session.id), theme));
    }
    if history.group_by_project {
        nest_project_groups(history, groups)
    } else {
        groups
    }
}

fn nest_project_groups(history: &History, groups: Vec<GroupListGroup>) -> Vec<GroupListGroup> {
    let mut result: Vec<GroupListGroup> = Vec::new();
    for mut group in groups {
        let Some(path) = group.header.id.strip_prefix("project:").map(PathBuf::from) else {
            result.push(group);
            continue;
        };
        let Some(name) = project_grouping::group_name(history, &path) else {
            result.push(group);
            continue;
        };
        group.header.label = project_grouping::repository_label(history, &path).into();
        let id = format!("project-group:{name}");
        let index = result
            .iter()
            .position(|parent| parent.header.id.as_ref() == id)
            .unwrap_or_else(|| {
                result.push(GroupListGroup::new(
                    GroupListHeader::new(id, name.to_owned()).icon(Icon::Folders),
                ));
                result.len() - 1
            });
        result[index].children.push(group);
    }
    result
}

fn partner_session_groups(
    history: &History,
    query: &str,
    running: impl IntoIterator<Item = Uuid>,
    partners: &[partners::Partner],
    theme: ThemePreset,
) -> Vec<GroupListGroup> {
    let running: std::collections::HashSet<_> = running.into_iter().collect();
    let query = query.trim().to_lowercase();
    let mut groups: Vec<_> = partners
        .iter()
        .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
        .map(|p| {
            GroupListGroup::new(
                GroupListHeader::new(format!("partner:{}", p.id), p.name.clone())
                    .icon(Icon::User)
                    .actions([Icon::Plus, Icon::Settings]),
            )
        })
        .collect();
    let mut sessions: Vec<_> = history.sessions.iter().collect();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.updated));
    for session in sessions {
        let partner = partners.iter().find(|p| Some(p.id) == session.partner_id);
        if !query.is_empty()
            && !session.title.to_lowercase().contains(&query)
            && !session
                .messages
                .iter()
                .any(|m| m.text.to_lowercase().contains(&query))
            && !partner.is_some_and(|p| p.name.to_lowercase().contains(&query))
        {
            continue;
        }
        let (id, label, actions) = match partner {
            Some(p) => (
                format!("partner:{}", p.id),
                p.name.clone(),
                vec![Icon::Plus, Icon::Settings],
            ),
            None => ("partner:none".into(), "普通 Agent".into(), vec![Icon::Plus]),
        };
        let index = groups
            .iter()
            .position(|g| g.header.id.as_ref() == id)
            .unwrap_or_else(|| {
                groups.push(GroupListGroup::new(
                    GroupListHeader::new(id, label)
                        .icon(Icon::User)
                        .actions(actions),
                ));
                groups.len() - 1
            });
        groups[index]
            .items
            .push(session_row(session, running.contains(&session.id), theme));
    }
    groups
}

#[derive(Clone)]
pub(super) enum SessionContextTarget {
    Header(SharedString),
    Item(SharedString),
}

pub(super) struct SessionContextMenu {
    pub(super) target: SessionContextTarget,
    pub(super) position: gpui::Point<gpui::Pixels>,
    pub(super) focus: gpui::FocusHandle,
}

impl AgentWorkspace {
    pub(super) fn expand_all_session_groups(&mut self, cx: &mut Context<Self>) {
        self.group_list.update(cx, |list, cx| list.expand_all(cx));
    }

    pub(super) fn collapse_all_session_groups(&mut self, cx: &mut Context<Self>) {
        self.group_list.update(cx, |list, cx| list.collapse_all(cx));
    }

    pub(super) fn session_context_section(&self) -> Option<ComposerContextSection> {
        let query = self.project_context.query.trim().to_lowercase();
        let mut sessions: Vec<_> = self
            .history
            .sessions
            .iter()
            .filter(|session| session.id != self.history.active)
            .filter(|session| query.is_empty() || session.title.to_lowercase().contains(&query))
            .collect();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated));
        let entries: Vec<_> = sessions
            .into_iter()
            .take(20)
            .map(|session| {
                let time = session.updated.format("%m-%d %H:%M").to_string();
                let description = match &session.project {
                    Some(path) => format!(
                        "{time} · {}",
                        project_grouping::project_label(&self.history, path)
                    ),
                    None => time,
                };
                ComposerContextEntry::new(format!("session:{}", session.id), session.title.clone())
                    .icon(Icon::Clock)
                    .description(description)
                    .insert_mention(false)
            })
            .collect();
        (!entries.is_empty()).then(|| ComposerContextSection::new("会话", entries))
    }

    pub(super) fn select_session_context(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(session) = Uuid::parse_str(id)
            .ok()
            .and_then(|uuid| self.history.sessions.iter().find(|s| s.id == uuid))
        else {
            self.provider_error = Some("引用的会话已不存在，请刷新后重试".into());
            cx.notify();
            return;
        };
        let mut reference = gpui_glint::components::ComposerReference::session(
            session.id.to_string(),
            session.title.clone(),
        );
        reference.set_preview(&format!(
            "会话：{}\nsession_id：{}\n消息数：{}",
            session.title,
            session.id,
            session.message_count()
        ));
        self.composer
            .update(cx, |composer, cx| composer.add_reference(reference, cx));
        self.capture_draft(cx);
        self.save(cx);
    }

    pub(super) fn session_list_context_menu(
        &self,
        _: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.session_context_menu.as_ref()?;
        let mut entries: Vec<PopupMenuEntry> = Vec::new();
        match &state.target {
            SessionContextTarget::Header(group) => {
                if let Some(path) = self
                    .history
                    .projects
                    .iter()
                    .find(|path| format!("project:{}", path.display()) == group.as_ref())
                    .cloned()
                {
                    let new_path = path.clone();
                    entries.push(project_menu_action(
                        "session-ctx-new",
                        "新建会话",
                        Icon::Plus,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.capture_draft(cx);
                            this.history.new_session_for(Some(new_path.clone()));
                            this.restore_draft(cx);
                            this.page = crate::Page::Chat;
                            this.save_draft(cx);
                            cx.notify();
                        },
                    ));
                    let edit_path = path.clone();
                    entries.push(project_menu_action(
                        "session-ctx-group",
                        "设置分组",
                        Icon::Folders,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.edit_project_group(edit_path.clone(), cx);
                        },
                    ));
                    entries.push(PopupMenuEntry::Separator);
                } else if let Some(key) = group.strip_prefix("partner:") {
                    let key = key.to_owned();
                    entries.push(project_menu_action(
                        "session-ctx-partner-new",
                        "新建会话",
                        Icon::Plus,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.partner_group_action(&key, 0, cx);
                        },
                    ));
                    entries.push(PopupMenuEntry::Separator);
                }

                let collapsed = self.group_list.read(cx).is_collapsed(&group);
                let toggle_group = group.clone();
                entries.push(project_menu_action(
                    "session-ctx-toggle-group",
                    if collapsed {
                        "展开此分组"
                    } else {
                        "收缩此分组"
                    },
                    if collapsed {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    cx,
                    move |this, _, cx| {
                        this.session_context_menu = None;
                        this.group_list
                            .update(cx, |list, cx| list.toggle_group(toggle_group.clone(), cx));
                    },
                ));
                entries.push(project_menu_action(
                    "session-ctx-expand-all",
                    "展开全部分组",
                    Icon::ChevronDown,
                    cx,
                    |this, _, cx| {
                        this.session_context_menu = None;
                        this.expand_all_session_groups(cx);
                    },
                ));
                entries.push(project_menu_action(
                    "session-ctx-collapse-all",
                    "收缩全部分组",
                    Icon::ChevronUp,
                    cx,
                    |this, _, cx| {
                        this.session_context_menu = None;
                        this.collapse_all_session_groups(cx);
                    },
                ));

                if let Some(path) = self
                    .history
                    .projects
                    .iter()
                    .find(|path| format!("project:{}", path.display()) == group.as_ref())
                    .cloned()
                {
                    entries.push(PopupMenuEntry::Separator);
                    entries.push(project_menu_action(
                        "session-ctx-remove-project",
                        "移除项目",
                        Icon::Trash,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.project_grouping.editing = None;
                            this.project_grouping.removing = Some(path.clone());
                            cx.notify();
                        },
                    ));
                }
            }
            SessionContextTarget::Item(item) => {
                let id = Uuid::parse_str(&item).ok();
                if let Some(id) = id {
                    entries.push(project_menu_action(
                        "session-ctx-open",
                        "打开会话",
                        Icon::Text,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.switch(id, cx);
                        },
                    ));
                    entries.push(PopupMenuEntry::Separator);
                }
                entries.push(project_menu_action(
                    "session-ctx-expand-all",
                    "展开全部分组",
                    Icon::ChevronDown,
                    cx,
                    |this, _, cx| {
                        this.session_context_menu = None;
                        this.expand_all_session_groups(cx);
                    },
                ));
                entries.push(project_menu_action(
                    "session-ctx-collapse-all",
                    "收缩全部分组",
                    Icon::ChevronUp,
                    cx,
                    |this, _, cx| {
                        this.session_context_menu = None;
                        this.collapse_all_session_groups(cx);
                    },
                ));
                if let Some(id) = id {
                    entries.push(PopupMenuEntry::Separator);
                    entries.push(project_menu_action(
                        "session-ctx-delete",
                        "删除会话",
                        Icon::Trash,
                        cx,
                        move |this, _, cx| {
                            this.session_context_menu = None;
                            this.delete_session(id, cx);
                        },
                    ));
                }
            }
        }

        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "session-list-context-menu",
            self.theme,
            196.,
            cx,
        )
        .track_focus(&state.focus)
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.session_context_menu = None;
            cx.notify();
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                this.session_context_menu = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .children(entries.into_iter().map(|entry| entry.render(self.theme)));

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

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn project_selectors_share_a_menu_and_chat_breadcrumb_switches_sessions(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        let (first_session, recent_session, older_session) = host.update(window, |host, cx| {
            host.history.new_session_for(Some(second.clone()));
            let older = host.history.active;
            host.history.active_mut().draft = "older draft".into();
            host.history.active_mut().updated -= chrono::Duration::minutes(1);
            host.history.new_session_for(Some(second.clone()));
            let recent = host.history.active;
            host.history.new_session_for(Some(first.clone()));
            host.restore_draft(cx);
            host.composer.update(cx, |composer, cx| {
                composer.set_draft("first draft", Vec::new(), cx);
            });
            cx.notify();
            (host.history.active, recent, older)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        let click = |window: &mut gpui::VisualTestContext, selector: &'static str| {
            window.run_until_parked();
            let bounds = window
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector}"));
            window.simulate_click(bounds.center(), Default::default());
            window.run_until_parked();
        };
        let project = |path: &std::path::Path| -> &'static str {
            Box::leak(format!("choose-project:{}", path.display()).into_boxed_str())
        };
        let session =
            |id| -> &'static str { Box::leak(format!("choose-session:{id}").into_boxed_str()) };

        click(window, "composer-project-trigger");
        assert!(window.debug_bounds("picker-open-project").is_some());
        click(window, "agent-topbar-project");
        assert!(window.debug_bounds("picker-open-project").is_some());
        click(window, project(&second));
        host.read_with(window, |host, _| {
            assert_eq!(host.history.active, recent_session)
        });

        click(window, "agent-topbar-session");
        assert!(window.debug_bounds(session(first_session)).is_none());
        click(window, session(older_session));
        host.read_with(window, |host, cx| {
            assert_eq!(host.history.active, older_session);
            assert_eq!(host.composer.read(cx).value(cx), "older draft");
            let first = host
                .history
                .sessions
                .iter()
                .find(|s| s.id == first_session)
                .unwrap();
            assert_eq!(first.draft, "first draft");
        });

        host.update_in(window, |host, window, cx| {
            host.navigate(crate::Page::Projects, window, cx)
        });
        click(window, "browser-topbar-project");
        assert!(window.debug_bounds("picker-open-project").is_some());
        click(window, project(&first));
        host.read_with(window, |host, _| {
            assert_eq!(host.browser_project.as_ref(), Some(&first));
            assert_eq!(host.history.active, older_session);
        });
    }

    #[gpui::test]
    fn agentspace_default_switches_without_moving_existing_sessions(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let project = dir.path().join("project");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(&project).unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(path.clone(), cx));
        let home = home.canonicalize().unwrap();
        host.update_in(window, |host, window, cx| {
            host.choose_project(project.clone(), cx);
            let old = host.history.active;
            host.history
                .active_mut()
                .push(Role::User, "existing".into());
            host.set_agentspace(home.clone(), cx);
            assert_eq!(host.history.agentspace.as_ref(), Some(&home));
            assert_eq!(
                host.history
                    .sessions
                    .iter()
                    .find(|s| s.id == old)
                    .unwrap()
                    .project
                    .as_ref(),
                Some(&project)
            );
            host.choose_project(project.clone(), cx);
            host.new_session(window, cx);
            assert_eq!(host.history.active().project.as_ref(), Some(&home));
            host.history.save(&path).unwrap();
            assert_eq!(
                History::load(&path).unwrap().agentspace.as_ref(),
                Some(&home)
            );
            host.remove_project(home.clone(), cx);
            assert!(host.history.agentspace.is_none());
            assert!(home.join(agentspace::CONFIG_FILE).exists());
        });
    }

    #[gpui::test]
    fn project_more_menu_removes_persistently_and_reopening_restores_history(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("keep.txt"), "keep").unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(path.clone(), cx));
        window.simulate_resize(size(px(1200.), px(900.)));
        let old_session = host.update(window, |host, cx| {
            host.history.projects.push(project.clone());
            host.history.active_mut().project = Some(project.clone());
            host.history
                .active_mut()
                .push(Role::User, "保留这条历史".into());
            cx.notify();
            host.history.active
        });
        let group = SharedString::from(format!("project:{}", project.display()));
        let list = host.read_with(window, |host, _| host.group_list.clone());
        list.update(window, |_, cx| {
            cx.emit(GroupListEvent::HeaderMenuAction {
                group: group.clone(),
                index: 0,
            })
        });
        host.read_with(window, |host, _| {
            assert_eq!(host.project_grouping.editing.as_ref(), Some(&project))
        });
        list.update(window, |_, cx| {
            cx.emit(GroupListEvent::HeaderMenuAction {
                group: group.clone(),
                index: 1,
            })
        });
        host.read_with(window, |host, _| {
            assert!(host.history.projects.contains(&project));
            assert_eq!(host.project_grouping.removing.as_ref(), Some(&project));
        });
        let cancel = window.debug_bounds("cancel-remove-project").unwrap();
        window.simulate_click(cancel.center(), Default::default());
        host.read_with(window, |host, _| {
            assert!(host.project_grouping.removing.is_none());
            assert!(host.history.projects.contains(&project));
        });
        list.update(window, |_, cx| {
            cx.emit(GroupListEvent::HeaderMenuAction { group, index: 1 })
        });
        let confirm = window.debug_bounds("confirm-remove-project").unwrap();
        window.simulate_click(confirm.center(), Default::default());
        host.update(window, |host, _| {
            assert!(!host.history.projects.contains(&project));
            assert_ne!(host.history.active, old_session);
            assert!(
                host.history
                    .sessions
                    .iter()
                    .any(|session| session.id == old_session
                        && session.messages[0].text == "保留这条历史")
            );
            assert!(session_groups(&host.history, "", None).is_empty());
            host.history.save(&path).unwrap();
            let restored = History::load(&path).unwrap();
            assert!(!restored.projects.contains(&project));
            assert!(session_groups(&restored, "", None).is_empty());
        });
        assert_eq!(
            std::fs::read_to_string(project.join("keep.txt")).unwrap(),
            "keep"
        );
        host.update(window, |host, cx| {
            host.choose_project(project.clone(), cx);
            assert!(!host.history.removed_projects.contains(&project));
            assert_eq!(session_groups(&host.history, "", None).len(), 1);
            assert!(
                host.history
                    .sessions
                    .iter()
                    .any(|session| session.id == old_session)
            );
        });
    }

    #[test]
    fn worktree_groups_keep_repository_and_session_identity_across_repositories() {
        let mut history = History::default();
        let core = PathBuf::from("/worktree/core/feat/graph-cache");
        let web = PathBuf::from("/worktree/web/feat/graph-cache");
        for (path, name) in [(&core, "core"), (&web, "web")] {
            history.new_session_for(Some(path.clone()));
            history.project_metadata.insert(
                path.clone(),
                project_grouping::Metadata {
                    repository_name: name.into(),
                    branch: "feat/graph-cache".into(),
                    linked_worktree: true,
                },
            );
        }
        let active = history.active;
        let groups = session_groups(&history, "", Some(active));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].header.label.as_ref(), "feat/graph-cache");
        assert_eq!(groups[0].children.len(), 2);
        assert_eq!(groups[0].children[0].header.label.as_ref(), "core");
        assert_eq!(groups[0].children[1].header.label.as_ref(), "web");
        assert_ne!(
            groups[0].children[0].header.id,
            groups[0].children[1].header.id
        );
        assert_eq!(
            groups[0].children[1].items[0].id.as_ref(),
            active.to_string()
        );
        assert_eq!(groups[0].children[1].items[0].icon, Some(Icon::Spinner));
        assert_eq!(
            session_groups(&history, "core", None)[0].children[0]
                .items
                .len(),
            1
        );
        assert_eq!(
            session_groups(&history, "graph", None)[0]
                .children
                .iter()
                .map(|group| group.items.len())
                .sum::<usize>(),
            2
        );
        history
            .project_group_overrides
            .insert(core.clone(), "custom".into());
        assert_eq!(session_groups(&history, "", None).len(), 2);
        history.project_group_overrides.insert(web, String::new());
        let ungrouped = session_groups(&history, "", None);
        assert!(ungrouped[1].header.label.contains("web"));
        assert!(ungrouped[1].children.is_empty());
    }

    #[test]
    fn companion_groups_include_empty_partners_and_cross_project_sessions_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let repo = partners::Repository::new(dir.path().join("sessions.json"));
        let a = repo.create().unwrap();
        let b = repo.create().unwrap();
        repo.update(a, "知微", "◌", "").unwrap();
        repo.update(b, "林舟", "◌", "").unwrap();
        let ps = repo.list().unwrap();
        let mut h = History::default();
        h.preferred_partner = Some(a);
        h.active_mut().partner_id = Some(a);
        h.active_mut().project = Some("/a".into());
        h.active_mut().push(Role::User, "实现滚动".into());
        let first = h.active;
        h.new_session_for(Some("/b".into()));
        h.active_mut().push(Role::User, "验证边界".into());
        let second = h.active;
        h.group_by_partner = true;
        let groups = session_groups_with_partners(&h, "", Some(first), &ps);
        assert_eq!(groups.len(), 2);
        let group = groups
            .iter()
            .find(|g| g.header.id.as_ref() == format!("partner:{a}"))
            .unwrap();
        assert_eq!(group.items.len(), 2);
        assert!(
            group
                .items
                .iter()
                .any(|i| i.id.as_ref() == first.to_string())
        );
        assert!(
            group
                .items
                .iter()
                .any(|i| i.id.as_ref() == second.to_string())
        );
        assert!(
            groups
                .iter()
                .find(|g| g.header.id.as_ref() == format!("partner:{b}"))
                .unwrap()
                .items
                .is_empty()
        );
        let searched = session_groups_with_partners(&h, "知微", None, &ps);
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].items.len(), 2);
        let by_title = session_groups_with_partners(&h, "验证边界", None, &ps);
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].items.len(), 1);
    }

    #[test]
    fn deleting_every_session_preserves_empty_project_headers() {
        let mut history = History::default();
        history.new_session_for(Some("/project/a".into()));
        let a = history.active;
        history.active_mut().push(Role::User, "A".into());
        history.new_session_for(Some("/project/b".into()));
        let b = history.active;
        history.remove(a);
        history.remove(b);
        let groups = session_groups(&history, "", None);
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().all(|group| group.items.is_empty()));
        assert!(groups.iter().all(|group| group.header.actions.len() == 2));
        history.new_session_for(Some("/project/a".into()));
        assert_eq!(
            history.active().project.as_deref(),
            Some(std::path::Path::new("/project/a"))
        );
    }

    #[gpui::test]
    fn attention_labels_follow_the_current_run_in_nested_groups(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            host.history
                .active_mut()
                .push(Role::Notice, "请求失败：超时".into());
            assert_eq!(
                session_row(host.history.active(), false, ThemePreset::DEFAULT_LIGHT)
                    .meta
                    .as_deref(),
                Some("失败")
            );
            host.history.active_mut().queued.push(model::QueuedPrompt::new(
                1,
                &Default::default(),
                &ComposerSubmission::text("保留排队任务"),
            ));
            assert_eq!(
                session_row(host.history.active(), false, ThemePreset::DEFAULT_LIGHT)
                    .meta
                    .as_deref(),
                Some("失败 · 待发送 1")
            );
            let mut parent = GroupListGroup::new(GroupListHeader::new("group", "工作区"));
            parent.children.push(
                GroupListGroup::new(GroupListHeader::new("project", "项目"))
                    .item(session_row(
                        host.history.active(),
                        true,
                        ThemePreset::DEFAULT_LIGHT,
                    )),
            );
            let (respond, receiver) = tokio::sync::oneshot::channel();
            let run = host.run_mut(host.history.active);
            run.retry_status = Some("重试".into());
            run.approval = Some(app_tools_ui::Approval {
                agent_id: None,
                respond,
                call: tools::ToolCall {
                    id: "a".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({}),
                },
            });
            let mut groups = vec![parent.clone()];
            host.mark_session_attention(&mut groups);
            assert_eq!(
                groups[0].children[0].items[0].meta.as_deref(),
                Some("待批准")
            );
            host.trajectory.open = true;
            host.restore_draft(cx);
            assert!(!host.trajectory.open);
            drop(receiver);
            let mut groups = vec![parent];
            host.mark_session_attention(&mut groups);
            assert_eq!(
                groups[0].children[0].items[0].meta.as_deref(),
                Some("重试中")
            );
        });
    }

    #[test]
    fn only_the_running_session_has_a_leading_icon() {
        let mut history = History::default();
        history.active_mut().project = Some("/project/a".into());
        let running = history.active;
        history.active_mut().push(Role::User, "Running".into());
        history.new_session();
        for state in [None, Some(running)] {
            let groups = session_groups(&history, "", state);
            for item in groups.iter().flat_map(|group| &group.items) {
                if state.is_some() && item.id.as_ref() == running.to_string() {
                    assert!(matches!(item.icon, Some(Icon::Spinner)));
                } else {
                    assert!(item.icon.is_none());
                }
            }
        }
    }

    #[test]
    fn project_sessions_stay_separate_and_support_both_grouping_modes() {
        let mut history = History::default();
        history.new_session_for(Some("/project/a".into()));
        history.active_mut().push(Role::User, "First".into());
        history.new_session_for(Some("/project/b".into()));
        assert_eq!(
            history.active().project.as_deref(),
            Some(std::path::Path::new("/project/b"))
        );
        assert_eq!(session_groups(&history, "", None).len(), 2);
        history.group_by_project = false;
        assert_eq!(session_groups(&history, "", None).len(), 1);
        assert_eq!(session_groups(&history, "First", None)[0].items.len(), 1);
    }

    #[gpui::test]
    fn session_list_supports_context_menu_and_toggle_all_groups(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let mut history = History::default();
        let project = directory.path().join("demo");
        std::fs::create_dir_all(&project).unwrap();
        history.new_session_for(Some(project.clone()));
        history.active_mut().push(Role::User, "Hello".into());
        let session_id = history.active;
        let path = directory.path().join("sessions.json");
        history.save(&path).unwrap();

        let (host, window) = cx.add_window_view(|_, cx| AgentWorkspace::with_path(path, cx));
        host.update(window, |_, cx| cx.notify());

        let selector: &'static str =
            Box::leak(format!("group-list-label:{session_id}").into_boxed_str());
        let item_bounds = window.debug_bounds(selector).unwrap();
        window.simulate_mouse_down(
            item_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        host.read_with(window, |host, _| {
            assert!(host.session_context_menu.is_some());
        });

        let toggle_bounds = window.debug_bounds("toggle-all-session-groups").unwrap();
        window.simulate_click(toggle_bounds.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert!(host.group_list.read(cx).all_collapsed());
        });
        window
            .background_executor
            .advance_clock(std::time::Duration::from_millis(200));
        window.run_until_parked();
        assert!(window.debug_bounds(selector).is_none());

        let toggle_bounds = window.debug_bounds("toggle-all-session-groups").unwrap();
        window.simulate_click(toggle_bounds.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert!(!host.group_list.read(cx).all_collapsed());
        });
        assert!(window.debug_bounds(selector).is_some());
    }

    #[gpui::test]
    fn at_panel_references_sessions_and_filters_by_title(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("agentspace");
        std::fs::create_dir_all(&project).unwrap();
        let path = dir.path().join("sessions.json");

        let (host, window) = cx.add_window_view(|_, cx| AgentWorkspace::with_path(path, cx));
        host.update(window, |host, cx| {
            host.history.new_session_for(Some(project.clone()));
            host.history.active_mut().push(Role::User, "hello".into());
            host.history.active_mut().title = "上传子步骤不评估".into();
            let target_id = host.history.active;
            host.history.new_session_for(Some(project));
            host.history.active_mut().title = "当前会话".into();

            host.filter_project_context("上传", cx);
            let section = host.session_context_section().unwrap();
            assert_eq!(section.entries.len(), 1);
            assert_eq!(section.entries[0].label.as_ref(), "上传子步骤不评估");

            host.filter_project_context("agentspace", cx);
            assert!(host.session_context_section().is_none());

            host.select_session_context(&target_id.to_string(), cx);
            let refs = host.composer.read(cx).references(cx);
            assert_eq!(refs.len(), 1);
            assert_eq!(
                refs[0].session_id.as_deref(),
                Some(target_id.to_string().as_str())
            );
            assert!(refs[0].prompt().contains("session_read"));
        });
    }
}
