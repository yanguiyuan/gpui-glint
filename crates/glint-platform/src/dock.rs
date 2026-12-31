//! Platform contracts for dockable tool windows (Collections, History,
//! Terminal, Git Log, Database, Agent, etc.).

use crate::snapshot::DockSide;
use gpui::{AnyView, App, FocusHandle, SharedString};
use std::collections::HashMap;
use std::fmt;

/// Static metadata for a registered tool window contribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolWindowDescriptor {
    pub id: &'static str,
    pub title: &'static str,
    pub default_side: DockSide,
    pub movable: bool,
}

/// Type-erased handle to a mounted tool window inside a dock.
///
/// Hiding a dock keeps the handle alive so sessions (terminal, chat, database)
/// are preserved. Closing a tool window with an active background process must
/// ask for confirmation before calling [`ToolWindowHandle::terminate_process`].
pub trait ToolWindowHandle: 'static {
    fn id(&self) -> &'static str;
    fn title(&self, cx: &App) -> SharedString;
    fn view(&self) -> AnyView;

    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        None
    }

    fn has_running_process(&self, _cx: &App) -> bool {
        false
    }

    fn terminate_process(&self, _cx: &mut App) {}
}

pub type ToolWindowFactory = Box<dyn Fn(&mut App) -> Result<Box<dyn ToolWindowHandle>, String>>;

#[derive(Debug, PartialEq, Eq)]
pub struct DuplicateToolWindowId(pub String);

impl fmt::Display for DuplicateToolWindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "duplicate tool window ID {:?}", self.0)
    }
}

impl std::error::Error for DuplicateToolWindowId {}

struct RegisteredToolWindow {
    descriptor: ToolWindowDescriptor,
    factory: ToolWindowFactory,
}

#[derive(Default)]
pub struct ToolWindowRegistry {
    entries: HashMap<&'static str, RegisteredToolWindow>,
    order: Vec<&'static str>,
}

impl ToolWindowRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        descriptor: ToolWindowDescriptor,
        factory: ToolWindowFactory,
    ) -> Result<(), DuplicateToolWindowId> {
        if self.entries.contains_key(descriptor.id) {
            return Err(DuplicateToolWindowId(descriptor.id.to_owned()));
        }
        self.order.push(descriptor.id);
        self.entries.insert(
            descriptor.id,
            RegisteredToolWindow {
                descriptor,
                factory,
            },
        );
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        if self.entries.remove(id).is_some() {
            self.order.retain(|entry| *entry != id);
            true
        } else {
            false
        }
    }

    pub fn descriptor(&self, id: &str) -> Option<ToolWindowDescriptor> {
        self.entries.get(id).map(|entry| entry.descriptor)
    }

    pub fn descriptors(&self) -> impl Iterator<Item = ToolWindowDescriptor> + '_ {
        self.order
            .iter()
            .filter_map(|id| self.entries.get(id).map(|entry| entry.descriptor))
    }

    pub fn create(&self, id: &str, cx: &mut App) -> Result<Box<dyn ToolWindowHandle>, String> {
        let Some(entry) = self.entries.get(id) else {
            return Err(format!("unregistered tool window: {id}"));
        };
        (entry.factory)(cx)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
