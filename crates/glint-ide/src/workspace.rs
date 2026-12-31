//! Standalone IDE workspace owning the project explorer, tabs, Git UI, LSP navigation, and notifications.
mod change_menus;
mod editor_nav;
mod git_changes;
mod git_branch_history;
mod git_log_view;
mod git_stashes;
mod lifecycle;
mod lsp_host;
mod lsp_navigation;
mod project_root;
mod render_documents;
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
    GitCommitEvent, GitCommitState, build_change_action_confirm_dialog, build_change_menu_entries,
    render_change_context_menu, render_commit_footer,
};
use crate::git_project;
use crate::language_tools;
use crate::lsp::{GoDefinitions, ProcessState, Server};
use crate::lsp_ui::{LspEvent, LspProblemsPanel, LspSymbol, LspView};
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
    FilePreview, FilePreviewEvent, FileTreeFuture, FileTreeLoadPage, FileTreeLoader,
    FileTreePanel, FileTreePanelConfig, FileTreePanelEvent, GitHistoryFuture, GitHistoryLoadResult,
    GitHistoryLoader, GitHistoryPanel, GitHistoryPanelConfig, GitHistoryPanelEvent,
    GitHistoryQuery, GitHistoryToolbarItem, Icon, IconButton, PopupMenuAction,
    PopupMenuEntry, SegmentOption, SegmentedControl, Skeleton, island_corners, open_context_popup,
};
use gpui_glint::theme::ThemePreset;
use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};
use git_branch_history::BranchAndHistoryState;
use lsp_host::LspHostState;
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
const SYMBOL_OUTLINE_WIDTH: f32 = 224.;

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

type GoSymbol = LspSymbol;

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
    tree: Entity<FileTreePanel>,
    git_history: Option<Entity<GitHistoryPanel>>,
    changes: Option<Entity<ChangeNavigation>>,
    pub(super) search: project_search_panel::SearchPanelState,
    status_breadcrumb: Entity<gpui_glint::components::PathBreadcrumb>,
    _status_breadcrumb_subscription: gpui::Subscription,
    pub mode: ExplorerMode,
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
    symbol_outline: Entity<crate::outline_ui::SymbolOutlineView>,
    symbol_outline_open: bool,
    symbol_outline_closing_until: Option<std::time::Instant>,
    symbol_outline_close_task: Option<Task<()>>,
    symbol_outline_sync_key: Option<(String, SharedString)>,
    symbol_outline_debounce: Option<Task<()>>,
    symbol_outline_lsp_task: Option<Task<()>>,
    _outline_subscription: gpui::Subscription,
    lsp_view: Entity<LspView>,
    lsp_problems: Entity<LspProblemsPanel>,
    lsp_host: LspHostState,
    _lsp_subscriptions: Vec<gpui::Subscription>,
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
    tree_refresh_pending: bool,
    file_reload_task: Option<Task<()>>,
    file_reload_pending: bool,
    diff_reload_task: Option<Task<()>>,
    diff_reload_pending: bool,
    tree_git_debounce: Option<Task<()>>,
    has_git_changes: bool,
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
    pub(super) fn theme(&self, cx: &gpui::App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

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
        struct ProjectFileTreeLoader;

        impl FileTreeLoader for ProjectFileTreeLoader {
            fn read_directory(
                &self,
                root: PathBuf,
                dir_path: String,
            ) -> FileTreeFuture<FileTreeLoadPage> {
                Box::pin(async move {
                    let path = if ssh_project::is_remote(&root)
                        && dir_path == root.to_string_lossy()
                    {
                        ssh_project::Remote::from_path(&root)?.directory
                    } else {
                        dir_path
                    };
                    let target = Target {
                        root: Some(root),
                        path,
                        line: None,
                        end_line: None,
                    };
                    match read(target).await? {
                        (_, _, Loaded::Directory(entries, truncated)) => {
                            Ok(FileTreeLoadPage { entries, truncated })
                        }
                        _ => Err("项目目录不可用".into()),
                    }
                })
            }

            fn load_git_statuses(
                &self,
                root: PathBuf,
            ) -> FileTreeFuture<std::collections::HashMap<String, gpui_glint::components::TreeGitStatus>>
            {
                Box::pin(async move {
                    if ssh_project::is_remote(&root) {
                        return Ok(std::collections::HashMap::new());
                    }
                    workspace_diff::tree_git_statuses(&root)
                })
            }
        }

        let tree = cx.new(|cx| {
            FileTreePanel::with_config(
                FileTreePanelConfig {
                    show_header: false,
                    background_visible: false,
                    history_action: true,
                    auto_load: false,
                    loader: Some(std::sync::Arc::new(ProjectFileTreeLoader)),
                    ..Default::default()
                },
                cx,
            )
        });
        cx.subscribe(&tree, |this, _, event: &FileTreePanelEvent, cx| match event {
            FileTreePanelEvent::OpenFile(path) => this.open(path.clone(), cx),
            FileTreePanelEvent::HistoryRequested { path } => {
                this.show_file_history(path.clone(), cx);
            }
            FileTreePanelEvent::GitStatusesUpdated { has_changes } => {
                this.has_git_changes = *has_changes;
                cx.notify();
            }
            FileTreePanelEvent::DirectoryRefreshed { silent, elapsed } => {
                if *silent {
                    let cooldown = crate::changes_watcher::cooldown_for_refresh(*elapsed);
                    let next_until = std::time::Instant::now() + cooldown;
                    this.changes_watch_cooldown_until = Some(
                        this.changes_watch_cooldown_until
                            .map_or(next_until, |existing| existing.max(next_until)),
                    );
                    if this.tree_refresh_pending {
                        this.tree_refresh_pending = false;
                        if let Some(watcher) = &this.changes_watcher {
                            watcher.wake_tree();
                        }
                    }
                }
                if let Some(index) = this
                    .active
                    .filter(|index| matches!(this.documents[*index].view, DocumentView::File(_)))
                {
                    let path = this.documents[index].path.clone();
                    this.tree.update(cx, |view, cx| {
                        view.set_selected_path(path, cx);
                    });
                }
                cx.notify();
            }
            FileTreePanelEvent::RevealInProject { .. } => {}
        })
        .detach();
        let search = project_search_panel::SearchPanelState::new(cx);
        let commit_state = cx.new(|_| GitCommitState::default());
        let lsp_view = cx.new(|_| LspView::new());
        let lsp_problems = cx.new(|cx| LspProblemsPanel::new(lsp_view.clone(), cx));
        let lsp_subscriptions = vec![
            cx.observe(&lsp_view, |_, _, cx| cx.notify()),
            cx.subscribe(&lsp_view, |this, _, event: &LspEvent, cx| {
                this.handle_lsp_event(event, cx);
            }),
        ];
        let symbol_outline = cx.new(crate::outline_ui::SymbolOutlineView::new);
        let outline_subscription = cx.subscribe(
            &symbol_outline,
            |this, _, event: &crate::outline_ui::SymbolOutlineEvent, cx| match event {
                crate::outline_ui::SymbolOutlineEvent::JumpToLine(line) => {
                    if let Some(path) = this.active_file_path() {
                        this.open_at(path, Some(*line), cx);
                    }
                }
                crate::outline_ui::SymbolOutlineEvent::Close => {
                    this.set_symbol_outline_open(false, cx);
                }
            },
        );
        let status_breadcrumb = cx.new(|_| {
            gpui_glint::components::PathBreadcrumb::new("")
                .above(true)
                .compact(true)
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
            git_history: None,
            changes: None,
            search,
            status_breadcrumb,
            _status_breadcrumb_subscription: status_breadcrumb_subscription,
            mode: ExplorerMode::Tree,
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
            symbol_outline,
            symbol_outline_open: false,
            symbol_outline_closing_until: None,
            symbol_outline_close_task: None,
            symbol_outline_sync_key: None,
            symbol_outline_debounce: None,
            symbol_outline_lsp_task: None,
            _outline_subscription: outline_subscription,
            lsp_view,
            lsp_problems,
            lsp_host: LspHostState::default(),
            _lsp_subscriptions: lsp_subscriptions,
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
            tree_refresh_pending: false,
            file_reload_task: None,
            file_reload_pending: false,
            diff_reload_task: None,
            diff_reload_pending: false,
            tree_git_debounce: None,
            has_git_changes: false,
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

}
