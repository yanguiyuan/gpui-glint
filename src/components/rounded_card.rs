//! Rounded container primitive that prevents GPUI's rectangle-only `overflow_hidden()`
//! from letting opaque square child backgrounds bleed across rounded corners and borders.

use crate::theme::ThemePreset;
use gpui::{
    AnyElement, IntoElement, ParentElement, PathBuilder, RenderOnce, Styled, Window, canvas, div,
    point, prelude::FluentBuilder as _, px, rgb, rgba,
};

#[inline]
fn rgb_to_rgba(color: u32) -> u32 {
    (color << 8) | 0xff
}

/// Overlay placed as the **last child** of a `relative()` rounded container.
///
/// GPUI's `overflow_hidden()` clips to an axis-aligned rectangle rather than `border_radius`,
/// so opaque square children (e.g. headers, `CodeCard`, `DataTable`, hover rows) can bleed
/// over curved borders and produce notched/jagged corners. This overlay masks the four outer
/// corner spandrels with `outer_bg` and optionally repaints a crisp anti-aliased 1px rounded
/// border on top without intercepting pointer events.
pub fn rounded_corners_mask(
    radius: f32,
    outer_bg: u32,
    border_rgba: Option<u32>,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let bounds = bounds.dilate(px(1.));
            let r = radius.min(f32::from(bounds.size.width.min(bounds.size.height)) / 2.);
            if r <= 0. {
                return;
            }
            let fill = rgb(outer_bg);
            let k = 0.552_284_8 * r;
            for (corner, dx, dy) in [
                (bounds.origin, 1., 1.),
                (bounds.top_right(), -1., 1.),
                (bounds.bottom_left(), 1., -1.),
                (bounds.bottom_right(), -1., -1.),
            ] {
                let at = |x: f32, y: f32| point(corner.x + px(dx * x), corner.y + px(dy * y));
                let mut path = PathBuilder::fill();
                path.move_to(corner);
                path.line_to(at(r, 0.));
                path.cubic_bezier_to(at(0., r), at(r - k, 0.), at(0., r - k));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, fill);
                }
            }
            if let Some(border) = border_rgba {
                // Keep matching RGB with zero alpha on the fill so the quad shader
                // does not interpolate a dark fringe along the inner border edge.
                window.paint_quad(
                    gpui::outline(bounds, rgba(border), Default::default())
                        .background(rgba(border & 0xffffff00))
                        .corner_radii(px(r)),
                );
            }
        },
    )
    .absolute()
    .inset_0()
}

/// A rounded bordered card that guarantees clean anti-aliased corners regardless of child
/// backgrounds by appending [`rounded_corners_mask`] on top of its children.
#[derive(IntoElement)]
pub struct RoundedCard {
    theme: Option<ThemePreset>,
    radius: f32,
    bg: Option<u32>,
    outer_bg: Option<u32>,
    border_color: Option<u32>,
    borderless: bool,
    flex_shrink_0: bool,
    children: Vec<AnyElement>,
}

impl Default for RoundedCard {
    fn default() -> Self {
        Self::new()
    }
}

impl RoundedCard {
    pub fn new() -> Self {
        Self {
            theme: None,
            radius: 8.,
            bg: None,
            outer_bg: None,
            border_color: None,
            borderless: false,
            flex_shrink_0: true,
            children: Vec::new(),
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.);
        self
    }

    /// Card interior background color (RGB hex, defaults to `tokens.surface`).
    pub fn bg(mut self, color: u32) -> Self {
        self.bg = Some(color);
        self
    }

    /// Surrounding parent background color used to mask the 4 outer corner spandrels
    /// (RGB hex, defaults to `tokens.canvas`).
    pub fn outer_bg(mut self, color: u32) -> Self {
        self.outer_bg = Some(color);
        self
    }

    /// Border color (RGB hex, defaults to `tokens.border_subtle`).
    pub fn border_color(mut self, color: u32) -> Self {
        self.border_color = Some(color);
        self.borderless = false;
        self
    }

    pub fn borderless(mut self) -> Self {
        self.borderless = true;
        self
    }

    /// Allow the card to shrink inside flex layouts (default is `flex_shrink_0`).
    pub fn shrinkable(mut self) -> Self {
        self.flex_shrink_0 = false;
        self
    }
}

impl ParentElement for RoundedCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for RoundedCard {
    fn render(self, _window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let tokens = crate::theme::resolve_theme(self.theme, cx).tokens();
        let bg = self.bg.unwrap_or(tokens.surface);
        let outer_bg = self.outer_bg.unwrap_or(tokens.canvas);
        let border = (!self.borderless).then(|| self.border_color.unwrap_or(tokens.border_subtle));

        div()
            .relative()
            .flex()
            .flex_col()
            .when(self.flex_shrink_0, |el| el.flex_shrink_0())
            .rounded(px(self.radius))
            .bg(rgb(bg))
            .when_some(border, |el, color| el.border_1().border_color(rgb(color)))
            .overflow_hidden()
            .children(self.children)
            .child(rounded_corners_mask(
                self.radius,
                outer_bg,
                border.map(rgb_to_rgba),
            ))
    }
}
