use super::{Icon, Popover};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ColorExt, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, px, rgb,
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
