//! Reusable notification timeline panel (`NotificationPanel`) with built-in
//! deduplication store, unread tracking, card list, action buttons, and
//! extensible header/empty-state slots.

mod panel;
#[cfg(test)]
mod tests;

pub use panel::{
    NotificationActionItem, NotificationEmptyActionBuilder, NotificationItem, NotificationLevel,
    NotificationPanel, NotificationPanelConfig, NotificationPanelEvent, NotificationToolbarContent,
    NotificationToolbarItem,
};
