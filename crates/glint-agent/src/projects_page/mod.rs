//! Project browsing shares the persisted catalog with chat, but never selects a session.
mod render;
mod tabs;
#[cfg(test)]
mod tests;
mod topbar;

use super::*;
use gpui_glint::components::{Select, SelectEvent, SelectOption};
use std::path::Path;

const MAX_LIVE_PROJECT_WORKSPACES: usize = 8;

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
            if let Some(handler) = self.on_project_changed.clone() {
                cx.defer(move |cx| handler(root, cx));
            }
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
        if let Some(handler) = self.on_project_changed.clone() {
            cx.defer(move |cx| handler(root, cx));
        }
    }


    pub(super) fn open_browser_directory(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.activate_project_workspace(root, cx);
        self.refresh_git_repository(true, cx);
        cx.notify();
    }

    /// Opens `root` in the Projects workspace and reveals `rel_path` at 1-indexed `line`.
    pub fn open_project_file_at_line(
        &mut self,
        root: PathBuf,
        rel_path: String,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        self.set_page(crate::Page::Projects, cx);
        if self.project_files.read(cx).root() != Some(root.as_path()) {
            if self.select_browser_repository(&root, cx) {
                self.open_browser_directory(root, cx);
            } else {
                self.choose_project(root, cx);
            }
        }
        self.project_files.update(cx, |files, cx| {
            files.open_file_at_line(rel_path, line, cx);
        });
        cx.notify();
    }

    /// Opens `root` in the Projects workspace and reveals `rel_path` in the Project Diff
    /// panel (falling back to the source editor at `line` if not in the active diff).
    pub fn open_project_diff_at_line(
        &mut self,
        root: PathBuf,
        rel_path: String,
        staged: bool,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        self.set_page(crate::Page::Projects, cx);
        if self.project_files.read(cx).root() != Some(root.as_path()) {
            if self.select_browser_repository(&root, cx) {
                self.open_browser_directory(root, cx);
            } else {
                self.choose_project(root, cx);
            }
        }
        self.project_files.update(cx, |files, cx| {
            files.open_worktree_diff_for_review(rel_path, staged, line, cx);
        });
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
            self.theme.tokens().danger
        } else if percent >= 75.0 {
            self.theme.color(0xd97706)
        } else {
            self.theme.palette().text
        }
    }

    pub(super) fn project_status_metrics(
        &self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let width = if self.host_split_pane {
            viewport_width * 0.5
        } else {
            viewport_width
        };
        // Leave room for editor indicators and the notification button.
        if width < 800. || !glint_ide::settings::active_feature_toggles(cx).system_metrics_bar {
            return None;
        }
        let metrics = self.system_metrics.snapshot()?;
        let value = |percent, rounded: u8| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(self.system_metrics_color(percent)))
                .child(format!("{rounded}%"))
        };
        let usage = div()
            .id("project-status-system-metrics")
            .debug_selector(|| "project-status-system-metrics".into())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .whitespace_nowrap()
            .child("CPU")
            .child(value(metrics.cpu_percent, metrics.rounded_cpu()))
            .child(div().opacity(0.4).child("·"))
            .child("内存")
            .child(value(metrics.memory_percent, metrics.rounded_memory()));
        Some(
            gpui_glint::components::Tooltip::new(usage, metrics.format_tooltip())
                .theme(self.theme)
                .render(cx)
                .into_any_element(),
        )
    }

}
