//! Project browsing shares the persisted catalog with chat, but never selects a session.
use super::*;
use gpui_glint::components::{
    MenuItem, Select, SelectEvent, SelectOption, context_menu_surface_with_preferences,
    menu_separator,
};
use std::path::Path;

const MAX_LIVE_PROJECT_WORKSPACES: usize = 8;

pub(super) fn projects_topbar_has_metrics_space(
    viewport_width: f32,
    has_host_shell: bool,
    has_repo_select: bool,
    has_branch: bool,
    workspace_tabs: usize,
) -> bool {
    let mut needed = if has_host_shell { 860.0 } else { 700.0 };
    if has_repo_select {
        needed += 190.0;
    }
    if has_branch {
        needed += 120.0;
    }
    if workspace_tabs > 1 {
        needed += (workspace_tabs.min(4) as f32) * 110.0;
    }
    viewport_width >= needed
}

pub(super) struct ProjectWorkspaceTab {
    pub(super) root: PathBuf,
    pub(super) files: Option<Entity<project_files::ProjectFiles>>,
    pub(super) _subscription: Option<Subscription>,
    pub(super) last_used: u64,
}

impl ProjectWorkspaceTab {
    pub(super) fn deferred(root: PathBuf) -> Self {
        Self {
            root,
            files: None,
            _subscription: None,
            last_used: 0,
        }
    }
}

pub(super) struct ProjectTabMenu {
    pub(super) root: PathBuf,
    pub(super) position: gpui::Point<gpui::Pixels>,
    pub(super) focus: gpui::FocusHandle,
}

pub(super) struct ProjectTabsOverflowMenu {
    pub(super) position: gpui::Point<gpui::Pixels>,
    pub(super) focus: gpui::FocusHandle,
}

pub(super) struct ProjectTabsUiState {
    pub(super) scroll: gpui::ScrollHandle,
    pub(super) scroll_anim: Option<Task<()>>,
    pub(super) scroll_state: std::cell::Cell<(bool, bool)>,
    pub(super) pending_reveal: std::cell::Cell<Option<PathBuf>>,
    pub(super) tab_menu: Option<ProjectTabMenu>,
    pub(super) overflow_menu: Option<ProjectTabsOverflowMenu>,
}

impl Default for ProjectTabsUiState {
    fn default() -> Self {
        Self {
            scroll: gpui::ScrollHandle::new(),
            scroll_anim: None,
            scroll_state: std::cell::Cell::new((false, false)),
            pending_reveal: std::cell::Cell::new(None),
            tab_menu: None,
            overflow_menu: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Repositories {
    home: Option<PathBuf>,
    selected: Option<PathBuf>,
    options: Vec<(String, PathBuf)>,
    select: Option<Entity<Select>>,
    task: Option<Task<()>>,
    error: Option<String>,
}

impl Repositories {
    pub(super) fn selected_root(&self) -> Option<PathBuf> {
        self.selected.clone()
    }
}

impl AgentWorkspace {
    pub(super) fn open_browser_project(&mut self, cx: &mut Context<Self>) {
        self.project_files.update(cx, |files, cx| {
            files.set_definition_modifier(self.history.definition_modifier, cx);
        });
        let root = self
            .browser_project
            .clone()
            .filter(|root| self.history.projects.contains(root))
            .or_else(|| self.history.active().project.clone())
            .or_else(|| self.history.projects.first().cloned());
        self.browser_project = root.clone();
        let Some(root) = root else { return };
        if self.browser_repositories.home.as_ref() != Some(&root) {
            self.browser_repositories = Repositories {
                home: Some(root.clone()),
                ..Default::default()
            };
        }
        let selected = self
            .browser_repositories
            .selected
            .clone()
            .unwrap_or_else(|| root.clone());
        self.open_browser_directory(selected, cx);
        self.refresh_browser_repositories(root, cx);
    }

    fn refresh_browser_repositories(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            agentspace::Space::load(&work_root).map(|space| {
                space.map(|space| {
                    let mut options = vec![("空间目录".to_owned(), work_root)];
                    options.extend(
                        space
                            .repositories()
                            .map(|(name, path)| (name.to_owned(), path.to_owned())),
                    );
                    options
                })
            })
        });
        self.browser_repositories.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.browser_repositories.home.as_ref() != Some(&root) {
                    return;
                }
                if let Some(task) = this.browser_repositories.task.take() {
                    task.detach();
                }
                this.browser_repositories.error = None;
                let options = match result {
                    Ok(Some(options)) => options,
                    Ok(None) => {
                        this.browser_repositories.select = None;
                        this.browser_repositories.options.clear();
                        cx.notify();
                        return;
                    }
                    Err(error) => {
                        this.browser_repositories.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                let selected = this
                    .browser_repositories
                    .selected
                    .clone()
                    .filter(|selected| options.iter().any(|(_, path)| path == selected))
                    .unwrap_or_else(|| root.clone());
                let select = cx.new(|cx| {
                    Select::new([], cx)
                        .searchable(true)
                        .width(200.)
                        .theme(this.theme)
                });
                cx.subscribe(&select, |this, _, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(value) = event;
                    if let Some((_, root)) = this
                        .browser_repositories
                        .options
                        .iter()
                        .find(|(_, root)| root.to_string_lossy().as_ref() == value.as_ref())
                    {
                        let root = root.clone();
                        this.browser_repositories.selected = Some(root.clone());
                        this.open_browser_directory(root, cx);
                    }
                })
                .detach();
                select.update(cx, |select, cx| {
                    select.set_options(
                        options
                            .iter()
                            .map(|(name, path)| {
                                SelectOption::new(path.to_string_lossy().into_owned(), name.clone())
                            })
                            .collect::<Vec<_>>(),
                        cx,
                    );
                    select.set_selected(Some(selected.to_string_lossy().into_owned().into()), cx);
                });
                let changed = this
                    .browser_repositories
                    .selected
                    .as_ref()
                    .is_some_and(|old| old != &selected);
                this.browser_repositories.selected = Some(selected.clone());
                this.browser_repositories.options = options;
                this.browser_repositories.select = Some(select);
                if changed && this.page == crate::Page::Projects {
                    this.open_browser_directory(selected, cx);
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn for_each_project_files(
        &self,
        mut f: impl FnMut(&Entity<project_files::ProjectFiles>, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let active_id = self.project_files.entity_id();
        f(&self.project_files, cx);
        for tab in &self.project_workspaces {
            if let Some(files) = &tab.files
                && files.entity_id() != active_id
            {
                f(files, cx);
            }
        }
    }

    fn spawn_project_files(
        &self,
        cx: &mut Context<Self>,
    ) -> (Entity<project_files::ProjectFiles>, Subscription) {
        let owner = cx.entity().downgrade();
        let diff_style = self.history.diff_style;
        let toc_style = self.history.toc_style;
        let md_width = self.history.content_width;
        let definition_modifier = self.history.definition_modifier;
        let commit_state = self.git_commit.clone();
        let theme = self.theme;
        let tools = self.project_files.read(cx).language_tools().clone();
        let extra_actions = self.editor_context_actions.clone();
        let entity = cx.new(|cx| {
            let mut files = project_files::ProjectFiles::new(cx);
            files.set_language_tools(tools, cx);
            if let Some(upgraded) = owner.upgrade() {
                cx.observe(&upgraded, |_, _, cx| cx.notify()).detach();
            }
            files.set_bridge(
                project_files::bridge_adapter::WorkspaceAgentBridge::new(owner),
            );
            files.set_commit_state(commit_state, cx);
            files.set_diff_style(diff_style, cx);
            files.set_toc_style(toc_style, cx);
            files.set_md_content_width(md_width, cx);
            files.set_definition_modifier(definition_modifier, cx);
            files.set_extra_context_actions(extra_actions, cx);
            files.set_theme(theme, cx);
            files
        });
        let sub = cx.subscribe(
            &entity,
            |this, _, excerpt: &project_files::ProjectExcerpt, cx| {
                this.quote_project_excerpt(excerpt, cx);
            },
        );
        cx.subscribe(
            &entity,
            |this, _, action: &project_files::ProjectEditorAction, cx| {
                this.dispatch_editor_action(action.clone(), cx);
            },
        )
        .detach();
        (entity, sub)
    }

    fn sync_open_project_workspaces_history(&mut self, cx: &mut Context<Self>) {
        let open: Vec<PathBuf> = self
            .project_workspaces
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        if self.history.open_project_workspaces != open {
            self.history.open_project_workspaces = open;
            self.save(cx);
        }
    }

    fn evict_idle_project_workspaces(&mut self, active_root: &Path, cx: &mut Context<Self>) {
        loop {
            let live_count = self
                .project_workspaces
                .iter()
                .filter(|tab| tab.files.is_some())
                .count();
            if live_count <= MAX_LIVE_PROJECT_WORKSPACES {
                break;
            }
            let victim = self
                .project_workspaces
                .iter()
                .enumerate()
                .filter(|(_, tab)| {
                    tab.root != active_root
                        && tab
                            .files
                            .as_ref()
                            .is_some_and(|files| !files.read(cx).has_unsaved_files(cx))
                })
                .min_by_key(|(_, tab)| tab.last_used)
                .map(|(index, _)| index);
            let Some(index) = victim else {
                break;
            };
            if let Some(files) = self.project_workspaces[index].files.take() {
                files.update(cx, |files, cx| files.set_visible(false, cx));
            }
            self.project_workspaces[index]._subscription = None;
        }
    }

    fn activate_project_workspace(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.project_tabs_ui.pending_reveal.set(Some(root.clone()));
        self.project_workspace_seq = self.project_workspace_seq.wrapping_add(1);
        let seq = self.project_workspace_seq;
        let visible = self.page == crate::Page::Projects;

        let current_root = self.project_files.read(cx).root().map(PathBuf::from);
        if current_root.as_ref() == Some(&root) {
            if let Some(tab) = self
                .project_workspaces
                .iter_mut()
                .find(|tab| tab.root == root)
            {
                tab.files = Some(self.project_files.clone());
                tab.last_used = seq;
            } else {
                self.project_workspaces.push(ProjectWorkspaceTab {
                    root: root.clone(),
                    files: Some(self.project_files.clone()),
                    _subscription: None,
                    last_used: seq,
                });
            }
            self.project_files.update(cx, |files, cx| {
                files.set_definition_modifier(self.history.definition_modifier, cx);
                files.set_theme(self.theme, cx);
                files.set_visible(visible, cx);
            });
            self.sync_open_project_workspaces_history(cx);
            return;
        }

        if let Some(prev_root) = current_root {
            self.project_files
                .update(cx, |files, cx| files.set_visible(false, cx));
            if let Some(tab) = self
                .project_workspaces
                .iter_mut()
                .find(|tab| tab.root == prev_root)
            {
                tab.files = Some(self.project_files.clone());
            } else {
                self.project_workspaces.push(ProjectWorkspaceTab {
                    root: prev_root,
                    files: Some(self.project_files.clone()),
                    _subscription: None,
                    last_used: seq.saturating_sub(1),
                });
            }
        }

        let reuse_empty = self.project_files.read(cx).root().is_none();
        if let Some(index) = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == root)
        {
            if let Some(existing) = self.project_workspaces[index].files.clone() {
                self.project_files = existing;
            } else if reuse_empty {
                self.project_files
                    .update(cx, |files, cx| files.set_root(root.clone(), cx));
                self.project_workspaces[index].files = Some(self.project_files.clone());
            } else {
                let (entity, sub) = self.spawn_project_files(cx);
                entity.update(cx, |files, cx| files.set_root(root.clone(), cx));
                self.project_files = entity.clone();
                self.project_workspaces[index].files = Some(entity);
                self.project_workspaces[index]._subscription = Some(sub);
            }
            self.project_workspaces[index].last_used = seq;
        } else if reuse_empty {
            self.project_files
                .update(cx, |files, cx| files.set_root(root.clone(), cx));
            self.project_workspaces.push(ProjectWorkspaceTab {
                root: root.clone(),
                files: Some(self.project_files.clone()),
                _subscription: None,
                last_used: seq,
            });
        } else {
            let (entity, sub) = self.spawn_project_files(cx);
            entity.update(cx, |files, cx| files.set_root(root.clone(), cx));
            self.project_files = entity.clone();
            self.project_workspaces.push(ProjectWorkspaceTab {
                root: root.clone(),
                files: Some(entity),
                _subscription: Some(sub),
                last_used: seq,
            });
        }

        self.project_files.update(cx, |files, cx| {
            files.set_definition_modifier(self.history.definition_modifier, cx);
            files.set_theme(self.theme, cx);
            files.set_visible(visible, cx);
        });
        self.evict_idle_project_workspaces(&root, cx);
        self.sync_open_project_workspaces_history(cx);
    }

    fn animate_project_tabs_scroll_to(&mut self, target_x: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
        let target_x = target_x.clamp(-max_x, 0.);
        let start_x = f32::from(self.project_tabs_ui.scroll.offset().x);
        if (target_x - start_x).abs() < 0.5 {
            self.project_tabs_ui.scroll_anim = None;
            self.project_tabs_ui
                .scroll
                .set_offset(gpui::point(px(target_x), px(0.)));
            cx.notify();
            return;
        }
        let duration = std::time::Duration::from_millis(180);
        let frame = std::time::Duration::from_millis(16);
        let started = std::time::Instant::now();
        self.project_tabs_ui.scroll_anim = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(frame).await;
                let progress =
                    (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
                let eased = 1.0 - (1.0 - progress).powi(3);
                let next_x = start_x + (target_x - start_x) * eased;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let max_now =
                            f32::from(this.project_tabs_ui.scroll.max_offset().x).max(0.);
                        let clamped = next_x.clamp(-max_now, 0.);
                        this.project_tabs_ui
                            .scroll
                            .set_offset(gpui::point(px(clamped), px(0.)));
                        if progress >= 1.0 {
                            this.project_tabs_ui.scroll_anim = None;
                        }
                        cx.notify();
                        progress < 1.0
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn scroll_project_tabs_by_step(&mut self, direction: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
        if max_x <= 1.0 {
            return;
        }
        let viewport_w = f32::from(self.project_tabs_ui.scroll.bounds().size.width).max(160.);
        let step = (viewport_w * 0.72).clamp(140., 420.);
        let cur_x = f32::from(self.project_tabs_ui.scroll.offset().x);
        let mut target = (cur_x + direction * step).clamp(-max_x, 0.);
        if target > -28. {
            target = 0.;
        } else if target < -(max_x - 28.) {
            target = -max_x;
        }
        self.animate_project_tabs_scroll_to(target, cx);
    }

    pub(super) fn switch_project_workspace(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.project_tabs_ui.tab_menu = None;
        self.project_tabs_ui.overflow_menu = None;
        if self.select_browser_repository(&root, cx) {
            self.open_browser_directory(root, cx);
        } else {
            if !self.history.projects.contains(&root) {
                self.history.projects.push(root.clone());
            }
            self.browser_project = Some(root);
            self.open_browser_project(cx);
        }
    }

    fn close_project_workspaces(
        &mut self,
        roots: &[PathBuf],
        preferred_active: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.project_tabs_ui.tab_menu = None;
        self.project_tabs_ui.overflow_menu = None;
        if roots.is_empty() {
            return;
        }
        let active_root = self.project_files.read(cx).root().map(PathBuf::from);
        let was_active = active_root
            .as_ref()
            .is_some_and(|root| roots.iter().any(|target| target == root))
            || self
                .browser_project
                .as_ref()
                .is_some_and(|root| roots.iter().any(|target| target == root));

        let mut kept = Vec::with_capacity(self.project_workspaces.len());
        let mut removed_any = false;
        for tab in std::mem::take(&mut self.project_workspaces) {
            if roots.iter().any(|target| target == &tab.root) {
                removed_any = true;
                if let Some(files) = tab.files {
                    files.update(cx, |files, cx| files.set_visible(false, cx));
                }
            } else {
                kept.push(tab);
            }
        }
        self.project_workspaces = kept;
        if !removed_any {
            return;
        }
        if self.project_workspaces.len() <= 1 {
            self.project_tabs_ui.scroll_anim = None;
            self.project_tabs_ui.scroll_state.set((false, false));
        }

        if was_active {
            let next_index = preferred_active
                .as_ref()
                .and_then(|preferred| {
                    self.project_workspaces
                        .iter()
                        .position(|tab| &tab.root == preferred)
                })
                .or_else(|| {
                    self.project_workspaces
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, tab)| tab.last_used)
                        .map(|(idx, _)| idx)
                });
            if let Some(next_index) = next_index {
                let next_root = self.project_workspaces[next_index].root.clone();
                if let Some(existing) = self.project_workspaces[next_index].files.clone() {
                    self.project_files = existing;
                } else {
                    let (entity, sub) = self.spawn_project_files(cx);
                    self.project_files = entity;
                    self.project_workspaces[next_index]._subscription = Some(sub);
                }
                self.switch_project_workspace(next_root, cx);
            } else {
                self.browser_project = None;
                self.browser_repositories = Repositories::default();
                let (entity, sub) = self.spawn_project_files(cx);
                entity.update(cx, |files, cx| files.set_visible(false, cx));
                self.project_files = entity;
                self._subscriptions.push(sub);
                self.sync_open_project_workspaces_history(cx);
                cx.notify();
            }
        } else {
            self.sync_open_project_workspaces_history(cx);
            cx.notify();
        }
    }

    pub(super) fn close_project_workspace(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.close_project_workspaces(&[root.to_path_buf()], None, cx);
    }

    fn close_project_workspaces_to_left(&mut self, anchor: &Path, cx: &mut Context<Self>) {
        let Some(index) = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor)
        else {
            return;
        };
        let roots: Vec<PathBuf> = self.project_workspaces[..index]
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(anchor.to_path_buf()), cx);
    }

    fn close_project_workspaces_to_right(&mut self, anchor: &Path, cx: &mut Context<Self>) {
        let Some(index) = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor)
        else {
            return;
        };
        let roots: Vec<PathBuf> = self.project_workspaces[index + 1..]
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(anchor.to_path_buf()), cx);
    }

    fn close_other_project_workspaces(&mut self, keep: &Path, cx: &mut Context<Self>) {
        let roots: Vec<PathBuf> = self
            .project_workspaces
            .iter()
            .filter(|tab| tab.root != keep)
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(keep.to_path_buf()), cx);
    }

    pub(super) fn project_workspace_tab_context_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.page != crate::Page::Projects {
            return None;
        }
        let state = self.project_tabs_ui.tab_menu.as_ref()?;
        let anchor_root = state.root.clone();
        let anchor_index = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor_root)?;
        let has_left = anchor_index > 0;
        let has_right = anchor_index + 1 < self.project_workspaces.len();
        let has_others = self.project_workspaces.len() > 1;
        let close_root = anchor_root.clone();
        let left_root = anchor_root.clone();
        let right_root = anchor_root.clone();
        let others_root = anchor_root;
        let menu = context_menu_surface_with_preferences("project-tab-menu", self.theme, 168., cx)
            .debug_selector(|| "project-tab-menu".into())
            .track_focus(&state.focus)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.project_tabs_ui.tab_menu = None;
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.project_tabs_ui.tab_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                MenuItem::new("project-tab-menu-close", "关闭当前")
                    .icon(Icon::Close)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-tab-menu-close".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_tabs_ui.tab_menu = None;
                        this.close_project_workspace(&close_root, cx);
                    })),
            )
            .child(menu_separator(self.theme))
            .child(
                MenuItem::new("project-tab-menu-close-left", "关闭左侧")
                    .icon(Icon::ArrowLeft)
                    .disabled(!has_left)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-tab-menu-close-left".into())
                    .when(has_left, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.project_tabs_ui.tab_menu = None;
                            this.close_project_workspaces_to_left(&left_root, cx);
                        }))
                    }),
            )
            .child(
                MenuItem::new("project-tab-menu-close-right", "关闭右侧")
                    .icon(Icon::ChevronRight)
                    .disabled(!has_right)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-tab-menu-close-right".into())
                    .when(has_right, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.project_tabs_ui.tab_menu = None;
                            this.close_project_workspaces_to_right(&right_root, cx);
                        }))
                    }),
            )
            .child(
                MenuItem::new("project-tab-menu-close-others", "关闭其他")
                    .icon(Icon::Close)
                    .disabled(!has_others)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-tab-menu-close-others".into())
                    .when(has_others, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.project_tabs_ui.tab_menu = None;
                            this.close_other_project_workspaces(&others_root, cx);
                        }))
                    }),
            );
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

    pub(super) fn project_workspace_tabs_overflow_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.page != crate::Page::Projects || self.project_workspaces.len() <= 1 {
            return None;
        }
        let state = self.project_tabs_ui.overflow_menu.as_ref()?;
        let active_root = self.project_files.read(cx).root().map(PathBuf::from);
        let mut menu = context_menu_surface_with_preferences(
            "project-tabs-overflow-menu",
            self.theme,
            224.,
            cx,
        )
        .debug_selector(|| "project-tabs-overflow-menu".into())
        .max_h(px(320.))
        .overflow_y_scroll()
        .track_focus(&state.focus)
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.project_tabs_ui.overflow_menu = None;
            cx.notify();
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                this.project_tabs_ui.overflow_menu = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for (idx, tab) in self.project_workspaces.iter().enumerate() {
            let root = tab.root.clone();
            let is_active = active_root.as_ref() == Some(&tab.root);
            let label = project_grouping::project_label(&self.history, &tab.root);
            let icon = if is_active {
                Icon::CheckCircle
            } else {
                project_grouping::project_icon(&self.history, &tab.root)
            };
            menu = menu.child(
                MenuItem::new(("project-tabs-overflow-item", idx), label)
                    .icon(icon)
                    .theme(self.theme)
                    .render()
                    .debug_selector(move || format!("project-tabs-overflow-item:{idx}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_tabs_ui.overflow_menu = None;
                        this.switch_project_workspace(root.clone(), cx);
                    })),
            );
        }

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

    pub(super) fn open_browser_directory(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.activate_project_workspace(root, cx);
        self.refresh_git_repository(true, cx);
        cx.notify();
    }

    pub(super) fn focus_go_server_project(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(crate::Page::Projects, window, cx);
        if self.project_files.read(cx).root() == Some(root.as_path()) {
            return;
        }
        if self.select_browser_repository(&root, cx) {
            self.open_browser_directory(root, cx);
        } else {
            self.choose_project(root, cx);
        }
    }

    pub(super) fn select_browser_repository(
        &mut self,
        root: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .browser_repositories
            .options
            .iter()
            .any(|(_, path)| path == root)
        {
            self.browser_repositories.selected = Some(root.to_path_buf());
            if let Some(select) = &self.browser_repositories.select {
                select.update(cx, |select, cx| {
                    select.set_selected(Some(root.to_string_lossy().into_owned().into()), cx);
                });
            }
            true
        } else {
            false
        }
    }

    pub(super) fn sync_system_metrics(&mut self, cx: &mut Context<Self>) {
        if self.page != crate::Page::Projects
            || !glint_ide::settings::active_feature_toggles(cx).system_metrics_bar
        {
            self.system_metrics.task = None;
            if !glint_ide::settings::active_feature_toggles(cx).system_metrics_bar {
                self.system_metrics.snapshot = None;
            }
            return;
        }
        if self.system_metrics.task.is_some() {
            return;
        }
        let executor = cx.background_executor().clone();
        self.system_metrics.task = Some(cx.spawn(async move |weak, cx| {
            let mut prev_ticks = executor.spawn(async { system_metrics::read_cpu_ticks() }).await;
            let mut first = true;
            loop {
                let wait = if first {
                    std::time::Duration::from_millis(250)
                } else {
                    std::time::Duration::from_secs(2)
                };
                first = false;
                executor.timer(wait).await;
                let prev = prev_ticks;
                let (next_ticks, snapshot) = executor
                    .spawn(async move { system_metrics::sample_snapshot(prev) })
                    .await;
                prev_ticks = next_ticks;
                let Some(snapshot) = snapshot else {
                    continue;
                };
                let alive = weak
                    .update(cx, |this, cx| {
                        let changed = this
                            .system_metrics
                            .snapshot
                            .is_none_or(|old| old.display_changed(&snapshot));
                        this.system_metrics.snapshot = Some(snapshot);
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
    }

    fn system_metrics_color(&self, percent: f32) -> u32 {
        if percent >= 90.0 {
            self.theme.color(0xdc2626)
        } else if percent >= 75.0 {
            self.theme.color(0xd97706)
        } else {
            self.theme.palette().text
        }
    }

    pub(super) fn projects_topbar(
        &self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme.palette();
        let explorer_visible = self.project_files.read(cx).is_explorer_visible();
        let branch_selector = self.git_branch_selector(cx);
        let show_system_metrics =
            glint_ide::settings::active_feature_toggles(cx).system_metrics_bar
                && projects_topbar_has_metrics_space(
                    viewport_width,
                    self.host_shell.is_some(),
                    self.browser_repositories.select.is_some(),
                    branch_selector.is_some(),
                    self.project_workspaces.len(),
                );
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(if self.host_shell.is_some() {
                0.
            } else if cfg!(target_os = "macos") {
                80.
            } else {
                16.
            }))
            .pr_3()
            .text_size(px(12.))
            .debug_selector(|| "projects-topbar".into())
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起文件目录")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-topbar-sidebar".into())
                    .when(explorer_visible, |button| button.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project_files
                            .update(cx, |files, cx| files.toggle_explorer(cx));
                    })),
            )
            .child(self.project_selector_at(project_ui::WorkspacePicker::BrowserProject, cx))
            .when_some(self.browser_repositories.select.clone(), |bar, select| {
                if select.read(cx).theme_preset() != self.theme {
                    select.update(cx, |select, cx| select.set_theme(self.theme, cx));
                }
                bar.child(div().text_color(rgb(p.text_muted)).child("关联项目"))
                    .child(
                        div()
                            .debug_selector(|| "browser-repository-select".into())
                            .child(select),
                    )
            })
            .children(branch_selector)
            .when(self.project_workspaces.len() > 1, |bar| {
                let active_root = self.project_files.read(cx).root().map(PathBuf::from);
                let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
                let cur_x = f32::from(self.project_tabs_ui.scroll.offset().x);
                let can_scroll_left = max_x > 1.0 && -cur_x > 1.0;
                let can_scroll_right = max_x > 1.0 && -cur_x < max_x - 1.0;
                let has_overflow = can_scroll_left || can_scroll_right;
                self.project_tabs_ui
                    .scroll_state
                    .set((can_scroll_left, can_scroll_right));
                let weak_prepaint = cx.entity().downgrade();
                let tabs_scroll_for_prepaint = self.project_tabs_ui.scroll.clone();
                bar.child(div().w(px(1.)).h(px(14.)).flex_shrink_0().bg(rgb(p.border)))
                    .when(can_scroll_left, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-prev")
                                    .debug_selector(|| "project-workspace-tabs-prev".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_project_tabs_by_step(1., cx);
                                    }))
                                    .child(
                                        Icon::ChevronRight
                                            .render(13.)
                                            .with_transformation(gpui::Transformation::rotate(
                                                gpui::percentage(0.5),
                                            )),
                                    ),
                                "向左滚动项目标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        div()
                            .id("project-workspace-tabs")
                            .debug_selector(|| "project-workspace-tabs".into())
                            .track_scroll(&self.project_tabs_ui.scroll)
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .flex_shrink_1()
                            .overflow_x_scroll()
                            .on_scroll_wheel(cx.listener(
                                |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                    let max_x = f32::from(
                                        this.project_tabs_ui.scroll.max_offset().x,
                                    )
                                    .max(0.);
                                    if max_x <= 1.0 {
                                        return;
                                    }
                                    let delta = event.delta.pixel_delta(px(28.));
                                    this.project_tabs_ui.scroll_anim = None;
                                    if delta.x.abs() <= px(0.01) && delta.y.abs() > px(0.01) {
                                        let cur_x =
                                            f32::from(this.project_tabs_ui.scroll.offset().x);
                                        let next_x =
                                            (cur_x + f32::from(delta.y)).clamp(-max_x, 0.);
                                        this.project_tabs_ui
                                            .scroll
                                            .set_offset(gpui::point(px(next_x), px(0.)));
                                        cx.stop_propagation();
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_children_prepainted(move |children, _, cx| {
                                        let max_x = f32::from(
                                            tabs_scroll_for_prepaint.max_offset().x,
                                        )
                                        .max(0.);
                                        let cur_x =
                                            f32::from(tabs_scroll_for_prepaint.offset().x);
                                        let next_state = (
                                            max_x > 1.0 && -cur_x > 1.0,
                                            max_x > 1.0 && -cur_x < max_x - 1.0,
                                        );
                                        let viewport = tabs_scroll_for_prepaint.bounds();
                                        let mut reveal_target: Option<f32> = None;
                                        let mut needs_notify = false;
                                        if let Some(entity) = weak_prepaint.upgrade() {
                                            let ws = entity.read(cx);
                                            if ws.project_tabs_ui.scroll_state.get() != next_state {
                                                ws.project_tabs_ui.scroll_state.set(next_state);
                                                needs_notify = true;
                                            }
                                            if let Some(target_root) =
                                                ws.project_tabs_ui.pending_reveal.take()
                                                && max_x > 1.0
                                                && let Some(idx) = ws
                                                    .project_workspaces
                                                    .iter()
                                                    .position(|tab| tab.root == target_root)
                                                && let Some(item) = children.get(idx)
                                            {
                                                if item.left() < viewport.left() {
                                                    reveal_target = Some(
                                                        (cur_x
                                                            + f32::from(
                                                                viewport.left() - item.left(),
                                                            )
                                                            + 8.)
                                                            .clamp(-max_x, 0.),
                                                    );
                                                } else if item.right() > viewport.right() {
                                                    reveal_target = Some(
                                                        (cur_x
                                                            - f32::from(
                                                                item.right() - viewport.right(),
                                                            )
                                                            - 8.)
                                                            .clamp(-max_x, 0.),
                                                    );
                                                }
                                            }
                                        }
                                        if let Some(target_x) = reveal_target {
                                            let weak = weak_prepaint.clone();
                                            cx.defer(move |cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.animate_project_tabs_scroll_to(
                                                        target_x, cx,
                                                    );
                                                });
                                            });
                                        } else if needs_notify {
                                            let weak = weak_prepaint.clone();
                                            cx.defer(move |cx| {
                                                let _ = weak.update(cx, |_, cx| cx.notify());
                                            });
                                        }
                                    })
                                    .children(self.project_workspaces.iter().enumerate().map(
                                        |(idx, tab)| {
                                            let is_active =
                                                active_root.as_ref() == Some(&tab.root);
                                            let label = project_grouping::project_label(
                                                &self.history,
                                                &tab.root,
                                            );
                                            let icon = project_grouping::project_icon(
                                                &self.history,
                                                &tab.root,
                                            );
                                            let (unsaved, has_changes) = tab
                                                .files
                                                .as_ref()
                                                .map(|files| {
                                                    let f = files.read(cx);
                                                    (
                                                        f.has_unsaved_files(cx),
                                                        f.has_git_changes(),
                                                    )
                                                })
                                                .unwrap_or((false, false));
                                            let switch_root = tab.root.clone();
                                            let middle_close_root = tab.root.clone();
                                            let menu_root = tab.root.clone();
                                            let close_root = tab.root.clone();
                                            div()
                                                .id(("project-workspace-tab", idx))
                                                .debug_selector(move || {
                                                    format!("project-workspace-tab:{idx}")
                                                })
                                                .h(px(24.))
                                                .px_2()
                                                .rounded(px(6.))
                                                .border_1()
                                                .border_color(if is_active {
                                                    if self.theme == ThemePreset::JetBrainsDark {
                                                        gpui::rgba(0xffffff14)
                                                    } else {
                                                        rgb(p.border).into()
                                                    }
                                                } else {
                                                    gpui::rgba(0x00000000)
                                                })
                                                .bg(if is_active {
                                                    if self.theme == ThemePreset::JetBrainsDark {
                                                        gpui::rgba(0xffffff0c)
                                                    } else {
                                                        rgb(p.surface_subtle).into()
                                                    }
                                                } else {
                                                    gpui::rgba(0x00000000)
                                                })
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.switch_project_workspace(
                                                        switch_root.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .on_mouse_down(
                                                    gpui::MouseButton::Middle,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.close_project_workspace(
                                                            &middle_close_root,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .on_mouse_down(
                                                    gpui::MouseButton::Right,
                                                    cx.listener(
                                                        move |this,
                                                              event: &gpui::MouseDownEvent,
                                                              window,
                                                              cx| {
                                                            cx.stop_propagation();
                                                            this.session_context_menu = None;
                                                            this.project_tabs_ui.overflow_menu =
                                                                None;
                                                            let focus = cx.focus_handle();
                                                            window.focus(&focus, cx);
                                                            this.project_tabs_ui.tab_menu =
                                                                Some(ProjectTabMenu {
                                                                    root: menu_root.clone(),
                                                                    position: event.position,
                                                                    focus,
                                                                });
                                                            cx.notify();
                                                        },
                                                    ),
                                                )
                                                .child(
                                                    icon.render(12.).flex_shrink_0().text_color(
                                                        rgb(if is_active {
                                                            p.text
                                                        } else {
                                                            p.text_muted
                                                        }),
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .max_w(px(120.))
                                                        .truncate()
                                                        .text_size(px(11.5))
                                                        .when(is_active, |d| {
                                                            d.font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(p.text))
                                                        })
                                                        .when(!is_active, |d| {
                                                            d.text_color(rgb(p.text_muted))
                                                        })
                                                        .child(label),
                                                )
                                                .when(unsaved || has_changes, |row| {
                                                    let tip = match (unsaved, has_changes) {
                                                        (true, true) => {
                                                            "存在未保存文件和 Git 变更"
                                                        }
                                                        (true, false) => "存在未保存文件",
                                                        (false, true) => "存在 Git 变更",
                                                        (false, false) => unreachable!(),
                                                    };
                                                    row.child(
                                                        gpui_glint::components::Tooltip::new(
                                                            div()
                                                                .id((
                                                                    "project-workspace-tab-status",
                                                                    idx,
                                                                ))
                                                                .p(px(2.))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(
                                                                    div()
                                                                        .size(px(5.))
                                                                        .rounded_full()
                                                                        .flex_shrink_0()
                                                                        .bg(rgb(if unsaved {
                                                                            self.theme
                                                                                .color(0xd97706)
                                                                        } else {
                                                                            p.accent
                                                                        })),
                                                                ),
                                                            tip,
                                                        )
                                                        .theme(self.theme)
                                                        .render(cx),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id(("project-workspace-tab-close", idx))
                                                        .debug_selector(move || {
                                                            format!(
                                                                "project-workspace-tab-close:{idx}"
                                                            )
                                                        })
                                                        .size(px(16.))
                                                        .flex_shrink_0()
                                                        .rounded(px(4.))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_color(rgb(p.text_muted))
                                                        .hover(|s| {
                                                            s.bg(rgb(p.border))
                                                                .text_color(rgb(p.text))
                                                        })
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.close_project_workspace(
                                                                    &close_root,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(Icon::Close.render(10.)),
                                                )
                                        },
                                    )),
                            ),
                    )
                    .when(can_scroll_right, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-next")
                                    .debug_selector(|| "project-workspace-tabs-next".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_project_tabs_by_step(-1., cx);
                                    }))
                                    .child(Icon::ChevronRight.render(13.)),
                                "向右滚动项目标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .when(has_overflow, |bar| {
                        bar.child(
                            gpui_glint::components::Tooltip::new(
                                div()
                                    .id("project-workspace-tabs-overflow")
                                    .debug_selector(|| "project-workspace-tabs-overflow".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(
                                            |this,
                                             event: &gpui::MouseDownEvent,
                                             window,
                                             cx| {
                                                cx.stop_propagation();
                                                this.session_context_menu = None;
                                                this.project_tabs_ui.tab_menu = None;
                                                if this.project_tabs_ui.overflow_menu.is_some() {
                                                    this.project_tabs_ui.overflow_menu = None;
                                                } else {
                                                    let focus = cx.focus_handle();
                                                    window.focus(&focus, cx);
                                                    this.project_tabs_ui.overflow_menu =
                                                        Some(ProjectTabsOverflowMenu {
                                                            position: gpui::point(
                                                                event.position.x,
                                                                event.position.y + px(14.),
                                                            ),
                                                            focus,
                                                        });
                                                }
                                                cx.notify();
                                            },
                                        ),
                                    )
                                    .child(Icon::ChevronDown.render(12.)),
                                "查看全部已打开项目",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
            })
            .when_some(self.browser_repositories.error.clone(), |bar, error| {
                bar.child(
                    gpui_glint::components::Tooltip::new(
                        div()
                            .id("browser-repository-error")
                            .size(px(18.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(self.theme.color(0xd97706)))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(self.theme.color(0xd97706)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("!"),
                        error,
                    )
                    .theme(self.theme)
                    .render(cx),
                )
            })
            .child(window_drag_region())
            .when(show_system_metrics, |bar| {
                bar.when_some(self.system_metrics.snapshot(), |bar, metrics| {
                    let cpu_color = self.system_metrics_color(metrics.cpu_percent);
                    let mem_color = self.system_metrics_color(metrics.memory_percent);
                    let pill = div()
                        .id("project-topbar-system-metrics")
                        .debug_selector(|| "project-topbar-system-metrics".into())
                        .h(px(26.))
                        .px(px(8.))
                        .flex_shrink_0()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(if self.theme == ThemePreset::JetBrainsDark {
                            gpui::rgba(0xffffff12)
                        } else {
                            rgb(p.border).into()
                        })
                        .bg(rgb(if self.theme.is_dark() {
                            p.panel
                        } else {
                            p.surface
                        }))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child("CPU")
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(cpu_color))
                                        .child(format!("{}%", metrics.rounded_cpu())),
                                ),
                        )
                        .child(div().opacity(0.4).child("·"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child("内存")
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(mem_color))
                                        .child(format!("{}%", metrics.rounded_memory())),
                                ),
                        );
                    bar.child(
                        gpui_glint::components::Tooltip::new(pill, metrics.format_tooltip())
                            .theme(self.theme)
                            .render(cx),
                    )
                })
            })
            .child(self.command_palette_trigger(
                "project-command-trigger",
                "project-topbar-search",
                cx,
            ))
            .child(
                IconButton::new(Icon::Refresh, "刷新项目")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_browser_project(cx);
                        this.project_files.update(cx, |files, cx| {
                            files.refresh(cx);
                            files.refresh_graph(cx);
                        });
                    })),
            )
            .child({
                let agent_open = self.layout.project_agent_open;
                let tip = if agent_open {
                    "收起 Agent 侧栏"
                } else {
                    "打开 Agent 侧栏"
                };
                let btn = IconButton::new(Icon::MessageCircle, tip)
                    .plain()
                    .theme(self.theme)
                    .render()
                    .id("project-agent-sidebar-toggle")
                    .debug_selector(|| "project-agent-sidebar-toggle".into())
                    .when(agent_open, |b| {
                        b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_project_agent_sidebar(Some(window), cx);
                    }));
                gpui_glint::components::Tooltip::new(btn, tip)
                    .theme(self.theme)
                    .render(cx)
            })
            .when(!self.background_tasks.host, |bar| {
                bar.child(self.background_tasks_menu(cx))
            })
    }

    pub(super) fn toggle_project_agent_sidebar(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.layout.project_agent_open = !self.layout.project_agent_open;
        if self.layout.project_agent_open {
            self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
            if let Some(root) = self
                .browser_repositories
                .selected_root()
                .or_else(|| self.browser_project.clone())
            {
                self.ensure_project_agent_session(&root, cx);
            }
            let focus = self.composer.focus_handle(cx);
            if let Some(window) = window {
                window.focus(&focus, cx);
            } else if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            }
        }
        cx.notify();
    }

    fn project_agent_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let tokens = self.theme.tokens();
        let islands = self.theme.is_jetbrains_islands();
        let island_border = gpui::rgba(self.theme.glass_line());
        let new_session = IconButton::new(Icon::Plus, "新建会话")
            .plain()
            .theme(self.theme)
            .render()
            .id("project-agent-new-session")
            .debug_selector(|| "project-agent-new-session".into())
            .on_click(cx.listener(|this, _, window, cx| {
                let root = this
                    .browser_repositories
                    .selected_root()
                    .or_else(|| this.browser_project.clone());
                this.new_project_agent_session(root, cx);
                window.focus(&this.composer.focus_handle(cx), cx);
            }));
        let expand = IconButton::new(Icon::Expand, "在 Agent 页中打开")
            .plain()
            .theme(self.theme)
            .render()
            .id("project-agent-expand")
            .debug_selector(|| "project-agent-expand".into())
            .on_click(cx.listener(|this, _, window, cx| {
                this.navigate(crate::Page::Chat, window, cx);
            }));
        let close = IconButton::new(Icon::Close, "收起 Agent 侧栏")
            .plain()
            .theme(self.theme)
            .render()
            .id("project-agent-close")
            .debug_selector(|| "project-agent-close".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.layout.project_agent_open = false;
                cx.notify();
            }));
        let card = div()
            .id("project-agent-sidebar")
            .debug_selector(|| "project-agent-sidebar".into())
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(islands, |el| {
                el.rounded(px(10.))
                    .border_1()
                    .border_color(island_border)
                    .bg(rgb(p.panel))
            })
            .when(!islands, |el| {
                el.border_l_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.workspace))
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(if islands { 44. } else { 36. }))
                    .flex_shrink_0()
                    .px(px(if islands { 12. } else { 10. }))
                    .border_b_1()
                    .border_color(rgb(if islands {
                        tokens.border_subtle
                    } else {
                        p.border
                    }))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.session_selector(cx))
                    .child(div().flex_1())
                    .child(
                        gpui_glint::components::Tooltip::new(new_session, "新建会话")
                            .theme(self.theme)
                            .render(cx),
                    )
                    .child(
                        gpui_glint::components::Tooltip::new(expand, "在 Agent 页中打开")
                            .theme(self.theme)
                            .render(cx),
                    )
                    .child(
                        gpui_glint::components::Tooltip::new(close, "收起 Agent 侧栏")
                            .theme(self.theme)
                            .render(cx),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.content(cx)))
            .when(islands, |el| {
                el.child(gpui_glint::components::island_corners(self.theme))
            });
        div()
            .w(px(self.layout.right_sidebar_width))
            .min_w(px(320.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(card)
    }

    pub(super) fn projects_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let main = div().flex_1().min_w_0().min_h_0().h_full();
        let main = if self.browser_project.is_some() {
            let bottom_terminal = self
                .show_bottom_terminal()
                .then(|| self.project_terminal_sidebar(cx).into_any_element());
            self.project_files.update(cx, |files, cx| {
                files.set_theme(self.theme, cx);
                files.set_external_status_bar(true);
                files.set_bottom_panel(bottom_terminal);
            });
            main.child(self.project_files.clone())
        } else {
            let p = self.theme.palette();
            let islands = self.theme.is_jetbrains_islands();
            let island_border = gpui::rgba(self.theme.glass_line());
            let recent: Vec<PathBuf> = self.history.projects.iter().take(6).cloned().collect();
            let empty_panel = div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .when(islands, |el| {
                    el.rounded(px(10.))
                        .border_1()
                        .border_color(island_border)
                        .bg(rgb(p.workspace))
                })
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.text_muted))
                        .child("选择项目以浏览目录和文件"),
                )
                .child(
                    Button::new("打开项目目录…")
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.open_project(cx))),
                )
                .when(!recent.is_empty(), |col| {
                    col.child(
                        div()
                            .w(px(360.))
                            .mt_2()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("最近项目"),
                            )
                            .children(recent.into_iter().enumerate().map(|(idx, root)| {
                                let label = project_grouping::project_label(&self.history, &root);
                                let icon = project_grouping::project_icon(&self.history, &root);
                                let path_text = root.to_string_lossy().into_owned();
                                let open_root = root.clone();
                                div()
                                    .id(("projects-empty-recent", idx))
                                    .debug_selector(move || {
                                        format!("projects-empty-recent:{idx}")
                                    })
                                    .w_full()
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.surface))
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.choose_project(open_root.clone(), cx);
                                    }))
                                    .child(
                                        icon.render(14.)
                                            .flex_shrink_0()
                                            .text_color(rgb(p.text_muted)),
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
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text))
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(p.text_muted))
                                                    .child(path_text),
                                            ),
                                    )
                            })),
                    )
                })
                .when(islands, |el| {
                    el.child(gpui_glint::components::island_corners(self.theme))
                });
            main.flex().flex_col().child(empty_panel)
        };
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .child(main)
            .when(self.layout.project_agent_open, |row| {
                let p = self.theme.palette();
                let islands = self.theme.is_jetbrains_islands();
                let dragging = self.layout.right_sidebar_resize.is_some();
                row.child(
                    div()
                        .id("project-agent-sidebar-resize")
                        .debug_selector(|| "project-agent-sidebar-resize".into())
                        .group("project-agent-sidebar-resize-group")
                        .w(px(if islands { 6. } else { 5. }))
                        .h_full()
                        .when(islands, |el| el.py(px(6.)))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(gpui::CursorStyle::ResizeLeftRight)
                        .child(
                            div()
                                .h_full()
                                .w(px(if dragging {
                                    2.
                                } else if islands {
                                    0.
                                } else {
                                    1.
                                }))
                                .rounded_full()
                                .when(dragging, |d| d.bg(rgb(p.accent)))
                                .group_hover("project-agent-sidebar-resize-group", move |s| {
                                    s.w(px(2.)).bg(rgb(p.accent))
                                }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                this.layout.right_sidebar_resize = Some((
                                    event.position.x,
                                    this.layout.right_sidebar_width,
                                ));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(self.project_agent_sidebar(cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn browsing_projects_keeps_chat_session_and_preview(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            host.choose_project(first.clone(), cx);
        });
        host.update_in(window, |host, window, cx| {
            let session = host.history.active;
            let count = host.history.sessions.len();
            let chat_preview = host.file_preview.view.entity_id();
            host.navigate(crate::Page::Projects, window, cx);
            assert_eq!(host.file_preview.view.entity_id(), chat_preview);
            host.choose_project(second.clone(), cx);
            assert_eq!(host.browser_project.as_ref(), Some(&second));
            assert!(host.history.projects.contains(&second));
            assert_eq!(host.history.active, session);
            assert_eq!(host.history.sessions.len(), count);
            assert_eq!(host.history.active().project.as_ref(), Some(&first));
            host.navigate(crate::Page::Chat, window, cx);
            assert_eq!(host.file_preview.view.entity_id(), chat_preview);
            assert!(!host.file_preview.open);
            host.navigate(crate::Page::Projects, window, cx);
            assert_eq!(host.browser_project.as_ref(), Some(&second));
        });
    }
    #[gpui::test]
    fn agentspace_select_browses_repository_without_changing_session(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let space = dir.path().join("space");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&space).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(
            space.join("agentspace.toml"),
            r#"[[repositories]]
name = "App"
path = "../repo"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update_in(window, |host, window, cx| {
            host.choose_project(space.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
        });
        window.run_until_parked();
        let selected = repo.canonicalize().unwrap();
        let session = host.read_with(window, |host, _| host.history.active);
        host.update(window, |host, cx| {
            let select = host
                .browser_repositories
                .select
                .clone()
                .expect("AgentSpace select");
            assert_eq!(host.browser_repositories.options.len(), 2);
            select.update(cx, |_, cx| {
                cx.emit(SelectEvent::Changed(
                    selected.to_string_lossy().into_owned().into(),
                ))
            });
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.browser_repositories.selected.as_ref(), Some(&selected));
            assert_eq!(host.browser_project.as_ref(), Some(&space));
            assert_eq!(host.history.active, session);
            assert_eq!(host.history.active().project.as_ref(), Some(&space));
        });
    }

    #[gpui::test]
    fn project_page_renders_branch_selector_and_switches_worktree_without_changing_session(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let repo = dir.path().join("repo");
        let worktree = dir.path().join("repo-wt");
        std::fs::create_dir_all(&repo).unwrap();
        let run_git = |cwd: &std::path::Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(cwd)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run_git(&repo, &["init", "-b", "main"]);
        run_git(&repo, &["config", "user.name", "Test"]);
        run_git(&repo, &["config", "user.email", "test@example.com"]);
        std::fs::write(repo.join("README.md"), "hi\n").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "init"]);
        run_git(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                "feat/wt",
                worktree.to_str().unwrap(),
            ],
        );

        let repo_canon = repo.canonicalize().unwrap();
        let worktree_canon = worktree.canonicalize().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update_in(window, |host, window, cx| {
            host.choose_project(repo_canon.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
        });
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.git_ui.project = Some(repo_canon.clone());
            host.git_ui.repository = Some(git_project::Repository {
                current: "main".into(),
                branches: vec!["main".into(), "feat/wt".into()],
                worktree: repo_canon.clone(),
                common_dir: repo_canon.join(".git"),
                worktrees: vec![
                    git_project::Worktree {
                        path: repo_canon.clone(),
                        branch: Some("refs/heads/main".into()),
                        ..Default::default()
                    },
                    git_project::Worktree {
                        path: worktree_canon.clone(),
                        branch: Some("refs/heads/feat/wt".into()),
                        ..Default::default()
                    },
                ],
            });
            host.git_ui.refreshed = Some(std::time::Instant::now());
            cx.notify();
        });
        window.run_until_parked();
        let chat_session = host.read_with(window, |host, _| host.history.active);
        let trigger = window.debug_bounds("project-topbar-git-branch").unwrap();
        window.simulate_click(trigger.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("worktree-row").is_some());
        assert!(window.debug_bounds("open-git-graph").is_some());

        host.update(window, |host, cx| {
            assert_eq!(host.current_git_project().as_ref(), Some(&repo_canon));
            assert!(host.git_branch_selector(cx).is_some());
            host.open_browser_worktree(worktree_canon.clone(), cx);
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.page, crate::Page::Projects);
            assert_eq!(host.browser_project.as_ref(), Some(&worktree_canon));
            assert_eq!(host.history.active, chat_session);
            assert_eq!(host.history.active().project.as_ref(), Some(&repo_canon));
        });
    }

    #[gpui::test]
    fn switching_project_workspaces_preserves_open_tabs_and_renders_topbar_tabs(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let first = dir.path().join("alpha");
        let second = dir.path().join("beta");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let first_file = first.join("a.rs");
        let second_file = second.join("b.rs");
        std::fs::write(&first_file, "fn alpha() {}\n").unwrap();
        std::fs::write(&second_file, "fn beta() {}\n").unwrap();

        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1400.), px(800.)));

        let first_files_id = host.update_in(window, |host, window, cx| {
            host.choose_project(first.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
            host.project_files.update(cx, |files, cx| {
                files.open_at(first_file.to_string_lossy().into_owned(), None, cx);
            });
            host.project_files.entity_id()
        });
        window.run_until_parked();

        let second_files_id = host.update(window, |host, cx| {
            host.choose_project(second.clone(), cx);
            host.project_files.update(cx, |files, cx| {
                files.open_at(second_file.to_string_lossy().into_owned(), None, cx);
            });
            host.project_files.entity_id()
        });
        window.run_until_parked();

        assert_ne!(
            first_files_id, second_files_id,
            "each opened project should own an isolated ProjectFiles instance"
        );
        assert!(
            window.debug_bounds("project-workspace-tabs").is_some(),
            "topbar project workspace tabs should appear when 2+ projects are open"
        );

        // Click first project tab in the topbar to switch back.
        let tab0 = window
            .debug_bounds("project-workspace-tab:0")
            .expect("first project tab should render");
        window.simulate_click(tab0.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, cx| {
            assert_eq!(host.browser_project.as_ref(), Some(&first));
            assert_eq!(
                host.project_files.entity_id(),
                first_files_id,
                "switching back should reuse the preserved ProjectFiles entity"
            );
            assert_eq!(
                host.project_files.read(cx).root(),
                Some(first.as_path())
            );
        });

        // Close the first project tab; should fall back to the second project.
        let close0 = window
            .debug_bounds("project-workspace-tab-close:0")
            .expect("close button should render");
        window.simulate_click(close0.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            assert_eq!(host.project_workspaces.len(), 1);
            assert_eq!(host.browser_project.as_ref(), Some(&second));
            assert_eq!(host.project_files.entity_id(), second_files_id);
        });
    }

    #[test]
    fn projects_topbar_system_metrics_visibility_respects_space() {
        assert!(!projects_topbar_has_metrics_space(900.0, true, false, true, 1));
        assert!(projects_topbar_has_metrics_space(1280.0, true, false, true, 1));
        assert!(!projects_topbar_has_metrics_space(1280.0, true, false, true, 4));
        assert!(projects_topbar_has_metrics_space(1600.0, true, false, true, 4));
        assert!(projects_topbar_has_metrics_space(900.0, false, false, false, 1));
    }

    #[gpui::test]
    fn project_agent_sidebar_adapts_to_jetbrains_islands(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("demo");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update_in(window, |host, window, cx| {
            host.set_host_theme(ThemePreset::JetBrainsLight, cx);
            host.choose_project(project.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
            host.toggle_project_agent_sidebar(Some(window), cx);
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();

        let explorer = window.debug_bounds("project-explorer-sidebar").unwrap();
        let resize = window.debug_bounds("project-agent-sidebar-resize").unwrap();
        let agent = window.debug_bounds("project-agent-sidebar").unwrap();
        let status_bar = window.debug_bounds("workspace-status-bar").unwrap();
        assert_eq!(resize.size.width, px(6.));
        assert_eq!(agent.left(), resize.right());
        assert_eq!(agent.top(), explorer.top());
        assert_eq!(agent.bottom(), explorer.bottom());
        assert!(status_bar.top() >= agent.bottom());
        assert!(status_bar.right() >= agent.right());
    }

    #[gpui::test]
    fn project_workspace_tabs_overflow_arrows_wheel_and_dropdown_work(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let projects: Vec<PathBuf> = (0..7)
            .map(|i| {
                let p = dir.path().join(format!("workspace-project-long-{i}"));
                std::fs::create_dir_all(&p).unwrap();
                p
            })
            .collect();

        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1080.), px(800.)));

        host.update_in(window, |host, window, cx| {
            host.choose_project(projects[0].clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
            for project in &projects[1..] {
                host.choose_project(project.clone(), cx);
            }
        });
        window.run_until_parked();
        window.refresh().unwrap();

        let tabs_bounds = window
            .debug_bounds("project-workspace-tabs")
            .expect("project workspace tabs should render");
        assert!(
            window
                .debug_bounds("project-workspace-tabs-overflow")
                .is_some(),
            "overflow dropdown should appear when project tabs overflow"
        );

        // Reset scroll to left edge so right arrow is visible, then verify vertical wheel scrolls horizontally.
        host.update(window, |host, cx| {
            host.project_tabs_ui.scroll_anim = None;
            host.project_tabs_ui
                .scroll
                .set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        });
        window.run_until_parked();
        window.refresh().unwrap();

        assert!(
            window.debug_bounds("project-workspace-tabs-next").is_some(),
            "right scroll arrow should render at left edge"
        );
        assert!(
            window.debug_bounds("project-workspace-tabs-prev").is_none(),
            "left scroll arrow should stay hidden at left edge"
        );

        window.simulate_event(gpui::ScrollWheelEvent {
            position: tabs_bounds.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-160.))),
            modifiers: gpui::Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
        });
        window.run_until_parked();
        window.refresh().unwrap();

        let offset_after_wheel =
            host.read_with(window, |host, _| f32::from(host.project_tabs_ui.scroll.offset().x));
        assert!(
            offset_after_wheel < -10.0,
            "vertical mouse wheel should scroll project tabs horizontally, got {offset_after_wheel}"
        );
        assert!(
            window.debug_bounds("project-workspace-tabs-prev").is_some(),
            "left scroll arrow should appear after scrolling right"
        );

        // Open overflow dropdown and switch to the first project.
        let overflow_btn = window
            .debug_bounds("project-workspace-tabs-overflow")
            .expect("overflow button should render");
        window.simulate_click(overflow_btn.center(), Default::default());
        window.run_until_parked();
        window.refresh().unwrap();

        assert!(
            window.debug_bounds("project-tabs-overflow-menu").is_some(),
            "overflow dropdown menu should open"
        );
        let item0 = window
            .debug_bounds("project-tabs-overflow-item:0")
            .expect("first overflow menu item should render");
        window.simulate_click(item0.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, cx| {
            assert_eq!(host.browser_project.as_ref(), Some(&projects[0]));
            assert_eq!(
                host.project_files.read(cx).root(),
                Some(projects[0].as_path())
            );
            assert!(host.project_tabs_ui.overflow_menu.is_none());
        });
    }

    #[gpui::test]
    fn project_workspace_tab_context_menu_closes_left_right_and_others(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let projects: Vec<PathBuf> = (0..5)
            .map(|i| {
                let p = dir.path().join(format!("p{i}"));
                std::fs::create_dir_all(&p).unwrap();
                p
            })
            .collect();

        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1600.), px(800.)));

        host.update_in(window, |host, window, cx| {
            host.choose_project(projects[0].clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
            for project in &projects[1..] {
                host.choose_project(project.clone(), cx);
            }
        });
        window.run_until_parked();

        // Right-click tab 2 (p2) -> 关闭左侧 -> closes p0, p1; keeps [p2, p3, p4], active stays p4.
        let tab2 = window
            .debug_bounds("project-workspace-tab:2")
            .expect("tab 2 should render");
        window.simulate_mouse_down(
            tab2.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_left = window
            .debug_bounds("project-tab-menu-close-left")
            .expect("close-left menu item should render");
        window.simulate_click(close_left.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            let roots: Vec<PathBuf> = host
                .project_workspaces
                .iter()
                .map(|tab| tab.root.clone())
                .collect();
            assert_eq!(roots, vec![projects[2].clone(), projects[3].clone(), projects[4].clone()]);
            assert_eq!(host.browser_project.as_ref(), Some(&projects[4]));
        });

        // Right-click tab 0 (p2) -> 关闭右侧 -> closes p3, p4; keeps [p2], active becomes p2.
        let tab0 = window
            .debug_bounds("project-workspace-tab:0")
            .expect("tab 0 should render");
        window.simulate_mouse_down(
            tab0.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_right = window
            .debug_bounds("project-tab-menu-close-right")
            .expect("close-right menu item should render");
        window.simulate_click(close_right.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            let roots: Vec<PathBuf> = host
                .project_workspaces
                .iter()
                .map(|tab| tab.root.clone())
                .collect();
            assert_eq!(roots, vec![projects[2].clone()]);
            assert_eq!(host.browser_project.as_ref(), Some(&projects[2]));
        });

        // Re-open p3 and p4, right-click p3 (tab 1) -> 关闭其他 -> keeps [p3], active becomes p3.
        host.update(window, |host, cx| {
            host.choose_project(projects[3].clone(), cx);
            host.choose_project(projects[4].clone(), cx);
        });
        window.run_until_parked();

        let tab1 = window
            .debug_bounds("project-workspace-tab:1")
            .expect("tab 1 should render");
        window.simulate_mouse_down(
            tab1.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_others = window
            .debug_bounds("project-tab-menu-close-others")
            .expect("close-others menu item should render");
        window.simulate_click(close_others.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            let roots: Vec<PathBuf> = host
                .project_workspaces
                .iter()
                .map(|tab| tab.root.clone())
                .collect();
            assert_eq!(roots, vec![projects[3].clone()]);
            assert_eq!(host.browser_project.as_ref(), Some(&projects[3]));
            assert_eq!(host.history.open_project_workspaces, vec![projects[3].clone()]);
        });
    }
}
