//! Generic, business-agnostic trait-based Settings registry and layout helpers (L4).

use crate::components::Icon;
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, App, Div, IntoElement, SharedString, Subscription, Window, div, prelude::*, px,
    rgb,
};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Declarative metadata for a single navigation entry inside a host Settings shell.
#[derive(Clone, Debug)]
pub struct SettingsSectionItem {
    pub id: SharedString,
    /// `None` places the item in the primary top list; `Some(name)` groups it under `name`.
    pub group: Option<SharedString>,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub icon: Icon,
    pub keywords: SharedString,
    pub order: i32,
    pub active_badge: bool,
    pub debug_selector: Option<SharedString>,
}

impl SettingsSectionItem {
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        icon: Icon,
    ) -> Self {
        Self {
            id: id.into(),
            group: None,
            title: title.into(),
            subtitle: None,
            icon,
            keywords: SharedString::default(),
            order: 0,
            active_badge: false,
            debug_selector: None,
        }
    }

    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_badge(mut self, active: bool) -> Self {
        self.active_badge = active;
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }
}

/// Optional header metadata (e.g. a "+" menu button) for a named Settings sidebar group.
pub struct SettingsGroupHeader {
    pub group: SharedString,
    pub order: i32,
    pub trailing: Option<AnyElement>,
}

impl SettingsGroupHeader {
    pub fn new(group: impl Into<SharedString>, order: i32) -> Self {
        Self {
            group: group.into(),
            order,
            trailing: None,
        }
    }

    pub fn trailing(mut self, trailing: AnyElement) -> Self {
        self.trailing = Some(trailing);
        self
    }
}

/// Implemented by feature modules (L2) to plug their own settings sections into a host Settings shell (L1).
pub trait SettingsContributor: 'static {
    fn contributor_id(&self) -> &'static str;

    fn items(&self, cx: &App) -> Vec<SettingsSectionItem>;

    fn group_headers(&self, _window: &mut Window, _cx: &mut App) -> Vec<SettingsGroupHeader> {
        Vec::new()
    }

    fn render_item_trailing(
        &self,
        _item_id: &str,
        _row_group: SharedString,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    fn on_select(&self, _item_id: &str, _window: &mut Window, _cx: &mut App) {}

    fn on_deselect(&self, _cx: &mut App) {}

    fn take_pending_selection(&self, _cx: &mut App) -> Option<SharedString> {
        None
    }

    fn render_page(
        &self,
        item_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement>;

    fn render_overlay(&self, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        None
    }

    fn observe(&self, _on_change: Rc<dyn Fn(&mut App)>, _cx: &mut App) -> Vec<Subscription> {
        Vec::new()
    }
}

/// Ordered registry collecting [`SettingsContributor`] instances for a host Settings shell.
#[derive(Default)]
pub struct SettingsRegistry {
    contributors: Vec<Box<dyn SettingsContributor>>,
    owners: Vec<Option<String>>,
}

impl SettingsRegistry {
    pub fn new() -> Self {
        Self {
            contributors: Vec::new(),
            owners: Vec::new(),
        }
    }

    pub fn register(&mut self, contributor: Box<dyn SettingsContributor>) {
        self.contributors.push(contributor);
        self.owners.push(None);
    }

    pub fn register_with_owner(
        &mut self,
        owner_id: impl Into<String>,
        contributor: Box<dyn SettingsContributor>,
    ) {
        self.contributors.push(contributor);
        self.owners.push(Some(owner_id.into()));
    }

    /// Removes all contributors registered under `owner_id`, returning how many were removed.
    pub fn unregister_owner(&mut self, owner_id: &str) -> usize {
        let mut removed = 0;
        let mut idx = 0;
        while idx < self.owners.len() {
            if self.owners[idx].as_deref() == Some(owner_id) {
                self.owners.remove(idx);
                self.contributors.remove(idx);
                removed += 1;
            } else {
                idx += 1;
            }
        }
        removed
    }

    pub fn owner_of(&self, index: usize) -> Option<&str> {
        self.owners.get(index).and_then(|o| o.as_deref())
    }

    pub fn contributors(&self) -> &[Box<dyn SettingsContributor>] {
        &self.contributors
    }

    /// Returns `(contributor_index, item)` sorted with ungrouped items first (by `(order, flat_idx)`),
    /// followed by named groups in ascending minimum `order`, each sorted internally by `(order, flat_idx)`.
    pub fn all_items(&self, cx: &App) -> Vec<(usize, SettingsSectionItem)> {
        let mut ungrouped: Vec<(i32, usize, usize, SettingsSectionItem)> = Vec::new();
        let mut grouped: BTreeMap<SharedString, (i32, Vec<(i32, usize, usize, SettingsSectionItem)>)> =
            BTreeMap::new();
        let mut flat_idx = 0usize;

        for (contributor_idx, contributor) in self.contributors.iter().enumerate() {
            for item in contributor.items(cx) {
                let order = item.order;
                if let Some(group) = item.group.clone() {
                    let entry = grouped
                        .entry(group)
                        .or_insert_with(|| (order, Vec::new()));
                    if order < entry.0 {
                        entry.0 = order;
                    }
                    entry.1.push((order, flat_idx, contributor_idx, item));
                } else {
                    ungrouped.push((order, flat_idx, contributor_idx, item));
                }
                flat_idx += 1;
            }
        }

        ungrouped.sort_by_key(|(order, idx, _, _)| (*order, *idx));

        let mut groups: Vec<(i32, usize, SharedString, Vec<(i32, usize, usize, SettingsSectionItem)>)> =
            grouped
                .into_iter()
                .map(|(name, (min_order, mut items))| {
                    items.sort_by_key(|(order, idx, _, _)| (*order, *idx));
                    let first_idx = items.first().map(|(_, idx, _, _)| *idx).unwrap_or(usize::MAX);
                    (min_order, first_idx, name, items)
                })
                .collect();
        groups.sort_by_key(|(min_order, first_idx, _, _)| (*min_order, *first_idx));

        let mut out = Vec::with_capacity(flat_idx);
        for (_, _, contributor_idx, item) in ungrouped {
            out.push((contributor_idx, item));
        }
        for (_, _, _, items) in groups {
            for (_, _, contributor_idx, item) in items {
                out.push((contributor_idx, item));
            }
        }
        out
    }

    pub fn find_owner_index(&self, item_id: &str, cx: &App) -> Option<usize> {
        self.contributors
            .iter()
            .position(|c| c.items(cx).iter().any(|item| item.id.as_ref() == item_id))
    }
}

/// Shared scrollable page container for Settings content views.
pub fn settings_page_container(content: impl IntoElement) -> Div {
    div().size_full().child(
        div()
            .id("settings-content")
            .size_full()
            .overflow_y_scroll()
            .px(px(48.))
            .pt(px(48.))
            .pb(px(56.))
            .child(div().w_full().max_w(px(900.)).mx_auto().child(content)),
    )
}

/// Shared bordered card surface used inside Settings content views.
pub fn settings_card(theme: ThemePreset) -> Div {
    div()
        .w_full()
        .px_5()
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(theme.palette().border))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StaticContributor {
        id: &'static str,
        entries: Vec<SettingsSectionItem>,
    }

    impl SettingsContributor for StaticContributor {
        fn contributor_id(&self) -> &'static str {
            self.id
        }

        fn items(&self, _cx: &App) -> Vec<SettingsSectionItem> {
            self.entries.clone()
        }

        fn render_page(
            &self,
            _item_id: &str,
            _window: &mut Window,
            _cx: &mut App,
        ) -> Option<AnyElement> {
            None
        }
    }

    #[gpui::test]
    fn registry_sorts_ungrouped_before_groups_and_resolves_owners(
        cx: &mut gpui::TestAppContext,
    ) {
        let mut registry = SettingsRegistry::new();
        registry.register(Box::new(StaticContributor {
            id: "alpha",
            entries: vec![
                SettingsSectionItem::new("alpha.last", "Last", Icon::Settings).order(100),
                SettingsSectionItem::new("alpha.group_b", "GB", Icon::Globe)
                    .group("GroupB")
                    .order(300),
                SettingsSectionItem::new("alpha.first", "First", Icon::Settings).order(10),
            ],
        }));
        registry.register(Box::new(StaticContributor {
            id: "beta",
            entries: vec![
                SettingsSectionItem::new("beta.mid", "Mid", Icon::Shield).order(50),
                SettingsSectionItem::new("beta.group_a", "GA", Icon::Key)
                    .group("GroupA")
                    .order(200),
                SettingsSectionItem::new("beta.group_b_first", "GB1", Icon::Globe)
                    .group("GroupB")
                    .order(250),
            ],
        }));

        cx.read(|cx| {
            let items = registry.all_items(cx);
            let ordered: Vec<&str> = items.iter().map(|(_, item)| item.id.as_ref()).collect();
            assert_eq!(
                ordered,
                vec![
                    "alpha.first",
                    "beta.mid",
                    "alpha.last",
                    "beta.group_a",
                    "beta.group_b_first",
                    "alpha.group_b",
                ]
            );
            assert_eq!(registry.find_owner_index("alpha.first", cx), Some(0));
            assert_eq!(registry.find_owner_index("beta.mid", cx), Some(1));
            assert_eq!(registry.find_owner_index("missing", cx), None);
        });
    }
}
