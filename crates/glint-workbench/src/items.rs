//! Platform host state and concrete [`ItemHandle`] adapters bridging legacy routes,
//! Markdown files (when the `markdown` feature is enabled), and `glint-api` request items
//! into `glint_workbench_core::pane::TabWorkspace`.

use crate::Route;
use crate::resources::{self, OpenRouteAction};
use crate::state;
use glint_api::request_item::{
    API_REQUEST_ITEM_TYPE, ApiRequestItem, RequestDraftModel, RequestExecutionSlot,
};
use glint_platform::item::{ItemHandle, ItemRegistry};
use glint_platform::resource::{OpenerRegistry, ResourceId};
use glint_platform::snapshot::{CURRENT_SNAPSHOT_VERSION, LayoutSnapshot, SnapshotItem, SplitAxis};
use glint_platform::workspace::{
    ItemId, StoppedServicesSummary, SwitchOutcome, WindowId, WorkspaceCancelToken, WorkspaceEpoch,
    WorkspaceId, WorkspaceServiceRegistry, WorkspaceSession, WorkspaceTaskId,
};
use glint_workbench_core::dock::DockLayout;
use glint_workbench_core::pane::{CloseOutcome, DirtyItemEntry, OpenMode, PaneId, TabWorkspace};
use glint_workbench_core::split_tree::SplitTree;
use gpui::{AnyView, App, AppContext, SharedString, Window};

#[allow(dead_code)]
pub const LEGACY_ROUTE_ITEM_TYPE: &str = "legacy.route";
#[cfg(feature = "markdown")]
#[allow(dead_code)]
pub const MARKDOWN_DOCUMENT_ITEM_TYPE: &str = "markdown.document";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingClosePrompt {
    pub pane_id: PaneId,
    pub item_id: ItemId,
    pub title: SharedString,
    pub resource: Option<ResourceId>,
    pub error: Option<String>,
    /// When `Some`, this prompt was triggered by closing the main window and
    /// lists all unique dirty items across panes.
    pub window_close_items: Option<Vec<DirtyItemEntry>>,
}

#[derive(Clone, Debug)]
pub(crate) struct SplitDragState {
    pub path: Vec<bool>,
    pub axis: SplitAxis,
    pub start_pos: f32,
    pub start_ratio: f32,
    pub container_px: f32,
}

pub(crate) type SplitBoundsMap =
    std::rc::Rc<std::cell::RefCell<std::collections::HashMap<Vec<bool>, (f32, f32)>>>;

/// Aggregates window-scoped platform host contracts so `Workbench` stays below
/// the `xtask` host-field limit while adopting M2/M3/M4 runtime subsystems.
pub(crate) struct PlatformHostState {
    pub window_id: WindowId,
    pub workspace_session: WorkspaceSession,
    pub workspace_services: WorkspaceServiceRegistry,
    pub openers: OpenerRegistry<OpenRouteAction>,
    pub tabs: TabWorkspace,
    pub split_tree: SplitTree,
    pub split_drag: Option<SplitDragState>,
    pub split_bounds: SplitBoundsMap,
    pub docks: DockLayout,
    #[allow(dead_code)]
    pub item_registry: ItemRegistry,
    pub pending_close: Option<PendingClosePrompt>,
    pub allow_window_close: bool,
}

impl PlatformHostState {
    pub(crate) fn new(window_id: WindowId) -> Self {
        let workspace = WorkspaceId::new("default").unwrap_or_else(|_| {
            // "default" is always valid ASCII; fallback avoids unwrap in production code.
            unreachable!("literal default workspace id is always valid")
        });
        let workspace_session = WorkspaceSession::new(workspace, window_id);
        let workspace_services = WorkspaceServiceRegistry::new();
        let openers = resources::build_openers();
        let tabs = TabWorkspace::new();
        let split_tree = SplitTree::single(tabs.active_pane_id());
        let docks = DockLayout::new();
        let item_registry = build_item_registry();
        Self {
            window_id,
            workspace_session,
            workspace_services,
            openers,
            tabs,
            split_tree,
            split_drag: None,
            split_bounds: std::rc::Rc::new(std::cell::RefCell::new(
                std::collections::HashMap::new(),
            )),
            docks,
            item_registry,
            pending_close: None,
            allow_window_close: false,
        }
    }

    /// Register a background task under the active workspace epoch and return its
    /// generation guard plus cancellation handle.
    pub(crate) fn begin_workspace_task(
        &mut self,
    ) -> (WorkspaceEpoch, WorkspaceTaskId, WorkspaceCancelToken) {
        let epoch = self.workspace_session.epoch().clone();
        let (task_id, cancel) = self.workspace_services.spawn_task(&epoch);
        (epoch, task_id, cancel)
    }

    /// Complete a previously spawned workspace task, rejecting stale completions
    /// from an older workspace or generation before invoking `apply`.
    pub(crate) fn complete_workspace_task<F>(
        &mut self,
        epoch: &WorkspaceEpoch,
        task_id: WorkspaceTaskId,
        apply: F,
    ) -> bool
    where
        F: FnOnce(&mut Self),
    {
        self.workspace_services
            .finish_task(&epoch.workspace, task_id);
        if !self.workspace_session.is_current(epoch) {
            return false;
        }
        apply(self);
        true
    }

    /// Switch this window to `target` workspace, enforcing dirty-draft negotiation,
    /// generation bumping, and automatic cancellation/teardown of previous exclusive services.
    #[allow(dead_code)]
    pub(crate) fn switch_workspace<P>(
        &mut self,
        target: WorkspaceId,
        preflight: P,
        cx: &App,
    ) -> SwitchOutcome
    where
        P: FnOnce(&WorkspaceId) -> Result<(), String>,
    {
        let has_dirty = !self.tabs.dirty_items(cx).is_empty();
        let outcome = self.workspace_session.switch_window(
            self.window_id,
            target,
            preflight,
            |_| !has_dirty,
        );
        if let SwitchOutcome::Switched {
            ref previous,
            stopped_previous_exclusive_services: true,
            ..
        } = outcome
        {
            let _ = self
                .workspace_services
                .stop_workspace_services(&previous.workspace);
        }
        outcome
    }

    /// Detach this window from the active workspace on close and stop exclusive services
    /// if no other window remains attached.
    pub(crate) fn shutdown_window_services(&mut self) -> StoppedServicesSummary {
        let active_ws = self.workspace_session.epoch().workspace.clone();
        if self
            .workspace_session
            .detach_window(&active_ws, self.window_id)
        {
            self.workspace_services.stop_workspace_services(&active_ws)
        } else {
            StoppedServicesSummary::default()
        }
    }

    /// Open (or focus an existing tab for) an API request in the active pane as an `ApiRequestItem`.
    pub(crate) fn open_api_request(
        &mut self,
        workspace: &str,
        request_id: &str,
        name: &str,
        method: &str,
        url: &str,
        cx: &mut App,
    ) -> Option<(PaneId, ItemId, bool)> {
        let ws_id = WorkspaceId::new(if workspace.trim().is_empty() {
            "default"
        } else {
            workspace
        })
        .ok()
        .unwrap_or_else(|| self.workspace_session.epoch().workspace.clone());
        let id = self.tabs.allocate_item_id();
        let draft = cx.new(|_| {
            RequestDraftModel::new(ws_id, request_id.to_owned(), name.to_owned(), method, url)
        });
        let item: Box<dyn ItemHandle> = Box::new(ApiRequestItem::new(
            id,
            draft,
            RequestExecutionSlot::new(),
            cx,
        ));
        let pane_id = self.tabs.active_pane_id();
        self.tabs
            .open_in_pane(pane_id, item, OpenMode::ReuseExisting)
            .map(|(opened_id, reused)| (pane_id, opened_id, reused))
    }

    /// Check all panes for unsaved dirty items when the main window is closing.
    /// Returns `true` if closing may proceed immediately, or `false` after opening
    /// a merged cross-pane confirmation prompt.
    pub(crate) fn begin_window_close(&mut self, cx: &App) -> bool {
        if self.allow_window_close {
            return true;
        }
        let dirty = self.tabs.dirty_items(cx);
        if dirty.is_empty() {
            return true;
        }
        let first = dirty[0].clone();
        self.pending_close = Some(PendingClosePrompt {
            pane_id: first.pane_id,
            item_id: first.item_id,
            title: first.title,
            resource: first.resource,
            error: None,
            window_close_items: Some(dirty),
        });
        false
    }

    /// Dispatch a primary keyboard action (such as `Ctrl+Enter`) strictly to the
    /// currently focused heterogeneous item.
    pub(crate) fn dispatch_primary_action(&self, window: &Window, cx: &mut App) -> bool {
        for pane in self.tabs.panes() {
            if let Some(item) = pane.active_item()
                && item
                    .focus_handle(cx)
                    .is_some_and(|handle| handle.is_focused(window))
            {
                return item.trigger_primary_action(cx);
            }
        }
        false
    }

    pub(crate) fn update_split_drag(&mut self, cursor_x: f32, cursor_y: f32) -> bool {
        let Some(drag) = self.split_drag.as_ref() else {
            return false;
        };
        let current = match drag.axis {
            SplitAxis::Horizontal => cursor_x,
            SplitAxis::Vertical => cursor_y,
        };
        let span = drag.container_px.max(200.0);
        let delta = (current - drag.start_pos) / span;
        self.split_tree
            .resize_split(&drag.path, drag.start_ratio + delta, span, 160.0)
    }

    #[allow(dead_code)]
    pub(crate) fn split_active_pane(&mut self, axis: SplitAxis) -> Option<PaneId> {
        let active = self.tabs.active_pane_id();
        let next = self.tabs.create_pane();
        if self.split_tree.split_pane(active, axis, next) {
            Some(next)
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub(crate) fn capture_layout_snapshot(
        &self,
        hidden_nav_ids: Vec<String>,
        cx: &App,
    ) -> LayoutSnapshot {
        LayoutSnapshot {
            version: CURRENT_SNAPSHOT_VERSION,
            workspace: Some(self.workspace_session.epoch().workspace.as_str().to_owned()),
            center: self.split_tree.to_snapshot(&self.tabs, cx),
            docks: self.docks.to_snapshots(),
            hidden_nav_ids,
        }
    }

    pub(crate) fn apply_close_outcome(&mut self, outcome: CloseOutcome, cx: &App) {
        match outcome {
            CloseOutcome::Closed(_) | CloseOutcome::Cancelled(_) | CloseOutcome::NotFound => {
                self.pending_close = None;
            }
            CloseOutcome::NeedsConfirmation {
                pane_id,
                item_id,
                title,
                resource,
            } => {
                self.pending_close = Some(PendingClosePrompt {
                    pane_id,
                    item_id,
                    title,
                    resource,
                    error: None,
                    window_close_items: None,
                });
            }
            CloseOutcome::SaveFailed {
                pane_id,
                item_id,
                error,
            } => {
                if let Some(existing) = &mut self.pending_close
                    && existing.pane_id == pane_id
                    && existing.item_id == item_id
                {
                    existing.error = Some(error.to_string());
                } else {
                    let title = self
                        .tabs
                        .pane(pane_id)
                        .and_then(|pane| pane.item(item_id))
                        .map(|item| item.title(cx))
                        .unwrap_or_else(|| "未命名".into());
                    let resource = self
                        .tabs
                        .pane(pane_id)
                        .and_then(|pane| pane.item(item_id))
                        .and_then(|item| item.resource().cloned());
                    self.pending_close = Some(PendingClosePrompt {
                        pane_id,
                        item_id,
                        title,
                        resource,
                        error: Some(error.to_string()),
                        window_close_items: None,
                    });
                }
            }
        }
    }
}

pub(crate) fn build_item_registry() -> ItemRegistry {
    let mut registry = ItemRegistry::new();
    let _ = registry.register(
        API_REQUEST_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, request_id) = resource
                .and_then(parse_api_request_resource)
                .unwrap_or_else(|| ("default".to_owned(), format!("req-{}", id.0)));
            let ws_id = WorkspaceId::new(workspace)?;
            let draft = cx
                .new(|_| RequestDraftModel::new(ws_id, request_id.clone(), request_id, "GET", ""));
            Ok(Box::new(ApiRequestItem::new(
                id,
                draft,
                RequestExecutionSlot::new(),
                cx,
            )))
        }),
    );
    registry
}

fn parse_api_request_resource(resource: &ResourceId) -> Option<(String, String)> {
    let rest = resource.as_str().strip_prefix("glint://api/workspaces/")?;
    let (workspace, tail) = rest.split_once('/')?;
    let request_id = tail.strip_prefix("requests/")?;
    if workspace.is_empty() || request_id.is_empty() {
        return None;
    }
    Some((workspace.to_owned(), request_id.to_owned()))
}

/// Bridges an existing mounted [`Route`] view into a [`glint_workbench_core::pane::Pane`].
#[allow(dead_code)]
pub(crate) struct LegacyRouteItem {
    id: ItemId,
    route: Route,
    title: SharedString,
    resource: Option<ResourceId>,
    view: AnyView,
}

#[allow(dead_code)]
impl LegacyRouteItem {
    pub(crate) fn new(
        id: ItemId,
        route: Route,
        title: impl Into<SharedString>,
        view: AnyView,
    ) -> Self {
        let saved = state::route_to_id(route);
        let resource = ResourceId::parse(format!("glint://route/{saved}")).ok();
        Self {
            id,
            route,
            title: title.into(),
            resource,
            view,
        }
    }

    pub(crate) fn route(&self) -> Route {
        self.route
    }
}

impl ItemHandle for LegacyRouteItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        LEGACY_ROUTE_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }

    fn title(&self, _cx: &App) -> SharedString {
        self.title.clone()
    }

    fn is_dirty(&self, _cx: &App) -> bool {
        false
    }

    fn snapshot(&self, _cx: &App) -> Option<SnapshotItem> {
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: LEGACY_ROUTE_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: None,
        })
    }
}

#[cfg(feature = "markdown")]
#[allow(dead_code)]
pub(crate) struct MarkdownResourceItem {
    id: ItemId,
    resource: ResourceId,
    title: SharedString,
    view: AnyView,
    dirty: std::rc::Rc<std::cell::Cell<bool>>,
}

#[cfg(feature = "markdown")]
#[allow(dead_code)]
impl MarkdownResourceItem {
    pub(crate) fn new(
        id: ItemId,
        path: &std::path::Path,
        view: AnyView,
        dirty: std::rc::Rc<std::cell::Cell<bool>>,
    ) -> Self {
        let title = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| gpui_glint::paths::display_path(path));
        Self {
            id,
            resource: ResourceId::local_file(path),
            title: title.into(),
            view,
            dirty,
        }
    }
}

#[cfg(feature = "markdown")]
impl ItemHandle for MarkdownResourceItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        MARKDOWN_DOCUMENT_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        Some(&self.resource)
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }

    fn title(&self, _cx: &App) -> SharedString {
        self.title.clone()
    }

    fn is_dirty(&self, _cx: &App) -> bool {
        self.dirty.get()
    }

    fn snapshot(&self, _cx: &App) -> Option<SnapshotItem> {
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: MARKDOWN_DOCUMENT_ITEM_TYPE.into(),
            uri: self.resource.as_str().to_owned(),
            state: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_workbench_core::pane::{CloseOutcome, ClosePlan, OpenMode};
    use gpui::{Context, IntoElement, Render, Window, div};

    struct StubRouteView;
    impl Render for StubRouteView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn platform_host_mixes_api_request_and_legacy_items_across_panes(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut host = PlatformHostState::new(WindowId(1));
            let left = host.tabs.active_pane_id();
            let right = host.tabs.create_pane();

            let api_res = ResourceId::parse("glint://api/workspaces/demo/requests/101").unwrap();
            let api_id = host.tabs.allocate_item_id();
            let api_item = host
                .item_registry
                .create(API_REQUEST_ITEM_TYPE, api_id, Some(&api_res), cx)
                .unwrap();

            let legacy_id = host.tabs.allocate_item_id();
            let legacy_view: AnyView = cx.new(|_| StubRouteView).into();
            let legacy_item = Box::new(LegacyRouteItem::new(
                legacy_id,
                Route::Agent(glint_agent::Page::Chat),
                "Agent",
                legacy_view,
            ));

            assert_eq!(
                host.tabs
                    .open_in_pane(left, legacy_item, OpenMode::ReuseExisting),
                Some((legacy_id, false))
            );
            assert_eq!(
                host.tabs
                    .open_in_pane(left, api_item, OpenMode::ReuseExisting),
                Some((api_id, false))
            );
            assert_eq!(host.tabs.pane(left).unwrap().len(), 2);

            // Moving API request tab to the right pane preserves its ItemId.
            assert!(host.tabs.move_item(left, right, api_id, None));
            assert_eq!(host.tabs.pane(right).unwrap().active_id(), Some(api_id));
            assert_eq!(host.tabs.pane(left).unwrap().active_id(), Some(legacy_id));

            // Clean legacy item closes immediately.
            let ClosePlan::Immediate(outcome) = host.tabs.begin_close(left, legacy_id, cx) else {
                panic!("clean legacy item should close immediately");
            };
            assert_eq!(outcome, CloseOutcome::Closed(legacy_id));
            assert!(host.tabs.pane(left).unwrap().is_empty());
        });
    }

    #[gpui::test]
    async fn close_confirmation_prompt_tracks_needs_confirmation_save_error_and_cancel(
        cx: &mut gpui::TestAppContext,
    ) {
        use glint_platform::item::{CloseAction, SaveError};
        use glint_workbench_core::pane::ConfirmClosePlan;

        let (mut host, pane_id, item_id) = cx.update(|cx| {
            let mut host = PlatformHostState::new(WindowId(1));
            let pane_id = host.tabs.active_pane_id();
            let draft = cx.new(|_| {
                let mut model = RequestDraftModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "req-dirty",
                    "Create Order",
                    "POST",
                    "https://api.example.com/orders",
                );
                model.mark_edited("POST", "https://api.example.com/orders");
                model
            });
            let item_id = host.tabs.allocate_item_id();
            let item = Box::new(ApiRequestItem::new(
                item_id,
                draft,
                RequestExecutionSlot::new(),
                cx,
            ));
            host.tabs
                .open_in_pane(pane_id, item, OpenMode::ReuseExisting);
            (host, pane_id, item_id)
        });

        let decision = cx
            .update(|cx| {
                let ClosePlan::Pending(task) = host.tabs.begin_close(pane_id, item_id, cx) else {
                    panic!("dirty item should negotiate close");
                };
                task
            })
            .await;

        cx.update(|cx| {
            let outcome = host.tabs.finish_prepare_close(pane_id, item_id, decision);
            host.apply_close_outcome(outcome, cx);
            let prompt = host.pending_close.as_ref().expect("prompt should be shown");
            assert_eq!(prompt.item_id, item_id);
            assert_eq!(prompt.title.as_ref(), "Create Order");
            assert!(prompt.error.is_none());

            // Simulate a save failure: prompt stays open with error message, tab stays open.
            let failed = host.tabs.finish_save_close(
                pane_id,
                item_id,
                Err(SaveError::Io("permission denied".into())),
            );
            host.apply_close_outcome(failed, cx);
            let prompt = host
                .pending_close
                .as_ref()
                .expect("prompt stays open on error");
            assert!(
                prompt
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("permission denied")
            );
            assert_eq!(host.tabs.pane(pane_id).unwrap().len(), 1);

            // Cancel clears prompt and keeps tab open.
            let ConfirmClosePlan::Immediate(cancelled) =
                host.tabs
                    .begin_confirm_close(pane_id, item_id, CloseAction::Cancel, cx)
            else {
                panic!("cancel is immediate");
            };
            host.apply_close_outcome(cancelled, cx);
            assert!(host.pending_close.is_none());
            assert_eq!(host.tabs.pane(pane_id).unwrap().len(), 1);

            // Split active pane vertically, drag-resize it, and capture v2 LayoutSnapshot.
            let bottom_pane = host
                .split_active_pane(SplitAxis::Vertical)
                .expect("vertical split succeeds");
            assert_eq!(host.split_tree.leaf_count(), 2);
            host.split_drag = Some(SplitDragState {
                path: Vec::new(),
                axis: SplitAxis::Vertical,
                start_pos: 300.0,
                start_ratio: 0.5,
                container_px: 1000.0,
            });
            assert!(host.update_split_drag(0.0, 450.0));
            let snapshot = host.capture_layout_snapshot(Vec::new(), cx);
            assert_eq!(snapshot.version, CURRENT_SNAPSHOT_VERSION);
            assert_eq!(snapshot.docks.len(), 3);
            assert!(host.split_tree.collapse_pane(bottom_pane));
            assert_eq!(host.split_tree.leaf_count(), 1);
        });
    }

    #[gpui::test]
    fn open_api_request_reuses_existing_tab_and_window_close_merges_dirty_items(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut host = PlatformHostState::new(WindowId(1));

            // Double-clicking a collection/history entry opens an ApiRequestItem and reuses it.
            let (pane1, first_id, reused1) = host
                .open_api_request(
                    "demo",
                    "req-1",
                    "List Users",
                    "GET",
                    "https://api.example.com/users",
                    cx,
                )
                .expect("first open succeeds");
            assert!(!reused1);
            let (_, second_id, reused2) = host
                .open_api_request(
                    "demo",
                    "req-1",
                    "List Users",
                    "GET",
                    "https://api.example.com/users",
                    cx,
                )
                .expect("second open reuses tab");
            assert!(reused2);
            assert_eq!(first_id, second_id);

            // Clean tabs allow immediate window close.
            assert!(host.begin_window_close(cx));

            // Open a dirty request in pane 1, duplicate it into pane 2, and add a second dirty item in pane 2.
            let shared_draft = cx.new(|_| {
                let mut d = RequestDraftModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "req-dirty-shared",
                    "Shared Dirty",
                    "POST",
                    "https://api.example.com/orders",
                );
                d.mark_edited("POST", "https://api.example.com/orders");
                d
            });
            let shared_item_a = ApiRequestItem::new(
                host.tabs.allocate_item_id(),
                shared_draft,
                RequestExecutionSlot::new(),
                cx,
            );
            let shared_item_b = shared_item_a.duplicate_view(host.tabs.allocate_item_id(), cx);
            host.tabs
                .open_in_pane(pane1, Box::new(shared_item_a), OpenMode::ReuseExisting);

            let pane2 = host
                .split_active_pane(SplitAxis::Horizontal)
                .expect("split succeeds");
            host.tabs
                .open_in_pane(pane2, Box::new(shared_item_b), OpenMode::ReuseExisting);

            let other_dirty = cx.new(|_| {
                let mut d = RequestDraftModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "req-dirty-other",
                    "Other Dirty",
                    "PUT",
                    "https://api.example.com/profile",
                );
                d.mark_edited("PUT", "https://api.example.com/profile");
                d
            });
            let other_item = ApiRequestItem::new(
                host.tabs.allocate_item_id(),
                other_dirty,
                RequestExecutionSlot::new(),
                cx,
            );
            host.tabs
                .open_in_pane(pane2, Box::new(other_item), OpenMode::ReuseExisting);

            // Window close blocks and deduplicates the shared dirty resource across panes (2 unique items, not 3).
            assert!(!host.begin_window_close(cx));
            let prompt = host
                .pending_close
                .as_ref()
                .expect("merged window close prompt should be set");
            let merged = prompt
                .window_close_items
                .as_ref()
                .expect("window_close_items should be populated");
            assert_eq!(merged.len(), 2);
            assert_eq!(merged[0].title.as_ref(), "Shared Dirty");
            assert_eq!(merged[1].title.as_ref(), "Other Dirty");
        });
    }

    #[gpui::test]
    fn workspace_switch_stops_old_services_and_rejects_stale_generation_tasks(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut host = PlatformHostState::new(WindowId(1));
            let ws_default = host.workspace_session.epoch().workspace.clone();
            let ws_beta = WorkspaceId::new("beta").unwrap();

            host.workspace_services
                .register_connection(&ws_default, "db:default");
            host.workspace_services
                .register_subscription(&ws_default, "watch:default");
            let (epoch_a, task_a, cancel_a) = host.begin_workspace_task();
            assert!(!cancel_a.is_cancelled());

            // Failed preflight preserves active workspace and generation.
            let failed = host.switch_workspace(
                ws_beta.clone(),
                |_| Err("workspace locked".into()),
                cx,
            );
            assert!(matches!(failed, SwitchOutcome::Failed { .. }));
            assert!(host.workspace_session.is_current(&epoch_a));
            assert!(!cancel_a.is_cancelled());

            // Dirty tab blocks switch and preserves workspace A.
            let dirty_draft = cx.new(|_| {
                let mut d = RequestDraftModel::new(
                    ws_default.clone(),
                    "req-dirty",
                    "Unsaved",
                    "POST",
                    "https://api.example.com/dirty",
                );
                d.mark_edited("POST", "https://api.example.com/dirty");
                d
            });
            let dirty_item = ApiRequestItem::new(
                host.tabs.allocate_item_id(),
                dirty_draft.clone(),
                RequestExecutionSlot::new(),
                cx,
            );
            let pane_id = host.tabs.active_pane_id();
            host.tabs
                .open_in_pane(pane_id, Box::new(dirty_item), OpenMode::ReuseExisting);
            let cancelled = host.switch_workspace(ws_beta.clone(), |_| Ok(()), cx);
            assert!(matches!(cancelled, SwitchOutcome::Cancelled(_)));
            assert!(host.workspace_session.is_current(&epoch_a));

            // Save dirty draft, then retry switch -> succeeds, cancels task_a, releases old resources.
            dirty_draft.update(cx, |d, _| d.mark_saved());
            let switched = host.switch_workspace(ws_beta.clone(), |_| Ok(()), cx);
            assert!(matches!(
                switched,
                SwitchOutcome::Switched {
                    stopped_previous_exclusive_services: true,
                    ..
                }
            ));
            assert!(cancel_a.is_cancelled());
            assert_eq!(host.workspace_services.active_counts(&ws_default), (0, 0, 0));

            // Late completion from workspace A is dropped by generation guard.
            let mut applied_stale = false;
            assert!(!host.complete_workspace_task(&epoch_a, task_a, |_| {
                applied_stale = true;
            }));
            assert!(!applied_stale);

            // Fresh task in workspace B completes normally.
            let (epoch_b, task_b, cancel_b) = host.begin_workspace_task();
            assert!(!cancel_b.is_cancelled());
            let mut applied_fresh = false;
            assert!(host.complete_workspace_task(&epoch_b, task_b, |_| {
                applied_fresh = true;
            }));
            assert!(applied_fresh);
        });
    }
}
