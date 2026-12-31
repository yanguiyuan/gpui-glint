//! Shared contracts for built-in Glint features.
pub mod command;
pub mod diff_hunk;
pub mod dock;
pub mod item;
pub mod panes;
pub mod resource;
pub mod snapshot;
pub mod vault;
mod vault_ui;
pub mod workspace;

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

/// A statically linked feature. The composition root supplies its mount adapter,
/// so the registry has no dependency on a specific GPUI host or business crate.
#[derive(Clone, Copy, Debug)]
pub struct FeatureDescriptor<R, M> {
    pub id: &'static str,
    pub home: R,
    pub split_fallback: R,
    pub window_title: Option<&'static str>,
    pub register: fn(&mut FeatureRegistry<R>),
    pub mount: M,
}

/// Validate a complete edition before creating views. A feature must own all
/// its routes and must be able to split with a different, installed feature.
pub fn collect_navigation<R: Copy + Eq, M, K: Eq>(
    modules: &[FeatureDescriptor<R, M>],
    owner: impl Fn(R) -> K,
) -> Result<Vec<NavEntry<R>>, String> {
    let mut registry = FeatureRegistry::new();
    for (index, feature) in modules.iter().enumerate() {
        if feature.id.trim().is_empty() {
            return Err("empty feature id".into());
        }
        if let Some(other) = modules[..index]
            .iter()
            .find(|other| other.id == feature.id || owner(other.home) == owner(feature.home))
        {
            return Err(format!(
                "conflicting features {} and {}",
                other.id, feature.id
            ));
        }
        let first = registry.entries.len();
        (feature.register)(&mut registry);
        let pages = &registry.entries[first..];
        if !pages.iter().any(|page| page.route == feature.home) {
            return Err(format!("missing home page for {}", feature.id));
        }
        if let Some(page) = pages
            .iter()
            .find(|page| owner(page.route) != owner(feature.home))
        {
            return Err(format!(
                "{} cannot register foreign page {}",
                feature.id, page.id
            ));
        }
    }
    let pages = registry.finish()?;
    for feature in modules {
        if owner(feature.split_fallback) == owner(feature.home)
            || !pages
                .iter()
                .any(|page| page.route == feature.split_fallback)
        {
            return Err(format!("invalid split fallback for {}", feature.id));
        }
    }
    Ok(pages)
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
    fn edition_validation_checks_ownership_and_dependencies_without_mounting() {
        let first = FeatureDescriptor {
            id: "first",
            home: 1,
            split_fallback: 2,
            window_title: None,
            register: |r| r.register(&[A], std::convert::identity),
            mount: (),
        };
        let second = FeatureDescriptor {
            id: "second",
            home: 2,
            split_fallback: 1,
            register: |r| r.register(&[B], std::convert::identity),
            ..first
        };
        let collect = |features: &[_]| collect_navigation(features, std::convert::identity);
        assert!(collect(&[]).unwrap().is_empty());
        assert_eq!(collect(&[first, second]).unwrap().len(), 2);
        assert!(collect(&[first]).unwrap_err().contains("fallback"));
        assert!(
            collect(&[first, first])
                .unwrap_err()
                .contains("conflicting")
        );
        let missing = FeatureDescriptor {
            register: |_| {},
            ..first
        };
        assert!(collect(&[missing, second]).unwrap_err().contains("home"));
        let foreign = FeatureDescriptor {
            register: |r| r.register(&[A, B], std::convert::identity),
            ..first
        };
        assert!(collect(&[foreign, second]).unwrap_err().contains("foreign"));
    }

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
