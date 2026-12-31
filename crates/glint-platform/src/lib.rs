//! Shared contracts for built-in Glint features.
pub mod command;
pub mod panes;

use gpui_glint::components::Icon;

#[derive(Clone, Copy, Debug)]
pub struct NavEntry<P> {
    pub id: &'static str,
    pub saved_id: &'static str,
    pub icon: Icon,
    pub title: &'static str,
    pub keywords: &'static str,
    pub shortcut_slot: Option<u8>,
    pub route: P,
    pub order: u16,
    pub toggleable: bool,
}

/// Collect feature-local pages, then validate the complete set before publishing it.
pub struct FeatureRegistry<R> {
    entries: Vec<NavEntry<R>>,
}

impl<R: Copy + Eq> FeatureRegistry<R> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn register<P: Copy>(&mut self, pages: &[NavEntry<P>], route: impl Fn(P) -> R) {
        self.entries.extend(pages.iter().map(|page| NavEntry {
            id: page.id,
            saved_id: page.saved_id,
            title: page.title,
            icon: page.icon,
            route: route(page.route),
            keywords: page.keywords,
            shortcut_slot: page.shortcut_slot,
            toggleable: page.toggleable,
            order: page.order,
        }));
    }

    pub fn finish(mut self) -> Result<Vec<NavEntry<R>>, String> {
        self.entries.sort_by_key(|entry| entry.order);
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.id.is_empty()
                || entry.saved_id.is_empty()
                || matches!(entry.shortcut_slot, Some(0 | 10..))
            {
                return Err(format!("invalid navigation entry {}", entry.id));
            }
            for prev in &self.entries[..index] {
                if entry.id == prev.id
                    || entry.saved_id == prev.saved_id
                    || entry.route == prev.route
                    || (entry.shortcut_slot.is_some() && entry.shortcut_slot == prev.shortcut_slot)
                {
                    return Err(format!(
                        "conflicting navigation entries {} and {}",
                        prev.id, entry.id
                    ));
                }
            }
        }
        Ok(self.entries)
    }
}

impl<R: Copy + Eq> Default for FeatureRegistry<R> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: NavEntry<u8> = NavEntry {
        id: "a",
        saved_id: "aa",
        icon: Icon::Box,
        title: "A",
        keywords: "",
        route: 1,
        order: 10,
        shortcut_slot: Some(1),
        toggleable: true,
    };
    const B: NavEntry<u8> = NavEntry {
        id: "b",
        saved_id: "bb",
        route: 2,
        order: 5,
        shortcut_slot: None,
        ..A
    };

    #[test]
    fn validates_across_features() {
        for bad in [
            NavEntry { id: A.id, ..B },
            NavEntry {
                saved_id: A.saved_id,
                ..B
            },
            NavEntry {
                route: A.route,
                ..B
            },
            NavEntry {
                shortcut_slot: Some(1),
                ..B
            },
            NavEntry {
                shortcut_slot: Some(10),
                ..B
            },
        ] {
            let mut registry = FeatureRegistry::new();
            registry.register(&[A], Some);
            registry.register(&[bad], Some);
            assert!(registry.finish().is_err());
        }
    }

    #[test]
    fn orders_and_maps_local_routes() {
        let mut registry = FeatureRegistry::new();
        registry.register(&[A], Some);
        registry.register(&[B], Some);
        let entries = registry.finish().unwrap();
        assert_eq!(entries[0].route, Some(2));
        assert_eq!(entries[1].route, Some(1));
    }
}
