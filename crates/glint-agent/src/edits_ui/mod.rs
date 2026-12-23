use super::*;
use crate::edits::Change;
use crate::git_changes_ui::{
    ChangeMenuIds, ChangeOrigin, CommitFooterIds, CommitFooterProps, GitChangeFileAction,
    build_change_menu_entries, render_change_action_dialog, render_change_context_menu,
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

type ListLink = Rc<RefCell<Option<(gpui::ListState, usize)>>>;

const DIFF_PREFETCH_DELAY: Duration = Duration::from_millis(150);
const DIFF_PREFETCH_CAPACITY: usize = 24;
const DIFF_ON_DEMAND_DIRECTORIES: &[&str] = &[
    "vendor",
    "node_modules",
    "third_party",
    "target",
    "dist",
    "build",
    "generated",
    ".next",
];

fn diff_on_demand(label: &str) -> bool {
    let Some((directory, _)) = label.rsplit_once('/') else {
        return false;
    };
    directory.split('/').any(|part| {
        DIFF_ON_DEMAND_DIRECTORIES
            .iter()
            .any(|directory| part.eq_ignore_ascii_case(directory))
    })
}

type DiffKey = (Uuid, bool, bool);
struct DiffPreview {
    change: Change,
    prepared: gpui_glint::components::PreparedDiff,
    cacheable: bool,
}
type DiffLoadResult = Result<DiffPreview, crate::workspace_diff::LoadError>;

fn prepare_workspace_diff(
    source: &crate::workspace_diff::Source,
    manual: bool,
    side_by_side: bool,
) -> DiffLoadResult {
    let mut change = crate::workspace_diff::load_with_options(source, manual)?;
    let lines = change.take_lines();
    let cacheable = lines.len() <= 4_000
        && change.before.as_deref().map_or(0, str::len) + change.after.len() <= 256 * 1024;
    let prepared = DiffCard::prepare(lines, side_by_side);
    Ok(DiffPreview {
        change,
        prepared,
        cacheable,
    })
}

#[derive(Default)]
pub(crate) struct DiffPrefetch {
    files: Rc<Vec<Change>>,
    side_by_side: bool,
    next: usize,
    attempted: HashSet<DiffKey>,
    ready: HashMap<DiffKey, DiffPreview>,
    // A click on this same version can take over the result of the current read.
    active: Option<(DiffKey, Option<oneshot::Sender<DiffLoadResult>>)>,
}

impl DiffPrefetch {
    fn update_inventory(&mut self, files: &Rc<Vec<Change>>, side_by_side: bool) {
        if self.side_by_side == side_by_side && Rc::ptr_eq(&self.files, files) {
            return;
        }
        let ids: HashSet<_> = files.iter().map(|file| file.id).collect();
        let valid = |(id, _, layout): &DiffKey| *layout == side_by_side && ids.contains(id);
        self.ready.retain(|key, _| valid(key));
        self.attempted.retain(valid);
        self.files = files.clone();
        self.side_by_side = side_by_side;
        self.next = 0;
    }

    fn has_pending(&self) -> bool {
        self.next < self.files.len() * 2 && self.ready.len() < DIFF_PREFETCH_CAPACITY
    }

    fn next_source(
        &mut self,
        sources: &HashMap<PathBuf, crate::workspace_diff::Source>,
    ) -> Option<(DiffKey, crate::workspace_diff::Source)> {
        while self.has_pending() {
            let file = &self.files[self.next / 2];
            let staged = self.next % 2 == 1;
            self.next += 1;
            let Some(source) = sources.get(&file.path) else {
                continue;
            };
            let changed = if staged {
                source.staged
            } else {
                source.unstaged
            };
            let key = (file.id, staged, self.side_by_side);
            if changed && !diff_on_demand(&source.label) && self.attempted.insert(key) {
                self.active = Some((key, None));
                return Some((key, source.for_layer(staged)));
            }
        }
        None
    }

    fn finish(&mut self, key: DiffKey, result: DiffLoadResult) {
        let Some((_, waiter)) = self.active.take() else {
            return;
        };
        if let Some(waiter) = waiter {
            let _ = waiter.send(result);
        } else if self.attempted.contains(&key)
            && let Ok(preview) = result
            && preview.cacheable
        {
            self.ready.insert(key, preview);
        }
    }
}

fn change_file_label(label: &str, tree: bool) -> String {
    if tree {
        label.rsplit('/').next().unwrap_or(label).to_owned()
    } else {
        label.to_owned()
    }
}

fn change_directory(row: &crate::workspace_tree::Row, staged: Option<bool>) -> ChangeRow {
    let crate::workspace_tree::Row::Directory {
        path,
        label,
        depth,
        count,
        collapsed,
    } = row
    else {
        unreachable!("expected a change directory")
    };
    ChangeRow::Directory {
        path: path.clone(),
        label: label.clone(),
        depth: *depth,
        count: *count,
        collapsed: *collapsed,
        staged,
    }
}

fn file_status_style(
    status: crate::workspace_diff::FileStatus,
    theme: ThemePreset,
) -> (&'static str, u32) {
    use crate::workspace_diff::FileStatus;
    if theme.is_solid_ide_dark() {
        let t = theme.tokens();
        return match status {
            FileStatus::Added => ("新增", t.success),
            FileStatus::Modified => ("修改", t.accent),
            FileStatus::Deleted => ("删除", t.danger),
            FileStatus::Renamed => ("重命名", t.accent_hover),
            FileStatus::Untracked => ("未跟踪", t.success),
        };
    }
    let dark = theme.is_dark();
    match status {
        FileStatus::Added => ("新增", if dark { 0x4bc26b } else { 0x257235 }),
        FileStatus::Modified => ("修改", if dark { 0xe5c07b } else { 0x966300 }),
        FileStatus::Deleted => ("删除", if dark { 0xff7b72 } else { 0xb42318 }),
        FileStatus::Renamed => ("重命名", if dark { 0x79b8ff } else { 0x0969da }),
        FileStatus::Untracked => ("未跟踪", if dark { 0xa8b0bd } else { 0x6e7781 }),
    }
}

#[derive(Clone)]
enum GitRow {
    Group(bool, usize),
    Directory(bool, crate::workspace_tree::Row),
    File(bool, usize, usize),
}

enum StageTarget {
    Files(Vec<crate::workspace_diff::Source>),
    Group(bool),
    Directory(String, bool),
}

impl GitRow {
    fn key(&self, files: &[Change]) -> String {
        match self {
            Self::Group(staged, _) => format!("group:{staged}"),
            Self::Directory(staged, crate::workspace_tree::Row::Directory { path, .. }) => {
                format!("dir:{staged}:{path}")
            }
            Self::File(staged, index, _) => {
                format!("file:{staged}:{}", files[*index].path.display())
            }
            _ => unreachable!(),
        }
    }
}

struct VirtualFiles {
    files: Rc<Vec<Change>>,
    rows: Option<Rc<Vec<crate::workspace_tree::Row>>>,
    scope: String,
    state: gpui::ListState,
    expanded: bool,
    measured_width: gpui::Pixels,
    prefix: usize,
    conflict_rows: Rc<Vec<crate::workspace_tree::Row>>,
}
fn watch_row<V: 'static>(view: &Entity<V>, link: ListLink, cx: &mut Context<AgentWorkspace>) {
    cx.observe(view, move |_, _, cx| {
        if let Some((list, index)) = &*link.borrow() {
            if *index < list.item_count() {
                list.remeasure_items(*index..*index + 1);
            }
            cx.notify();
        }
    })
    .detach();
}

#[derive(Default)]
pub struct State {
    pub open: bool,
    pub(super) expanded: bool,
    pub selected: Option<PathBuf>,
    pub undo_task: Option<Task<()>>,
    undo_notice: Option<(Uuid, String)>,
    aggregates: RefCell<HashMap<String, (Vec<Uuid>, Rc<Vec<Change>>)>>,
    summaries: RefCell<HashMap<String, (Vec<Uuid>, Entity<Summary>)>>,
    diffs: RefCell<HashMap<String, (Uuid, Entity<DiffCard>)>>,
    pub(super) workspace_mode: bool,
    pub(super) single_mode: bool,
    pub(super) single_change: Option<crate::edits::Change>,
    turn_files: Option<Rc<Vec<Change>>>,
    selected_staged: bool,
    staging: StagingQueue,
    /// One in-flight commit-message request per repository.
    pub(super) commit_generation: HashMap<PathBuf, Task<()>>,
    /// Whether the footer's model menu is open.
    pub(super) commit_model_open: bool,
    grouped_rows: RefCell<Option<(Rc<Vec<Change>>, bool, Rc<Vec<GitRow>>)>>,
    grouped_list: RefCell<
        Option<(
            Rc<Vec<GitRow>>,
            Vec<gpui::EntityId>,
            gpui::ListState,
            Rc<Vec<Change>>,
        )>,
    >,
    grouped_width: Cell<gpui::Pixels>,
    pub(super) workspace_root: Option<PathBuf>,
    workspace_files: Rc<Vec<Change>>,
    workspace_sources: Rc<HashMap<PathBuf, crate::workspace_diff::Source>>,
    virtual_files: RefCell<Option<VirtualFiles>>,
    tree_cache: RefCell<Option<(String, Rc<Vec<Change>>, Rc<Vec<crate::workspace_tree::Row>>)>>,
    collapsed_directories: HashMap<String, std::collections::HashSet<String>>,
    workspace_notes: Vec<String>,
    workspace_error: Option<String>,
    workspace_task: Option<Task<()>>,
    workspace_background_refresh: bool,
    workspace_resync_pending: bool,
    workspace_watch_root: Option<PathBuf>,
    workspace_stamp: Option<crate::workspace_diff::RepositoryStamp>,
    workspace_conflict_versions: Vec<(Vec<u8>, Option<crate::workspace_diff::FileStamp>)>,
    workspace_watch_task: Option<Task<()>>,
    workspace_probe_task: Option<Task<()>>,
    workspace_sync_debounce: Option<Task<()>>,
    workspace_conflicts_task: Option<Task<()>>,
    workspace_stats_task: Option<Task<()>>,
    diff_prefetch: Rc<RefCell<DiffPrefetch>>,
    diff_prefetch_task: Option<Task<()>>,
    workspace_revision: u64,
    pub(crate) conflicts: Vec<Entity<ConflictView>>,
    pub(super) file_views: RefCell<HashMap<String, Entity<FileDiff>>>,
    sidebar_scroll: ScrollHandle,
    navigation_bar: ScrollbarState,
    workspace_branch: Option<String>,
    file_menu: Option<(
        PathBuf,
        String,
        bool,
        gpui::WindowId,
        gpui::Point<gpui::Pixels>,
    )>,
    file_menu_focus: Option<gpui::FocusHandle>,
    file_action: Option<GitChangeFileAction>,
    file_action_focus: Vec<gpui::FocusHandle>,
    file_action_task: Option<Task<()>>,
    detail_scrolls: RefCell<HashMap<String, ScrollHandle>>,
    detail_scrollbars: RefCell<HashMap<String, ScrollbarState>>,
    navigation: RefCell<Option<(String, Entity<ChangeNavigation>)>>,
    pub(super) navigation_width: Option<f32>,
    pub(super) navigation_resize: Option<(gpui::Pixels, f32)>,
    pub(super) navigation_maximum: Cell<f32>,
    conflict_tree_cache: RefCell<
        Option<(
            String,
            Vec<gpui::EntityId>,
            Rc<Vec<crate::workspace_tree::Row>>,
        )>,
    >,
    reveal_revision: u64,
    reveal_pending: Cell<bool>,
}

impl AgentWorkspace {
    fn open_diff_file_menu(
        &mut self,
        path: PathBuf,
        label: String,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_diff_menu(path, label, false, position, window, cx);
    }

    fn open_diff_directory_menu(
        &mut self,
        directory: String,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .diff_repository_root()
            .unwrap_or_default()
            .join(&directory);
        self.open_diff_menu(path, directory, true, position, window, cx);
    }

    fn open_diff_menu(
        &mut self,
        path: PathBuf,
        label: String,
        directory: bool,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let items = self.diff_file_menu_entries(&path, &label, directory, cx);
        self.edits_ui.file_menu = None;
        if !open_context_popup(items, position, window, cx) {
            self.edits_ui.file_menu_focus = Some(focus);
            self.edits_ui.file_menu = Some((
                path,
                label,
                directory,
                window.window_handle().window_id(),
                position,
            ));
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn diff_file_menu_entries(
        &self,
        path: &std::path::Path,
        label: &str,
        directory: bool,
        cx: &Context<Self>,
    ) -> Vec<PopupMenuEntry> {
        let discard_target = if self.edits_ui.workspace_mode
            && self.edits_ui.workspace_root == self.diff_repository_root()
        {
            if directory {
                self.diff_repository_root().and_then(|root| {
                    let sources: Vec<_> = self
                        .workspace_directory_all_sources(label)
                        .cloned()
                        .collect();
                    (!sources.is_empty()).then(|| GitChangeFileAction::DiscardDirectory {
                        root,
                        directory: label.to_owned(),
                        sources,
                    })
                })
            } else {
                self.edits_ui
                    .workspace_sources
                    .get(path)
                    .cloned()
                    .map(|source| {
                        if source.status == crate::workspace_diff::FileStatus::Untracked {
                            GitChangeFileAction::DeleteUntracked(source)
                        } else {
                            GitChangeFileAction::DiscardTracked(source)
                        }
                    })
            }
        } else {
            None
        };
        build_change_menu_entries(
            ChangeMenuIds::DIFF,
            path,
            label,
            directory,
            discard_target,
            |this: &mut Self| this.edits_ui.file_menu = None,
            |this: &mut Self, action, window, cx| {
                this.edits_ui.file_menu = None;
                this.edits_ui.file_action = Some(action);
                this.edits_ui.file_action_focus = vec![cx.focus_handle(), cx.focus_handle()];
                window.focus(&this.edits_ui.file_action_focus[0], cx);
                cx.notify();
            },
            cx,
        )
    }

    pub(super) fn diff_file_overlays(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mut overlays = div().absolute().inset_0().size_full();
        if let Some((path, label, directory, owner, position)) = &self.edits_ui.file_menu
            && *owner == window.window_handle().window_id()
            && self.edits_ui.open
        {
            let items = self.diff_file_menu_entries(path, label, *directory, cx);
            overlays = overlays.child(render_change_context_menu(
                ChangeMenuIds::DIFF.menu,
                self.theme,
                *position,
                self.edits_ui.file_menu_focus.as_ref().unwrap(),
                items,
                |this: &mut Self| this.edits_ui.file_menu = None,
                cx,
            ));
        }
        if let Some(action) = &self.edits_ui.file_action {
            overlays = overlays.child(render_change_action_dialog(
                ChangeMenuIds::DIFF,
                self.theme,
                action,
                &self.edits_ui.file_action_focus,
                |this: &mut Self, window, cx| {
                    this.edits_ui.file_action = None;
                    window.focus(&this.composer.focus_handle(cx), cx);
                    cx.notify();
                },
                |this: &mut Self, window, cx| {
                    this.confirm_diff_file_action(cx);
                    window.focus(&this.composer.focus_handle(cx), cx);
                },
                cx,
            ));
        }
        overlays.into_any_element()
    }

    fn confirm_diff_file_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.edits_ui.file_action.take() else {
            return;
        };
        if self.edits_ui.file_action_task.is_some()
            || self.repository_change_busy(cx)
            || self.edits_ui.workspace_root != self.diff_repository_root()
        {
            self.edits_ui.workspace_error = Some("仓库状态正在变化，请刷新后重试。".into());
            cx.notify();
            return;
        }
        let root = self.diff_repository_root();
        let label = action.label();
        let work = cx.background_executor().spawn(async move { action.execute() });
        self.edits_ui.file_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.edits_ui.file_action_task = None;
                if this.diff_repository_root() == root {
                    match result {
                        Ok(()) => {
                            if let Some(root) = root.clone() {
                                this.git_commit.update(cx, |state, cx| {
                                    state.notify_workspace_changed(
                                        root,
                                        ChangeOrigin::DiffSidebar,
                                        cx,
                                    );
                                });
                            }
                            this.refresh_workspace_edits(cx);
                        }
                        Err(error) => {
                            this.edits_ui.workspace_error = Some(format!("{label}失败：{error}"))
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn conflict_rows(
        &self,
        conflicts: &[Entity<ConflictView>],
        scope: &str,
        cx: &App,
    ) -> Rc<Vec<crate::workspace_tree::Row>> {
        if self.history.workspace_display != crate::workspace_tree::DisplayMode::Tree {
            return Rc::new(
                (0..conflicts.len())
                    .map(|index| crate::workspace_tree::Row::File { index, depth: 0 })
                    .collect(),
            );
        }
        let ids = conflicts
            .iter()
            .map(|view| view.entity_id())
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.conflict_tree_cache.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|(key, cached, _)| key != scope || *cached != ids)
        {
            let files = conflicts
                .iter()
                .map(|view| {
                    let file = &view.read(cx).file;
                    Change::preview(
                        file.path.clone(),
                        file.label.clone(),
                        None,
                        "".into(),
                        Some((0, 0)),
                    )
                })
                .collect::<Vec<_>>();
            let empty = Default::default();
            let collapsed = self
                .edits_ui
                .collapsed_directories
                .get(scope)
                .unwrap_or(&empty);
            *cache = Some((
                scope.into(),
                ids,
                Rc::new(crate::workspace_tree::rows(&files, collapsed)),
            ));
        }
        cache.as_ref().unwrap().2.clone()
    }

    fn conflict_directory_row(
        &self,
        row: &crate::workspace_tree::Row,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let crate::workspace_tree::Row::Directory {
            path,
            label,
            depth,
            count,
            collapsed,
        } = row
        else {
            unreachable!()
        };
        let path = path.clone();
        let scope = scope.to_owned();
        ChangeNavigation::directory_element(
            format!("conflict-directory:{path}"),
            label.clone(),
            *depth,
            *count,
            *collapsed,
            self.theme,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let collapsed = this
                .edits_ui
                .collapsed_directories
                .entry(scope.clone())
                .or_default();
            if !collapsed.remove(&path) {
                collapsed.insert(path.clone());
            }
            this.edits_ui.conflict_tree_cache.borrow_mut().take();
            this.edits_ui.grouped_list.borrow_mut().take();
            cx.notify();
        }))
        .into_any_element()
    }

    pub(super) fn open_workspace_diff(&mut self, cx: &mut Context<Self>) {
        if self.history.active().project.is_none() {
            return;
        }
        self.page = crate::Page::Chat;
        self.git_ui.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.open_edits(None, cx);
        self.edits_ui.workspace_mode = true;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        self.refresh_workspace_edits(cx);
    }
    fn undo_session_edits(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.any_run_busy()
            || !self.queued_requests.is_empty()
            || self.edits_ui.undo_task.is_some()
        {
            return;
        }
        let files: Vec<_> = self
            .session_edits()
            .iter()
            .filter(|file| path.as_ref().is_none_or(|p| p == &file.path))
            .cloned()
            .collect();
        if files.is_empty() {
            return;
        }
        let session = self.history.active;
        let root = self.history.active().project.clone();
        let paths = files
            .iter()
            .map(|c| c.path.clone())
            .collect::<std::collections::HashSet<_>>();
        let records: Vec<_> = self
            .history
            .active()
            .messages
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        if let Err(error) = edits::verify_reversal_chain(
            records.clone(),
            &paths,
            &self.history.active().reverted_changes,
        ) {
            self.edits_ui.undo_notice = Some((session, error));
            cx.notify();
            return;
        }
        let by_path = edits::ids_by_path(records, &paths);
        self.edits_ui.undo_notice = Some((session, "正在撤销文件改动…".into()));
        self.composer.update(cx, |c, cx| c.set_disabled(true, cx));
        self.edits_ui.undo_task = Some(cx.spawn(async move |weak, cx| {
            let work_root = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if work_root.as_deref().is_some_and(ssh_project::is_remote) {
                        provider::Job::start(async move {
                            Ok(crate::undo::apply(files, work_root).await)
                        })
                        .map_err(|e| e.to_string())?
                        .result()
                        .await
                    } else {
                        Ok(crate::undo::apply(files, work_root).await)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.undo_task.take() {
                    task.detach();
                }
                let outcome = result.unwrap_or_else(|error| crate::undo::Outcome {
                    error: Some(error),
                    ..Default::default()
                });
                if let Some(session) = this.history.sessions.iter_mut().find(|s| s.id == session) {
                    for path in &outcome.restored {
                        if let Some(ids) = by_path.get(path) {
                            session.reverted_changes.extend(ids);
                        }
                    }
                    session.updated = chrono::Local::now();
                }
                let message = match outcome.error {
                    Some(error) => format!("已撤销 {} 个文件；{error}", outcome.restored.len()),
                    None => format!("已撤销 {} 个文件的会话改动", outcome.restored.len()),
                };
                this.edits_ui.undo_notice = Some((session, message));
                if this.history.active == session && !outcome.restored.is_empty() {
                    this.clear_edit_review();
                }
                this.edits_ui.aggregates.borrow_mut().clear();
                this.reload_preview_after_undo(&outcome.restored, cx);
                if this.edits_ui.open
                    && this.edits_ui.workspace_mode
                    && this.history.active().project == root
                {
                    this.refresh_workspace_edits(cx);
                }
                this.sync_skill_context(cx);
                this.save(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn checkpoint_rollback_file_count(&self, index: usize) -> usize {
        let session = self.history.active();
        if index + 1 >= session.messages.len() {
            return 0;
        }
        let records: Vec<_> = session.messages[index + 1..]
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        edits::aggregate_records_excluding(records, &session.reverted_changes).len()
    }

    pub(super) fn rollback_checkpoint_at(&mut self, index: usize, cx: &mut Context<Self>) {
        self.confirm_rollback = None;
        if self.any_run_busy()
            || !self.queued_requests.is_empty()
            || self.edits_ui.undo_task.is_some()
        {
            cx.notify();
            return;
        }
        let session_id = self.history.active;
        let session = self.history.active();
        if session.channel_group_member || index + 1 >= session.messages.len() {
            cx.notify();
            return;
        }
        let root = session.project.clone();
        let records: Vec<_> = session.messages[index + 1..]
            .iter()
            .flat_map(|m| m.tools.iter())
            .collect();
        let files = edits::aggregate_records_excluding(records.clone(), &session.reverted_changes);
        if files.is_empty() {
            self.finish_checkpoint_rollback(session_id, index, &[], root, cx);
            return;
        }
        let paths = files
            .iter()
            .map(|c| c.path.clone())
            .collect::<std::collections::HashSet<_>>();
        if let Err(error) =
            edits::verify_reversal_chain(records.clone(), &paths, &session.reverted_changes)
        {
            self.provider_error = Some(format!("无法回滚检查点：{error}"));
            self.edits_ui.undo_notice = Some((session_id, error));
            cx.notify();
            return;
        }
        let by_path = edits::ids_by_path(records, &paths);
        self.provider_error = None;
        self.edits_ui.undo_notice = Some((
            session_id,
            format!("正在回滚检查点（{} 个文件）…", files.len()),
        ));
        self.composer.update(cx, |c, cx| c.set_disabled(true, cx));
        self.edits_ui.undo_task = Some(cx.spawn(async move |weak, cx| {
            let work_root = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if work_root.as_deref().is_some_and(ssh_project::is_remote) {
                        provider::Job::start(async move {
                            Ok(crate::undo::apply(files, work_root).await)
                        })
                        .map_err(|e| e.to_string())?
                        .result()
                        .await
                    } else {
                        Ok(crate::undo::apply(files, work_root).await)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.undo_task.take() {
                    task.detach();
                }
                let busy = this.session_busy(this.history.active);
                this.composer.update(cx, |c, cx| c.set_disabled(busy, cx));
                let outcome = result.unwrap_or_else(|error| crate::undo::Outcome {
                    error: Some(error),
                    ..Default::default()
                });
                if let Some(error) = outcome.error {
                    if let Some(session) = this
                        .history
                        .sessions
                        .iter_mut()
                        .find(|s| s.id == session_id)
                    {
                        for path in &outcome.restored {
                            if let Some(ids) = by_path.get(path) {
                                session.reverted_changes.extend(ids);
                            }
                        }
                        session.updated = chrono::Local::now();
                    }
                    let message = if outcome.restored.is_empty() {
                        format!("无法回滚检查点：{error}")
                    } else {
                        format!(
                            "已恢复 {} 个文件，但回滚未完成（对话未截断）：{error}",
                            outcome.restored.len()
                        )
                    };
                    this.provider_error = Some(message.clone());
                    this.edits_ui.undo_notice = Some((session_id, message));
                    this.edits_ui.aggregates.borrow_mut().clear();
                    this.reload_preview_after_undo(&outcome.restored, cx);
                    this.save(cx);
                    cx.notify();
                    return;
                }
                this.finish_checkpoint_rollback(session_id, index, &outcome.restored, root, cx);
            });
        }));
        cx.notify();
    }

    fn finish_checkpoint_rollback(
        &mut self,
        session_id: Uuid,
        index: usize,
        restored: &[PathBuf],
        root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self
            .history
            .sessions
            .iter_mut()
            .find(|s| s.id == session_id)
        {
            if index + 1 < session.messages.len() {
                session.messages.truncate(index + 1);
            }
            session.model_changes.retain(|boundary, _| *boundary <= index);
            if session
                .compaction
                .as_ref()
                .is_some_and(|c| c.through > index)
            {
                session.compaction = None;
            }
            let remaining_records: Vec<_> = session
                .messages
                .iter()
                .flat_map(|m| m.tools.iter())
                .collect();
            let remaining_ids: std::collections::BTreeSet<_> =
                edits::ids(&remaining_records).into_iter().collect();
            session
                .reverted_changes
                .retain(|id| remaining_ids.contains(id));
            session.updated = chrono::Local::now();
        }
        let message = if restored.is_empty() {
            "已回滚对话到此检查点".to_owned()
        } else {
            format!("已回滚到此检查点，并恢复 {} 个文件", restored.len())
        };
        self.provider_error = None;
        self.edits_ui.undo_notice = Some((session_id, message));
        if self.history.active == session_id {
            self.clear_edit_review();
            self.open_conversation_at_latest();
        }
        self.edits_ui.aggregates.borrow_mut().clear();
        if !restored.is_empty() {
            self.reload_preview_after_undo(restored, cx);
        }
        if self.edits_ui.open
            && self.edits_ui.workspace_mode
            && self.history.active().project == root
        {
            self.refresh_workspace_edits(cx);
        }
        self.sync_skill_context(cx);
        self.save(cx);
        cx.notify();
    }
    fn cached_edits(&self, key: &str, records: Vec<&tools::ToolRecord>) -> Rc<Vec<Change>> {
        let excluded = &self.history.active().reverted_changes;
        let ids = edits::ids(&records)
            .into_iter()
            .filter(|id| !excluded.contains(id))
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.aggregates.borrow_mut();
        let entry = cache
            .entry(key.into())
            .or_insert_with(|| (Vec::new(), Rc::new(Vec::new())));
        if entry.0 != ids {
            *entry = (
                ids,
                Rc::new(edits::aggregate_records_excluding(records, excluded)),
            );
        }
        entry.1.clone()
    }

    fn session_edits(&self) -> Rc<Vec<Change>> {
        let mut records: Vec<_> = self
            .history
            .active()
            .messages
            .iter()
            .flat_map(|message| message.tools.iter())
            .collect();
        let running = self.session_busy(self.history.active);
        if running {
            records.extend(self.active_run().tool_activity.iter());
        }
        let live = self.active_run().subagents.lock().ok();
        if running {
            if let Some(live) = &live {
                for trace in live.iter() {
                    records.extend(trace.tools.iter());
                }
            }
        }
        self.filter_repository_edits(
            self.cached_edits(&format!("session:{}", self.history.active), records),
        )
    }

    pub fn latest_session_change(&self) -> Option<Change> {
        let active = self.history.active();
        for msg in active.messages.iter().rev() {
            for tool in msg.tools.iter().rev() {
                if let Some(change) = &tool.change {
                    return Some(change.clone());
                }
            }
        }
        let running = self.session_busy(self.history.active);
        if running {
            for tool in self.active_run().tool_activity.iter().rev() {
                if let Some(change) = &tool.change {
                    return Some(change.clone());
                }
            }
        }
        None
    }

    pub(super) fn clear_edit_review(&mut self) {
        self.edits_ui.turn_files = None;
        self.edits_ui.single_change = None;
        if self.edits_ui.single_mode {
            self.edits_ui.single_mode = false;
            self.edits_ui.open = false;
            self.edits_ui.selected = None;
        }
    }

    fn review_turn_files(
        &mut self,
        files: Rc<Vec<Change>>,
        selected: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = files.first() else { return };
        let path = selected.unwrap_or_else(|| first.path.clone());
        self.open_edits(Some(path), cx);
        self.edits_ui.single_mode = true;
        self.edits_ui.single_change = None;
        self.edits_ui.turn_files = Some(files);
    }

    pub fn open_single_edit(&mut self, change: Change, cx: &mut Context<Self>) {
        self.adopt_panel_repository(
            crate::panel_repositories::Panel::Diff,
            &change.path.to_string_lossy(),
            cx,
        );
        self.file_preview.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.edits_ui.open = true;
        self.edits_ui.workspace_mode = false;
        self.edits_ui.single_mode = true;
        self.edits_ui.selected = Some(change.path.clone());
        self.edits_ui.turn_files = None;
        self.edits_ui.single_change = Some(change);
        self.edits_ui.reveal_revision += 1;
        self.edits_ui.reveal_pending.set(true);
        cx.notify();
    }

    pub fn open_edits(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = &path {
            self.adopt_panel_repository(
                crate::panel_repositories::Panel::Diff,
                &path.to_string_lossy(),
                cx,
            );
        }
        self.file_preview.open = false;
        if !self.terminal_ui.bottom {
            self.terminal_ui.open = false;
        }
        self.edits_ui.open = true;
        self.edits_ui.workspace_mode = false;
        self.edits_ui.single_mode = false;
        self.edits_ui.selected = path;
        self.edits_ui.reveal_revision += 1;
        self.edits_ui.reveal_pending.set(true);
        cx.notify();
    }

    pub fn edit_diff(
        &self,
        scope: &str,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> Entity<DiffCard> {
        let key = format!("{scope}:{}", change.path.display());
        let mut cache = self.edits_ui.diffs.borrow_mut();
        let entry = cache.entry(key).or_insert_with(|| {
            let card = cx.new(|cx| {
                DiffCard::from_lines(cx, edits::language(&change.path), change.lines())
                    .name(change.label.clone())
                    .title_clickable(true)
                    .theme(self.theme)
            });
            let path = change.path.clone();
            cx.subscribe(&card, move |this, _, _: &DiffCardEvent, cx| {
                this.open_edits(Some(path.clone()), cx)
            })
            .detach();
            (change.id, card)
        });
        if entry.0 != change.id {
            entry
                .1
                .update(cx, |card, cx| card.set_lines(change.lines(), cx));
            entry.0 = change.id;
        }
        let card = &entry.1;
        card.update(cx, |card, cx| card.set_theme(self.theme, cx));
        card.clone()
    }

    pub fn edits_summary(
        &self,
        key: &str,
        records: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let files = self.cached_edits(key, records.iter().collect());
        if files.is_empty() {
            self.edits_ui.summaries.borrow_mut().remove(key);
            return div();
        }
        let ids = files.iter().map(|file| file.id).collect::<Vec<_>>();
        let mut cache = self.edits_ui.summaries.borrow_mut();
        let workspace = cx.entity().downgrade();
        let entry = cache.entry(key.into()).or_insert_with(|| {
            (
                Vec::new(),
                cx.new(|_| Summary {
                    key: key.to_owned(),
                    files: Rc::new(Vec::new()),
                    workspace,
                    theme: self.theme,
                    expanded: false,
                    expand_generation: 0,
                }),
            )
        });
        if entry.0 != ids || entry.1.read(cx).theme != self.theme {
            entry.1.update(cx, |summary, cx| {
                summary.files = files;
                summary.theme = self.theme;
                cx.notify();
            });
            entry.0 = ids;
        }
        div().w_full().child(entry.1.clone())
    }

    pub fn edits_button(&self, cx: &mut Context<Self>) -> gpui::Div {
        let files = self.session_edits();
        let p = self.theme.palette();
        // Quiet unless there is something to look at; hover carries the accent.
        let foreground = if files.is_empty() {
            p.text_muted
        } else {
            p.text
        };
        div().flex_shrink_0().child(
            Button::new(format!("变更 {}", files.len()))
                .icon(Icon::Pencil)
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Compact)
                .foreground(foreground)
                .theme(self.theme)
                .render()
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.edits_ui.open {
                        this.edits_ui.open = false;
                        cx.notify();
                    } else {
                        this.open_edits(None, cx);
                    }
                })),
        )
    }

    fn file_row(
        &self,
        file: &Change,
        scope: &str,
        link: Option<(gpui::ListState, usize)>,
        tree_depth: Option<usize>,
        can_undo: bool,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> Entity<FileDiff> {
        let key = format!("{scope}:{}", file.path.display());
        let mut views = self.edits_ui.file_views.borrow_mut();
        let view = views
            .entry(key)
            .or_insert_with(|| {
                let view = cx.new(|_| FileDiff::new(file.clone(), self.theme));
                watch_row(&view, view.read(cx).list_link.clone(), cx);
                view
            })
            .clone();
        drop(views);
        let workspace = cx.entity().downgrade();
        view.update(cx, |view, cx| {
            *view.list_link.borrow_mut() = link;
            let mut display_file = file.clone();
            if self.edits_ui.workspace_mode
                && let Some(source) = self.edits_ui.workspace_sources.get(&file.path)
            {
                let stats = if scope.ends_with(":staged") {
                    source.staged_stats
                } else if scope.ends_with(":unstaged") {
                    source.unstaged_stats
                } else {
                    source.stats
                };
                if let Some((a, r)) = stats {
                    display_file.added = a;
                    display_file.removed = r;
                }
            }
            view.set_file(&display_file, self.theme, cx);
            view.set_diff_style(self.history.diff_style, cx);
            if view.detail != self.edits_ui.expanded {
                view.detail = self.edits_ui.expanded;
                cx.notify();
            }
            if view.tree_depth != tree_depth {
                view.tree_depth = tree_depth;
                cx.notify();
            }
            view.source = if self.edits_ui.workspace_mode {
                self.edits_ui
                    .workspace_sources
                    .get(&file.path)
                    .map(|source| {
                        if scope.ends_with(":staged") {
                            source.for_layer(true)
                        } else if scope.ends_with(":unstaged") {
                            source.for_layer(false)
                        } else {
                            source.clone()
                        }
                    })
            } else {
                None
            };
            let status = view.source.as_ref().map(|source| source.status);
            if view.status != status {
                view.status = status;
                cx.notify();
            }
            if view.side_by_side != self.edits_ui.expanded {
                view.side_by_side = self.edits_ui.expanded;
                if let Some(card) = &view.card {
                    card.update(cx, |card, cx| card.set_side_by_side(view.side_by_side, cx));
                }
                cx.notify();
            }
            view.workspace = Some(workspace);
            view.prefetch = view
                .source
                .as_ref()
                .filter(|source| source.layer.is_some() && !diff_on_demand(&source.label))
                .map(|_| self.edits_ui.diff_prefetch.clone());
            let undo_visible = !self.edits_ui.workspace_mode && !self.edits_ui.single_mode;
            if view.undo_visible != undo_visible || view.undo_enabled != can_undo {
                view.undo_visible = undo_visible;
                view.undo_enabled = can_undo;
                cx.notify();
            }
            if reveal {
                view.reveal(self.edits_ui.reveal_revision, cx);
            }
        });
        view
    }

    fn virtual_workspace_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let rows = if self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree {
            let mut cache = self.edits_ui.tree_cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|(cached_scope, cached_files, _)| {
                    cached_scope != &scope || !Rc::ptr_eq(cached_files, &files)
                })
            {
                let empty = Default::default();
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .get(&scope)
                    .unwrap_or(&empty);
                *cache = Some((
                    scope.clone(),
                    files.clone(),
                    Rc::new(crate::workspace_tree::rows(&files, collapsed)),
                ));
            }
            Some(cache.as_ref().unwrap().2.clone())
        } else {
            None
        };
        let row_count = rows.as_ref().map_or(files.len(), |rows| rows.len());
        let conflicts = self.edits_ui.conflicts.clone();
        let conflict_scope = format!("{scope}:conflicts");
        let conflict_rows = self.conflict_rows(&conflicts, &conflict_scope, cx);
        let notes = self.edits_ui.workspace_notes.clone();
        let prefix = if conflicts.is_empty() {
            0
        } else {
            conflict_rows.len() + 1
        };
        let count = prefix + row_count + notes.len();
        let mut cached = self.edits_ui.virtual_files.borrow_mut();
        let same_rows = cached.as_ref().is_some_and(|cache| cache.rows == rows);
        if let Some(cache) = cached.as_mut() {
            if cache.scope == scope && cache.conflict_rows != conflict_rows {
                cache.state.splice(0..cache.prefix, prefix);
                cache.prefix = prefix;
                cache.conflict_rows = conflict_rows.clone();
            }
            if cache.scope == scope
                && !same_rows
                && cache.files.len() == files.len()
                && cache
                    .files
                    .iter()
                    .zip(files.iter())
                    .all(|(a, b)| a.id == b.id)
            {
                if let (Some(old), Some(new)) = (&cache.rows, &rows) {
                    if cache.state.item_count() == prefix + old.len() + notes.len() {
                        let common = old
                            .iter()
                            .zip(new.iter())
                            .take_while(|(a, b)| a == b)
                            .count();
                        let suffix = old[common..]
                            .iter()
                            .rev()
                            .zip(new[common..].iter().rev())
                            .take_while(|(a, b)| a == b)
                            .count();
                        cache.state.splice(
                            prefix + common..prefix + old.len() - suffix,
                            new.len() - common - suffix,
                        );
                        cache.state.clone().with_uniform_item_height(px(49.));
                        cache.rows = rows.clone();
                        cache.files = files.clone();
                    }
                }
            }
            if cache.scope == scope
                && same_rows
                && !Rc::ptr_eq(&cache.files, &files)
                && cache.state.item_count() == count
                && cache.files.len() == files.len()
                && cache
                    .files
                    .iter()
                    .zip(files.iter())
                    .all(|(a, b)| a.id == b.id)
            {
                // Background statistics must not reset scroll position or disclosures.
                cache.files = files.clone();
            }
        }
        if cached.as_ref().is_none_or(|cache| {
            cache.rows != rows || cache.scope != scope || !Rc::ptr_eq(&cache.files, &files)
        }) {
            let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(96.));
            state.reset_with_uniform_height(count, px(49.));
            *cached = Some(VirtualFiles {
                files: files.clone(),
                rows: rows.clone(),
                scope: scope.clone(),
                state,
                expanded: self.edits_ui.expanded,
                measured_width: px(0.),
                prefix,
                conflict_rows: conflict_rows.clone(),
            });
        }
        let cached = cached.as_mut().unwrap();
        if cached.expanded != self.edits_ui.expanded {
            cached.expanded = self.edits_ui.expanded;
            cached.state.remeasure();
        }
        let state = cached.state.clone();
        let link_state = state.clone();
        let weak = cx.entity().downgrade();
        let layout_weak = weak.clone();
        let list = gpui::list(state.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| {
                if prefix > 0 && index == 0 {
                    return div()
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::GitConflict.render(13.))
                        .child(format!("待解决冲突 · {}", conflicts.len()))
                        .into_any_element();
                }
                if index < prefix {
                    let (file_index, depth) = match &conflict_rows[index - 1] {
                        crate::workspace_tree::Row::Directory { .. } => {
                            return this.conflict_directory_row(
                                &conflict_rows[index - 1],
                                &conflict_scope,
                                cx,
                            );
                        }
                        crate::workspace_tree::Row::File { index, depth } => (*index, *depth),
                    };
                    let view = &conflicts[file_index];
                    view.update(cx, |view, cx| {
                        let depth = (this.history.workspace_display
                            == crate::workspace_tree::DisplayMode::Tree)
                            .then_some(depth);
                        if view.tree_depth != depth {
                            view.tree_depth = depth;
                            cx.notify();
                        }
                        *view.list_link.borrow_mut() = Some((link_state.clone(), index));
                        if view.theme != this.theme {
                            view.theme = this.theme;
                            view.editor
                                .update(cx, |editor, cx| editor.set_theme(this.theme, cx));
                            cx.notify();
                        }
                    });
                    return view.clone().into_any_element();
                }
                let row_index = index - prefix;
                let (file_index, depth) = match rows.as_ref().and_then(|rows| rows.get(row_index)) {
                    Some(crate::workspace_tree::Row::Directory {
                        path,
                        label,
                        depth,
                        count,
                        collapsed,
                    }) => {
                        let path = path.clone();
                        let directory_scope = scope.clone();
                        let selector = format!("workspace-directory:{path}");
                        let p = this.theme.palette();
                        return div()
                            .id(SharedString::from(format!(
                                "workspace-directory:{scope}:{path}"
                            )))
                            .debug_selector(move || selector.clone())
                            .h(px(34.))
                            .pr_3()
                            .pl(px(12. + *depth as f32 * 16.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .child(
                                Icon::disclosure(13., !*collapsed)
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted)),
                            )
                            .child(
                                Icon::Folder
                                    .render(15.)
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text_muted)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .child(label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(count.to_string()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let collapsed = this
                                    .edits_ui
                                    .collapsed_directories
                                    .entry(directory_scope.clone())
                                    .or_default();
                                if !collapsed.remove(&path) {
                                    collapsed.insert(path.clone());
                                }
                                this.edits_ui.tree_cache.borrow_mut().take();
                                cx.notify();
                            }))
                            .into_any_element();
                    }
                    Some(crate::workspace_tree::Row::File { index, depth }) => {
                        (*index, Some(*depth))
                    }
                    None => (row_index, None),
                };
                if row_index < row_count {
                    if let Some(file) = files.get(file_index) {
                        return this
                            .file_row(
                                file,
                                &scope,
                                Some((link_state.clone(), index)),
                                depth,
                                false,
                                false,
                                cx,
                            )
                            .into_any_element();
                    }
                }
                div()
                    .px_3()
                    .text_size(px(11.))
                    .text_color(rgb(this.theme.palette().text_muted))
                    .child(
                        notes
                            .get(row_index.saturating_sub(row_count))
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .w_full();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .on_children_prepainted(move |_, _, cx| {
                let _ = layout_weak.update(cx, |this, cx| {
                    let mut cache = this.edits_ui.virtual_files.borrow_mut();
                    let Some(cache) = cache.as_mut() else {
                        return;
                    };
                    let width = cache.state.viewport_bounds().size.width;
                    if width > px(0.) && cache.measured_width != width {
                        cache.measured_width = width;
                        // GPUI clears all off-screen height hints on the first paint
                        // and on width changes. Restore estimates after that pass,
                        // retaining actual heights for measured/open Diff rows.
                        cache.state.clone().with_uniform_item_height(px(49.));
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .child(list)
    }

    pub fn edits_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let workspace_mode = self.edits_ui.workspace_mode;
        let root_matches = self.edits_ui.workspace_root == self.diff_repository_root();
        let files = if workspace_mode {
            if root_matches {
                self.edits_ui.workspace_files.clone()
            } else {
                Rc::new(Vec::new())
            }
        } else if self.edits_ui.single_mode {
            if let Some(files) = &self.edits_ui.turn_files {
                files.clone()
            } else if let Some(change) = &self.edits_ui.single_change {
                Rc::new(vec![change.clone()])
            } else if let Some(latest) = self.latest_session_change() {
                Rc::new(vec![latest])
            } else {
                Rc::new(Vec::new())
            }
        } else {
            self.session_edits()
        };
        let reveal_index = if workspace_mode {
            None
        } else {
            files
                .iter()
                .position(|file| Some(&file.path) == self.edits_ui.selected.as_ref())
        };
        let workspace = cx.entity();
        let mut list = div()
            .on_children_prepainted(move |_, _, cx| {
                workspace.update(cx, |this, cx| {
                    if this.edits_ui.reveal_pending.replace(false) {
                        if let Some(index) = reveal_index {
                            this.edits_ui.sidebar_scroll.scroll_to_item(index);
                        } else {
                            this.edits_ui
                                .sidebar_scroll
                                .set_offset(point(px(0.), px(0.)));
                        }
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("edited-files-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.edits_ui.sidebar_scroll)
            .flex()
            .flex_col();
        let scope = if workspace_mode {
            format!("workspace:{:?}", self.edits_ui.workspace_root)
        } else if self.edits_ui.single_mode {
            if let Some(files) = &self.edits_ui.turn_files {
                format!("turn:{}:{}", self.history.active, files[0].id)
            } else if let Some(change) = &self.edits_ui.single_change {
                format!("single:{}", change.id)
            } else {
                format!("single:{}", self.history.active)
            }
        } else {
            format!("session:{}", self.history.active)
        };
        let grouped = workspace_mode && root_matches && self.edits_ui.workspace_sources.len() > 0;
        let virtualized = !grouped
            && !self.edits_ui.expanded
            && workspace_mode
            && (files.len() + self.edits_ui.conflicts.len() > 128
                || ((!files.is_empty() || !self.edits_ui.conflicts.is_empty())
                    && self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree));
        if virtualized {
            list = div()
                .id("edited-files-scroll")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.virtual_workspace_files(files.clone(), scope.clone(), cx));
        }
        if !grouped
            && !self.edits_ui.expanded
            && !virtualized
            && workspace_mode
            && root_matches
            && !self.edits_ui.conflicts.is_empty()
        {
            for view in &self.edits_ui.conflicts {
                view.update(cx, |view, cx| {
                    if view.tree_depth.take().is_some() {
                        cx.notify();
                    }
                    view.list_link.borrow_mut().take();
                    if view.theme != self.theme {
                        view.theme = self.theme;
                        view.editor
                            .update(cx, |editor, cx| editor.set_theme(self.theme, cx));
                        cx.notify();
                    }
                });
            }
            list = list
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::GitConflict.render(13.))
                        .child(format!("待解决冲突 · {}", self.edits_ui.conflicts.len())),
                )
                .children(self.edits_ui.conflicts.iter().cloned());
        }
        let can_undo = !workspace_mode
            && !self.edits_ui.single_mode
            && !self.any_run_busy()
            && self.edits_ui.undo_task.is_none()
            && self.queued_requests.is_empty();
        if !grouped && !self.edits_ui.expanded && !virtualized {
            for (index, file) in files.iter().enumerate() {
                let view = self.file_row(
                    file,
                    &scope,
                    None,
                    None,
                    can_undo,
                    reveal_index == Some(index),
                    cx,
                );
                list = list.child(view);
            }
        }
        if grouped && !self.edits_ui.expanded {
            list = self.compact_workspace_files(files.clone(), scope.clone(), cx);
        }
        let workspace_status = if !workspace_mode {
            None
        } else if !root_matches {
            Some("项目已切换，请刷新工作区变更。".to_owned())
        } else if self.edits_ui.staging.busy() {
            Some("正在更新暂存区…".to_owned())
        } else if self.edits_ui.workspace_task.is_some() {
            Some("正在读取 Git 工作区文件清单…".to_owned())
        } else if self.edits_ui.workspace_conflicts_task.is_some() {
            Some("文件清单已就绪，正在读取冲突详情…".to_owned())
        } else if self.edits_ui.workspace_stats_task.is_some() {
            Some("文件清单已就绪，正在后台统计改动行数…".to_owned())
        } else {
            self.edits_ui.workspace_error.clone()
        };
        let source_weak = cx.entity().downgrade();
        let mut body = div()
            .when(self.edits_ui.expanded, |body| body.w_full())
            .when(!self.edits_ui.expanded, |body| {
                body.w(px(self.layout.right_sidebar_width))
            })
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .border_l_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.panel))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.edits_ui.single_mode {
                                format!(
                                    "{} · {}",
                                    if self.edits_ui.turn_files.is_some() {
                                        "本轮变更"
                                    } else {
                                        "单次修改"
                                    },
                                    files.len()
                                )
                            } else if workspace_mode
                                && files.is_empty()
                                && (self.edits_ui.workspace_task.is_some()
                                    || (self.edits_ui.workspace_conflicts_task.is_some()
                                        && self.edits_ui.conflicts.is_empty()))
                            {
                                "文件变更 · 读取中".into()
                            } else {
                                format!(
                                    "文件变更 · {}",
                                    files.len()
                                        + if workspace_mode && root_matches {
                                            self.edits_ui.conflicts.len()
                                        } else {
                                            0
                                        }
                                )
                            }),
                    )
                    .children(self.repository_select(crate::panel_repositories::Panel::Diff, cx))
                    .when(!workspace_mode && !self.edits_ui.single_mode, |header| {
                        header
                            .child(
                                Button::new("全部撤销")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .when(!can_undo || files.is_empty(), |button| button.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "undo-session-changes".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.undo_session_edits(None, cx)
                                    })),
                            )
                            .child(div().w(px(1.)).h(px(14.)).bg(rgb(p.border)))
                    })
                    .child(
                        IconButton::new(
                            if self.edits_ui.expanded {
                                Icon::Collapse
                            } else {
                                Icon::Expand
                            },
                            if self.edits_ui.expanded {
                                "恢复侧栏 Diff"
                            } else {
                                "展开 Diff，左右对照"
                            },
                        )
                        .plain()
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "edits-panel-expand".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edits_ui.expanded = !this.edits_ui.expanded;
                            cx.notify();
                        })),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭面板")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edits_ui.open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "diff-source-toolbar".into())
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new(if self.edits_ui.turn_files.is_some() {
                                "本轮变更"
                            } else {
                                "单次修改"
                            }),
                            SegmentOption::new("会话记录"),
                            SegmentOption::new("Git 工作区"),
                        ])
                        .id("edit-diff-source")
                        .compact()
                        .selected(if workspace_mode {
                            2
                        } else if self.edits_ui.single_mode {
                            0
                        } else {
                            1
                        })
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = source_weak.update(cx, |this, cx| {
                                match index {
                                    0 => {
                                        this.edits_ui.workspace_mode = false;
                                        this.edits_ui.single_mode = true;
                                        if this.edits_ui.turn_files.is_none()
                                            && this.edits_ui.single_change.is_none()
                                        {
                                            this.edits_ui.single_change =
                                                this.latest_session_change();
                                            if let Some(change) = &this.edits_ui.single_change {
                                                this.edits_ui.selected = Some(change.path.clone());
                                            }
                                        }
                                        this.edits_ui.reveal_pending.set(true);
                                    }
                                    1 => {
                                        this.edits_ui.workspace_mode = false;
                                        this.edits_ui.single_mode = false;
                                        this.edits_ui.reveal_pending.set(true);
                                    }
                                    2 => {
                                        this.edits_ui.workspace_mode = true;
                                        this.edits_ui.single_mode = false;
                                        this.edits_ui.reveal_pending.set(true);
                                        this.refresh_workspace_edits(cx);
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            });
                        })
                        .render(),
                    )
                    .when(workspace_mode && root_matches, |row| {
                        row.children(self.edits_ui.workspace_branch.as_ref().map(|branch| {
                            Tooltip::new(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .max_w(px(200.))
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(Icon::GitBranch.render(13.))
                                    .child(div().truncate().child(branch.clone())),
                                format!("当前分支：{branch}"),
                            )
                            .theme(self.theme)
                            .render(cx)
                        }))
                    })
                    .child(div().flex_1().min_w_0().overflow_hidden().when_some(
                        workspace_status,
                        |slot, status| {
                            slot.child(
                                Tooltip::new(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(status.clone()),
                                    status,
                                )
                                .theme(self.theme)
                                .render(cx)
                                .w_full()
                                .min_w_0(),
                            )
                        },
                    ))
                    .when(workspace_mode, |row| {
                        row.child(
                            Tooltip::new(
                                IconButton::new(Icon::Refresh, "刷新 Git 工作区")
                                    .plain()
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_workspace_edits(cx)
                                    })),
                                "刷新 Git 工作区",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    }),
            );
        if let Some((id, message)) = &self.edits_ui.undo_notice
            && *id == self.history.active
        {
            body = body.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child(message.clone()),
            );
        }
        if workspace_mode {
            if root_matches && !virtualized {
                for note in &self.edits_ui.workspace_notes {
                    list = list.child(
                        div()
                            .px_3()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(note.clone()),
                    );
                }
            }
        }
        if files.is_empty()
            && (!workspace_mode
                || self.edits_ui.conflicts.is_empty()
                    && self.edits_ui.workspace_task.is_none()
                    && self.edits_ui.workspace_conflicts_task.is_none()
                    && self.edits_ui.workspace_error.is_none())
        {
            list = list.child(
                div()
                    .flex_1()
                    .min_h(px(160.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_6()
                    .text_center()
                    .text_color(rgb(p.text_muted))
                    .child(
                        if workspace_mode {
                            Icon::CheckCircle
                        } else {
                            Icon::Text
                        }
                        .render(22.)
                        .opacity(0.45),
                    )
                    .child(div().text_size(px(12.)).child(if workspace_mode {
                        "暂无可显示的文本变更。"
                    } else if self.edits_ui.single_mode {
                        "当前会话暂无单次修改记录。"
                    } else {
                        "当前会话暂无文件工具记录的修改。"
                    })),
            );
        }
        let loading_files = workspace_mode
            && root_matches
            && files.is_empty()
            && self.edits_ui.conflicts.is_empty()
            && self.edits_ui.workspace_task.is_some();
        if self.edits_ui.expanded && !loading_files {
            list =
                self.expanded_edit_files(files.clone(), scope, can_undo, root_matches, window, cx);
        }
        if loading_files {
            list = list.child(
                div()
                    .p_3()
                    .debug_selector(|| "workspace-files-loading-skeleton".into())
                    .child(
                        Skeleton::new("workspace-files-loading")
                            .lines(8)
                            .height(12.)
                            .gap(20.)
                            .theme(self.theme),
                    ),
            );
        }
        let has_commit_draft = self
            .diff_repository_root()
            .is_some_and(|root| self.git_commit.read(cx).has_nonempty_draft(&root, cx));
        let commit_active = self.git_commit.read(cx).is_committing()
            || self
                .diff_repository_root()
                .is_some_and(|root| self.edits_ui.commit_generation.contains_key(&root));
        let show_commit_footer = workspace_mode
            && !self.edits_ui.expanded
            && (!files.is_empty()
                || !self.edits_ui.conflicts.is_empty()
                || has_commit_draft
                || commit_active);
        body.child(list)
            .when(show_commit_footer, |body| {
                body.children(self.git_commit_footer(cx))
            })
    }

    fn expanded_edit_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        can_undo: bool,
        root_matches: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::workspace_tree::Row;
        let p = self.theme.palette();
        let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
        let grouped = self.edits_ui.workspace_mode
            && root_matches
            && (!self.edits_ui.workspace_sources.is_empty() || !self.edits_ui.conflicts.is_empty());
        let conflicts = if grouped {
            self.edits_ui.conflicts.as_slice()
        } else {
            &[]
        };
        let mut rows = Vec::new();
        if !conflicts.is_empty() {
            rows.push(ChangeRow::Group {
                title: "待解决冲突".into(),
                count: conflicts.len(),
                staged: None,
            });
            for row in self
                .conflict_rows(conflicts, &format!("{scope}:conflicts"), cx)
                .iter()
            {
                match row {
                    Row::File { index, depth } => {
                        let file = &conflicts[*index].read(cx).file;
                        rows.push(ChangeRow::File {
                            path: file.path.to_string_lossy().into_owned(),
                            label: change_file_label(&file.label, tree),
                            depth: *depth,
                            status: Some(ChangeStatus::Conflict),
                            staged: false,
                            additions: None,
                            deletions: None,
                            binary: false,
                        });
                    }
                    directory => rows.push(change_directory(directory, None)),
                }
            }
        }
        if grouped {
            for row in self.git_group_rows(files.clone(), &scope).iter() {
                rows.push(match row {
                    GitRow::Group(staged, count) => ChangeRow::Group {
                        title: if *staged { "已暂存" } else { "未暂存" }.into(),
                        count: *count,
                        staged: Some(*staged),
                    },
                    GitRow::Directory(staged, row) => change_directory(row, Some(*staged)),
                    GitRow::File(staged, index, depth) => {
                        let file = &files[*index];
                        let source = &self.edits_ui.workspace_sources[&file.path];
                        let stats = source.layer_stats(*staged);
                        ChangeRow::File {
                            path: file.path.to_string_lossy().into_owned(),
                            label: change_file_label(&file.label, tree),
                            depth: *depth,
                            status: Some(source.layer_status(*staged).into()),
                            staged: *staged,
                            additions: stats.map(|(added, _)| added),
                            deletions: stats.map(|(_, removed)| removed),
                            binary: source.stats_ready && stats.is_none(),
                        }
                    }
                });
            }
        } else {
            let tree_rows = if tree {
                let mut cache = self.edits_ui.tree_cache.borrow_mut();
                if cache
                    .as_ref()
                    .is_none_or(|(key, cached, _)| key != &scope || !Rc::ptr_eq(cached, &files))
                {
                    let empty = Default::default();
                    let collapsed = self
                        .edits_ui
                        .collapsed_directories
                        .get(&scope)
                        .unwrap_or(&empty);
                    *cache = Some((
                        scope.clone(),
                        files.clone(),
                        Rc::new(crate::workspace_tree::rows(&files, collapsed)),
                    ));
                }
                cache.as_ref().unwrap().2.clone()
            } else {
                Rc::new(
                    (0..files.len())
                        .map(|index| Row::File { index, depth: 0 })
                        .collect(),
                )
            };
            rows.extend(tree_rows.iter().map(|row| match row {
                Row::File { index, depth } => {
                    let file = &files[*index];
                    ChangeRow::File {
                        path: file.path.to_string_lossy().into_owned(),
                        label: change_file_label(&file.label, tree),
                        depth: *depth,
                        status: None,
                        staged: false,
                        additions: Some(file.added),
                        deletions: Some(file.removed),
                        binary: false,
                    }
                }
                directory => change_directory(directory, None),
            }));
        }
        let selected = self
            .edits_ui
            .selected
            .as_ref()
            .filter(|path| {
                conflicts
                    .iter()
                    .any(|view| &view.read(cx).file.path == *path)
                    || files.iter().any(|file| &file.path == *path)
            })
            .cloned()
            .or_else(|| {
                conflicts
                    .first()
                    .map(|view| view.read(cx).file.path.clone())
            })
            .or_else(|| {
                files
                    .iter()
                    .find(|file| !grouped || !diff_on_demand(&file.label))
                    .map(|file| file.path.clone())
            });
        let selected_layer = selected
            .as_ref()
            .filter(|_| grouped)
            .and_then(|path| self.edits_ui.workspace_sources.get(path))
            .is_some_and(|source| {
                if self.edits_ui.selected_staged {
                    source.staged
                } else {
                    !source.unstaged
                }
            });
        let navigation = self.expanded_change_navigation(
            &scope,
            rows,
            selected
                .as_ref()
                .map(|path| (path.to_string_lossy().into_owned(), selected_layer)),
            grouped,
            window,
            cx,
        );
        let mut detail_bar = None;
        let mut conflict_header = None;
        let mut detail = div()
            .id("expanded-diff-content")
            .debug_selector(|| "expanded-diff-content".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll();
        if let Some(path) = selected.as_ref() {
            if let Some(view) = conflicts
                .iter()
                .find(|view| &view.read(cx).file.path == path)
            {
                let scroll_key = format!("{scope}:{}", path.display());
                let scroll = self
                    .edits_ui
                    .detail_scrolls
                    .borrow_mut()
                    .entry(scroll_key.clone())
                    .or_default()
                    .clone();
                let state = self
                    .edits_ui
                    .detail_scrollbars
                    .borrow_mut()
                    .entry(scroll_key)
                    .or_default()
                    .clone();
                detail_bar = Some(
                    Scrollbar::vertical(&scroll, &state)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "diff-detail-vertical-scrollbar".into())
                        .absolute()
                        .right_0()
                        .top_0(),
                );
                detail = detail.track_scroll(&scroll).pr(px(12.));
                view.update(cx, |view, cx| {
                    view.reveal(scroll.clone(), self.edits_ui.reveal_revision, cx);
                    if view.tree_depth.take().is_some()
                        || !view.expanded
                        || view.theme != self.theme
                    {
                        cx.notify();
                    }
                    view.list_link.borrow_mut().take();
                    view.expanded = true;
                    view.theme = self.theme;
                    view.editor
                        .update(cx, |editor, cx| editor.set_theme(self.theme, cx));
                });
                conflict_header = Some(view.read(cx).file_header());
                detail = detail.child(view.clone());
            } else if let Some(file) = files.iter().find(|file| &file.path == path) {
                let group_scope = if grouped {
                    format!(
                        "{scope}:{}",
                        if selected_layer { "staged" } else { "unstaged" }
                    )
                } else {
                    scope.clone()
                };
                detail = detail
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(self.file_row(file, &group_scope, None, None, can_undo, false, cx));
            }
        }
        if selected.is_none() {
            detail = detail.child(
                div()
                    .p_4()
                    .text_color(rgb(p.text_muted))
                    .child("选择左侧文件查看 Diff。"),
            );
        }
        if self.edits_ui.workspace_mode {
            detail = detail.children(
                self.edits_ui
                    .workspace_notes
                    .iter()
                    .map(|note| div().px_3().text_size(px(11.)).child(note.clone())),
            );
        }
        let weak = cx.entity().downgrade();
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let width: f32 = bounds
                        .iter()
                        .map(|bounds| f32::from(bounds.size.width))
                        .sum();
                    let maximum = (width - 320.).clamp(180., 800.);
                    this.edits_ui.navigation_maximum.set(maximum);
                    if this.edits_ui.navigation_width.unwrap_or(260.) > maximum {
                        this.edits_ui.navigation_width = Some(maximum);
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("expanded-diff-layout")
            .debug_selector(|| "expanded-diff-layout".into())
            .flex_1()
            .min_h_0()
            .flex()
            .child(self.diff_navigation(navigation, cx))
            .child({
                let dragging = self.edits_ui.navigation_resize.is_some();
                div()
                    .id("diff-navigation-resize")
                    .debug_selector(|| "diff-navigation-resize".into())
                    .group("diff-navigation-resize-group")
                    .w(px(5.))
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
                            .bg(rgb(if dragging { p.accent } else { p.border }))
                            .group_hover("diff-navigation-resize-group", move |style| {
                                style.w(px(2.)).bg(rgb(p.accent))
                            }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            this.edits_ui.navigation_resize = Some((
                                event.position.x,
                                this.edits_ui.navigation_width.unwrap_or(260.),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .children(conflict_header)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(detail)
                            .children(detail_bar),
                    ),
            )
    }
    fn expanded_change_navigation(
        &self,
        scope: &str,
        rows: Vec<ChangeRow>,
        selected: Option<(String, bool)>,
        grouped: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChangeNavigation> {
        let mut cached = self.edits_ui.navigation.borrow_mut();
        let navigation = match cached.as_ref() {
            Some((key, navigation)) if key == scope => navigation.clone(),
            _ => {
                let navigation = cx.new(|cx| {
                    ChangeNavigation::new(cx)
                        .stage_controls(true)
                        .background_visible(false)
                });
                let scope = scope.to_owned();
                let event_scope = scope.clone();
                cx.subscribe_in(&navigation, window, move |this, _, event, window, cx| {
                    this.handle_change_navigation(event, &event_scope, window, cx);
                })
                .detach();
                *cached = Some((scope, navigation.clone()));
                navigation
            }
        };
        let mut blocked = HashSet::new();
        let mut available = [false; 2];
        let mut directories = [HashSet::new(), HashSet::new()];
        if grouped {
            let busy = self.workspace_stage_busy(cx);
            let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
            for source in self.edits_ui.workspace_sources.values() {
                if busy {
                    blocked.insert(source.path.to_string_lossy().into_owned());
                } else {
                    available[0] |= source.unstaged;
                    available[1] |= source.staged;
                    if tree {
                        let mut directory = source.label.as_str();
                        while let Some((parent, _)) = directory.rsplit_once('/') {
                            if source.unstaged {
                                directories[0].insert(parent.to_owned());
                            }
                            if source.staged {
                                directories[1].insert(parent.to_owned());
                            }
                            directory = parent;
                        }
                    }
                }
            }
        }
        let intents = if grouped {
            self.edits_ui.staging.intents()
        } else {
            HashMap::new()
        };
        navigation.update(cx, |navigation, cx| {
            navigation.set_theme(self.theme, cx);
            navigation.set_rows(rows, cx);
            navigation.set_selected(selected, cx);
            navigation.set_stage_availability(blocked, available, cx);
            navigation.set_stage_directory_availability(directories, cx);
            navigation.set_stage_intents(intents, cx);
        });
        navigation
    }

    fn handle_change_navigation(
        &mut self,
        event: &ChangeNavigationEvent,
        scope: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChangeNavigationEvent::Select { path, staged } => {
                self.edits_ui.selected = Some(PathBuf::from(path));
                self.edits_ui.selected_staged = *staged;
                self.edits_ui.reveal_revision += 1;
                cx.notify();
            }
            ChangeNavigationEvent::Open { path } => {
                self.reveal_preview_in_project(path.clone(), cx);
            }
            ChangeNavigationEvent::ToggleDirectory { path, staged } => {
                let group_scope = match staged {
                    Some(true) => format!("{scope}:staged"),
                    Some(false) => format!("{scope}:unstaged"),
                    None if self.edits_ui.workspace_mode && !self.edits_ui.conflicts.is_empty() => {
                        format!("{scope}:conflicts")
                    }
                    None => scope.to_owned(),
                };
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .entry(group_scope)
                    .or_default();
                if !collapsed.remove(path) {
                    collapsed.insert(path.clone());
                }
                self.edits_ui.tree_cache.borrow_mut().take();
                self.edits_ui.grouped_rows.borrow_mut().take();
                self.edits_ui.conflict_tree_cache.borrow_mut().take();
                self.edits_ui.grouped_list.borrow_mut().take();
                cx.notify();
            }
            ChangeNavigationEvent::Stage { paths, staged } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = paths
                    .iter()
                    .filter_map(|path| {
                        self.edits_ui
                            .workspace_sources
                            .get(std::path::Path::new(path))
                    })
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::StageGroup { staged, .. } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = self
                    .edits_ui
                    .workspace_sources
                    .values()
                    .filter(|source| {
                        if *staged {
                            source.unstaged
                        } else {
                            source.staged
                        }
                    })
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::StageDirectory {
                path,
                layer,
                staged,
            } => {
                if self.edits_ui.workspace_root != self.diff_repository_root() {
                    return;
                }
                let sources = self
                    .workspace_directory_sources(path, *layer)
                    .cloned()
                    .collect();
                self.stage_workspace_files(sources, *staged, cx);
            }
            ChangeNavigationEvent::Menu { path, position } => {
                let path = PathBuf::from(path);
                let label = if self.edits_ui.workspace_mode {
                    self.edits_ui
                        .conflicts
                        .iter()
                        .find_map(|view| {
                            let file = &view.read(cx).file;
                            (file.path == path).then(|| file.label.clone())
                        })
                        .or_else(|| {
                            self.edits_ui
                                .workspace_files
                                .iter()
                                .find(|file| file.path == path)
                                .map(|file| file.label.clone())
                        })
                } else {
                    self.session_edits()
                        .iter()
                        .find(|file| file.path == path)
                        .map(|file| file.label.clone())
                }
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
                self.open_diff_file_menu(path, label, *position, window, cx);
            }
            ChangeNavigationEvent::DirectoryMenu { path, position, .. } => {
                self.open_diff_directory_menu(path.clone(), *position, window, cx);
            }
        }
    }

    fn diff_navigation(
        &self,
        navigation: Entity<ChangeNavigation>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .debug_selector(|| "expanded-diff-navigation".into())
            .w(px(self.edits_ui.navigation_width.unwrap_or(260.)))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "diff-navigation-tree".into())
                    .flex_1()
                    .min_h_0()
                    .child(navigation),
            )
            .when(self.edits_ui.workspace_mode, |column| {
                column.children(self.git_commit_footer(cx))
            })
    }

    /// Writes a commit message from the staged diff with the configured model.
    pub(super) fn generate_commit_message(
        &mut self,
        root: PathBuf,
        entry: Entity<PromptEditor>,
        cx: &mut Context<Self>,
    ) {
        if self.edits_ui.commit_generation.contains_key(&root) {
            return;
        }
        let config = match self.commit_model_config() {
            Ok(config) => config,
            Err(error) => {
                self.git_ui.toasts.update(cx, |toasts, cx| {
                    toasts.push(
                        gpui_glint::components::Toast::new("生成提交信息失败")
                            .description(error.clone()),
                        cx,
                    );
                });
                self.git_commit.update(cx, |state, cx| {
                    state.set_notice(root, error, cx);
                });
                cx.notify();
                return;
            }
        };
        self.git_commit.update(cx, |state, cx| {
            state.clear_notice(cx);
        });
        let prompt = self.history.commit_message.prompt().to_owned();
        let finished = root.clone();
        let task = self.spawn_commit_message(
            root.clone(),
            entry,
            config,
            prompt,
            cx,
            move |this, root, result, cx| {
                if let Some(task) = this.edits_ui.commit_generation.remove(&root) {
                    task.detach();
                }
                if let Err(error) = result {
                    this.git_ui.toasts.update(cx, |toasts, cx| {
                        toasts.push(
                            gpui_glint::components::Toast::new("生成提交信息失败")
                                .description(error.clone()),
                            cx,
                        );
                    });
                    this.git_commit.update(cx, |state, cx| {
                        state.set_notice(root, format!("生成提交信息失败：{error}"), cx);
                    });
                }
                cx.notify();
            },
        );
        self.edits_ui.commit_generation.insert(finished, task);
        cx.notify();
    }

    fn git_commit_footer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let root = self.diff_repository_root()?;
        let p = self.theme.palette();
        let matches = self.edits_ui.workspace_root.as_ref() == Some(&root);
        let has_changes = matches
            && (self
                .edits_ui
                .workspace_sources
                .values()
                .any(|source| source.staged || source.unstaged)
                || !self.edits_ui.conflicts.is_empty());
        let generating = self.edits_ui.commit_generation.contains_key(&root);
        let model_picker = Some(commit_message::model_picker(
            CommitFooterIds::DIFF.model_picker,
            self.theme,
            self.commit_model_label(),
            self.commit_model_options(),
            self.commit_model_value(),
            self.edits_ui.commit_model_open,
            cx.entity().downgrade(),
            |this, open| this.edits_ui.commit_model_open = open,
            |this, value, cx| this.choose_commit_model(value, cx),
        ));
        render_commit_footer(
            &self.git_commit,
            CommitFooterProps {
                ids: CommitFooterIds::DIFF,
                root,
                theme: self.theme,
                can_commit: self.can_commit_workspace(cx),
                has_changes,
                generating,
                model_picker,
                bridge: Some(crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                    cx.entity().downgrade(),
                )),
                outer_padding: px(12.),
                card_radius: px(14.),
                card_bg: p.surface,
                max_editor_height: px(117.),
            },
            cx,
        )
    }

    fn can_commit_workspace(&self, cx: &App) -> bool {
        let Some(root) = self.diff_repository_root() else {
            return false;
        };
        let commit = self.git_commit.read(cx);
        self.edits_ui.workspace_mode
            && !crate::ssh_project::is_remote(&root)
            && self.edits_ui.workspace_root.as_ref() == Some(&root)
            && self.edits_ui.workspace_task.is_none()
            && self.edits_ui.workspace_conflicts_task.is_none()
            && self.edits_ui.workspace_error.is_none()
            && !self.repository_change_busy(cx)
            && !commit.is_committing()
            && !commit.is_acting()
            && self.edits_ui.conflicts.is_empty()
            && (commit.amend_last_commit()
                || self
                    .edits_ui
                    .workspace_sources
                    .values()
                    .any(|source| source.staged))
            && commit.draft_ready(&root, cx)
    }

    fn stage_workspace_files(
        &mut self,
        sources: Vec<crate::workspace_diff::Source>,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_stage_busy(cx) {
            return;
        }
        if self.edits_ui.workspace_task.is_some() {
            self.edits_ui.workspace_task = None;
            self.edits_ui.workspace_revision += 1;
            self.edits_ui.workspace_background_refresh = false;
            self.edits_ui.workspace_resync_pending = true;
        }
        self.edits_ui
            .staging
            .enqueue_sources(&self.edits_ui.workspace_sources, &sources, staged);
        if self.edits_ui.staging.busy() {
            self.edits_ui.workspace_error = None;
            if self.edits_ui.staging.task.is_none() {
                self.start_next_stage(cx);
            }
        } else if std::mem::take(&mut self.edits_ui.staging.refresh_pending) {
            self.refresh_workspace_edits(cx);
        } else if std::mem::take(&mut self.edits_ui.workspace_resync_pending) {
            self.load_workspace_edits(true, cx);
        }
        cx.notify();
    }

    fn start_next_stage(&mut self, cx: &mut Context<Self>) {
        if self.edits_ui.staging.task.is_some() {
            return;
        }
        let Some((staged, sources)) = self
            .edits_ui
            .staging
            .take_batch(&self.edits_ui.workspace_sources)
        else {
            if std::mem::take(&mut self.edits_ui.staging.refresh_pending) {
                self.refresh_workspace_edits(cx);
            } else if std::mem::take(&mut self.edits_ui.workspace_resync_pending) {
                self.load_workspace_edits(true, cx);
            }
            return;
        };
        let project = self.diff_repository_root();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::stage_and_refresh(&sources, staged) });
        self.edits_ui.staging.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.staging.task.take() {
                    task.detach();
                }
                if this.diff_repository_root() == project && this.edits_ui.workspace_root == project
                {
                    match result {
                        Ok(update) => {
                            let needs_refresh = this.apply_stage_update(update, cx);
                            this.edits_ui.staging.finish_ok(needs_refresh);
                            if let Some(root) = project.clone() {
                                this.git_commit.update(cx, |state, cx| {
                                    state.notify_workspace_changed(
                                        root,
                                        ChangeOrigin::DiffSidebar,
                                        cx,
                                    );
                                });
                            }
                        }
                        Err(error) => {
                            this.edits_ui.staging.finish_err();
                            this.edits_ui.workspace_error =
                                Some(format!("暂存操作失败：{error}；可刷新后重试"));
                        }
                    }
                } else {
                    this.edits_ui.staging.clear();
                }
                this.start_next_stage(cx);
                cx.notify();
            });
        }));
    }

    fn apply_stage_update(
        &mut self,
        update: crate::workspace_diff::StageUpdate,
        cx: &mut Context<Self>,
    ) -> bool {
        // Acknowledge our own index write, but never swallow an external change
        // that happened before this request's initial snapshot.
        let external_change = self.edits_ui.workspace_stamp.is_some()
            && self.edits_ui.workspace_stamp != update.before_stamp;
        if self.edits_ui.workspace_stamp == update.before_stamp {
            self.edits_ui.workspace_stamp = update.inventory.stamp.clone();
        }
        let mut replacements: HashMap<_, _> = update
            .inventory
            .files
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect();
        let mut files: Vec<_> = self
            .edits_ui
            .workspace_files
            .iter()
            .filter_map(|file| {
                if update.affected.contains(&file.path) {
                    replacements.remove(&file.path)
                } else {
                    Some(file.clone())
                }
            })
            .collect();
        let mut additions: Vec<_> = replacements.into_values().collect();
        additions.sort_by(|a, b| a.label.cmp(&b.label));
        files.extend(additions);
        let sources = Rc::make_mut(&mut self.edits_ui.workspace_sources);
        sources.retain(|path, _| !update.affected.contains(path));
        sources.extend(update.inventory.sources);
        self.edits_ui.workspace_files = Rc::new(files);
        self.edits_ui.grouped_rows.borrow_mut().take();
        self.edits_ui.file_views.borrow_mut().retain(|_, view| {
            let path = &view.read(cx).file.path;
            !update.affected.contains(path) || sources.contains_key(path)
        });
        external_change
    }

    fn stage_checkbox(
        &self,
        sources: Vec<crate::workspace_diff::Source>,
        checked: bool,
        selector: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.stage_control(StageTarget::Files(sources), checked, selector, cx)
    }

    fn workspace_stage_busy(&self, cx: &App) -> bool {
        self.git_commit.read(cx).is_committing()
            || self.edits_ui.file_action_task.is_some()
            || self.edits_ui.workspace_task.is_some() && !self.edits_ui.workspace_background_refresh
    }

    fn workspace_directory_sources<'a>(
        &'a self,
        directory: &'a str,
        layer: bool,
    ) -> impl Iterator<Item = &'a crate::workspace_diff::Source> {
        self.workspace_directory_all_sources(directory)
            .filter(move |source| {
                if layer {
                    source.staged
                } else {
                    source.unstaged
                }
            })
    }

    fn workspace_directory_all_sources<'a>(
        &'a self,
        directory: &'a str,
    ) -> impl Iterator<Item = &'a crate::workspace_diff::Source> {
        self.edits_ui
            .workspace_sources
            .values()
            .filter(move |source| {
                source.label == directory
                    || source
                        .label
                        .strip_prefix(directory)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            })
    }

    fn stage_control(
        &self,
        target: StageTarget,
        checked: bool,
        selector: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let weak = cx.entity().downgrade();
        let intents = self.edits_ui.staging.intents();
        let display_checked = match &target {
            StageTarget::Files(sources) if sources.len() == 1 => intents
                .get(sources[0].path.to_string_lossy().as_ref())
                .copied()
                .unwrap_or(checked),
            _ => checked,
        };
        let busy = self.workspace_stage_busy(cx);
        let mut checkbox = gpui_glint::components::Checkbox::new("")
            .checked(display_checked)
            .theme(self.theme);
        if !busy {
            checkbox = checkbox.on_change(move |staged, _, cx| {
                cx.stop_propagation();
                let _ = weak.update(cx, |this, cx| {
                    let sources = match &target {
                        StageTarget::Files(sources) => sources.clone(),
                        StageTarget::Directory(path, layer) => this
                            .workspace_directory_sources(path, *layer)
                            .cloned()
                            .collect(),
                        StageTarget::Group(group) => this
                            .edits_ui
                            .workspace_sources
                            .values()
                            .filter(|source| {
                                if *group {
                                    source.staged
                                } else {
                                    source.unstaged
                                }
                            })
                            .cloned()
                            .collect(),
                    };
                    this.stage_workspace_files(sources, staged, cx);
                });
            });
        }
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex_shrink_0()
            .p_1()
            .when(busy, |row| row.opacity(0.4))
            .child(checkbox.render())
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    fn git_group_rows(&self, files: Rc<Vec<Change>>, scope: &str) -> Rc<Vec<GitRow>> {
        let tree = self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree;
        let mut cache = self.edits_ui.grouped_rows.borrow_mut();
        if let Some((cached, mode, rows)) = cache.as_mut() {
            if *mode == tree
                && (Rc::ptr_eq(cached, &files)
                    || cached.len() == files.len()
                        && cached.iter().zip(files.iter()).all(|(a, b)| a.id == b.id))
            {
                *cached = files.clone();
                return rows.clone();
            }
        }
        let mut result = Vec::new();
        for staged in [false, true] {
            let indices: Vec<_> = files
                .iter()
                .enumerate()
                .filter_map(|(i, file)| {
                    self.edits_ui
                        .workspace_sources
                        .get(&file.path)
                        .filter(|source| {
                            if staged {
                                source.staged
                            } else {
                                source.unstaged
                            }
                        })
                        .map(|_| i)
                })
                .collect();
            if indices.is_empty() && self.edits_ui.workspace_sources.is_empty() {
                continue;
            }
            result.push(GitRow::Group(staged, indices.len()));
            if tree {
                let group_scope = format!("{scope}:{}", if staged { "staged" } else { "unstaged" });
                let empty = Default::default();
                let collapsed = self
                    .edits_ui
                    .collapsed_directories
                    .get(&group_scope)
                    .unwrap_or(&empty);
                let subset: Vec<_> = indices.iter().map(|i| files[*i].clone()).collect();
                result.extend(
                    crate::workspace_tree::rows(&subset, collapsed)
                        .into_iter()
                        .map(|row| match row {
                            crate::workspace_tree::Row::File { index, depth } => {
                                GitRow::File(staged, indices[index], depth)
                            }
                            row => GitRow::Directory(staged, row),
                        }),
                );
            } else {
                result.extend(indices.into_iter().map(|i| GitRow::File(staged, i, 0)));
            }
        }
        let rows = Rc::new(result);
        *cache = Some((files, tree, rows.clone()));
        rows
    }

    fn git_group_row(
        &self,
        row: &GitRow,
        files: &[Change],
        scope: &str,
        link: Option<(gpui::ListState, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match row {
            GitRow::Group(staged, count) => ChangeNavigation::group_element(
                if *staged { "已暂存" } else { "未暂存" },
                *count,
                false,
            )
            .child(div().flex_1())
            .child(self.stage_control(
                StageTarget::Group(*staged),
                *staged,
                format!("stage-group:{staged}"),
                cx,
            ))
            .into_any_element(),
            GitRow::Directory(staged, row) => {
                let crate::workspace_tree::Row::Directory {
                    path,
                    label,
                    depth,
                    count,
                    collapsed,
                } = row
                else {
                    unreachable!()
                };
                let path = path.clone();
                let group_scope =
                    format!("{scope}:{}", if *staged { "staged" } else { "unstaged" });
                let menu_path = path.clone();
                ChangeNavigation::directory_element(
                    format!("git-directory:{group_scope}:{path}"),
                    label.clone(),
                    *depth,
                    *count,
                    *collapsed,
                    self.theme,
                )
                .child(self.stage_control(
                    StageTarget::Directory(path.clone(), *staged),
                    *staged,
                    format!("stage-directory:{path}:{staged}"),
                    cx,
                ))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.open_diff_directory_menu(
                            menu_path.clone(),
                            event.position,
                            window,
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let collapsed = this
                        .edits_ui
                        .collapsed_directories
                        .entry(group_scope.clone())
                        .or_default();
                    if !collapsed.remove(&path) {
                        collapsed.insert(path.clone());
                    }
                    this.edits_ui.grouped_rows.borrow_mut().take();
                    cx.notify();
                }))
                .into_any_element()
            }
            GitRow::File(staged, index, depth) => {
                let file = &files[*index];
                let group_scope =
                    format!("{scope}:{}", if *staged { "staged" } else { "unstaged" });
                self.file_row(
                    file,
                    &group_scope,
                    link,
                    (self.history.workspace_display == crate::workspace_tree::DisplayMode::Tree)
                        .then_some(*depth),
                    false,
                    false,
                    cx,
                )
                .into_any_element()
            }
        }
    }

    fn compact_workspace_files(
        &self,
        files: Rc<Vec<Change>>,
        scope: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let rows = self.git_group_rows(files.clone(), &scope);
        let conflicts = self.edits_ui.conflicts.clone();
        let conflict_scope = format!("{scope}:conflicts");
        let conflict_rows = self.conflict_rows(&conflicts, &conflict_scope, cx);
        let prefix = if conflicts.is_empty() {
            0
        } else {
            conflict_rows.len() + 1
        };
        let count = prefix + rows.len();
        let render_row = {
            let files = files.clone();
            let scope = scope.clone();
            let rows = rows.clone();
            let conflicts = conflicts.clone();
            move |this: &AgentWorkspace,
                  index: usize,
                  link: Option<(gpui::ListState, usize)>,
                  cx: &mut Context<AgentWorkspace>| {
                if prefix > 0 && index == 0 {
                    return ChangeNavigation::group_element("待解决冲突", conflicts.len(), true)
                        .into_any_element();
                }
                if index < prefix {
                    let (i, depth) = match &conflict_rows[index - 1] {
                        crate::workspace_tree::Row::Directory { .. } => {
                            return this.conflict_directory_row(
                                &conflict_rows[index - 1],
                                &conflict_scope,
                                cx,
                            );
                        }
                        crate::workspace_tree::Row::File { index, depth } => (*index, *depth),
                    };
                    let view = &conflicts[i];
                    view.update(cx, |view, cx| {
                        *view.list_link.borrow_mut() = link;
                        let depth = (this.history.workspace_display
                            == crate::workspace_tree::DisplayMode::Tree)
                            .then_some(depth);
                        if view.tree_depth != depth {
                            view.tree_depth = depth;
                            cx.notify();
                        }
                        if view.theme != this.theme {
                            view.theme = this.theme;
                            view.editor
                                .update(cx, |editor, cx| editor.set_theme(this.theme, cx));
                            cx.notify();
                        }
                    });
                    return view.clone().into_any_element();
                }
                this.git_group_row(&rows[index - prefix], &files, &scope, link, cx)
            }
        };
        let ids = conflicts
            .iter()
            .map(|view| view.entity_id())
            .collect::<Vec<_>>();
        let mut cache = self.edits_ui.grouped_list.borrow_mut();
        if cache.as_ref().is_none_or(|(_, cached_ids, state, _)| {
            *cached_ids != ids || state.item_count() < prefix
        }) {
            let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(96.));
            state.reset_with_uniform_height(count, px(49.));
            self.edits_ui.grouped_width.set(px(0.));
            *cache = Some((rows.clone(), ids, state, files.clone()));
        } else if let Some((old_rows, _, state, old_files)) = cache.as_mut() {
            if !Rc::ptr_eq(old_rows, &rows) {
                let old_keys: Vec<_> = old_rows.iter().map(|row| row.key(old_files)).collect();
                let new_keys: Vec<_> = rows.iter().map(|row| row.key(&files)).collect();
                let common = old_keys
                    .iter()
                    .zip(&new_keys)
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = old_keys[common..]
                    .iter()
                    .rev()
                    .zip(new_keys[common..].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                if common + suffix < old_keys.len() || common + suffix < new_keys.len() {
                    let top = state.logical_scroll_top();
                    let anchor = top
                        .item_ix
                        .checked_sub(prefix)
                        .and_then(|index| old_keys.get(index))
                        .and_then(|key| new_keys.iter().position(|candidate| candidate == key));
                    state.splice(
                        prefix + common..prefix + old_keys.len() - suffix,
                        new_keys.len() - common - suffix,
                    );
                    state.clone().with_uniform_item_height(px(49.));
                    if let Some(index) = anchor {
                        state.scroll_to(gpui::ListOffset {
                            item_ix: prefix + index,
                            offset_in_item: top.offset_in_item,
                        });
                    }
                }
                *old_rows = rows.clone();
            }
            *old_files = files.clone();
        }
        let state = cache.as_ref().unwrap().2.clone();
        let link = state.clone();
        let weak = cx.entity().downgrade();
        let list = gpui::list(state.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| {
                render_row(this, index, Some((link.clone(), index)), cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .w_full();
        let weak = cx.entity().downgrade();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_children_prepainted(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some((_, _, state, _)) = &*this.edits_ui.grouped_list.borrow() {
                        let width = state.viewport_bounds().size.width;
                        if width > px(0.) && this.edits_ui.grouped_width.replace(width) != width {
                            state.clone().with_uniform_item_height(px(49.));
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    }
                });
            })
            .id("grouped-workspace-files")
            .relative()
            .pr(px(12.))
            .child(list)
            .child(
                Scrollbar::vertical_list(&state, &self.edits_ui.navigation_bar)
                    .theme(self.theme)
                    .render()
                    .absolute()
                    .right_0()
                    .top_0(),
            )
    }
    fn workspace_watch_active(&self) -> bool {
        self.edits_ui.open
            && self.edits_ui.workspace_mode
            && self.edits_ui.workspace_root == self.diff_repository_root()
            && self.edits_ui.workspace_watch_root.is_some()
    }

    fn diff_prefetch_active(&self) -> bool {
        self.page == crate::Page::Chat
            && self.edits_ui.open
            && self.edits_ui.workspace_mode
            && !self.edits_ui.workspace_sources.is_empty()
            && self.edits_ui.workspace_root == self.diff_repository_root()
    }

    pub(super) fn sync_workspace_diff_prefetch(&mut self, cx: &mut Context<Self>) {
        let mut prefetch = self.edits_ui.diff_prefetch.borrow_mut();
        prefetch.update_inventory(&self.edits_ui.workspace_files, self.edits_ui.expanded);
        if !self.diff_prefetch_active() {
            return;
        }
        if self.edits_ui.diff_prefetch_task.is_some() || !prefetch.has_pending() {
            return;
        }
        drop(prefetch);
        self.edits_ui.diff_prefetch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(DIFF_PREFETCH_DELAY).await;
                let Ok(next) = weak.update(cx, |this, cx| {
                    if !this.diff_prefetch_active() {
                        return None;
                    }
                    let mut prefetch = this.edits_ui.diff_prefetch.borrow_mut();
                    if !prefetch.has_pending() {
                        return None;
                    }
                    if this.edits_ui.workspace_task.is_some()
                        || this.edits_ui.staging.busy()
                        || this.edits_ui.workspace_stats_task.is_some()
                        || this
                            .edits_ui
                            .file_views
                            .borrow()
                            .values()
                            .any(|view| view.read(cx).load_task.is_some())
                    {
                        return Some(None);
                    }
                    prefetch
                        .next_source(&this.edits_ui.workspace_sources)
                        .map(|(key, source)| {
                            Some((
                                key,
                                cx.background_executor()
                                    .spawn_with_priority(Priority::Low, async move {
                                        prepare_workspace_diff(&source, false, key.2)
                                    }),
                            ))
                        })
                }) else {
                    return;
                };
                let Some(next) = next else { break };
                let Some((key, work)) = next else { continue };
                let result = work.await;
                if weak
                    .update(cx, |this, _| {
                        this.edits_ui.diff_prefetch.borrow_mut().finish(key, result)
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = weak.update(cx, |this, _| {
                if let Some(task) = this.edits_ui.diff_prefetch_task.take() {
                    task.detach();
                }
            });
        }));
    }

    pub(super) fn sync_workspace_watch(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_watch_active() {
            self.edits_ui.workspace_watch_task = None;
            self.edits_ui.workspace_probe_task = None;
            self.edits_ui.workspace_sync_debounce = None;
            return;
        }
        if self.edits_ui.workspace_watch_task.is_some() {
            return;
        }
        self.edits_ui.workspace_watch_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if !weak
                    .update(cx, |this, cx| {
                        if !this.workspace_watch_active() {
                            return false;
                        }
                        this.probe_workspace_repository(cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }));
    }

    fn probe_workspace_repository(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_watch_active()
            || self.edits_ui.workspace_probe_task.is_some()
            || self.edits_ui.workspace_task.is_some()
            || self.edits_ui.staging.busy()
            || self.git_commit.read(cx).is_committing()
        {
            return;
        }
        let root = self.edits_ui.workspace_watch_root.clone().unwrap();
        let project = self.diff_repository_root();
        let observed = self.edits_ui.workspace_stamp.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::repository_stamp(&root) });
        self.edits_ui.workspace_probe_task = Some(cx.spawn(async move |weak, cx| {
            let stamp = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.workspace_probe_task.take() {
                    task.detach();
                }
                if !this.workspace_watch_active()
                    || this.diff_repository_root() != project
                    || this.edits_ui.staging.busy()
                    || this.git_commit.read(cx).is_committing()
                    || this.edits_ui.workspace_stamp != observed
                {
                    return;
                }
                if this.edits_ui.workspace_stamp != stamp {
                    this.edits_ui.workspace_stamp = stamp;
                    this.load_workspace_edits(true, cx);
                }
            });
        }));
    }

    /// Coalesce terminal output bursts (including a final shell prompt). Silent
    /// commands still trigger once on Enter; long commands trigger again on exit.
    pub(super) fn workspace_terminal_activity(
        &mut self,
        project: &PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.page == crate::Page::Projects
            && self.project_files.read(cx).root() == Some(project.as_path())
            && !crate::ssh_project::is_remote(project)
        {
            self.project_files
                .update(cx, |files, cx| files.refresh_tree_git_status_debounced(cx));
        }
        if !self.edits_ui.open
            || !self.edits_ui.workspace_mode
            || self.diff_repository_root().as_ref() != Some(project)
            || crate::ssh_project::is_remote(project)
        {
            return;
        }
        let project = project.clone();
        self.edits_ui.workspace_sync_debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(900))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.edits_ui.workspace_sync_debounce.take() {
                    task.detach();
                }
                if this.edits_ui.open
                    && this.edits_ui.workspace_mode
                    && this.diff_repository_root().as_ref() == Some(&project)
                {
                    this.load_workspace_edits(true, cx);
                }
            });
        }));
    }

    pub(super) fn repository_change_busy(&self, cx: &App) -> bool {
        self.edits_ui.staging.busy()
            || self.git_commit.read(cx).is_committing()
            || self.edits_ui.file_action_task.is_some()
            || self.edits_ui.undo_task.is_some()
            || self
                .edits_ui
                .conflicts
                .iter()
                .any(|view| view.read(cx).task.is_some())
    }

    pub(super) fn refresh_workspace_edits(&mut self, cx: &mut Context<Self>) {
        self.load_workspace_edits(false, cx);
    }

    pub(super) fn load_workspace_edits(&mut self, background: bool, cx: &mut Context<Self>) {
        if self.git_commit.read(cx).is_committing() {
            return;
        }
        let root = self.diff_repository_root();
        if self.edits_ui.staging.busy() && self.edits_ui.workspace_root == root {
            if background {
                self.edits_ui.workspace_resync_pending = true;
            } else {
                self.edits_ui.staging.refresh_pending = true;
            }
            return;
        }
        if self.edits_ui.workspace_root != root {
            self.edits_ui.staging.clear();
            self.edits_ui.workspace_resync_pending = false;
        }
        if self.edits_ui.workspace_task.is_some() && self.edits_ui.workspace_root == root {
            if background {
                self.edits_ui.workspace_resync_pending = true;
            }
            return;
        }
        self.edits_ui.workspace_resync_pending = false;
        // This snapshot also consumes terminal changes already observed before
        // it started; output arriving during the read schedules the next pass.
        self.edits_ui.workspace_sync_debounce = None;
        self.edits_ui.workspace_background_refresh = background;
        self.edits_ui.workspace_revision += 1;
        let revision = self.edits_ui.workspace_revision;
        self.edits_ui.workspace_stats_task = None;
        self.edits_ui.workspace_conflicts_task = None;
        if self.edits_ui.workspace_root != root {
            self.edits_ui.conflicts.clear();
            self.edits_ui
                .file_views
                .borrow_mut()
                .retain(|key, _| !key.starts_with("workspace:"));
            self.edits_ui.workspace_files = Rc::new(Vec::new());
            self.edits_ui.workspace_sources = Rc::new(HashMap::new());
            self.edits_ui.workspace_branch = None;
            self.edits_ui.file_menu = None;
            self.edits_ui.file_action = None;
            self.edits_ui.workspace_watch_root = None;
            self.edits_ui.workspace_stamp = None;
            self.edits_ui.workspace_conflict_versions.clear();
            self.edits_ui.virtual_files.borrow_mut().take();
            self.edits_ui.workspace_notes.clear();
        }
        self.edits_ui.workspace_root = root.clone();
        self.edits_ui.workspace_error = None;
        let Some(root) = root else {
            self.edits_ui.workspace_files = Rc::new(Vec::new());
            self.edits_ui.workspace_notes.clear();
            self.edits_ui.workspace_error = Some("请先选择项目。".into());
            self.edits_ui.workspace_task = None;
            cx.notify();
            return;
        };
        let requested_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            if crate::ssh_project::is_remote(&root) {
                provider::Job::start(async move { edits::remote_workspace_changes(&root).await })?
                    .result()
                    .await
                    .map(|(files, notes)| (files, notes, HashMap::new(), None))
            } else {
                let inventory = crate::workspace_diff::inventory(&root)?;
                Ok((
                    inventory.files,
                    Vec::new(),
                    inventory.sources,
                    Some((
                        inventory.branch,
                        inventory.root,
                        inventory.head,
                        !inventory.conflict_labels.is_empty(),
                        inventory.conflict_versions,
                        inventory.stamp,
                    )),
                ))
            }
        });
        self.edits_ui.workspace_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.diff_repository_root().as_ref() != Some(&requested_root)
                    || this.edits_ui.workspace_root.as_ref() != Some(&requested_root)
                    || this.edits_ui.workspace_revision != revision
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_task.take() {
                    task.detach();
                }
                match result {
                    Ok((mut files, notes, mut sources, statistics)) => {
                        let old_files: HashMap<_, _> = this
                            .edits_ui
                            .workspace_files
                            .iter()
                            .map(|file| (&file.path, file))
                            .collect();
                        for file in &mut files {
                            if let (Some(old), Some(source), Some(previous)) = (
                                old_files.get(&file.path),
                                sources.get_mut(&file.path),
                                this.edits_ui.workspace_sources.get(&file.path),
                            ) {
                                if source.same_version(previous) {
                                    *file = (*old).clone();
                                    source.staged_stats = previous.staged_stats;
                                    source.unstaged_stats = previous.unstaged_stats;
                                    source.stats_ready = previous.stats_ready;
                                }
                            }
                        }
                        let valid: std::collections::HashSet<_> =
                            files.iter().map(|file| file.path.clone()).collect();
                        this.edits_ui.file_views.borrow_mut().retain(|key, view| {
                            !key.starts_with("workspace:")
                                || valid.contains(&view.read(cx).file.path)
                        });
                        this.edits_ui.workspace_files = Rc::new(files);
                        this.edits_ui.workspace_sources = Rc::new(sources);
                        if !background || this.edits_ui.conflicts.is_empty() {
                            this.edits_ui.workspace_notes = notes;
                        }
                        if let Some((branch, root, head, has_conflicts, conflict_versions, stamp)) =
                            statistics
                        {
                            if !background {
                                this.git_commit.update(cx, |state, cx| {
                                    state.refresh_summary(requested_root.clone(), cx);
                                });
                            }
                            this.edits_ui.workspace_branch = branch;
                            this.edits_ui.workspace_watch_root = Some(root.clone());
                            this.edits_ui.workspace_stamp = stamp;
                            let changed =
                                conflict_versions != this.edits_ui.workspace_conflict_versions;
                            this.edits_ui.workspace_conflict_versions = conflict_versions;
                            if has_conflicts && (!background || changed) {
                                this.start_workspace_conflicts(root.clone(), revision, cx);
                            } else if !has_conflicts {
                                this.edits_ui.conflicts.clear();
                                this.edits_ui.workspace_notes.clear();
                            }
                            this.start_workspace_statistics(root, head, revision, cx);
                        } else {
                            this.edits_ui.conflicts.clear();
                        }
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error = Some(error);
                    }
                }
                if std::mem::take(&mut this.edits_ui.workspace_resync_pending) {
                    this.load_workspace_edits(true, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn start_workspace_conflicts(&mut self, root: PathBuf, revision: u64, cx: &mut Context<Self>) {
        let work_root = root.clone();
        let drafts: Vec<_> = self
            .edits_ui
            .conflicts
            .iter()
            .filter_map(|view| {
                let view = view.read(cx);
                (view.editor.read(cx).content() != view.file.original || view.task.is_some())
                    .then(|| view.file.path.clone())
            })
            .collect();
        let work = cx.background_executor().spawn(async move {
            let (files, notes) = crate::merge_conflicts::load(&work_root)?;
            let _ = &drafts;
            Ok::<_, String>((files, notes, false))
        });
        self.edits_ui.workspace_conflicts_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.edits_ui.workspace_revision != revision
                    || this.diff_repository_root() != this.edits_ui.workspace_root
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_conflicts_task.take() {
                    task.detach();
                }
                match result {
                    Ok((files, notes, resolved)) => {
                        let workspace = cx.entity().downgrade();
                        if resolved {
                            this.load_workspace_edits(true, cx);
                        }
                        let existing: HashMap<_, _> = this
                            .edits_ui
                            .conflicts
                            .iter()
                            .map(|view| (view.read(cx).file.path.clone(), view.clone()))
                            .collect();
                        this.edits_ui.conflicts = files
                            .into_iter()
                            .map(|file| {
                                existing
                                    .get(&file.path)
                                    .filter(|view| view.read(cx).file == file)
                                    .cloned()
                                    .unwrap_or_else(|| {
                                        let view = cx.new(|cx| {
                                            ConflictView::new(
                                                file,
                                                root.clone(),
                                                Some(
                                                    crate::project_files::bridge_adapter::WorkspaceAgentBridge::new(
                                                        workspace.clone(),
                                                    ),
                                                ),
                                                this.theme,
                                                cx,
                                            )
                                        });
                                        watch_row(&view, view.read(cx).list_link.clone(), cx);
                                        view
                                    })
                            })
                            .collect();
                        this.edits_ui.workspace_notes.extend(notes);
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error =
                            Some(format!("冲突详情读取失败，可继续查看其他文件：{error}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn start_workspace_statistics(
        &mut self,
        root: PathBuf,
        _head: Option<String>,
        revision: u64,
        cx: &mut Context<Self>,
    ) {
        // Large vendor updates stay metadata-only until a file is opened.
        if self.edits_ui.workspace_files.is_empty()
            || self.edits_ui.workspace_files.len() > crate::workspace_diff::EAGER_STATS_LIMIT
        {
            return;
        }
        let paths: Vec<_> = self
            .edits_ui
            .workspace_sources
            .values()
            .filter(|source| {
                !source.stats_ready
                    && source.status != crate::workspace_diff::FileStatus::Untracked
                    && source.status != crate::workspace_diff::FileStatus::Renamed
            })
            .map(|source| source.label.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let versions: std::collections::HashSet<_> = self
            .edits_ui
            .workspace_files
            .iter()
            .map(|file| file.id)
            .collect();
        let work = cx
            .background_executor()
            .spawn(async move { crate::workspace_diff::scoped_statistics(&root, &paths) });
        self.edits_ui.workspace_stats_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.edits_ui.workspace_revision != revision
                    || this.diff_repository_root() != this.edits_ui.workspace_root
                {
                    return;
                }
                if let Some(task) = this.edits_ui.workspace_stats_task.take() {
                    task.detach();
                }
                match result {
                    Ok((staged, unstaged)) => {
                        let unchanged: std::collections::HashSet<_> = this
                            .edits_ui
                            .workspace_files
                            .iter()
                            .filter(|file| versions.contains(&file.id))
                            .map(|file| file.path.clone())
                            .collect();
                        for source in Rc::make_mut(&mut this.edits_ui.workspace_sources)
                            .values_mut()
                            .filter(|source| unchanged.contains(&source.path))
                        {
                            source.stats_ready = true;
                            source.staged_stats = (source.status
                                != crate::workspace_diff::FileStatus::Renamed)
                                .then(|| staged.get(&source.label).copied())
                                .flatten();
                            source.unstaged_stats = unstaged.get(&source.label).copied();
                        }
                    }
                    Err(error) => {
                        this.edits_ui.workspace_error =
                            Some(format!("行数统计失败，可展开文件按需查看：{error}"))
                    }
                }
                cx.notify();
            });
        }));
    }
}


mod file_diff;
#[cfg(test)]
mod tests;

pub(crate) use file_diff::ConflictView;
use file_diff::*;
