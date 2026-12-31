use super::*;
use crate::edits::Change;
use crate::git_changes_ui::{
    ChangeMenuIds, ChangeOrigin, CommitFooterIds, CommitFooterProps, GitChangeFileAction,
    build_change_action_confirm_dialog, build_change_menu_entries, render_change_context_menu,
    render_commit_footer,
};
use crate::project_changes::StagingQueue;
use gpui::Priority;
use gpui_glint::components::ChangeNavigationEvent;
use gpui_glint::components::{
    ChangeNavigation, ChangeRow, ChangeStatus, DiffCard, DiffCardEvent, PopupMenuEntry,
    PromptEditor, Scrollbar, ScrollbarState, Skeleton, Tooltip, open_context_popup,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};
use tokio::sync::oneshot;


#[derive(Default)]
pub struct State {
    pub open: bool,
    pub(crate) expanded: bool,
    pub selected: Option<PathBuf>,
    pub undo_task: Option<Task<()>>,
    pub(super) undo_notice: Option<(Uuid, String)>,
    pub(super) aggregates: RefCell<HashMap<String, (Vec<Uuid>, Rc<Vec<Change>>)>>,
    pub(super) summaries: RefCell<HashMap<String, (Vec<Uuid>, Entity<Summary>)>>,
    pub(super) diffs: RefCell<HashMap<String, (Uuid, Entity<DiffCard>)>>,
    pub(crate) workspace_mode: bool,
    pub(crate) single_mode: bool,
    pub(crate) single_change: Option<crate::edits::Change>,
    pub(super) turn_files: Option<Rc<Vec<Change>>>,
    pub(super) selected_staged: bool,
    pub(super) staging: StagingQueue,
    /// One in-flight commit-message request per repository.
    pub(crate) commit_generation: HashMap<PathBuf, Task<()>>,
    /// Whether the footer's model menu is open.
    pub(crate) commit_model_open: bool,
    pub(super) grouped_rows: RefCell<Option<(Rc<Vec<Change>>, bool, Rc<Vec<GitRow>>)>>,
    pub(super) grouped_list: RefCell<
        Option<(
            Rc<Vec<GitRow>>,
            Vec<gpui::EntityId>,
            gpui::ListState,
            Rc<Vec<Change>>,
        )>,
    >,
    pub(super) grouped_width: Cell<gpui::Pixels>,
    pub(crate) workspace_root: Option<PathBuf>,
    pub(super) workspace_files: Rc<Vec<Change>>,
    pub(super) workspace_sources: Rc<HashMap<PathBuf, crate::workspace_diff::Source>>,
    pub(super) virtual_files: RefCell<Option<VirtualFiles>>,
    pub(super) tree_cache: RefCell<Option<(String, Rc<Vec<Change>>, Rc<Vec<crate::workspace_tree::Row>>)>>,
    pub(super) collapsed_directories: HashMap<String, std::collections::HashSet<String>>,
    pub(super) workspace_notes: Vec<String>,
    pub(super) workspace_error: Option<String>,
    pub(super) workspace_task: Option<Task<()>>,
    pub(super) workspace_background_refresh: bool,
    pub(super) workspace_resync_pending: bool,
    pub(super) workspace_watch_root: Option<PathBuf>,
    pub(super) workspace_stamp: Option<crate::workspace_diff::RepositoryStamp>,
    pub(super) workspace_conflict_versions: Vec<(Vec<u8>, Option<crate::workspace_diff::FileStamp>)>,
    pub(super) workspace_watch_task: Option<Task<()>>,
    pub(super) workspace_probe_task: Option<Task<()>>,
    pub(super) workspace_sync_debounce: Option<Task<()>>,
    pub(super) workspace_conflicts_task: Option<Task<()>>,
    pub(super) workspace_stats_task: Option<Task<()>>,
    pub(super) diff_prefetch: Rc<RefCell<DiffPrefetch>>,
    pub(super) diff_prefetch_task: Option<Task<()>>,
    pub(super) workspace_revision: u64,
    pub(crate) conflicts: Vec<Entity<ConflictView>>,
    pub(crate) file_views: RefCell<HashMap<String, Entity<FileDiff>>>,
    pub(super) sidebar_scroll: ScrollHandle,
    pub(super) navigation_bar: ScrollbarState,
    pub(super) workspace_branch: Option<String>,
    pub(super) file_menu: Option<(
        PathBuf,
        String,
        bool,
        gpui::WindowId,
        gpui::Point<gpui::Pixels>,
    )>,
    pub(super) file_menu_focus: Option<gpui::FocusHandle>,
    pub(super) file_action: Option<GitChangeFileAction>,
    pub(super) file_action_focus: Vec<gpui::FocusHandle>,
    pub(super) file_action_task: Option<Task<()>>,
    pub(super) detail_scrolls: RefCell<HashMap<String, ScrollHandle>>,
    pub(super) detail_scrollbars: RefCell<HashMap<String, ScrollbarState>>,
    pub(super) navigation: RefCell<Option<(String, Entity<ChangeNavigation>)>>,
    pub(crate) navigation_width: Option<f32>,
    pub(crate) navigation_resize: Option<(gpui::Pixels, f32)>,
    pub(crate) navigation_maximum: Cell<f32>,
    pub(super) conflict_tree_cache: RefCell<
        Option<(
            String,
            Vec<gpui::EntityId>,
            Rc<Vec<crate::workspace_tree::Row>>,
        )>,
    >,
    pub(super) reveal_revision: u64,
    pub(super) reveal_pending: Cell<bool>,
}

mod actions;
mod file_diff;
mod prefetch;
mod sidebar;
mod staging;
mod summary_card;
mod sync;
#[cfg(test)]
mod tests;

pub(crate) use file_diff::ConflictView;
use file_diff::*;
use prefetch::*;
