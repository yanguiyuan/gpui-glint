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

const SIDEBAR_DURATION: std::time::Duration = std::time::Duration::from_millis(150);

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

#[derive(Default)]
struct SidebarTransition {
    last_visible: Option<bool>,
    generation: u64,
    started: Option<std::time::Instant>,
}

thread_local! {
    static SIDEBAR_TRANSITION: std::cell::RefCell<std::collections::HashMap<SharedString, SidebarTransition>> = Default::default();
}

impl SidebarTransition {
    fn active(&self) -> bool {
        self.started
            .is_some_and(|start| start.elapsed() < SIDEBAR_DURATION)
    }

    fn needs_content(&self, visible: bool) -> bool {
        visible || self.last_visible == Some(true) || self.active()
    }

    fn update(&mut self, visible: bool) -> Option<u64> {
        // The first render establishes visibility without animating.
        if self
            .last_visible
            .replace(visible)
            .is_some_and(|last| last != visible)
        {
            self.generation += 1;
            self.started = Some(std::time::Instant::now());
        }
        self.active().then_some(self.generation)
    }
}

/// A single workspace footer. The left side yields space to the right-hand
/// indicators, but neither side can push the other outside a narrow window.
pub struct WorkspaceStatusBar {
    left: AnyElement,
    right: AnyElement,
}

impl WorkspaceStatusBar {
    pub fn new(left: impl IntoElement, right: impl IntoElement) -> Self {
        Self {
            left: left.into_any_element(),
            right: right.into_any_element(),
        }
    }

    pub fn text(context: impl Into<SharedString>, status: impl Into<SharedString>) -> Self {
        Self::new(
            div().min_w_0().truncate().child(context.into()),
            div().min_w_0().truncate().child(status.into()),
        )
    }

    pub fn with_right_item(self, item: impl IntoElement) -> Self {
        Self::new(
            self.left,
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(self.right)
                .child(item),
        )
    }

    pub fn render(self, theme: ThemePreset) -> gpui::Div {
        let tokens = theme.tokens();
        div()
            .debug_selector(|| "workspace-status-bar".into())
            .w_full()
            .h(px(24.))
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
                    .overflow_hidden()
                    .child(self.left),
            )
            .child(
                div()
                    .max_w(gpui::relative(0.65))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(self.right),
            )
    }

    /// Reserve the footer outside the scrolling content and sidebar animation.
    pub fn below(self, body: impl IntoElement, theme: ThemePreset) -> gpui::Div {
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().w_full().flex_1().min_h_0().flex().child(body))
            .child(self.render(theme))
    }
}

/// Module-owned regions; the application host owns the outer window shell.
pub struct WorkspaceSlots {
    pub topbar: AnyElement,
    pub sidebar: AnyElement,
    pub content: AnyElement,
    pub status_bar: Option<WorkspaceStatusBar>,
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
    status_bar: Option<WorkspaceStatusBar>,
    navigation_rail_width: f32,
    sidebar_width: f32,
    sidebar_visible: bool,
    sidebar_resize_handle: Option<AnyElement>,
    content_manages_islands: bool,
    window_controls: bool,
    embedded: bool,
    outer_margins: Option<(bool, bool)>,
    topbar_height: f32,
    transition_key: SharedString,
    theme: ThemePreset,
}

#[cfg(test)]
const ISLAND_RADIUS: f32 = 10.;

// Below one diameter the two arcs would overlap. Finish the slide by
// fading the narrowest frame while keeping both left corners stationary.
#[cfg(test)]
fn island_reveal(full_width: f32, progress: f32) -> (f32, f32) {
    island_reveal_with_radius(full_width, progress, ISLAND_RADIUS)
}

fn island_reveal_with_radius(full_width: f32, progress: f32, radius: f32) -> (f32, f32) {
    let diameter = radius * 2.;
    let width = full_width * progress;
    (width.max(diameter), (width / diameter).min(1.))
}

/// Last child of a bordered island. GPUI clips descendants to a rectangle,
/// so opaque page backgrounds can otherwise extend past the curved border.
pub fn island_corners(theme: ThemePreset) -> impl IntoElement {
    island_mask(theme, false)
}

fn island_mask(theme: ThemePreset, over_content: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let bounds = bounds.dilate(px(1.));
            let viewport = window.viewport_size();
            let radius = theme.island_radius();
            let r = radius.min(f32::from(bounds.size.width.min(bounds.size.height)) / 2.);
            if r <= 0. {
                return;
            }
            for (corner, dx, dy) in [
                (bounds.origin, 1., 1.),
                (bounds.top_right(), -1., 1.),
                (bounds.bottom_left(), 1., -1.),
                (bounds.bottom_right(), -1., -1.),
            ] {
                let fill = if over_content && dx < 0. {
                    rgb(theme.palette().workspace)
                } else {
                    super::wallpaper::color_at(
                        theme,
                        corner.x / viewport.width,
                        corner.y / viewport.height,
                    )
                };
                let at = |x: f32, y: f32| point(corner.x + px(dx * x), corner.y + px(dy * y));
                let k = 0.552_284_8 * r;
                let mut path = PathBuilder::fill();
                path.move_to(corner);
                path.line_to(at(r, 0.));
                path.cubic_bezier_to(at(0., r), at(r - k, 0.), at(0., r - k));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, fill);
                }
            }
            // The shader interpolates RGB as well as alpha at the inner edge.
            // A transparent black fill would leave a dark fringe there.
            let border = theme.glass_line();
            window.paint_quad(
                gpui::outline(bounds, rgba(border), Default::default())
                    .background(rgba(border & 0xffffff00))
                    .corner_radii(px(r)),
            );
        },
    )
    .absolute()
    .inset_0()
}

impl AppLayout {
    /// Keep the outgoing content mounted through the last slide-out frame.
    /// The first hidden render precedes the transition starting in `render`.
    pub fn sidebar_needs_content(visible: bool) -> bool {
        Self::sidebar_needs_content_for("default", visible)
    }

    pub fn sidebar_needs_content_for(key: &str, visible: bool) -> bool {
        SIDEBAR_TRANSITION.with(|states| {
            states
                .borrow()
                .get(key)
                .is_some_and(|state| state.needs_content(visible))
                || visible
        })
    }

    pub fn from_slots(slots: WorkspaceSlots) -> Self {
        let mut layout = Self::new(slots.topbar, slots.sidebar, slots.content)
            .sidebar_width(slots.sidebar_width)
            .sidebar_visible(slots.sidebar_visible)
            .content_manages_islands(slots.content_manages_islands)
            .theme(slots.theme);
        layout.sidebar_resize_handle = slots.sidebar_resize_handle;
        layout.status_bar = slots.status_bar;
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
            status_bar: None,
            navigation_rail_width: 48.,
            sidebar_width: 248.,
            sidebar_visible: true,
            sidebar_resize_handle: None,
            content_manages_islands: false,
            window_controls: cfg!(target_os = "windows"),
            embedded: false,
            outer_margins: None,
            topbar_height: 42.,
            transition_key: "default".into(),
            theme: ThemePreset::default(),
        }
    }

    /// Renders transparently without painting an outer wallpaper layer, for
    /// embedding inside a host split-view container that paints one shared backdrop.
    pub fn embedded(mut self, embedded: bool) -> Self {
        self.embedded = embedded;
        self
    }

    /// Explicitly overrides left/right outer horizontal margins around the workspace.
    pub fn outer_margins(mut self, left: bool, right: bool) -> Self {
        self.outer_margins = Some((left, right));
        self
    }

    /// Sets the topbar height in pixels. Defaults to 42px.
    pub fn topbar_height(mut self, height: f32) -> Self {
        self.topbar_height = height.max(28.);
        self
    }

    /// Isolates sidebar slide transition state across concurrent windows and split panes.
    pub fn transition_key(mut self, key: impl Into<SharedString>) -> Self {
        self.transition_key = key.into();
        self
    }

    pub fn status_bar(mut self, bar: WorkspaceStatusBar) -> Self {
        self.status_bar = Some(bar);
        self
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
            .h(px(self.topbar_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().h_full().child(self.topbar))
            .when(self.window_controls && cfg!(target_os = "windows"), |bar| {
                bar.child(WindowControls(self.theme))
            });

        let chrome = self.theme.chrome();
        let is_islands = chrome.floating_islands;
        let island_radius = chrome.island_radius;
        let island_gap = chrome.island_gap;
        let has_rail = self.navigation_rail.is_some();
        let (margin_left, margin_right) = self.outer_margins.unwrap_or((!has_rail, true));
        let sidebar_width = self.sidebar_width;
        let transition_key = self.transition_key.clone();
        // A page without a sidebar has no outgoing content to animate.
        let transition = SIDEBAR_TRANSITION
            .with(|states| {
                states
                    .borrow_mut()
                    .entry(transition_key.clone())
                    .or_default()
                    .update(self.sidebar_visible)
            })
            .filter(|_| sidebar_width > 0.);
        let sliding_island = is_islands && transition.is_some();
        let round_bottom_left = !is_islands && self.status_bar.is_some();
        let sidebar = div()
            .relative()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .when(is_islands, |el| {
                super::ThemeSurfaceExt::island_surface_elevated(
                    el,
                    self.theme,
                    super::IslandSurface::Sidebar,
                )
            })
            .when(!is_islands, |el| {
                el.rounded_tl(px(if has_rail { 15. } else { 11. }))
                    .when(round_bottom_left || !has_rail, |el| {
                        el.rounded_bl(px(if has_rail { 15. } else { 11. }))
                    })
                    .border_r_1()
                    .border_color(if self.theme.is_dark() {
                        rgba(0xffffff14)
                    } else {
                        rgb(palette.border)
                    })
            })
            // Anchor the frame at the rail. Only its child slides, at the same
            // layout width as the fully open panel (minus the two borders).
            .child(if sliding_island {
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .h_full()
                    .w(px((sidebar_width - 2.).max(0.)))
                    .child(self.sidebar)
                    .into_any_element()
            } else {
                self.sidebar
            })
            .when(is_islands, |el| {
                el.child(island_mask(self.theme, transition.is_some()))
            });

        // While animating, keep the content at its current width and slide the
        // sidebar over its left edge so opening never flashes an empty gap or
        // stalls frame 0 reflowing a long document before the sidebar appears.
        let (inline_sidebar, overlay) = match transition {
            Some(generation) => {
                let showing = self.sidebar_visible;
                let overlay = if is_islands {
                    sidebar.absolute().top_0().left_0().shadow_md()
                } else {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(sidebar_width))
                        .when(!self.theme.is_dark(), |wrapper| {
                            wrapper.bg(rgb(palette.workspace))
                        })
                        .shadow_md()
                        .child(sidebar)
                };
                let overlay = overlay
                    .with_animation(
                        SharedString::from(format!(
                            "layout-sidebar-{transition_key}-{generation}"
                        )),
                        gpui::Animation::new(SIDEBAR_DURATION).with_easing(ease_out_cubic),
                        move |wrapper, t| {
                            let t = if showing { t } else { 1. - t };
                            if is_islands {
                                let (width, opacity) =
                                    island_reveal_with_radius(sidebar_width, t, island_radius);
                                wrapper.w(px(width)).opacity(opacity)
                            } else {
                                wrapper.left(px(-sidebar_width * (1. - t)))
                            }
                        },
                    )
                    .into_any_element();
                // Clip only the moving layer. Its negative left offset must never
                // paint over the navigation rail or intercept its pointer events.
                let viewport = div().absolute().inset_0().overflow_hidden().child(overlay);
                (None, Some(viewport))
            }
            None => (
                self.sidebar_visible.then(|| sidebar.into_any_element()),
                None,
            ),
        };

        let content_island = is_islands && !self.content_manages_islands;
        let content = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .when(content_island, |el| {
                super::ThemeSurfaceExt::island_surface_elevated(
                    el,
                    self.theme,
                    super::IslandSurface::Workspace,
                )
            })
            .child(self.content)
            .when(content_island, |el| el.child(island_corners(self.theme)));

        // GPUI's overflow_hidden clips to a rectangle rather than border_radius.
        // Paint the outer left spandrels in the canvas color so square child
        // backgrounds (such as sidebars with `p.panel`) cannot bleed outside the
        // 16px rounded corners on any page.
        let paint_left_corners = has_rail
            && !margin_left
            && !is_islands
            && (!self.theme.is_dark() || self.theme == ThemePreset::DarkMidnight);
        let corner_border = rgba(self.theme.glass_line());
        let corner_mask = |is_top: bool| {
            let fill = rgb(palette.canvas);
            let el = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                    if r <= 0. {
                        return;
                    }
                    let x0 = f32::from(bounds.origin.x);
                    let y0 = if is_top {
                        f32::from(bounds.origin.y)
                    } else {
                        f32::from(bounds.origin.y + bounds.size.height)
                    };
                    let dy = if is_top { 1. } else { -1. };
                    let k = 0.552_284_8 * r;
                    let mut path = PathBuilder::fill();
                    path.move_to(point(px(x0), px(y0)));
                    path.line_to(point(px(x0 + r), px(y0)));
                    path.cubic_bezier_to(
                        point(px(x0), px(y0 + dy * r)),
                        point(px(x0 + r - k), px(y0)),
                        point(px(x0), px(y0 + dy * (r - k))),
                    );
                    path.close();
                    if let Ok(built) = path.build() {
                        window.paint_path(built, fill);
                    }
                    let sr = (r - 0.5).max(0.);
                    let sk = 0.552_284_8 * sr;
                    let sx = x0 + 0.5;
                    let sy = y0 + dy * 0.5;
                    let mut stroke = PathBuilder::stroke(px(1.));
                    stroke.move_to(point(px(sx + sr), px(sy)));
                    stroke.cubic_bezier_to(
                        point(px(sx), px(sy + dy * sr)),
                        point(px(sx + sr - sk), px(sy)),
                        point(px(sx), px(sy + dy * (sr - sk))),
                    );
                    if let Ok(built) = stroke.build() {
                        window.paint_path(built, corner_border);
                    }
                },
            )
            .absolute()
            .left(px(-1.))
            .w(px(16.))
            .h(px(16.));
            if is_top {
                el.top(px(-1.))
            } else {
                el.bottom(px(-1.))
            }
        };
        let top_left_corner_mask = paint_left_corners.then(|| corner_mask(true));
        let bottom_left_corner_mask =
            (paint_left_corners && round_bottom_left).then(|| corner_mask(false));

        let mut island_seam_handle = None;
        let mut seam_overlay_handle = None;
        if self.sidebar_visible
            && transition.is_none()
            && let Some(handle) = self.sidebar_resize_handle
        {
            if is_islands {
                island_seam_handle = Some(
                    div()
                        .w(px(island_gap))
                        .h_full()
                        .py(px(island_gap))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(handle),
                );
            } else {
                seam_overlay_handle = Some(
                    div()
                        .absolute()
                        .left(px((sidebar_width - 3.).max(0.)))
                        .top_0()
                        .h_full()
                        .w(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(handle),
                );
            }
        }
        let use_island_gap = is_islands
            && self.sidebar_visible
            && island_seam_handle.is_none();

        let workspace = div()
            .relative()
            .flex_1()
            .h_full()
            .min_w_0()
            .flex()
            .when(is_islands, |el| {
                el.when(margin_left, |el| el.ml(px(island_gap)))
                    .when(margin_right, |el| el.mr(px(island_gap)))
                    .mb(px(if self.status_bar.is_some() {
                        0.
                    } else if self.content_manages_islands && !self.sidebar_visible {
                        2.
                    } else {
                        island_gap
                    }))
                    .when(use_island_gap, |el| el.gap(px(island_gap)))
            })
            .when(!is_islands, |el| {
                el.overflow_hidden()
                    .when(margin_left, |el| el.ml(px(6.)))
                    .when(margin_right, |el| el.mr(px(6.)))
                    .when(margin_left || margin_right, |el| {
                        el.rounded(px(12.))
                            .when(self.status_bar.is_none(), |el| el.mb(px(6.)))
                    })
                    .when(!margin_left && !margin_right, |el| {
                        el.when(has_rail, |el| {
                            el.rounded_tl(px(16.))
                                .when(round_bottom_left, |el| el.rounded_bl(px(16.)))
                        })
                        .when(!has_rail, |el| el.rounded(px(12.)))
                    })
                    .border_1()
                    .border_color(rgba(self.theme.glass_line()))
                    .bg(if self.theme.is_dark() && !self.theme.is_solid_ide_dark() {
                        rgba(0x00000000)
                    } else {
                        rgb(palette.workspace)
                    })
                    .when(!round_bottom_left, |el| el.shadow_md())
            })
            .children(inline_sidebar)
            .children(island_seam_handle)
            .child(content)
            .children(seam_overlay_handle)
            .children(overlay)
            .children(top_left_corner_mask)
            .children(bottom_left_corner_mask);

        let has_wallpaper = !self.embedded && self.theme.has_wallpaper();
        let mut body = div()
            .flex_1()
            .h(px(0.))
            .min_h_0()
            .flex()
            .bg(if has_wallpaper || self.embedded {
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
        body = if let Some(bar) = self.status_bar {
            body.child(bar.below(workspace, self.theme).flex_1())
        } else {
            body.child(workspace)
        };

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
            .bg(if self.embedded {
                rgba(0x00000000)
            } else {
                rgb(palette.canvas).into()
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    struct StatusLayout(ThemePreset);

    impl gpui::Render for StatusLayout {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let pane = |name: &'static str| div().size_full().debug_selector(move || name.into());
            AppLayout::new(div(), pane("sidebar"), pane("content"))
                .navigation_rail(pane("rail"))
                .navigation_rail_width(46.)
                .sidebar_width(150.)
                .status_bar(WorkspaceStatusBar::text("长标题".repeat(200), "42 行"))
                .theme(self.0)
        }
    }

    #[gpui::test]
    fn status_bar_spans_both_panes_without_covering_the_rail(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, _| StatusLayout(ThemePreset::Moonstone));
        for theme in [ThemePreset::Moonstone, ThemePreset::JetBrainsLight] {
            view.update(window, |view, cx| {
                view.0 = theme;
                cx.notify();
            });
            for width in [460., 1100.] {
                window.simulate_resize(gpui::size(px(width), px(640.)));
                window.run_until_parked();
                let bar = window.debug_bounds("workspace-status-bar").unwrap();
                let rail = window.debug_bounds("rail").unwrap();
                assert_eq!(bar.size.height, px(24.));
                assert_eq!(bar.bottom(), px(640.));
                assert_eq!(bar.origin.x, rail.right());
                assert_eq!(bar.right(), px(width));
                for pane in ["sidebar", "content"] {
                    let bounds = window.debug_bounds(pane).unwrap();
                    assert!(bounds.bottom() <= bar.origin.y);
                    assert!(bounds.size.height > px(550.));
                }
            }
        }
    }

    #[test]
    fn island_reveal_preserves_the_corner_diameter_until_invisible() {
        assert_eq!(island_reveal(260., 1.), (260., 1.));
        assert_eq!(island_reveal(260., 0.5), (130., 1.));
        assert_eq!(island_reveal(200., 0.05), (20., 0.5));
        assert_eq!(island_reveal(260., 0.), (20., 0.));
    }

    #[test]
    fn sidebar_content_survives_the_entire_slide_out() {
        let mut state = SidebarTransition::default();
        assert!(!state.needs_content(false));
        assert_eq!(state.update(true), None);
        assert!(state.needs_content(false));
        let closing = state.update(false);
        assert!(closing.is_some());
        assert!(state.needs_content(false));
        assert_eq!(state.update(false), closing);

        state.started = Some(std::time::Instant::now() - SIDEBAR_DURATION);
        assert!(!state.needs_content(false));
        assert_eq!(state.update(false), None);
        assert!(state.needs_content(true));
        assert_ne!(state.update(true), closing);
    }

    #[gpui::test]
    fn sidebar_resize_handle_sits_between_sidebar_and_content(cx: &mut gpui::TestAppContext) {
        struct ResizeLayout(ThemePreset);
        impl gpui::Render for ResizeLayout {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let pane = |name: &'static str| div().size_full().debug_selector(move || name.into());
                let handle = super::super::ResizableDivider::horizontal("layout-test-resize")
                    .debug_selector("layout-test-resize")
                    .overlay(true)
                    .thickness(6.)
                    .theme(self.0)
                    .render();
                AppLayout::new(div(), pane("sidebar"), pane("content"))
                    .navigation_rail(pane("rail"))
                    .navigation_rail_width(46.)
                    .sidebar_width(200.)
                    .sidebar_resize_handle(handle)
                    .theme(self.0)
            }
        }

        let (view, window) = cx.add_window_view(|_, _| ResizeLayout(ThemePreset::JetBrainsDark));
        window.simulate_resize(gpui::size(px(1000.), px(640.)));
        window.run_until_parked();
        let sidebar = window.debug_bounds("sidebar").unwrap();
        let handle = window.debug_bounds("layout-test-resize").unwrap();
        let content = window.debug_bounds("content").unwrap();
        assert!(handle.left() >= sidebar.right());
        assert!(handle.right() <= content.left());

        view.update(window, |view, cx| {
            view.0 = ThemePreset::Moonstone;
            cx.notify();
        });
        window.run_until_parked();
        let sidebar = window.debug_bounds("sidebar").unwrap();
        let handle = window.debug_bounds("layout-test-resize").unwrap();
        let content = window.debug_bounds("content").unwrap();
        assert!(handle.left() < sidebar.right());
        assert!(handle.right() > content.left());
    }

    #[test]
    fn sidebar_transitions_are_isolated_by_transition_key() {
        let key_main: SharedString = "test-iso-main".into();
        let key_popout: SharedString = "test-iso-popout".into();
        SIDEBAR_TRANSITION.with(|states| {
            let mut map = states.borrow_mut();
            // First render establishes baseline with no animation.
            assert!(map.entry(key_main.clone()).or_default().update(false).is_none());
            assert!(map.entry(key_popout.clone()).or_default().update(true).is_none());
            // Interleaved renders must not trigger a spurious transition on either surface.
            assert!(map.entry(key_main.clone()).or_default().update(false).is_none());
            assert!(map.entry(key_popout.clone()).or_default().update(true).is_none());
            assert!(map.entry(key_main.clone()).or_default().update(false).is_none());
            assert!(map.entry(key_popout.clone()).or_default().update(true).is_none());
            // Real visibility change on one key only animates that key.
            assert!(map.entry(key_popout.clone()).or_default().update(false).is_some());
            assert!(map.entry(key_main.clone()).or_default().update(false).is_none());
            map.remove(&key_main);
            map.remove(&key_popout);
        });
    }

    #[gpui::test]
    fn layout_without_rail_uses_symmetric_horizontal_padding(cx: &mut gpui::TestAppContext) {
        struct NoRailLayout(ThemePreset);
        impl gpui::Render for NoRailLayout {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let pane = |name: &'static str| div().size_full().debug_selector(move || name.into());
                AppLayout::new(div(), pane("sidebar"), pane("content"))
                    .sidebar_width(200.)
                    .theme(self.0)
            }
        }
        for theme in [ThemePreset::JetBrainsLight, ThemePreset::Moonstone] {
            let (_, window) = cx.add_window_view(|_, _| NoRailLayout(theme));
            window.simulate_resize(gpui::size(px(1000.), px(640.)));
            window.run_until_parked();
            let sidebar = window.debug_bounds("sidebar").unwrap();
            let content = window.debug_bounds("content").unwrap();
            let right_gap = px(1000.) - content.right();
            assert!(
                sidebar.left() >= px(6.),
                "expected left padding >= 6px for {theme:?}, got {:?}",
                sidebar.left()
            );
            assert!(
                (f32::from(sidebar.left()) - f32::from(right_gap)).abs() <= 2.0,
                "expected symmetric horizontal padding for {theme:?}: left={:?}, right={:?}",
                sidebar.left(),
                right_gap
            );
        }
    }

    #[gpui::test]
    fn explicit_outer_margins_override_defaults(cx: &mut gpui::TestAppContext) {
        struct SplitEmbedded(bool, bool);
        impl gpui::Render for SplitEmbedded {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                AppLayout::new(
                    div(),
                    div().size_full().debug_selector(|| "sb".into()),
                    div().size_full().debug_selector(|| "ct".into()),
                )
                .embedded(true)
                .outer_margins(self.0, self.1)
                .topbar_height(36.)
                .sidebar_width(200.)
                .theme(ThemePreset::JetBrainsLight)
            }
        }
        let (_, window) = cx.add_window_view(|_, _| SplitEmbedded(false, false));
        window.simulate_resize(gpui::size(px(800.), px(600.)));
        window.run_until_parked();
        assert!(window.debug_bounds("sb").unwrap().left() <= px(2.));
        assert!(px(800.) - window.debug_bounds("ct").unwrap().right() <= px(2.));
        assert!((f32::from(window.debug_bounds("sb").unwrap().top()) - 36.0).abs() <= 1.0);
    }

    #[gpui::test]
    fn liquid_glass_layout_renders_status_bar_margins_and_resize_seam(
        cx: &mut gpui::TestAppContext,
    ) {
        struct GlassLayout(ThemePreset);
        impl gpui::Render for GlassLayout {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let pane = |name: &'static str| div().size_full().debug_selector(move || name.into());
                let handle = super::super::ResizableDivider::horizontal("glass-test-resize")
                    .debug_selector("glass-test-resize")
                    .overlay(true)
                    .thickness(6.)
                    .theme(self.0)
                    .render();
                AppLayout::new(div(), pane("sidebar"), pane("content"))
                    .sidebar_width(200.)
                    .sidebar_resize_handle(handle)
                    .status_bar(WorkspaceStatusBar::text("Liquid Glass", "Ready"))
                    .theme(self.0)
            }
        }
        for theme in [ThemePreset::LiquidGlassLight, ThemePreset::LiquidGlassDark] {
            let (_, window) = cx.add_window_view(|_, _| GlassLayout(theme));
            window.simulate_resize(gpui::size(px(1000.), px(640.)));
            window.run_until_parked();
            let bar = window.debug_bounds("workspace-status-bar").unwrap();
            let sidebar = window.debug_bounds("sidebar").unwrap();
            let handle = window.debug_bounds("glass-test-resize").unwrap();
            let content = window.debug_bounds("content").unwrap();
            let right_gap = px(1000.) - content.right();
            assert_eq!(bar.size.height, px(24.));
            assert_eq!(bar.bottom(), px(640.));
            assert!(sidebar.bottom() <= bar.origin.y);
            assert!(content.bottom() <= bar.origin.y);
            assert!(sidebar.left() >= px(8.));
            assert!((f32::from(sidebar.left()) - f32::from(right_gap)).abs() <= 2.0);
            assert!(handle.left() >= sidebar.right());
            assert!(handle.right() <= content.left());
        }
    }
}
