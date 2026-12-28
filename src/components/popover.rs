use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, ElementId, InteractiveElement,
    IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, anchored, deferred,
    div, px, rgb,
};
use std::{cell::Cell, rc::Rc};

use super::{PopupMenuEntry, popup_menu};

type OpenHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Controlled, non-modal popup attached below a trigger, aligned to its right edge.
/// Give each instance a stable, unique ID and rebuild it from the host's open state.
pub struct Popover {
    id: ElementId,
    trigger: AnyElement,
    content: AnyElement,
    open: bool,
    width: f32,
    trigger_height: f32,
    gap: f32,
    padding: f32,
    right_trigger_width: Option<f32>,
    above_trigger: bool,
    align_left: bool,
    theme: ThemePreset,
    on_open_change: Option<OpenHandler>,
    native_menu: Option<Rc<[PopupMenuEntry]>>,
}
impl Popover {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            content: content.into_any_element(),
            open: false,
            width: 280.,
            trigger_height: 30.,
            gap: 6.,
            padding: 16.,
            right_trigger_width: None,
            above_trigger: false,
            align_left: false,
            theme: ThemePreset::default(),
            on_open_change: None,
            native_menu: None,
        }
    }
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(120.);
        self
    }
    /// Height of the trigger, used to leave room above the popup. Default: 30 pixels.
    pub fn trigger_height(mut self, height: f32) -> Self {
        self.trigger_height = height.max(0.);
        self
    }
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.);
        self
    }
    /// Open to the right of a trigger of this width, with aligned bottom edges.
    pub fn right_of_trigger(mut self, width: f32) -> Self {
        self.right_trigger_width = Some(width.max(0.));
        self
    }
    /// Opens above the trigger, aligned to its left edge.
    pub fn above_trigger(mut self) -> Self {
        self.above_trigger = true;
        self.right_trigger_width = None;
        self
    }
    /// Aligns the dropdown to the left edge of the trigger when opening below.
    pub fn align_left(mut self) -> Self {
        self.align_left = true;
        self
    }

    /// Content inset in pixels. Defaults to 16; compact menus can use 4.
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.);
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }
    /// Use AppKit on macOS when the host window is native. The supplied
    /// GPUI content is used on other platforms and in headless windows.
    pub fn native_menu(mut self, entries: impl IntoIterator<Item = PopupMenuEntry>) -> Self {
        self.native_menu = Some(entries.into_iter().collect());
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let open = self.open;
        let menu = self.native_menu;
        let trigger_bounds = Rc::new(Cell::new(None));
        let bounds = trigger_bounds.clone();
        let toggle = self.on_open_change.clone();
        let above = self.above_trigger;
        let gap = self.gap;
        let capture_bounds = menu.is_some() && cfg!(target_os = "macos");
        let change_open = Rc::new(move |next, window: &mut Window, cx: &mut App| {
            if next
                && let (Some(entries), Some(anchor)) = (&menu, trigger_bounds.get())
                && popup_menu::open(entries.clone(), anchor, above, gap, window, cx)
            {
                return;
            }
            if let Some(handler) = &toggle {
                handler(next, window, cx);
            }
        });
        let keyboard = change_open.clone();
        let p = self.theme.palette();
        let mut root = div()
            .when(capture_bounds, |root| {
                root.on_children_prepainted(move |children, _, _| {
                    bounds.set(children.first().copied());
                })
            })
            .id(self.id)
            .relative()
            .flex_shrink_0()
            .focusable()
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                let next = match event.keystroke.key.as_str() {
                    "escape" if open => Some(false),
                    "enter" | "space" if !open => Some(true),
                    _ => None,
                };
                if let Some(next) = next {
                    cx.stop_propagation();
                    window.prevent_default();
                    keyboard(next, window, cx);
                }
            })
            .child(
                div()
                    .id("popover-trigger")
                    .debug_selector(|| "popover-trigger".into())
                    .cursor_pointer()
                    .child(self.trigger)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        change_open(!open, window, cx);
                    }),
            );
        if open {
            let dismiss = self.on_open_change;
            // The outside-click bounds include the trigger and its gap, so clicking the
            // trigger again closes it without a mouse-down/click reopen race.
            let popup = div()
                .when_some(self.right_trigger_width, |el, width| {
                    el.pl(px(width + self.gap))
                        .w(px(self.width + width + self.gap))
                })
                .when(
                    self.right_trigger_width.is_none() && !self.above_trigger,
                    |el| el.pt(px(self.trigger_height + self.gap)).w(px(self.width)),
                )
                .when(self.above_trigger, |el| {
                    el.pb(px(self.trigger_height + self.gap)).w(px(self.width))
                })
                .on_mouse_down_out(move |_, window, cx| {
                    if let Some(handler) = &dismiss {
                        handler(false, window, cx);
                    }
                })
                .child(
                    super::ThemeSurfaceExt::glass_overlay(
                        div()
                            .id("popover-content")
                            .debug_selector(|| "popover-content".into())
                            .occlude()
                            .p(px(self.padding)),
                        self.theme,
                        super::OverlaySurface::Popover,
                        false,
                    )
                    .text_color(rgb(p.text))
                    .text_size(px(12.))
                    .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                        .child(self.content),
                );
            root = root.child(
                deferred(
                    div()
                        .absolute()
                        .when(
                            self.right_trigger_width.is_some() || self.above_trigger,
                            |el| el.bottom_0().left_0(),
                        )
                        .when(
                            self.right_trigger_width.is_none() && !self.above_trigger,
                            |el| {
                                if self.align_left {
                                    el.top_0().left_0()
                                } else {
                                    el.top_0().right_0()
                                }
                            },
                        )
                        .w(px(self.width))
                        .child(
                            anchored()
                                .anchor(
                                    if self.right_trigger_width.is_some() || self.above_trigger {
                                        Anchor::BottomLeft
                                    } else {
                                        Anchor::TopLeft
                                    },
                                )
                                .snap_to_window_with_margin(px(8.))
                                .child(
                                    popup.with_animation(
                                        "popover-enter",
                                        Animation::new(std::time::Duration::from_millis(140))
                                            .with_easing(gpui::ease_out_quint()),
                                        |el, t| el.opacity(t),
                                    ),
                                ),
                        ),
                )
                .with_priority(20),
            );
        }
        root
    }
}
impl IntoElement for Popover {
    type Element = gpui::Stateful<gpui::Div>;
    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, px};
    struct AbovePopover;
    impl Render for AbovePopover {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .pl(px(80.))
                .pt(px(300.))
                .child(
                    Popover::new(
                        "project",
                        div().w(px(130.)).h(px(28.)).child("Project"),
                        div().h(px(80.)).child("Projects"),
                    )
                    .open(true)
                    .above_trigger()
                    .trigger_height(28.)
                    .width(280.),
                )
        }
    }
    #[gpui::test]
    fn above_menu_aligns_to_trigger_left_and_clears_the_button(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, _| AbovePopover);
        view.update(window, |_, cx| cx.notify());
        let trigger = window.debug_bounds("popover-trigger").unwrap();
        let menu = window.debug_bounds("popover-content").unwrap();
        assert_eq!(menu.left(), trigger.left());
        assert!(menu.bottom() <= trigger.top() - px(6.));
    }
}
