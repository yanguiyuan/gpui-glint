//! Workspace identity, window ownership, generation guards, and layered config.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Stable logical identifier for a workspace (e.g. `"demo"`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    pub fn new(id: impl Into<String>) -> Result<Self, String> {
        let id = id.into();
        let trimmed = id.trim();
        if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
            return Err(format!("invalid workspace id: {id:?}"));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for WorkspaceId {
    fn default() -> Self {
        Self("default".to_owned())
    }
}

impl AsRef<str> for WorkspaceId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for WorkspaceId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Stable identifier for an open Workbench window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

/// Unique identifier for a single opened view instance (Tab / Item).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ItemId(pub u64);

/// Monotonic generator for window-local or process-wide item IDs.
#[derive(Debug, Default)]
pub struct IdGenerator(AtomicU64);

impl IdGenerator {
    pub const fn new(start: u64) -> Self {
        Self(AtomicU64::new(start))
    }

    pub fn next_item(&self) -> ItemId {
        ItemId(self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }

    pub fn next_window(&self) -> WindowId {
        WindowId(self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// Monotonically increasing counter incremented on every workspace switch.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct WorkspaceGeneration(pub u64);

/// Snapshot of the active workspace and generation captured when spawning async work.
/// Callbacks must verify `session.is_current(&epoch)` before mutating workspace state.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceEpoch {
    pub workspace: WorkspaceId,
    pub generation: WorkspaceGeneration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchOutcome {
    /// Target workspace is now active with a bumped generation.
    Switched {
        previous: WorkspaceEpoch,
        current: WorkspaceEpoch,
        stopped_previous_exclusive_services: bool,
    },
    /// Already on the target workspace; no switch occurred.
    Unchanged(WorkspaceEpoch),
    /// User cancelled during dirty-draft negotiation; previous state preserved.
    Cancelled(WorkspaceEpoch),
    /// Target preflight or load failed; previous state preserved and retryable.
    Failed {
        active: WorkspaceEpoch,
        target: WorkspaceId,
        reason: String,
    },
}

/// Manages active workspace lifecycle, window attachment counts, and generation guards.
#[derive(Debug)]
pub struct WorkspaceSession {
    active: WorkspaceEpoch,
    windows: BTreeMap<WorkspaceId, BTreeSet<WindowId>>,
}

impl WorkspaceSession {
    pub fn new(initial: WorkspaceId, first_window: WindowId) -> Self {
        let mut windows = BTreeMap::new();
        let mut set = BTreeSet::new();
        set.insert(first_window);
        windows.insert(initial.clone(), set);
        Self {
            active: WorkspaceEpoch {
                workspace: initial,
                generation: WorkspaceGeneration(1),
            },
            windows,
        }
    }

    pub fn epoch(&self) -> &WorkspaceEpoch {
        &self.active
    }

    /// Returns true only if an async result still belongs to the active workspace and generation.
    pub fn is_current(&self, epoch: &WorkspaceEpoch) -> bool {
        self.active == *epoch
    }

    pub fn attach_window(&mut self, workspace: &WorkspaceId, window: WindowId) {
        self.windows
            .entry(workspace.clone())
            .or_default()
            .insert(window);
    }

    /// Detaches a window from a workspace. Returns `true` when the last window leaves,
    /// signaling that workspace-exclusive services (watchers, pools, tasks) should stop.
    pub fn detach_window(&mut self, workspace: &WorkspaceId, window: WindowId) -> bool {
        let Some(set) = self.windows.get_mut(workspace) else {
            return false;
        };
        if !set.remove(&window) {
            return false;
        }
        if set.is_empty() {
            self.windows.remove(workspace);
            true
        } else {
            false
        }
    }

    pub fn window_count(&self, workspace: &WorkspaceId) -> usize {
        self.windows.get(workspace).map_or(0, BTreeSet::len)
    }

    /// Switch a window to `target` in strict M2 order:
    /// 1. Preflight target workspace.
    /// 2. Negotiate dirty drafts (if cancelled, keep old workspace and generation).
    /// 3. Commit: detach window from old workspace, increment generation, attach to target.
    pub fn switch_window<P, D>(
        &mut self,
        window: WindowId,
        target: WorkspaceId,
        preflight: P,
        confirm_dirty: D,
    ) -> SwitchOutcome
    where
        P: FnOnce(&WorkspaceId) -> Result<(), String>,
        D: FnOnce(&WorkspaceEpoch) -> bool,
    {
        if self.active.workspace == target {
            self.attach_window(&target, window);
            return SwitchOutcome::Unchanged(self.active.clone());
        }
        if let Err(reason) = preflight(&target) {
            return SwitchOutcome::Failed {
                active: self.active.clone(),
                target,
                reason,
            };
        }
        if !confirm_dirty(&self.active) {
            return SwitchOutcome::Cancelled(self.active.clone());
        }
        let previous = self.active.clone();
        let stopped_previous_exclusive_services = self.detach_window(&previous.workspace, window);
        let next_gen = WorkspaceGeneration(previous.generation.0.saturating_add(1));
        self.active = WorkspaceEpoch {
            workspace: target.clone(),
            generation: next_gen,
        };
        self.attach_window(&target, window);
        SwitchOutcome::Switched {
            previous,
            current: self.active.clone(),
            stopped_previous_exclusive_services,
        }
    }
}

/// Cancellation handle associated with a workspace-scoped background task.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceCancelToken {
    cancelled: Arc<AtomicBool>,
}

impl WorkspaceCancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Unique identifier for a task tracked under a workspace service scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceTaskId(pub u64);

/// Counts of resources released when stopping a workspace's exclusive services.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoppedServicesSummary {
    pub closed_connections: usize,
    pub dropped_subscriptions: usize,
    pub cancelled_tasks: usize,
}

#[derive(Debug, Default)]
struct WorkspaceServiceScope {
    connections: BTreeSet<String>,
    subscriptions: BTreeSet<String>,
    tasks: BTreeMap<WorkspaceTaskId, WorkspaceCancelToken>,
}

/// Holds connections, subscriptions, and in-flight task cancellation handles
/// scoped by [`WorkspaceId`].
#[derive(Debug, Default)]
pub struct WorkspaceServiceRegistry {
    next_task_id: u64,
    scopes: BTreeMap<WorkspaceId, WorkspaceServiceScope>,
}

impl WorkspaceServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_connection(&mut self, workspace: &WorkspaceId, name: impl Into<String>) {
        self.scopes
            .entry(workspace.clone())
            .or_default()
            .connections
            .insert(name.into());
    }

    pub fn unregister_connection(&mut self, workspace: &WorkspaceId, name: &str) -> bool {
        self.scopes
            .get_mut(workspace)
            .is_some_and(|scope| scope.connections.remove(name))
    }

    pub fn register_subscription(&mut self, workspace: &WorkspaceId, name: impl Into<String>) {
        self.scopes
            .entry(workspace.clone())
            .or_default()
            .subscriptions
            .insert(name.into());
    }

    pub fn unregister_subscription(&mut self, workspace: &WorkspaceId, name: &str) -> bool {
        self.scopes
            .get_mut(workspace)
            .is_some_and(|scope| scope.subscriptions.remove(name))
    }

    pub fn spawn_task(&mut self, epoch: &WorkspaceEpoch) -> (WorkspaceTaskId, WorkspaceCancelToken) {
        self.next_task_id = self.next_task_id.saturating_add(1);
        let id = WorkspaceTaskId(self.next_task_id);
        let token = WorkspaceCancelToken::new();
        self.scopes
            .entry(epoch.workspace.clone())
            .or_default()
            .tasks
            .insert(id, token.clone());
        (id, token)
    }

    pub fn finish_task(&mut self, workspace: &WorkspaceId, task_id: WorkspaceTaskId) -> bool {
        self.scopes
            .get_mut(workspace)
            .is_some_and(|scope| scope.tasks.remove(&task_id).is_some())
    }

    /// Cancel all in-flight tasks and release connections/subscriptions for `workspace`.
    pub fn stop_workspace_services(&mut self, workspace: &WorkspaceId) -> StoppedServicesSummary {
        let Some(scope) = self.scopes.remove(workspace) else {
            return StoppedServicesSummary::default();
        };
        for token in scope.tasks.values() {
            token.cancel();
        }
        StoppedServicesSummary {
            closed_connections: scope.connections.len(),
            dropped_subscriptions: scope.subscriptions.len(),
            cancelled_tasks: scope.tasks.len(),
        }
    }

    /// Returns `(connections, subscriptions, active_tasks)` for `workspace`.
    pub fn active_counts(&self, workspace: &WorkspaceId) -> (usize, usize, usize) {
        self.scopes.get(workspace).map_or((0, 0, 0), |scope| {
            (
                scope.connections.len(),
                scope.subscriptions.len(),
                scope.tasks.len(),
            )
        })
    }
}

/// Configuration scope precedence: Window > Workspace > User.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigScope {
    User,
    Workspace,
    Window,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayeredConfig<T> {
    pub user: Option<T>,
    pub workspace: Option<T>,
    pub window: Option<T>,
}

impl<T> LayeredConfig<T> {
    pub fn resolve(&self) -> Option<(&T, ConfigScope)> {
        if let Some(v) = &self.window {
            Some((v, ConfigScope::Window))
        } else if let Some(v) = &self.workspace {
            Some((v, ConfigScope::Workspace))
        } else {
            self.user.as_ref().map(|v| (v, ConfigScope::User))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_result_from_previous_workspace_is_rejected_by_generation() {
        let ws_a = WorkspaceId::new("alpha").unwrap();
        let ws_b = WorkspaceId::new("beta").unwrap();
        let w1 = WindowId(1);
        let mut session = WorkspaceSession::new(ws_a.clone(), w1);
        let epoch_a = session.epoch().clone();
        assert!(session.is_current(&epoch_a));

        let outcome = session.switch_window(w1, ws_b.clone(), |_| Ok(()), |_| true);
        let SwitchOutcome::Switched {
            previous,
            current,
            stopped_previous_exclusive_services,
        } = outcome
        else {
            panic!("expected switch");
        };
        assert_eq!(previous, epoch_a);
        assert_eq!(current.workspace, ws_b);
        assert!(stopped_previous_exclusive_services);
        assert!(!session.is_current(&epoch_a));
        assert!(session.is_current(&current));

        // Even switching back to alpha bumps generation so stale alpha tasks cannot apply.
        let back = session.switch_window(w1, ws_a, |_| Ok(()), |_| true);
        assert!(matches!(back, SwitchOutcome::Switched { .. }));
        assert!(!session.is_current(&epoch_a));
    }

    #[test]
    fn cancelled_or_failed_switch_preserves_active_workspace_and_allows_retry() {
        let ws_a = WorkspaceId::new("alpha").unwrap();
        let ws_b = WorkspaceId::new("beta").unwrap();
        let w1 = WindowId(1);
        let mut session = WorkspaceSession::new(ws_a.clone(), w1);
        let original = session.epoch().clone();

        // Cancel during dirty-draft check keeps A untouched.
        let cancelled = session.switch_window(w1, ws_b.clone(), |_| Ok(()), |_| false);
        assert_eq!(cancelled, SwitchOutcome::Cancelled(original.clone()));
        assert_eq!(session.epoch(), &original);
        assert_eq!(session.window_count(&ws_a), 1);

        // Preflight failure keeps A untouched and retryable.
        let failed = session.switch_window(
            w1,
            ws_b.clone(),
            |_| Err("workspace locked".into()),
            |_| true,
        );
        assert!(matches!(failed, SwitchOutcome::Failed { .. }));
        assert_eq!(session.epoch(), &original);

        // Retry succeeds.
        let ok = session.switch_window(w1, ws_b, |_| Ok(()), |_| true);
        assert!(matches!(ok, SwitchOutcome::Switched { .. }));
    }

    #[test]
    fn exclusive_services_stop_only_when_last_window_leaves() {
        let ws_a = WorkspaceId::new("alpha").unwrap();
        let ws_b = WorkspaceId::new("beta").unwrap();
        let mut session = WorkspaceSession::new(ws_a.clone(), WindowId(1));
        session.attach_window(&ws_a, WindowId(2));

        let first = session.switch_window(WindowId(1), ws_b, |_| Ok(()), |_| true);
        assert!(matches!(
            first,
            SwitchOutcome::Switched {
                stopped_previous_exclusive_services: false,
                ..
            }
        ));
        assert!(session.detach_window(&ws_a, WindowId(2)));
        assert_eq!(session.window_count(&ws_a), 0);
    }

    #[test]
    fn layered_config_follows_window_workspace_user_precedence() {
        let mut cfg = LayeredConfig {
            user: Some("light"),
            workspace: None,
            window: None,
        };
        assert_eq!(cfg.resolve(), Some((&"light", ConfigScope::User)));
        cfg.workspace = Some("dark");
        assert_eq!(cfg.resolve(), Some((&"dark", ConfigScope::Workspace)));
        cfg.window = Some("jetbrains");
        assert_eq!(cfg.resolve(), Some((&"jetbrains", ConfigScope::Window)));
    }

    #[test]
    fn workspace_service_registry_isolates_and_cancels_resources_on_stop() {
        let ws_a = WorkspaceId::new("alpha").unwrap();
        let ws_b = WorkspaceId::new("beta").unwrap();
        let epoch_a = WorkspaceEpoch {
            workspace: ws_a.clone(),
            generation: WorkspaceGeneration(1),
        };
        let epoch_b = WorkspaceEpoch {
            workspace: ws_b.clone(),
            generation: WorkspaceGeneration(2),
        };

        let mut registry = WorkspaceServiceRegistry::new();
        registry.register_connection(&ws_a, "sqlite:alpha");
        registry.register_subscription(&ws_a, "fs-watch:alpha");
        let (task_a, cancel_a) = registry.spawn_task(&epoch_a);
        let (_task_b, cancel_b) = registry.spawn_task(&epoch_b);

        assert_eq!(registry.active_counts(&ws_a), (1, 1, 1));
        assert_eq!(registry.active_counts(&ws_b), (0, 0, 1));
        assert!(!cancel_a.is_cancelled());

        let stopped = registry.stop_workspace_services(&ws_a);
        assert_eq!(
            stopped,
            StoppedServicesSummary {
                closed_connections: 1,
                dropped_subscriptions: 1,
                cancelled_tasks: 1,
            }
        );
        assert!(cancel_a.is_cancelled());
        assert!(!cancel_b.is_cancelled());
        assert!(!registry.finish_task(&ws_a, task_a));
        assert_eq!(registry.active_counts(&ws_a), (0, 0, 0));
        assert_eq!(registry.active_counts(&ws_b), (0, 0, 1));
    }
}
