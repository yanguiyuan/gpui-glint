//! Unified L1 Settings shell hosting feature modules via [`SettingsContributor`].

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, MouseButton,
    MouseMoveEvent, MouseUpEvent, Render, SharedString, Subscription, Window, div, prelude::*, px,
    rgb,
};
use gpui_glint::components::{
    Icon, ResizableDivider, SearchInput, SettingsContributor, SettingsGroupHeader,
    SettingsRegistry, SettingsSectionItem, ShellRenderer, TextEntry, WorkspaceSlots,
};
use std::collections::HashMap;
use std::rc::Rc;

const SIDEBAR_MIN_WIDTH: f32 = 220.;
const SIDEBAR_MAX_WIDTH: f32 = 380.;

pub(crate) struct SettingsWorkspace {
    shell: Option<ShellRenderer>,
    registry: SettingsRegistry,
    search: Entity<TextEntry>,
    selected_id: SharedString,
    active_owner_idx: Option<usize>,
    pending_select_notify: bool,
    sidebar_width: f32,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    _search_subscription: Subscription,
    contributor_subscriptions: Vec<(Option<String>, Vec<Subscription>)>,
}

impl SettingsWorkspace {
    pub fn new(shell: Option<ShellRenderer>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索设置或供应商…", ""));
        let search_sub = cx.observe(&search, |_, _, cx| cx.notify());
        Self {
            shell,
            registry: SettingsRegistry::new(),
            search,
            selected_id: SharedString::default(),
            active_owner_idx: None,
            pending_select_notify: false,
            sidebar_width: 280.,
            sidebar_resize: None,
            _search_subscription: search_sub,
            contributor_subscriptions: Vec::new(),
        }
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn register(
        &mut self,
        contributor: Box<dyn SettingsContributor>,
        cx: &mut Context<Self>,
    ) {
        self.register_inner(None, contributor, cx);
    }

    #[allow(dead_code)]
    pub fn register_for_owner(
        &mut self,
        owner_id: impl Into<String>,
        contributor: Box<dyn SettingsContributor>,
        cx: &mut Context<Self>,
    ) {
        self.register_inner(Some(owner_id.into()), contributor, cx);
    }

    #[allow(dead_code)]
    fn register_inner(
        &mut self,
        owner_id: Option<String>,
        contributor: Box<dyn SettingsContributor>,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let on_change: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let subs = contributor.observe(on_change, cx);
        self.contributor_subscriptions
            .push((owner_id.clone(), subs));
        if let Some(owner) = owner_id {
            self.registry.register_with_owner(owner, contributor);
        } else {
            self.registry.register(contributor);
        }
        if self.selected_id.is_empty() {
            if let Some((owner_idx, item)) = self.registry.all_items(cx).into_iter().next() {
                self.selected_id = item.id;
                self.active_owner_idx = Some(owner_idx);
                self.pending_select_notify = true;
            }
        }
        cx.notify();
    }

    /// Unregisters all settings contributors owned by `owner_id` (e.g. when a plugin or
    /// feature module is disabled) and drops all of their GPUI subscriptions.
    pub fn unregister_owner(&mut self, owner_id: &str, cx: &mut Context<Self>) -> usize {
        if let Some(active_idx) = self.active_owner_idx
            && self.registry.owner_of(active_idx) == Some(owner_id)
            && let Some(prev) = self.registry.contributors().get(active_idx)
        {
            prev.on_deselect(cx);
        }
        let removed = self.registry.unregister_owner(owner_id);
        self.contributor_subscriptions
            .retain(|(owner, _)| owner.as_deref() != Some(owner_id));
        if removed > 0 {
            if let Some(new_idx) = self.registry.find_owner_index(self.selected_id.as_ref(), cx) {
                self.active_owner_idx = Some(new_idx);
            } else if let Some((owner_idx, item)) = self.registry.all_items(cx).into_iter().next() {
                self.selected_id = item.id;
                self.active_owner_idx = Some(owner_idx);
                self.pending_select_notify = true;
            } else {
                self.selected_id = SharedString::default();
                self.active_owner_idx = None;
                self.pending_select_notify = false;
            }
            cx.notify();
        }
        removed
    }

    #[cfg(test)]
    pub fn subscription_count_for_owner(&self, owner_id: &str) -> usize {
        self.contributor_subscriptions
            .iter()
            .filter(|(owner, _)| owner.as_deref() == Some(owner_id))
            .map(|(_, subs)| subs.len())
            .sum()
    }

    pub fn select_section(
        &mut self,
        item_id: impl Into<SharedString>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let next_id: SharedString = item_id.into();
        let next_owner = self.registry.find_owner_index(next_id.as_ref(), cx);
        if self.active_owner_idx != next_owner
            && let Some(prev_idx) = self.active_owner_idx
            && let Some(prev) = self.registry.contributors().get(prev_idx)
        {
            prev.on_deselect(cx);
        }
        self.selected_id = next_id.clone();
        self.active_owner_idx = next_owner;
        if let (Some(window), Some(owner_idx)) = (window, next_owner)
            && let Some(owner) = self.registry.contributors().get(owner_idx)
        {
            owner.on_select(next_id.as_ref(), window, cx);
            self.pending_select_notify = false;
        } else {
            self.pending_select_notify = true;
        }
        cx.notify();
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.search.focus_handle(cx);
        window.focus(&focus, cx);
        if let Some(owner_idx) = self
            .active_owner_idx
            .or_else(|| self.registry.find_owner_index(self.selected_id.as_ref(), cx))
            && let Some(owner) = self.registry.contributors().get(owner_idx)
        {
            self.active_owner_idx = Some(owner_idx);
            owner.on_select(self.selected_id.as_ref(), window, cx);
            self.pending_select_notify = false;
        }
        cx.notify();
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        if let Some(owner_idx) = self.active_owner_idx
            && let Some(owner) = self.registry.contributors().get(owner_idx)
        {
            owner.on_deselect(cx);
        }
    }

    #[cfg(test)]
    pub fn selected_id(&self) -> &str {
        self.selected_id.as_ref()
    }

    fn matches_query(item: &SettingsSectionItem, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        item.title.to_lowercase().contains(query)
            || item.keywords.to_lowercase().contains(query)
            || item
                .subtitle
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(query))
            || item
                .group
                .as_ref()
                .is_some_and(|g| g.to_lowercase().contains(query))
    }

    fn render_item_row(
        &self,
        contributor_idx: usize,
        item: &SettingsSectionItem,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let row_group: SharedString = format!("settings-row-{}", item.id).into();
        let trailing = self
            .registry
            .contributors()
            .get(contributor_idx)
            .and_then(|c| c.render_item_trailing(item.id.as_ref(), row_group.clone(), window, cx));
        let item_id = item.id.clone();
        let selector = item.debug_selector.clone();
        let has_subtitle = item.subtitle.is_some();

        let mut row = div()
            .id(SharedString::from(format!("settings-item-{}", item.id)))
            .group(row_group)
            .px_3()
            .when(has_subtitle, |el| el.py_3())
            .when(!has_subtitle, |el| el.h(px(38.)).flex().flex_col().justify_center())
            .mb_1()
            .rounded(px(9.))
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(rgb(p.surface_subtle))
                    .font_weight(FontWeight::MEDIUM)
            })
            .hover(|s| s.bg(rgb(p.surface_subtle)))
            .when_some(selector, |el, sel| {
                let s = sel.clone();
                el.debug_selector(move || s.to_string())
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(item.icon.render(17.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(item.title.clone()),
                    )
                    .when(item.active_badge, |el| {
                        el.child(Icon::CheckCircle.render(13.).text_color(rgb(p.accent)))
                    })
                    .when_some(trailing, |el, trail| el.child(trail)),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_section(item_id.clone(), Some(window), cx);
            }));

        if let Some(subtitle) = &item.subtitle {
            row = row.child(
                div()
                    .pl(px(29.))
                    .pt_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(subtitle.clone()),
            );
        }

        row.into_any_element()
    }

    fn render_sidebar(
        &self,
        all_items: &[(usize, SettingsSectionItem)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let query = self.search.read(cx).value().trim().to_lowercase();

        let mut headers_map: HashMap<SharedString, SettingsGroupHeader> = HashMap::new();
        for contributor in self.registry.contributors() {
            for header in contributor.group_headers(window, cx) {
                headers_map.insert(header.group.clone(), header);
            }
        }

        let mut navigation = div()
            .id("settings-navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .pb_4();

        let mut ungrouped_rows = Vec::new();
        let mut group_order: Vec<SharedString> = Vec::new();
        let mut group_rows: HashMap<SharedString, Vec<(usize, SettingsSectionItem)>> =
            HashMap::new();

        for (contributor_idx, item) in all_items {
            if let Some(group) = &item.group {
                if !group_rows.contains_key(group) {
                    group_order.push(group.clone());
                }
                if Self::matches_query(item, &query) {
                    group_rows
                        .entry(group.clone())
                        .or_default()
                        .push((*contributor_idx, item.clone()));
                }
            } else if Self::matches_query(item, &query) {
                ungrouped_rows.push((*contributor_idx, item.clone()));
            }
        }

        for (contributor_idx, item) in ungrouped_rows {
            let selected = self.selected_id == item.id;
            navigation = navigation.child(self.render_item_row(
                contributor_idx,
                &item,
                selected,
                window,
                cx,
            ));
        }

        // Ensure groups that have a header (e.g. "供应商" with "+") remain visible even if empty.
        for header in headers_map.values() {
            if !group_order.iter().any(|g| g == &header.group) {
                group_order.push(header.group.clone());
            }
        }

        for group in group_order {
            let rows = group_rows.remove(&group).unwrap_or_default();
            let header = headers_map.remove(&group);
            if rows.is_empty() && header.as_ref().and_then(|h| h.trailing.as_ref()).is_none() {
                continue;
            }
            let trailing = header.and_then(|h| h.trailing);
            navigation = navigation.child(
                div()
                    .px_3()
                    .pt_5()
                    .pb_2()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(group.clone()),
                    )
                    .when_some(trailing, |el, trail| el.child(trail)),
            );
            for (contributor_idx, item) in rows {
                let selected = self.selected_id == item.id;
                navigation = navigation.child(self.render_item_row(
                    contributor_idx,
                    &item,
                    selected,
                    window,
                    cx,
                ));
            }
        }

        let islands = theme.uses_floating_islands();
        div()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(p.panel)))
            .child(
                div()
                    .px_5()
                    .pt_5()
                    .pb_4()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("设置"),
            )
            .child(
                div().px_3().pb_4().child(
                    SearchInput::new("搜索设置或供应商…")
                        .control(self.search.clone())
                        .theme(theme)
                        .render()
                        .w_full(),
                ),
            )
            .child(navigation)
    }
}

impl Render for SettingsWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();

        // Poll contributors for pending dynamic selection (e.g. newly added provider).
        let mut pending: Option<(usize, SharedString)> = None;
        for (idx, contributor) in self.registry.contributors().iter().enumerate() {
            if let Some(target_id) = contributor.take_pending_selection(cx) {
                pending = Some((idx, target_id));
                break;
            }
        }
        if let Some((next_owner, next_id)) = pending {
            if self.active_owner_idx != Some(next_owner)
                && let Some(prev_idx) = self.active_owner_idx
                && let Some(prev) = self.registry.contributors().get(prev_idx)
            {
                prev.on_deselect(cx);
            }
            self.active_owner_idx = Some(next_owner);
            self.selected_id = next_id;
            self.pending_select_notify = false;
        }

        let all_items = self.registry.all_items(cx);
        let active_entry = all_items
            .iter()
            .find(|(_, item)| item.id == self.selected_id)
            .cloned()
            .or_else(|| all_items.first().cloned());

        if let Some((owner_idx, ref item)) = active_entry {
            let changed = self.selected_id != item.id || self.active_owner_idx != Some(owner_idx);
            if changed {
                if self.active_owner_idx != Some(owner_idx)
                    && let Some(prev_idx) = self.active_owner_idx
                    && let Some(prev) = self.registry.contributors().get(prev_idx)
                {
                    prev.on_deselect(cx);
                }
                self.selected_id = item.id.clone();
                self.active_owner_idx = Some(owner_idx);
                self.pending_select_notify = true;
            }
        }

        if self.pending_select_notify {
            self.pending_select_notify = false;
            let weak = cx.entity().downgrade();
            let target_id = self.selected_id.clone();
            let target_owner = self.active_owner_idx;
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.selected_id == target_id
                        && this.active_owner_idx == target_owner
                        && let Some(owner_idx) = target_owner
                        && let Some(owner) = this.registry.contributors().get(owner_idx)
                    {
                        owner.on_select(target_id.as_ref(), window, cx);
                    }
                });
            });
        }

        let active_title = active_entry
            .as_ref()
            .map(|(_, item)| item.title.to_string())
            .unwrap_or_else(|| "设置".to_owned());

        let page_content = active_entry
            .as_ref()
            .and_then(|(owner_idx, item)| {
                self.registry
                    .contributors()
                    .get(*owner_idx)
                    .and_then(|c| c.render_page(item.id.as_ref(), window, cx))
            })
            .unwrap_or_else(|| {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(p.text_muted))
                    .child("请选择左侧设置项")
                    .into_any_element()
            });

        let sidebar = self.render_sidebar(&all_items, window, cx);
        let resize_handle = ResizableDivider::horizontal("settings-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }));

        let topbar = div()
            .w_full()
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(p.text_muted))
            .child(
                div()
                    .text_color(rgb(p.text))
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("设置 · {active_title}")),
            )
            .into_any_element();

        let islands = theme.uses_floating_islands();
        let content = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .when(!islands, |el| el.bg(rgb(p.surface)))
            .child(page_content);

        let shell_view = if let Some(shell) = &self.shell {
            shell(WorkspaceSlots {
                topbar,
                sidebar: sidebar.into_any_element(),
                content: content.into_any_element(),
                status_bar: None,
                sidebar_width: self.sidebar_width,
                sidebar_visible: true,
                sidebar_resize_handle: Some(resize_handle.into_any_element()),
                content_manages_islands: false,
                theme,
            })
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .child(
                    div()
                        .w_full()
                        .h(px(42.))
                        .flex_shrink_0()
                        .bg(rgb(p.canvas))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(topbar),
                )
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .min_h_0()
                        .min_w_0()
                        .child(sidebar)
                        .child(resize_handle)
                        .child(content),
                )
                .into_any_element()
        };

        let overlays: Vec<AnyElement> = self
            .registry
            .contributors()
            .iter()
            .filter_map(|c| c.render_overlay(window, cx))
            .collect();

        div()
            .relative()
            .size_full()
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta = f32::from(event.position.x - start_x);
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.sidebar_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(shell_view)
            .children(overlays)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockDynamicContributor {
        items: Rc<RefCell<Vec<SettingsSectionItem>>>,
        pending: Rc<RefCell<Option<SharedString>>>,
        events: Rc<RefCell<Vec<String>>>,
    }

    impl SettingsContributor for MockDynamicContributor {
        fn contributor_id(&self) -> &'static str {
            "mock"
        }

        fn items(&self, _cx: &App) -> Vec<SettingsSectionItem> {
            self.items.borrow().clone()
        }

        fn on_select(&self, item_id: &str, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push(format!("select:{item_id}"));
        }

        fn on_deselect(&self, _cx: &mut App) {
            self.events.borrow_mut().push("deselect".to_owned());
        }

        fn take_pending_selection(&self, _cx: &mut App) -> Option<SharedString> {
            self.pending.borrow_mut().take()
        }

        fn render_page(
            &self,
            item_id: &str,
            _window: &mut Window,
            _cx: &mut App,
        ) -> Option<AnyElement> {
            let label = format!("page:{item_id}");
            let sel = format!("mock-page-{item_id}");
            Some(
                div()
                    .debug_selector(move || sel.clone())
                    .child(label)
                    .into_any_element(),
            )
        }
    }

    #[cfg(feature = "review")]
    #[gpui::test]
    fn settings_workspace_routes_contributors_filters_and_handles_pending_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_root = std::env::temp_dir().join(format!("glint-wb-settings-test-{nanos}"));
        std::fs::create_dir_all(&temp_root).unwrap();
        let store = glint_review::rule_store::RuleStore::new(temp_root.clone());
        let events: Rc<RefCell<Vec<String>>> = Default::default();
        let pending: Rc<RefCell<Option<SharedString>>> = Default::default();
        let mock_items: Rc<RefCell<Vec<SettingsSectionItem>>> = Rc::new(RefCell::new(vec![
            SettingsSectionItem::new("mock.general", "常规", Icon::Settings)
                .order(10)
                .debug_selector("settings-section-mock-general"),
            SettingsSectionItem::new("mock.dyn1", "动态一", Icon::Globe)
                .group("动态组")
                .order(200)
                .debug_selector("settings-section-mock-dyn1"),
        ]));

        let events_for_mock = events.clone();
        let pending_for_mock = pending.clone();
        let items_for_mock = mock_items.clone();

        let (ws, window) = cx.add_window_view(|_, cx| {
            let review_view = cx.new(|cx| glint_review::ReviewSettingsView::new(store, cx));
            let mut ws = SettingsWorkspace::new(None, cx);
            ws.register(
                Box::new(MockDynamicContributor {
                    items: items_for_mock,
                    pending: pending_for_mock,
                    events: events_for_mock,
                }),
                cx,
            );
            ws.register(
                Box::new(glint_review::ReviewSettingsContributor::new(
                    review_view,
                    None,
                )),
                cx,
            );
            ws
        });
        window.simulate_resize(gpui::size(px(1280.), px(900.)));
        window.run_until_parked();

        ws.read_with(window, |w, _| {
            assert_eq!(w.selected_id(), "mock.general");
        });
        assert!(window.debug_bounds("mock-page-mock.general").is_some());

        // Click Review contributor item -> triggers deselect on mock, renders ReviewSettingsView
        let review_row = window.debug_bounds("settings-section-review-ai").unwrap();
        window.simulate_click(review_row.center(), gpui::Modifiers::default());
        window.run_until_parked();

        ws.read_with(window, |w, _| {
            assert_eq!(w.selected_id(), glint_review::REVIEW_SETTINGS_ITEM_ID);
        });
        assert!(window.debug_bounds("review-ai-model-select").is_some());
        assert!(events.borrow().iter().any(|e| e == "deselect"));

        // Filter sidebar by keyword "thinking" -> keeps Review, hides mock.general
        ws.update(window, |w, cx| {
            w.search.update(cx, |s, cx| s.set_value("thinking", cx));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("settings-section-review-ai").is_some());
        assert!(window.debug_bounds("settings-section-mock-general").is_none());

        // Pending dynamic selection switches active item automatically
        ws.update(window, |w, cx| {
            w.search.update(cx, |s, cx| s.set_value("", cx));
            mock_items.borrow_mut().push(
                SettingsSectionItem::new("mock.dyn2", "动态二", Icon::Globe)
                    .group("动态组")
                    .order(201),
            );
            *pending.borrow_mut() = Some("mock.dyn2".into());
            cx.notify();
        });
        window.run_until_parked();

        ws.read_with(window, |w, _| {
            assert_eq!(w.selected_id(), "mock.dyn2");
        });
        assert!(window.debug_bounds("mock-page-mock.dyn2").is_some());
        let _ = std::fs::remove_dir_all(&temp_root);
    }

    #[cfg(feature = "review")]
    struct HostHarness {
        settings: Entity<SettingsWorkspace>,
        sync_count: usize,
    }

    #[cfg(feature = "review")]
    impl Render for HostHarness {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl IntoElement {
            self.settings.clone()
        }
    }

    #[cfg(feature = "review")]
    #[gpui::test]
    fn reentrant_host_activate_on_review_section_does_not_panic(
        cx: &mut gpui::TestAppContext,
    ) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_root = std::env::temp_dir().join(format!("glint-wb-settings-reentrant-{nanos}"));
        std::fs::create_dir_all(&temp_root).unwrap();
        let store = glint_review::rule_store::RuleStore::new(temp_root.clone());

        let (host, window) = cx.add_window_view(|_, cx| {
            let weak_host: gpui::WeakEntity<HostHarness> = cx.entity().downgrade();
            let review_view = cx.new(|cx| glint_review::ReviewSettingsView::new(store, cx));
            let on_before_open: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let weak_host = weak_host.clone();
                cx.defer(move |cx| {
                    let _ = weak_host.update(cx, |this, cx| {
                        this.sync_count += 1;
                        cx.notify();
                    });
                });
            });
            let settings = cx.new(|cx| {
                let mut ws = SettingsWorkspace::new(None, cx);
                ws.register(
                    Box::new(glint_review::ReviewSettingsContributor::new(
                        review_view,
                        Some(on_before_open),
                    )),
                    cx,
                );
                ws
            });
            HostHarness {
                settings,
                sync_count: 0,
            }
        });
        window.simulate_resize(gpui::size(px(1280.), px(900.)));
        window.run_until_parked();

        // Activate Settings while the host harness itself is mutably leased.
        host.update_in(window, |this, window, cx| {
            this.settings.update(cx, |ws, cx| {
                ws.select_section(glint_review::REVIEW_SETTINGS_ITEM_ID, None, cx);
            });
            this.settings.update(cx, |ws, cx| {
                ws.activate(window, cx);
            });
        });
        window.run_until_parked();

        host.read_with(window, |this, cx| {
            assert_eq!(
                this.settings.read(cx).selected_id(),
                glint_review::REVIEW_SETTINGS_ITEM_ID
            );
            assert!(
                this.sync_count >= 1,
                "expected deferred host sync callback to run"
            );
        });
        let _ = std::fs::remove_dir_all(&temp_root);
    }

    #[gpui::test]
    fn disabling_extension_removes_settings_contributor_and_cleans_up_subscriptions(
        cx: &mut gpui::TestAppContext,
    ) {
        struct ObservedExtensionContributor {
            state: Entity<usize>,
            section_id: SharedString,
            events: Rc<RefCell<Vec<String>>>,
        }

        impl SettingsContributor for ObservedExtensionContributor {
            fn contributor_id(&self) -> &'static str {
                "plugin.demo"
            }

            fn items(&self, _cx: &App) -> Vec<SettingsSectionItem> {
                vec![
                    SettingsSectionItem::new(self.section_id.clone(), "扩展设置", Icon::Puzzle)
                        .order(10),
                ]
            }

            fn render_page(
                &self,
                item_id: &str,
                _window: &mut Window,
                _cx: &mut App,
            ) -> Option<AnyElement> {
                if item_id == self.section_id.as_ref() {
                    Some(div().child("extension-page").into_any_element())
                } else {
                    None
                }
            }

            fn on_deselect(&self, _cx: &mut App) {
                self.events.borrow_mut().push("ext-deselect".into());
            }

            fn observe(
                &self,
                on_change: Rc<dyn Fn(&mut App)>,
                cx: &mut App,
            ) -> Vec<Subscription> {
                let events = self.events.clone();
                vec![cx.observe(&self.state, move |_, cx| {
                    events.borrow_mut().push("ext-observed".into());
                    on_change(cx);
                })]
            }
        }

        let events = Rc::new(RefCell::new(Vec::<String>::new()));
        let ext_state = cx.new(|_| 0usize);
        let fallback_items = Rc::new(RefCell::new(vec![
            SettingsSectionItem::new("core.general", "通用", Icon::Settings).order(50),
        ]));

        let ext_events = events.clone();
        let ext_state_clone = ext_state.clone();
        let (ws, window) = cx.add_window_view(|_, cx| {
            let mut ws = SettingsWorkspace::new(None, cx);
            ws.register_for_owner(
                "plugin.demo",
                Box::new(ObservedExtensionContributor {
                    state: ext_state_clone,
                    section_id: "plugin.demo.settings".into(),
                    events: ext_events,
                }),
                cx,
            );
            ws.register_for_owner(
                "glint.core",
                Box::new(MockDynamicContributor {
                    items: fallback_items,
                    pending: Rc::new(RefCell::new(None)),
                    events: Rc::new(RefCell::new(Vec::new())),
                }),
                cx,
            );
            ws
        });
        window.run_until_parked();

        ws.read_with(window, |w, _| {
            assert_eq!(w.selected_id(), "plugin.demo.settings");
            assert_eq!(w.subscription_count_for_owner("plugin.demo"), 1);
        });

        // Mutating extension state notifies while enabled.
        ext_state.update(window, |v, cx| {
            *v += 1;
            cx.notify();
        });
        window.run_until_parked();
        assert_eq!(
            events.borrow().iter().filter(|e| *e == "ext-observed").count(),
            1
        );

        // Disable extension -> unregisters contributor, drops subscriptions, falls back to core.
        ws.update(window, |w, cx| {
            assert_eq!(w.unregister_owner("plugin.demo", cx), 1);
        });
        window.run_until_parked();

        ws.read_with(window, |w, _| {
            assert_eq!(w.selected_id(), "core.general");
            assert_eq!(w.subscription_count_for_owner("plugin.demo"), 0);
        });
        assert!(events.borrow().iter().any(|e| e == "ext-deselect"));

        // Further extension state mutations must not trigger cleaned-up observers.
        ext_state.update(window, |v, cx| {
            *v += 1;
            cx.notify();
        });
        window.run_until_parked();
        assert_eq!(
            events.borrow().iter().filter(|e| *e == "ext-observed").count(),
            1
        );
    }
}
