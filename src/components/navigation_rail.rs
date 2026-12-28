//! Compact application navigation with primary entries and pinned footer actions.
use super::{Icon, IconButton, Tooltip};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    Styled, Window, div, prelude::*, px, rgb, rgba,
};
use std::rc::Rc;

#[derive(Clone)]
pub struct NavigationItem {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Icon,
    pub active: bool,
    pub status_dot: Option<u32>,
}
impl NavigationItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, icon: Icon) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            active: false,
            status_dot: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn status_dot(mut self, color: Option<u32>) -> Self {
        self.status_dot = color;
        self
    }
}
/// A visual group. Empty groups create neither a gap nor a divider.
#[derive(Clone)]
pub struct NavigationGroup {
    pub id: SharedString,
    pub items: Vec<NavigationItem>,
}
impl NavigationGroup {
    pub fn new(
        id: impl Into<SharedString>,
        items: impl IntoIterator<Item = NavigationItem>,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().collect(),
        }
    }
}
type SelectHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type SecondaryClickHandler =
    Rc<dyn Fn(&SharedString, gpui::Point<gpui::Pixels>, &mut Window, &mut App)>;
pub struct NavigationRail {
    groups: Vec<NavigationGroup>,
    footer: NavigationGroup,
    selected: Option<SharedString>,
    theme: ThemePreset,
    compact: bool,
    scroll_handle: Option<ScrollHandle>,
    on_select: Option<SelectHandler>,
    on_alt_select: Option<SelectHandler>,
    on_secondary_click: Option<SecondaryClickHandler>,
}
impl NavigationRail {
    pub fn new(items: impl IntoIterator<Item = NavigationItem>) -> Self {
        Self {
            groups: vec![NavigationGroup::new("navigation-main", items)],
            footer: NavigationGroup::new("navigation-footer", []),
            selected: None,
            theme: ThemePreset::default(),
            compact: false,
            scroll_handle: None,
            on_select: None,
            on_alt_select: None,
            on_secondary_click: None,
        }
    }
    pub fn footer(mut self, items: impl IntoIterator<Item = NavigationItem>) -> Self {
        self.footer = NavigationGroup::new("navigation-footer", items);
        self
    }
    pub fn groups(mut self, groups: impl IntoIterator<Item = NavigationGroup>) -> Self {
        self.groups = groups.into_iter().collect();
        self
    }
    pub fn footer_group(mut self, group: NavigationGroup) -> Self {
        self.footer = group;
        self
    }
    pub fn selected(mut self, id: impl Into<SharedString>) -> Self {
        self.selected = Some(id.into());
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }
    pub fn on_select(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
    pub fn on_alt_select(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_alt_select = Some(Rc::new(handler));
        self
    }
    pub fn on_secondary_click(
        mut self,
        handler: impl Fn(&SharedString, gpui::Point<gpui::Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_secondary_click = Some(Rc::new(handler));
        self
    }
    pub fn render(self, cx: &mut Context<impl Render>) -> AnyElement {
        let gap = if self.compact { px(2.) } else { px(3.) };
        let rail_py = if self.compact { px(6.) } else { px(8.) };
        let mut upper = div()
            .id("nav-rail-groups")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(gap);
        if let Some(handle) = &self.scroll_handle {
            upper = upper
                .track_scroll(handle)
                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()));
        }
        let mut first = true;
        for group in self.groups.iter().filter(|group| !group.items.is_empty()) {
            if !first {
                upper = upper.child(self.separator(&group.id));
            }
            first = false;
            for item in &group.items {
                upper = upper.child(self.button(item, cx));
            }
        }
        let mut upper_container = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(upper);
        if let Some(handle) = &self.scroll_handle {
            let max_y = f32::from(handle.max_offset().y).max(0.0);
            let offset_y = f32::from(handle.offset().y);
            let can_scroll_up = max_y > 1.0 && offset_y < -1.0;
            let can_scroll_down = max_y > 1.0 && offset_y > -(max_y - 1.0);
            let palette = self.theme.palette();
            let indicator_bg = if self.theme.is_dark() {
                rgba((palette.canvas << 8) | 0xe6)
            } else {
                rgba((palette.canvas << 8) | 0xec)
            };
            if can_scroll_up {
                let scroll = handle.clone();
                upper_container = upper_container.child(
                    div()
                        .id("nav-rail-scroll-up")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(indicator_bg)
                        .text_color(rgb(palette.text_muted))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(palette.text)))
                        .child(Icon::ChevronUp.render(10.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let max_y = f32::from(scroll.max_offset().y).max(0.0);
                            let mut offset = scroll.offset();
                            offset.y = px((f32::from(offset.y) + 96.0).clamp(-max_y, 0.0));
                            scroll.set_offset(offset);
                            cx.notify();
                        })),
                );
            }
            if can_scroll_down {
                let scroll = handle.clone();
                upper_container = upper_container.child(
                    div()
                        .id("nav-rail-scroll-down")
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(indicator_bg)
                        .text_color(rgb(palette.text_muted))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(palette.text)))
                        .child(Icon::ChevronDown.render(10.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let max_y = f32::from(scroll.max_offset().y).max(0.0);
                            let mut offset = scroll.offset();
                            offset.y = px((f32::from(offset.y) - 96.0).clamp(-max_y, 0.0));
                            scroll.set_offset(offset);
                            cx.notify();
                        })),
                );
            }
        }
        let mut rail = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(gap)
            .py(rail_py)
            .child(upper_container);
        if !self.footer.items.is_empty() {
            rail = rail.child(self.separator(&self.footer.id));
            for item in &self.footer.items {
                rail = rail.child(self.button(item, cx));
            }
        }
        rail.into_any_element()
    }
    fn separator(&self, group: &SharedString) -> AnyElement {
        let id = format!("{group}-divider");
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .w(px(20.))
            .when(self.compact, |el| el.my(px(4.)))
            .when(!self.compact, |el| el.my(px(5.)))
            .h(px(1.))
            .flex_shrink_0()
            .bg(if self.theme.is_liquid_glass() {
                gpui::rgba(if self.theme.is_dark() {
                    0xffffff24
                } else {
                    0x0f172a20
                })
            } else if self.theme == ThemePreset::JetBrainsDark {
                gpui::rgba(0xffffff18)
            } else {
                rgb(self.theme.palette().border)
            })
            .into_any_element()
    }
    fn button(&self, item: &NavigationItem, cx: &mut Context<impl Render>) -> AnyElement {
        let id = item.id.clone();
        let id_right = item.id.clone();
        let selector = item.id.clone();
        let handler = self.on_select.clone();
        let alt_handler = self.on_alt_select.clone();
        let right_handler = self.on_secondary_click.clone();
        let palette = self.theme.palette();
        let selected = self.selected.as_ref() == Some(&item.id);
        let trigger = IconButton::new(item.icon, item.label.clone())
            .plain()
            .theme(self.theme)
            .render()
            .id(item.id.clone())
            .when(self.compact, |button| button.w(px(30.)).h(px(26.)))
            .debug_selector(move || selector.to_string())
            .when(selected, |button| {
                if self.theme.is_liquid_glass() {
                    button
                        .rounded_full()
                        .bg(rgba(if self.theme.is_dark() {
                            0xffffff20
                        } else {
                            0xffffffcc
                        }))
                        .border_1()
                        .border_color(rgba(self.theme.glass_line()))
                        .shadow_xs()
                        .text_color(rgb(palette.accent))
                } else {
                    button
                        .bg(rgb(palette.accent_tint))
                        .text_color(rgb(palette.accent))
                }
            })
            .when(!selected && item.active, |button| {
                let subtle = if self.theme.is_dark() {
                    rgba(0xffffff0d)
                } else {
                    rgba(0x0f172a0b)
                };
                button
                    .bg(subtle)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .text_color(rgb(palette.text))
            })
            .when(
                !selected && !item.active && self.theme == ThemePreset::JetBrainsDark,
                |button| button.opacity(0.82),
            )
            .when_some(item.status_dot, |button, dot_color| {
                button.relative().child(
                    div()
                        .absolute()
                        .top(px(5.))
                        .right(px(5.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(rgb(dot_color)),
                )
            })
            .when_some(right_handler, |button, handler| {
                button.on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
                    cx.stop_propagation();
                    handler(&id_right, event.position, window, cx);
                })
            })
            .on_click(move |event, window, cx| {
                if event.modifiers().alt
                    && let Some(alt_handler) = &alt_handler
                {
                    alt_handler(&id, window, cx);
                } else if let Some(handler) = &handler {
                    handler(&id, window, cx);
                }
            });
        Tooltip::new(trigger, item.label.clone())
            .theme(self.theme)
            .render(cx)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Demo(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl Render for Demo {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let events = self.0.clone();
            NavigationRail::new([NavigationItem::new("primary", "Library", Icon::Folders)])
                .footer([NavigationItem::new("settings", "Settings", Icon::Settings)])
                .selected("primary")
                .on_select(move |id, _, _| events.borrow_mut().push(id.to_string()))
                .render(cx)
        }
    }
    #[gpui::test]
    fn footer_actions_keep_stable_ids_and_selection_is_owned_by_the_host(
        cx: &mut gpui::TestAppContext,
    ) {
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (_, window) = cx.add_window_view(|_, _| Demo(events.clone()));
        window.run_until_parked();
        let primary = window.debug_bounds("primary").unwrap();
        let settings = window.debug_bounds("settings").unwrap();
        assert!(settings.top() > primary.bottom());
        window.simulate_click(settings.center(), gpui::Modifiers::default());
        assert_eq!(events.borrow().as_slice(), ["settings"]);
    }

    #[gpui::test]
    fn jetbrains_dark_navigation_rail_renders_without_hover_conflict(
        cx: &mut gpui::TestAppContext,
    ) {
        struct JetBrainsDemo;
        impl Render for JetBrainsDemo {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                NavigationRail::new([
                    NavigationItem::new("primary", "Library", Icon::Folders),
                    NavigationItem::new("secondary", "Search", Icon::Search),
                ])
                .footer([NavigationItem::new("settings", "Settings", Icon::Settings)])
                .selected("primary")
                .theme(ThemePreset::JetBrainsDark)
                .render(cx)
            }
        }
        let (_, window) = cx.add_window_view(|_, _| JetBrainsDemo);
        window.run_until_parked();
        assert!(window.debug_bounds("primary").is_some());
        assert!(window.debug_bounds("secondary").is_some());
        assert!(window.debug_bounds("settings").is_some());
    }

    #[gpui::test]
    fn compact_rail_fits_dense_groups_with_scroll_handle(cx: &mut gpui::TestAppContext) {
        struct DenseDemo(ScrollHandle);
        impl Render for DenseDemo {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let main: Vec<_> = (0..16)
                    .map(|i| NavigationItem::new(format!("m-{i}"), format!("Item {i}"), Icon::Box))
                    .collect();
                let footer: Vec<_> = (0..6)
                    .map(|i| {
                        NavigationItem::new(format!("f-{i}"), format!("Footer {i}"), Icon::Settings)
                    })
                    .collect();
                div().w(px(46.)).h(px(640.)).child(
                    NavigationRail::new(main)
                        .footer(footer)
                        .compact(true)
                        .scroll_handle(self.0.clone())
                        .render(cx),
                )
            }
        }
        let (_, window) = cx.add_window_view(|_, _| DenseDemo(ScrollHandle::new()));
        window.run_until_parked();
        let first = window.debug_bounds("m-0").unwrap();
        let last_main = window.debug_bounds("m-15").unwrap();
        let last_footer = window.debug_bounds("f-5").unwrap();
        assert!((f32::from(first.size.height) - 26.0).abs() < 0.5);
        assert!(last_main.bottom() < window.debug_bounds("f-0").unwrap().top());
        assert!(last_footer.bottom() <= px(640.));
    }

    #[gpui::test]
    fn alt_click_dispatches_on_alt_select(cx: &mut gpui::TestAppContext) {
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        struct AltDemo(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
        impl Render for AltDemo {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let a = self.0.clone();
                let b = self.0.clone();
                NavigationRail::new([NavigationItem::new("item-a", "A", Icon::Box)])
                    .on_select(move |id, _, _| a.borrow_mut().push(format!("normal:{id}")))
                    .on_alt_select(move |id, _, _| b.borrow_mut().push(format!("alt:{id}")))
                    .render(cx)
            }
        }
        let (_, window) = cx.add_window_view(|_, _| AltDemo(events.clone()));
        window.run_until_parked();
        let bounds = window.debug_bounds("item-a").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        window.simulate_click(
            bounds.center(),
            gpui::Modifiers {
                alt: true,
                ..Default::default()
            },
        );
        assert_eq!(events.borrow().as_slice(), ["normal:item-a", "alt:item-a"]);
    }
}
