//! Standalone Source Control / Git Changes panel (`GitChangesPanel`) with
//! pluggable [`GitChangesService`], compacted staged/unstaged change tree,
//! collapsible stash section, operation banner, amend/sync controls, commit
//! editor with extensible left accessory slot, and last-commit undo bar.

use super::service::{GitChangesService, LocalGitChangesService};
use super::tree::build_change_rows;
use super::types::{
    GitChangesSnapshot, GitCommitSummary, GitOpKind, GitStageTarget, GitStashAction,
    GitStashFileItem, GitStashItem,
};
use crate::components::{
    ChangeNavigation, ChangeNavigationEvent, Checkbox, Icon, IconButton, PopupMenuAction,
    PopupMenuEntry, PromptEditor, Tooltip, context_menu_surface_with_preferences,
    open_context_popup,
};
use crate::theme::ThemePreset;
use gpui::{
    Animation, AnimationExt as _, AnyElement, AnyView, App, AppContext, Context, Entity,
    EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, Render, SharedString,
    Subscription, Task, Window, div, prelude::*, px, rgb,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Renderable content placed in [`GitChangesPanel`]'s header toolbar.
#[derive(Clone)]
pub enum GitChangesToolbarContent {
    Icon {
        icon: Icon,
        tooltip: SharedString,
        active: Option<Rc<dyn Fn(&App) -> bool>>,
        debug_selector: Option<SharedString>,
        on_click: Rc<dyn Fn(&mut Window, &mut App)>,
    },
    View(AnyView),
    Builder(Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> AnyElement>),
}

/// Extensible item registered into [`GitChangesPanel`]'s header bar.
#[derive(Clone)]
pub struct GitChangesToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: GitChangesToolbarContent,
}

impl GitChangesToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitChangesToolbarContent::Icon {
                icon,
                tooltip: tooltip.into(),
                active: None,
                debug_selector: None,
                on_click: Rc::new(on_click),
            },
        }
    }

    pub fn view(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitChangesToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitChangesToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let GitChangesToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let GitChangesToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Metadata passed to a custom [`GitChangesContextMenuBuilder`].
#[derive(Clone, Debug)]
pub struct GitChangesContextMenuInfo {
    pub path: String,
    pub directory: bool,
    pub staged: Option<bool>,
}

/// Hook allowing hosts to append custom right-click menu entries to change rows.
pub type GitChangesContextMenuBuilder =
    Rc<dyn Fn(&GitChangesContextMenuInfo, &App) -> Vec<PopupMenuEntry>>;

/// Hook allowing hosts to render custom controls (e.g. AI commit wand + model
/// picker) in the bottom-left slot of the commit message card.
pub type GitChangesCommitAccessoryBuilder =
    Rc<dyn Fn(ThemePreset, Entity<PromptEditor>, &mut Window, &mut App) -> AnyElement>;

/// Configuration for [`GitChangesPanel`].
#[derive(Clone)]
pub struct GitChangesPanelConfig {
    pub root: Option<PathBuf>,
    pub title: SharedString,
    pub show_header: bool,
    pub background_visible: bool,
    pub show_refresh_button: bool,
    pub show_stash_section: bool,
    pub show_commit_footer: bool,
    pub show_push_button: bool,
    pub auto_load: bool,
    pub theme: Option<ThemePreset>,
    pub service: Option<Arc<dyn GitChangesService>>,
}

impl Default for GitChangesPanelConfig {
    fn default() -> Self {
        Self {
            root: None,
            title: "变更".into(),
            show_header: true,
            background_visible: true,
            show_refresh_button: true,
            show_stash_section: true,
            show_commit_footer: true,
            show_push_button: true,
            auto_load: true,
            theme: None,
            service: None,
        }
    }
}

/// Events emitted by [`GitChangesPanel`] to its host layout or workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitChangesPanelEvent {
    SelectFile {
        path: String,
        staged: bool,
    },
    OpenFile {
        path: String,
    },
    OpenStashFile {
        reference: String,
        path: String,
        untracked: bool,
    },
    OpenCommit(String),
    Mutated,
    ChangesLoaded {
        staged_count: usize,
        unstaged_count: usize,
        has_conflicts: bool,
    },
}

struct RegisteredToolbarEntry {
    item: GitChangesToolbarItem,
    seq: u64,
}

struct ChangeMenuState {
    info: GitChangesContextMenuInfo,
    position: gpui::Point<gpui::Pixels>,
    focus: FocusHandle,
}

struct StashMenuState {
    reference: String,
    window: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    focus: FocusHandle,
}

/// Standalone Source Control / Git Changes panel managing change tree rows,
/// staging, discarding, stashes, ongoing Git operations, branch sync, and
/// commit/amend/undo workflows.
pub struct GitChangesPanel {
    config: GitChangesPanelConfig,
    service: Arc<dyn GitChangesService>,
    change_nav: Entity<ChangeNavigation>,
    commit_editor: Entity<PromptEditor>,
    snapshot: GitChangesSnapshot,
    collapsed_dirs: HashSet<(bool, String)>,
    stashes: Vec<GitStashItem>,
    stashes_expanded: bool,
    expanded_stashes: HashSet<String>,
    stash_files_cache: HashMap<String, Vec<GitStashFileItem>>,
    stash_files_loading: HashSet<String>,
    stash_files_errors: HashMap<String, String>,
    stash_error: Option<String>,
    hovered_stash: Option<String>,
    summary: GitCommitSummary,
    amend_last_commit: bool,
    notice: Option<(String, bool)>,
    changes_task: Option<Task<()>>,
    stage_task: Option<Task<()>>,
    summary_task: Option<Task<()>>,
    commit_task: Option<Task<()>>,
    action_task: Option<Task<()>>,
    stashes_task: Option<Task<()>>,
    stash_action_task: Option<Task<()>>,
    stash_files_tasks: HashMap<String, Task<()>>,
    change_menu: Option<ChangeMenuState>,
    stash_menu: Option<StashMenuState>,
    commit_accessory_builder: Option<GitChangesCommitAccessoryBuilder>,
    context_menu_builder: Option<GitChangesContextMenuBuilder>,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    focus: FocusHandle,
    _nav_sub: Subscription,
    _editor_sub: Subscription,
}

impl EventEmitter<GitChangesPanelEvent> for GitChangesPanel {}

impl Focusable for GitChangesPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl GitChangesPanel {
    pub fn new(root: impl Into<PathBuf>, cx: &mut Context<Self>) -> Self {
        let config = GitChangesPanelConfig {
            root: Some(root.into()),
            ..GitChangesPanelConfig::default()
        };
        Self::with_config(config, cx)
    }

    pub fn with_config(config: GitChangesPanelConfig, cx: &mut Context<Self>) -> Self {
        let service: Arc<dyn GitChangesService> = config
            .service
            .clone()
            .unwrap_or_else(|| Arc::new(LocalGitChangesService));
        let initial_theme = config.theme;
        let auto_load = config.auto_load && config.root.is_some();

        let change_nav = cx.new(|cx| {
            let mut nav = ChangeNavigation::new(cx)
                .stage_controls(true)
                .background_visible(false);
            if let Some(theme) = initial_theme {
                nav.set_theme(theme, cx);
            }
            nav
        });

        let commit_editor = cx.new(|cx| {
            let mut editor = PromptEditor::new(cx, "输入提交信息…").min_rows(2);
            if let Some(theme) = initial_theme {
                editor.set_theme(theme, cx);
            }
            editor
        });

        let nav_sub = cx.subscribe(&change_nav, |this, _, event: &ChangeNavigationEvent, cx| {
            match event {
                ChangeNavigationEvent::Select { path, staged } => {
                    cx.emit(GitChangesPanelEvent::SelectFile {
                        path: path.clone(),
                        staged: *staged,
                    });
                }
                ChangeNavigationEvent::Open { path } => {
                    cx.emit(GitChangesPanelEvent::OpenFile { path: path.clone() });
                }
                ChangeNavigationEvent::ToggleDirectory { path, staged } => {
                    let layer = staged.unwrap_or(false);
                    let key = (layer, path.clone());
                    if !this.collapsed_dirs.remove(&key) {
                        this.collapsed_dirs.insert(key);
                    }
                    this.publish_rows(cx);
                }
                ChangeNavigationEvent::Stage { paths, staged } => {
                    this.run_stage(GitStageTarget::Files(paths.clone()), *staged, cx);
                }
                ChangeNavigationEvent::StageGroup { layer, staged } => {
                    this.run_stage(GitStageTarget::Group { layer: *layer }, *staged, cx);
                }
                ChangeNavigationEvent::StageDirectory {
                    path,
                    layer,
                    staged,
                } => {
                    this.run_stage(
                        GitStageTarget::Directory {
                            path: path.clone(),
                            layer: *layer,
                        },
                        *staged,
                        cx,
                    );
                }
                ChangeNavigationEvent::Menu { path, position } => {
                    let staged = this
                        .snapshot
                        .entries
                        .iter()
                        .find(|e| &e.path == path)
                        .map(|e| e.staged);
                    this.open_change_menu_pending(
                        GitChangesContextMenuInfo {
                            path: path.clone(),
                            directory: false,
                            staged,
                        },
                        *position,
                        cx,
                    );
                }
                ChangeNavigationEvent::DirectoryMenu {
                    path,
                    staged,
                    position,
                } => {
                    this.open_change_menu_pending(
                        GitChangesContextMenuInfo {
                            path: path.clone(),
                            directory: true,
                            staged: *staged,
                        },
                        *position,
                        cx,
                    );
                }
            }
        });

        let editor_sub = cx.observe(&commit_editor, |_, _, cx| cx.notify());

        let mut panel = Self {
            config,
            service,
            change_nav,
            commit_editor,
            snapshot: GitChangesSnapshot::default(),
            collapsed_dirs: HashSet::new(),
            stashes: Vec::new(),
            stashes_expanded: true,
            expanded_stashes: HashSet::new(),
            stash_files_cache: HashMap::new(),
            stash_files_loading: HashSet::new(),
            stash_files_errors: HashMap::new(),
            stash_error: None,
            hovered_stash: None,
            summary: GitCommitSummary::default(),
            amend_last_commit: false,
            notice: None,
            changes_task: None,
            stage_task: None,
            summary_task: None,
            commit_task: None,
            action_task: None,
            stashes_task: None,
            stash_action_task: None,
            stash_files_tasks: HashMap::new(),
            change_menu: None,
            stash_menu: None,
            commit_accessory_builder: None,
            context_menu_builder: None,
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            focus: cx.focus_handle(),
            _nav_sub: nav_sub,
            _editor_sub: editor_sub,
        };
        if auto_load {
            panel.refresh(cx);
        }
        panel
    }

    pub fn root(&self) -> Option<&PathBuf> {
        self.config.root.as_ref()
    }

    pub fn change_navigation(&self) -> &Entity<ChangeNavigation> {
        &self.change_nav
    }

    pub fn commit_editor(&self) -> &Entity<PromptEditor> {
        &self.commit_editor
    }

    pub fn staged_count(&self) -> usize {
        self.snapshot.staged_count()
    }

    pub fn unstaged_count(&self) -> usize {
        self.snapshot.unstaged_count()
    }

    pub fn has_changes(&self) -> bool {
        self.snapshot.has_changes()
    }

    pub fn has_conflicts(&self) -> bool {
        self.snapshot.has_conflicts
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.config.root == root {
            return;
        }
        self.config.root = root;
        self.snapshot = GitChangesSnapshot::default();
        self.collapsed_dirs.clear();
        self.stashes.clear();
        self.expanded_stashes.clear();
        self.stash_files_cache.clear();
        self.stash_files_loading.clear();
        self.stash_files_errors.clear();
        self.stash_error = None;
        self.summary = GitCommitSummary::default();
        self.amend_last_commit = false;
        self.notice = None;
        self.changes_task = None;
        self.stage_task = None;
        self.summary_task = None;
        self.commit_task = None;
        self.action_task = None;
        self.stashes_task = None;
        self.stash_action_task = None;
        self.stash_files_tasks.clear();
        self.change_menu = None;
        self.stash_menu = None;
        self.change_nav.update(cx, |nav, cx| nav.reset(cx));
        if self.config.auto_load && self.config.root.is_some() {
            self.refresh(cx);
        } else {
            cx.notify();
        }
    }

    pub fn set_service(&mut self, service: Arc<dyn GitChangesService>, cx: &mut Context<Self>) {
        self.service = service;
        cx.notify();
    }

    pub fn set_header_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.config.show_header != visible {
            self.config.show_header = visible;
            cx.notify();
        }
    }

    pub fn set_background_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.config.background_visible != visible {
            self.config.background_visible = visible;
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: Option<ThemePreset>, cx: &mut Context<Self>) {
        if self.config.theme != theme {
            self.config.theme = theme;
            self.change_nav.update(cx, |nav, cx| match theme {
                Some(t) => nav.set_theme(t, cx),
                None => nav.clear_theme(cx),
            });
            self.commit_editor.update(cx, |editor, cx| match theme {
                Some(t) => editor.set_theme(t, cx),
                None => editor.clear_theme(cx),
            });
            cx.notify();
        }
    }

    pub fn set_commit_accessory_builder(
        &mut self,
        builder: Option<GitChangesCommitAccessoryBuilder>,
        cx: &mut Context<Self>,
    ) {
        self.commit_accessory_builder = builder;
        cx.notify();
    }

    pub fn set_context_menu_builder(&mut self, builder: Option<GitChangesContextMenuBuilder>) {
        self.context_menu_builder = builder;
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_changes(cx);
        if self.config.show_commit_footer {
            self.refresh_summary(cx);
        }
        if self.config.show_stash_section {
            self.refresh_stashes(cx);
        }
    }

    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if !self.snapshot.has_changes() {
            self.change_nav.update(cx, |nav, cx| nav.set_loading(cx));
        }
        let future = self.service.load_changes(root.clone());
        let work = cx.background_executor().spawn(future);
        self.changes_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.changes_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(snapshot) => this.apply_snapshot(snapshot, cx),
                    Err(err) => {
                        this.change_nav
                            .update(cx, |nav, cx| nav.set_error(err, cx));
                    }
                }
            });
        }));
    }

    pub fn refresh_summary(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let future = self.service.load_summary(root.clone());
        let work = cx.background_executor().spawn(future);
        self.summary_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.summary_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(summary) = result {
                    if summary.operation.is_some() {
                        this.amend_last_commit = false;
                    }
                    this.summary = summary;
                    cx.notify();
                }
            });
        }));
    }

    pub fn refresh_stashes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let future = self.service.list_stashes(root.clone());
        let work = cx.background_executor().spawn(future);
        self.stashes_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.stashes_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(list) => {
                        let valid_refs: HashSet<&str> =
                            list.iter().map(|s| s.reference.as_str()).collect();
                        this.expanded_stashes
                            .retain(|r| valid_refs.contains(r.as_str()));
                        this.stash_files_cache
                            .retain(|r, _| valid_refs.contains(r.as_str()));
                        this.stashes = list;
                        this.stash_error = None;
                    }
                    Err(err) => {
                        this.stash_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn apply_snapshot(&mut self, snapshot: GitChangesSnapshot, cx: &mut Context<Self>) {
        let staged_count = snapshot.staged_count();
        let unstaged_count = snapshot.unstaged_count();
        let has_conflicts = snapshot.has_conflicts;
        self.snapshot = snapshot;
        self.publish_rows(cx);
        cx.emit(GitChangesPanelEvent::ChangesLoaded {
            staged_count,
            unstaged_count,
            has_conflicts,
        });
    }

    fn publish_rows(&mut self, cx: &mut Context<Self>) {
        let rows = build_change_rows(&self.snapshot.entries, &self.collapsed_dirs);
        self.change_nav
            .update(cx, |nav, cx| nav.set_rows(rows, cx));
        cx.notify();
    }

    fn run_stage(&mut self, target: GitStageTarget, staged: bool, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.stage_task.is_some() {
            return;
        }
        let future = self.service.stage(root.clone(), target, staged);
        let work = cx.background_executor().spawn(future);
        self.stage_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.stage_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        this.notice = None;
                        this.apply_snapshot(snapshot, cx);
                        cx.emit(GitChangesPanelEvent::Mutated);
                    }
                    Err(err) => {
                        this.notice = Some((err, true));
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn run_discard(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.stage_task.is_some() || paths.is_empty() {
            return;
        }
        let future = self.service.discard(root.clone(), paths);
        let work = cx.background_executor().spawn(future);
        self.stage_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.stage_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        this.notice = Some(("已丢弃选中的更改".into(), false));
                        this.apply_snapshot(snapshot, cx);
                        cx.emit(GitChangesPanelEvent::Mutated);
                    }
                    Err(err) => {
                        this.notice = Some((err, true));
                        cx.notify();
                    }
                }
            });
        }));
    }

    pub fn toggle_amend(&mut self, cx: &mut Context<Self>) {
        if self.summary.operation.is_some() {
            return;
        }
        self.amend_last_commit = !self.amend_last_commit;
        if self.amend_last_commit {
            let empty = self.commit_editor.read(cx).value().trim().is_empty();
            if empty && let Some(last) = &self.summary.last_commit {
                let message = last.message.clone();
                self.commit_editor.update(cx, |editor, cx| {
                    if !editor.is_composing() {
                        editor.set_value(message, cx);
                    }
                });
            }
        }
        cx.notify();
    }

    pub fn submit_commit(&mut self, and_push: bool, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let message = self.commit_editor.read(cx).value().to_owned();
        let amend = self.amend_last_commit;
        self.notice = None;
        let future = self.service.commit(root.clone(), message, amend, and_push);
        let work = cx.background_executor().spawn(future);
        self.commit_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.commit_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(msg) => {
                        this.amend_last_commit = false;
                        this.notice = Some((msg, false));
                        this.commit_editor.update(cx, |editor, cx| {
                            editor.set_value("", cx);
                        });
                        this.refresh(cx);
                        cx.emit(GitChangesPanelEvent::Mutated);
                    }
                    Err(err) => {
                        this.notice = Some((err, true));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn run_sync_branch(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.commit_task.is_some() || self.action_task.is_some() {
            return;
        }
        let future = self.service.sync_branch(root.clone());
        self.run_footer_action(root, future, cx);
    }

    fn run_undo_last_commit(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.commit_task.is_some() || self.action_task.is_some() {
            return;
        }
        let future = self.service.undo_last_commit(root.clone());
        self.run_footer_action(root, future, cx);
    }

    fn run_continue_operation(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.commit_task.is_some() || self.action_task.is_some() {
            return;
        }
        let draft = self.commit_editor.read(cx).value().trim().to_owned();
        let msg = (!draft.is_empty()).then_some(draft);
        let future = self.service.continue_operation(root.clone(), msg);
        self.run_footer_action(root, future, cx);
    }

    fn run_abort_operation(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.commit_task.is_some() || self.action_task.is_some() {
            return;
        }
        let future = self.service.abort_operation(root.clone());
        self.run_footer_action(root, future, cx);
    }

    fn run_footer_action(
        &mut self,
        root: PathBuf,
        future: super::types::GitChangesFuture<String>,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        let work = cx.background_executor().spawn(future);
        self.action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.action_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(msg) => {
                        this.notice = Some((msg, false));
                        this.refresh(cx);
                        cx.emit(GitChangesPanelEvent::Mutated);
                    }
                    Err(err) => {
                        this.notice = Some((err, true));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn run_stash_action(&mut self, action: GitStashAction, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.stash_action_task.is_some() {
            return;
        }
        self.stash_error = None;
        let future = self.service.run_stash(root.clone(), action);
        let work = cx.background_executor().spawn(future);
        self.stash_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.stash_action_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(msg) => {
                        this.notice = Some((msg, false));
                        this.refresh(cx);
                        cx.emit(GitChangesPanelEvent::Mutated);
                    }
                    Err(err) => {
                        this.stash_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle_stash_expanded(&mut self, reference: String, cx: &mut Context<Self>) {
        if self.expanded_stashes.remove(&reference) {
            cx.notify();
            return;
        }
        self.expanded_stashes.insert(reference.clone());
        if self.stash_files_cache.contains_key(&reference)
            || self.stash_files_loading.contains(&reference)
        {
            cx.notify();
            return;
        }
        let Some(root) = self.config.root.clone() else {
            return;
        };
        self.stash_files_loading.insert(reference.clone());
        self.stash_files_errors.remove(&reference);
        let future = self.service.stash_files(root.clone(), reference.clone());
        let work = cx.background_executor().spawn(future);
        let ref_key = reference.clone();
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.stash_files_tasks.remove(&ref_key);
                this.stash_files_loading.remove(&ref_key);
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok(files) => {
                        this.stash_files_cache.insert(ref_key, files);
                    }
                    Err(err) => {
                        this.stash_files_errors.insert(ref_key, err);
                    }
                }
                cx.notify();
            });
        });
        self.stash_files_tasks.insert(reference, task);
        cx.notify();
    }

    fn can_commit(&self, cx: &App) -> bool {
        if self.config.root.is_none()
            || self.commit_task.is_some()
            || self.action_task.is_some()
            || self.stage_task.is_some()
            || self.snapshot.has_conflicts
        {
            return false;
        }
        let has_staged = self.snapshot.staged_count() > 0 || self.amend_last_commit;
        if !has_staged {
            return false;
        }
        let editor = self.commit_editor.read(cx);
        !editor.is_composing() && !editor.value().trim().is_empty()
    }

    fn open_change_menu_pending(
        &mut self,
        info: GitChangesContextMenuInfo,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let state = ChangeMenuState {
            info,
            position,
            focus,
        };
        // Window handle isn't passed on ChangeNavigationEvent; open in render via
        // fallback menu surface positioned at `state.position`.
        self.change_menu = Some(state);
        self.stash_menu = None;
        cx.notify();
    }

    fn change_menu_entries(
        &self,
        info: &GitChangesContextMenuInfo,
        cx: &Context<Self>,
    ) -> Vec<PopupMenuEntry> {
        let mut items = Vec::new();
        let path = info.path.clone();
        let is_dir = info.directory;
        let layer = info.staged;
        if let Some(staged_layer) = layer {
            let target = if is_dir {
                GitStageTarget::Directory {
                    path: path.clone(),
                    layer: staged_layer,
                }
            } else {
                GitStageTarget::Files(vec![path.clone()])
            };
            let next_staged = !staged_layer;
            items.push(
                PopupMenuAction::in_context(
                    "git-chg-menu-stage",
                    if next_staged { "暂存" } else { "取消暂存" },
                    cx,
                    move |this, _, cx| {
                        this.change_menu = None;
                        this.run_stage(target.clone(), next_staged, cx);
                    },
                )
                .into(),
            );
        }
        if !is_dir {
            let open_path = path.clone();
            items.push(
                PopupMenuAction::in_context("git-chg-menu-open", "打开文件", cx, move |this, _, cx| {
                    this.change_menu = None;
                    cx.emit(GitChangesPanelEvent::OpenFile {
                        path: open_path.clone(),
                    });
                    cx.notify();
                })
                .into(),
            );
            let discard_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "git-chg-menu-discard",
                    "丢弃更改",
                    cx,
                    move |this, _, cx| {
                        this.change_menu = None;
                        this.run_discard(vec![discard_path.clone()], cx);
                    },
                )
                .into(),
            );
        }
        items.push(PopupMenuEntry::Separator);
        let copy_path = path.clone();
        items.push(
            PopupMenuAction::in_context("git-chg-menu-copy", "复制路径", cx, move |this, _, cx| {
                this.change_menu = None;
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
                cx.notify();
            })
            .into(),
        );
        if let Some(builder) = &self.context_menu_builder {
            let extra = builder(info, cx);
            if !extra.is_empty() {
                items.push(PopupMenuEntry::Separator);
                items.extend(extra);
            }
        }
        items
    }

    fn stash_menu_entries(&self, reference: &str, cx: &Context<Self>) -> Vec<PopupMenuEntry> {
        let r_apply = reference.to_owned();
        let r_pop = reference.to_owned();
        let r_drop = reference.to_owned();
        vec![
            PopupMenuAction::in_context("git-stash-menu-apply", "应用储藏", cx, move |this, _, cx| {
                this.stash_menu = None;
                this.run_stash_action(GitStashAction::Apply(r_apply.clone()), cx);
            })
            .into(),
            PopupMenuAction::in_context("git-stash-menu-pop", "弹出储藏", cx, move |this, _, cx| {
                this.stash_menu = None;
                this.run_stash_action(GitStashAction::Pop(r_pop.clone()), cx);
            })
            .into(),
            PopupMenuEntry::Separator,
            PopupMenuAction::in_context("git-stash-menu-drop", "删除储藏", cx, move |this, _, cx| {
                this.stash_menu = None;
                this.run_stash_action(GitStashAction::Drop(r_drop.clone()), cx);
            })
            .into(),
        ]
    }

    pub fn register_toolbar_item(&mut self, item: GitChangesToolbarItem, cx: &mut Context<Self>) {
        let seq = self.next_toolbar_seq;
        self.next_toolbar_seq = self.next_toolbar_seq.saturating_add(1);
        if let Some(existing) = self.toolbar_items.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.toolbar_items.push(RegisteredToolbarEntry { item, seq });
        }
        self.toolbar_items.sort_by_key(|e| (e.item.order, e.seq));
        cx.notify();
    }

    pub fn register_toolbar_icon(
        &mut self,
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(GitChangesToolbarItem::icon(id, icon, tooltip, on_click), cx);
    }

    pub fn register_toolbar_view(
        &mut self,
        id: impl Into<SharedString>,
        view: impl Into<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(GitChangesToolbarItem::view(id, view), cx);
    }

    pub fn register_toolbar_element(
        &mut self,
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(GitChangesToolbarItem::custom(id, render_fn), cx);
    }

    pub fn unregister_toolbar_item(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self.toolbar_items.iter().position(|e| e.item.id.as_ref() == id) else {
            return false;
        };
        self.toolbar_items.remove(pos);
        cx.notify();
        true
    }

    pub fn clear_toolbar_items(&mut self, cx: &mut Context<Self>) {
        if !self.toolbar_items.is_empty() {
            self.toolbar_items.clear();
            cx.notify();
        }
    }

    pub fn toolbar_item_ids(&self) -> Vec<&str> {
        self.toolbar_items
            .iter()
            .map(|e| e.item.id.as_ref())
            .collect()
    }

    fn render_toolbar_items(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme.palette();
        let cloned: Vec<GitChangesToolbarItem> =
            self.toolbar_items.iter().map(|e| e.item.clone()).collect();
        cloned
            .into_iter()
            .map(|item| match item.content {
                GitChangesToolbarContent::Icon {
                    icon,
                    tooltip,
                    active,
                    debug_selector,
                    on_click,
                } => {
                    let is_active = active.as_ref().is_some_and(|pred| pred(cx));
                    let selector = debug_selector.unwrap_or_else(|| item.id.clone());
                    let btn = IconButton::new(icon, tooltip.clone())
                        .plain()
                        .theme(theme)
                        .render()
                        .id(SharedString::from(format!("glint-git-chg-tb-{}", item.id)))
                        .debug_selector(move || selector.to_string())
                        .when(is_active, |b| {
                            b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                        })
                        .on_click(move |_, window, cx| {
                            on_click(window, cx);
                        });
                    Tooltip::new(btn, tooltip)
                        .theme(theme)
                        .render(cx)
                        .into_any_element()
                }
                GitChangesToolbarContent::View(view) => view.into_any_element(),
                GitChangesToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }

    fn render_stash_section(
        &self,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.config.show_stash_section {
            return None;
        }
        let has_changes = self.snapshot.has_changes();
        if self.stashes.is_empty() && !has_changes && self.stash_error.is_none() {
            return None;
        }
        let p = theme.palette();
        let t = theme.tokens();
        let expanded = self.stashes_expanded;
        let busy = self.stash_action_task.is_some();
        let mut section = div()
            .debug_selector(|| "glint-git-stash-section".into())
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.border))
            .px_2()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id("glint-git-stash-header")
                    .h(px(26.))
                    .px_1p5()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stashes_expanded = !this.stashes_expanded;
                        cx.notify();
                    }))
                    .child(Icon::disclosure(11., expanded).text_color(rgb(p.text_muted)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_muted))
                            .child("储藏"),
                    )
                    .when(has_changes, |row| {
                        row.child(
                            IconButton::new(Icon::Plus, "储藏当前更改")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(20.))
                                .debug_selector(|| "glint-git-stash-push".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.run_stash_action(GitStashAction::Push, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(self.stashes.len().to_string()),
                    ),
            );

        if let Some(error) = &self.stash_error {
            section = section.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(rgb(t.danger))
                    .child(error.clone()),
            );
        }

        if expanded && !self.stashes.is_empty() {
            let max_h = if self.expanded_stashes.is_empty() {
                150.
            } else {
                260.
            };
            let mut list = div()
                .id("glint-git-stash-list")
                .max_h(px(max_h))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_0p5();
            for (idx, entry) in self.stashes.iter().enumerate() {
                let ref_click = entry.reference.clone();
                let ref_hover = entry.reference.clone();
                let ref_apply = entry.reference.clone();
                let ref_more = entry.reference.clone();
                let ref_right = entry.reference.clone();
                let is_expanded = self.expanded_stashes.contains(&entry.reference);
                let hovered = self.hovered_stash.as_deref() == Some(entry.reference.as_str())
                    || self
                        .stash_menu
                        .as_ref()
                        .is_some_and(|m| m.reference == entry.reference);
                let meta = match (entry.branch.is_empty(), entry.date_label.is_empty()) {
                    (false, false) => format!("{} · {}", entry.branch, entry.date_label),
                    (false, true) => entry.branch.clone(),
                    (true, false) => entry.date_label.clone(),
                    (true, true) => entry.reference.clone(),
                };
                list = list.child(
                    div()
                        .id(("glint-git-stash-row", idx))
                        .debug_selector(move || format!("glint-git-stash-row:{idx}"))
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .when(hovered, |row| row.bg(rgb(p.accent_tint)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_stash_expanded(ref_click.clone(), cx);
                        }))
                        .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                            if *is_hovered {
                                this.hovered_stash = Some(ref_hover.clone());
                            } else if this.hovered_stash.as_deref() == Some(ref_hover.as_str()) {
                                this.hovered_stash = None;
                            }
                            cx.notify();
                        }))
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                let focus = cx.focus_handle();
                                focus.focus(window, cx);
                                let items = this.stash_menu_entries(&ref_right, cx);
                                if !open_context_popup(items, event.position, window, cx) {
                                    this.stash_menu = Some(StashMenuState {
                                        reference: ref_right.clone(),
                                        window: window.window_handle().window_id(),
                                        position: event.position,
                                        focus,
                                    });
                                }
                                this.change_menu = None;
                                cx.notify();
                            }),
                        )
                        .child(
                            Icon::disclosure(10., is_expanded)
                                .flex_shrink_0()
                                .text_color(rgb(p.text_muted)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(entry.message.clone()),
                        )
                        .when(!hovered, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(120.))
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(meta),
                            )
                        })
                        .when(hovered, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("glint-git-stash-apply", idx))
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.accent))
                                            .when(!busy, |btn| {
                                                btn.cursor_pointer()
                                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_stash_action(
                                                    GitStashAction::Apply(ref_apply.clone()),
                                                    cx,
                                                );
                                            }))
                                            .child("应用"),
                                    )
                                    .child(
                                        IconButton::new(Icon::More, "储藏操作")
                                            .plain()
                                            .theme(theme)
                                            .render()
                                            .size(px(20.))
                                            .on_click(|_, _, cx| cx.stop_propagation())
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(
                                                    move |this,
                                                          event: &gpui::MouseDownEvent,
                                                          window,
                                                          cx| {
                                                        cx.stop_propagation();
                                                        let focus = cx.focus_handle();
                                                        focus.focus(window, cx);
                                                        let items =
                                                            this.stash_menu_entries(&ref_more, cx);
                                                        if !open_context_popup(
                                                            items,
                                                            event.position,
                                                            window,
                                                            cx,
                                                        ) {
                                                            this.stash_menu =
                                                                Some(StashMenuState {
                                                                    reference: ref_more.clone(),
                                                                    window: window
                                                                        .window_handle()
                                                                        .window_id(),
                                                                    position: event.position,
                                                                    focus,
                                                                });
                                                        }
                                                        this.change_menu = None;
                                                        cx.notify();
                                                    },
                                                ),
                                            ),
                                    ),
                            )
                        }),
                );

                if is_expanded {
                    if self.stash_files_loading.contains(&entry.reference) {
                        list = list.child(
                            div()
                                .pl_5()
                                .py_1()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("加载改动文件…"),
                        );
                    } else if let Some(err) = self.stash_files_errors.get(&entry.reference) {
                        list = list.child(
                            div()
                                .pl_5()
                                .py_1()
                                .text_size(px(11.))
                                .text_color(rgb(t.danger))
                                .child(err.clone()),
                        );
                    } else if let Some(files) = self.stash_files_cache.get(&entry.reference) {
                        if files.is_empty() {
                            list = list.child(
                                div()
                                    .pl_5()
                                    .py_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("无文件改动"),
                            );
                        } else {
                            for (file_idx, file) in files.iter().enumerate() {
                                let normalized = file.path.replace('\\', "/");
                                let file_name = normalized
                                    .rsplit_once('/')
                                    .map_or(normalized.as_str(), |(_, name)| name)
                                    .to_owned();
                                let icon = Icon::for_file_name(&file_name);
                                let icon_color = Icon::color_for_file_name(&file_name);
                                let ref_for_file = entry.reference.clone();
                                let path_for_file = file.path.clone();
                                let untracked = file.untracked;
                                let row_key = idx * 100_000 + file_idx;
                                list = list.child(
                                    div()
                                        .id(("glint-git-stash-file", row_key))
                                        .h(px(24.))
                                        .pl_5()
                                        .pr_2()
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(GitChangesPanelEvent::OpenStashFile {
                                                reference: ref_for_file.clone(),
                                                path: path_for_file.clone(),
                                                untracked,
                                            });
                                        }))
                                        .child(
                                            icon.render(13.).text_color(rgb(
                                                icon_color.unwrap_or(p.text_muted),
                                            )),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(p.text))
                                                .child(file_name),
                                        )
                                        .when_some(file.additions, |r, adds| {
                                            r.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_family(crate::code_font::family())
                                                    .text_color(rgb(t.success))
                                                    .child(format!("+{adds}")),
                                            )
                                        })
                                        .when_some(file.deletions, |r, dels| {
                                            r.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_family(crate::code_font::family())
                                                    .text_color(rgb(t.danger))
                                                    .child(format!("-{dels}")),
                                            )
                                        }),
                                );
                            }
                        }
                    }
                }
            }
            section = section.child(list);
        }
        Some(section.into_any_element())
    }

    fn render_commit_footer(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.config.show_commit_footer {
            return None;
        }
        let p = theme.palette();
        let t = theme.tokens();
        let submitting = self.commit_task.is_some();
        let acting = self.action_task.is_some();
        let disabled = !self.can_commit(cx);
        let operation_active = self.summary.operation.is_some();

        let operation_banner = self.summary.operation.map(|op| {
            let busy = acting || submitting;
            let has_unresolved = op.unresolved_conflicts > 0;
            let can_continue = !has_unresolved && !busy;
            let (banner_bg, banner_border, title_color, title_text, hint_text) = if has_unresolved {
                (
                    rgb(t.warning_tint),
                    gpui::rgba((t.warning << 8) | 0x55),
                    rgb(t.warning),
                    format!(
                        "正在{} · 还有 {} 个冲突未解决",
                        op.kind.label(),
                        op.unresolved_conflicts
                    ),
                    format!(
                        "解决并暂存全部冲突文件后，可点击「{}」",
                        op.kind.continue_label()
                    ),
                )
            } else {
                let hint = if op.kind == GitOpKind::Merge {
                    "点击「完成合并」提交合并结果（输入框留空将使用默认合并信息）".to_owned()
                } else {
                    format!("所有冲突已解决，可点击「{}」", op.kind.continue_label())
                };
                (
                    rgb(t.success_tint),
                    gpui::rgba((t.success << 8) | 0x66),
                    rgb(t.success),
                    format!("正在{} · 冲突已全部解决", op.kind.label()),
                    hint,
                )
            };
            div()
                .id("glint-git-operation-banner")
                .w_full()
                .min_w_0()
                .p_2()
                .rounded(px(8.))
                .border_1()
                .border_color(banner_border)
                .bg(banner_bg)
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(title_color)
                        .child(title_text),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(hint_text),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .id("glint-git-operation-continue")
                                .px_2()
                                .h(px(24.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(rgb(if can_continue {
                                    t.accent
                                } else {
                                    t.surface_muted
                                }))
                                .text_color(rgb(if can_continue {
                                    t.text_on_accent
                                } else {
                                    t.text_muted
                                }))
                                .when(can_continue, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |s| s.bg(rgb(t.accent_hover)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_continue_operation(cx);
                                        }))
                                })
                                .child(if busy {
                                    "处理中…"
                                } else {
                                    op.kind.continue_label()
                                }),
                        )
                        .child(
                            div()
                                .id("glint-git-operation-abort")
                                .px_2()
                                .h(px(24.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(t.border))
                                .bg(rgb(t.surface))
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .text_color(rgb(if busy { t.text_muted } else { t.danger }))
                                .when(!busy, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |s| s.bg(rgb(t.danger_tint)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_abort_operation(cx);
                                        }))
                                })
                                .child(op.kind.abort_label()),
                        ),
                )
        });

        let sync_badge = self.summary.branch_sync.as_ref().map(|s| {
            if s.ahead > 0 || s.behind > 0 {
                format!("↓{} ↑{}", s.behind, s.ahead)
            } else if s.upstream.is_some() {
                "已同步".to_owned()
            } else {
                "未关联上游".to_owned()
            }
        });
        let weak_amend = cx.entity().downgrade();
        let amend_row = (!operation_active).then(|| {
            div()
                .px_0p5()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("glint-git-changes-amend")
                        .debug_selector(|| "glint-git-changes-amend".into())
                        .text_size(px(11.))
                        .child(
                            Checkbox::new("修改上次提交")
                                .checked(self.amend_last_commit)
                                .theme(theme)
                                .on_change(move |_, _, cx| {
                                    let _ = weak_amend.update(cx, |this, cx| {
                                        this.toggle_amend(cx);
                                    });
                                })
                                .render(),
                        ),
                )
                .child(
                    div()
                        .id("glint-git-changes-sync")
                        .debug_selector(|| "glint-git-changes-sync".into())
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_0p5()
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(if acting { p.text_muted } else { p.accent }))
                        .when(!acting, |btn| {
                            btn.cursor_pointer()
                                .hover(move |style| style.bg(rgb(p.accent_tint)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_sync_branch(cx);
                                }))
                        })
                        .child("同步")
                        .when_some(sync_badge, |row, badge| {
                            row.child(
                                div()
                                    .font_family(crate::code_font::family())
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(badge),
                            )
                        }),
                )
        });

        let accessory = self
            .commit_accessory_builder
            .as_ref()
            .map(|builder| builder(theme, self.commit_editor.clone(), window, cx));

        let push_btn = self.config.show_push_button.then(|| {
            div()
                .id("glint-git-changes-push")
                .debug_selector(|| "glint-git-changes-push".into())
                .px_2()
                .h(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .text_size(px(11.))
                .text_color(rgb(if disabled { p.text_muted } else { p.text }))
                .when(!disabled, |btn| {
                    btn.cursor_pointer()
                        .hover(move |s| s.bg(rgb(p.accent_tint)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_commit(true, cx);
                        }))
                })
                .child("提交并推送")
        });

        let submit_btn = div()
            .id("glint-git-changes-submit")
            .debug_selector(|| "glint-git-changes-submit".into())
            .size(px(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .when(disabled, |btn| {
                btn.bg(rgb(p.surface_subtle)).text_color(rgb(p.text_muted))
            })
            .when(!disabled, |btn| {
                btn.bg(rgb(p.accent))
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_commit(false, cx);
                    }))
            })
            .child(if submitting {
                Icon::Spinner
                    .render(13.)
                    .with_animation(
                        "glint-git-changes-spinner",
                        Animation::new(Duration::from_millis(900)).repeat(),
                        |spinner, delta| {
                            spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::TAU * delta,
                            )))
                        },
                    )
                    .into_any_element()
            } else {
                Icon::ArrowUp.render(14.).into_any_element()
            });
        let submit_tip = Tooltip::new(
            submit_btn,
            if submitting { "提交中…" } else { "提交" },
        )
        .theme(theme)
        .render(cx);

        let last_commit_row = self.summary.last_commit.as_ref().map(|last| {
            let can_undo = last.can_undo_to_staged && !acting && !submitting;
            let commit_id = last.id.clone();
            div()
                .id("glint-git-last-commit-bar")
                .debug_selector(|| "glint-git-last-commit-bar".into())
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(6.))
                .bg(rgb(p.panel))
                .text_size(px(11.))
                .child(
                    div()
                        .id("glint-git-last-commit-link")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .hover(move |s| s.text_color(rgb(p.text)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(GitChangesPanelEvent::OpenCommit(commit_id.clone()));
                        }))
                        .child(format!("{} · {}", last.summary, last.date)),
                )
                .when(last.can_undo_to_staged, |row| {
                    row.child(
                        div()
                            .id("glint-git-undo-last-commit")
                            .debug_selector(|| "glint-git-undo-last-commit".into())
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .text_color(rgb(if can_undo { p.accent } else { p.text_muted }))
                            .when(can_undo, |btn| {
                                btn.cursor_pointer()
                                    .hover(move |s| s.bg(rgb(p.accent_tint)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_undo_last_commit(cx);
                                    }))
                            })
                            .child("撤销"),
                    )
                })
        });

        let notice_row = self.notice.as_ref().map(|(msg, is_err)| {
            div()
                .px_1()
                .text_size(px(11.))
                .text_color(rgb(if *is_err { t.danger } else { p.text_muted }))
                .child(msg.clone())
        });

        Some(
            div()
                .debug_selector(|| "glint-git-changes-footer".into())
                .flex_shrink_0()
                .p(px(8.))
                .flex()
                .flex_col()
                .gap_2()
                .children(operation_banner)
                .children(amend_row)
                .child(
                    div()
                        .id("glint-git-changes-card")
                        .key_context("DiffCommitMessage")
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.workspace))
                        .child(
                            div()
                                .id("glint-git-changes-editor-scroll")
                                .max_h(px(96.))
                                .overflow_y_scroll()
                                .child(self.commit_editor.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().flex_1().min_w_0().overflow_hidden().children(accessory))
                                .children(push_btn)
                                .child(div().flex_shrink_0().child(submit_tip)),
                        ),
                )
                .children(last_commit_row)
                .children(notice_row)
                .into_any_element(),
        )
    }

    fn render_menus(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        if let Some(state) = &self.change_menu {
            let menu = context_menu_surface_with_preferences("glint-git-change-menu", theme, 180., cx)
                .track_focus(&state.focus)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.change_menu = None;
                    cx.notify();
                }))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.change_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .children(
                    self.change_menu_entries(&state.info, cx)
                        .into_iter()
                        .map(|entry| entry.render(theme)),
                );
            return Some(
                gpui::deferred(
                    gpui::anchored()
                        .position(state.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(40)
                .into_any_element(),
            );
        }
        if let Some(state) = &self.stash_menu
            && state.window == window.window_handle().window_id()
        {
            let menu = context_menu_surface_with_preferences("glint-git-stash-menu", theme, 160., cx)
                .track_focus(&state.focus)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.stash_menu = None;
                    cx.notify();
                }))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.stash_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .children(
                    self.stash_menu_entries(&state.reference, cx)
                        .into_iter()
                        .map(|entry| entry.render(theme)),
                );
            return Some(
                gpui::deferred(
                    gpui::anchored()
                        .position(state.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(40)
                .into_any_element(),
            );
        }
        None
    }
}

impl Render for GitChangesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let p = theme.palette();
        let t = theme.tokens();

        let header = if self.config.show_header {
            let extras = self.render_toolbar_items(theme, window, cx);
            Some(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(rgb(t.border_subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(self.config.title.clone()),
                    )
                    .children(extras)
                    .when(self.config.show_refresh_button, |bar| {
                        bar.child(
                            IconButton::new(Icon::Refresh, "刷新变更")
                                .plain()
                                .theme(theme)
                                .render()
                                .id("glint-git-changes-refresh")
                                .debug_selector(|| "glint-git-changes-refresh".into())
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        )
                    }),
            )
        } else {
            None
        };

        let stash_section = self.render_stash_section(theme, cx);
        let commit_footer = self.render_commit_footer(theme, window, cx);
        let menu = self.render_menus(window, cx);

        div()
            .id("glint-git-changes-panel")
            .debug_selector(|| "glint-git-changes-panel".into())
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(p.panel)))
            .track_focus(&self.focus)
            .children(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.change_nav.clone()),
            )
            .children(stash_section)
            .children(commit_footer)
            .children(menu)
    }
}
