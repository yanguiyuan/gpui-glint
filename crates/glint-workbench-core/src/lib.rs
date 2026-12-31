//! Window-local view ownership. No knowledge of routes or built-in feature crates.
pub mod dock;
pub mod handoff;
pub mod pane;
pub mod split_tree;

use gpui::{AnyView, App, Entity};
use std::collections::HashMap;
use std::hash::Hash;

/// Capture only the services required by this view. Creation happens on first use.
pub type ViewFactory = Box<dyn FnOnce(&mut App) -> AnyView>;

enum Slot {
    Pending(ViewFactory),
    Ready(AnyView),
}

pub struct WindowViews<K> {
    slots: HashMap<K, Slot>,
}

impl<K: Eq + Hash> WindowViews<K> {
    /// Consume a complete set of factories without mounting any view.
    pub fn new(factories: impl IntoIterator<Item = (K, ViewFactory)>) -> Result<Self, K> {
        let mut slots = HashMap::new();
        for (key, factory) in factories {
            if slots.contains_key(&key) {
                return Err(key);
            }
            slots.insert(key, Slot::Pending(factory));
        }
        Ok(Self { slots })
    }

    /// Observers should never instantiate an invisible feature.
    pub fn get<T: 'static>(&self, key: K) -> Option<Entity<T>> {
        match self.slots.get(&key)? {
            Slot::Pending(_) => None,
            Slot::Ready(view) => view.clone().downcast().ok(),
        }
    }

    /// Returns the same entity for all panes and popouts of this window.
    /// The flag is true exactly once, so callers can attach subscriptions once.
    pub fn mount(&mut self, key: K, cx: &mut App) -> Option<(AnyView, bool)> {
        let slot = self.slots.get_mut(&key)?;
        if let Slot::Ready(view) = slot {
            return Some((view.clone(), false));
        }
        let Slot::Pending(factory) = self.slots.remove(&key)? else {
            unreachable!()
        };
        let view = factory(cx);
        self.slots.insert(key, Slot::Ready(view.clone()));
        Some((view, true))
    }

    /// The owner must first stop feature services and release its subscriptions.
    pub fn unregister(&mut self, key: K) -> bool {
        self.slots.remove(&key).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Context, IntoElement, ParentElement, Render, Window, div};

    struct Example;
    impl Render for Example {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct EmptyHost {
        views: WindowViews<u8>,
    }

    impl Render for EmptyHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if let Some((view, _)) = self.views.mount(0, cx) {
                div().child(view)
            } else {
                div()
            }
        }
    }

    fn factory() -> ViewFactory {
        Box::new(|cx| cx.new(|_| Example).into())
    }

    #[gpui::test]
    fn mounting_is_lazy_and_window_local(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut first = WindowViews::new([(1, factory())]).unwrap();
            let mut second = WindowViews::new([(1, factory())]).unwrap();
            assert_eq!(first.len(), 1);
            assert!(!first.is_empty());
            assert!(first.get::<Example>(1).is_none());
            let (view, created) = first.mount(1, cx).unwrap();
            assert!(created);
            let (again, created) = first.mount(1, cx).unwrap();
            assert!(!created);
            assert_eq!(view.entity_id(), again.entity_id());
            assert_eq!(
                first.get::<Example>(1).unwrap().entity_id(),
                view.entity_id()
            );
            assert_ne!(second.mount(1, cx).unwrap().0.entity_id(), view.entity_id());
            assert!(first.unregister(1));
            assert!(first.is_empty());
            assert!(first.mount(1, cx).is_none());
            assert!(second.get::<Example>(1).is_some());
        });
    }

    #[gpui::test]
    fn empty_duplicate_and_revoked_factories(cx: &mut gpui::TestAppContext) {
        let mut views = WindowViews::<u8>::new([]).unwrap();
        assert!(views.is_empty());
        cx.update(|cx| assert!(views.mount(0, cx).is_none()));
        assert!(matches!(
            WindowViews::new([(1, factory()), (1, factory())]),
            Err(1)
        ));
        let mut views = WindowViews::new([(
            1,
            Box::new(|_: &mut App| -> AnyView { panic!() }) as ViewFactory,
        )])
        .unwrap();
        assert!(views.unregister(1));
        assert!(!views.unregister(1));
    }

    #[gpui::test]
    fn empty_registry_mounts_empty_workbench_window(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, _| EmptyHost {
            views: WindowViews::new([]).unwrap(),
        });
        window
            .update(cx, |host, _, _| {
                assert!(host.views.is_empty());
            })
            .unwrap();
    }
}
