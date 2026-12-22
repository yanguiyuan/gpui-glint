//! Project-page layout owns a persistent explorer and independently loaded documents.
mod bridge_adapter;
mod git_branch_history;
mod lifecycle;
mod lsp_ui;
mod navigation;
mod notifications;
mod p2_tools;
mod split;

use super::*;
use crate::edits_ui::{ConflictResolved, ConflictView};
use crate::file_preview::{Loaded, Target};
use crate::git_changes_ui::{
    ChangeMenuIds, ChangeOrigin, CommitFooterIds, CommitFooterProps, GitChangeFileAction,
    GitCommitEvent, GitCommitState, build_change_menu_entries, render_change_action_dialog,
    render_change_context_menu, render_commit_footer,
};
use crate::git_ui::CommitDiff;
use crate::lsp::{GoDefinitions, ProcessState, Server};
use crate::project_changes::{ChangeSnapshot, ProjectChanges, StageSelection};
use crate::shortcuts::DefinitionModifier;
use git_branch_history::BranchAndHistoryState;
use lsp_ui::LspUiState;
use navigation::QuickPickerState;
use notifications::{NotificationCenterState, ProjectNotificationLevel as NotificationLevel};
use p2_tools::P2ToolsState;
use split::SplitPane;
use gpui::EventEmitter;
use gpui_glint::components::{
    ChangeNavigation, ChangeNavigationEvent, CodeSelection, FilePreview, FilePreviewEvent,
    GitGraph, GitGraphEvent, PopupMenuAction, PopupMenuEntry, Skeleton,
    open_context_popup,
};
use std::{ops::Range, path::Path, time::Duration};

const EXPLORER_MIN_WIDTH: f32 = 240.;
const EXPLORER_MAX_WIDTH: f32 = 720.;
const DOCUMENT_MIN_WIDTH: f32 = 320.;
const EXPLORER_DIVIDER_WIDTH: f32 = 5.;
const GIT_LOG_DEFAULT_HEIGHT: f32 = 300.;
const GIT_LOG_MIN_HEIGHT: f32 = 160.;
const GIT_LOG_MAX_HEIGHT: f32 = 640.;
const GIT_LOG_DIVIDER_HEIGHT: f32 = 5.;

pub(super) struct ProjectExcerpt {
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
pub(super) enum ExplorerMode {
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

pub(super) struct ProjectFiles {
    pub(super) root: Option<PathBuf>,
    tree: Entity<FilePreview>,
    graph: Option<Entity<GitGraph>>,
    changes: Option<Entity<ChangeNavigation>>,
    pub(super) search: project_search_panel::SearchPanelState,
    status_breadcrumb: Entity<gpui_glint::components::PathBreadcrumb>,
    _status_breadcrumb_subscription: gpui::Subscription,
    pub(super) mode: ExplorerMode,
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
    /// The workspace that owns provider and prompt settings for the wand.
    owner: Option<gpui::WeakEntity<AgentWorkspace>>,
    /// Narrow IDE-to-Agent bridge decoupling editor/panel actions from `AgentWorkspace`.
    bridge: Option<glint_ide::bridge::AgentBridgeHandle>,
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
    pub(super) explorer_visible: bool,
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
        provider::Job::start(file_preview::load(target))?
            .result()
            .await
    } else {
        file_preview::load(target).await
    }
}

impl ProjectFiles {
    pub(super) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub(super) fn toggle_explorer(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn is_explorer_visible(&self) -> bool {
        self.explorer_visible
    }

    pub(super) fn language_tools(&self) -> &language_tools::Tools {
        &self.tools
    }

    pub(super) fn md_content_width(&self) -> gpui_glint::components::DocumentContentWidth {
        self.md_content_width
    }

    pub(super) fn has_git_changes(&self) -> bool {
        self.has_git_changes
    }

    pub(super) fn has_unsaved_files(&self, cx: &App) -> bool {
        self.documents.iter().any(|doc| {
            matches!(&doc.view, DocumentView::File(view) if view.read(cx).is_dirty(cx))
        })
    }

    pub(super) fn language_processes(&self) -> impl Iterator<Item = (&Server, ProcessState)> {
        self.servers
            .values()
            .map(|session| (&session.server, session.process_state()))
    }

    pub(super) fn set_language_tools(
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
            |this, _, event: &gpui_glint::components::PathBreadcrumbEvent, cx| {
                if let gpui_glint::components::PathBreadcrumbEvent::OpenPath(path) = event
                    && Path::new(path).is_file()
                {
                    this.open(path.clone(), cx);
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
            owner: None,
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

    #[allow(dead_code)]
    pub fn set_bridge(&mut self, bridge: glint_ide::bridge::AgentBridgeHandle) {
        self.bridge = Some(bridge);
    }

    pub fn set_owner(&mut self, owner: gpui::WeakEntity<AgentWorkspace>, cx: &mut Context<Self>) {
        if let Some(owner) = owner.upgrade() {
            cx.observe(&owner, |_, _, cx| cx.notify()).detach();
        }
        self.bridge = Some(bridge_adapter::WorkspaceAgentBridge::new(owner.clone()));
        self.owner = Some(owner);
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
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

    pub(super) fn show_git_graph(&mut self, cx: &mut Context<Self>) {
        self.mode = ExplorerMode::Graph;
        self.git_log_bottom = false;
        self.ensure_git_graph(cx);
        if let Some(graph) = &self.graph {
            graph.update(cx, |g, cx| g.set_horizontal(false, cx));
        }
        self.refresh_graph(cx);
        cx.notify();
    }

    pub(super) fn select_tree_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.tree.update(cx, |view, cx| {
            view.set_selected_path(path, cx);
        });
    }

    pub(super) fn show_file_history(&mut self, path: String, cx: &mut Context<Self>) {
        self.explorer_visible = true;
        self.mode = ExplorerMode::Graph;
        self.history_file = Some(path);
        self.history_file_paths.clear();
        self.history_limit = git_project::DEFAULT_HISTORY_LIMIT;
        self.ensure_git_graph(cx);
        self.refresh_graph(cx);
        cx.notify();
    }

    pub(super) fn refresh_graph(&mut self, cx: &mut Context<Self>) {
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
        let job = match provider::Job::start(async move {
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

    pub(super) fn show_changes(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn refresh_tree_git_status(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn refresh_tree_git_status_debounced(&mut self, cx: &mut Context<Self>) {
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
        if !crate::workbench_settings::active_feature_toggles(cx).git_auto_watch {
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

    pub(super) fn reload_open_documents(&mut self, cx: &mut Context<Self>) {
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
        let Ok(job) = provider::Job::start(async move {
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
                        let result = match inventory.as_ref() {
                            Some(Ok(inv)) => match inv
                                .sources
                                .values()
                                .find(|source| source.path.to_string_lossy() == path)
                            {
                                Some(source) => workspace_diff::load_with_options(
                                    &source.for_layer(staged),
                                    false,
                                )
                                .map(|change| change.lines()),
                                None => Ok(Vec::new()),
                            },
                            Some(Err(error)) => Err(workspace_diff::LoadError::Other(error.clone())),
                            None => Ok(Vec::new()),
                        };
                        results.push((id, result));
                    }
                    LiveDiffTarget::Branch { id, base, path } => {
                        let result = git_project::branch_file_diff(&work_root, &base, &path).await;
                        results.push((id, result));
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
                    for (id, result) in results {
                        if let Some(document) =
                            this.documents.iter_mut().find(|document| document.id == id)
                            && let DocumentView::Diff(diff) = &mut document.view
                        {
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

    pub(super) fn reload_open_clean_files(&mut self, cx: &mut Context<Self>) {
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
                        && let Ok(job) = provider::Job::start(async move {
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

    pub(super) fn refresh_changes(&mut self, cx: &mut Context<Self>) {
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
            .owner
            .as_ref()
            .and_then(|owner| {
                owner
                    .read_with(cx, |workspace: &AgentWorkspace, _| {
                        workspace.edits_ui.commit_generation.contains_key(&root)
                    })
                    .ok()
            })
            .unwrap_or(false);
        let model_picker = self.owner.as_ref().and_then(|owner| {
            let (label, options, value, open) = owner
                .read_with(cx, |workspace: &AgentWorkspace, _| {
                    (
                        workspace.commit_model_label(),
                        workspace.commit_model_options(),
                        workspace.commit_model_value(),
                        workspace.edits_ui.commit_model_open,
                    )
                })
                .ok()?;
            Some(commit_message::model_picker(
                CommitFooterIds::PROJECT.model_picker,
                self.theme,
                label,
                options,
                value,
                open,
                owner.clone(),
                |this: &mut AgentWorkspace, open| this.edits_ui.commit_model_open = open,
                |this: &mut AgentWorkspace, value, cx| this.choose_commit_model(value, cx),
            ))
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
                owner: self.owner.clone(),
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
            match provider::Job::start(async move { git_project::details(&root, &commit).await }) {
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
        let work = provider::Job::start(async move {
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
                        let owner = this.owner.clone();
                        let scroll_handle = scroll.clone();
                        let view = cx.new(|cx| {
                            let mut view = ConflictView::new(file, root, owner, this.theme, cx)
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
        let job = provider::Job::start(language_tools::format(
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

    fn definitions(&mut self, server: Server, path: &Path) -> Result<&GoDefinitions, String> {
        let root = self.root.clone().ok_or("项目目录不可用")?;
        let session = match self.servers.entry(server.extension.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(GoDefinitions::start(server, root, path.to_owned())?)
            }
        };
        Ok(session)
    }

    fn warm_definitions(&mut self, cx: &mut Context<Self>) {
        if !crate::workbench_settings::active_feature_toggles(cx).lsp_enabled {
            return;
        }
        if self
            .root()
            .is_some_and(|root| !ssh_project::is_remote(root))
            && let Some(index) = self.active
            && let document = &self.documents[index]
            && matches!(document.view, DocumentView::File(_))
            && let Some(server) = self.tools.server(Path::new(&document.path))
        {
            let path = PathBuf::from(&document.path);
            let _ = self.definitions(server, &path);
            self.ensure_diagnostics_poller(cx);
            self.push_diagnostics_to_active_editor(cx);
            self.sync_lsp_notifications(cx);
        }
        if self.p2.blame_enabled {
            self.refresh_active_git_blame(cx);
        }
    }

    fn definition_lookup(
        &mut self,
        path: String,
        source: SharedString,
        range: Range<usize>,
    ) -> Result<provider::Job<(String, usize)>, String> {
        let root = self.root.clone().ok_or("项目目录不可用")?;
        let ident = source[range.clone()].to_owned();
        let language_server = if let Some(server) = self.tools.server(Path::new(&path)) {
            let go = server.extension == "go";
            let job = self
                .definitions(server, Path::new(&path))
                .and_then(|session| session.lookup(path.clone(), source, range.start));
            if go {
                return job;
            }
            job.ok()
        } else {
            None
        };
        provider::Job::start(async move {
            if let Some(job) = language_server
                && let Ok(target) = job.result().await
            {
                return Ok(target);
            }
            tokio::task::spawn_blocking(move || {
                symbol_definition::find(&root, Path::new(&path), &ident)
            })
            .await
            .map_err(|_| "查找定义已中断".to_owned())?
        })
    }

    fn go_symbol_at(&self, position: gpui::Point<gpui::Pixels>, cx: &App) -> Option<GoSymbol> {
        if self.root.as_deref().is_none_or(ssh_project::is_remote) {
            return None;
        }
        let DocumentView::File(view) = &self.documents[self.active?].view else {
            return None;
        };
        let (path, source, offset) = view.read(cx).go_source_at(position, cx)?;
        Some(Self::symbol(view.clone(), path, source, offset))
    }

    fn symbol(
        view: Entity<FilePreview>,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> GoSymbol {
        let identifier = |ch: char| ch == '_' || ch.is_alphanumeric();
        let start = source[..offset]
            .char_indices()
            .rev()
            .take_while(|(_, ch)| identifier(*ch))
            .last()
            .map_or(offset, |(index, _)| index);
        let end = offset
            + source[offset..]
                .find(|ch| !identifier(ch))
                .unwrap_or(source.len() - offset);
        GoSymbol {
            view,
            path,
            source,
            range: start..end,
        }
    }

    pub(super) fn set_definition_modifier(
        &mut self,
        modifier: DefinitionModifier,
        cx: &mut Context<Self>,
    ) {
        if self.definition_modifier != modifier {
            self.definition_modifier = modifier;
            self.clear_definition_hover(cx);
        }
    }

    pub(super) fn refresh_stashes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            self.stashes.clear();
            self.stashes_task = None;
            return;
        };
        if ssh_project::is_remote(&root) {
            self.stashes.clear();
            self.stashes_task = None;
            return;
        }
        let work_root = root.clone();
        let job = match provider::Job::start(async move {
            git_project::list_stashes(&work_root).await
        }) {
            Ok(job) => job,
            Err(_) => return,
        };
        self.stashes_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stashes_task = None;
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(entries) = result {
                    let changed = this.stashes != entries;
                    this.stashes = entries;
                    let valid_refs: std::collections::HashSet<String> = this
                        .stashes
                        .iter()
                        .map(|s| s.reference.clone())
                        .collect();
                    this.expanded_stashes.retain(|r| valid_refs.contains(r));
                    if changed {
                        this.stash_files_cache.clear();
                        this.stash_files_loading.clear();
                        this.stash_files_errors.clear();
                        this.stash_files_tasks.clear();
                        let to_reload: Vec<String> =
                            this.expanded_stashes.iter().cloned().collect();
                        for reference in to_reload {
                            this.load_stash_files(reference, cx);
                        }
                    }
                    if let Some((ref_name, _)) = &this.stash_menu
                        && !valid_refs.contains(ref_name)
                    {
                        this.stash_menu = None;
                    }
                    cx.notify();
                }
            });
        }));
    }

    fn run_stash_action(
        &mut self,
        action: &'static str,
        reference: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.stash_action_task.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        self.stash_menu = None;
        self.stash_error = None;
        let action_ref = reference.clone();
        let work_root = root.clone();
        let job = match provider::Job::start(async move {
            match action {
                "push" => git_project::stash_push(&work_root, None, true).await,
                "apply" => {
                    git_project::stash_apply(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                "pop" => {
                    git_project::stash_pop(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                "drop" => {
                    git_project::stash_drop(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                _ => Ok(String::new()),
            }
        }) {
            Ok(job) => job,
            Err(error) => {
                self.stash_error = Some(error);
                cx.notify();
                return;
            }
        };
        self.stash_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stash_action_task = None;
                match result {
                    Ok(_) => {
                        this.stash_error = None;
                        if matches!(action, "pop" | "drop")
                            && let Some(target_ref) = action_ref.as_deref()
                        {
                            let indices: Vec<usize> = this
                                .documents
                                .iter()
                                .enumerate()
                                .filter_map(|(i, doc)| {
                                    matches!(
                                        &doc.view,
                                        DocumentView::Diff(diff)
                                            if diff.stash_untracked.is_some()
                                                && diff.commit == target_ref
                                    )
                                    .then_some(i)
                                })
                                .collect();
                            for index in indices.into_iter().rev() {
                                this.close(index, cx);
                            }
                        }
                        this.refresh_changes(cx);
                    }
                    Err(error) => {
                        this.stash_error = Some(error);
                        this.refresh_stashes(cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle_stash_expanded(&mut self, reference: String, cx: &mut Context<Self>) {
        if !self.expanded_stashes.remove(&reference) {
            self.expanded_stashes.insert(reference.clone());
            if !self.stash_files_cache.contains_key(&reference)
                && !self.stash_files_loading.contains(&reference)
            {
                self.load_stash_files(reference, cx);
            }
        }
        cx.notify();
    }

    fn load_stash_files(&mut self, reference: String, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        self.stash_files_loading.insert(reference.clone());
        self.stash_files_errors.remove(&reference);
        let ref_for_job = reference.clone();
        let job = match provider::Job::start(async move {
            git_project::stash_files(&root, &ref_for_job).await
        }) {
            Ok(job) => job,
            Err(err) => {
                self.stash_files_loading.remove(&reference);
                self.stash_files_errors.insert(reference, err);
                cx.notify();
                return;
            }
        };
        let ref_for_task = reference.clone();
        let task = cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stash_files_loading.remove(&ref_for_task);
                this.stash_files_tasks.remove(&ref_for_task);
                match result {
                    Ok(files) => {
                        this.stash_files_cache.insert(ref_for_task.clone(), files);
                        this.stash_files_errors.remove(&ref_for_task);
                    }
                    Err(err) => {
                        this.stash_files_errors.insert(ref_for_task, err);
                    }
                }
                cx.notify();
            });
        });
        self.stash_files_tasks.insert(reference, task);
        cx.notify();
    }

    fn stash_section(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let root = self.root.as_ref()?;
        if ssh_project::is_remote(root) {
            return None;
        }
        let has_changes = self
            .changes_by_root
            .get(root)
            .and_then(|state| state.snapshot.as_ref())
            .is_some_and(|snapshot| snapshot.has_changes());
        if self.stashes.is_empty() && !has_changes && self.stash_error.is_none() {
            return None;
        }
        let p = self.theme.palette();
        let expanded = self.stashes_expanded;
        let busy = self.stash_action_task.is_some();
        let mut section = div()
            .debug_selector(|| "project-stash-section".into())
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
                    .id("project-stash-header")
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
                    .child(
                        Icon::disclosure(11., expanded)
                            .text_color(rgb(p.text_muted)),
                    )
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
                                .theme(self.theme)
                                .render()
                                .size(px(20.))
                                .debug_selector(|| "project-stash-push".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.run_stash_action("push", None, cx);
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
                    .text_color(rgb(self.theme.color(0xd9342b)))
                    .child(error.clone()),
            );
        }

        if expanded && !self.stashes.is_empty() {
            let list_max_h = if self.expanded_stashes.is_empty() {
                150.
            } else {
                280.
            };
            let diff_colors = self.theme.diff_colors();
            let mut list = div()
                .id("project-stash-list")
                .max_h(px(list_max_h))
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
                        .is_some_and(|(r, _)| r == &entry.reference);
                let meta = match (entry.branch.is_empty(), entry.date_label.is_empty()) {
                    (false, false) => format!("{} · {}", entry.branch, entry.date_label),
                    (false, true) => entry.branch.clone(),
                    (true, false) => entry.date_label.clone(),
                    (true, true) => entry.reference.clone(),
                };
                list = list.child(
                    div()
                        .id(("project-stash-row", idx))
                        .debug_selector(move || format!("project-stash-row:{idx}"))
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
                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.stash_menu = Some((ref_right.clone(), event.position));
                                cx.stop_propagation();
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
                                            .id(("project-stash-apply", idx))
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
                                                    "apply",
                                                    Some(ref_apply.clone()),
                                                    cx,
                                                );
                                            }))
                                            .child("应用"),
                                    )
                                    .child(
                                        IconButton::new(Icon::More, "储藏操作")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .size(px(20.))
                                            .on_click(|_, _, cx| cx.stop_propagation())
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(
                                                    move |this,
                                                          event: &gpui::MouseDownEvent,
                                                          _,
                                                          cx| {
                                                        cx.stop_propagation();
                                                        this.stash_menu = Some((
                                                            ref_more.clone(),
                                                            event.position,
                                                        ));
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
                                .text_color(rgb(self.theme.color(0xd9342b)))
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
                                let (dir_part, file_name) = match normalized.rsplit_once('/') {
                                    Some((dir, name)) => (Some(dir.to_owned()), name.to_owned()),
                                    None => (None, normalized),
                                };
                                let icon = Icon::for_file_name(&file_name);
                                let icon_color = Icon::color_for_file_name(&file_name);
                                let is_selected = self
                                    .active
                                    .and_then(|i| self.documents.get(i))
                                    .is_some_and(|doc| {
                                        matches!(
                                            &doc.view,
                                            DocumentView::Diff(diff)
                                                if diff.stash_untracked.is_some()
                                                    && diff.commit == entry.reference
                                                    && diff.path == file.path
                                        )
                                    });
                                let ref_for_file = entry.reference.clone();
                                let path_for_file = file.path.clone();
                                let untracked = file.untracked;
                                let row_key = idx * 100_000 + file_idx;
                                list = list.child(
                                    div()
                                        .id(("project-stash-file-row", row_key))
                                        .debug_selector(move || {
                                            format!("project-stash-file-row:{idx}:{file_idx}")
                                        })
                                        .h(px(24.))
                                        .flex_shrink_0()
                                        .pl_5()
                                        .pr_2()
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .when(is_selected, |row| row.bg(rgb(p.accent_tint)))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .child(
                                            icon.render(12.)
                                                .flex_shrink_0()
                                                .text_color(rgb(icon_color.unwrap_or(p.text_muted))),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .max_w(px(140.))
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(p.text))
                                                .child(file_name),
                                        )
                                        .child(match dir_part {
                                            Some(dir) => div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(10.5))
                                                .text_color(rgb(p.text_muted))
                                                .child(dir),
                                            None => div().flex_1(),
                                        })
                                        .when(untracked, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(diff_colors.added_marker))
                                                    .child("U"),
                                            )
                                        })
                                        .when(!untracked, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .text_size(px(10.5))
                                                    .when_some(file.additions, |s, add| {
                                                        s.child(
                                                            div()
                                                                .text_color(rgb(
                                                                    diff_colors.added_marker,
                                                                ))
                                                                .child(format!("+{add}")),
                                                        )
                                                    })
                                                    .when_some(file.deletions, |s, del| {
                                                        s.child(
                                                            div()
                                                                .text_color(rgb(
                                                                    diff_colors.deleted_marker,
                                                                ))
                                                                .child(format!("-{del}")),
                                                        )
                                                    }),
                                            )
                                        })
                                        .on_click(cx.listener(
                                            move |this, event: &gpui::ClickEvent, _, cx| {
                                                if event.click_count() >= 2 {
                                                    this.open_from_diff(&path_for_file, cx);
                                                } else {
                                                    this.open_diff(
                                                        CommitDiff::for_stash(
                                                            ref_for_file.clone(),
                                                            path_for_file.clone(),
                                                            untracked,
                                                        ),
                                                        cx,
                                                    );
                                                }
                                            },
                                        )),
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

    fn stash_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (reference, position) = self.stash_menu.clone()?;
        let ref_apply = reference.clone();
        let ref_pop = reference.clone();
        let ref_drop = reference;
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "project-stash-context-menu",
            self.theme,
            168.,
            cx,
        )
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            if this.stash_menu.take().is_some() {
                cx.notify();
            }
        }))
        .child(
            gpui_glint::components::MenuItem::new("stash-apply", "应用（保留储藏）")
                .theme(self.theme)
                .render()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_stash_action("apply", Some(ref_apply.clone()), cx);
                })),
        )
        .child(
            gpui_glint::components::MenuItem::new("stash-pop", "弹出（应用并删除）")
                .theme(self.theme)
                .render()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_stash_action("pop", Some(ref_pop.clone()), cx);
                })),
        )
        .child(gpui_glint::components::menu_separator(self.theme))
        .child(
            gpui_glint::components::MenuItem::new("stash-drop", "删除储藏")
                .icon(Icon::Trash)
                .theme(self.theme)
                .render()
                .text_color(rgb(self.theme.color(0xd9342b)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_stash_action("drop", Some(ref_drop.clone()), cx);
                })),
        );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(60)
            .into_any_element(),
        )
    }

    pub(super) fn set_diff_style(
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

    pub(super) fn set_toc_style(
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

    pub(super) fn set_md_content_width(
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

    fn clear_definition_hover(&mut self, cx: &mut Context<Self>) {
        if let Some(hover) = self.definition_hover.take() {
            hover
                .view
                .update(cx, |view, cx| view.set_source_underline(None, cx));
        }
    }

    pub(super) fn update_definition_hover(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !self.definition_modifier.matches(modifiers) {
            self.clear_definition_hover(cx);
            return;
        }
        let Some(symbol) = self.go_symbol_at(position, cx) else {
            self.clear_definition_hover(cx);
            return;
        };
        if self
            .definition_hover
            .as_ref()
            .is_some_and(|hover| hover.view == symbol.view && hover.range == symbol.range)
        {
            return;
        };
        self.clear_definition_hover(cx);
        let GoSymbol {
            view,
            path,
            source,
            range,
        } = symbol;
        let range_for_lookup = range.clone();
        let task = cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(75))
                .await;
            let job = weak.update(cx, |this, _| {
                this.definition_lookup(path, source, range_for_lookup)
            });
            let Ok(Ok(job)) = job else { return };
            if let Ok(target) = job.result().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(hover) = &mut this.definition_hover {
                        hover.target = Some(target);
                        let range = hover.range.clone();
                        hover
                            .view
                            .update(cx, |view, cx| view.set_source_underline(Some(range), cx));
                    }
                });
            }
        });
        self.definition_hover = Some(DefinitionHover {
            view,
            range,
            target: None,
            _task: task,
        });
    }

    fn jump_to_go_definition(&mut self, event: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if !self.definition_modifier.matches(event.modifiers)
            || event.button != gpui::MouseButton::Left
        {
            return;
        }
        let Some(symbol) = self.go_symbol_at(event.position, cx) else {
            return;
        };
        cx.stop_propagation();
        self.jump_to_symbol(symbol, cx);
    }

    fn find_references(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.clear_definition_hover(cx);
        self.definition_task = None;
        self.definition_error = None;
        let query = symbol.source[symbol.range.clone()].to_owned();
        let path = Path::new(&symbol.path);
        let job = self
            .tools
            .server(path)
            .and_then(|server| self.definitions(server, path).ok())
            .and_then(|session| {
                session
                    .references(symbol.path.clone(), symbol.source, symbol.range.start, root)
                    .ok()
            });
        self.show_references(query, job, cx);
    }

    fn jump_to_symbol(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_task = None;
        self.definition_error = None;
        let prefix = &symbol.source[..symbol.range.start];
        let origin = Location {
            path: symbol.path.clone(),
            line: 1 + prefix.bytes().filter(|byte| *byte == b'\n').count(),
            column: prefix.rsplit('\n').next().unwrap_or_default().len(),
        };
        let target = self
            .definition_hover
            .as_ref()
            .filter(|hover| hover.view == symbol.view && hover.range == symbol.range)
            .and_then(|hover| hover.target.clone());
        self.clear_definition_hover(cx);
        if let Some((path, line)) = target {
            self.jump_from(Some(origin), path, Some(line), cx);
            return;
        }
        let GoSymbol {
            path,
            source,
            range,
            ..
        } = symbol;
        match self.definition_lookup(path, source, range) {
            Ok(job) => {
                self.definition_task = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(task) = this.definition_task.take() {
                            task.detach();
                        }
                        match result {
                            Ok((path, line)) => this.jump_from(Some(origin), path, Some(line), cx),
                            Err(error) => this.definition_error = Some(error),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(error) => self.definition_error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn open_search_result(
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

    pub(super) fn navigate_history(&mut self, forward: bool, cx: &mut Context<Self>) {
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

    pub(super) fn open_reference(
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

    pub(super) fn open_at(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        self.open_at_range(path, line, None, cx);
    }

    pub(super) fn open_at_range(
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
                            provider::Job::start(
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

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tab_menu = None;
        self.clear_definition_hover(cx);
        self.definition_task = None;
        self.definition_error = None;
        self.active = Some(index);
        self.format_task = None;
        self.warm_definitions(cx);
        if matches!(self.documents[index].view, DocumentView::File(_)) {
            let path = self.documents[index].path.clone();
            self.recent_files.retain(|p| p != &path);
            self.recent_files.insert(0, path.clone());
            if self.recent_files.len() > 40 {
                self.recent_files.truncate(40);
            }
            self.tree.update(cx, |view, cx| {
                view.set_selected_path(path, cx)
            });
        }
        self.update_active_previews(cx);
        cx.notify();
    }

    fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        self.close_documents(|candidate| candidate == index, index, cx);
    }

    fn close_documents(
        &mut self,
        mut should_close: impl FnMut(usize) -> bool,
        fallback: usize,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        self.clear_definition_hover(cx);
        let selected_id = self.active.map(|index| self.documents[index].id);
        let mut index = 0;
        self.documents.retain(|document| {
            let close = should_close(index);
            index += 1;
            if close && let DocumentView::File(view) = &document.view {
                view.update(cx, |view, cx| view.set_active(false, cx));
            }
            !close
        });
        self.active = selected_id.and_then(|id| {
            let last = self.documents.len().checked_sub(1)?;
            Some(
                self.documents
                    .iter()
                    .position(|doc| doc.id == id)
                    .unwrap_or(fallback.min(last)),
            )
        });
        if let Some(index) = self.active {
            self.activate(index, cx);
        }
        cx.notify();
    }

    fn close_tabs_around(&mut self, tab: u64, mode: CloseTabs, cx: &mut Context<Self>) {
        let Some(anchor) = self
            .documents
            .iter()
            .position(|document| document.id == tab)
        else {
            return;
        };
        let fallback = match mode {
            CloseTabs::Others | CloseTabs::Left => 0,
            CloseTabs::Right => anchor,
        };
        self.close_documents(
            |index| match mode {
                CloseTabs::Others => index != anchor,
                CloseTabs::Left => index < anchor,
                CloseTabs::Right => index > anchor,
            },
            fallback,
            cx,
        );
    }

    fn tab_menu_entries(&self, tab: u64, cx: &Context<Self>) -> Option<Vec<PopupMenuEntry>> {
        let anchor = self
            .documents
            .iter()
            .position(|document| document.id == tab)?;
        let features = crate::workbench_settings::active_feature_toggles(cx);
        let mut entries: Vec<PopupMenuEntry> = Vec::new();
        if features.split_editor && matches!(self.documents[anchor].view, DocumentView::File(_)) {
            let split_path = self.documents[anchor].path.clone();
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-split-right",
                    "向右拆分",
                    cx,
                    move |this, _, cx| {
                        this.split_file_right(split_path.clone(), cx);
                    },
                )
                .into(),
            );
        }
        if features.ai_editor_actions && self.bridge.is_some() {
            entries.push(
                PopupMenuAction::in_context(
                    "project-tab-send-to-chat",
                    "发送到对话",
                    cx,
                    move |this, _, cx| {
                        this.send_document_tab_to_chat(tab, cx);
                    },
                )
                .into(),
            );
            entries.push(PopupMenuEntry::Separator);
        }
        entries.extend(
            [
                (
                    "project-tab-close-others",
                    "关闭其他标签页",
                    CloseTabs::Others,
                    self.documents.len() > 1,
                ),
                (
                    "project-tab-close-left",
                    "关闭左侧标签页",
                    CloseTabs::Left,
                    anchor > 0,
                ),
                (
                    "project-tab-close-right",
                    "关闭右侧标签页",
                    CloseTabs::Right,
                    anchor + 1 < self.documents.len(),
                ),
            ]
            .into_iter()
            .map(|(id, label, mode, enabled)| {
                PopupMenuAction::in_context(id, label, cx, move |this, _, cx| {
                    this.close_tabs_around(tab, mode, cx);
                })
                .enabled(enabled)
                .into()
            }),
        );
        Some(entries)
    }

    fn send_document_tab_to_chat(&self, tab: u64, cx: &mut Context<Self>) {
        let Some(bridge) = self.bridge.clone() else {
            return;
        };
        let Some(document) = self.documents.iter().find(|doc| doc.id == tab) else {
            return;
        };
        let display_path =
            gpui_glint::paths::display_relative_path(&document.path, self.root.as_deref());
        let (label, content) = match &document.view {
            DocumentView::File(_) => {
                let name = Path::new(&document.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.txt")
                    .to_owned();
                let body = std::fs::read_to_string(&document.path)
                    .ok()
                    .filter(|s| s.len() <= 64 * 1024)
                    .map(|s| format!("文件：{display_path}\n\n```\n{s}\n```"))
                    .unwrap_or_else(|| format!("文件：{display_path}"));
                (name, body)
            }
            DocumentView::Diff(diff) => {
                let name = Path::new(&diff.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("diff")
                    .to_owned();
                let body = format!("变更对比（{}）：{display_path}", diff.commit);
                (format!("{name}.diff"), body)
            }
            DocumentView::Conflict { .. } => {
                let name = Path::new(&document.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("conflict")
                    .to_owned();
                (name, format!("合并冲突文件：{display_path}"))
            }
        };
        cx.defer(move |cx| {
            bridge.send_context_to_chat(label, content, cx);
        });
    }

    fn tab_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.tab_menu.as_ref()?;
        if state.window != window.window_handle().window_id() {
            return None;
        }
        let items = self.tab_menu_entries(state.tab, cx)?;
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "project-document-tab-menu",
            self.theme,
            196.,
            cx,
        )
        .track_focus(&state.focus)
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.tab_menu = None;
            cx.notify();
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                this.tab_menu = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .children(items.into_iter().map(|entry| entry.render(self.theme)));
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

    fn open_change_file_menu(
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

    fn open_change_directory_menu(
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

    fn open_change_menu(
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

    fn change_menu_entries(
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

    fn change_context_menu(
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
            self.theme,
            state.position,
            &state.focus,
            items,
            |this: &mut Self| this.change_menu = None,
            cx,
        ))
    }

    fn change_action_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let action = self.change_action.as_ref()?;
        Some(render_change_action_dialog(
            ChangeMenuIds::PROJECT,
            self.theme,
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

    fn confirm_change_action(&mut self, cx: &mut Context<Self>) {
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
                        crate::workbench_settings::active_feature_toggles(cx).split_editor;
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

impl ProjectFiles {
    pub(crate) fn set_external_status_bar(&mut self, external: bool) {
        self.external_status_bar = external;
    }

    pub(crate) fn status_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_glint::components::WorkspaceStatusBar {
        let t = self.theme.tokens();
        let mut cursor_label: Option<String> = None;
        let mut eol_label: Option<&'static str> = None;
        let mut lang_label: Option<&'static str> = None;

        let root_prefix = self
            .root
            .as_ref()
            .map(|r| r.to_string_lossy().into_owned());
        let active_path_and_is_file = self
            .active
            .and_then(|idx| self.documents.get(idx))
            .map(|doc| (doc.path.clone(), true))
            .or_else(|| root_prefix.clone().map(|r| (r, false)));
        self.status_breadcrumb.update(cx, |b, cx| {
            b.set_root_prefix(root_prefix.clone(), cx);
            if let Some((path, is_file)) = active_path_and_is_file {
                b.set_path(path, is_file, cx);
            } else {
                b.set_path(String::new(), false, cx);
            }
        });

        if let Some(doc) = self.active.and_then(|idx| self.documents.get(idx)) {
            if let DocumentView::File(view) = &doc.view {
                let source = view.read(cx).current_content(cx);
                let offset = view.read(cx).cursor_offset(cx).unwrap_or(0).min(source.len());
                let prefix = &source[..offset];
                let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
                let col = prefix
                    .rsplit_once('\n')
                    .map(|(_, tail)| tail.chars().count() + 1)
                    .unwrap_or_else(|| prefix.chars().count() + 1);
                cursor_label = Some(format!("{line}:{col}"));
                eol_label = Some(if source.contains("\r\n") { "CRLF" } else { "LF" });
                lang_label = Some(
                    match Path::new(&doc.path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("go") => "Go",
                        Some("rs") => "Rust",
                        Some("ts") | Some("tsx") => "TypeScript",
                        Some("js") | Some("jsx") | Some("mjs") => "JavaScript",
                        Some("py") => "Python",
                        Some("md") | Some("markdown") => "Markdown",
                        Some("json") => "JSON",
                        Some("toml") => "TOML",
                        Some("yaml") | Some("yml") => "YAML",
                        Some("sql") => "SQL",
                        Some("html") | Some("htm") => "HTML",
                        Some("css") | Some("scss") => "CSS",
                        Some("sh") | Some("bash") | Some("zsh") => "Shell",
                        Some("c") | Some("h") => "C",
                        Some("cc") | Some("cpp") | Some("hpp") => "C++",
                        Some("java") => "Java",
                        Some("kt") => "Kotlin",
                        _ => "Plain Text",
                    },
                );
            }
        }

        let breadcrumbs = self.status_breadcrumb.clone();

        let lsp_enabled = crate::workbench_settings::active_feature_toggles(cx).lsp_enabled;
        let (errs, warns) = self.lsp_ui.diagnostics.counts();
        let branch = (!self.branch_history.current_branch.is_empty())
            .then(|| self.branch_history.current_branch.clone());

        let mut right = div().flex_shrink_0().flex().items_center().gap_3();

        if lsp_enabled && (errs > 0 || warns > 0) {
            right = right.child(
                div()
                    .id("status-bar-diagnostics")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lsp_ui.problems_open = !this.lsp_ui.problems_open;
                        cx.notify();
                    }))
                    .when(errs > 0, |el| {
                        el.child(div().text_color(rgb(t.danger)).child(format!("✕ {errs}")))
                    })
                    .when(warns > 0, |el| {
                        el.child(div().text_color(rgb(t.warning)).child(format!("△ {warns}")))
                    }),
            );
        }

        if let Some(pos) = cursor_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(pos));
        }
        if let Some(eol) = eol_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(eol));
        }
        if lang_label.is_some() {
            right = right.child(div().text_color(rgb(t.text_muted)).child("UTF-8"));
        }
        if let Some(lang) = lang_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(lang));
        }
        if let Some(branch_name) = branch {
            right = right.child(
                div()
                    .id("status-bar-branch")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(t.text_secondary))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_branch_panel(cx);
                    }))
                    .child(
                        gpui_glint::components::Icon::GitBranch
                            .render(11.)
                            .text_color(rgb(t.accent)),
                    )
                    .child(branch_name),
            );
        }

        let unread = self.notifications.unread_count();
        let notif_open = self.notifications.open();
        let notif_color = match self.notifications.highest_unread_level() {
            Some(NotificationLevel::Error) => t.danger,
            Some(NotificationLevel::Warning) => t.warning,
            Some(NotificationLevel::Info | NotificationLevel::Success) => t.accent,
            None if notif_open => t.accent,
            None => t.text_muted,
        };
        right = right.child(
            div()
                .id("status-bar-notifications")
                .px_1p5()
                .py(px(1.))
                .rounded(px(4.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .text_color(rgb(notif_color))
                .when(notif_open, |el| el.bg(rgb(t.surface_hover)))
                .hover(|s| s.bg(rgb(t.surface_hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_notifications_drawer(cx);
                }))
                .child(
                    gpui_glint::components::Icon::Bell
                        .render(12.)
                        .text_color(rgb(notif_color)),
                )
                .when(unread > 0, |el| {
                    el.child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(notif_color))
                            .child(unread.to_string()),
                    )
                }),
        );

        gpui_glint::components::WorkspaceStatusBar::new(breadcrumbs, right)
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.status_bar(cx)
            .render(self.theme)
            .id("project-status-bar")
    }

    fn diff_context_bar(&self, diff: &CommitDiff, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme.tokens();
        let is_stash = diff.stash_untracked.is_some();
        let is_staged = diff.commit == "已暂存";
        let is_worktree = diff.commit == "工作区" || is_staged;
        let badge = if is_stash {
            diff.commit.clone()
        } else if is_staged {
            "已暂存".to_owned()
        } else if diff.commit == "工作区" {
            "工作区".to_owned()
        } else {
            diff.commit.chars().take(7).collect()
        };
        let display_path =
            gpui_glint::paths::display_relative_path(&diff.path, self.root.as_deref());
        let peers: Vec<(String, bool)> = if is_stash {
            self.stash_files_cache
                .get(&diff.commit)
                .map(|files| {
                    files
                        .iter()
                        .map(|file| (file.path.clone(), file.untracked))
                        .collect()
                })
                .unwrap_or_default()
        } else if is_worktree {
            self.root
                .as_ref()
                .and_then(|root| self.changes_by_root.get(root))
                .and_then(|state| state.snapshot.as_ref())
                .map(|snapshot| {
                    snapshot
                        .layer_file_paths(is_staged)
                        .into_iter()
                        .map(|path| (path, false))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let current_index = peers.iter().position(|(p, _)| p == &diff.path);
        let stash_ref = diff.commit.clone();
        let nav = current_index.filter(|_| peers.len() > 1).map(|idx| {
            let total = peers.len();
            let (prev_path, prev_untracked) = peers[(idx + total - 1) % total].clone();
            let (next_path, next_untracked) = peers[(idx + 1) % total].clone();
            let prev_ref = stash_ref.clone();
            let next_ref = stash_ref;
            div()
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(format!("{} / {}", idx + 1, total)),
                )
                .child(
                    IconButton::new(Icon::ChevronUp, "上一个变更文件")
                        .plain()
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "project-diff-prev-file".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_stash {
                                this.open_diff(
                                    CommitDiff::for_stash(
                                        prev_ref.clone(),
                                        prev_path.clone(),
                                        prev_untracked,
                                    ),
                                    cx,
                                );
                            } else {
                                this.open_worktree_diff(prev_path.clone(), is_staged, cx);
                            }
                        })),
                )
                .child(
                    IconButton::new(Icon::ChevronDown, "下一个变更文件")
                        .plain()
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "project-diff-next-file".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_stash {
                                this.open_diff(
                                    CommitDiff::for_stash(
                                        next_ref.clone(),
                                        next_path.clone(),
                                        next_untracked,
                                    ),
                                    cx,
                                );
                            } else {
                                this.open_worktree_diff(next_path.clone(), is_staged, cx);
                            }
                        })),
                )
        });
        div()
            .debug_selector(|| "project-diff-context-bar".into())
            .h(px(30.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.border))
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.))
                    .bg(rgb(t.accent_tint))
                    .text_color(rgb(t.accent))
                    .font_family("monospace")
                    .text_size(px(10.))
                    .flex_shrink_0()
                    .child(badge),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(display_path),
            )
            .when(is_worktree && !is_stash, |bar| {
                let edit_path = diff.path.clone();
                let split_enabled =
                    crate::workbench_settings::active_feature_toggles(cx).split_editor;
                bar.child(
                    div()
                        .id("diff-edit-source-btn")
                        .px_2()
                        .py(px(2.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .text_size(px(11.))
                        .text_color(rgb(t.accent))
                        .hover(|s| s.bg(rgb(t.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if split_enabled {
                                this.split_file_right(edit_path.clone(), cx);
                            } else {
                                this.open(edit_path.clone(), cx);
                            }
                        }))
                        .child(if split_enabled {
                            "右侧编辑源码"
                        } else {
                            "打开编辑源码"
                        }),
                )
            })
            .children(nav)
    }

    fn bottom_git_log_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        use gpui::AnimationExt as _;
        let graph = self.graph.clone()?;
        let t = self.theme.tokens();
        let open = self.git_log_bottom;
        let islands = self.theme.is_jetbrains_islands();
        let dragging = self.git_log_resize.is_some();
        let panel_height = self
            .git_log_height
            .clamp(GIT_LOG_MIN_HEIGHT, GIT_LOG_MAX_HEIGHT);
        let kbd = |key: &'static str, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .px_1()
                        .rounded(px(3.))
                        .bg(rgb(t.surface_subtle))
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(key),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(label),
                )
        };
        let resize_handle = div()
            .id("project-bottom-git-log-resize")
            .debug_selector(|| "project-bottom-git-log-resize".into())
            .group("project-bottom-git-log-resize-group")
            .w_full()
            .h(px(if islands { 6. } else { GIT_LOG_DIVIDER_HEIGHT }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .child(
                div()
                    .w_full()
                    .h(px(if dragging { 2. } else { 1. }))
                    .when(dragging, |el| el.bg(rgb(t.accent)))
                    .when(!dragging && !islands, |el| el.bg(rgb(t.border)))
                    .group_hover("project-bottom-git-log-resize-group", move |style| {
                        style.h(px(2.)).bg(rgb(t.accent))
                    }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.git_log_resize = Some((event.position.y, panel_height));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        // Islands use the gap above the card as their resize target.
        let (outer_resize, inner_resize) = if islands {
            (Some(resize_handle), None)
        } else {
            (None, Some(resize_handle))
        };
        let panel = div()
            .debug_selector(|| "project-bottom-git-log".into())
            .w_full()
            .h(px(panel_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(t.panel))
            .children(inner_resize)
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .h(px(22.))
                            .px_2()
                            .rounded(px(5.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::Workflow.render(12.).text_color(rgb(t.accent)))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.text))
                                    .child("Git 日志"),
                            ),
                    )
                    .when_some(self.bridge.clone(), |bar, bridge| {
                        bar.child(
                            div()
                                .id("project-bottom-switch-terminal")
                                .debug_selector(|| "project-bottom-switch-terminal".into())
                                .h(px(22.))
                                .px_2()
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .cursor_pointer()
                                .text_color(rgb(t.text_muted))
                                .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                                // Opening the terminal reads ProjectFiles for background tasks
                                // and closes the log on success. Don't lease it via cx.listener.
                                .on_click(move |_, window, cx| {
                                    bridge.open_bottom_terminal(window, cx);
                                })
                                .child(Icon::Shell.render(12.))
                                .child(div().text_size(px(11.5)).child("终端")),
                        )
                    })
                    .child(div().flex_1())
                    .child(kbd("单击", "查看提交"))
                    .child(kbd("点击文件", "打开差异"))
                    .child(
                        IconButton::new(Icon::Refresh, "刷新 Git 日志")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_graph(cx))),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭底部 Git 日志")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "project-bottom-git-log-close".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_git_log_bottom(cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(graph));
        let animated = div()
            .w_full()
            .overflow_hidden()
            .flex_shrink_0()
            .child(panel)
            .with_animation(
                if open {
                    "project-bottom-git-log-enter"
                } else {
                    "project-bottom-git-log-exit"
                },
                gpui::Animation::new(Duration::from_millis(200))
                    .with_easing(gpui::ease_out_quint()),
                move |view, t| {
                    let factor = if open { t } else { 1. - t };
                    view.h(px(panel_height * factor))
                },
            );
        let card = div()
            .w_full()
            .when(islands, |el| {
                el.rounded(px(10.))
                    .border_1()
                    .border_color(gpui::rgba(self.theme.glass_line()))
                    .bg(rgb(t.panel))
                    .overflow_hidden()
            })
            .child(animated)
            .when(islands, |el| el.child(island_corners(self.theme)));
        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .children(outer_resize)
                .child(card),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn project_symbol_menu_finds_references_and_definition(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("sample.py").to_string_lossy().into_owned();
        std::fs::write(&path, "hello()\notherhello()\ndef hello(): pass\n").unwrap();
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        files.update(window, |files, cx| {
            files.set_root(root, cx);
            files.open(path, cx);
        });
        for selector in ["code-card-references", "code-card-definition"] {
            window.run_until_parked();
            let bounds = window.debug_bounds("project-file-preview").unwrap();
            let point = files.read_with(window, |files, cx| {
                for vertical in (1..80).step_by(3) {
                    for horizontal in (20..220).step_by(3) {
                        let point = gpui::point(
                            bounds.left() + px(horizontal as f32),
                            bounds.top() + px(vertical as f32),
                        );
                        if files
                            .go_symbol_at(point, cx)
                            .is_some_and(|symbol| symbol.range == (0..5))
                        {
                            return point;
                        }
                    }
                }
                panic!("missing symbol");
            });
            window.simulate_mouse_down(point, gpui::MouseButton::Right, Default::default());
            window.run_until_parked();
            let button = window.debug_bounds(selector).unwrap();
            window.simulate_click(button.center(), Default::default());
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                window.run_until_parked();
                if files.read_with(window, |files, _| {
                    files.definition_task.is_none() && !files.search.loading
                }) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            files.read_with(window, |files, cx| {
                assert!(files.is_search_mode());
                assert_eq!(files.search.hit_count, 2);
                if selector == "code-card-definition" {
                    assert_eq!(files.location(cx).unwrap().line, 3);
                    assert_eq!(files.back.last().unwrap().line, 1);
                }
            });
        }
    }

    #[gpui::test]
    fn project_navigation_shortcuts_restore_locations_and_branch(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let first = root.join("one.txt").to_string_lossy().into_owned();
        let second = root.join("two.txt").to_string_lossy().into_owned();
        for path in [&first, &second] {
            std::fs::write(path, "a\n中文 hello\nc\nd\n").unwrap();
        }
        std::fs::write(
            root.join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(root.join("sessions.json"), cx));
        window.simulate_resize(size(px(1400.), px(1000.)));
        let files = host.read_with(window, |host, _| host.project_files.clone());
        host.update_in(window, |host, window, cx| {
            host.navigate(crate::Page::Projects, window, cx);
            host.choose_project(root.clone(), cx);
            files.update(cx, |files, cx| files.open_at(first.clone(), Some(2), cx));
        });
        window.run_until_parked();
        files.update(window, |files, cx| {
            let origin = Location {
                path: first.clone(),
                line: 2,
                column: 7,
            };
            files.jump_from(Some(origin), first.clone(), Some(4), cx);
            files.open_at(second.clone(), Some(3), cx);
        });
        window.run_until_parked();
        let check = |window: &mut gpui::VisualTestContext, key, path: &str, line, column| {
            window.simulate_keystrokes(key);
            window.run_until_parked();
            files.read_with(window, |files, cx| {
                assert_eq!(
                    files.location(cx).unwrap(),
                    Location {
                        path: path.into(),
                        line,
                        column
                    }
                );
            });
        };
        check(window, "ctrl-alt-left", &first, 4, 0);
        check(window, "ctrl-alt-left", &first, 2, 7);
        check(window, "ctrl-alt-right", &first, 4, 0);
        check(window, "ctrl-alt-right", &second, 3, 0);
        check(window, "ctrl-alt-left", &first, 4, 0);
        files.update(window, |files, cx| {
            files.open_at(first.clone(), Some(1), cx)
        });
        check(window, "ctrl-alt-right", &first, 1, 0);
        files.update(window, |files, cx| {
            files.open_reference(first.clone(), 2, 7, cx);
        });
        check(window, "ctrl-alt-left", &first, 1, 0);
        check(window, "ctrl-alt-right", &first, 2, 7);
        files.update(window, |files, cx| {
            files.set_root(root.join("other"), cx);
            assert!(files.back.is_empty() && files.forward.is_empty());
        });
    }

    #[gpui::test]
    fn project_changes_checkboxes_update_before_git_and_cancel_a_queued_click(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = workspace_diff::tests::many_files(2);
        let root = repo.path().canonicalize().unwrap();
        let path = root.join("vendor/0000.rs").to_string_lossy().into_owned();
        let checkbox = Box::leak(format!("stage-file:{path}:false").into_boxed_str());
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1100.), px(720.)));
        files.update(window, |files, cx| {
            files.set_root(root.clone(), cx);
            files.show_changes(cx);
        });
        let until = |window: &mut gpui::VisualTestContext,
                     done: &dyn Fn(&mut gpui::VisualTestContext) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                window.run_until_parked();
                if done(window) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until(window, &|window| window.debug_bounds(checkbox).is_some());
        let click = |window: &mut gpui::VisualTestContext, selector| {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), Default::default());
            window.run_until_parked();
        };
        click(window, checkbox);
        files.read_with(window, |files, cx| {
            let changes = &files.changes_by_root[&root];
            assert_eq!(changes.intents().get(&path), Some(&true));
            assert!(changes.staging.task.is_none());
            assert_eq!(files.changes.as_ref().unwrap().read(cx).staged_count(), 0);
        });
        click(window, checkbox);
        files.read_with(window, |files, _| {
            assert!(!files.changes_by_root[&root].busy())
        });
        window.executor().advance_clock(Duration::from_millis(100));
        window.run_until_parked();
        assert!(
            workspace_diff::inventory(&root)
                .unwrap()
                .sources
                .values()
                .all(|file| !file.staged)
        );

        click(window, "stage-group:false");
        files.read_with(window, |files, _| {
            assert_eq!(files.changes_by_root[&root].intents().len(), 2)
        });
        window.executor().advance_clock(Duration::from_millis(100));
        until(window, &|window| {
            files.read_with(window, |files, cx| {
                !files.changes_by_root[&root].busy()
                    && files.changes.as_ref().unwrap().read(cx).staged_count() == 2
            })
        });
        assert!(
            workspace_diff::inventory(&root)
                .unwrap()
                .sources
                .values()
                .all(|file| file.staged)
        );
    }

    #[gpui::test]
    fn document_tab_context_closes_around_the_clicked_tab(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let paths = ["first.rs", "keep.toml", "third.go", "fourth.txt"].map(|name| {
            let path = root.join(name);
            std::fs::write(&path, "content").unwrap();
            path.to_string_lossy().into_owned()
        });
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1200.), px(720.)));
        files.update(window, |files, cx| {
            files.set_root(root.to_owned(), cx);
            for path in &paths {
                files.open(path.clone(), cx);
            }
        });
        let tab = files.read_with(window, |files, _| files.documents[1].id);
        let tab_selector: &'static str =
            Box::leak(format!("glass-closable-tab:{tab}").into_boxed_str());
        let action = |window: &mut gpui::VisualTestContext, selector| {
            window.run_until_parked();
            let position = window.debug_bounds(tab_selector).unwrap().center();
            window.simulate_mouse_down(position, gpui::MouseButton::Right, Default::default());
            window.run_until_parked();
            let menu = window.debug_bounds(selector).unwrap();
            window.simulate_click(menu.center(), Default::default());
            window.run_until_parked();
        };
        action(window, "project-tab-close-right");
        files.read_with(window, |files, _| {
            assert_eq!(files.documents.len(), 2);
            assert_eq!(files.documents[files.active.unwrap()].id, tab);
        });
        files.update(window, |files, cx| files.open(paths[2].clone(), cx));
        action(window, "project-tab-close-left");
        files.read_with(window, |files, _| {
            assert_eq!(files.documents.len(), 2);
            assert_eq!(files.documents[0].id, tab);
            assert_eq!(files.documents[files.active.unwrap()].path, paths[2]);
        });
        action(window, "project-tab-close-others");
        files.read_with(window, |files, _| {
            assert_eq!(files.documents.len(), 1);
            assert_eq!(files.documents[files.active.unwrap()].id, tab);
        });
    }

    #[gpui::test]
    fn project_explorer_divider_resizes_the_sidebar(cx: &mut gpui::TestAppContext) {
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1100.), px(720.)));
        window.run_until_parked();
        let width = |window: &mut gpui::VisualTestContext| {
            window
                .debug_bounds("project-explorer-sidebar")
                .unwrap()
                .size
                .width
        };
        let before = width(window);
        let start = window
            .debug_bounds("project-explorer-resize")
            .unwrap()
            .center();
        let end = gpui::point(start.x + px(150.), start.y);
        window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
        window.run_until_parked();
        assert_eq!(width(window), before + px(150.));
        files.read_with(window, |files, _| assert!(files.explorer_resize.is_none()));
        window.simulate_resize(size(px(650.), px(720.)));
        window.run_until_parked();
        assert!(width(window) <= px(650. - DOCUMENT_MIN_WIDTH - EXPLORER_DIVIDER_WIDTH));
    }

    #[gpui::test]
    #[ignore = "requires Go and gopls on PATH"]
    fn go_definition_shortcut_resolves_hover_and_jumps(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let router = root.join("router.go");
        let handler = root.join("handler.go");
        let name = "handleItem";
        // Unicode and a tab before the click exercise mapping from shaped text to byte offsets.
        let call = format!(
            "package fixture\nfunc route(h *Handler) {{\n\t_ = \"中文\"; _ = h.{name}\n}}\n"
        );
        let definition = format!(
            "package fixture\ntype Handler struct{{}}\n{}func (*Handler) {name}() {{}}\n{}",
            "\n".repeat(100),
            "\n".repeat(60)
        );
        std::fs::write(root.join("go.mod"), "module example.com/fixture\ngo 1.21\n").unwrap();
        std::fs::write(&router, &call).unwrap();
        std::fs::write(&handler, &definition).unwrap();

        let history_path = root.join("sessions.json");
        std::fs::write(
            root.join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(history_path.clone(), cx));
        window.simulate_resize(gpui::size(px(1440.), px(1100.)));
        let files = workspace.read_with(window, |workspace, _| workspace.project_files.clone());
        workspace.update_in(window, |workspace, window, cx| {
            workspace.navigate(crate::Page::Projects, window, cx);
            workspace.choose_project(root.clone(), cx);
            files.update(cx, |files, cx| {
                files.open(router.to_string_lossy().into_owned(), cx)
            });
        });

        let find_symbol = |path: &Path, source: &str, window: &mut gpui::VisualTestContext| {
            let start = source.find(name).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(65);
            loop {
                window.run_until_parked();
                let bounds = window.debug_bounds("project-file-preview").unwrap();
                let target = files.read_with(window, |files, cx| {
                    assert!(
                        files.definition_error.is_none(),
                        "{:?}",
                        files.definition_error
                    );
                    let document = &files.documents[files.active?];
                    let DocumentView::File(view) = &document.view else {
                        return None;
                    };
                    if Path::new(&document.path) != path {
                        return None;
                    }
                    for y in (2..100).step_by(4) {
                        for x in (25..420).step_by(4) {
                            let position = gpui::point(
                                bounds.left() + px(x as f32),
                                bounds.top() + px(y as f32),
                            );
                            if view.read(cx).go_source_at(position, cx).is_some_and(
                                |(_, _, offset)| (start..start + name.len()).contains(&offset),
                            ) {
                                return Some(position);
                            }
                        }
                    }
                    None
                });
                if let Some(position) = target {
                    return position;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "symbol not visible in {path:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        let position = find_symbol(&router, &call, window);
        let shift = gpui::Modifiers {
            shift: true,
            ..Default::default()
        };
        window.simulate_click(position, shift);
        window.run_until_parked();
        files.read_with(window, |files, _| assert!(files.definition_task.is_none()));
        window.simulate_click(
            position,
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        find_symbol(&handler, &definition, window);
        files.read_with(window, |files, _| assert_eq!(files.documents.len(), 2));

        workspace.update_in(window, |workspace, window, cx| {
            workspace.navigate(crate::Page::Settings, window, cx);
            workspace.provider_settings.section = crate::provider_ui::Section::Shortcuts;
            cx.notify();
        });
        window.run_until_parked();
        let option = window.debug_bounds("go-definition-modifier-Shift").unwrap();
        window.simulate_click(option.center(), Default::default());
        workspace.update_in(window, |workspace, window, cx| {
            assert_eq!(
                workspace.history.definition_modifier,
                DefinitionModifier::Shift
            );
            workspace.history.save(&history_path).unwrap();
            assert_eq!(
                History::load(&history_path).unwrap().definition_modifier,
                DefinitionModifier::Shift
            );
            workspace.navigate(crate::Page::Projects, window, cx);
            files.update(cx, |files, cx| files.activate(0, cx));
        });
        let position = find_symbol(&router, &call, window);
        window.simulate_mouse_move(position, None, Default::default());
        let symbol_start = call.find(name).unwrap();
        let symbol_range = symbol_start..symbol_start + name.len();
        let resolve_hover = |window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            window.simulate_modifiers_change(shift);
            window.executor().advance_clock(Duration::from_millis(100));
            loop {
                window.run_until_parked();
                if files.read_with(window, |files, _| {
                    files
                        .definition_hover
                        .as_ref()
                        .is_some_and(|hover| hover.range == symbol_range && hover.target.is_some())
                }) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "hover definition did not resolve"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        resolve_hover(window);
        window.simulate_modifiers_change(Default::default());
        files.read_with(window, |files, _| assert!(files.definition_hover.is_none()));
        resolve_hover(window);
        window.simulate_click(position, shift);
        files.read_with(window, |files, _| {
            assert_eq!(files.active, Some(1));
            assert!(
                files.definition_task.is_none(),
                "click should reuse the hovered target"
            );
        });
    }

    #[gpui::test]
    fn large_file_prompt_in_project_preview_and_diff(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        workspace_diff::tests::git_ok(&root, &["init"]);
        let path = root.join("large.txt").to_string_lossy().into_owned();
        std::fs::write(&path, vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        files.update(window, |files, cx| {
            files.set_root(root, cx);
            files.open(path.clone(), cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("preview-hex").is_some());
        files.update(window, |files, cx| files.open_worktree_diff(path, false, cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if files.read_with(window, |files, _| {
                matches!(&files.documents[files.active.unwrap()].view,
                    DocumentView::Diff(diff) if diff.fallback.is_some())
            }) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "missing diff fallback");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(window.debug_bounds("preview-hex").is_some());
        assert!(window.debug_bounds("load-file-diff-manually").is_some());
    }

    #[gpui::test]
    fn project_graph_opens_commit_files_in_reusable_diff_tabs(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=disabled-hooks",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q", "-b", "master"]);
        std::fs::write(root.join("main.rs"), "fn first() {}\n").unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-qm", "First"]);
        let first = git(&["rev-parse", "HEAD"]);
        std::fs::write(root.join("main.rs"), "fn second() {}\n").unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-qm", "Second"]);
        let second = git(&["rev-parse", "HEAD"]);
        std::fs::write(root.join("main.rs"), "fn working_copy() {}\n").unwrap();

        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(720.)));
        files.update(window, |files, cx| {
            files.set_root(root.clone(), cx);
            files.open(root.join("main.rs").to_string_lossy().into_owned(), cx);
        });
        let click = |selector: &'static str, window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                window.run_until_parked();
                if let Some(bounds) = window.debug_bounds(selector) {
                    window.simulate_click(bounds.center(), Default::default());
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "missing {selector}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        click("project-git-graph-segment", window);
        window.run_until_parked();
        assert!(window.debug_bounds("git-graph").is_some());
        click(
            Box::leak(format!("git-commit:{second}").into_boxed_str()),
            window,
        );
        click("git-file:main.rs", window);
        click("git-file:main.rs", window);
        files.read_with(window, |files, _| {
            assert_eq!(files.documents.len(), 2);
            assert_eq!(files.active, Some(1));
        });
        click("project-directory-segment", window);
        click("project-git-graph-segment", window);
        click("git-file:main.rs", window);
        click(
            Box::leak(format!("git-commit:{first}").into_boxed_str()),
            window,
        );
        click("git-file:main.rs", window);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            window.run_until_parked();
            let loaded = files.read_with(window, |files, cx| {
                assert_eq!(files.documents.len(), 3);
                assert_eq!(files.active, Some(2));
                files.documents[1..]
                    .iter()
                    .zip([(&second, (1, 1)), (&first, (1, 0))])
                    .all(|(document, (commit, stats))| {
                        let DocumentView::Diff(diff) = &document.view else {
                            panic!("expected diff tab")
                        };
                        assert_eq!(&diff.commit, commit);
                        assert!(diff.error.is_none(), "{:?}", diff.error);
                        diff.card.as_ref().is_some_and(|card| {
                            assert_eq!(card.read(cx).stats(), stats);
                            true
                        })
                    })
            });
            if loaded {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "diffs failed to load");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(window.debug_bounds("git-graph").is_some());
        assert!(window.debug_bounds("glass-diff-card-body").is_some());
    }

    #[gpui::test]
    fn tabs_reuse_document_views_close_neighbors_and_keep_explorer(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let first = root.join("first.rs").to_string_lossy().into_owned();
        let second = root.join("second.rs").to_string_lossy().into_owned();
        std::fs::write(&first, "fn first() {}\n").unwrap();
        std::fs::write(&second, "fn second() {}\n").unwrap();
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        files.update(window, |files, cx| files.set_root(root.clone(), cx));
        window.run_until_parked();
        files.update(window, |files, cx| {
            let tree = files.tree.entity_id();
            files.open(first.clone(), cx);
            let DocumentView::File(first_view) = &files.documents[0].view else {
                panic!("expected file")
            };
            let first_view = first_view.entity_id();
            files.open(second.clone(), cx);
            assert_eq!(files.active, Some(1));
            files.open(first.clone(), cx);
            assert_eq!(files.documents.len(), 2);
            assert_eq!(files.active, Some(0));
            let DocumentView::File(view) = &files.documents[0].view else {
                panic!("expected file")
            };
            assert_eq!(view.entity_id(), first_view);
            files.close(0, cx);
            assert_eq!(files.active, Some(0));
            assert_eq!(files.documents[0].path, second);
            files.close(0, cx);
            assert!(files.active.is_none());
            assert!(files.documents.is_empty());
            assert_eq!(files.tree.entity_id(), tree);
            files.open(first.clone(), cx);
            files.set_root(root.join("another-project"), cx);
            assert!(files.documents.is_empty());
            assert!(files.active.is_none());
        });
    }

    #[gpui::test]
    fn project_changes_tab_reuses_the_shared_change_rows(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=disabled-hooks",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q", "-b", "master"]);
        std::fs::write(root.join("main.rs"), "fn first() {}\n").unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-qm", "First"]);
        std::fs::write(root.join("main.rs"), "fn changed() {}\n").unwrap();
        std::fs::write(root.join("new.rs"), "fn added() {}\n").unwrap();
        // Rows carry the canonical path Git reported, which differs inside /var on macOS.
        let canonical = root.canonicalize().unwrap();
        let changed = canonical.join("main.rs").to_string_lossy().into_owned();
        let added = canonical.join("new.rs").to_string_lossy().into_owned();

        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(720.)));
        files.update(window, |files, cx| files.set_root(root.clone(), cx));
        let click = |selector: &'static str, window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                window.run_until_parked();
                if let Some(bounds) = window.debug_bounds(selector) {
                    window.simulate_click(bounds.center(), Default::default());
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "missing {selector}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        click("project-git-changes-segment", window);
        // Both layers come from the shared component, not a bespoke list.
        click(
            Box::leak(format!("change-file:{changed}:false").into_boxed_str()),
            window,
        );
        window.run_until_parked();
        assert!(
            window
                .debug_bounds(Box::leak(
                    format!("change-file:{added}:false").into_boxed_str()
                ))
                .is_some()
        );
        assert!(window.debug_bounds("stage-group:false").is_some());
        // Counts are read for the whole list, so a text file is never labelled binary.
        assert!(window.debug_bounds("change-file-binary").is_none());
        // The panel owns the commit box, like the diff sidebar footer.
        assert!(window.debug_bounds("project-commit-footer").is_some());
        assert!(window.debug_bounds("project-commit-submit").is_some());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            window.run_until_parked();
            let opened = files.read_with(window, |files, _| {
                files.documents.iter().any(|document| {
                    matches!(&document.view, DocumentView::Diff(diff) if diff.path == changed)
                })
            });
            if opened {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worktree diff failed to open"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[gpui::test]
    fn project_changes_opens_and_resolves_one_conflict(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let repo = crate::merge_conflicts::tests::vendor_update(1, 2);
        let root = repo.path().canonicalize().unwrap();
        let path = root.join("冲突 [1].txt");
        let path = path.to_string_lossy();
        let git = workspace_diff::tests::git_ok;
        git(&root, &["add", "vendor/tracked/0.go"]);

        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(gpui::size(px(1100.), px(900.)));
        files.update(window, |files, cx| {
            files.set_root(root.clone(), cx);
            files.show_changes(cx);
        });
        let wait_for = |window: &mut gpui::VisualTestContext, selector: &'static str| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                window.run_until_parked();
                if let Some(bounds) = window.debug_bounds(selector) {
                    return bounds.center();
                }
                assert!(std::time::Instant::now() < deadline, "missing {selector}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let selector = Box::leak(format!("change-file:{path}:false").into_boxed_str());
        let row = wait_for(window, selector);
        let checkbox = Box::leak(format!("stage-file:{path}:false").into_boxed_str());
        assert!(window.debug_bounds(checkbox).is_some());
        files.update(window, |files, cx| {
            files
                .commit_entry(cx)
                .unwrap()
                .update(cx, |entry, cx| {
                    entry.set_value("Resolve merge", cx);
                });
            assert!(!files.can_commit_changes(cx));
        });
        window.simulate_click(row, Default::default());
        let theirs = wait_for(window, "merge-choice:0:1");
        window.simulate_click(theirs, Default::default());
        let save = wait_for(window, "save-merge-conflict");
        window.simulate_click(save, Default::default());
        window.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(root.join("冲突 [1].txt")).unwrap(),
            "theirs\n"
        );
        assert!(window.debug_bounds(selector).is_some());
        let check = wait_for(window, checkbox);
        window.simulate_click(check, Default::default());

        wait_for(
            window,
            Box::leak(format!("change-file:{path}:true").into_boxed_str()),
        );
        assert!(window.debug_bounds(selector).is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("冲突 [1].txt")).unwrap(),
            "theirs\n"
        );
        let inventory = workspace_diff::inventory(&root).unwrap();
        assert_eq!(inventory.conflict_labels, ["vendor/group_1/conflict-1.go"]);
    }

    #[gpui::test]
    fn project_changes_tab_commits_the_index(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let git = |args: &[&str]| -> String {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=disabled-hooks",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q", "-b", "master"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(root.join("main.rs"), "fn first() {}\n").unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-qm", "First"]);
        std::fs::write(root.join("new.rs"), "fn added() {}\n").unwrap();
        git(&["add", "new.rs"]);

        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(gpui::size(px(900.), px(720.)));
        files.update(window, |files, cx| files.set_root(root.clone(), cx));
        let click = |selector: &'static str, window: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                window.run_until_parked();
                if let Some(bounds) = window.debug_bounds(selector) {
                    window.simulate_click(bounds.center(), Default::default());
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "missing {selector}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        click("project-git-changes-segment", window);
        // Rows carry the canonical absolute path, so wait for the staged checkbox.
        let staged = Box::leak(
            format!(
                "stage-file:{}:true",
                root.canonicalize()
                    .unwrap()
                    .join("new.rs")
                    .to_string_lossy()
            )
            .into_boxed_str(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            window.run_until_parked();
            if window.debug_bounds(staged).is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "staged change row never rendered"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        files.update(window, |files, cx| {
            let entry = files.commit_entry(cx).expect("commit editor");
            // A staged file alone is not enough; the message gates the button.
            assert!(!files.can_commit_changes(cx));
            entry.update(cx, |entry, cx| entry.set_value("feat: project commit", cx));
            assert!(files.can_commit_changes(cx));
            cx.notify();
        });
        window.run_until_parked();
        click("project-commit-submit", window);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            window.run_until_parked();
            if git(&["log", "--format=%s", "-1"]) == "feat: project commit" {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project commit never landed"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        files.read_with(window, |files, cx| {
            // The draft clears and the index is empty again.
            let entry = files.commit_entry(cx).unwrap();
            assert_eq!(entry.read(cx).value(), "");
            assert!(!files.can_commit_changes(cx));
        });
    }

    #[test]
    fn change_rows_tell_binary_files_apart_from_loaded_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=disabled-hooks",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q", "-b", "master"]);
        std::fs::write(root.join("main.rs"), "fn first() {}\n").unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-qm", "First"]);
        std::fs::write(root.join("main.rs"), "fn changed() {}\n").unwrap();
        std::fs::write(root.join("logo.png"), [0u8, 1, 2, 3]).unwrap();
        git(&["add", "logo.png"]);

        let rows = ChangeSnapshot::read(&root).unwrap().rows();
        let find = |label: &str| {
            rows.iter().find_map(|row| match row {
                gpui_glint::components::ChangeRow::File {
                    label: row_label,
                    additions,
                    deletions,
                    binary,
                    ..
                } if row_label == label => Some((*additions, *deletions, *binary)),
                _ => None,
            })
        };
        // A modified text file reports real counts and no binary flag.
        assert_eq!(find("main.rs"), Some((Some(1), Some(1), false)));
        // Git reports binary content as "-\t-\t", so the row is flagged instead.
        assert_eq!(find("logo.png"), Some((None, None, true)));
    }

    #[gpui::test]
    fn project_changes_directory_context_menu_discards_directory(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let repo = workspace_diff::tests::many_files(2);
        let root = repo.path().canonicalize().unwrap();
        let vendor_file = root.join("vendor/0000.rs");
        assert!(vendor_file.exists());

        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1100.), px(720.)));
        files.update(window, |files, cx| {
            files.set_root(root.clone(), cx);
            files.show_changes(cx);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let dir_bounds = loop {
            window.run_until_parked();
            if let Some(bounds) = window.debug_bounds("change-directory:vendor:false") {
                break bounds;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "missing change-directory:vendor:false"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        files.read_with(window, |files, _| {
            let menu = files.change_menu.as_ref().expect("directory context menu");
            assert!(menu.directory);
            assert_eq!(menu.label, "vendor");
        });
        let discard = window
            .debug_bounds("project-diff-discard-directory")
            .expect("discard directory menu item");
        window.simulate_click(discard.center(), Default::default());
        window.run_until_parked();
        let confirm = window
            .debug_bounds("confirm-project-change-action")
            .expect("confirm discard dialog");
        window.simulate_click(confirm.center(), Default::default());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            window.run_until_parked();
            if std::fs::read_to_string(&vendor_file).ok().as_deref() == Some("fn before() {}\n") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "vendor files were not discarded"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[gpui::test]
    fn search_sidebar_persists_across_jumps_and_syncs_from_command_palette(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/alpha.rs"),
            "fn alpha() {\n    let target_needle = 1;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/beta.rs"),
            "fn beta() {\n    let target_needle = 2;\n}\n",
        )
        .unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            data.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();

        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(data.path().join("sessions.json"), cx);
            host.history.active_mut().project = Some(root.clone());
            host
        });
        window.simulate_resize(size(px(1200.), px(800.)));

        // Open command palette, search text, and execute the first text hit.
        window.update(|window, cx| host.update(cx, |host, cx| host.open_commands(window, cx)));
        host.update(window, |host, cx| {
            host.commands
                .palette
                .update(cx, |palette, cx| palette.set_query("target_needle", cx));
        });
        window.executor().advance_clock(Duration::from_millis(250));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            window.run_until_parked();
            let ready = host.read_with(window, |host, _| {
                !host.commands.search.last_text_matches.is_empty()
            });
            if ready {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "command palette search results timed out"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                let index = host
                    .commands
                    .search
                    .targets
                    .iter()
                    .position(|(_, path, line)| path.ends_with("alpha.rs") && *line == Some(2))
                    .expect("alpha.rs match target");
                host.commands
                    .palette
                    .update(cx, |palette, cx| palette.close(window, cx));
                host.commands.pending = Some(format!("project-result:{index}").into());
                cx.notify();
            });
        });
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert!(!host.commands.palette.read(cx).is_open());
        });

        // Sidebar should now stay on Search mode with both files' hits visible.
        assert!(window.debug_bounds("project-search-segment").is_some());
        assert!(
            window
                .debug_bounds("project-search-hit:src/alpha.rs:2")
                .is_some()
        );
        let beta_hit = window
            .debug_bounds("project-search-hit:src/beta.rs:2")
            .expect("beta.rs hit stays in sidebar");
        window.simulate_click(beta_hit.center(), Default::default());
        window.run_until_parked();

        // Clicking a second result opens beta.rs while keeping alpha.rs hit in sidebar.
        host.read_with(window, |host, cx| {
            let files = host.project_files.read(cx);
            assert!(files.is_search_mode());
            assert_eq!(files.search.selected, Some(("src/beta.rs".to_owned(), 2)));
            let active = files.active.expect("active document");
            assert!(files.documents[active].path.ends_with("beta.rs"));
        });
        assert!(
            window
                .debug_bounds("project-search-hit:src/alpha.rs:2")
                .is_some()
        );
    }

    #[gpui::test]
    fn search_sidebar_virtualizes_large_result_sets_and_caches_rows(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1100.), px(720.)));

        let mut matches = Vec::with_capacity(500);
        for file_idx in 0..50 {
            let path = format!("src/file_{file_idx:02}.rs");
            for line in 1..=10 {
                matches.push(crate::project_search::TextMatch {
                    path: path.clone(),
                    line,
                    excerpt: format!("let needle_{file_idx}_{line} = needle;"),
                    match_range: Some(4..10),
                });
            }
        }

        files.update(window, |files, cx| {
            files.sync_search_results("needle".to_owned(), Some(matches), None, true, cx);
        });
        window.run_until_parked();

        files.read_with(window, |files, _| {
            assert!(files.is_search_mode());
            assert_eq!(files.search.file_count, 50);
            assert_eq!(files.search.hit_count, 500);
            assert_eq!(files.search.rows.len(), 550);
        });

        // Uniform list virtualizes: visible top rows have bounds, distant tail rows do not.
        assert!(
            window
                .debug_bounds("project-search-file:src/file_00.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("project-search-hit:src/file_00.rs:1")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("project-search-hit:src/file_49.rs:10")
                .is_none()
        );

        // Collapsing one 10-hit file updates cached rows cleanly.
        let file_header = window
            .debug_bounds("project-search-file:src/file_00.rs")
            .expect("first file header bounds");
        window.simulate_click(file_header.center(), Default::default());
        window.run_until_parked();
        files.read_with(window, |files, _| {
            assert_eq!(files.search.file_count, 50);
            assert_eq!(files.search.hit_count, 500);
            assert_eq!(files.search.rows.len(), 540);
        });
        assert!(
            window
                .debug_bounds("project-search-hit:src/file_00.rs:1")
                .is_none()
        );

        // Dismissing a visible hit updates hit_count and cached rows without changing query.
        let dismiss = window
            .debug_bounds("project-search-dismiss:src/file_01.rs:1")
            .expect("dismiss button bounds");
        window.simulate_click(dismiss.center(), Default::default());
        window.run_until_parked();
        files.read_with(window, |files, _| {
            assert_eq!(files.search.hit_count, 499);
            assert_eq!(files.search.rows.len(), 539);
        });
    }

    #[gpui::test]
    fn show_file_history_filters_git_graph_and_opens_diff_on_commit_select(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let repo = workspace_diff::tests::many_files(1);
        let root = repo.path().canonicalize().unwrap();
        let target_path = root.join("vendor/0000.rs").to_string_lossy().into_owned();
        let (files, window) = cx.add_window_view(|_, cx| ProjectFiles::new(cx));
        window.simulate_resize(size(px(1100.), px(720.)));
        files.update(window, |files, cx| {
            files.set_root(root.clone(), cx);
            files.explorer_visible = false;
            files.show_file_history(target_path.clone(), cx);
        });
        for _ in 0..80 {
            window.run_until_parked();
            let loaded = files.read_with(window, |files, _| !files.history_file_paths.is_empty());
            if loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        let commit_id = files.read_with(window, |files, _| {
            assert!(files.explorer_visible);
            assert!(matches!(files.mode, ExplorerMode::Graph));
            assert_eq!(files.history_file.as_deref(), Some(target_path.as_str()));
            files
                .history_file_paths
                .keys()
                .next()
                .cloned()
                .expect("at least one commit for file")
        });
        assert!(window.debug_bounds("git-file-filter-banner").is_some());

        let commit_selector: &'static str =
            Box::leak(format!("git-commit:{commit_id}").into_boxed_str());
        let row = window
            .debug_bounds(commit_selector)
            .expect("commit row bounds");
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();

        files.read_with(window, |files, _| {
            let active = files.active.expect("active diff document");
            match &files.documents[active].view {
                DocumentView::Diff(diff) => {
                    assert_eq!(diff.commit, commit_id);
                    assert_eq!(diff.path, "vendor/0000.rs");
                }
                _ => panic!("expected CommitDiff document to open"),
            }
        });
    }

    #[gpui::test]
    fn reveal_preview_in_project_switches_page_opens_file_and_selects_tree_entry(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("demo-project");
        std::fs::create_dir_all(project_root.join("src")).unwrap();
        let target_file = project_root.join("src/app.rs");
        std::fs::write(&target_file, "pub fn run() {}\n").unwrap();
        let root_canon = project_root.canonicalize().unwrap();
        let file_canon = target_file.canonicalize().unwrap();

        let (workspace, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(temp.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1200.), px(800.)));
        workspace.update(window, |ws, cx| {
            ws.choose_project(root_canon.clone(), cx);
            ws.page = crate::Page::Chat;
            ws.reveal_preview_in_project(file_canon.to_string_lossy().into_owned(), cx);
        });
        for _ in 0..80 {
            window.run_until_parked();
            let opened = workspace.read_with(window, |ws, cx| {
                let files = ws.project_files.read(cx);
                files.root() == Some(root_canon.as_path())
                    && files.active.is_some()
                    && matches!(
                        files.documents[files.active.unwrap()].view,
                        DocumentView::File(_)
                    )
            });
            if opened {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        workspace.read_with(window, |ws, cx| {
            assert_eq!(ws.page, crate::Page::Projects);
            let files = ws.project_files.read(cx);
            assert_eq!(files.root(), Some(root_canon.as_path()));
            assert!(files.explorer_visible);
            assert!(matches!(files.mode, ExplorerMode::Tree));
            let active = files.active.expect("active file tab");
            assert_eq!(
                files.documents[active].path,
                file_canon.to_string_lossy().into_owned()
            );
            let _ = files.tree.read(cx);
        });
    }

    #[gpui::test]
    fn open_from_diff_reveals_primary_changed_line_in_file_preview(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("sample.go");
        let lines: Vec<String> = (1..=30)
            .map(|i| {
                if i == 22 {
                    "    return updatedRule()".to_owned()
                } else {
                    format!("    line{i}()")
                }
            })
            .collect();
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();

        let (view, window) = cx.add_window_view(|_, cx| {
            let mut files = ProjectFiles::new(cx);
            files.root = Some(root.clone());
            let mut diff = CommitDiff::against_worktree("base".into(), "sample.go".into());
            let diff_lines = vec![
                gpui_glint::components::DiffLine {
                    kind: gpui_glint::components::DiffLineKind::Context,
                    old_number: Some(21),
                    new_number: Some(21),
                    text: "    line21()".into(),
                },
                gpui_glint::components::DiffLine {
                    kind: gpui_glint::components::DiffLineKind::Deleted,
                    old_number: Some(22),
                    new_number: None,
                    text: "    return oldRule()".into(),
                },
                gpui_glint::components::DiffLine {
                    kind: gpui_glint::components::DiffLineKind::Added,
                    old_number: None,
                    new_number: Some(22),
                    text: "    return updatedRule()".into(),
                },
            ];
            diff.set_result(
                Ok(diff_lines),
                ThemePreset::Moonstone,
                gpui_glint::components::DiffStyle::Classic,
                true,
                cx,
            );
            files.documents.push(Document {
                id: 1,
                path: "sample.go".into(),
                view: DocumentView::Diff(diff),
                _task: None,
            });
            files.active = Some(0);
            files
        });

        view.update(window, |files, cx| {
            files.open_from_diff("sample.go", cx);
        });
        window.run_until_parked();

        view.read_with(window, |files, cx| {
            let active = files.active.expect("file tab should be active");
            let DocumentView::File(preview) = &files.documents[active].view else {
                panic!("expected DocumentView::File after open_from_diff");
            };
            let (line, _) = preview.read(cx).navigation_position(cx);
            assert_eq!(line, 22, "file preview should jump to the changed line");
        });
    }

    #[gpui::test]
    fn stash_row_expands_file_list_and_opens_file_diff_tab(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();

        let (view, window) = cx.add_window_view(|_, cx| {
            let mut files = ProjectFiles::new(cx);
            files.root = Some(root.clone());
            files.mode = ExplorerMode::Changes;
            files.stashes = vec![git_project::GitStashEntry {
                reference: "stash@{0}".into(),
                message: "切换分支前「private_test」上的更改".into(),
                branch: "private_test".into(),
                date_label: "12月4日".into(),
            }];
            files.stash_files_cache.insert(
                "stash@{0}".into(),
                vec![
                    git_project::GitStashFile {
                        path: "go.mod".into(),
                        additions: Some(2),
                        deletions: Some(1),
                        untracked: false,
                    },
                    git_project::GitStashFile {
                        path: "vendor/ksogit.kingsoft.net/chat/app.go".into(),
                        additions: Some(10),
                        deletions: Some(0),
                        untracked: false,
                    },
                ],
            );
            files
        });
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        assert!(
            window
                .debug_bounds("project-stash-file-row:0:0")
                .is_none(),
            "stash files should stay collapsed initially"
        );

        let stash_row = window
            .debug_bounds("project-stash-row:0")
            .expect("stash row should render");
        window.simulate_click(stash_row.center(), gpui::Modifiers::default());
        window.run_until_parked();

        view.read_with(window, |files, _| {
            assert!(
                files.expanded_stashes.contains("stash@{0}"),
                "clicking stash row ({stash_row:?}) should toggle expanded_stashes"
            );
        });

        let first_file = window
            .debug_bounds("project-stash-file-row:0:0")
            .expect("clicking stash row should expand its nested file list");
        assert!(
            window
                .debug_bounds("project-stash-file-row:0:1")
                .is_some()
        );

        window.simulate_click(first_file.center(), gpui::Modifiers::default());
        window.run_until_parked();

        view.read_with(window, |files, _| {
            let active = files.active.expect("diff tab should open on file click");
            match &files.documents[active].view {
                DocumentView::Diff(diff) => {
                    assert_eq!(diff.commit, "stash@{0}");
                    assert_eq!(diff.path, "go.mod");
                    assert_eq!(diff.stash_untracked, Some(false));
                }
                _ => panic!("expected DocumentView::Diff for clicked stash file"),
            }
        });
    }
}
