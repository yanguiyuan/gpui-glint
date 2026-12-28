use super::{Icon, IconButton, IslandSurface, ThemeSurfaceExt};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

type CloseHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// Placement edge for a [`SideDrawer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideDrawerPlacement {
    /// Right-edge drawer (docked or floating overlay via [`SideDrawer::floating_top`]).
    Right,
    /// Bottom-edge drawer (e.g. notifications, problems, test runner).
    Bottom,
}

/// Non-modal side or bottom drawer shell with a consistent header (title, optional subtitle,
/// optional trailing actions, and close button), body slot, and optional footer bar.
pub struct SideDrawer {
    id: ElementId,
    placement: SideDrawerPlacement,
    title: SharedString,
    subtitle: Option<SharedString>,
    header_extras: Vec<AnyElement>,
    header_actions: Vec<AnyElement>,
    body: Option<AnyElement>,
    footer: Option<AnyElement>,
    width: f32,
    height: f32,
    floating_top: Option<f32>,
    debug_selector: Option<SharedString>,
    close_tooltip: SharedString,
    close_debug_selector: Option<SharedString>,
    theme: ThemePreset,
    on_close: Option<CloseHandler>,
}

impl SideDrawer {
    pub fn right(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            placement: SideDrawerPlacement::Right,
            title: title.into(),
            subtitle: None,
            header_extras: Vec::new(),
            header_actions: Vec::new(),
            body: None,
            footer: None,
            width: 420.,
            height: 240.,
            floating_top: None,
            debug_selector: None,
            close_tooltip: "关闭".into(),
            close_debug_selector: None,
            theme: ThemePreset::default(),
            on_close: None,
        }
    }

    pub fn bottom(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            placement: SideDrawerPlacement::Bottom,
            ..Self::right(id, title)
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn header_extra(mut self, extra: impl IntoElement) -> Self {
        self.header_extras.push(extra.into_any_element());
        self
    }

    pub fn header_action(mut self, action: impl IntoElement) -> Self {
        self.header_actions.push(action.into_any_element());
        self
    }

    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Width in pixels for [`SideDrawerPlacement::Right`]. Default: `420.0`.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(200.);
        self
    }

    /// Height in pixels for [`SideDrawerPlacement::Bottom`]. Default: `240.0`.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(120.);
        self
    }

    /// Positions a right drawer as a floating overlay anchored at `top` px below the topbar.
    pub fn floating_top(mut self, top: f32) -> Self {
        self.floating_top = Some(top.max(0.));
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn close_tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.close_tooltip = tooltip.into();
        self
    }

    pub fn close_debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.close_debug_selector = Some(selector.into());
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let t = self.theme.tokens();
        let islands = self.theme.uses_floating_islands();
        let on_close = self.on_close;

        let mut trailing = div().flex().items_center().gap_1p5();
        for action in self.header_actions {
            trailing = trailing.child(action);
        }
        if let Some(close_cb) = on_close {
            let mut close_btn = IconButton::new(Icon::Close, self.close_tooltip)
                .plain()
                .theme(self.theme)
                .render();
            if let Some(selector) = self.close_debug_selector {
                close_btn = close_btn.debug_selector(move || selector.to_string());
            }
            trailing = trailing.child(close_btn.on_click(move |_, window, cx| {
                close_cb(window, cx);
            }));
        }

        let header = match self.placement {
            SideDrawerPlacement::Right => div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(rgb(t.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child(self.title),
                        )
                        .when_some(self.subtitle, |col, sub| {
                            col.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(t.text_muted))
                                    .child(sub),
                            )
                        }),
                )
                .child(trailing),
            SideDrawerPlacement::Bottom => div()
                .h(px(30.))
                .px_3()
                .border_b_1()
                .border_color(rgb(t.border_subtle))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child(self.title),
                        )
                        .when_some(self.subtitle, |row, sub| {
                            row.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_muted))
                                    .child(sub),
                            )
                        })
                        .children(self.header_extras),
                )
                .child(trailing),
        };

        let mut root = div().id(self.id).flex().flex_col();
        if let Some(selector) = self.debug_selector {
            root = root.debug_selector(move || selector.to_string());
        }

        root = match self.placement {
            SideDrawerPlacement::Right => {
                let r = root
                    .w(px(self.width))
                    .max_w_full()
                    .bg(rgb(t.surface))
                    .border_l_1()
                    .border_color(rgb(t.border));
                if let Some(top) = self.floating_top {
                    r.absolute()
                        .top(px(top))
                        .right_0()
                        .bottom_0()
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                } else {
                    r.h_full().flex_shrink_0()
                }
            }
            SideDrawerPlacement::Bottom => root
                .relative()
                .flex_shrink_0()
                .h(px(self.height))
                .when(islands, |el| {
                    el.mt(px(self.theme.island_gap()))
                        .island_surface(self.theme, IslandSurface::Panel)
                })
                .when(!islands, |el| {
                    el.bg(rgb(t.surface)).border_t_1().border_color(rgb(t.border))
                }),
        };

        root.child(header)
            .when_some(self.body, |el, body| el.child(body))
            .when_some(self.footer, |el, footer| el.child(footer))
            .when(
                self.placement == SideDrawerPlacement::Bottom && islands,
                |el| el.child(super::island_corners(self.theme)),
            )
    }
}

impl IntoElement for SideDrawer {
    type Element = gpui::Stateful<gpui::Div>;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render};

    struct DrawerHost {
        closed: usize,
    }

    impl Render for DrawerHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak = cx.entity().downgrade();
            div().size_full().flex().flex_col().child(
                SideDrawer::right("test-drawer", "连接详情")
                    .subtitle("草稿自动保留")
                    .width(360.)
                    .debug_selector("test-drawer-root")
                    .close_debug_selector("test-drawer-close")
                    .on_close(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.closed += 1;
                            cx.notify();
                        });
                    })
                    .body(div().flex_1().child("body"))
                    .footer(div().p_2().child("footer")),
            )
        }
    }

    #[gpui::test]
    fn side_drawer_renders_and_dispatches_close(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, _| DrawerHost { closed: 0 });
        window.run_until_parked();
        assert!(window.debug_bounds("test-drawer-root").is_some());
        let close = window.debug_bounds("test-drawer-close").unwrap();
        window.simulate_click(close.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, _| assert_eq!(h.closed, 1));
    }
}
