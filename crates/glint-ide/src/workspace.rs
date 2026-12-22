//! Standalone IDE workspace owning the project explorer, tabs, Git UI, LSP navigation, and notifications.
mod change_menus;
mod git_branch_history;
mod git_log_view;
mod git_stashes;
mod lifecycle;
mod lsp_navigation;
mod lsp_ui;
mod navigation;
mod notifications;
mod p2_tools;
pub(crate) mod search_panel;
mod split;
mod status_bar;
mod tabs;

use crate::async_job as provider;
use crate::change::Change;
use crate::changes_watcher;
use crate::child_process;
use crate::commit_diff::CommitDiff;
use crate::conflict_view::{ConflictResolved, ConflictView};
use crate::file_loader::{self as file_preview, Loaded, Target};
use crate::git_changes_ui::{
    ChangeMenuIds, ChangeOrigin, CommitFooterIds, CommitFooterProps, GitChangeFileAction,
    GitCommitEvent, GitCommitState, build_change_menu_entries, render_change_action_dialog,
    render_change_context_menu, render_commit_footer,
};
use crate::git_project;
use crate::language_tools;
use crate::lsp::{GoDefinitions, ProcessState, Server};
use crate::merge_conflicts;
use crate::project_changes::{ChangeSnapshot, ProjectChanges, StageSelection};
use crate::project_search_engine as project_search;
use crate::shortcuts::DefinitionModifier;
use crate::ssh_project;
use crate::symbol_definition;
use crate::workspace_diff;
use crate::workspace_tree;
use self::search_panel as project_search_panel;

pub use ProjectFiles as IdeWorkspace;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::*, px, rgb,
    rgba,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, ChangeNavigation, ChangeNavigationEvent, CodeSelection,
    FilePreview, FilePreviewEvent, GitGraph, GitGraphEvent, Icon, IconButton, MenuItem,
    PopupMenuAction, PopupMenuEntry, Scrollbar, ScrollbarState, SegmentOption, SegmentedControl,
    Skeleton, TextEntry, Tooltip, island_corners, open_context_popup,
};
use gpui_glint::theme::ThemePreset;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use git_branch_history::BranchAndHistoryState;
use lsp_ui::LspUiState;
use navigation::QuickPickerState;
use notifications::{NotificationCenterState, ProjectNotificationLevel as NotificationLevel};
use p2_tools::P2ToolsState;
use split::SplitPane;

const EXPLORER_MIN_WIDTH: f32 = 240.;
const EXPLORER_MAX_WIDTH: f32 = 720.;
const DOCUMENT_MIN_WIDTH: f32 = 320.;
const EXPLORER_DIVIDER_WIDTH: f32 = 5.;
const GIT_LOG_DEFAULT_HEIGHT: f32 = 300.;
const GIT_LOG_MIN_HEIGHT: f32 = 160.;
const GIT_LOG_MAX_HEIGHT: f32 = 640.;
const GIT_LOG_DIVIDER_HEIGHT: f32 = 5.;

pub struct ProjectExcerpt {
    pub project: PathBuf,
    pub path: String,
    pub selection: CodeSelection,
}

#[derive(Debug, PartialEq, Eq)]
struct Location {
    path: String,
    line: usize,
    column: usize,
}

struct Document {
    id: u64,
    path: String,
    view: DocumentView,
    _task: Option<Task<()>>,
}

enum DocumentView {
    File(Entity<FilePreview>),
    Diff(CommitDiff),
    Conflict {
        editor: Option<Entity<ConflictView>>,
        error: Option<String>,
        scroll: ScrollHandle,
    },
}

struct DocumentTabMenu {
    tab: u64,
    window: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    focus: gpui::FocusHandle,
}

#[derive(Clone, Copy)]
enum CloseTabs {
    Others,
    Left,
    Right,
}

#[derive(Clone)]
struct GoSymbol {
    view: Entity<FilePreview>,
    path: String,
    source: SharedString,
    range: Range<usize>,
}

struct DefinitionHover {
    view: Entity<FilePreview>,
    range: Range<usize>,
    target: Option<(String, usize)>,
    _task: Task<()>,
}

/// The explorer column shows exactly one panel at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExplorerMode {
    Tree,
    Search,
    Graph,
    Changes,
}

impl ExplorerMode {
    fn index(self) -> usize {
        match self {
            Self::Tree => 0,
            Self::Search => 1,
            Self::Graph => 2,
            Self::Changes => 3,
        }
    }

    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Search,
            2 => Self::Graph,
            3 => Self::Changes,
            _ => Self::Tree,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Tree => "文件目录",
            Self::Search => "项目搜索",
            Self::Graph => "Git Graph",
            Self::Changes => "变更",
        }
    }
}

struct ChangeContextMenu {
    path: PathBuf,
    label: String,
    directory: bool,
    position: gpui::Point<gpui::Pixels>,
    focus: gpui::FocusHandle,
    focused: std::cell::Cell<bool>,
}

pub struct ProjectFiles {
    pub(super) root: Option<PathBuf>,
    tree: Entity<FilePreview>,
    graph: Option<Entity<GitGraph>>,
    changes: Option<Entity<ChangeNavigation>>,
    pub(super) search: project_search_panel::SearchPanelState,
    status_breadcrumb: Entity<gpui_glint::components::PathBreadcrumb>,
    _status_breadcrumb_subscription: gpui::Subscription,
    pub mode: ExplorerMode,
    compare_branch: String,
    history_limit: usize,
    history_file: Option<String>,
    history_file_paths: std::collections::HashMap<String, String>,
    graph_task: Option<Task<()>>,
    changes_task: Option<Task<()>>,
    changes_watcher: Option<crate::changes_watcher::ChangesWatcher>,
    changes_watch_task: Option<Task<()>>,
    changes_watch_cooldown_until: Option<std::time::Instant>,
    changes_watch_pending: bool,
    changes_by_root: std::collections::HashMap<PathBuf, ProjectChanges>,
    stashes: Vec<git_project::GitStashEntry>,
    stashes_expanded: bool,
    expanded_stashes: std::collections::HashSet<String>,
    stash_files_cache: std::collections::HashMap<String, Vec<git_project::GitStashFile>>,
    stash_files_loading: std::collections::HashSet<String>,
    stash_files_errors: std::collections::HashMap<String, String>,
    stash_files_tasks: std::collections::HashMap<String, Task<()>>,
    stashes_task: Option<Task<()>>,
    stash_action_task: Option<Task<()>>,
    hovered_stash: Option<String>,
    stash_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    stash_error: Option<String>,
    commit_state: Entity<GitCommitState>,
    _commit_subscriptions: Vec<gpui::Subscription>,
    /// Git Graph commit-details loads. Kept apart from commit state so a
    /// details request cannot make the commit button look busy, and so a graph
    /// refresh cannot drop (and thereby cancel) a real commit in flight.
    details_task: Option<Task<()>>,
    /// Narrow IDE-to-Agent bridge decoupling editor/panel actions from `AgentWorkspace`.
    bridge: Option<crate::bridge::AgentBridgeHandle>,
    servers: std::collections::BTreeMap<String, GoDefinitions>,
    tools: language_tools::Tools,
    format_task: Option<Task<()>>,
    definition_modifier: DefinitionModifier,
    definition_hover: Option<DefinitionHover>,
    last_mouse_position: Option<gpui::Point<gpui::Pixels>>,
    definition_task: Option<Task<()>>,
    definition_error: Option<String>,
    documents: Vec<Document>,
    recent_files: Vec<String>,
    split_pane: Option<SplitPane>,
    quick_picker: Option<QuickPickerState>,
    symbol_outline_task: Option<Task<()>>,
    lsp_ui: LspUiState,
    notifications: NotificationCenterState,
    p2: P2ToolsState,
    branch_history: BranchAndHistoryState,
    back: Vec<Location>,
    forward: Vec<Location>,
    active: Option<usize>,
    pending_diff_reveal: Option<(u64, String)>,
    tab_menu: Option<DocumentTabMenu>,
    change_menu: Option<ChangeContextMenu>,
    change_action: Option<GitChangeFileAction>,
    change_action_focus: Vec<gpui::FocusHandle>,
    change_action_task: Option<Task<()>>,
    explorer_width: f32,
    pub explorer_visible: bool,
    explorer_closing_until: Option<std::time::Instant>,
    explorer_maximum: std::cell::Cell<f32>,
    explorer_resize: Option<(gpui::Pixels, f32)>,
    task: Option<Task<()>>,
    tree_refresh_task: Option<Task<()>>,
    tree_refresh_pending: bool,
    file_reload_task: Option<Task<()>>,
    file_reload_pending: bool,
    diff_reload_task: Option<Task<()>>,
    diff_reload_pending: bool,
    tree_git_task: Option<Task<()>>,
    tree_git_debounce: Option<Task<()>>,
    has_git_changes: bool,
    directories: std::collections::HashMap<u64, Task<()>>,
    pub(super) theme: ThemePreset,
    diff_style: gpui_glint::components::DiffStyle,
    toc_style: gpui_glint::components::DocumentTocStyle,
    md_content_width: gpui_glint::components::DocumentContentWidth,
    visible: bool,
    git_log_bottom: bool,
    git_log_closing_until: Option<std::time::Instant>,
    git_log_height: f32,
    git_log_resize: Option<(gpui::Pixels, f32)>,
    bottom_panel: Option<gpui::AnyElement>,
    external_status_bar: bool,
    next_document_id: u64,
}

impl EventEmitter<ProjectExcerpt> for ProjectFiles {}

async fn read(target: Target) -> Result<(String, Option<String>, Loaded), String> {
    if target.root.as_deref().is_some_and(ssh_project::is_remote) {
        crate::async_job::Job::start(file_preview::load(target))?
            .result()
            .await
    } else {
        file_preview::load(target).await
    }
}

impl ProjectFiles {
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn toggle_explorer(&mut self, cx: &mut Context<Self>) {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(180);
        self.explorer_visible = !self.explorer_visible;
        if self.explorer_visible {
            self.explorer_closing_until = None;
        } else {
            self.explorer_closing_until = Some(std::time::Instant::now() + CLOSE);
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(CLOSE).await;
                let _ = weak.update(cx, |this, cx| {
                    this.explorer_closing_until = None;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn show_explorer_panel(&self) -> bool {
        self.explorer_visible
            || self
                .explorer_closing_until
                .is_some_and(|until| until > std::time::Instant::now())
    }

    pub fn is_explorer_visible(&self) -> bool {
        self.explorer_visible
    }

    pub fn language_tools(&self) -> &language_tools::Tools {
        &self.tools
    }

    pub fn md_content_width(&self) -> gpui_glint::components::DocumentContentWidth {
        self.md_content_width
    }

    pub fn has_git_changes(&self) -> bool {
        self.has_git_changes
    }

    pub fn has_unsaved_files(&self, cx: &App) -> bool {
        self.documents.iter().any(|doc| {
            matches!(&doc.view, DocumentView::File(view) if view.read(cx).is_dirty(cx))
        })
    }

    pub fn language_processes(&self) -> impl Iterator<Item = (&Server, ProcessState)> {
        self.servers
            .values()
            .map(|session| (&session.server, session.process_state()))
    }

    pub fn set_language_tools(
        &mut self,
        tools: language_tools::Tools,
        cx: &mut Context<Self>,
    ) {
        self.definition_task = None;
        self.format_task = None;
        self.definition_error = None;
        self.clear_definition_hover(cx);
        self.servers.retain(|extension, session| {
            tools.server_for_extension(extension).as_ref() == Some(&session.server)
        });
        self.tools = tools;
        for document in &self.documents {
            if let DocumentView::File(view) = &document.view {
                let enabled = self.external_formatter(&document.path);
                view.update(cx, |view, cx| view.set_external_formatter(enabled, cx));
            }
        }
        self.warm_definitions(cx);
        cx.notify();
    }

    fn external_formatter(&self, path: &str) -> Option<bool> {
        if ssh_project::is_remote(self.root()?) {
            return None;
        }
        self.tools
            .formatter(Path::new(path))
            .map(|command| !command.is_empty())
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| {
            let mut view = FilePreview::new(cx).history_action(true);
            view.set_standalone(true, cx);
            view.set_expanded(true, cx);
            view.set_content_only(true, cx);
            view
        });
        cx.subscribe(&tree, |this, _, event: &FilePreviewEvent, cx| match event {
            FilePreviewEvent::OpenRequested(path) => this.open(path.clone(), cx),
            FilePreviewEvent::DirectoryRequested { path, request } => {
                this.expand(path.clone(), *request, cx)
            }
            FilePreviewEvent::HistoryRequested { path } => {
                this.show_file_history(path.clone(), cx);
            }
            _ => {}
        })
        .detach();
        let search = project_search_panel::SearchPanelState::new(ThemePreset::Moonstone, cx);
        let commit_state = cx.new(|_| GitCommitState::default());
        let status_breadcrumb = cx.new(|_| {
            gpui_glint::components::PathBreadcrumb::new("")
                .above(true)
                .compact(true)
                .theme(ThemePreset::Moonstone)
        });
        let status_breadcrumb_subscription = cx.subscribe(
            &status_breadcrumb,
            |this, _, event: &gpui_glint::components::PathBreadcrumbEvent, cx| match event {
                gpui_glint::components::PathBreadcrumbEvent::OpenPath(path) => {
                    if path.starts_with("ssh://") || Path::new(path).is_file() {
                        this.open(path.clone(), cx);
                    }
                }
                gpui_glint::components::PathBreadcrumbEvent::DirectoryRequested(dir_path) => {
                    this.load_status_breadcrumb_directory(dir_path.clone(), cx);
                }
            },
        );
        let mut this = Self {
            root: None,
            tree,
            graph: None,
            changes: None,
            search,
            status_breadcrumb,
            _status_breadcrumb_subscription: status_breadcrumb_subscription,
            mode: ExplorerMode::Tree,
            compare_branch: "master".into(),
            history_limit: git_project::DEFAULT_HISTORY_LIMIT,
            history_file: None,
            history_file_paths: Default::default(),
            graph_task: None,
            changes_task: None,
            changes_watcher: None,
            changes_watch_task: None,
            changes_watch_cooldown_until: None,
            changes_watch_pending: false,
            changes_by_root: Default::default(),
            stashes: Vec::new(),
            stashes_expanded: true,
            expanded_stashes: Default::default(),
            stash_files_cache: Default::default(),
            stash_files_loading: Default::default(),
            stash_files_errors: Default::default(),
            stash_files_tasks: Default::default(),
            stashes_task: None,
            stash_action_task: None,
            hovered_stash: None,
            stash_menu: None,
            stash_error: None,
            commit_state: commit_state.clone(),
            _commit_subscriptions: Vec::new(),
            details_task: None,
            bridge: None,
            servers: Default::default(),
            tools: Default::default(),
            format_task: None,
            definition_modifier: Default::default(),
            definition_hover: None,
            last_mouse_position: None,
            definition_task: None,
            definition_error: None,
            documents: vec![],
            recent_files: Vec::new(),
            split_pane: None,
            quick_picker: None,
            symbol_outline_task: None,
            lsp_ui: LspUiState::default(),
            p2: P2ToolsState::default(),
            branch_history: BranchAndHistoryState::default(),
            back: Vec::new(),
            forward: Vec::new(),
            active: None,
            pending_diff_reveal: None,
            tab_menu: None,
            change_menu: None,
            change_action: None,
            change_action_focus: Vec::new(),
            change_action_task: None,
            explorer_width: 260.,
            explorer_visible: true,
            explorer_closing_until: None,
            explorer_maximum: std::cell::Cell::new(EXPLORER_MAX_WIDTH),
            explorer_resize: None,
            task: None,
            tree_refresh_task: None,
            tree_refresh_pending: false,
            file_reload_task: None,
            file_reload_pending: false,
            diff_reload_task: None,
            diff_reload_pending: false,
            tree_git_task: None,
            tree_git_debounce: None,
            has_git_changes: false,
            directories: Default::default(),
            theme: ThemePreset::Moonstone,
            diff_style: gpui_glint::components::DiffStyle::default(),
            toc_style: gpui_glint::components::DocumentTocStyle::default(),
            md_content_width: gpui_glint::components::DocumentContentWidth::default(),
            visible: true,
            git_log_bottom: false,
            git_log_closing_until: None,
            git_log_height: GIT_LOG_DEFAULT_HEIGHT,
            git_log_resize: None,
            bottom_panel: None,
            external_status_bar: false,
            next_document_id: 0,
            notifications: NotificationCenterState::default(),
        };
        this.bind_commit_state(commit_state, cx);
        this
    }

    fn bind_commit_state(
        &mut self,
        commit_state: Entity<GitCommitState>,
        cx: &mut Context<Self>,
    ) {
        self._commit_subscriptions.clear();
        self._commit_subscriptions
            .push(cx.observe(&commit_state, |_, _, cx| cx.notify()));
        self._commit_subscriptions.push(cx.subscribe(
            &commit_state,
            |this, _, event: &GitCommitEvent, cx| match event {
                GitCommitEvent::Mutated { root } => {
                    if this.root.as_ref() == Some(root) {
                        this.refresh_changes(cx);
                    }
                    cx.notify();
                }
                GitCommitEvent::WorkspaceChanged { root, origin } => {
                    if *origin != ChangeOrigin::Project && this.root.as_ref() == Some(root) {
                        this.refresh_changes(cx);
                        cx.notify();
                    }
                }
            },
        ));
        self.commit_state = commit_state;
    }

    pub fn set_commit_state(
        &mut self,
        commit_state: Entity<GitCommitState>,
        cx: &mut Context<Self>,
    ) {
        self.bind_commit_state(commit_state, cx);
    }

    #[cfg(test)]
    fn commit_entry(&self, cx: &App) -> Option<Entity<gpui_glint::components::PromptEditor>> {
        let root = self.root.as_ref()?;
        self.commit_state.read(cx).draft(root)
    }

    /// Points the commit footer at the workspace that owns model and prompt
    /// preferences. Set once, when the workspace is created. The footer reads
    /// live workspace state (busy flag, menu, notice), so it must repaint
    /// whenever that state changes.
    pub fn set_bottom_panel(&mut self, panel: Option<gpui::AnyElement>) {
        self.bottom_panel = panel;
    }

    pub fn is_git_log_bottom_open(&self) -> bool {
        self.git_log_bottom
    }

    pub fn show_bottom_git_log_at_commit(&mut self, id: String, cx: &mut Context<Self>) {
        self.git_log_bottom = true;
        self.git_log_closing_until = None;
        self.ensure_git_graph(cx);
        if let Some(graph) = self.graph.clone() {
            graph.update(cx, |g, cx| {
                g.set_horizontal(true, cx);
                g.select_commit(&id, cx);
            });
        }
        if self.mode == ExplorerMode::Graph {
            self.mode = ExplorerMode::Tree;
        }
        self.load_commit(id, cx);
        self.refresh_graph(cx);
        if let Some(bridge) = self.bridge.clone() {
            cx.defer(move |cx| bridge.hide_bottom_terminal(cx));
        }
        cx.notify();
    }

    pub fn close_git_log_bottom(&mut self, cx: &mut Context<Self>) {
        if !self.git_log_bottom && self.git_log_closing_until.is_none() {
            return;
        }
        self.git_log_bottom = false;
        self.git_log_resize = None;
        self.git_log_closing_until = None;
        if let Some(graph) = &self.graph {
            graph.update(cx, |g, cx| g.set_horizontal(false, cx));
        }
        cx.notify();
    }

    pub fn toggle_git_log_bottom(&mut self, cx: &mut Context<Self>) {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(200);
        self.git_log_bottom = !self.git_log_bottom;
        if self.git_log_bottom {
            self.git_log_closing_until = None;
            self.ensure_git_graph(cx);
            if let Some(graph) = &self.graph {
                graph.update(cx, |g, cx| g.set_horizontal(true, cx));
            }
            if self.mode == ExplorerMode::Graph {
                self.mode = ExplorerMode::Tree;
            }
            self.refresh_graph(cx);
            if let Some(bridge) = self.bridge.clone() {
                cx.defer(move |cx| bridge.hide_bottom_terminal(cx));
            }
        } else {
            self.git_log_resize = None;
            self.git_log_closing_until = Some(std::time::Instant::now() + CLOSE);
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(CLOSE).await;
                let _ = weak.update(cx, |this, cx| {
                    this.git_log_closing_until = None;
                    if !this.git_log_bottom
                        && let Some(graph) = &this.graph
                    {
                        graph.update(cx, |g, cx| g.set_horizontal(false, cx));
                    }
                    cx.notify();
                });
            })
            .detach();
            if let Some(bridge) = self.bridge.clone() {
                cx.defer(move |cx| bridge.notify_host(cx));
            }
        }
        cx.notify();
    }

    fn show_bottom_git_log(&self) -> bool {
        self.git_log_bottom
            || self
                .git_log_closing_until
                .is_some_and(|until| until > std::time::Instant::now())
    }

    pub fn set_bridge(&mut self, bridge: crate::bridge::AgentBridgeHandle) {
        self.bridge = Some(bridge);
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        self.status_breadcrumb
            .update(cx, |breadcrumb, _| breadcrumb.clear_directory_cache());
        self.format_task = None;
        self.graph = None;
        self.changes = None;
        self.graph_task = None;
        self.changes_task = None;
        self.changes_watcher = None;
        self.changes_watch_task = None;
        self.changes_watch_cooldown_until = None;
        self.changes_watch_pending = false;
        self.stashes.clear();
        self.expanded_stashes.clear();
        self.stash_files_cache.clear();
        self.stash_files_loading.clear();
        self.stash_files_errors.clear();
        self.stash_files_tasks.clear();
        self.tree_refresh_task = None;
        self.tree_refresh_pending = false;
        self.file_reload_task = None;
        self.file_reload_pending = false;
        self.diff_reload_task = None;
        self.diff_reload_pending = false;
        self.tree_git_task = None;
        self.tree_git_debounce = None;
        self.has_git_changes = false;
        self.search.clear_for_root(cx);
        self.tree
            .update(cx, |view, cx| view.set_git_statuses(Default::default(), cx));
        self.details_task = None;
        self.commit_state.update(cx, |state, cx| {
            state.reset_for_root(Some(&root), cx);
        });
        self.definition_task = None;
        self.definition_error = None;
        self.compare_branch = "master".into();
        self.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
        self.history_file = None;
        self.history_file_paths.clear();
        for document in &self.documents {
            if let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| view.set_active(false, cx));
            }
        }
        self.documents.clear();
        self.recent_files.clear();
        self.split_pane = None;
        self.quick_picker = None;
        self.symbol_outline_task = None;
        self.lsp_ui.clear_all();
        self.notifications.reset_lsp_tracking();
        self.p2.reset_project();
        self.branch_history.reset_project();
        self.back.clear();
        self.forward.clear();
        self.active = None;
        self.tab_menu = None;
        self.change_menu = None;
        self.change_action = None;
        self.refresh(cx);
        self.refresh_branch_list(cx);
        match self.mode {
            ExplorerMode::Graph => self.show_git_graph(cx),
            ExplorerMode::Changes => self.show_changes(cx),
            ExplorerMode::Search => {
                let query = self.search.last_input_value.clone();
                if !query.trim().is_empty() {
                    self.run_sidebar_search(query, cx);
                }
            }
            ExplorerMode::Tree => {}
        }
        self.sync_changes_watcher(cx);
        self.check_windows_defender_for_root(root, false, cx);
    }

    fn ensure_git_graph(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none() {
            let graph = cx.new(|cx| {
                let mut graph = GitGraph::new(cx)
                    .header_visible(false)
                    .background_visible(false);
                graph.set_theme(self.theme, cx);
                graph
            });
            cx.subscribe(&graph, |this, _, event: &GitGraphEvent, cx| match event {
                GitGraphEvent::CompareBranch(branch) => {
                    this.compare_branch = branch.clone();
                    this.refresh_graph(cx);
                }
                GitGraphEvent::SelectCommit(id) => {
                    this.load_commit(id.clone(), cx);
                    if this.history_file.is_some()
                        && let Some(path) = this.history_file_paths.get(id).cloned()
                    {
                        this.open_diff(CommitDiff::new(id.clone(), path), cx);
                    }
                }
                GitGraphEvent::OpenFile { commit, path } => {
                    this.open_diff(CommitDiff::new(commit.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenComparedFile { base, path } => {
                    this.open_diff(CommitDiff::against_worktree(base.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenFilePreview { path } => {
                    this.open_from_diff(path, cx);
                }
                GitGraphEvent::RefreshFiles => this.load_graph(false, cx),
                GitGraphEvent::Refresh => this.refresh_graph(cx),
                GitGraphEvent::LoadMore => {
                    this.history_limit += git_project::DEFAULT_HISTORY_LIMIT;
                    this.load_graph(false, cx);
                }
                GitGraphEvent::ClearFileFilter => {
                    this.history_file = None;
                    this.history_file_paths.clear();
                    this.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
                    this.refresh_graph(cx);
                }
                GitGraphEvent::CloseRequested => {
                    this.mode = ExplorerMode::Tree;
                    cx.notify();
                }
            })
            .detach();
            self.graph = Some(graph);
        }
    }

    pub fn show_git_graph(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Graph;
        self.git_log_bottom = false;
        self.ensure_git_graph(cx);
        if let Some(graph) = &self.graph {
            graph.update(cx, |g, cx| g.set_horizontal(false, cx));
        }
        self.refresh_graph(cx);
        cx.notify();
    }

    pub fn select_tree_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.tree.update(cx, |view, cx| {
            view.set_selected_path(path, cx);
        });
    }

    pub fn show_file_history(&mut self, path: String, cx: &mut Context<Self>) {
        self.explorer_visible = true;
        self.mode = ExplorerMode::Graph;
        self.history_file = Some(path);
        self.history_file_paths.clear();
        self.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
        self.ensure_git_graph(cx);
        self.refresh_graph(cx);
        cx.notify();
    }

    pub fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        self.load_graph(true, cx);
    }

    /// Extend the history window without clearing rows that are already visible.
    fn load_graph(&mut self, show_loading: bool, cx: &mut Context<Self>) {
        let (Some(root), Some(graph)) = (self.root.clone(), self.graph.clone()) else {
            return;
        };
        self.graph_task = None;
        let branch = self.compare_branch.clone();
        let limit = self.history_limit;
        let file_filter = self.history_file.clone();
        if show_loading {
            graph.update(cx, |graph, cx| graph.set_loading(cx));
        }
        let job = match crate::async_job::Job::start(async move {
            match file_filter {
                Some(path) => git_project::file_history_window(&root, &path, limit).await,
                None => git_project::graph_window(&root, branch, limit)
                    .await
                    .map(|data| (data, std::collections::HashMap::new())),
            }
        }) {
            Ok(job) => job,
            Err(error) => {
                graph.update(cx, |graph, cx| graph.set_error(error, cx));
                return;
            }
        };
        let graph = graph.downgrade();
        self.graph_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            match result {
                Ok((data, paths)) => {
                    let _ = weak.update(cx, |this, _| {
                        this.history_file_paths = paths;
                    });
                    let _ = graph.update(cx, |graph, cx| graph.set_data(data, cx));
                }
                Err(error) => {
                    let _ = graph.update(cx, |graph, cx| graph.set_error(error, cx));
                }
            }
        }));
    }

    pub fn show_changes(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Changes;
        if self.changes.is_none() {
            let changes = cx.new(|cx| {
                let mut panel = ChangeNavigation::new(cx)
                    .stage_controls(true)
                    .background_visible(false);
                panel.set_theme(self.theme, cx);
                panel
            });
            cx.subscribe(
                &changes,
                |this, changes, event: &ChangeNavigationEvent, cx| match event {
                    ChangeNavigationEvent::Select { path, staged } => {
                        let conflict = this
                            .root
                            .as_ref()
                            .and_then(|root| this.changes_by_root.get(root))
                            .and_then(|state| state.snapshot.as_ref())
                            .and_then(|snapshot| snapshot.conflict_label(path))
                            .map(str::to_owned)
                            .or_else(|| changes.read(cx).conflict_label(path).map(str::to_owned));
                        if let Some(label) = conflict {
                            this.open_conflict(path.clone(), label, cx);
                        } else {
                            this.open_worktree_diff(path.clone(), *staged, cx);
                        }
                    }
                    ChangeNavigationEvent::Stage { paths, staged } => {
                        if *staged
                            && let Some(root) = this.root.clone()
                            && let Some(snapshot) = this
                                .changes_by_root
                                .get(&root)
                                .and_then(|state| state.snapshot.as_ref())
                        {
                            let conflict_labels: Vec<String> = paths
                                .iter()
                                .filter_map(|p| snapshot.conflict_label(p).map(str::to_owned))
                                .collect();
                            if !conflict_labels.is_empty() {
                                this.stage_conflicts(root, conflict_labels, cx);
                                return;
                            }
                        }
                        this.queue_staging(StageSelection::Files(paths), *staged, cx)
                    }
                    ChangeNavigationEvent::StageGroup { layer, staged } => {
                        this.queue_staging(StageSelection::Group(*layer), *staged, cx)
                    }
                    ChangeNavigationEvent::StageDirectory {
                        path,
                        layer,
                        staged,
                    } => this.queue_staging(
                        StageSelection::Directory {
                            path,
                            layer: *layer,
                        },
                        *staged,
                        cx,
                    ),
                    ChangeNavigationEvent::ToggleDirectory { path, staged } => {
                        if let Some(root) = this.root.clone()
                            && let Some(state) = this.changes_by_root.get_mut(&root)
                        {
                            state.toggle_directory(path, *staged);
                            this.publish_changes(&root, true, cx);
                            cx.notify();
                        }
                    }
                    ChangeNavigationEvent::Open { path } => {
                        this.open_from_diff(path, cx);
                    }
                    ChangeNavigationEvent::Menu { path, position } => {
                        this.open_change_file_menu(PathBuf::from(path), *position, cx);
                    }
                    ChangeNavigationEvent::DirectoryMenu { path, position, .. } => {
                        this.open_change_directory_menu(path.clone(), *position, cx);
                    }
                },
            )
            .detach();
            self.changes = Some(changes);
            if let Some(root) = self.root.clone() {
                if !ssh_project::is_remote(&root) {
                    self.commit_state.update(cx, |state, cx| {
                        state.ensure_draft(&root, self.theme, cx);
                    });
                }
                self.publish_changes(&root, true, cx);
            }
        }
        // Re-read on every switch: the worktree changes while the page stays open.
        self.refresh_changes(cx);
        self.sync_changes_watcher(cx);
        cx.notify();
    }

    pub fn refresh_tree_git_status(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            self.tree_git_task = None;
            self.has_git_changes = false;
            self.tree
                .update(cx, |view, cx| view.set_git_statuses(Default::default(), cx));
            return;
        }
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { workspace_diff::tree_git_statuses(&work_root) });
        self.tree_git_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_git_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(statuses) = result {
                    this.has_git_changes = statuses
                        .values()
                        .any(|status| *status != gpui_glint::components::TreeGitStatus::Ignored);
                    this.tree
                        .update(cx, |view, cx| view.set_git_statuses(statuses, cx));
                    cx.notify();
                }
            });
        }));
    }

    pub fn refresh_tree_git_status_debounced(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(500));
        self.tree_git_debounce = Some(cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_git_debounce.take() {
                    task.detach();
                }
                if this.root.as_ref() == Some(&root) {
                    this.refresh_tree_git_status(cx);
                    this.reload_open_documents(cx);
                }
            });
        }));
    }

    fn sync_changes_watcher(&mut self, cx: &mut Context<Self>) {
        // OS filesystem watcher threads wake async_channel from outside GPUI's
        // deterministic TestScheduler thread; skip starting them in unit tests.
        if cfg!(test) {
            return;
        }
        if !crate::settings::active_feature_toggles(cx).git_auto_watch {
            self.changes_watcher = None;
            self.changes_watch_task = None;
            self.changes_watch_pending = false;
            self.changes_watch_cooldown_until = None;
            return;
        }
        let target = self
            .visible
            .then(|| self.root.clone())
            .flatten()
            .filter(|root| !ssh_project::is_remote(root));
        let Some(root) = target else {
            self.changes_watcher = None;
            self.changes_watch_task = None;
            self.changes_watch_pending = false;
            self.tree_refresh_task = None;
            self.tree_refresh_pending = false;
            return;
        };
        if self
            .changes_watcher
            .as_ref()
            .is_some_and(|watcher| watcher.root == root)
            && self.changes_watch_task.is_some()
        {
            return;
        }
        self.changes_watcher = None;
        self.changes_watch_task = None;
        self.changes_watch_pending = false;
        self.tree_refresh_task = None;
        self.tree_refresh_pending = false;
        let Ok((watcher, wake_rx)) = crate::changes_watcher::ChangesWatcher::start(root.clone())
        else {
            return;
        };
        let signal = watcher.signal.clone();
        self.changes_watcher = Some(watcher);
        self.changes_watch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                if wake_rx.recv().await.is_err() {
                    break;
                }
                let mut total_events = 0usize;
                let mut bulk_touched = false;
                let mut tree_dirty = false;
                loop {
                    let (count, bulk, dirty) = signal.take();
                    total_events = total_events.saturating_add(count);
                    bulk_touched |= bulk;
                    tree_dirty |= dirty;
                    let delay =
                        crate::changes_watcher::debounce_for_batch(total_events, bulk_touched);
                    cx.background_executor().timer(delay).await;
                    if !signal.has_pending() {
                        break;
                    }
                }
                let wait = weak
                    .update(cx, |this, _| {
                        this.changes_watch_cooldown_until.and_then(|until| {
                            until.checked_duration_since(std::time::Instant::now())
                        })
                    })
                    .ok()
                    .flatten();
                if let Some(remaining) = wait {
                    cx.background_executor().timer(remaining).await;
                }
                if signal.has_pending() {
                    let (count, bulk, dirty) = signal.take();
                    tree_dirty |= dirty;
                    if bulk || count >= crate::changes_watcher::BURST_EVENT_THRESHOLD {
                        cx.background_executor()
                            .timer(crate::changes_watcher::BULK_DEBOUNCE)
                            .await;
                        let (_, _, more_dirty) = signal.take();
                        tree_dirty |= more_dirty;
                    }
                }
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if !this.visible || this.root.as_ref() != Some(&root) {
                            return false;
                        }
                        this.handle_watched_fs_change(tree_dirty, cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn handle_watched_fs_change(&mut self, tree_dirty: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.reload_open_documents(cx);
        if tree_dirty {
            if self.mode == ExplorerMode::Tree {
                self.refresh_tree_silent(cx);
            } else {
                self.tree_refresh_pending = true;
            }
        }
        if self.mode == ExplorerMode::Changes {
            let state_busy = self
                .changes_by_root
                .get(&root)
                .is_some_and(|state| state.busy());
            if self.changes_task.is_some()
                || state_busy
                || self.stash_action_task.is_some()
                || self.change_action_task.is_some()
                || self.commit_state.read(cx).is_committing()
            {
                self.changes_watch_pending = true;
                return;
            }
            self.changes_watch_pending = false;
            self.refresh_changes_inner(true, cx);
        } else if self.tree_git_task.is_none() {
            self.refresh_tree_git_status(cx);
        }
    }

    pub fn reload_open_documents(&mut self, cx: &mut Context<Self>) {
        self.reload_open_clean_files(cx);
        self.reload_open_live_diffs(cx);
    }

    fn reload_open_live_diffs(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.diff_reload_task.is_some() {
            self.diff_reload_pending = true;
            return;
        }
        enum LiveDiffTarget {
            Worktree { id: u64, path: String, staged: bool },
            Branch { id: u64, base: String, path: String },
        }
        let targets: Vec<LiveDiffTarget> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let DocumentView::Diff(diff) = &doc.view else {
                    return None;
                };
                if !diff.is_live_worktree() {
                    return None;
                }
                if let Some(base) = &diff.base {
                    Some(LiveDiffTarget::Branch {
                        id: doc.id,
                        base: base.clone(),
                        path: diff.path.clone(),
                    })
                } else {
                    Some(LiveDiffTarget::Worktree {
                        id: doc.id,
                        path: diff.path.clone(),
                        staged: diff.commit == "已暂存",
                    })
                }
            })
            .collect();
        if targets.is_empty() {
            self.diff_reload_pending = false;
            return;
        }
        self.diff_reload_pending = false;
        let work_root = root.clone();
        let Ok(job) = crate::async_job::Job::start(async move {
            let need_inventory = targets
                .iter()
                .any(|target| matches!(target, LiveDiffTarget::Worktree { .. }));
            let inventory = if need_inventory {
                Some(workspace_diff::inventory(&work_root))
            } else {
                None
            };
            let mut results = Vec::with_capacity(targets.len());
            for target in targets {
                match target {
                    LiveDiffTarget::Worktree { id, path, staged } => {
                        let (next_commit, result) = match inventory.as_ref() {
                            Some(Ok(inv)) => match inv
                                .sources
                                .values()
                                .find(|source| source.path.to_string_lossy() == path)
                            {
                                Some(source) => {
                                    let (effective_staged, next_commit) =
                                        if !staged && !source.unstaged && source.staged {
                                            (true, Some("已暂存"))
                                        } else if staged && !source.staged && source.unstaged {
                                            (false, Some("工作区"))
                                        } else {
                                            (staged, None)
                                        };
                                    let loaded = workspace_diff::load_with_options(
                                        &source.for_layer(effective_staged),
                                        false,
                                    )
                                    .map(|change| change.lines());
                                    (next_commit, loaded)
                                }
                                None => (None, Ok(Vec::new())),
                            },
                            Some(Err(error)) => {
                                (None, Err(workspace_diff::LoadError::Other(error.clone())))
                            }
                            None => (None, Ok(Vec::new())),
                        };
                        results.push((id, next_commit, result));
                    }
                    LiveDiffTarget::Branch { id, base, path } => {
                        let result = git_project::branch_file_diff(&work_root, &base, &path).await;
                        results.push((id, None, result));
                    }
                }
            }
            Ok(results)
        }) else {
            return;
        };
        self.diff_reload_task = Some(cx.spawn(async move |weak, cx| {
            let results = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.diff_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(results) = results {
                    for (id, next_commit, result) in results {
                        let duplicate = next_commit.is_some_and(|commit| {
                            this.documents
                                .iter()
                                .find(|doc| doc.id == id)
                                .and_then(|doc| match &doc.view {
                                    DocumentView::Diff(diff) => Some(diff.path.as_str()),
                                    _ => None,
                                })
                                .is_some_and(|path| {
                                    this.documents.iter().any(|other| {
                                        other.id != id
                                            && matches!(
                                                &other.view,
                                                DocumentView::Diff(d)
                                                    if d.commit == commit && d.path == path
                                            )
                                    })
                                })
                        });
                        if let Some(document) =
                            this.documents.iter_mut().find(|document| document.id == id)
                            && let DocumentView::Diff(diff) = &mut document.view
                        {
                            if let Some(commit) = next_commit
                                && !duplicate
                                && diff.commit != commit
                            {
                                diff.commit = commit.to_owned();
                                // Recreate the DiffCard so its right-column header ("工作区" / "已暂存") updates too.
                                diff.card = None;
                            }
                            diff.set_result(result, this.theme, this.diff_style, true, cx);
                        }
                    }
                    cx.notify();
                }
                if this.diff_reload_pending {
                    this.diff_reload_pending = false;
                    this.reload_open_live_diffs(cx);
                }
            });
        }));
    }

    pub fn reload_open_clean_files(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.file_reload_task.is_some() {
            self.file_reload_pending = true;
            return;
        }
        let targets: Vec<(u64, String, String, gpui::WeakEntity<FilePreview>)> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let DocumentView::File(view) = &doc.view else {
                    return None;
                };
                let preview = view.read(cx);
                if preview.is_dirty(cx) {
                    return None;
                }
                let current = preview.saved_content().map(str::to_owned)?;
                Some((doc.id, doc.path.clone(), current, view.downgrade()))
            })
            .collect();
        if targets.is_empty() {
            self.file_reload_pending = false;
            return;
        }
        self.file_reload_pending = false;
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            let mut updates = Vec::new();
            for (id, path, previous, view) in targets {
                let result = read(Target {
                    root: Some(work_root.clone()),
                    path: path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                if let Ok((_, _, Loaded::File(content))) = result
                    && content != previous
                {
                    updates.push((id, path, content, view));
                }
            }
            updates
        });
        let blame_root = (!ssh_project::is_remote(&root)).then(|| root.clone());
        self.file_reload_task = Some(cx.spawn(async move |weak, cx| {
            let updates = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.file_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                for (id, path, content, doc_view) in updates {
                    if !this.documents.iter().any(|doc| doc.id == id) {
                        continue;
                    }
                    let reloaded = doc_view
                        .update(cx, |view, cx| {
                            view.reload_file_if_clean(content.clone(), cx)
                        })
                        .unwrap_or(false);
                    if reloaded
                        && !path.is_empty()
                        && let Some(blame_root) = blame_root.clone()
                        && let Ok(job) = crate::async_job::Job::start(async move {
                            git_project::blame(&blame_root, &path).await
                        })
                    {
                        cx.spawn(async move |_, cx| {
                            if let Ok(notes) = job.result().await {
                                let notes = notes.into_iter().map(Into::into).collect();
                                let _ = doc_view.update(cx, |view, cx| {
                                    view.set_line_annotations(&content, notes, cx)
                                });
                            }
                        })
                        .detach();
                    }
                }
                if this.file_reload_pending {
                    this.file_reload_pending = false;
                    this.reload_open_clean_files(cx);
                }
            });
        }));
    }

    fn refresh_tree_silent(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root))
        else {
            return;
        };
        if self.task.is_some() || self.tree_refresh_task.is_some() {
            self.tree_refresh_pending = true;
            return;
        }
        self.tree_refresh_pending = false;
        let root_path = root.to_string_lossy().into_owned();
        let expanded_dirs = self.tree.read(cx).expanded_directory_paths();
        let work_root = root.clone();
        let work_root_path = root_path.clone();
        let started = std::time::Instant::now();
        let work = cx.background_executor().spawn(async move {
            let root_result = read(Target {
                root: Some(work_root.clone()),
                path: work_root_path,
                line: None,
                end_line: None,
            })
            .await;
            let Ok((_, _, Loaded::Directory(root_entries, root_truncated))) = root_result else {
                return None;
            };
            let mut refreshed_folders = Vec::with_capacity(expanded_dirs.len());
            for dir_path in expanded_dirs {
                let res = read(Target {
                    root: Some(work_root.clone()),
                    path: dir_path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                let value = match res {
                    Ok((_, _, Loaded::Directory(entries, truncated))) => Some((entries, truncated)),
                    _ => None,
                };
                refreshed_folders.push((dir_path, value));
            }
            Some((root_entries, root_truncated, refreshed_folders))
        });
        self.tree_refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_refresh_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                let cooldown = crate::changes_watcher::cooldown_for_refresh(started.elapsed());
                let next_until = std::time::Instant::now() + cooldown;
                this.changes_watch_cooldown_until = Some(
                    this.changes_watch_cooldown_until
                        .map_or(next_until, |existing| existing.max(next_until)),
                );
                if let Some((root_entries, root_truncated, refreshed_folders)) = result {
                    this.tree.update(cx, |view, cx| {
                        view.apply_directory_refresh(
                            &root_path,
                            root_entries,
                            root_truncated,
                            refreshed_folders,
                            cx,
                        );
                    });
                }
                if this.tree_refresh_pending {
                    this.tree_refresh_pending = false;
                    if let Some(watcher) = &this.changes_watcher {
                        watcher.wake_tree();
                    }
                }
            });
        }));
    }

    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.refresh_changes_inner(false, cx);
    }

    fn refresh_changes_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        self.refresh_tree_git_status(cx);
        self.refresh_stashes(cx);
        if let Some(root) = self.root.clone() {
            self.commit_state.update(cx, |state, cx| {
                state.refresh_summary(root, cx);
            });
        }
        let (Some(root), Some(changes)) = (self.root.clone(), self.changes.clone()) else {
            return;
        };
        if ssh_project::is_remote(&root) {
            changes.update(cx, |changes, cx| {
                changes.set_error(
                    "SSH 项目暂不支持工作区变更列表，请在终端执行 git status".into(),
                    cx,
                )
            });
            return;
        }
        let state = self.changes_by_root.entry(root.clone()).or_default();
        if state.busy() {
            state.staging.refresh_pending = true;
            return;
        }
        state.staging.refresh_pending = false;
        if !silent {
            changes.update(cx, |changes, cx| changes.set_loading(cx));
        }
        let started = std::time::Instant::now();
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { ChangeSnapshot::read(&work_root) });
        self.changes_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.changes_task.take() {
                    task.detach();
                }
                let cooldown = crate::changes_watcher::cooldown_for_refresh(started.elapsed());
                this.changes_watch_cooldown_until = Some(std::time::Instant::now() + cooldown);
                match result {
                    Ok(snapshot) => {
                        this.changes_by_root
                            .entry(root.clone())
                            .or_default()
                            .snapshot = Some(snapshot);
                        this.publish_changes(&root, true, cx);
                    }
                    Err(error) => changes.update(cx, |changes, cx| changes.set_error(error, cx)),
                }
                if this.changes_watch_pending {
                    this.changes_watch_pending = false;
                    if let Some(watcher) = &this.changes_watcher {
                        watcher.wake();
                    }
                }
                cx.notify();
            });
        }));
    }

    fn publish_changes(&self, root: &Path, rows_changed: bool, cx: &mut Context<Self>) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        let (Some(changes), Some(state)) = (self.changes.as_ref(), self.changes_by_root.get(root))
        else {
            return;
        };
        changes.update(cx, |changes, cx| {
            if rows_changed && let Some(snapshot) = &state.snapshot {
                changes.set_rows(snapshot.tree_rows(&state.collapsed_directories), cx);
            }
            changes.set_stage_intents(state.intents(), cx);
        });
    }

    fn stage_conflicts(&mut self, root: PathBuf, labels: Vec<String>, cx: &mut Context<Self>) {
        if self.commit_state.read(cx).is_committing() {
            return;
        }
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            for label in &labels {
                crate::merge_conflicts::stage_resolved(&work_root, label)?;
            }
            Ok::<(), String>(())
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.refresh_changes(cx),
                    Err(error) => {
                        if let Some(state) = this.changes_by_root.get_mut(&root) {
                            state.error = Some(error);
                        }
                        this.publish_changes(&root, false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn queue_staging(
        &mut self,
        selection: StageSelection<'_>,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        if self.commit_state.read(cx).is_committing() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(state) = self.changes_by_root.get_mut(&root) else {
            return;
        };
        state.enqueue(selection, staged);
        if state.busy() {
            state.error = None;
            state.staging.refresh_pending |= self.changes_task.take().is_some();
            if state.staging.debounce.is_none() && state.staging.task.is_none() {
                let timer = cx.background_executor().timer(Duration::from_millis(80));
                let queued_root = root.clone();
                state.staging.debounce = Some(cx.spawn(async move |weak, cx| {
                    timer.await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(task) = this
                            .changes_by_root
                            .get_mut(&queued_root)
                            .and_then(|state| state.staging.debounce.take())
                        {
                            task.detach();
                        }
                        this.start_stage_batch(queued_root, cx);
                    });
                }));
            }
        } else if state.staging.refresh_pending {
            self.refresh_changes(cx);
        }
        self.publish_changes(&root, false, cx);
        cx.notify();
    }

    fn start_stage_batch(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(state) = self.changes_by_root.get_mut(&root) else {
            return;
        };
        let Some((staged, sources)) = state.take_batch() else {
            if self.root.as_ref() == Some(&root) {
                if state.staging.refresh_pending {
                    self.refresh_changes(cx);
                } else {
                    self.refresh_tree_git_status(cx);
                }
            }
            self.publish_changes(&root, false, cx);
            cx.notify();
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { workspace_diff::stage_and_refresh(&sources, staged) });
        state.staging.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let succeeded = result.is_ok();
                let state = this
                    .changes_by_root
                    .get_mut(&root)
                    .expect("staging project state");
                if let Some(task) = state.staging.task.take() {
                    task.detach();
                }
                state.complete(result);
                if succeeded {
                    this.commit_state.update(cx, |commit, cx| {
                        commit.notify_workspace_changed(root.clone(), ChangeOrigin::Project, cx);
                    });
                    this.reload_open_live_diffs(cx);
                }
                this.publish_changes(&root, true, cx);
                this.start_stage_batch(root, cx);
                cx.notify();
            });
        }));
    }

    fn can_commit_changes(&self, cx: &App) -> bool {
        let Some(root) = self.root.as_ref() else {
            return false;
        };
        let commit = self.commit_state.read(cx);
        self.mode == ExplorerMode::Changes
            && !ssh_project::is_remote(root)
            && !self
                .changes_by_root
                .get(root)
                .is_some_and(ProjectChanges::busy)
            && !commit.is_committing()
            && !commit.is_acting()
            && self.changes_task.is_none()
            && self.changes.as_ref().is_some_and(|changes| {
                let changes = changes.read(cx);
                let has_staged = changes.staged_count() > 0 || commit.amend_last_commit();
                has_staged && !changes.has_conflicts()
            })
            && commit.draft_ready(root, cx)
    }

    fn commit_footer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let root = self.root.clone()?;
        let p = self.theme.palette();
        let (staged, has_conflicts) = self.changes.as_ref().map_or((0, false), |changes| {
            let changes = changes.read(cx);
            (changes.staged_count(), changes.has_conflicts())
        });
        let generating = self
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.is_commit_generating(&root, cx));
        let model_picker = self.bridge.as_ref().and_then(|bridge| {
            bridge.render_commit_model_picker(CommitFooterIds::PROJECT.model_picker, self.theme, cx)
        });
        render_commit_footer(
            &self.commit_state,
            CommitFooterProps {
                ids: CommitFooterIds::PROJECT,
                root,
                theme: self.theme,
                can_commit: self.can_commit_changes(cx),
                has_changes: staged > 0 || has_conflicts,
                generating,
                model_picker,
                bridge: self.bridge.clone(),
                outer_padding: px(8.),
                card_radius: px(12.),
                card_bg: p.workspace,
                max_editor_height: px(96.),
            },
            cx,
        )
    }

    fn load_commit(&mut self, id: String, cx: &mut Context<Self>) {
        let (Some(root), Some(graph)) = (self.root.clone(), self.graph.as_ref()) else {
            return;
        };
        let commit = id.clone();
        let job =
            match crate::async_job::Job::start(async move { git_project::details(&root, &commit).await }) {
                Ok(job) => job,
                Err(error) => {
                    graph.update(cx, |graph, cx| graph.set_details(&id, error, cx));
                    return;
                }
            };
        let graph = graph.downgrade();
        self.details_task = Some(cx.spawn(async move |_, cx| {
            let result = job.result().await;
            let _ = graph.update(cx, |graph, cx| match result {
                Ok(details) => graph.set_commit_details(details, cx),
                Err(error) => graph.set_details(&id, error, cx),
            });
        }));
    }

    fn open_diff(&mut self, mut diff: CommitDiff, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let existing = self.documents.iter().position(|document| {
            matches!(
                &document.view,
                DocumentView::Diff(open)
                    if open.commit == diff.commit
                        && open.base == diff.base
                        && open.path == diff.path
                        && open.stash_untracked == diff.stash_untracked
            )
        });
        if let Some(index) = existing
            && diff.base.is_none()
        {
            self.activate(index, cx);
            return;
        }
        let path = diff.path.clone();
        let id = existing.map_or_else(
            || {
                self.next_document_id += 1;
                self.next_document_id
            },
            |index| self.documents[index].id,
        );
        if let Some(index) = existing
            && let DocumentView::Diff(previous) = &self.documents[index].view
        {
            diff.card = previous.card.clone();
        }
        let task = match diff.load(root) {
            Ok(job) => Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    let mut revealed_line = None;
                    if let Some(document) =
                        this.documents.iter_mut().find(|document| document.id == id)
                        && let DocumentView::Diff(diff) = &mut document.view
                    {
                        diff.set_result(
                            result.unwrap_or_else(|error| Err(error.into())),
                            this.theme,
                            this.diff_style,
                            true,
                            cx,
                        );
                        revealed_line = diff
                            .card
                            .as_ref()
                            .and_then(|card| card.read(cx).primary_changed_line());
                    }
                    this.apply_pending_diff_reveal(id, revealed_line, cx);
                    cx.notify();
                });
            })),
            Err(error) => {
                diff.error = Some(error);
                None
            }
        };
        let document = Document {
            id,
            path,
            view: DocumentView::Diff(diff),
            _task: task,
        };
        if let Some(index) = existing {
            self.documents[index] = document;
            self.activate(index, cx);
        } else {
            self.documents.push(document);
            self.activate(self.documents.len() - 1, cx);
        }
    }

    /// Open one worktree layer of a changed file without leaving the explorer.
    fn open_worktree_diff(&mut self, path: String, staged: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let note = if staged { "已暂存" } else { "工作区" };
        if let Some(index) = self.documents.iter().position(|document| {
            matches!(
                &document.view,
                DocumentView::Diff(diff) if diff.commit == note && diff.path == path
            )
        }) {
            self.activate(index, cx);
            return;
        }
        let mut diff = CommitDiff::new(note.to_owned(), path.clone());
        self.next_document_id += 1;
        let id = self.next_document_id;
        let lookup = path.clone();
        let work = crate::async_job::Job::start(async move {
            let inventory = workspace_diff::inventory(&root)?;
            let source = inventory
                .sources
                .values()
                .find(|source| source.path.to_string_lossy() == lookup)
                .ok_or_else(|| "文件已不在变更列表中，请刷新后重试".to_owned())?;
            Ok(
                workspace_diff::load_with_options(&source.for_layer(staged), false)
                    .map(|change| change.lines()),
            )
        });
        let task = match work {
            Ok(job) => Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    let mut revealed_line = None;
                    if let Some(document) =
                        this.documents.iter_mut().find(|document| document.id == id)
                        && let DocumentView::Diff(diff) = &mut document.view
                    {
                        diff.set_result(
                            result.unwrap_or_else(|error| Err(error.into())),
                            this.theme,
                            this.diff_style,
                            true,
                            cx,
                        );
                        revealed_line = diff
                            .card
                            .as_ref()
                            .and_then(|card| card.read(cx).primary_changed_line());
                    }
                    this.apply_pending_diff_reveal(id, revealed_line, cx);
                    cx.notify();
                });
            })),
            Err(error) => {
                diff.error = Some(error);
                None
            }
        };
        self.documents.push(Document {
            id,
            path,
            view: DocumentView::Diff(diff),
            _task: task,
        });
        self.activate(self.documents.len() - 1, cx);
    }

    fn resolve_preview_path(&self, path: &str) -> String {
        let clean = gpui_glint::paths::display_path(path);
        match self.root.as_ref() {
            Some(root) if !ssh_project::is_remote(root) => {
                gpui_glint::paths::display_path(root.join(&clean))
            }
            Some(root) if !clean.starts_with("ssh://") && !clean.is_empty() => {
                let root_str = root.to_string_lossy();
                format!(
                    "{}/{}",
                    root_str.trim_end_matches('/'),
                    clean.trim_start_matches('/')
                )
            }
            _ => clean,
        }
    }

    fn open_from_diff(&mut self, path: &str, cx: &mut Context<Self>) {
        let full = self.resolve_preview_path(path);
        let matches_diff = |doc: &Document| {
            let DocumentView::Diff(diff) = &doc.view else {
                return false;
            };
            diff.path == path || self.resolve_preview_path(&diff.path) == full
        };
        let active_diff = self
            .active
            .and_then(|index| self.documents.get(index))
            .filter(|doc| matches_diff(doc));
        let matching_diff = active_diff.or_else(|| self.documents.iter().rev().find(|d| matches_diff(d)));
        if let Some(doc) = matching_diff
            && let DocumentView::Diff(diff) = &doc.view
        {
            if let Some(card) = &diff.card {
                let line = card.read(cx).primary_changed_line();
                self.pending_diff_reveal = None;
                self.open_at(full, line, cx);
                return;
            }
            self.pending_diff_reveal = Some((doc.id, full.clone()));
            self.open_at(full, None, cx);
            return;
        }
        self.pending_diff_reveal = None;
        self.open(full, cx);
    }

    fn apply_pending_diff_reveal(
        &mut self,
        diff_doc_id: u64,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some((pending_id, target_path)) = self.pending_diff_reveal.as_ref() else {
            return;
        };
        if *pending_id != diff_doc_id {
            return;
        }
        let target_path = target_path.clone();
        self.pending_diff_reveal = None;
        let Some(line) = line else {
            return;
        };
        if let Some(doc) = self.documents.iter().find(|doc| {
            doc.path == target_path && matches!(doc.view, DocumentView::File(_))
        }) && let DocumentView::File(view) = &doc.view
        {
            view.update(cx, |view, cx| view.reveal_line(line, cx));
        }
    }

    fn open_conflict(&mut self, path: String, label: String, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if let Some(index) = self.documents.iter().position(|document| {
            document.path == path && matches!(document.view, DocumentView::Conflict { .. })
        }) {
            if let DocumentView::Conflict {
                editor,
                error: None,
                scroll,
            } = &self.documents[index].view
            {
                if let Some(view) = editor.clone() {
                    let scroll = scroll.clone();
                    view.update(cx, |view, cx| view.reveal_now(scroll, cx));
                }
                self.activate(index, cx);
                return;
            }
            self.close(index, cx);
        }

        self.next_document_id += 1;
        let id = self.next_document_id;
        let scroll = ScrollHandle::new();
        let work_root = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::merge_conflicts::load_file(&work_root, &label) });
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let Some(document) = this.documents.iter_mut().find(|document| document.id == id)
                else {
                    return;
                };
                let DocumentView::Conflict {
                    editor,
                    error,
                    scroll,
                } = &mut document.view
                else {
                    return;
                };
                match result {
                    Ok(file) => {
                        let bridge = this.bridge.clone();
                        let scroll_handle = scroll.clone();
                        let view = cx.new(|cx| {
                            let mut view = ConflictView::new(file, root, bridge, this.theme, cx)
                                .standalone(true);
                            view.reveal(scroll_handle, 0, cx);
                            view
                        });
                        cx.subscribe(&view, move |this, _, _: &ConflictResolved, cx| {
                            this.refresh_changes(cx);
                        })
                        .detach();
                        *editor = Some(view);
                    }
                    Err(reason) => *error = Some(reason),
                }
                cx.notify();
            });
        });
        self.documents.push(Document {
            id,
            path,
            view: DocumentView::Conflict {
                editor: None,
                error: None,
                scroll,
            },
            _task: Some(task),
        });
        self.activate(self.documents.len() - 1, cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.definition_task = None;
        self.clear_definition_hover(cx);
        self.definition_error = None;
        self.servers.clear();
        self.warm_definitions(cx);
        self.directories.clear();
        let path = if ssh_project::is_remote(&root) {
            match ssh_project::Remote::from_path(&root) {
                Ok(remote) => remote.directory,
                Err(_) => return,
            }
        } else {
            root.to_string_lossy().into_owned()
        };
        self.tree.update(cx, |view, cx| {
            view.cancel_directory_requests(cx);
            view.set_theme(self.theme, cx);
            view.set_loading(path.clone(), cx);
        });
        self.refresh_tree_git_status(cx);
        self.reload_open_documents(cx);
        let target = Target {
            root: Some(root.clone()),
            path,
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                this.tree.update(cx, |view, cx| match result {
                    Ok((path, parent, Loaded::Directory(entries, _))) => {
                        view.set_directory(path, parent, entries, cx)
                    }
                    Err(error) => view.set_error(error, cx),
                    _ => view.set_error("项目目录不可用".into(), cx),
                });
                if let Some(index) = this
                    .active
                    .filter(|index| matches!(this.documents[*index].view, DocumentView::File(_)))
                {
                    this.tree.update(cx, |view, cx| {
                        view.set_selected_path(this.documents[index].path.clone(), cx)
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_status_breadcrumb_directory(&mut self, dir_path: String, cx: &mut Context<Self>) {
        let resolved = self.resolve_preview_path(&dir_path);
        let target = Target {
            root: self.root.clone(),
            path: resolved,
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        cx.spawn(async move |weak, cx| {
            let result = work.await.and_then(|(_, _, data)| match data {
                Loaded::Directory(entries, _) => Ok(entries),
                _ => Err("目录不可用".into()),
            });
            let _ = weak.update(cx, |this, cx| {
                this.status_breadcrumb.update(cx, |breadcrumb, cx| match result {
                    Ok(entries) => breadcrumb.set_directory_entries(dir_path, entries, cx),
                    Err(error) => breadcrumb.set_directory_error(dir_path, error, cx),
                });
            });
        })
        .detach();
    }

    fn expand(&mut self, path: String, request: u64, cx: &mut Context<Self>) {
        self.refresh_tree_git_status(cx);
        let target = Target {
            root: self.root.clone(),
            path: path.clone(),
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await.and_then(|(_, _, data)| match data {
                Loaded::Directory(entries, truncated) => Ok((entries, truncated)),
                _ => Err("目录不可用".into()),
            });
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.directories.remove(&request) {
                    task.detach();
                }
                this.tree.update(cx, |view, cx| {
                    view.set_directory_children(path, request, result, cx)
                });
            });
        });
        self.directories.insert(request, task);
    }

    fn format_file(
        &mut self,
        path: &str,
        editor: &Entity<gpui_glint::components::CodeCard>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root))
        else {
            return;
        };
        let Some(command) = self.tools.formatter(Path::new(path)) else {
            return;
        };
        let source = editor.read(cx).content().to_owned();
        let editor = editor.downgrade();
        let job = crate::async_job::Job::start(language_tools::format(
            command.to_vec(),
            root,
            path.to_owned(),
            source.clone(),
        ));
        self.definition_error = None;
        self.format_task = Some(cx.spawn(async move |weak, cx| {
            let result = match job {
                Ok(job) => job.result().await,
                Err(error) => Err(error),
            };
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.format_task.take() {
                    task.detach();
                }
                match result {
                    Ok(text) => {
                        let _ = editor.update(cx, |editor, cx| {
                            if editor.content() == source {
                                editor.apply_formatted(text, cx);
                            } else {
                                this.definition_error = Some("内容已修改，已忽略格式化结果".into());
                            }
                        });
                    }
                    Err(error) => this.definition_error = Some(format!("格式化失败：{error}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open(&mut self, path: String, cx: &mut Context<Self>) {
        self.open_at(path, None, cx);
    }

    pub fn set_diff_style(
        &mut self,
        style: gpui_glint::components::DiffStyle,
        cx: &mut Context<Self>,
    ) {
        if self.diff_style != style {
            self.diff_style = style;
            for document in &self.documents {
                if let DocumentView::Diff(diff) = &document.view
                    && let Some(card) = &diff.card
                {
                    card.update(cx, |card, cx| card.set_diff_style(style, cx));
                }
            }
            cx.notify();
        }
    }

    pub fn set_toc_style(
        &mut self,
        style: gpui_glint::components::DocumentTocStyle,
        cx: &mut Context<Self>,
    ) {
        if self.toc_style != style {
            self.toc_style = style;
            for document in &self.documents {
                if let DocumentView::File(view) = &document.view {
                    view.update(cx, |view, cx| view.set_toc_style(style, cx));
                }
            }
            cx.notify();
        }
    }

    pub fn set_md_content_width(
        &mut self,
        width: gpui_glint::components::DocumentContentWidth,
        cx: &mut Context<Self>,
    ) {
        if self.md_content_width != width {
            self.md_content_width = width;
            for document in &self.documents {
                if let DocumentView::File(view) = &document.view {
                    view.update(cx, |view, cx| view.set_content_width(width, cx));
                }
            }
            cx.notify();
        }
    }

    pub fn open_search_result(
        &mut self,
        path: String,
        line: Option<usize>,
        query: String,
        cx: &mut Context<Self>,
    ) {
        self.open_at(path, line, cx);
        if let Some(index) = self.active
            && let DocumentView::File(view) = &self.documents[index].view
        {
            view.update(cx, |view, cx| view.set_document_search(query, line, cx));
        }
    }

    fn location(&self, cx: &App) -> Option<Location> {
        let document = self.documents.get(self.active?)?;
        let DocumentView::File(view) = &document.view else {
            return None;
        };
        let (line, column) = view.read(cx).navigation_position(cx);
        Some(Location {
            path: document.path.clone(),
            line,
            column,
        })
    }

    pub fn navigate_history(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(current) = self.location(cx) else {
            return;
        };
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        while let Some(target) = from.pop() {
            if target == current {
                continue;
            }
            to.push(current);
            self.restore_location(target, cx);
            break;
        }
    }

    fn restore_location(&mut self, target: Location, cx: &mut Context<Self>) {
        self.show_file(target.path, None, cx);
        if let Some(index) = self.active
            && let DocumentView::File(view) = &self.documents[index].view
        {
            view.update(cx, |view, cx| {
                view.restore_position(target.line, target.column, cx)
            });
        }
    }

    pub fn open_reference(
        &mut self,
        path: String,
        line: usize,
        column: usize,
        cx: &mut Context<Self>,
    ) {
        let target = Location { path, line, column };
        if let Some(origin) = self.location(cx)
            && origin != target
        {
            self.record_origin(origin);
        }
        self.restore_location(target, cx);
    }

    pub fn open_at(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        self.open_at_range(path, line, None, cx);
    }

    pub fn open_at_range(
        &mut self,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.jump_from_range(self.location(cx), path, line, end_line, cx);
    }

    fn jump_from(
        &mut self,
        origin: Option<Location>,
        path: String,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.jump_from_range(origin, path, line, None, cx);
    }

    fn jump_from_range(
        &mut self,
        origin: Option<Location>,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(origin) = origin
            && (origin.path != path || line.is_some_and(|line| line != origin.line))
        {
            self.record_origin(origin);
        }
        self.show_file_range(path, line, end_line, cx);
    }

    fn record_origin(&mut self, origin: Location) {
        self.forward.clear();
        if self.back.last() != Some(&origin) {
            self.back.push(origin);
            if self.back.len() > 200 {
                self.back.remove(0);
            }
        }
    }

    fn show_file(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        self.show_file_range(path, line, None, cx);
    }

    fn show_file_range(
        &mut self,
        path: String,
        line: Option<usize>,
        end_line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let same_path = |existing: &str| {
            if existing == path {
                return true;
            }
            if cfg!(windows) {
                existing.replace('/', "\\").eq_ignore_ascii_case(&path.replace('/', "\\"))
            } else {
                false
            }
        };
        if let Some(index) = self.documents.iter().position(|document| {
            same_path(&document.path) && matches!(document.view, DocumentView::File(_))
        }) {
            self.activate(index, cx);
            if let Some(line) = line
                && let DocumentView::File(view) = &self.documents[index].view
            {
                view.update(cx, |view, cx| {
                    view.reveal_line_range(line, end_line.unwrap_or(line), cx)
                });
            }
            return;
        }
        let owner = cx.weak_entity();
        let local = self
            .root()
            .is_some_and(|root| !ssh_project::is_remote(root));
        let view = cx.new(|cx| {
            let preview = FilePreview::new(cx)
                .editable(true)
                .history_action(true)
                .quote_label("交给 Agent 修改");
            if !local {
                return preview;
            }
            let preview_id = cx.entity_id();
            preview.on_symbol(move |action, source, offset, cx| {
                let owner = owner.clone();
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |files, cx| {
                        let Some(index) = files.active else { return };
                        let document = &files.documents[index];
                        let DocumentView::File(view) = &document.view else {
                            return;
                        };
                        if view.entity_id() != preview_id {
                            return;
                        }
                        let symbol =
                            Self::symbol(view.clone(), document.path.clone(), source, offset);
                        files.handle_symbol_action(action, symbol, None, cx);
                    });
                });
            })
        });
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, preview, event: &FilePreviewEvent, cx| {
            match event {
                FilePreviewEvent::QuoteRequested { path, selection } => {
                    if let Some(project) = &this.root
                        && let Some(index) = this.active
                        && matches!(&this.documents[index].view, DocumentView::File(view) if *view == preview)
                    {
                        cx.emit(ProjectExcerpt {
                            project: project.clone(),
                            path: path.clone(),
                            selection: selection.clone(),
                        });
                    }
                }
                FilePreviewEvent::HistoryRequested { path } => {
                    this.show_file_history(path.clone(), cx);
                }
                FilePreviewEvent::FormatRequested { path, editor } => {
                    this.format_file(path, editor, cx);
                }
                FilePreviewEvent::SaveRequested { path, content } => {
                    let save_path = std::path::PathBuf::from(path);
                    this.record_local_history_save(&save_path, content);
                    let content = content.clone();
                    let preview_weak = preview.downgrade();
                    let work = cx.background_executor().spawn(async move {
                        std::fs::write(&save_path, content.as_bytes()).map_err(|e| e.to_string())?;
                        Ok::<_, String>(content)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(saved) = work.await {
                            let _ = preview_weak.update(cx, |v, cx| v.mark_saved(&saved, cx));
                            let _ = weak.update(cx, |this, cx| this.refresh_changes(cx));
                        }
                    })
                    .detach();
                }
                FilePreviewEvent::ContentWidthChanged(width) => {
                    this.set_md_content_width(*width, cx);
                }
                FilePreviewEvent::TocStyleChanged(style) => {
                    let style = *style;
                    this.set_toc_style(style, cx);
                    if let Some(bridge) = this.bridge.clone() {
                        cx.defer(move |cx| bridge.on_toc_style_changed(style, cx));
                    }
                }
                _ => {}
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.set_external_formatter(self.external_formatter(&path), cx);
            view.set_theme(self.theme, cx);
            view.set_toc_style(self.toc_style, cx);
            view.set_content_width(self.md_content_width, cx);
            view.set_loading(path.clone(), cx);
            view.set_standalone(true, cx);
            view.set_content_only(true, cx);
            view.set_expanded(true, cx);
            if let Some(line) = line {
                view.reveal_line_range(line, end_line.unwrap_or(line), cx);
            }
        });
        self.refresh_tree_git_status(cx);
        let target = Target {
            root: self.root.clone(),
            path: path.clone(),
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        let document_view = view.downgrade();
        let blame_root = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root));
        let task = cx.spawn(async move |_, cx| {
            let result = work.await;
            let _ = document_view.update(cx, |view, cx| match result {
                Ok((path, parent, Loaded::Fallback(source, binary))) => {
                    view.set_fallback(path, parent, source.fallback(binary), cx)
                }
                Ok((path, parent, Loaded::File(content))) => {
                    let language = std::path::Path::new(&path)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("text")
                        .to_owned();
                    let blame_target = (!path.is_empty()).then(|| (path.clone(), content.clone()));
                    view.set_file(path, parent, language, content, cx);
                    if let Some((path, content)) = blame_target
                        && let Some(root) = blame_root.clone()
                        && let Ok(job) =
                            crate::async_job::Job::start(
                                async move { git_project::blame(&root, &path).await },
                            )
                    {
                        let weak = cx.weak_entity();
                        cx.spawn(async move |_, cx| {
                            if let Ok(notes) = job.result().await {
                                let notes = notes.into_iter().map(Into::into).collect();
                                let _ = weak.update(cx, |view, cx| {
                                    view.set_line_annotations(&content, notes, cx)
                                });
                            }
                        })
                        .detach();
                    }
                }
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Photo(bytes))) => view.set_photo(path, parent, bytes, cx),
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Pdf(bytes))) => view.set_pdf(path, parent, bytes, cx),
                #[cfg(target_os = "macos")]
                Ok((_, parent, Loaded::LocalPhoto(path))) => view.set_local_photo(path, parent, cx),
                #[cfg(target_os = "macos")]
                Ok((_, parent, Loaded::LocalPdf(path))) => view.set_local_pdf(path, parent, cx),
                Ok((path, parent, Loaded::Image(bytes))) => view.set_image(
                    path,
                    parent,
                    std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)),
                    cx,
                ),
                Err(error) => view.set_error(error, cx),
                _ => view.set_error("请从目录树选择文件".into(), cx),
            });
        });
        self.next_document_id += 1;
        self.documents.push(Document {
            id: self.next_document_id,
            path,
            view: DocumentView::File(view),
            _task: Some(task),
        });
        self.activate(self.documents.len() - 1, cx);
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if !visible {
            self.tab_menu = None;
            self.change_menu = None;
            self.explorer_resize = None;
            self.clear_definition_hover(cx);
            self.definition_task = None;
            self.definition_error = None;
        }
        self.update_active_previews(cx);
        self.sync_changes_watcher(cx);
        if visible {
            self.reload_open_documents(cx);
            if self.mode == ExplorerMode::Changes {
                self.refresh_changes_inner(true, cx);
            } else {
                self.refresh_tree_git_status(cx);
            }
        }
    }

    fn update_active_previews(&self, cx: &mut Context<Self>) {
        for (index, document) in self.documents.iter().enumerate() {
            if let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| {
                    view.set_active(self.visible && self.active == Some(index), cx)
                });
            }
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.tree.update(cx, |view, cx| view.set_theme(theme, cx));
        self.status_breadcrumb
            .update(cx, |b, cx| b.set_theme(theme, cx));
        self.search
            .input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        if let Some(graph) = &self.graph {
            graph.update(cx, |graph, cx| graph.set_theme(theme, cx));
        }
        if let Some(changes) = &self.changes {
            changes.update(cx, |changes, cx| changes.set_theme(theme, cx));
        }
        for document in &self.documents {
            match &document.view {
                DocumentView::File(view) => view.update(cx, |view, cx| view.set_theme(theme, cx)),
                DocumentView::Diff(diff) => {
                    if let Some(view) = &diff.fallback {
                        view.update(cx, |view, cx| view.set_theme(theme, cx));
                    }
                    if let Some(card) = &diff.card {
                        card.update(cx, |card, cx| card.set_theme(theme, cx));
                    }
                }
                DocumentView::Conflict { editor, .. } => {
                    if let Some(editor) = editor {
                        editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
                    }
                }
            }
        }
        cx.notify();
    }
}

impl Render for ProjectFiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_context = cx.entity().downgrade();
        let tabs =
            gpui_glint::components::ClosableTabs::new(self.documents.iter().map(|document| {
                let name = std::path::Path::new(&document.path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let file_icon = Icon::for_file_name(&name);
                let file_color = Icon::color_for_file_name(&name);
                match &document.view {
                    DocumentView::File(view) => {
                        let dirty = view.read(cx).is_dirty(cx);
                        let mut tab = gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(file_icon)
                            .modified(dirty);
                        if let Some(color) = file_color {
                            tab = tab.icon_color(color);
                        }
                        tab
                    }
                    DocumentView::Conflict { .. } => {
                        gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(Icon::GitConflict)
                            .icon_color(self.theme.color(0xd9342b))
                            .badge("冲突")
                    }
                    DocumentView::Diff(diff) => {
                        let badge: String = if diff.stash_untracked.is_some() {
                            diff.commit.clone()
                        } else if diff.base.is_some() {
                            "分支".into()
                        } else if diff.commit == "工作区" {
                            "Diff".into()
                        } else if diff.commit == "已暂存" {
                            "暂存".into()
                        } else {
                            diff.commit.chars().take(7).collect()
                        };
                        let mut tab = gpui_glint::components::ClosableTab::new(document.id, name)
                            .icon(file_icon)
                            .badge(badge);
                        if let Some(color) = file_color {
                            tab = tab.icon_color(color);
                        }
                        tab
                    }
                }
            }))
            .variant(gpui_glint::components::ClosableTabsVariant::DocumentPill)
            .selected(self.active.map(|index| self.documents[index].id))
            .theme(self.theme)
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, _, cx| {
                let _ = weak_select.update(cx, |this, cx| {
                    if let Some(index) =
                        this.documents.iter().position(|document| document.id == id)
                    {
                        if matches!(this.documents[index].view, DocumentView::File(_)) {
                            this.open(this.documents[index].path.clone(), cx);
                        } else {
                            this.activate(index, cx);
                        }
                    }
                });
            })
            .on_close(move |id, _, cx| {
                let _ = weak_close.update(cx, |this, cx| {
                    if let Some(index) =
                        this.documents.iter().position(|document| document.id == id)
                    {
                        this.close(index, cx);
                    }
                });
            })
            .on_context(move |tab, position, window, cx| {
                let _ = weak_context.update(cx, |this, cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    this.tab_menu = None;
                    if let Some(items) = this.tab_menu_entries(tab, cx)
                        && !open_context_popup(items, position, window, cx)
                    {
                        this.tab_menu = Some(DocumentTabMenu {
                            tab,
                            window: window.window_handle().window_id(),
                            position,
                            focus,
                        });
                    }
                    cx.notify();
                });
            });
        let document_pane = if let Some(index) = self.active {
            let document = &self.documents[index];
            match &document.view {
                DocumentView::File(view) => {
                    let is_dirty = view.read(cx).is_dirty(cx);
                    let save_view = view.clone();
                    let controls = view.update(cx, |view, cx| view.document_controls(cx));
                    let status = self
                        .definition_error
                        .as_deref()
                        .or(self.format_task.as_ref().map(|_| "正在格式化…"))
                        .or(self.definition_task.as_ref().map(|_| "正在查找定义…"));
                    let can_back = !self.back.is_empty();
                    let can_forward = !self.forward.is_empty();
                    let split_enabled =
                        crate::settings::active_feature_toggles(cx).split_editor;
                    let split_active = self.split_pane.is_some();
                    let active_path_for_split = document.path.clone();
                    tabs.trailing(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when_some(status, |row, status| {
                                row.child(
                                    gpui_glint::components::Tooltip::new(
                                        div()
                                            .max_w(px(240.))
                                            .truncate()
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text_muted))
                                            .child(status.to_owned()),
                                        status.to_owned(),
                                    )
                                    .theme(self.theme)
                                    .render(cx),
                                )
                            })
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-nav-back")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .opacity(if can_back { 1. } else { 0.35 })
                                        .when(can_back, |btn| {
                                            btn.cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.navigate_history(false, cx);
                                                }))
                                        })
                                        .child("←"),
                                    "后退 (Alt+←)",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-nav-forward")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .opacity(if can_forward { 1. } else { 0.35 })
                                        .when(can_forward, |btn| {
                                            btn.cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.navigate_history(true, cx);
                                                }))
                                        })
                                        .child("→"),
                                    "前进 (Alt+→)",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .child(
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-file-symbol-outline")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_symbol_outline_picker(window, cx);
                                        }))
                                        .child("符号"),
                                    "文件符号大纲 (Ctrl+F12)",
                                )
                                .theme(self.theme)
                                .render(cx),
                            )
                            .child({
                                let (errs, warns) = self.lsp_ui.diagnostics.counts();
                                let problems_open = self.lsp_ui.problems_open;
                                let label = if errs > 0 || warns > 0 {
                                    format!("问题 {errs}/{warns}")
                                } else {
                                    "问题".to_owned()
                                };
                                let color = if errs > 0 {
                                    0xef4444
                                } else if warns > 0 {
                                    0xf59e0b
                                } else if problems_open {
                                    p.accent
                                } else {
                                    p.text_muted
                                };
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-problems-toggle")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(color))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.lsp_ui.problems_open = !this.lsp_ui.problems_open;
                                            cx.notify();
                                        }))
                                        .child(label),
                                    "切换 LSP 诊断问题面板",
                                )
                                .theme(self.theme)
                                .render(cx)
                            })
                            .child({
                                let test_count = self
                                    .active_file_tests(cx)
                                    .map(|(_, t)| t.len())
                                    .unwrap_or(0);
                                let test_open = self.p2.test_panel_open;
                                let label = if test_count > 0 {
                                    format!("单测({test_count})")
                                } else {
                                    "单测".to_owned()
                                };
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-tests-toggle")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(if test_open || test_count > 0 {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.p2.test_panel_open = !this.p2.test_panel_open;
                                            cx.notify();
                                        }))
                                        .child(label),
                                    "切换单测运行器面板",
                                )
                                .theme(self.theme)
                                .render(cx)
                            })
                            .child({
                                let blame_on = self.p2.blame_enabled;
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-blame-toggle")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(if blame_on {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_git_blame(cx);
                                        }))
                                        .child("Blame"),
                                    "开关行内 Git Blame（悬停行查看提交详情）",
                                )
                                .theme(self.theme)
                                .render(cx)
                            })
                            .child({
                                let branch_open = self.branch_history.branch_panel_open;
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-branch-manager-toggle")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(if branch_open {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_branch_panel(cx);
                                        }))
                                        .child("分支"),
                                    "分支创建、合并、Rebase、Cherry-pick 与 Push/Pull",
                                )
                                .theme(self.theme)
                                .render(cx)
                            })
                            .child({
                                let hist_open = self.branch_history.history_panel_open;
                                gpui_glint::components::Tooltip::new(
                                    div()
                                        .id("project-local-history-toggle")
                                        .px_1p5()
                                        .py(px(3.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(if hist_open {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_local_history_panel(cx);
                                        }))
                                        .child("历史"),
                                    "打开独立于 Git 的 Local History 快照对比与回滚",
                                )
                                .theme(self.theme)
                                .render(cx)
                            })
                            .when_some(
                                self.active_line_blame(cx)
                                    .filter(|b| !b.is_uncommitted())
                                    .cloned(),
                                |row, blame| {
                                    let commit = blame.commit.clone();
                                    let short = blame.short_commit.clone();
                                    let author = blame.author.clone();
                                    row.child(
                                        gpui_glint::components::Tooltip::new(
                                            div()
                                                .id("project-blame-commit-jump")
                                                .px_1p5()
                                                .py(px(3.))
                                                .rounded(px(5.))
                                                .cursor_pointer()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .hover(|s| {
                                                    s.bg(rgb(p.surface_subtle))
                                                        .text_color(rgb(p.accent))
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.load_commit(commit.clone(), cx);
                                                }))
                                                .child(format!("{short} · {author}")),
                                            "点击打开该行对应的 Commit Diff",
                                        )
                                        .theme(self.theme)
                                        .render(cx),
                                    )
                                },
                            )
                            .when(split_enabled, |row| {
                                row.child(
                                    gpui_glint::components::Tooltip::new(
                                        div()
                                            .id("project-file-split-toggle")
                                            .px_1p5()
                                            .py(px(3.))
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(rgb(if split_active {
                                                p.accent
                                            } else {
                                                p.text_muted
                                            }))
                                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.split_pane.is_some() {
                                                    this.close_split_pane(cx);
                                                } else {
                                                    this.split_file_right(
                                                        active_path_for_split.clone(),
                                                        cx,
                                                    );
                                                }
                                            }))
                                            .child(if split_active { "关分屏" } else { "分屏" }),
                                        if split_active {
                                            "关闭右侧分屏"
                                        } else {
                                            "向右拆分编辑器"
                                        },
                                    )
                                    .theme(self.theme)
                                    .render(cx),
                                )
                            })
                            .when(is_dirty, |row| {
                                row.child(
                                    Button::new("保存")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Tinted)
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(|| "project-file-save".into())
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            save_view.update(cx, |view, cx| view.request_save(cx));
                                        })),
                                )
                            })
                            .child(controls),
                    )
                    .content(
                        document.id,
                        div()
                            .size_full()
                            .min_h_0()
                            .id("project-file-preview")
                            .debug_selector(|| "project-file-preview".into())
                            .on_mouse_move(cx.listener(
                                |this, event: &gpui::MouseMoveEvent, _, cx| {
                                    this.last_mouse_position = Some(event.position);
                                    if event.dragging() {
                                        this.clear_definition_hover(cx);
                                        this.cancel_mouse_hover_doc(true, cx);
                                    } else {
                                        this.update_definition_hover(
                                            event.position,
                                            event.modifiers,
                                            cx,
                                        );
                                        this.schedule_mouse_hover_doc(
                                            event.position,
                                            event.modifiers,
                                            cx,
                                        );
                                    }
                                },
                            ))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if !hovered {
                                    this.clear_definition_hover(cx);
                                    this.cancel_mouse_hover_doc(false, cx);
                                }
                            }))
                            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                                this.clear_definition_hover(cx);
                                this.cancel_mouse_hover_doc(true, cx);
                            }))
                            .capture_any_mouse_down(cx.listener(|this, event, _, cx| {
                                this.jump_to_go_definition(event, cx);
                            }))
                            .child(view.clone()),
                    )
                    .render()
                }
                DocumentView::Conflict {
                    editor,
                    error,
                    scroll: _,
                } => {
                    let content = div()
                        .id("project-conflict-editor")
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .children(editor.clone())
                        .when_some(error.clone(), |body, error| {
                            body.child(div().p_3().child(error))
                        })
                        .when(editor.is_none() && error.is_none(), |body| {
                            body.child(
                                div().p_4().child(
                                    Skeleton::new("project-conflict-loading")
                                        .lines(5)
                                        .theme(self.theme),
                                ),
                            )
                        });
                    tabs.content(document.id, content).render()
                }
                DocumentView::Diff(diff) => {
                    let context_bar = self.diff_context_bar(diff, cx);
                    self.sync_diff_hunks(diff, cx);
                    let content = div()
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(context_bar)
                        .when_some(diff.card.clone(), |body, card| body.child(card))
                        .when_some(diff.fallback.clone(), |body, view| body.child(view))
                        .when_some(diff.error.clone(), |body, error| {
                            body.child(div().p_3().child(error))
                        })
                        .when(
                            diff.card.is_none() && diff.error.is_none() && diff.fallback.is_none(),
                            |body| {
                                body.child(
                                    div().p_4().child(
                                        Skeleton::new("project-commit-diff-loading")
                                            .lines(12)
                                            .height(12.)
                                            .gap(14.)
                                            .theme(self.theme),
                                    ),
                                )
                            },
                        );
                    tabs.content(document.id, content).render()
                }
            }
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.text_muted))
                .child(match self.mode {
                    ExplorerMode::Graph => "选择提交中的文件以查看差异",
                    ExplorerMode::Changes => "点击左侧文件查看未提交的差异",
                    ExplorerMode::Search => "从左侧搜索结果打开文件并定位",
                    ExplorerMode::Tree => "从左侧目录树打开文件",
                })
        };
        let weak = cx.entity().downgrade();
        let segments = SegmentedControl::new([
            SegmentOption::new("")
                .icon(Icon::Folders)
                .tooltip("文件目录")
                .debug_selector("project-directory-segment"),
            SegmentOption::new("")
                .icon(Icon::Search)
                .tooltip("项目搜索")
                .debug_selector("project-search-segment"),
            SegmentOption::new("")
                .icon(Icon::Workflow)
                .tooltip("Git Graph")
                .debug_selector("project-git-graph-segment"),
            SegmentOption::new("")
                .icon(Icon::GitBranch)
                .tooltip("变更")
                .status_dot(self.has_git_changes.then_some(p.accent))
                .debug_selector("project-git-changes-segment"),
        ])
        .id("project-explorer-mode")
        .compact()
        .selected(self.mode.index())
        .theme(self.theme)
        .on_change(move |index, window, cx| {
            let _ = weak.update(cx, |this, cx| match ExplorerMode::from_index(index) {
                ExplorerMode::Search => this.show_search(Some(window), cx),
                ExplorerMode::Graph => this.show_git_graph(cx),
                ExplorerMode::Changes => this.show_changes(cx),
                ExplorerMode::Tree => {
                    this.mode = ExplorerMode::Tree;
                    if this.tree_refresh_pending {
                        this.tree_refresh_pending = false;
                        this.refresh_tree_silent(cx);
                    }
                    if let Some(path) = this
                        .active
                        .and_then(|index| this.documents.get(index))
                        .filter(|doc| matches!(doc.view, DocumentView::File(_)))
                        .map(|doc| doc.path.clone())
                    {
                        this.tree.update(cx, |view, cx| view.set_selected_path(path, cx));
                    }
                    cx.notify();
                }
            });
        })
        .render_with_tooltips(cx);
        let navigation = match self.mode {
            ExplorerMode::Search => Some(self.search_sidebar_panel(cx)),
            ExplorerMode::Graph => self.graph.clone().map(IntoElement::into_any_element),
            ExplorerMode::Changes => self.changes.clone().map(IntoElement::into_any_element),
            ExplorerMode::Tree => Some(self.tree.clone().into_any_element()),
        };
        let weak = cx.entity().downgrade();
        let islands = self.theme.is_jetbrains_islands();
        let island_border = gpui::rgba(self.theme.glass_line());
        let explorer_width = self
            .explorer_width
            .clamp(EXPLORER_MIN_WIDTH, self.explorer_maximum.get());
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                let primary = mods.platform || mods.control;
                if mods.alt && !mods.control && !mods.platform && !mods.shift {
                    if key == "left" {
                        this.navigate_history(false, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if key == "right" {
                        this.navigate_history(true, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("e") {
                    this.open_recent_files_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if (primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f12"))
                    || (primary && mods.shift && !mods.alt && key.eq_ignore_ascii_case("o"))
                {
                    this.open_symbol_outline_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f2") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Rename,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if mods.alt && !primary && !mods.shift && key == "enter" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::CodeAction,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("q") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Hover,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("p") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::SignatureHelp,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key == "space" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Completion,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if key == "escape"
                    && (this.lsp_ui.info_popup.is_some()
                        || this.lsp_ui.completion_popup.is_some()
                        || this.lsp_ui.code_action_popup.is_some()
                        || this.lsp_ui.rename_modal.is_some())
                {
                    this.lsp_ui.clear_overlays();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(false, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(true, cx);
                    cx.stop_propagation();
                }),
            )
            .on_children_prepainted(move |bounds, _, cx| {
                let available: f32 = bounds
                    .iter()
                    .take(3)
                    .map(|bounds| f32::from(bounds.size.width))
                    .sum();
                let maximum = (available - DOCUMENT_MIN_WIDTH - EXPLORER_DIVIDER_WIDTH)
                    .clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH);
                let _ = weak.update(cx, |this, cx| {
                    if this.explorer_maximum.replace(maximum) != maximum {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start, width)) = this.explorer_resize {
                    if event.dragging() {
                        this.explorer_width = (width + f32::from(event.position.x - start))
                            .clamp(EXPLORER_MIN_WIDTH, this.explorer_maximum.get());
                    } else {
                        this.explorer_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_y, height)) = this.git_log_resize {
                    if event.dragging() {
                        this.git_log_height = (height - f32::from(event.position.y - start_y))
                            .clamp(GIT_LOG_MIN_HEIGHT, GIT_LOG_MAX_HEIGHT);
                    } else {
                        this.git_log_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.explorer_resize = None;
                    this.git_log_resize = None;
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .when(self.show_explorer_panel(), |root| {
                use gpui::AnimationExt as _;
                let dragging = self.explorer_resize.is_some();
                let explorer_open = self.explorer_visible;
                let divider_w = if islands { 6. } else { EXPLORER_DIVIDER_WIDTH };
                let total_w = explorer_width + divider_w;
                let sidebar = div()
                    .h_full()
                    .min_h_0()
                    .flex_shrink_0()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "project-explorer-sidebar".into())
                            .w(px(explorer_width))
                            .h_full()
                            .min_h_0()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(islands, |el| {
                                el.rounded(px(10.))
                                    .border_1()
                                    .border_color(island_border)
                            })
                            .when(!islands, |el| el.rounded_tl(px(15.)))
                            .bg(rgb(p.panel))
                            .child(
                                div()
                                    .h(px(44.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .border_b_1()
                                    .border_color(rgb(if islands {
                                        self.theme.tokens().border_subtle
                                    } else {
                                        p.border
                                    }))
                                    .child(
                                        div()
                                            .debug_selector(|| "project-explorer-title".into())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child(self.mode.title()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .when(
                                                matches!(
                                                    self.mode,
                                                    ExplorerMode::Graph | ExplorerMode::Changes
                                                ),
                                                |actions| {
                                                    actions.child(
                                                        IconButton::new(Icon::Refresh, "刷新 Git")
                                                            .plain()
                                                            .theme(self.theme)
                                                            .render()
                                                            .debug_selector(|| {
                                                                "project-explorer-refresh".into()
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| match this.mode {
                                                                    ExplorerMode::Changes => {
                                                                        this.refresh_changes(cx)
                                                                    }
                                                                    _ => this.refresh_graph(cx),
                                                                },
                                                            )),
                                                    )
                                                },
                                            )
                                            .child(segments),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().children(navigation))
                            .when(self.mode == ExplorerMode::Changes, |column| {
                                column
                                    .children(self.stash_section(cx))
                                    .children(self.commit_footer(cx))
                            })
                            .when(islands, |el| el.child(island_corners(self.theme))),
                    )
                    .child(
                        div()
                            .id("project-explorer-resize")
                            .debug_selector(|| "project-explorer-resize".into())
                            .group("project-explorer-resize-group")
                            .w(px(divider_w))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(gpui::CursorStyle::ResizeLeftRight)
                            .child(
                                div()
                                    .h_full()
                                    .w(px(if dragging { 2. } else { 1. }))
                                    .when(dragging, |el| el.bg(rgb(p.accent)))
                                    .when(!dragging && !islands, |el| el.bg(rgb(p.border)))
                                    .group_hover("project-explorer-resize-group", move |style| {
                                        style.w(px(2.)).bg(rgb(p.accent))
                                    }),
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    this.explorer_resize = Some((event.position.x, explorer_width));
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                root.child(
                    div()
                        .overflow_hidden()
                        .h_full()
                        .flex_shrink_0()
                        .child(sidebar)
                        .with_animation(
                            if explorer_open {
                                "project-explorer-enter"
                            } else {
                                "project-explorer-exit"
                            },
                            gpui::Animation::new(Duration::from_millis(180))
                                .with_easing(gpui::ease_out_quint()),
                            move |view, t| {
                                let factor = if explorer_open { t } else { 1. - t };
                                view.w(px(total_w * factor))
                            },
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .when(islands, |row| row.gap(px(6.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .h_full()
                                    .when(islands, |el| {
                                        el.rounded(px(10.))
                                            .border_1()
                                            .border_color(island_border)
                                            .bg(rgb(p.workspace))
                                            .overflow_hidden()
                                    })
                                    .child(document_pane)
                                    .when(islands, |el| el.child(island_corners(self.theme))),
                            )
                            .children(self.render_split_pane(cx).map(|split| {
                                if islands {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h_0()
                                        .h_full()
                                        .rounded(px(10.))
                                        .border_1()
                                        .border_color(island_border)
                                        .bg(rgb(p.workspace))
                                        .overflow_hidden()
                                        .child(split)
                                        .child(island_corners(self.theme))
                                        .into_any_element()
                                } else {
                                    split.into_any_element()
                                }
                            })),
                    )
                    .children(self.render_problems_drawer(cx))
                    .children(self.render_notifications_drawer(cx))
                    .children(self.render_test_runner_drawer(cx))
                    .children(self.render_branch_manager_drawer(cx))
                    .children(self.render_local_history_drawer(cx))
                    .children({
                        let terminal = (!self.git_log_bottom)
                            .then(|| self.bottom_panel.take())
                            .flatten();
                        if terminal.is_none() && self.show_bottom_git_log() {
                            self.bottom_git_log_panel(cx).map(IntoElement::into_any_element)
                        } else {
                            terminal
                        }
                    }),
            ),
            )
            .when(!self.external_status_bar, |el| el.child(self.render_status_bar(cx)))
            .children(self.tab_context_menu(window, cx))
            .children(self.change_context_menu(window, cx))
            .children(self.stash_context_menu(cx))
            .children(self.change_action_dialog(cx))
            .children(self.render_quick_picker(cx))
            .children(self.render_lsp_overlays(cx))
    }
}


