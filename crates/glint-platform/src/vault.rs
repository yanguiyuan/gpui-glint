//! Shared credential vault contracts so feature crates (`glint-agent`,
//! `glint-api`, etc.) can consume vault state, environment variables, and
//! embedded vault views without a compile-time dependency on `glint-vault`.

use crate::vault_ui::UnavailableVaultView;
use gpui::{AnyView, App, AppContext, Entity, EntityId, Subscription};
use gpui_glint::components::WorkspaceStatusBar;
use std::sync::{Arc, Mutex};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// Non-secret metadata summary of a vault entry, safe for listings and audits.
#[derive(Clone, serde::Serialize, Zeroize, ZeroizeOnDrop)]
pub struct VaultEntrySummary {
    pub id: String,
    pub title: String,
    pub username: String,
    pub website: String,
    pub env_identifier: String,
    pub env_name: Option<String>,
    pub updated_at: String,
}

/// Full unlocked vault entry including sensitive fields; zeroized on drop.
#[derive(Clone, Default, Zeroize, ZeroizeOnDrop)]
pub struct VaultEntrySecret {
    pub id: String,
    pub title: String,
    pub username: String,
    pub website: String,
    pub env_identifier: String,
    pub password: String,
    pub notes: String,
    pub updated_at: String,
}

#[derive(Default)]
struct EnvironmentState {
    unlocked: bool,
    entries: Vec<VaultEntrySummary>,
    variables: Zeroizing<Vec<(String, String)>>,
}

/// Thread-safe handle to live unlocked vault metadata and exported child-process
/// environment variables (`GLINT_<ID>_PWD`).
#[derive(Clone, Default)]
pub struct VaultEnvironment(Arc<Mutex<EnvironmentState>>);

impl VaultEnvironment {
    pub fn replace(&self, entries: &[VaultEntrySecret]) {
        let entries_summary = entries
            .iter()
            .map(|entry| VaultEntrySummary {
                id: entry.id.clone(),
                title: entry.title.clone(),
                username: entry.username.clone(),
                website: entry.website.clone(),
                env_identifier: entry.env_identifier.clone(),
                env_name: (!entry.env_identifier.is_empty())
                    .then(|| format!("GLINT_{}_PWD", entry.env_identifier.to_ascii_uppercase())),
                updated_at: entry.updated_at.clone(),
            })
            .collect();
        let variables = Zeroizing::new(
            entries
                .iter()
                .filter(|entry| !entry.env_identifier.is_empty())
                .map(|entry| {
                    (
                        format!("GLINT_{}_PWD", entry.env_identifier.to_ascii_uppercase()),
                        entry.password.clone(),
                    )
                })
                .collect(),
        );
        *self.0.lock().unwrap() = EnvironmentState {
            unlocked: true,
            entries: entries_summary,
            variables,
        };
    }

    pub fn clear(&self) {
        *self.0.lock().unwrap() = EnvironmentState::default();
    }

    /// Metadata only; a locked vault (`None`) is distinct from an unlocked, empty vault (`Some([])`).
    pub fn entries(&self) -> Option<Vec<VaultEntrySummary>> {
        let state = self.0.lock().unwrap();
        state.unlocked.then(|| state.entries.clone())
    }

    /// The caller should only retain this snapshot until the child process has started.
    pub fn snapshot(&self) -> Zeroizing<Vec<(String, String)>> {
        self.0.lock().unwrap().variables.clone()
    }
}

/// Host-supplied adapter bridging a concrete vault UI entity (such as
/// `glint_vault::VaultPage`) to consumer feature crates.
pub trait VaultViewAdapter: 'static {
    fn view(&self) -> AnyView;

    fn entity_id(&self) -> EntityId {
        self.view().entity_id()
    }

    fn environment(&self, cx: &App) -> VaultEnvironment;

    fn status_bar(&self, cx: &App) -> WorkspaceStatusBar;

    fn is_unlocked(&self, cx: &App) -> bool;

    fn is_initialized(&self, cx: &App) -> bool;

    fn no_master_password_enabled(&self, cx: &App) -> bool;

    fn unlocked_entries(&self, cx: &App) -> Option<Vec<VaultEntrySecret>>;

    fn set_visible(&self, visible: bool, cx: &mut App);

    fn lock(&self, cx: &mut App);

    fn unlock_passwordless_now(&self, cx: &mut App);

    fn request_navigation(&self, cx: &mut App);

    fn set_no_master_password(&self, enabled: bool, cx: &mut App);

    fn observe(&self, cx: &mut App, callback: Box<dyn FnMut(&mut App) + 'static>) -> Subscription;

    fn subscribe_navigation(
        &self,
        cx: &mut App,
        callback: Box<dyn FnMut(&mut App) + 'static>,
    ) -> Option<Subscription>;
}

/// Type-erased, cloneable handle to a host-owned credential vault view.
#[derive(Clone)]
pub struct VaultHandle(Arc<dyn VaultViewAdapter>);

impl VaultHandle {
    pub fn new(adapter: impl VaultViewAdapter) -> Self {
        Self(Arc::new(adapter))
    }

    /// Creates a locked, no-op vault handle for standalone/test contexts where
    /// no `glint-vault` instance is supplied by a host workbench.
    pub fn unavailable(cx: &mut App) -> Self {
        let entity = cx.new(|_| UnavailableVaultView);
        Self::new(UnavailableVaultAdapter {
            entity,
            environment: VaultEnvironment::default(),
        })
    }

    pub fn view(&self) -> AnyView {
        self.0.view()
    }

    pub fn entity_id(&self) -> EntityId {
        self.0.entity_id()
    }

    pub fn environment(&self, cx: &App) -> VaultEnvironment {
        self.0.environment(cx)
    }

    pub fn status_bar(&self, cx: &App) -> WorkspaceStatusBar {
        self.0.status_bar(cx)
    }

    pub fn is_unlocked(&self, cx: &App) -> bool {
        self.0.is_unlocked(cx)
    }

    pub fn is_initialized(&self, cx: &App) -> bool {
        self.0.is_initialized(cx)
    }

    pub fn no_master_password_enabled(&self, cx: &App) -> bool {
        self.0.no_master_password_enabled(cx)
    }

    pub fn unlocked_entries(&self, cx: &App) -> Option<Vec<VaultEntrySecret>> {
        self.0.unlocked_entries(cx)
    }

    pub fn set_visible(&self, visible: bool, cx: &mut App) {
        self.0.set_visible(visible, cx);
    }

    pub fn lock(&self, cx: &mut App) {
        self.0.lock(cx);
    }

    pub fn unlock_passwordless_now(&self, cx: &mut App) {
        self.0.unlock_passwordless_now(cx);
    }

    pub fn request_navigation(&self, cx: &mut App) {
        self.0.request_navigation(cx);
    }

    pub fn set_no_master_password(&self, enabled: bool, cx: &mut App) {
        self.0.set_no_master_password(enabled, cx);
    }

    pub fn observe(
        &self,
        cx: &mut App,
        callback: impl FnMut(&mut App) + 'static,
    ) -> Subscription {
        self.0.observe(cx, Box::new(callback))
    }

    pub fn subscribe_navigation(
        &self,
        cx: &mut App,
        callback: impl FnMut(&mut App) + 'static,
    ) -> Option<Subscription> {
        self.0.subscribe_navigation(cx, Box::new(callback))
    }
}

struct UnavailableVaultAdapter {
    entity: Entity<UnavailableVaultView>,
    environment: VaultEnvironment,
}

impl VaultViewAdapter for UnavailableVaultAdapter {
    fn view(&self) -> AnyView {
        self.entity.clone().into()
    }

    fn environment(&self, _cx: &App) -> VaultEnvironment {
        self.environment.clone()
    }

    fn status_bar(&self, _cx: &App) -> WorkspaceStatusBar {
        WorkspaceStatusBar::text("密码箱", "不可用")
    }

    fn is_unlocked(&self, _cx: &App) -> bool {
        false
    }

    fn is_initialized(&self, _cx: &App) -> bool {
        false
    }

    fn no_master_password_enabled(&self, _cx: &App) -> bool {
        false
    }

    fn unlocked_entries(&self, _cx: &App) -> Option<Vec<VaultEntrySecret>> {
        None
    }

    fn set_visible(&self, _visible: bool, _cx: &mut App) {}

    fn lock(&self, _cx: &mut App) {}

    fn unlock_passwordless_now(&self, _cx: &mut App) {}

    fn request_navigation(&self, _cx: &mut App) {}

    fn set_no_master_password(&self, _enabled: bool, _cx: &mut App) {}

    fn observe(
        &self,
        cx: &mut App,
        mut callback: Box<dyn FnMut(&mut App) + 'static>,
    ) -> Subscription {
        cx.observe(&self.entity, move |_, cx| callback(cx))
    }

    fn subscribe_navigation(
        &self,
        _cx: &mut App,
        _callback: Box<dyn FnMut(&mut App) + 'static>,
    ) -> Option<Subscription> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_named_entries_are_exported_and_live_handles_observe_clear() {
        let environment = VaultEnvironment::default();
        let consumer = environment.clone();
        let mut entry = VaultEntrySecret::default();
        entry.password = "p@ss\"word\n$HOME;=你好".into();
        environment.replace(&[entry.clone()]);
        assert!(consumer.snapshot().is_empty());
        entry.env_identifier = "WORK_MAIL".into();
        environment.replace(&[entry.clone()]);
        assert_eq!(
            consumer.snapshot().as_slice(),
            &[("GLINT_WORK_MAIL_PWD".into(), entry.password.clone())]
        );
        environment.clear();
        assert!(consumer.snapshot().is_empty());
    }

    #[test]
    fn metadata_excludes_secrets_and_distinguishes_empty_from_locked() {
        let environment = VaultEnvironment::default();
        assert!(environment.entries().is_none());
        environment.replace(&[]);
        assert!(environment.entries().unwrap().is_empty());
        let mut entry = VaultEntrySecret::default();
        entry.title = "Work".into();
        entry.password = "never-return-this-password".into();
        entry.notes = "never-return-these-notes".into();
        environment.replace(&[entry.clone()]);
        let entries = environment.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].env_name.is_none());
        let json = serde_json::to_string(&entries).unwrap();
        assert!(!json.contains(&entry.password));
        assert!(!json.contains(&entry.notes));
        entry.env_identifier = "WORK".into();
        environment.replace(&[entry]);
        assert_eq!(
            environment.entries().unwrap()[0].env_name.as_deref(),
            Some("GLINT_WORK_PWD")
        );
        environment.clear();
        assert!(environment.entries().is_none());
    }
}
