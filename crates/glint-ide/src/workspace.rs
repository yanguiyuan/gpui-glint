//! Standalone IDE workspace owning the project explorer, tabs, Git UI, LSP navigation, and notifications.
mod change_menus;
mod editor_nav;
mod git_changes;
mod git_branch_history;
mod git_log_view;
mod git_stashes;
mod lifecycle;
mod lsp_navigation;
mod lsp_ui;
mod navigation;
mod notifications;
mod p2_tools;
mod render;
pub(crate) mod search_panel;
mod split;
mod status_bar;
mod tabs;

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
use crate::project_changes::{ChangeSnapshot, ProjectChanges, StageSelection};
use crate::shortcuts::DefinitionModifier;
use crate::ssh_project;
use crate::symbol_definition;
use crate::workspace_diff;
use self::search_panel as project_search_panel;

pub use ProjectFiles as IdeWorkspace;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, ChangeNavigation, ChangeNavigationEvent, CodeSelection,
    FilePreview, FilePreviewEvent, GitGraph, GitGraphEvent, Icon, IconButton, PopupMenuAction,
    PopupMenuEntry, SegmentOption, SegmentedControl, Skeleton, island_corners, open_context_popup,
};
use gpui_glint::theme::ThemePreset;
use std::{
    ops::Range,
    path::{Path, PathBuf},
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

#[derive(Clone, Debug)]
pub struct ProjectEditorAction {
    pub action_id: String,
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
    Commit(Entity<crate::commit_tab_ui::CommitTabView>),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewMarkerSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug)]
pub struct DiffReviewMarker {
    pub id: String,
    pub rule_id: String,
    pub title: String,
    pub message: String,
    pub suggestion: Option<String>,
    pub file_path: String,
    pub line: usize,
    pub severity: ReviewMarkerSeverity,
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
    editor_tools_menu: Option<(gpui::Point<gpui::Pixels>, gpui::FocusHandle)>,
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
    diff_soft_wrap: bool,
    toc_style: gpui_glint::components::DocumentTocStyle,
    md_content_width: gpui_glint::components::DocumentContentWidth,
    visible: bool,
    git_log_bottom: bool,
    git_log_closing_until: Option<std::time::Instant>,
    git_log_height: f32,
    git_log_resize: Option<(gpui::Pixels, f32)>,
    bottom_panel: Option<gpui::AnyElement>,
    review_markers: std::collections::HashMap<String, Vec<DiffReviewMarker>>,
    pending_review_reveal: Option<(String, usize)>,
    external_status_bar: bool,
    extra_context_actions: Vec<gpui_glint::components::EditorContextAction>,
    next_document_id: u64,
}

impl EventEmitter<ProjectExcerpt> for ProjectFiles {}
impl EventEmitter<ProjectEditorAction> for ProjectFiles {}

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

    pub fn set_extra_context_actions(
        &mut self,
        actions: Vec<gpui_glint::components::EditorContextAction>,
        cx: &mut Context<Self>,
    ) {
        if self.extra_context_actions == actions {
            return;
        }
        self.extra_context_actions = actions.clone();
        for doc in &self.documents {
            if let DocumentView::File(view) = &doc.view {
                view.update(cx, |view, cx| {
                    view.set_extra_context_actions(actions.clone(), cx);
                });
            }
        }
        if let Some(split) = &self.split_pane {
            split.view.update(cx, |view, cx| {
                view.set_extra_context_actions(actions.clone(), cx);
            });
        }
        cx.notify();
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
            extra_context_actions: Vec::new(),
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
            editor_tools_menu: None,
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
            diff_soft_wrap: false,
            toc_style: gpui_glint::components::DocumentTocStyle::default(),
            md_content_width: gpui_glint::components::DocumentContentWidth::default(),
            visible: true,
            git_log_bottom: false,
            git_log_closing_until: None,
            git_log_height: GIT_LOG_DEFAULT_HEIGHT,
            git_log_resize: None,
            bottom_panel: None,
            review_markers: Default::default(),
            pending_review_reveal: None,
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

    /// Points the commit footer at the workspace that owns model and prompt
    /// preferences. Set once, when the workspace is created. The footer reads
    /// live workspace state (busy flag, menu, notice), so it must repaint
    /// whenever that state changes.
    pub fn set_bottom_panel(&mut self, panel: Option<gpui::AnyElement>) {
        self.bottom_panel = panel;
    }

    pub fn set_review_markers(
        &mut self,
        markers: Vec<DiffReviewMarker>,
        cx: &mut Context<Self>,
    ) {
        let mut grouped: std::collections::HashMap<String, Vec<DiffReviewMarker>> =
            Default::default();
        for marker in markers {
            let key = marker.file_path.replace('\\', "/");
            grouped.entry(key).or_default().push(marker);
        }
        self.review_markers = grouped;
        self.sync_review_annotations_to_open_diffs(cx);
        cx.notify();
    }

    pub(super) fn review_annotations_for_diff_path(
        &self,
        diff_path: &str,
    ) -> Vec<gpui_glint::components::DiffLineAnnotation> {
        let rel_key = gpui_glint::paths::display_relative_path(diff_path, self.root.as_deref())
            .replace('\\', "/");
        let norm_path = diff_path.replace('\\', "/");
        let Some(markers) = self
            .review_markers
            .get(&rel_key)
            .or_else(|| self.review_markers.get(&norm_path))
        else {
            return Vec::new();
        };
        markers
            .iter()
            .map(|m| gpui_glint::components::DiffLineAnnotation {
                id: m.id.clone().into(),
                rule_id: m.rule_id.clone().into(),
                title: m.title.clone().into(),
                message: m.message.clone().into(),
                suggestion: m.suggestion.clone().map(Into::into),
                line: m.line,
                severity: match m.severity {
                    ReviewMarkerSeverity::Error => {
                        gpui_glint::components::DiffAnnotationSeverity::Error
                    }
                    ReviewMarkerSeverity::Warning => {
                        gpui_glint::components::DiffAnnotationSeverity::Warning
                    }
                    ReviewMarkerSeverity::Info => {
                        gpui_glint::components::DiffAnnotationSeverity::Info
                    }
                },
            })
            .collect()
    }

    pub(super) fn sync_review_annotations_to_open_diffs(&self, cx: &mut Context<Self>) {
        for doc in &self.documents {
            if let DocumentView::Diff(diff) = &doc.view
                && let Some(card) = &diff.card
            {
                let annotations = self.review_annotations_for_diff_path(&diff.path);
                card.update(cx, |c, cx| c.set_line_annotations(annotations, cx));
            }
        }
    }

    pub fn open_worktree_diff_for_review(
        &mut self,
        rel_path: String,
        staged: bool,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let normalized = rel_path.replace('\\', "/");
        let root_ref = self.root.as_deref();
        let find_in_layer = |layer_staged: bool| -> Option<String> {
            self.root
                .as_ref()
                .and_then(|root| self.changes_by_root.get(root))
                .and_then(|state| state.snapshot.as_ref())
                .and_then(|snapshot| {
                    snapshot.layer_file_paths(layer_staged).into_iter().find(|p| {
                        let rel = gpui_glint::paths::display_relative_path(p, root_ref)
                            .replace('\\', "/");
                        rel == normalized || p.replace('\\', "/") == normalized
                    })
                })
        };
        let matched = find_in_layer(staged)
            .map(|p| (p, staged))
            .or_else(|| find_in_layer(!staged).map(|p| (p, !staged)));
        if let Some((exact, matched_staged)) = matched {
            self.pending_review_reveal = Some((normalized.clone(), line));
            self.open_worktree_diff(exact, matched_staged, cx);
            // If the DiffCard is already loaded (tab already open), sync annotations & reveal now.
            if let Some(doc) = self.active.and_then(|i| self.documents.get(i))
                && let DocumentView::Diff(diff) = &doc.view
                && let Some(card) = diff.card.clone()
            {
                let annotations = self.review_annotations_for_diff_path(&diff.path);
                card.update(cx, |c, cx| {
                    c.set_line_annotations(annotations, cx);
                    c.reveal_new_line(line, true, cx);
                });
                self.pending_review_reveal = None;
            }
        } else {
            self.open_file_at_line(rel_path, line, cx);
        }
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
}
