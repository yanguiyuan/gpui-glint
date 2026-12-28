use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, ElementId, InteractiveElement,
    IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, anchored, deferred,
    div, px, rgb,
};
use std::{cell::Cell, rc::Rc};

use super::{Button, ButtonKind, ButtonSize, PopupMenuEntry, popup_menu};

type OpenHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type ConfirmClickHandler = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static>;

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

/// Standardized confirmation popover built on [`Popover`]: title, optional muted metadata
/// and description lines, and right-aligned Cancel / Confirm action buttons.
pub struct ConfirmPopover {
    id: ElementId,
    trigger: AnyElement,
    open: bool,
    title: gpui::SharedString,
    meta: Option<gpui::SharedString>,
    description: Option<gpui::SharedString>,
    cancel_label: gpui::SharedString,
    confirm_label: gpui::SharedString,
    cancel_kind: ButtonKind,
    confirm_kind: ButtonKind,
    button_size: ButtonSize,
    content_debug_selector: Option<gpui::SharedString>,
    cancel_debug_selector: Option<gpui::SharedString>,
    confirm_debug_selector: Option<gpui::SharedString>,
    width: f32,
    trigger_height: f32,
    padding: f32,
    above_trigger: bool,
    align_left: bool,
    right_trigger_width: Option<f32>,
    theme: ThemePreset,
    on_open_change: Option<OpenHandler>,
    on_cancel: Option<ConfirmClickHandler>,
    on_confirm: Option<ConfirmClickHandler>,
}

impl ConfirmPopover {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        title: impl Into<gpui::SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            open: false,
            title: title.into(),
            meta: None,
            description: None,
            cancel_label: "取消".into(),
            confirm_label: "确认删除".into(),
            cancel_kind: ButtonKind::Plain,
            confirm_kind: ButtonKind::Danger,
            button_size: ButtonSize::Mini,
            content_debug_selector: None,
            cancel_debug_selector: None,
            confirm_debug_selector: None,
            width: 280.,
            trigger_height: 22.,
            padding: 16.,
            above_trigger: false,
            align_left: false,
            right_trigger_width: None,
            theme: ThemePreset::default(),
            on_open_change: None,
            on_cancel: None,
            on_confirm: None,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn meta(mut self, meta: impl Into<gpui::SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn description(mut self, description: impl Into<gpui::SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn cancel_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    pub fn confirm_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    pub fn cancel_kind(mut self, kind: ButtonKind) -> Self {
        self.cancel_kind = kind;
        self
    }

    pub fn confirm_kind(mut self, kind: ButtonKind) -> Self {
        self.confirm_kind = kind;
        self
    }

    pub fn button_size(mut self, size: ButtonSize) -> Self {
        self.button_size = size;
        self
    }

    pub fn content_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.content_debug_selector = Some(selector.into());
        self
    }

    pub fn cancel_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.cancel_debug_selector = Some(selector.into());
        self
    }

    pub fn confirm_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.confirm_debug_selector = Some(selector.into());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn trigger_height(mut self, height: f32) -> Self {
        self.trigger_height = height;
        self
    }

    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    pub fn above_trigger(mut self) -> Self {
        self.above_trigger = true;
        self.right_trigger_width = None;
        self
    }

    pub fn align_left(mut self) -> Self {
        self.align_left = true;
        self
    }

    pub fn right_of_trigger(mut self, width: f32) -> Self {
        self.right_trigger_width = Some(width);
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

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(Box::new(handler));
        self
    }

    pub fn on_confirm(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_confirm = Some(Box::new(handler));
        self
    }

    pub fn into_popover(self) -> Popover {
        let p = self.theme.palette();
        let on_open_change = self.on_open_change.clone();
        let on_cancel = self.on_cancel;
        let on_confirm = self.on_confirm;

        let mut cancel_btn = Button::new(self.cancel_label)
            .kind(self.cancel_kind)
            .size(self.button_size)
            .theme(self.theme)
            .render();
        if let Some(selector) = self.cancel_debug_selector {
            cancel_btn = cancel_btn.debug_selector(move || selector.to_string());
        }
        cancel_btn = cancel_btn.on_click(move |event, window, cx| {
            cx.stop_propagation();
            if let Some(handler) = &on_cancel {
                handler(event, window, cx);
            } else if let Some(toggle) = &on_open_change {
                toggle(false, window, cx);
            }
        });

        let mut confirm_btn = Button::new(self.confirm_label)
            .kind(self.confirm_kind)
            .size(self.button_size)
            .theme(self.theme)
            .render();
        if let Some(selector) = self.confirm_debug_selector {
            confirm_btn = confirm_btn.debug_selector(move || selector.to_string());
        }
        confirm_btn = confirm_btn.on_click(move |event, window, cx| {
            cx.stop_propagation();
            if let Some(handler) = &on_confirm {
                handler(event, window, cx);
            }
        });

        let mut content = div().flex().flex_col().gap_3();
        if let Some(selector) = self.content_debug_selector {
            content = content.debug_selector(move || selector.to_string());
        }
        content = content
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .when_some(self.meta, |col, meta| {
                col.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(meta),
                )
            })
            .when_some(self.description, |col, desc| {
                col.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(desc),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel_btn)
                    .child(confirm_btn),
            );

        let mut popover = Popover::new(self.id, self.trigger, content)
            .open(self.open)
            .width(self.width)
            .trigger_height(self.trigger_height)
            .padding(self.padding)
            .theme(self.theme);
        if self.above_trigger {
            popover = popover.above_trigger();
        }
        if self.align_left {
            popover = popover.align_left();
        }
        if let Some(right_w) = self.right_trigger_width {
            popover = popover.right_of_trigger(right_w);
        }
        if let Some(handler) = self.on_open_change {
            popover = popover.on_open_change(move |open, window, cx| handler(open, window, cx));
        }
        popover
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        self.into_popover().render()
    }
}

impl IntoElement for ConfirmPopover {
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

    struct ConfirmPopoverHost {
        open: bool,
        confirmed: usize,
        cancelled: usize,
    }

    impl Render for ConfirmPopoverHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak_toggle = cx.entity().downgrade();
            let weak_confirm = cx.entity().downgrade();
            div().size_full().pl(px(160.)).pt(px(80.)).child(
                ConfirmPopover::new(
                    "test-confirm-popover",
                    div().w(px(60.)).h(px(24.)).child("Delete"),
                    "确认删除此项？",
                )
                .description("删除后无法恢复。")
                .open(self.open)
                .cancel_debug_selector("cp-cancel")
                .confirm_debug_selector("cp-confirm")
                .on_open_change(move |open, _, cx| {
                    let _ = weak_toggle.update(cx, |this, cx| {
                        this.open = open;
                        if !open {
                            this.cancelled += 1;
                        }
                        cx.notify();
                    });
                })
                .on_confirm(move |_, _, cx| {
                    let _ = weak_confirm.update(cx, |this, cx| {
                        this.confirmed += 1;
                        this.open = false;
                        cx.notify();
                    });
                }),
            )
        }
    }

    #[gpui::test]
    fn confirm_popover_dispatches_confirm_and_cancel_callbacks(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, _| ConfirmPopoverHost {
            open: true,
            confirmed: 0,
            cancelled: 0,
        });
        window.run_until_parked();
        let cancel = window.debug_bounds("cp-cancel").unwrap();
        window.simulate_click(cancel.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, _| {
            assert!(!h.open);
            assert_eq!(h.cancelled, 1);
            assert_eq!(h.confirmed, 0);
        });

        host.update(window, |h, cx| {
            h.open = true;
            cx.notify();
        });
        window.run_until_parked();
        let confirm = window.debug_bounds("cp-confirm").unwrap();
        window.simulate_click(confirm.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, _| {
            assert!(!h.open);
            assert_eq!(h.confirmed, 1);
        });
    }
}
