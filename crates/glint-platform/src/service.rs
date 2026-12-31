//! Process/host-scoped singleton registry ensuring shared services (such as
//! `glint-vault`, `glint-plugin-host`, and `settings`) retain a single unique
//! instance across windows and feature modules.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    AlreadyRegistered(&'static str),
    TypeMismatch {
        id: &'static str,
        expected: TypeId,
        actual: TypeId,
    },
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRegistered(id) => write!(f, "shared service already registered: {id}"),
            Self::TypeMismatch { id, .. } => write!(f, "shared service type mismatch: {id}"),
        }
    }
}

impl std::error::Error for ServiceError {}

struct ServiceEntry {
    type_id: TypeId,
    value: Box<dyn Any>,
}

/// Holds one unique instance per service identifier (`"vault"`, `"plugin_host"`, etc.).
#[derive(Default)]
pub struct SharedServiceRegistry {
    entries: BTreeMap<&'static str, ServiceEntry>,
}

impl SharedServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a brand-new singleton service. Fails if `id` is already registered.
    pub fn register<T: 'static>(
        &mut self,
        id: &'static str,
        instance: T,
    ) -> Result<(), ServiceError> {
        if self.entries.contains_key(id) {
            return Err(ServiceError::AlreadyRegistered(id));
        }
        self.entries.insert(
            id,
            ServiceEntry {
                type_id: TypeId::of::<T>(),
                value: Box::new(instance),
            },
        );
        Ok(())
    }

    /// Returns the existing singleton for `id`, or initializes and registers it once.
    pub fn get_or_init<T: Clone + 'static>(
        &mut self,
        id: &'static str,
        init: impl FnOnce() -> T,
    ) -> Result<T, ServiceError> {
        if let Some(entry) = self.entries.get(id) {
            return entry
                .value
                .downcast_ref::<T>()
                .cloned()
                .ok_or(ServiceError::TypeMismatch {
                    id,
                    expected: TypeId::of::<T>(),
                    actual: entry.type_id,
                });
        }
        let instance = init();
        self.register(id, instance.clone())?;
        Ok(instance)
    }

    /// Retrieves a clone of the registered singleton (e.g. `Arc<T>` or `gpui::Entity<T>`).
    pub fn get<T: Clone + 'static>(&self, id: &'static str) -> Option<T> {
        self.entries
            .get(id)
            .and_then(|entry| entry.value.downcast_ref::<T>())
            .cloned()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        self.entries.remove(id).is_some()
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.entries.keys().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn shared_service_registry_enforces_single_unique_instance() {
        let mut registry = SharedServiceRegistry::new();
        let init_count = AtomicUsize::new(0);

        let first = registry
            .get_or_init("vault", || {
                init_count.fetch_add(1, Ordering::SeqCst);
                Arc::new(42usize)
            })
            .expect("initial registration succeeds");
        let second = registry
            .get_or_init("vault", || {
                init_count.fetch_add(1, Ordering::SeqCst);
                Arc::new(99usize)
            })
            .expect("subsequent lookup returns existing instance");

        assert_eq!(init_count.load(Ordering::SeqCst), 1);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(
            registry.register("vault", Arc::new(7usize)),
            Err(ServiceError::AlreadyRegistered("vault"))
        );
        assert!(matches!(
            registry.get_or_init("vault", || String::from("wrong-type")),
            Err(ServiceError::TypeMismatch { id: "vault", .. })
        ));
    }
}
