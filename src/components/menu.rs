use super::{Icon, Popover};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ColorExt, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

/// A compact action row shared by application dropdown menus.
pub struct MenuItem {
    id: ElementId,
    label: SharedString,
    shortcut: Option<SharedString>,
    icon: Option<Icon>,
    disabled: bool,
    theme: ThemePreset,
}
impl MenuItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            icon: None,
            disabled: false,
            theme: ThemePreset::default(),
        }
    }
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }
    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let t = self.theme.tokens();
        let group_name = SharedString::from(format!("menu-item:{}", self.id));
        let hover_bg = t.accent;
        let hover_text = t.text_on_accent;
        div()
            .id(self.id)
            .group(group_name.clone())
            .h(px(28.))
            .flex_shrink_0()
            .w_full()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .rounded(px(7.))
            .text_size(px(13.))
            .text_color(rgb(if self.disabled { t.text_muted } else { t.text }))
            .when(!self.disabled, |row| {
                row.cursor_pointer()
                    .hover(move |s| s.bg(rgb(hover_bg)).text_color(rgb(hover_text)))
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(self.icon, |row, icon| {
                        row.child(icon.render(14.).flex_shrink_0())
                    })
                    .child(div().min_w_0().truncate().child(self.label)),
            )
            .when_some(self.shortcut, |row, shortcut| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(rgb(t.text_muted))
                        .when(!self.disabled, |hint| {
                            hint.group_hover(group_name, move |s| s.text_color(rgb(hover_text)))
                        })
                        .child(shortcut),
                )
            })
    }
}

/// Hairline divider between logical groups inside a context menu.
pub fn menu_separator(theme: ThemePreset) -> gpui::Div {
    let p = theme.palette();
    div()
        .my(px(4.))
        .mx(px(10.))
        .h(px(1.))
        .flex_shrink_0()
        .bg(rgb(p.border).opacity(0.65))
}

/// Compact submenu trigger row matching native glass menu style (accent fill when active + right chevron).
pub fn menu_submenu_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<Icon>,
    open: bool,
    theme: ThemePreset,
) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette();
    let fg = if open { 0xffffff } else { p.text };
    let chevron_fg = if open { 0xffffff } else { p.text_muted };
    div()
        .id(id)
        .h(px(30.))
        .w_full()
        .px(px(10.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_size(px(12.))
        .text_color(rgb(fg))
        .cursor_pointer()
        .when(open, |el| el.bg(rgb(p.accent)))
        .when(!open, |el| el.hover(move |s| s.bg(rgb(p.surface_subtle))))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_2()
                .when_some(icon, |row, ic| {
                    row.child(ic.render(14.).text_color(rgb(fg)).flex_shrink_0())
                })
                .child(div().min_w_0().truncate().child(label.into())),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(rgb(chevron_fg))
                .child(Icon::ChevronRight.render(12.)),
        )
}

/// Checkable submenu item with fixed left checkmark gutter and optional right-aligned shortcut.
pub fn menu_check_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    shortcut: Option<SharedString>,
    checked: bool,
    disabled: bool,
    theme: ThemePreset,
) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette();
    div()
        .id(id)
        .h(px(28.))
        .w_full()
        .px(px(8.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .text_size(px(12.))
        .text_color(rgb(if disabled { p.text_muted } else { p.text }))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(rgb(p.surface_subtle)))
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(checked, |slot| {
                            slot.child(Icon::Check.render(12.).text_color(rgb(p.accent)))
                        }),
                )
                .child(div().min_w_0().truncate().child(label.into())),
        )
        .when_some(shortcut, |el, key| {
            el.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(key),
            )
        })
}

/// Independently anchored submenu panel attached to the right edge of a trigger row.
///
/// Uses its own `gpui::anchored().snap_to_window_with_margin(px(8.))` so tall submenus
/// clamp to the viewport edges independently **without ever shifting the primary menu**
/// (preventing hover-target oscillation near the bottom of the window).
///
/// Records the post-clamp window-space bounds of the submenu into `submenu_bounds` so
/// the primary menu's `on_mouse_down_out` handler can ignore clicks that land inside
/// the submenu.
pub fn menu_submenu_panel(
    panel: impl IntoElement,
    anim_id: impl Into<SharedString>,
    reduce_motion: bool,
    submenu_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
) -> gpui::AnyElement {
    use gpui::AnimationExt as _;

    let bounds_slot = submenu_bounds.clone();
    let tracker = gpui::canvas(
        move |bounds, _, _| {
            bounds_slot.set(Some(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();
    let bridged = div()
        .relative()
        .pl(px(4.))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(tracker)
        .child(panel);
    let animated: gpui::AnyElement = if reduce_motion {
        bridged.into_any_element()
    } else {
        bridged
            .with_animation(
                anim_id.into(),
                gpui::Animation::new(std::time::Duration::from_millis(120))
                    .with_easing(|delta| 1. - (1. - delta).powi(3)),
                |el, delta| el.opacity(delta).ml(px((1. - delta) * -4.)),
            )
            .into_any_element()
    };
    div()
        .absolute()
        .top(px(-6.))
        .left_full()
        .child(
            gpui::anchored()
                .snap_to_window_with_margin(px(8.))
                .child(animated),
        )
        .into_any_element()
}

/// Floating context menu container matching the theme's popover surface.
pub fn context_menu_surface(
    id: impl Into<ElementId>,
    theme: ThemePreset,
    width: f32,
) -> gpui::Stateful<gpui::Div> {
    context_menu_surface_inner(id, theme, width, false)
}

/// Context menu surface that follows the host's transparency preference.
pub fn context_menu_surface_with_preferences(
    id: impl Into<ElementId>,
    theme: ThemePreset,
    width: f32,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    context_menu_surface_inner(id, theme, width, crate::desktop::reduce_transparency(cx))
}

fn context_menu_surface_inner(
    id: impl Into<ElementId>,
    theme: ThemePreset,
    width: f32,
    reduce_transparency: bool,
) -> gpui::Stateful<gpui::Div> {
    super::ThemeSurfaceExt::glass_overlay(
        div().id(id).w(px(width)).p(px(5.)),
        theme,
        super::OverlaySurface::Menu,
        reduce_transparency,
    )
    .shadow_xl()
    .occlude()
}

/// Controlled action menu with shared compact spacing and popup behavior.
pub struct DropdownMenu {
    popup: Popover,
}
impl DropdownMenu {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        content: impl IntoElement,
    ) -> Self {
        Self {
            popup: Popover::new(id, trigger, content).padding(4.).width(180.),
        }
    }
    pub fn open(mut self, open: bool) -> Self {
        self.popup = self.popup.open(open);
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.popup = self.popup.width(width);
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.popup = self.popup.theme(theme);
        self
    }
    pub fn on_open_change(
        mut self,
        callback: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.popup = self.popup.on_open_change(callback);
        self
    }
    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        self.popup.render()
    }
}

/// Anchored floating context menu container with glass surface, viewport clamping,
/// optional submenu bounds guard (preventing outside-click dismissal when clicking
/// inside an independently anchored submenu), and deferred overlay priority.
pub struct ContextMenu {
    id: ElementId,
    position: gpui::Point<gpui::Pixels>,
    width: f32,
    max_height: Option<f32>,
    theme: ThemePreset,
    priority: usize,
    debug_selector: Option<SharedString>,
    focus_handle: Option<gpui::FocusHandle>,
    submenu_bounds: Option<std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>>,
    on_dismiss: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
    children: Vec<gpui::AnyElement>,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, position: gpui::Point<gpui::Pixels>) -> Self {
        Self {
            id: id.into(),
            position,
            width: 196.,
            max_height: None,
            theme: ThemePreset::default(),
            priority: 80,
            debug_selector: None,
            focus_handle: None,
            submenu_bounds: None,
            on_dismiss: None,
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn focus_handle(mut self, handle: gpui::FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn submenu_bounds(
        mut self,
        bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    ) -> Self {
        self.submenu_bounds = Some(bounds);
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children
            .extend(children.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn render(self, cx: &App) -> gpui::AnyElement {
        let anim_id = ElementId::from((self.id.clone(), "enter"));
        let mut surface =
            context_menu_surface_with_preferences(self.id, self.theme, self.width, cx)
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(self.max_height.is_none(), |s| {
                    s.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                })
                .when_some(self.max_height, |s, h| s.max_h(px(h)).overflow_y_scroll());

        if let Some(selector) = self.debug_selector {
            surface = surface.debug_selector(move || selector.to_string());
        }

        if let Some(handle) = self.focus_handle {
            surface = surface.track_focus(&handle);
        }

        if let Some(on_dismiss) = self.on_dismiss {
            let dismiss_esc = on_dismiss.clone();
            let submenu_bounds = self.submenu_bounds;
            surface = surface
                .on_mouse_down_out(move |event: &gpui::MouseDownEvent, window, cx| {
                    if let Some(slot) = &submenu_bounds
                        && slot
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position))
                    {
                        return;
                    }
                    on_dismiss(window, cx);
                })
                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        dismiss_esc(window, cx);
                    }
                });
        }

        surface = surface.children(self.children);

        let content: gpui::AnyElement = if cx.reduce_motion() {
            surface.into_any_element()
        } else {
            use gpui::AnimationExt as _;
            surface
                .with_animation(
                    anim_id,
                    gpui::Animation::new(std::time::Duration::from_millis(110))
                        .with_easing(gpui::ease_out_quint()),
                    |el, t| el.opacity(0.65 + 0.35 * t).mt(px(3. * (1. - t))),
                )
                .into_any_element()
        };

        gpui::deferred(
            gpui::anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(8.))
                .child(content),
        )
        .with_priority(self.priority)
        .into_any_element()
    }
}

/// Standard tab-strip context menu actions shared across tabbed workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabContextAction {
    CloseCurrent,
    CloseLeft,
    CloseRight,
    CloseOthers,
}

/// Reusable tab-strip context menu (Close Current / Close Left / Close Right / Close Others).
pub struct TabContextMenu {
    id: ElementId,
    position: gpui::Point<gpui::Pixels>,
    theme: ThemePreset,
    has_left: bool,
    has_right: bool,
    has_others: bool,
    priority: usize,
    debug_selector: Option<SharedString>,
    item_prefix: SharedString,
    focus_handle: Option<gpui::FocusHandle>,
    on_action: Option<std::rc::Rc<dyn Fn(TabContextAction, &mut Window, &mut App)>>,
    on_dismiss: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl TabContextMenu {
    pub fn new(id: impl Into<ElementId>, position: gpui::Point<gpui::Pixels>) -> Self {
        Self {
            id: id.into(),
            position,
            theme: ThemePreset::default(),
            has_left: false,
            has_right: false,
            has_others: false,
            priority: 80,
            debug_selector: None,
            item_prefix: "tab-menu".into(),
            focus_handle: None,
            on_action: None,
            on_dismiss: None,
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn availability(mut self, has_left: bool, has_right: bool, has_others: bool) -> Self {
        self.has_left = has_left;
        self.has_right = has_right;
        self.has_others = has_others;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn item_prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.item_prefix = prefix.into();
        self
    }

    pub fn focus_handle(mut self, handle: gpui::FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn on_action(
        mut self,
        handler: impl Fn(TabContextAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn render(self, cx: &App) -> gpui::AnyElement {
        let on_action = self.on_action;
        let theme = self.theme;
        let prefix = self.item_prefix;
        let build_item = |suffix: &'static str,
                          label: &'static str,
                          icon: Icon,
                          enabled: bool,
                          action: TabContextAction| {
            let id = format!("{prefix}-{suffix}");
            let debug_id = id.clone();
            let mut row = MenuItem::new(SharedString::from(id), label)
                .icon(icon)
                .disabled(!enabled)
                .theme(theme)
                .render()
                .debug_selector(move || debug_id.clone());
            if enabled && let Some(handler) = on_action.clone() {
                row = row.on_click(move |_, window, cx| handler(action, window, cx));
            }
            row
        };

        let mut menu = ContextMenu::new(self.id, self.position)
            .width(168.)
            .theme(theme)
            .priority(self.priority)
            .child(build_item(
                "close",
                "关闭当前",
                Icon::Close,
                true,
                TabContextAction::CloseCurrent,
            ))
            .child(menu_separator(theme))
            .child(build_item(
                "close-left",
                "关闭左侧",
                Icon::ArrowLeft,
                self.has_left,
                TabContextAction::CloseLeft,
            ))
            .child(build_item(
                "close-right",
                "关闭右侧",
                Icon::ChevronRight,
                self.has_right,
                TabContextAction::CloseRight,
            ))
            .child(build_item(
                "close-others",
                "关闭其他",
                Icon::Close,
                self.has_others,
                TabContextAction::CloseOthers,
            ));

        if let Some(selector) = self.debug_selector {
            menu = menu.debug_selector(selector);
        }
        if let Some(handle) = self.focus_handle {
            menu = menu.focus_handle(handle);
        }
        if let Some(on_dismiss) = self.on_dismiss {
            menu = menu.on_dismiss(move |window, cx| on_dismiss(window, cx));
        }
        menu.render(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Focusable, Render, point};

    struct MenuHost {
        open: bool,
        clicked: usize,
        dismissed: usize,
        focus: gpui::FocusHandle,
    }

    impl Focusable for MenuHost {
        fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
            self.focus.clone()
        }
    }

    impl Render for MenuHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().size_full();
            if self.open {
                let weak_click = cx.entity().downgrade();
                let weak_dismiss = cx.entity().downgrade();
                let item = MenuItem::new("ctx-item-1", "复制")
                    .render()
                    .debug_selector(|| "ctx-item-1".into())
                    .on_click(move |_, _, cx| {
                        let _ = weak_click.update(cx, |this, cx| {
                            this.clicked += 1;
                            this.open = false;
                            cx.notify();
                        });
                    });
                root = root.child(
                    ContextMenu::new("test-ctx-menu", point(px(40.), px(40.)))
                        .debug_selector("test-ctx-menu-root")
                        .focus_handle(self.focus.clone())
                        .on_dismiss(move |_, cx| {
                            let _ = weak_dismiss.update(cx, |this, cx| {
                                this.dismissed += 1;
                                this.open = false;
                                cx.notify();
                            });
                        })
                        .child(item)
                        .render(cx),
                );
            }
            root
        }
    }

    #[gpui::test]
    fn context_menu_clicks_items_and_dismisses_on_outside_click_and_escape(
        cx: &mut gpui::TestAppContext,
    ) {
        let (host, window) = cx.add_window_view(|_, cx| MenuHost {
            open: true,
            clicked: 0,
            dismissed: 0,
            focus: cx.focus_handle(),
        });
        window.run_until_parked();
        assert!(window.debug_bounds("test-ctx-menu-root").is_some());

        // Clicking an item dispatches handler and closes menu.
        let item_bounds = window.debug_bounds("ctx-item-1").unwrap();
        window.simulate_click(item_bounds.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, _| {
            assert_eq!(h.clicked, 1);
            assert!(!h.open);
        });

        // Reopen and dismiss via outside click.
        host.update(window, |h, cx| {
            h.open = true;
            cx.notify();
        });
        window.run_until_parked();
        window.simulate_click(point(px(600.), px(500.)), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, _| {
            assert_eq!(h.dismissed, 1);
            assert!(!h.open);
        });

        // Reopen, focus menu, and dismiss via Escape.
        host.update(window, |h, cx| {
            h.open = true;
            cx.notify();
        });
        window.update(|window, cx| {
            let focus = host.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        window.run_until_parked();
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        host.read_with(window, |h, _| {
            assert_eq!(h.dismissed, 2);
            assert!(!h.open);
        });
    }
}
