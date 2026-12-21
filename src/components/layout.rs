use crate::theme::ThemePreset;
use gpui::{
    AnimationExt as _, AnyElement, App, InteractiveElement, IntoElement, MouseButton,
    ParentElement, PathBuilder, RenderOnce, SharedString, Styled, Window, WindowControlArea,
    canvas, div, point, prelude::FluentBuilder, px, rgb, rgba,
};

/// A flexible titlebar spacer with native Windows dragging and double-click maximize.
/// Place it between controls rather than wrapping interactive children in a drag area.
pub fn window_drag_region() -> gpui::Div {
    div()
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
        .when(!cfg!(target_os = "windows"), |region| {
            region.on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
        })
}

#[derive(IntoElement)]
struct WindowControls(ThemePreset);

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let palette = self.0.palette();
        let maximized = window.is_maximized();
        let mut controls = div().h_full().flex().flex_shrink_0();
        for (id, area) in [
            ("glint-window-minimize", WindowControlArea::Min),
            ("glint-window-maximize", WindowControlArea::Max),
            ("glint-window-close", WindowControlArea::Close),
        ] {
            let close = area == WindowControlArea::Close;
            let symbol = match area {
                WindowControlArea::Min => div()
                    .w(px(10.))
                    .h(px(1.))
                    .bg(rgb(palette.text))
                    .into_any_element(),
                WindowControlArea::Max => div()
                    .relative()
                    .size(px(10.))
                    .when(maximized, |icon| {
                        icon.child(
                            div()
                                .absolute()
                                .left(px(2.))
                                .top(px(-2.))
                                .size(px(8.))
                                .border_1()
                                .border_color(rgb(palette.text)),
                        )
                    })
                    .child(
                        div()
                            .relative()
                            .size(px(10.))
                            .border_1()
                            .border_color(rgb(palette.text))
                            .bg(rgb(palette.canvas)),
                    )
                    .into_any_element(),
                _ => super::Icon::Close.render(14.).into_any_element(),
            };
            controls = controls.child(
                div()
                    .id(id)
                    .w(px(46.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(palette.text))
                    .window_control_area(area)
                    .hover(move |style| {
                        if close {
                            style.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
                        } else {
                            style.bg(rgb(palette.surface))
                        }
                    })
                    .child(symbol),
            );
        }
        controls
    }
}

/// Module-owned regions; the application host owns the outer window shell.
const SIDEBAR_DURATION: std::time::Duration = std::time::Duration::from_millis(200);

#[derive(Default)]
struct SidebarTransition {
    last_visible: Option<bool>,
    generation: u64,
    started: Option<std::time::Instant>,
}

thread_local! {
    static SIDEBAR_TRANSITION: std::cell::RefCell<SidebarTransition> = Default::default();
}

/// Tracks sidebar visibility across renders so toggling slides it open or
/// closed. Returns the transition generation and its remaining time while one
/// is running. The first render never animates.
fn sidebar_transition(visible: bool) -> Option<(u64, std::time::Duration)> {
    SIDEBAR_TRANSITION.with(|state| {
        let mut state = state.borrow_mut();
        match state.last_visible {
            None => state.last_visible = Some(visible),
            Some(last) if last != visible => {
                state.last_visible = Some(visible);
                state.generation += 1;
                state.started = Some(std::time::Instant::now());
            }
            _ => {}
        }
        let elapsed = state.started?.elapsed();
        (elapsed < SIDEBAR_DURATION).then(|| (state.generation, SIDEBAR_DURATION - elapsed))
    })
}

pub struct WorkspaceSlots {
    pub topbar: AnyElement,
    pub sidebar: AnyElement,
    pub content: AnyElement,
    pub sidebar_width: f32,
    pub sidebar_visible: bool,
    pub sidebar_resize_handle: Option<AnyElement>,
    pub content_manages_islands: bool,
    pub theme: ThemePreset,
}

pub type ShellRenderer = std::rc::Rc<dyn Fn(WorkspaceSlots) -> AnyElement>;

/// A full-window shell with a topbar, outer navigation rail, and workspace.
/// The sidebar and content share a rounded panel and a resizable divider.
pub struct AppLayout {
    topbar: AnyElement,
    navigation_rail: Option<AnyElement>,
    sidebar: AnyElement,
    content: AnyElement,
    navigation_rail_width: f32,
    sidebar_width: f32,
    sidebar_visible: bool,
    sidebar_resize_handle: Option<AnyElement>,
    content_manages_islands: bool,
    window_controls: bool,
    theme: ThemePreset,
}

impl AppLayout {
    pub fn from_slots(slots: WorkspaceSlots) -> Self {
        let mut layout = Self::new(slots.topbar, slots.sidebar, slots.content)
            .sidebar_width(slots.sidebar_width)
            .sidebar_visible(slots.sidebar_visible)
            .content_manages_islands(slots.content_manages_islands)
            .theme(slots.theme);
        layout.sidebar_resize_handle = slots.sidebar_resize_handle;
        layout
    }
    /// Creates the shell from its three content regions.
    pub fn new(
        topbar: impl IntoElement,
        sidebar: impl IntoElement,
        content: impl IntoElement,
    ) -> Self {
        Self {
            topbar: topbar.into_any_element(),
            navigation_rail: None,
            sidebar: sidebar.into_any_element(),
            content: content.into_any_element(),
            navigation_rail_width: 48.,
            sidebar_width: 248.,
            sidebar_visible: true,
            sidebar_resize_handle: None,
            content_manages_islands: false,
            window_controls: cfg!(target_os = "windows"),
            theme: ThemePreset::default(),
        }
    }

    /// Adds the narrow navigation rail outside the sidebar/content panel.
    pub fn navigation_rail(mut self, rail: impl IntoElement) -> Self {
        self.navigation_rail = Some(rail.into_any_element());
        self
    }

    /// Sets the width of the outer navigation rail in pixels. Defaults to 48px.
    pub fn navigation_rail_width(mut self, width: f32) -> Self {
        self.navigation_rail_width = width.max(0.);
        self
    }

    /// Sets the width of the sidebar in pixels. Defaults to 248px.
    pub fn sidebar_width(mut self, width: f32) -> Self {
        self.sidebar_width = width.max(0.);
        self
    }

    /// Adds a resize handle over the sidebar's right edge. The host owns drag state and width.
    pub fn sidebar_resize_handle(mut self, handle: impl IntoElement) -> Self {
        self.sidebar_resize_handle = Some(handle.into_any_element());
        self
    }

    /// Shows or hides the sidebar, allowing content to fill the workspace when hidden.
    pub fn sidebar_visible(mut self, visible: bool) -> Self {
        self.sidebar_visible = visible;
        self
    }

    /// Marks that `content` renders its own JetBrains Islands cards and seams internally,
    /// skipping the outer content island wrapper in JetBrains Islands themes.
    pub fn content_manages_islands(mut self, manages: bool) -> Self {
        self.content_manages_islands = manages;
        self
    }

    /// Applies a Glint UI surface palette to the outer shell.
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    /// Shows native Windows caption controls. Enabled on Windows by default.
    /// Disable for embedded layout previews or windows with a system titlebar.
    pub fn window_controls(mut self, visible: bool) -> Self {
        self.window_controls = visible;
        self
    }

    pub fn render(self) -> gpui::Div {
        let palette = self.theme.palette();
        let topbar = div()
            .w_full()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().h_full().child(self.topbar))
            .when(self.window_controls && cfg!(target_os = "windows"), |bar| {
                bar.child(WindowControls(self.theme))
            });

        let is_jetbrains_islands = self.theme.is_jetbrains_islands();
        let sidebar = div()
            .relative()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .when(is_jetbrains_islands, |el| {
                el.rounded(px(10.))
                    .bg(rgb(palette.panel))
                    .border_1()
                    .border_color(rgba(self.theme.glass_line()))
            })
            .when(!is_jetbrains_islands, |el| {
                el.rounded_tl(px(15.))
                    .border_r_1()
                    .border_color(if self.theme.is_dark() {
                        rgba(0xffffff14)
                    } else {
                        rgb(palette.border)
                    })
            })
            .child(self.sidebar)
            .when_some(self.sidebar_resize_handle, |sidebar, handle| {
                sidebar.child(
                    div()
                        .absolute()
                        .right_0()
                        .top_0()
                        .h_full()
                        .w(px(6.))
                        .child(handle),
                )
            });

        let transition = sidebar_transition(self.sidebar_visible);
        let sidebar_width = self.sidebar_width;
        // While animating, the content jumps once to its final width and the
        // sidebar slides over it, so a long document reflows one time instead of
        // on every animation frame.
        let (inline_sidebar, space, overlay) = match transition {
            Some((generation, remaining)) => {
                let showing = self.sidebar_visible;
                let overlay = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(sidebar_width))
                    .when(!self.theme.is_dark(), |wrapper| {
                        wrapper.bg(rgb(palette.workspace))
                    })
                    .child(sidebar)
                    .with_animation(
                        SharedString::from(format!("layout-sidebar-{generation}")),
                        gpui::Animation::new(remaining).with_easing(gpui::ease_in_out),
                        move |wrapper, t| {
                            let t = if showing { t } else { 1. - t };
                            wrapper.left(px(-sidebar_width * (1. - t)))
                        },
                    )
                    .into_any_element();
                let space = showing.then(|| {
                    div()
                        .w(px(sidebar_width))
                        .h_full()
                        .flex_shrink_0()
                        .into_any_element()
                });
                (None, space, Some(overlay))
            }
            None => (
                self.sidebar_visible.then(|| sidebar.into_any_element()),
                None,
                None,
            ),
        };

        let content = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .when(is_jetbrains_islands && !self.content_manages_islands, |el| {
                el.rounded(px(10.))
                    .bg(rgb(palette.workspace))
                    .border_1()
                    .border_color(rgba(self.theme.glass_line()))
            })
            .child(self.content);

        // GPUI's overflow_hidden clips to a rectangle rather than border_radius.
        // Paint the outer top-left spandrel in the canvas color so square child
        // backgrounds (such as sidebars with `p.panel`) cannot bleed outside the
        // 16px rounded corner on any page.
        let top_left_corner_mask = (!is_jetbrains_islands
            && (!self.theme.is_dark() || self.theme == ThemePreset::DarkMidnight))
            .then(|| {
                let fill = rgb(palette.canvas);
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                        if r <= 0. {
                            return;
                        }
                        let x0 = f32::from(bounds.origin.x);
                        let y0 = f32::from(bounds.origin.y);
                        let k = 0.552_284_8 * r;
                        let mut path = PathBuilder::fill();
                        path.move_to(point(px(x0), px(y0)));
                        path.line_to(point(px(x0 + r), px(y0)));
                        path.cubic_bezier_to(
                            point(px(x0), px(y0 + r)),
                            point(px(x0 + r - k), px(y0)),
                            point(px(x0), px(y0 + r - k)),
                        );
                        path.close();
                        if let Ok(built) = path.build() {
                            window.paint_path(built, fill);
                        }
                    },
                )
                .absolute()
                .top(px(-1.))
                .left(px(-1.))
                .w(px(16.))
                .h(px(16.))
            });

        let workspace = div()
            .relative()
            .flex_1()
            .h_full()
            .min_w_0()
            .flex()
            .when(is_jetbrains_islands, |el| {
                el.mr(px(6.))
                    .mb(px(if self.content_manages_islands && !self.sidebar_visible {
                        2.
                    } else {
                        6.
                    }))
                    .when(self.sidebar_visible, |el| el.gap(px(6.)))
            })
            .when(!is_jetbrains_islands, |el| {
                el.overflow_hidden()
                    .rounded_tl(px(16.))
                    .border_1()
                    .border_color(rgba(self.theme.glass_line()))
                    .bg(if self.theme.is_dark() && !self.theme.is_solid_ide_dark() {
                        rgba(0x00000000)
                    } else {
                        rgb(palette.workspace)
                    })
                    .shadow_md()
            })
            .children(inline_sidebar)
            .children(space)
            .child(content)
            .children(overlay)
            .children(top_left_corner_mask);

        let has_wallpaper = self.theme.is_dark() || self.theme == ThemePreset::JetBrainsLight;
        let mut body = div()
            .flex_1()
            .h(px(0.))
            .min_h_0()
            .flex()
            .bg(if has_wallpaper {
                rgba(0x00000000)
            } else {
                rgb(palette.canvas)
            });

        if let Some(rail) = self.navigation_rail {
            body = body.child(
                div()
                    .w(px(self.navigation_rail_width))
                    .h_full()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(rail),
            );
        }
        body = body.child(workspace);

        div()
            .relative()
            .when(has_wallpaper, |root| {
                root.child(super::wallpaper::wallpaper(self.theme))
            })
            .text_color(rgb(palette.text))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(palette.canvas))
            .child(topbar)
            .child(body)
    }
}

impl IntoElement for AppLayout {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}
