//! GPUI rendering implementation for [`super::IslandLayout`].

use super::actions::{OverlayPlacement, PanelSlot};
use super::animation::{DockTransitionKind, dock_frame_metrics, slot_index};
use super::registry::{
    DrawerEdge, IconSidebarItem, OverlayKind, StatusBarAlign, StatusBarItem, TopBarAlign,
    TopBarItem,
};
use super::IslandLayout;
use crate::components::{
    Icon, IslandSurface, NavigationGroup, NavigationItem, NavigationRail, OverlaySurface,
    ResizableDivider, ThemeSurfaceExt, island_corners, window_drag_region,
};
use crate::theme::ThemePreset;
use gpui::{
    AnimationExt as _, AnyElement, Context, IntoElement, MouseButton, MouseMoveEvent,
    ParentElement, Render, SharedString, Styled, Window, canvas, deferred, div, point,
    prelude::*, px, rgb, rgba,
};

const PANEL_HEADER_HEIGHT: f32 = 30.0;

impl Render for IslandLayout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let palette = theme.palette();
        let has_wallpaper = !self.config.embedded && theme.has_wallpaper();

        let topbar = self
            .config
            .show_topbar
            .then(|| self.render_topbar(theme, window, cx));
        let statusbar = self
            .config
            .show_statusbar
            .then(|| self.render_statusbar(theme, window, cx));
        let icon_sidebar = self
            .config
            .show_icon_sidebar
            .then(|| self.render_icon_sidebar(theme, cx));
        let workspace = self.render_workspace(theme, cx);

        let center_body = if self.config.statusbar_full_width {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .children(icon_sidebar)
                .child(workspace)
                .into_any_element()
        } else {
            let right_col = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(workspace)
                .children(statusbar);
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .children(icon_sidebar)
                .child(right_col)
                .into_any_element()
        };

        let root_statusbar = if self.config.statusbar_full_width {
            self.config
                .show_statusbar
                .then(|| self.render_statusbar(theme, window, cx))
        } else {
            None
        };

        let overlays = self.render_overlays(theme, window, cx);
        let palette_overlay = self.command_palette.as_ref().and_then(|palette| {
            palette
                .read(cx)
                .is_open()
                .then(|| palette.update(cx, |p, cx| p.overlay(cx)))
                .flatten()
        });

        let root = div()
            .id("island-layout-root")
            .debug_selector(|| "island-layout-root".into())
            .key_context(super::commands::ISLAND_LAYOUT_KEY_CONTEXT)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .text_color(rgb(palette.text))
            .bg(if self.config.embedded || has_wallpaper {
                rgba(0x00000000)
            } else {
                rgb(palette.canvas)
            })
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.close_top_dismissible_overlay(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.active_resize.is_some() {
                    if event.dragging() {
                        this.apply_resize_drag(event.position, cx);
                    } else {
                        this.end_resize(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.active_resize.is_some() {
                        this.end_resize(cx);
                    }
                }),
            )
            .when(has_wallpaper, |el| {
                el.child(super::super::wallpaper::wallpaper(theme))
            })
            .children(topbar)
            .child(center_body)
            .children(root_statusbar)
            .children(overlays)
            .children(palette_overlay);

        self.actions.bind_to_element(root)
    }
}

impl IslandLayout {
    fn render_topbar(
        &mut self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items: Vec<TopBarItem> = self
            .registry
            .topbar_items()
            .iter()
            .map(|e| e.item.clone())
            .collect();
        let mut left_els = Vec::new();
        let mut center_els = Vec::new();
        let mut right_els = Vec::new();
        for item in items {
            let rendered = item.content.render(theme, window, cx);
            match item.align {
                TopBarAlign::Left => left_els.push(rendered),
                TopBarAlign::Center => center_els.push(rendered),
                TopBarAlign::Right => right_els.push(rendered),
            }
        }
        let has_center = !center_els.is_empty();
        let pl = if self.config.traffic_light_padding && !self.config.embedded {
            px(80.)
        } else {
            px(12.)
        };

        div()
            .id("island-topbar")
            .debug_selector(|| "island-topbar".into())
            .w_full()
            .h(px(self.config.topbar_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(pl)
            .pr(px(if self.config.window_controls && cfg!(target_os = "windows") {
                0.
            } else {
                12.
            }))
            .gap_2()
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(left_els),
            )
            .child(window_drag_region())
            .when(has_center, |bar| {
                bar.child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .children(center_els),
                )
                .child(window_drag_region())
            })
            .when(!right_els.is_empty(), |bar| {
                bar.child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .children(right_els),
                )
            })
            .when(
                self.config.window_controls && cfg!(target_os = "windows"),
                |bar| bar.child(super::super::layout::WindowControls(theme)),
            )
            .into_any_element()
    }

    fn render_statusbar(
        &mut self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = theme.tokens();
        let items: Vec<StatusBarItem> = self
            .registry
            .statusbar_items()
            .iter()
            .map(|e| e.item.clone())
            .collect();
        let mut left_els = Vec::new();
        let mut right_els = Vec::new();
        for item in items {
            let rendered = item.content.render(theme, window, cx);
            match item.align {
                StatusBarAlign::Left => left_els.push(rendered),
                StatusBarAlign::Right => right_els.push(rendered),
            }
        }
        div()
            .id("island-statusbar")
            .debug_selector(|| "island-statusbar".into())
            .w_full()
            .h(px(self.config.statusbar_height))
            .flex_shrink_0()
            .px_2p5()
            .flex()
            .items_center()
            .gap_3()
            .text_size(px(11.))
            .text_color(rgb(tokens.text_muted))
            .overflow_hidden()
            .when(theme.uses_floating_islands(), |bar| bar.pt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .overflow_hidden()
                    .children(left_els),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(gpui::relative(0.65))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .overflow_hidden()
                    .children(right_els),
            )
            .into_any_element()
    }

    fn render_icon_sidebar(&mut self, theme: ThemePreset, cx: &mut Context<Self>) -> AnyElement {
        let (raw_groups, raw_footer) = self.registry.grouped_sidebar();
        let to_nav_item = |item: &IconSidebarItem| {
            let active_by_slot = item
                .toggle_slot
                .is_some_and(|slot| self.is_slot_visible(slot));
            let active_by_pred = item.active_predicate.as_ref().is_some_and(|pred| pred(cx));
            let status_dot = item.status_dot.as_ref().and_then(|f| f(cx));
            NavigationItem::new(item.id.clone(), item.label.clone(), item.icon)
                .active(active_by_slot || active_by_pred)
                .status_dot(status_dot)
        };

        let groups: Vec<NavigationGroup> = raw_groups
            .into_iter()
            .map(|(id, items)| NavigationGroup::new(id, items.into_iter().map(to_nav_item)))
            .collect();
        let footer = NavigationGroup::new("footer", raw_footer.into_iter().map(to_nav_item));

        let selected_id = self.selected_sidebar_id.clone().or_else(|| {
            let active_center = self.active_center.as_deref();
            self.registry.sidebar_items().iter().find_map(|entry| {
                let target = entry.item.target_panel.as_deref()?;
                (Some(target) == active_center).then(|| entry.item.id.clone())
            })
        });

        let weak_select = cx.entity().downgrade();
        let weak_alt = cx.entity().downgrade();
        let mut rail = NavigationRail::new([])
            .groups(groups)
            .footer_group(footer)
            .theme(theme)
            .compact(true)
            .scroll_handle(self.rail_scroll.clone())
            .on_select(move |id: &SharedString, window, cx| {
                let id = id.clone();
                let pending = weak_select
                    .update(cx, |this, cx| this.prepare_sidebar_selection(id, cx))
                    .ok()
                    .flatten();
                if let Some((dispatcher, action)) = pending {
                    dispatcher.dispatch_boxed(action.as_ref(), window, cx);
                }
            })
            .on_alt_select(move |id: &SharedString, window, cx| {
                let id = id.clone();
                let pending = weak_alt
                    .update(cx, |this, _| this.prepare_sidebar_alt_action(id.as_ref()))
                    .ok()
                    .flatten();
                if let Some((dispatcher, action)) = pending {
                    dispatcher.dispatch_boxed(action.as_ref(), window, cx);
                }
            });
        if let Some(selected) = selected_id {
            rail = rail.selected(selected);
        }

        div()
            .id("island-icon-sidebar")
            .debug_selector(|| "island-icon-sidebar".into())
            .w(px(self.config.icon_sidebar_width))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .child(rail.render(cx))
            .into_any_element()
    }

    fn render_workspace(&mut self, theme: ThemePreset, cx: &mut Context<Self>) -> AnyElement {
        let chrome = theme.chrome();
        let is_islands = chrome.floating_islands;
        let gap = chrome.island_gap;
        let divider_thickness = if is_islands { gap.max(5.) } else { 5. };
        let show_left = self.is_slot_visible(PanelSlot::MainLeft);
        let show_bottom = self.is_slot_visible(PanelSlot::MainBottom);
        let show_right = self.is_slot_visible(PanelSlot::MainRight);
        let left_tr = self.dock_transition(PanelSlot::MainLeft);
        let bottom_tr = self.dock_transition(PanelSlot::MainBottom);
        let right_tr = self.dock_transition(PanelSlot::MainRight);
        let render_left = show_left || left_tr.is_some();
        let render_bottom = show_bottom || bottom_tr.is_some();
        let render_right = show_right || right_tr.is_some();
        let left_w = self.effective_left_width();
        let right_w = self.effective_right_width();
        let bottom_h = self.effective_bottom_height();
        let easing = self.config.animations.easing;

        let left_pair = render_left.then(|| {
            let closing = left_tr.is_some_and(|t| t.kind == DockTransitionKind::Closing);
            let dom_id = if closing {
                "island-main-left-closing"
            } else {
                "island-main-left"
            };
            let div_id = if closing {
                "island-left-divider-closing"
            } else {
                "island-left-divider"
            };
            let panel = self
                .render_panel_slot(PanelSlot::MainLeft, dom_id, IslandSurface::Sidebar, theme, cx)
                .w(px(left_w))
                .h_full()
                .flex_shrink_0()
                .into_any_element();
            let divider =
                self.render_divider(PanelSlot::MainLeft, div_id, is_islands, gap, theme, cx);
            match left_tr {
                Some(tr) => {
                    let from = tr.from_factor;
                    let to = tr.to_factor;
                    let total = left_w + divider_thickness;
                    let anim = easing.build_animation(tr.duration);
                    vec![
                        div()
                            .h_full()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .w(px(total))
                                    .h_full()
                                    .flex_shrink_0()
                                    .flex()
                                    .child(panel)
                                    .child(divider),
                            )
                            .with_animation(
                                ("island-dock-left", tr.generation),
                                anim,
                                move |el, t| {
                                    let f = from + (to - from) * t;
                                    let (w, op) = dock_frame_metrics(total, f);
                                    el.w(px(w)).opacity(op)
                                },
                            )
                            .into_any_element(),
                    ]
                }
                None => vec![panel, divider],
            }
        });

        let right_pair = render_right.then(|| {
            let closing = right_tr.is_some_and(|t| t.kind == DockTransitionKind::Closing);
            let dom_id = if closing {
                "island-main-right-closing"
            } else {
                "island-main-right"
            };
            let div_id = if closing {
                "island-right-divider-closing"
            } else {
                "island-right-divider"
            };
            let divider =
                self.render_divider(PanelSlot::MainRight, div_id, is_islands, gap, theme, cx);
            let panel = self
                .render_panel_slot(PanelSlot::MainRight, dom_id, IslandSurface::Panel, theme, cx)
                .w(px(right_w))
                .h_full()
                .flex_shrink_0()
                .into_any_element();
            match right_tr {
                Some(tr) => {
                    let from = tr.from_factor;
                    let to = tr.to_factor;
                    let total = right_w + divider_thickness;
                    let anim = easing.build_animation(tr.duration);
                    vec![
                        div()
                            .h_full()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .flex()
                            .justify_start()
                            .child(
                                div()
                                    .w(px(total))
                                    .h_full()
                                    .flex_shrink_0()
                                    .flex()
                                    .child(divider)
                                    .child(panel),
                            )
                            .with_animation(
                                ("island-dock-right", tr.generation),
                                anim,
                                move |el, t| {
                                    let f = from + (to - from) * t;
                                    let (w, op) = dock_frame_metrics(total, f);
                                    el.w(px(w)).opacity(op)
                                },
                            )
                            .into_any_element(),
                    ]
                }
                None => vec![divider, panel],
            }
        });

        let bottom_pair = render_bottom.then(|| {
            let closing = bottom_tr.is_some_and(|t| t.kind == DockTransitionKind::Closing);
            let dom_id = if closing {
                "island-main-bottom-closing"
            } else {
                "island-main-bottom"
            };
            let div_id = if closing {
                "island-bottom-divider-closing"
            } else {
                "island-bottom-divider"
            };
            let divider =
                self.render_divider(PanelSlot::MainBottom, div_id, is_islands, gap, theme, cx);
            let panel = self
                .render_panel_slot(PanelSlot::MainBottom, dom_id, IslandSurface::Panel, theme, cx)
                .w_full()
                .h(px(bottom_h))
                .flex_shrink_0()
                .into_any_element();
            match bottom_tr {
                Some(tr) => {
                    let from = tr.from_factor;
                    let to = tr.to_factor;
                    let total = bottom_h + divider_thickness;
                    let anim = easing.build_animation(tr.duration);
                    vec![
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .justify_start()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(total))
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .child(divider)
                                    .child(panel),
                            )
                            .with_animation(
                                ("island-dock-bottom", tr.generation),
                                anim,
                                move |el, t| {
                                    let f = from + (to - from) * t;
                                    let (h, op) = dock_frame_metrics(total, f);
                                    el.h(px(h)).opacity(op)
                                },
                            )
                            .into_any_element(),
                    ]
                }
                None => vec![divider, panel],
            }
        });

        let center_el = self
            .render_panel_slot(
                PanelSlot::MainCenter,
                "island-main-center",
                IslandSurface::Workspace,
                theme,
                cx,
            )
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full();

        let inner = if self.config.bottom_spans_full_width {
            let top_row = div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .children(left_pair.into_iter().flatten())
                .child(center_el)
                .children(right_pair.into_iter().flatten());
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(top_row)
                .children(bottom_pair.into_iter().flatten())
        } else {
            let center_col = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(center_el)
                .children(bottom_pair.into_iter().flatten());
            div()
                .size_full()
                .flex()
                .children(left_pair.into_iter().flatten())
                .child(center_col)
                .children(right_pair.into_iter().flatten())
        };

        let bounds_cell = self.workspace_bounds.clone();
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w > 0.0 && h > 0.0 {
                    bounds_cell.set((w, h));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let margin_left = if self.config.show_icon_sidebar {
            0.
        } else if is_islands {
            gap
        } else {
            6.
        };
        let margin_right = if is_islands { gap } else { 6. };
        let margin_bottom = if self.config.show_statusbar {
            0.
        } else if is_islands {
            gap
        } else {
            6.
        };

        let palette = theme.palette();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .ml(px(margin_left))
            .mr(px(margin_right))
            .mb(px(margin_bottom))
            .when(!is_islands, |el| {
                el.overflow_hidden()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgba(theme.glass_line()))
                    .bg(if theme.is_dark() && !theme.is_solid_ide_dark() {
                        rgba(0x00000000)
                    } else {
                        rgb(palette.workspace)
                    })
                    .when(!self.config.show_statusbar, |el| el.shadow_md())
            })
            .child(bounds_tracker)
            .child(inner)
            .into_any_element()
    }

    fn render_divider(
        &self,
        slot: PanelSlot,
        id: &'static str,
        is_islands: bool,
        gap: f32,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dragging = self.active_resize.is_some_and(|r| r.slot == slot);
        let divider = match slot {
            PanelSlot::MainLeft | PanelSlot::MainRight => ResizableDivider::horizontal(id),
            PanelSlot::MainBottom => ResizableDivider::vertical(id),
            PanelSlot::MainCenter => ResizableDivider::horizontal(id),
        }
        .debug_selector(id)
        .overlay(is_islands)
        .thickness(if is_islands { gap.max(5.) } else { 5. })
        .dragging(dragging)
        .theme(theme)
        .render()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if event.click_count == 2 {
                    this.reset_slot_size(slot, cx);
                } else {
                    this.start_resize(slot, event.position);
                }
                cx.stop_propagation();
            }),
        );

        match slot {
            PanelSlot::MainLeft | PanelSlot::MainRight => div()
                .w(px(if is_islands { gap.max(5.) } else { 5. }))
                .h_full()
                .when(is_islands, |el| el.py(px(gap)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(divider)
                .into_any_element(),
            PanelSlot::MainBottom => div()
                .h(px(if is_islands { gap.max(5.) } else { 5. }))
                .w_full()
                .when(is_islands, |el| el.px(px(gap)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(divider)
                .into_any_element(),
            PanelSlot::MainCenter => div().into_any_element(),
        }
    }

    fn render_panel_slot(
        &self,
        slot: PanelSlot,
        dom_id: &'static str,
        surface: IslandSurface,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let is_islands = theme.uses_floating_islands();
        let palette = theme.palette();
        let tokens = theme.tokens();
        let panels = self.registry.panels_for(slot);
        let active_id = self.active_panel_id(slot).map(|s| s.as_ref());
        let active_panel = active_id
            .and_then(|id| panels.iter().find(|p| p.descriptor.id.as_ref() == id))
            .or_else(|| panels.first());

        let show_header = if slot == PanelSlot::MainCenter {
            self.config.show_center_tabs && panels.len() > 1
        } else {
            panels.len() > 1 || active_panel.is_some_and(|p| p.descriptor.show_header)
        };

        let header = show_header.then(|| {
            let mut tabs = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap_1()
                .overflow_hidden();
            for entry in panels {
                let d = &entry.descriptor;
                let is_active =
                    active_panel.is_some_and(|cur| cur.descriptor.id == d.id);
                let panel_id = d.id.clone();
                let title = d.title.clone();
                let icon = d.icon;
                let badge = d.badge.clone();
                let closable = d.closable;
                let close_id = d.id.clone();
                let tab_id = SharedString::from(format!("island-tab-{}-{}", dom_id, d.id));
                let tab = div()
                    .id(tab_id)
                    .h(px(22.))
                    .px_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(is_active, |el| {
                        el.bg(rgb(palette.surface_subtle))
                            .text_color(rgb(palette.text))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!is_active, |el| {
                        el.text_color(rgb(palette.text_muted))
                            .hover(|s| s.bg(rgb(palette.surface_subtle)).text_color(rgb(palette.text)))
                    })
                    .when_some(icon, |el, ic| el.child(ic.render(12.)))
                    .child(title)
                    .when_some(badge, |el, text| {
                        el.child(
                            div()
                                .px_1()
                                .rounded(px(4.))
                                .bg(rgb(palette.accent_tint))
                                .text_color(rgb(palette.accent))
                                .text_size(px(10.))
                                .child(text),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_panel(panel_id.clone(), cx);
                    }))
                    .when(closable, |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("island-tab-close-{close_id}")))
                                .ml(px(2.))
                                .rounded(px(3.))
                                .hover(|s| s.bg(rgb(palette.border)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.close_panel(close_id.as_ref(), cx);
                                }))
                                .child(Icon::Close.render(10.)),
                        )
                    });
                tabs = tabs.child(tab);
            }

            div()
                .w_full()
                .h(px(PANEL_HEADER_HEIGHT))
                .flex_shrink_0()
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(rgb(if is_islands {
                    tokens.border_subtle
                } else {
                    palette.border
                }))
                .child(tabs)
                .when(slot.is_dock(), |bar| {
                    bar.child(
                        div()
                            .id(SharedString::from(format!("island-collapse-{dom_id}")))
                            .w(px(20.))
                            .h(px(20.))
                            .flex_shrink_0()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(palette.text_muted))
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(rgb(palette.surface_subtle))
                                    .text_color(rgb(palette.text))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_slot_visible(slot, false, cx);
                            }))
                            .child(Icon::Close.render(12.)),
                    )
                })
        });

        let body: AnyElement = match active_panel {
            Some(entry) => entry.descriptor.view.clone().into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(palette.text_muted))
                .child("No panel registered")
                .into_any_element(),
        };

        let body_wrap = div().flex_1().min_w_0().min_h_0().overflow_hidden().child(body);
        let body_el: AnyElement = if let Some(tr) = self.switch_transition(slot) {
            let anim = self.config.animations.easing.build_animation(tr.duration);
            let anim_id = (slot_index(slot) as u64) * 1_000_000 + tr.generation;
            body_wrap
                .with_animation(("island-panel-switch", anim_id), anim, |el, t| {
                    el.opacity(0.84 + 0.16 * t)
                })
                .into_any_element()
        } else {
            body_wrap.into_any_element()
        };

        div()
            .id(dom_id)
            .debug_selector(move || dom_id.into())
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(is_islands, |el| el.island_surface_elevated(theme, surface))
            .children(header)
            .child(body_el)
            .when(is_islands, |el| el.child(island_corners(theme)))
    }

    fn render_overlays(
        &self,
        theme: ThemePreset,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.open_overlays.is_empty() && self.closing_overlays.is_empty() {
            return Vec::new();
        }
        let reduce_transparency = crate::desktop::reduce_transparency(cx);
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width).max(320.0);
        let viewport_h = f32::from(viewport.height).max(240.0);
        let easing = self.config.animations.easing;

        let mut elements =
            Vec::with_capacity(self.open_overlays.len() + self.closing_overlays.len());

        for (stack_idx, active) in self.open_overlays.iter().enumerate() {
            let anim_spec = active
                .enter_generation
                .map(|generation| (false, generation, active.enter_duration));
            if let Some(el) = self.render_single_overlay(
                active.id.as_ref(),
                active.anchor,
                active.placement,
                stack_idx,
                anim_spec,
                theme,
                reduce_transparency,
                viewport_w,
                viewport_h,
                easing,
                cx,
            ) {
                elements.push(el);
            }
        }

        let closing_base = self.open_overlays.len();
        for (idx, closing) in self.closing_overlays.iter().enumerate() {
            let anim_spec = Some((true, closing.generation, closing.duration));
            if let Some(el) = self.render_single_overlay(
                closing.id.as_ref(),
                closing.anchor,
                closing.placement,
                closing_base + idx,
                anim_spec,
                theme,
                reduce_transparency,
                viewport_w,
                viewport_h,
                easing,
                cx,
            ) {
                elements.push(el);
            }
        }

        elements
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_overlay(
        &self,
        overlay_id: &str,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        placement_override: Option<OverlayPlacement>,
        stack_idx: usize,
        anim_spec: Option<(bool, u64, std::time::Duration)>,
        theme: ThemePreset,
        reduce_transparency: bool,
        viewport_w: f32,
        viewport_h: f32,
        easing: super::animation::PanelEasing,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.registry.find_overlay(overlay_id)?;
        let palette = theme.palette();
        let is_closing = anim_spec.is_some_and(|(closing, _, _)| closing);
        let overlay_id = panel.id.clone();
        let suffix = if is_closing { "-closing" } else { "" };
        let card_selector = format!("island-overlay-{overlay_id}{suffix}");
        let backdrop_selector = format!("island-overlay-backdrop-{overlay_id}{suffix}");
        let view = panel.view.clone();
        let dismiss_on_backdrop = panel.dismiss_on_backdrop && !is_closing;
        let chrome_frame = panel.chrome_frame;
        let priority = panel.priority.saturating_add(stack_idx);

        let rendered = match panel.kind {
            OverlayKind::Modal {
                width,
                max_height,
                backdrop,
            } => {
                let card_base = div()
                    .id(SharedString::from(card_selector.clone()))
                    .debug_selector(move || card_selector.clone())
                    .relative()
                    .w(px(width))
                    .max_w(gpui::relative(0.92))
                    .map(|el| match max_height {
                        Some(h) => el.max_h(px(h)),
                        None => el.max_h(gpui::relative(0.86)),
                    })
                    .overflow_hidden()
                    .when(!is_closing, |el| el.occlude());
                let card = if chrome_frame {
                    card_base
                        .glass_overlay(theme, OverlaySurface::Dialog, reduce_transparency)
                        .shadow_xl()
                } else {
                    card_base
                }
                .text_color(rgb(palette.text))
                .when(!is_closing, |el| {
                    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                })
                .child(view);

                let card_el: AnyElement = if let Some((closing, generation, duration)) = anim_spec {
                    let anim = easing.build_animation(duration);
                    let key = if closing {
                        "island-overlay-modal-exit"
                    } else {
                        "island-overlay-modal-enter"
                    };
                    card.with_animation((key, generation), anim, move |el, t| {
                        let f = if closing { 1.0 - t } else { t };
                        el.opacity(f).mt(px(12.0 * (1.0 - f)))
                    })
                    .into_any_element()
                } else {
                    card.into_any_element()
                };

                let close_id = overlay_id.clone();
                let layer = div()
                    .id(SharedString::from(backdrop_selector.clone()))
                    .debug_selector(move || backdrop_selector.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .when(!is_closing, |el| el.occlude())
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_5()
                    .when(backdrop, |el| el.bg(rgba(0x0c121c48)))
                    .when(!is_closing, |el| {
                        el.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if dismiss_on_backdrop {
                                        this.close_overlay(close_id.as_ref(), cx);
                                    }
                                }),
                            )
                    })
                    .child(card_el);

                let layer_el: AnyElement = if let Some((closing, generation, duration)) = anim_spec {
                    let anim = easing.build_animation(duration);
                    let key = if closing {
                        "island-overlay-scrim-exit"
                    } else {
                        "island-overlay-scrim-enter"
                    };
                    layer
                        .with_animation((key, generation), anim, move |el, t| {
                            el.opacity(if closing { 1.0 - t } else { t })
                        })
                        .into_any_element()
                } else {
                    layer.into_any_element()
                };

                deferred(layer_el).with_priority(priority).into_any_element()
            }
            OverlayKind::Popover {
                width,
                max_height,
                placement: default_placement,
            } => {
                let anchor = anchor
                    .unwrap_or_else(|| point(px(viewport_w * 0.5), px(viewport_h * 0.5)));
                let anchor_x = f32::from(anchor.x);
                let anchor_y = f32::from(anchor.y);
                let placement = placement_override.unwrap_or(default_placement);
                let max_left = (viewport_w - width - 8.0).max(8.0);
                let max_vertical = (viewport_h - 48.0).max(8.0);

                let (left, top, bottom) = match placement {
                    OverlayPlacement::BelowLeft => (
                        anchor_x.clamp(8.0, max_left),
                        Some((anchor_y + 6.0).clamp(8.0, max_vertical)),
                        None,
                    ),
                    OverlayPlacement::BelowRight => (
                        (anchor_x - width).clamp(8.0, max_left),
                        Some((anchor_y + 6.0).clamp(8.0, max_vertical)),
                        None,
                    ),
                    OverlayPlacement::AboveLeft => (
                        anchor_x.clamp(8.0, max_left),
                        None,
                        Some((viewport_h - anchor_y + 6.0).clamp(8.0, max_vertical)),
                    ),
                    OverlayPlacement::AboveRight => (
                        (anchor_x - width).clamp(8.0, max_left),
                        None,
                        Some((viewport_h - anchor_y + 6.0).clamp(8.0, max_vertical)),
                    ),
                    OverlayPlacement::RightTop => (
                        (anchor_x + 6.0).clamp(8.0, max_left),
                        Some(anchor_y.clamp(8.0, max_vertical)),
                        None,
                    ),
                    OverlayPlacement::RightBottom => (
                        (anchor_x + 6.0).clamp(8.0, max_left),
                        None,
                        Some((viewport_h - anchor_y).clamp(8.0, max_vertical)),
                    ),
                };

                let card_base = div()
                    .id(SharedString::from(card_selector.clone()))
                    .debug_selector(move || card_selector.clone())
                    .absolute()
                    .left(px(left))
                    .when_some(top, |el, t| el.top(px(t)))
                    .when_some(bottom, |el, b| el.bottom(px(b)))
                    .w(px(width))
                    .when_some(max_height, |el, h| el.max_h(px(h)))
                    .overflow_hidden()
                    .when(!is_closing, |el| el.occlude());
                let card = if chrome_frame {
                    card_base
                        .glass_overlay(theme, OverlaySurface::Popover, reduce_transparency)
                        .shadow_xl()
                } else {
                    card_base
                }
                .text_color(rgb(palette.text))
                .when(!is_closing, |el| {
                    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                })
                .child(view);

                let card_el: AnyElement = if let Some((closing, generation, duration)) = anim_spec {
                    let anim = easing.build_animation(duration);
                    let key = if closing {
                        "island-overlay-popover-exit"
                    } else {
                        "island-overlay-popover-enter"
                    };
                    card.with_animation((key, generation), anim, move |el, t| {
                        let f = if closing { 1.0 - t } else { t };
                        let shift = 6.0 * (1.0 - f);
                        let el = el.opacity(f);
                        match placement {
                            OverlayPlacement::AboveLeft | OverlayPlacement::AboveRight => {
                                el.mb(px(-shift))
                            }
                            OverlayPlacement::BelowLeft | OverlayPlacement::BelowRight => {
                                el.mt(px(-shift))
                            }
                            OverlayPlacement::RightTop | OverlayPlacement::RightBottom => {
                                el.ml(px(-shift))
                            }
                        }
                    })
                    .into_any_element()
                } else {
                    card.into_any_element()
                };

                let close_left = overlay_id.clone();
                let close_right = overlay_id.clone();
                let layer = div()
                    .id(SharedString::from(backdrop_selector.clone()))
                    .debug_selector(move || backdrop_selector.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .when(!is_closing, |el| {
                        el.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if dismiss_on_backdrop {
                                    this.close_overlay(close_left.as_ref(), cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if dismiss_on_backdrop {
                                    this.close_overlay(close_right.as_ref(), cx);
                                }
                            }),
                        )
                    })
                    .child(card_el);
                deferred(layer).with_priority(priority).into_any_element()
            }
            OverlayKind::Drawer {
                edge,
                size,
                backdrop,
            } => {
                let card_base = div()
                    .id(SharedString::from(card_selector.clone()))
                    .debug_selector(move || card_selector.clone())
                    .relative()
                    .map(|el| match edge {
                        DrawerEdge::Left | DrawerEdge::Right => el.w(px(size)).h_full(),
                        DrawerEdge::Bottom => el.w_full().h(px(size)),
                    })
                    .overflow_hidden()
                    .when(!is_closing, |el| el.occlude());
                let card = if chrome_frame {
                    card_base
                        .glass_overlay(theme, OverlaySurface::Dialog, reduce_transparency)
                        .shadow_xl()
                } else {
                    card_base
                }
                .text_color(rgb(palette.text))
                .when(!is_closing, |el| {
                    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                })
                .child(view);

                let card_el: AnyElement = if let Some((closing, generation, duration)) = anim_spec {
                    let anim = easing.build_animation(duration);
                    let key = if closing {
                        "island-overlay-drawer-exit"
                    } else {
                        "island-overlay-drawer-enter"
                    };
                    card.with_animation((key, generation), anim, move |el, t| {
                        let f = if closing { 1.0 - t } else { t };
                        let offset = -(size * (1.0 - f));
                        let el = el.opacity(0.4 + 0.6 * f);
                        match edge {
                            DrawerEdge::Left => el.ml(px(offset)),
                            DrawerEdge::Right => el.mr(px(offset)),
                            DrawerEdge::Bottom => el.mb(px(offset)),
                        }
                    })
                    .into_any_element()
                } else {
                    card.into_any_element()
                };

                let close_id = overlay_id.clone();
                let layer = div()
                    .id(SharedString::from(backdrop_selector.clone()))
                    .debug_selector(move || backdrop_selector.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .when(!is_closing, |el| el.occlude())
                    .flex()
                    .map(|el| match edge {
                        DrawerEdge::Left => el.items_stretch().justify_start(),
                        DrawerEdge::Right => el.items_stretch().justify_end(),
                        DrawerEdge::Bottom => el.flex_col().items_stretch().justify_end(),
                    })
                    .when(backdrop, |el| el.bg(rgba(0x0c121c36)))
                    .when(!is_closing, |el| {
                        el.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if dismiss_on_backdrop {
                                        this.close_overlay(close_id.as_ref(), cx);
                                    }
                                }),
                            )
                    })
                    .child(card_el);

                let layer_el: AnyElement = if let Some((closing, generation, duration)) = anim_spec {
                    let anim = easing.build_animation(duration);
                    let key = if closing {
                        "island-overlay-drawer-scrim-exit"
                    } else {
                        "island-overlay-drawer-scrim-enter"
                    };
                    layer
                        .with_animation((key, generation), anim, move |el, t| {
                            el.opacity(if closing { 1.0 - t } else { t })
                        })
                        .into_any_element()
                } else {
                    layer.into_any_element()
                };
                deferred(layer_el).with_priority(priority).into_any_element()
            }
        };
        Some(rendered)
    }
}
