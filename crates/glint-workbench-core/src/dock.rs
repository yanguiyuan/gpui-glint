//! Left/Right/Bottom dock layout and tool-window lifecycle manager.
//!
//! Preserves tool-window sessions when hidden, supports moving tool windows
//! between docks, clamps dock sizes, separates hiding from terminating running
//! processes, and persists/restores `DockSnapshot` records.

use glint_platform::dock::ToolWindowHandle;
use glint_platform::snapshot::{DockSide, DockSnapshot};
use gpui::{App, SharedString};
use std::collections::HashMap;

const DEFAULT_SIDE_WIDTH: f32 = 280.0;
const DEFAULT_BOTTOM_HEIGHT: f32 = 240.0;
const MIN_SIDE_WIDTH: f32 = 160.0;
const MAX_SIDE_WIDTH: f32 = 640.0;
const MIN_BOTTOM_HEIGHT: f32 = 120.0;
const MAX_BOTTOM_HEIGHT: f32 = 480.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolCloseDecision {
    Closed(&'static str),
    NeedsProcessConfirmation {
        id: &'static str,
        title: SharedString,
    },
    NotFound,
}

#[derive(Clone, Debug)]
pub struct DockState {
    pub side: DockSide,
    pub tool_ids: Vec<&'static str>,
    pub active: Option<&'static str>,
    pub size: f32,
    pub visible: bool,
}

impl DockState {
    fn new(side: DockSide) -> Self {
        let size = match side {
            DockSide::Left | DockSide::Right => DEFAULT_SIDE_WIDTH,
            DockSide::Bottom => DEFAULT_BOTTOM_HEIGHT,
        };
        Self {
            side,
            tool_ids: Vec::new(),
            active: None,
            size,
            visible: false,
        }
    }

    pub fn resize(&mut self, size: f32) {
        if !size.is_finite() {
            return;
        }
        let (min, max) = match self.side {
            DockSide::Left | DockSide::Right => (MIN_SIDE_WIDTH, MAX_SIDE_WIDTH),
            DockSide::Bottom => (MIN_BOTTOM_HEIGHT, MAX_BOTTOM_HEIGHT),
        };
        self.size = size.clamp(min, max);
    }

    pub fn to_snapshot(&self) -> DockSnapshot {
        DockSnapshot {
            side: self.side,
            active: self.active.map(ToOwned::to_owned),
            size: self.size,
            visible: self.visible,
        }
    }
}

pub struct DockLayout {
    left: DockState,
    right: DockState,
    bottom: DockState,
    handles: HashMap<&'static str, Box<dyn ToolWindowHandle>>,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl DockLayout {
    pub fn new() -> Self {
        Self {
            left: DockState::new(DockSide::Left),
            right: DockState::new(DockSide::Right),
            bottom: DockState::new(DockSide::Bottom),
            handles: HashMap::new(),
        }
    }

    pub fn dock(&self, side: DockSide) -> &DockState {
        match side {
            DockSide::Left => &self.left,
            DockSide::Right => &self.right,
            DockSide::Bottom => &self.bottom,
        }
    }

    pub fn dock_mut(&mut self, side: DockSide) -> &mut DockState {
        match side {
            DockSide::Left => &mut self.left,
            DockSide::Right => &mut self.right,
            DockSide::Bottom => &mut self.bottom,
        }
    }

    pub fn handle(&self, id: &str) -> Option<&dyn ToolWindowHandle> {
        self.handles.get(id).map(|h| h.as_ref())
    }

    pub fn active_handle(&self, side: DockSide) -> Option<&dyn ToolWindowHandle> {
        let dock = self.dock(side);
        if !dock.visible {
            return None;
        }
        let active = dock.active?;
        self.handle(active)
    }

    pub fn any_visible(&self) -> bool {
        self.left.visible || self.right.visible || self.bottom.visible
    }

    pub fn dock_tool(&mut self, side: DockSide, handle: Box<dyn ToolWindowHandle>) -> bool {
        let id = handle.id();
        if self.handles.contains_key(id) {
            return false;
        }
        self.handles.insert(id, handle);
        let dock = self.dock_mut(side);
        dock.tool_ids.push(id);
        if dock.active.is_none() {
            dock.active = Some(id);
        }
        true
    }

    pub fn side_of(&self, id: &str) -> Option<DockSide> {
        [DockSide::Left, DockSide::Right, DockSide::Bottom]
            .into_iter()
            .find(|&side| self.dock(side).tool_ids.contains(&id))
    }

    /// Toggle visibility of a docked tool window. Hiding preserves its mounted view & session state.
    pub fn toggle_tool(&mut self, id: &'static str) -> bool {
        let Some(side) = self.side_of(id) else {
            return false;
        };
        let dock = self.dock_mut(side);
        if dock.visible && dock.active == Some(id) {
            dock.visible = false;
        } else {
            dock.active = Some(id);
            dock.visible = true;
        }
        true
    }

    pub fn show_tool(&mut self, id: &'static str) -> bool {
        let Some(side) = self.side_of(id) else {
            return false;
        };
        let dock = self.dock_mut(side);
        dock.active = Some(id);
        dock.visible = true;
        true
    }

    pub fn hide_dock(&mut self, side: DockSide) {
        self.dock_mut(side).visible = false;
    }

    /// Move a tool window to another dock side without recreating its view or losing session state.
    pub fn move_tool(&mut self, id: &'static str, target_side: DockSide) -> bool {
        let Some(from_side) = self.side_of(id) else {
            return false;
        };
        if from_side == target_side {
            return true;
        }
        let from = self.dock_mut(from_side);
        from.tool_ids.retain(|entry| *entry != id);
        if from.active == Some(id) {
            from.active = from.tool_ids.first().copied();
            if from.active.is_none() {
                from.visible = false;
            }
        }
        let dest = self.dock_mut(target_side);
        dest.tool_ids.push(id);
        dest.active = Some(id);
        dest.visible = true;
        true
    }

    pub fn resize_dock(&mut self, side: DockSide, size: f32) {
        self.dock_mut(side).resize(size);
    }

    /// Request closing a tool window. Running processes (e.g. Terminal) require explicit confirmation
    /// rather than silently terminating.
    pub fn request_close_tool(&mut self, id: &'static str, cx: &App) -> ToolCloseDecision {
        let Some(handle) = self.handles.get(id) else {
            return ToolCloseDecision::NotFound;
        };
        if handle.has_running_process(cx) {
            return ToolCloseDecision::NeedsProcessConfirmation {
                id,
                title: handle.title(cx),
            };
        }
        self.remove_tool(id);
        ToolCloseDecision::Closed(id)
    }

    pub fn confirm_terminate_tool(&mut self, id: &'static str, cx: &mut App) -> bool {
        let Some(handle) = self.handles.get(id) else {
            return false;
        };
        handle.terminate_process(cx);
        self.remove_tool(id)
    }

    fn remove_tool(&mut self, id: &'static str) -> bool {
        let removed = self.handles.remove(id).is_some();
        if let Some(side) = self.side_of(id) {
            let dock = self.dock_mut(side);
            dock.tool_ids.retain(|entry| *entry != id);
            if dock.active == Some(id) {
                dock.active = dock.tool_ids.first().copied();
                if dock.active.is_none() {
                    dock.visible = false;
                }
            }
        }
        removed
    }

    pub fn to_snapshots(&self) -> Vec<DockSnapshot> {
        vec![
            self.left.to_snapshot(),
            self.right.to_snapshot(),
            self.bottom.to_snapshot(),
        ]
    }

    /// Restore dock visibility, size, and active tool window from persisted snapshots.
    /// Unknown or removed tool IDs are skipped without breaking restoration.
    pub fn restore_snapshots(&mut self, snapshots: &[DockSnapshot]) {
        for snap in snapshots {
            let dock = self.dock_mut(snap.side);
            dock.resize(snap.size);
            if let Some(active_id) = snap.active.as_deref()
                && let Some(&matched) = dock.tool_ids.iter().find(|id| **id == active_id)
            {
                dock.active = Some(matched);
            }
            dock.visible = snap.visible && dock.active.is_some();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AnyView, AppContext, Context, Entity, IntoElement, Render, Window, div};
    use std::cell::Cell;
    use std::rc::Rc;

    struct FakeToolView {
        session_lines: usize,
    }

    impl Render for FakeToolView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct FakeToolHandle {
        id: &'static str,
        title: SharedString,
        view: Entity<FakeToolView>,
        running: Rc<Cell<bool>>,
    }

    impl ToolWindowHandle for FakeToolHandle {
        fn id(&self) -> &'static str {
            self.id
        }

        fn title(&self, _cx: &App) -> SharedString {
            self.title.clone()
        }

        fn view(&self) -> AnyView {
            self.view.clone().into()
        }

        fn has_running_process(&self, _cx: &App) -> bool {
            self.running.get()
        }

        fn terminate_process(&self, _cx: &mut App) {
            self.running.set(false);
        }
    }

    #[gpui::test]
    fn dock_hiding_preserves_session_moving_keeps_entity_and_running_process_confirms(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut docks = DockLayout::new();
            let term_view = cx.new(|_| FakeToolView { session_lines: 42 });
            let running = Rc::new(Cell::new(true));
            let term = Box::new(FakeToolHandle {
                id: "tool.terminal",
                title: "终端".into(),
                view: term_view.clone(),
                running: running.clone(),
            });
            let collections = Box::new(FakeToolHandle {
                id: "api.collections",
                title: "集合".into(),
                view: cx.new(|_| FakeToolView { session_lines: 0 }),
                running: Rc::new(Cell::new(false)),
            });

            assert!(docks.dock_tool(DockSide::Bottom, term));
            assert!(docks.dock_tool(DockSide::Left, collections));

            // Show then hide terminal: view entity & session_lines stay intact.
            assert!(docks.toggle_tool("tool.terminal"));
            assert!(docks.dock(DockSide::Bottom).visible);
            assert!(docks.toggle_tool("tool.terminal"));
            assert!(!docks.dock(DockSide::Bottom).visible);
            assert_eq!(term_view.read(cx).session_lines, 42);

            // Move collections from Left to Right: Left collapses, Right shows it.
            assert!(docks.move_tool("api.collections", DockSide::Right));
            assert_eq!(docks.side_of("api.collections"), Some(DockSide::Right));
            assert!(!docks.dock(DockSide::Left).visible);
            assert!(docks.dock(DockSide::Right).visible);

            // Snapshot & restore preserves size, visibility, and active tool.
            docks.resize_dock(DockSide::Right, 900.0); // clamped to 640
            let snaps = docks.to_snapshots();
            docks.hide_dock(DockSide::Right);
            docks.restore_snapshots(&snaps);
            assert!(docks.dock(DockSide::Right).visible);
            assert_eq!(docks.dock(DockSide::Right).size, MAX_SIDE_WIDTH);
            assert_eq!(docks.dock(DockSide::Right).active, Some("api.collections"));

            // Closing terminal while process is running requires confirmation.
            assert_eq!(
                docks.request_close_tool("tool.terminal", cx),
                ToolCloseDecision::NeedsProcessConfirmation {
                    id: "tool.terminal",
                    title: "终端".into(),
                }
            );
            assert!(docks.handle("tool.terminal").is_some());

            // Confirming termination stops process and removes tool.
            assert!(docks.confirm_terminate_tool("tool.terminal", cx));
            assert!(!running.get());
            assert!(docks.handle("tool.terminal").is_none());
        });
    }
}
