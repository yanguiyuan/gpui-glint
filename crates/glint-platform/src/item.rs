//! Heterogeneous workbench item contract and factory registry.
//!
//! Features implement [`ItemHandle`] to participate in panes, tab bars,
//! focus restoration, shared-document close negotiation, and layout snapshots
//! without exposing concrete domain view types to the workbench host.

use crate::resource::ResourceId;
use crate::snapshot::SnapshotItem;
use crate::workspace::ItemId;
use gpui::{AnyView, App, FocusHandle, SharedString, Task};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    Io(String),
    Cancelled,
    Rejected(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "save failed: {message}"),
            Self::Cancelled => write!(f, "save cancelled"),
            Self::Rejected(reason) => write!(f, "save rejected: {reason}"),
        }
    }
}

impl std::error::Error for SaveError {}

/// User choice when closing a dirty item whose resource has no other open view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Save,
    Discard,
    Cancel,
}

/// Result of [`ItemHandle::prepare_close`] before removing an item from a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    Allow,
    NeedsPrompt {
        title: SharedString,
        resource: Option<ResourceId>,
    },
    Cancel,
}

/// Type-erased handle to an open workbench view inside a pane.
///
/// Moving a tab across panes preserves its [`ItemId`] and underlying [`AnyView`].
/// Explicitly opening the same [`ResourceId`] in another pane creates a new
/// [`ItemId`] sharing the resource while keeping selection and scroll independent.
pub trait ItemHandle: 'static {
    fn id(&self) -> ItemId;
    fn item_type(&self) -> &'static str;
    fn resource(&self) -> Option<&ResourceId>;
    fn view(&self) -> AnyView;
    fn title(&self, cx: &App) -> SharedString;
    fn is_dirty(&self, cx: &App) -> bool;

    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        None
    }

    fn save(&self, cx: &mut App) -> Task<Result<(), SaveError>> {
        // A dirty view must opt in to persistence before Save can close it.
        Task::ready(if self.is_dirty(cx) {
            Err(SaveError::Rejected(format!(
                "{} 尚未接入保存功能，修改仍保留在当前标签页",
                self.title(cx)
            )))
        } else {
            Ok(())
        })
    }

    fn prepare_close(&self, cx: &mut App) -> Task<CloseDecision> {
        if self.is_dirty(cx) {
            Task::ready(CloseDecision::NeedsPrompt {
                title: self.title(cx),
                resource: self.resource().cloned(),
            })
        } else {
            Task::ready(CloseDecision::Allow)
        }
    }

    fn snapshot(&self, _cx: &App) -> Option<SnapshotItem> {
        None
    }

    /// Trigger the item's primary execute/submit action (for example, `Ctrl+Enter`
    /// sending an API request). Returns `true` when the item handled the action.
    fn trigger_primary_action(&self, _cx: &mut App) -> bool {
        false
    }
}

/// Factory creating a new item view for a registered item type.
pub type ItemFactory =
    Box<dyn Fn(ItemId, Option<&ResourceId>, &mut App) -> Result<Box<dyn ItemHandle>, String>>;

#[derive(Debug, PartialEq, Eq)]
pub struct DuplicateItemType(pub String);

impl fmt::Display for DuplicateItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "duplicate item type {:?}", self.0)
    }
}

impl std::error::Error for DuplicateItemType {}

#[derive(Default)]
pub struct ItemRegistry {
    factories: HashMap<&'static str, ItemFactory>,
}

impl ItemRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        item_type: &'static str,
        factory: ItemFactory,
    ) -> Result<(), DuplicateItemType> {
        if self.factories.contains_key(item_type) {
            return Err(DuplicateItemType(item_type.to_owned()));
        }
        self.factories.insert(item_type, factory);
        Ok(())
    }

    pub fn unregister(&mut self, item_type: &str) -> bool {
        self.factories.remove(item_type).is_some()
    }

    pub fn contains(&self, item_type: &str) -> bool {
        self.factories.contains_key(item_type)
    }

    pub fn len(&self) -> usize {
        self.factories.len()
    }

    pub fn is_empty(&self) -> bool {
        self.factories.is_empty()
    }

    pub fn create(
        &self,
        item_type: &str,
        id: ItemId,
        resource: Option<&ResourceId>,
        cx: &mut App,
    ) -> Result<Box<dyn ItemHandle>, String> {
        let Some(factory) = self.factories.get(item_type) else {
            return Err(format!("unregistered item type: {item_type}"));
        };
        factory(id, resource, cx)
    }
}
