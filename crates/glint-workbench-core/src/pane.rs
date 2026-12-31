//! Heterogeneous tab panes, MRU focus fallback, cross-pane tab movement,
//! and shared-document close negotiation with zero business crate dependencies.

use glint_platform::item::{CloseAction, CloseDecision, ItemHandle, SaveError};
use glint_platform::resource::ResourceId;
use glint_platform::snapshot::SnapshotNode;
use glint_platform::workspace::ItemId;
use gpui::{App, SharedString, Task};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    /// Reuse an existing item with the same [`ResourceId`] in the target pane.
    ReuseExisting,
    /// Always mount a new view with a fresh [`ItemId`] even when sharing a resource.
    NewView,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed(ItemId),
    NeedsConfirmation {
        pane_id: PaneId,
        item_id: ItemId,
        title: SharedString,
        resource: Option<ResourceId>,
    },
    Cancelled(ItemId),
    SaveFailed {
        pane_id: PaneId,
        item_id: ItemId,
        error: SaveError,
    },
    NotFound,
}

pub enum ClosePlan {
    Immediate(CloseOutcome),
    Pending(Task<CloseDecision>),
}

pub enum ConfirmClosePlan {
    Immediate(CloseOutcome),
    Saving(Task<Result<(), SaveError>>),
}

pub struct Pane {
    id: PaneId,
    items: Vec<Box<dyn ItemHandle>>,
    active: Option<ItemId>,
    pinned: HashSet<ItemId>,
    mru: Vec<ItemId>,
}

impl Pane {
    pub fn new(id: PaneId) -> Self {
        Self {
            id,
            items: Vec::new(),
            active: None,
            pinned: HashSet::new(),
            mru: Vec::new(),
        }
    }

    pub fn id(&self) -> PaneId {
        self.id
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[Box<dyn ItemHandle>] {
        &self.items
    }

    pub fn active_id(&self) -> Option<ItemId> {
        self.active
    }

    pub fn active_item(&self) -> Option<&dyn ItemHandle> {
        let active = self.active?;
        self.item(active)
    }

    pub fn item(&self, id: ItemId) -> Option<&dyn ItemHandle> {
        self.items
            .iter()
            .find(|item| item.id() == id)
            .map(|item| item.as_ref())
    }

    pub fn is_pinned(&self, id: ItemId) -> bool {
        self.pinned.contains(&id)
    }

    pub fn find_by_resource(&self, resource: &ResourceId) -> Option<ItemId> {
        self.items
            .iter()
            .find(|item| item.resource() == Some(resource))
            .map(|item| item.id())
    }

    pub fn open_item(&mut self, item: Box<dyn ItemHandle>, mode: OpenMode) -> (ItemId, bool) {
        if mode == OpenMode::ReuseExisting
            && let Some(resource) = item.resource()
            && let Some(existing_id) = self.find_by_resource(resource)
        {
            self.activate(existing_id);
            return (existing_id, true);
        }

        let insert_at = self
            .active
            .and_then(|active| self.items.iter().position(|it| it.id() == active))
            .map(|idx| idx + 1)
            .unwrap_or(self.items.len());
        let id = self.insert_item_at(Some(insert_at), item);
        (id, false)
    }

    pub fn activate(&mut self, id: ItemId) -> bool {
        if !self.items.iter().any(|item| item.id() == id) {
            return false;
        }
        self.active = Some(id);
        self.touch_mru(id);
        true
    }

    pub fn toggle_pin(&mut self, id: ItemId) -> bool {
        let Some(pos) = self.items.iter().position(|item| item.id() == id) else {
            return false;
        };
        if self.pinned.remove(&id) {
            let item = self.items.remove(pos);
            let target = self.pinned_prefix_len();
            self.items.insert(target, item);
        } else {
            let item = self.items.remove(pos);
            let target = self.pinned_prefix_len();
            self.pinned.insert(id);
            self.items.insert(target, item);
        }
        true
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() {
            return false;
        }
        if from == to {
            return true;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        true
    }

    pub fn take_item(&mut self, id: ItemId) -> Option<Box<dyn ItemHandle>> {
        let pos = self.items.iter().position(|item| item.id() == id)?;
        let item = self.items.remove(pos);
        self.pinned.remove(&id);
        self.mru.retain(|entry| *entry != id);
        if self.active == Some(id) {
            self.active = self.mru.last().copied().or_else(|| {
                if self.items.is_empty() {
                    None
                } else {
                    let fallback = pos.min(self.items.len() - 1);
                    Some(self.items[fallback].id())
                }
            });
            if let Some(next_active) = self.active {
                self.touch_mru(next_active);
            }
        }
        Some(item)
    }

    pub fn insert_item_at(&mut self, index: Option<usize>, item: Box<dyn ItemHandle>) -> ItemId {
        let id = item.id();
        let min_unpinned = self.pinned_prefix_len();
        let target = index
            .unwrap_or(self.items.len())
            .clamp(min_unpinned, self.items.len());
        self.items.insert(target, item);
        self.active = Some(id);
        self.touch_mru(id);
        id
    }

    pub fn remove_item(&mut self, id: ItemId) -> bool {
        self.take_item(id).is_some()
    }

    pub fn to_snapshot(&self, cx: &App) -> SnapshotNode {
        SnapshotNode::Pane {
            active: self.active.map(|id| id.0.to_string()),
            items: self
                .items
                .iter()
                .filter_map(|item| item.snapshot(cx))
                .collect(),
        }
    }

    fn pinned_prefix_len(&self) -> usize {
        self.items
            .iter()
            .take_while(|item| self.pinned.contains(&item.id()))
            .count()
    }

    fn touch_mru(&mut self, id: ItemId) {
        self.mru.retain(|entry| *entry != id);
        self.mru.push(id);
    }
}

/// Window-level coordinator for heterogeneous panes, tab moves, and shared-document close rules.
pub struct TabWorkspace {
    next_pane_id: u64,
    next_item_id: u64,
    panes: Vec<Pane>,
    active_pane: PaneId,
}

impl Default for TabWorkspace {
    fn default() -> Self {
        Self::new()
    }
}

impl TabWorkspace {
    pub fn new() -> Self {
        let first = PaneId(1);
        Self {
            next_pane_id: 2,
            next_item_id: 1,
            panes: vec![Pane::new(first)],
            active_pane: first,
        }
    }

    pub fn allocate_item_id(&mut self) -> ItemId {
        let id = ItemId(self.next_item_id);
        self.next_item_id += 1;
        id
    }

    pub fn create_pane(&mut self) -> PaneId {
        let id = PaneId(self.next_pane_id);
        self.next_pane_id += 1;
        self.panes.push(Pane::new(id));
        id
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn active_pane_id(&self) -> PaneId {
        self.active_pane
    }

    pub fn set_active_pane(&mut self, pane_id: PaneId) -> bool {
        if self.panes.iter().any(|pane| pane.id() == pane_id) {
            self.active_pane = pane_id;
            true
        } else {
            false
        }
    }

    pub fn pane(&self, pane_id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.id() == pane_id)
    }

    pub fn pane_mut(&mut self, pane_id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.id() == pane_id)
    }

    pub fn active_item(&self) -> Option<&dyn ItemHandle> {
        self.pane(self.active_pane)?.active_item()
    }

    /// Resolve by stable identity so navigation remains valid across pane moves.
    pub fn activate_item(&mut self, item: ItemId) -> bool {
        for pane in &mut self.panes {
            if pane.activate(item) {
                self.active_pane = pane.id();
                return true;
            }
        }
        false
    }

    pub fn open_in_pane(
        &mut self,
        pane_id: PaneId,
        item: Box<dyn ItemHandle>,
        mode: OpenMode,
    ) -> Option<(ItemId, bool)> {
        let pane = self.pane_mut(pane_id)?;
        let result = pane.open_item(item, mode);
        self.active_pane = pane_id;
        Some(result)
    }

    /// Move an open tab from `from_pane` to `to_pane`, preserving its [`ItemId`] and view entity.
    pub fn move_item(
        &mut self,
        from_pane: PaneId,
        to_pane: PaneId,
        item_id: ItemId,
        target_index: Option<usize>,
    ) -> bool {
        if from_pane == to_pane {
            let Some(pane) = self.pane_mut(from_pane) else {
                return false;
            };
            let Some(from) = pane.items().iter().position(|item| item.id() == item_id) else {
                return false;
            };
            let to = target_index
                .unwrap_or(pane.len().saturating_sub(1))
                .min(pane.len().saturating_sub(1));
            return pane.reorder(from, to);
        }
        if self.pane(to_pane).is_none() {
            return false;
        }
        let Some(item) = self
            .pane_mut(from_pane)
            .and_then(|pane| pane.take_item(item_id))
        else {
            return false;
        };
        let Some(dest) = self.pane_mut(to_pane) else {
            return false;
        };
        dest.insert_item_at(target_index, item);
        self.active_pane = to_pane;
        true
    }

    /// Count how many open item views across all panes reference the same resource.
    pub fn resource_view_count(&self, resource: &ResourceId) -> usize {
        self.panes
            .iter()
            .flat_map(|pane| pane.items().iter())
            .filter(|item| item.resource() == Some(resource))
            .count()
    }

    /// Start closing an item. Clean items and non-last views of a shared resource close immediately;
    /// only the last dirty view of a resource triggers `prepare_close` negotiation.
    pub fn begin_close(&mut self, pane_id: PaneId, item_id: ItemId, cx: &mut App) -> ClosePlan {
        let Some((is_dirty, shared_count)) = self.pane(pane_id).and_then(|pane| {
            let item = pane.item(item_id)?;
            let shared = item
                .resource()
                .map(|res| self.resource_view_count(res))
                .unwrap_or(1);
            Some((item.is_dirty(cx), shared))
        }) else {
            return ClosePlan::Immediate(CloseOutcome::NotFound);
        };

        if !is_dirty || shared_count > 1 {
            if let Some(pane) = self.pane_mut(pane_id) {
                pane.remove_item(item_id);
            }
            return ClosePlan::Immediate(CloseOutcome::Closed(item_id));
        }

        let Some(task) = self
            .pane(pane_id)
            .and_then(|pane| pane.item(item_id))
            .map(|item| item.prepare_close(cx))
        else {
            return ClosePlan::Immediate(CloseOutcome::NotFound);
        };
        ClosePlan::Pending(task)
    }

    pub fn finish_prepare_close(
        &mut self,
        pane_id: PaneId,
        item_id: ItemId,
        decision: CloseDecision,
    ) -> CloseOutcome {
        match decision {
            CloseDecision::Allow => {
                if self
                    .pane_mut(pane_id)
                    .is_some_and(|pane| pane.remove_item(item_id))
                {
                    CloseOutcome::Closed(item_id)
                } else {
                    CloseOutcome::NotFound
                }
            }
            CloseDecision::NeedsPrompt { title, resource } => CloseOutcome::NeedsConfirmation {
                pane_id,
                item_id,
                title,
                resource,
            },
            CloseDecision::Cancel => CloseOutcome::Cancelled(item_id),
        }
    }

    pub fn begin_confirm_close(
        &mut self,
        pane_id: PaneId,
        item_id: ItemId,
        action: CloseAction,
        cx: &mut App,
    ) -> ConfirmClosePlan {
        match action {
            CloseAction::Cancel => ConfirmClosePlan::Immediate(CloseOutcome::Cancelled(item_id)),
            CloseAction::Discard => {
                if self
                    .pane_mut(pane_id)
                    .is_some_and(|pane| pane.remove_item(item_id))
                {
                    ConfirmClosePlan::Immediate(CloseOutcome::Closed(item_id))
                } else {
                    ConfirmClosePlan::Immediate(CloseOutcome::NotFound)
                }
            }
            CloseAction::Save => {
                let Some(task) = self
                    .pane(pane_id)
                    .and_then(|pane| pane.item(item_id))
                    .map(|item| item.save(cx))
                else {
                    return ConfirmClosePlan::Immediate(CloseOutcome::NotFound);
                };
                ConfirmClosePlan::Saving(task)
            }
        }
    }

    pub fn finish_save_close(
        &mut self,
        pane_id: PaneId,
        item_id: ItemId,
        result: Result<(), SaveError>,
    ) -> CloseOutcome {
        match result {
            Ok(()) => {
                if self
                    .pane_mut(pane_id)
                    .is_some_and(|pane| pane.remove_item(item_id))
                {
                    CloseOutcome::Closed(item_id)
                } else {
                    CloseOutcome::NotFound
                }
            }
            Err(error) => CloseOutcome::SaveFailed {
                pane_id,
                item_id,
                error,
            },
        }
    }

    /// Collect all dirty items across all panes, deduplicating multiple views of
    /// the same shared [`ResourceId`] so window close prompts each dirty document once.
    pub fn dirty_items(&self, cx: &App) -> Vec<DirtyItemEntry> {
        let mut seen_resources = std::collections::HashSet::new();
        let mut dirty = Vec::new();
        for pane in &self.panes {
            for item in pane.items() {
                if !item.is_dirty(cx) {
                    continue;
                }
                if let Some(res) = item.resource() {
                    if !seen_resources.insert(res.as_str().to_owned()) {
                        continue;
                    }
                }
                dirty.push(DirtyItemEntry {
                    pane_id: pane.id(),
                    item_id: item.id(),
                    title: item.title(cx),
                    resource: item.resource().cloned(),
                });
            }
        }
        dirty
    }

    /// Initiate `save()` for each specified `(pane_id, item_id)` pair.
    pub fn save_items(
        &self,
        targets: &[(PaneId, ItemId)],
        cx: &mut App,
    ) -> Vec<(PaneId, ItemId, Task<Result<(), SaveError>>)> {
        let mut tasks = Vec::new();
        for &(pane_id, item_id) in targets {
            if let Some(item) = self.pane(pane_id).and_then(|pane| pane.item(item_id)) {
                tasks.push((pane_id, item_id, item.save(cx)));
            }
        }
        tasks
    }
}

/// Summary of one unique dirty item across panes, used for merged window-close confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirtyItemEntry {
    pub pane_id: PaneId,
    pub item_id: ItemId,
    pub title: SharedString,
    pub resource: Option<ResourceId>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::snapshot::SnapshotItem;
    use gpui::{AnyView, AppContext, Context, Entity, IntoElement, Render, Window, div};
    use std::cell::Cell;
    use std::rc::Rc;

    struct FakeDocView {
        draft: String,
    }

    impl Render for FakeDocView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct FakeItem {
        id: ItemId,
        item_type: &'static str,
        title: SharedString,
        resource: Option<ResourceId>,
        view: Entity<FakeDocView>,
        dirty: Rc<Cell<bool>>,
        fail_save: Rc<Cell<bool>>,
    }

    impl FakeItem {
        #[allow(clippy::new_ret_no_self)]
        fn new(
            id: ItemId,
            item_type: &'static str,
            title: &'static str,
            resource: Option<ResourceId>,
            dirty: bool,
            cx: &mut App,
        ) -> (Box<dyn ItemHandle>, Entity<FakeDocView>, Rc<Cell<bool>>) {
            let view = cx.new(|_| FakeDocView {
                draft: format!("draft-{title}"),
            });
            let fail_save = Rc::new(Cell::new(false));
            let handle = Box::new(Self {
                id,
                item_type,
                title: title.into(),
                resource,
                view: view.clone(),
                dirty: Rc::new(Cell::new(dirty)),
                fail_save: fail_save.clone(),
            });
            (handle, view, fail_save)
        }
    }

    impl ItemHandle for FakeItem {
        fn id(&self) -> ItemId {
            self.id
        }

        fn item_type(&self) -> &'static str {
            self.item_type
        }

        fn resource(&self) -> Option<&ResourceId> {
            self.resource.as_ref()
        }

        fn view(&self) -> AnyView {
            self.view.clone().into()
        }

        fn title(&self, _cx: &App) -> SharedString {
            self.title.clone()
        }

        fn is_dirty(&self, _cx: &App) -> bool {
            self.dirty.get()
        }

        fn save(&self, _cx: &mut App) -> Task<Result<(), SaveError>> {
            if self.fail_save.get() {
                Task::ready(Err(SaveError::Io("disk full".into())))
            } else {
                self.dirty.set(false);
                Task::ready(Ok(()))
            }
        }

        fn snapshot(&self, _cx: &App) -> Option<SnapshotItem> {
            Some(SnapshotItem {
                id: self.id.0.to_string(),
                item_type: self.item_type.into(),
                uri: self
                    .resource
                    .as_ref()
                    .map(|r| r.as_str().to_owned())
                    .unwrap_or_default(),
                state: None,
            })
        }
    }

    #[gpui::test]
    fn heterogeneous_pane_moves_tabs_preserving_item_id_and_view_state(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut ws = TabWorkspace::new();
            let left = ws.active_pane_id();
            let right = ws.create_pane();

            let md_res = ResourceId::parse("file:///D:/repo/README.md").unwrap();
            let api_res = ResourceId::parse("glint://api/workspaces/demo/requests/123").unwrap();

            let md_id = ws.allocate_item_id();
            let (md_item, md_view, _) = FakeItem::new(
                md_id,
                "markdown.document",
                "README.md",
                Some(md_res.clone()),
                false,
                cx,
            );
            let api_id = ws.allocate_item_id();
            let (api_item, api_view, _) = FakeItem::new(
                api_id,
                "api.request",
                "GET /users",
                Some(api_res.clone()),
                true,
                cx,
            );

            // Mix Markdown and API Request in the same pane.
            assert_eq!(
                ws.open_in_pane(left, md_item, OpenMode::ReuseExisting),
                Some((md_id, false))
            );
            assert_eq!(
                ws.open_in_pane(left, api_item, OpenMode::ReuseExisting),
                Some((api_id, false))
            );
            assert_eq!(ws.pane(left).unwrap().len(), 2);
            assert_eq!(ws.pane(left).unwrap().active_id(), Some(api_id));

            // Re-opening the same resource in ReuseExisting mode activates instead of duplicating.
            let dup_id = ws.allocate_item_id();
            let (dup_md, _, _) = FakeItem::new(
                dup_id,
                "markdown.document",
                "README.md",
                Some(md_res),
                false,
                cx,
            );
            assert_eq!(
                ws.open_in_pane(left, dup_md, OpenMode::ReuseExisting),
                Some((md_id, true))
            );
            assert_eq!(ws.pane(left).unwrap().len(), 2);
            assert_eq!(ws.pane(left).unwrap().active_id(), Some(md_id));

            // Mutate draft state inside the API view, then move it to the right pane.
            api_view.update(cx, |v, _| v.draft = "edited-body".into());
            assert!(ws.move_item(left, right, api_id, None));

            // ItemId and exact Entity<FakeDocView> (with edited draft) are preserved.
            assert_eq!(ws.pane(left).unwrap().len(), 1);
            assert_eq!(ws.pane(left).unwrap().active_id(), Some(md_id));
            let moved = ws.pane(right).unwrap().active_item().unwrap();
            assert_eq!(moved.id(), api_id);
            assert_eq!(moved.view().entity_id(), api_view.entity_id());
            assert_eq!(api_view.read(cx).draft, "edited-body");
            assert_eq!(md_view.read(cx).draft, "draft-README.md");

            // Snapshot captures active item & heterogeneous types.
            let SnapshotNode::Pane { active, items } = ws.pane(right).unwrap().to_snapshot(cx)
            else {
                panic!("expected pane snapshot");
            };
            assert_eq!(active.as_deref(), Some("2"));
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].item_type, "api.request");
        });
    }

    #[gpui::test]
    async fn shared_document_prompts_only_on_last_dirty_view_and_save_failure_keeps_tab(
        cx: &mut gpui::TestAppContext,
    ) {
        let mut ws = TabWorkspace::new();
        let left = ws.active_pane_id();
        let right = ws.create_pane();
        let shared = ResourceId::parse("glint://api/workspaces/demo/requests/9").unwrap();

        let (id1, id2, fail_save_2) = cx.update(|cx| {
            let id1 = ws.allocate_item_id();
            let (item1, _, _) = FakeItem::new(
                id1,
                "api.request",
                "POST /orders",
                Some(shared.clone()),
                true,
                cx,
            );
            let id2 = ws.allocate_item_id();
            let (item2, _, fail_save_2) = FakeItem::new(
                id2,
                "api.request",
                "POST /orders",
                Some(shared.clone()),
                true,
                cx,
            );
            ws.open_in_pane(left, item1, OpenMode::ReuseExisting);
            ws.open_in_pane(right, item2, OpenMode::NewView);
            assert_eq!(ws.resource_view_count(&shared), 2);
            (id1, id2, fail_save_2)
        });

        // Closing the first dirty view while another view of the same resource exists closes immediately.
        cx.update(|cx| {
            let ClosePlan::Immediate(outcome) = ws.begin_close(left, id1, cx) else {
                panic!("non-last view of shared resource should close immediately");
            };
            assert_eq!(outcome, CloseOutcome::Closed(id1));
            assert!(ws.pane(left).unwrap().is_empty());
            assert_eq!(ws.pane(left).unwrap().active_id(), None);
            assert_eq!(ws.resource_view_count(&shared), 1);
        });

        // Closing the last dirty view requires confirmation.
        let decision = cx
            .update(|cx| {
                let ClosePlan::Pending(task) = ws.begin_close(right, id2, cx) else {
                    panic!("last dirty view should negotiate close");
                };
                task
            })
            .await;
        assert!(matches!(
            ws.finish_prepare_close(right, id2, decision),
            CloseOutcome::NeedsConfirmation { item_id, .. } if item_id == id2
        ));
        assert_eq!(ws.pane(right).unwrap().len(), 1);

        // Cancel keeps the tab open.
        cx.update(|cx| {
            let ConfirmClosePlan::Immediate(outcome) =
                ws.begin_confirm_close(right, id2, CloseAction::Cancel, cx)
            else {
                panic!("cancel should be immediate");
            };
            assert_eq!(outcome, CloseOutcome::Cancelled(id2));
            assert_eq!(ws.pane(right).unwrap().len(), 1);
        });

        // Save failure keeps the tab open and surfaces SaveFailed.
        fail_save_2.set(true);
        let save_err = cx
            .update(|cx| {
                let ConfirmClosePlan::Saving(task) =
                    ws.begin_confirm_close(right, id2, CloseAction::Save, cx)
                else {
                    panic!("save should return saving task");
                };
                task
            })
            .await;
        assert!(matches!(
            ws.finish_save_close(right, id2, save_err),
            CloseOutcome::SaveFailed { item_id, .. } if item_id == id2
        ));
        assert_eq!(ws.pane(right).unwrap().len(), 1);

        // Save success closes the last tab cleanly.
        fail_save_2.set(false);
        let save_ok = cx
            .update(|cx| {
                let ConfirmClosePlan::Saving(task) =
                    ws.begin_confirm_close(right, id2, CloseAction::Save, cx)
                else {
                    panic!("save should return saving task");
                };
                task
            })
            .await;
        assert_eq!(
            ws.finish_save_close(right, id2, save_ok),
            CloseOutcome::Closed(id2)
        );
        assert!(ws.pane(right).unwrap().is_empty());
        assert_eq!(ws.pane(right).unwrap().active_id(), None);
    }

    #[gpui::test]
    fn closing_active_tab_restores_mru_and_pinning_keeps_pinned_tabs_first(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut ws = TabWorkspace::new();
            let pane_id = ws.active_pane_id();
            let id1 = ws.allocate_item_id();
            let id2 = ws.allocate_item_id();
            let id3 = ws.allocate_item_id();

            let (i1, _, _) = FakeItem::new(id1, "markdown.document", "A.md", None, false, cx);
            let (i2, _, _) = FakeItem::new(id2, "markdown.document", "B.md", None, false, cx);
            let (i3, _, _) = FakeItem::new(id3, "api.request", "C", None, false, cx);

            ws.open_in_pane(pane_id, i1, OpenMode::NewView);
            ws.open_in_pane(pane_id, i2, OpenMode::NewView);
            ws.open_in_pane(pane_id, i3, OpenMode::NewView);

            // Visit A -> C so MRU is [B, A, C]. Closing C should activate A (not B).
            ws.pane_mut(pane_id).unwrap().activate(id1);
            ws.pane_mut(pane_id).unwrap().activate(id3);
            let ClosePlan::Immediate(outcome) = ws.begin_close(pane_id, id3, cx) else {
                panic!("clean item should close immediately");
            };
            assert_eq!(outcome, CloseOutcome::Closed(id3));
            assert_eq!(ws.pane(pane_id).unwrap().active_id(), Some(id1));

            // Pinning B moves it ahead of unpinned A.
            assert!(ws.pane_mut(pane_id).unwrap().toggle_pin(id2));
            let order: Vec<ItemId> = ws
                .pane(pane_id)
                .unwrap()
                .items()
                .iter()
                .map(|i| i.id())
                .collect();
            assert_eq!(order, vec![id2, id1]);
            assert!(ws.pane(pane_id).unwrap().is_pinned(id2));
        });
    }
}
