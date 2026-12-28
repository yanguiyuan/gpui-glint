use crate::theme::{ThemePreset, WallpaperPattern};
use gpui::{Div, ObjectFit, ParentElement, RenderImage, Styled, StyledImage, div, img};
use image::{Frame, RgbaImage};
use std::sync::{Arc, OnceLock};

static CACHE: [OnceLock<Arc<RenderImage>>; ThemePreset::COUNT] =
    [const { OnceLock::new() }; ThemePreset::COUNT];

/// Soft wallpaper behind translucent materials. The artwork is rendered lazily
/// once per preset into a lock-free cache; solid IDE themes skip allocation.
///
/// Exposed so screens outside [`crate::components::AppLayout`] — a sign-in page,
/// for instance — can sit on the same backdrop as the workspace.
pub fn wallpaper(theme: ThemePreset) -> Div {
    if !theme.has_gradient_wallpaper() {
        return div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::rgb(theme.palette().canvas));
    }
    let image = CACHE[theme.index()].get_or_init(|| render(theme));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .child(img(image.clone()).size_full().object_fit(ObjectFit::Fill))
}

const WIDTH: u32 = 450;
const HEIGHT: u32 = 300;
const INV_U32_MAX: f32 = 1.0 / 4_294_967_296.0;

// The wallpaper fills the viewport. Sample the cached BGRA texture at the
// corner rather than painting a solid canvas color over the gradient.
pub(super) fn color_at(theme: ThemePreset, x: f32, y: f32) -> gpui::Rgba {
    let Some(bytes) = CACHE[theme.index()]
        .get()
        .and_then(|image| image.as_bytes(0))
    else {
        return gpui::rgb(theme.palette().canvas);
    };
    let x = ((x.clamp(0.0, 1.0) * WIDTH as f32) as u32).min(WIDTH - 1);
    let y = ((y.clamp(0.0, 1.0) * HEIGHT as f32) as u32).min(HEIGHT - 1);
    let i = ((y * WIDTH + x) * 4) as usize;
    gpui::rgb(u32::from_le_bytes([
        bytes[i],
        bytes[i + 1],
        bytes[i + 2],
        0,
    ]))
}

fn fields_for_pattern(pattern: WallpaperPattern) -> [(f32, f32, f32, f32); 4] {
    match pattern {
        WallpaperPattern::LiquidCaustics => [
            (0.14, 0.12, 0.34, 0.30),
            (0.84, 0.10, 0.32, 0.28),
            (0.76, 0.88, 0.36, 0.32),
            (0.18, 0.86, 0.30, 0.28),
        ],
        WallpaperPattern::TopAurora => [
            (0.12, 0.03, 0.28, 0.18),
            (0.44, 0.01, 0.30, 0.14),
            (0.88, 0.04, 0.26, 0.16),
            (0.04, 0.72, 0.18, 0.32),
        ],
        WallpaperPattern::CornerGlow => [
            (-0.01, 0.05, 0.22, 0.24),
            (0.98, -0.04, 0.20, 0.25),
            (0.86, 0.98, 0.25, 0.28),
            (0.05, 1.04, 0.21, 0.22),
        ],
    }
}

fn render(theme: ThemePreset) -> Arc<RenderImage> {
    let channels = |color: u32| {
        [
            ((color >> 16) & 255) as f32,
            ((color >> 8) & 255) as f32,
            (color & 255) as f32,
        ]
    };
    let base = channels(theme.palette().canvas);
    let colors = theme.wallpaper_colors().map(channels);
    let fields = fields_for_pattern(theme.wallpaper_pattern());
    let saturation = theme.chrome().wallpaper_saturation;

    // Separable 2D Gaussian: exp(-0.5 * (dx^2 + dy^2)) = exp(-0.5 * dx^2) * exp(-0.5 * dy^2).
    // Precomputing 1D tables replaces WIDTH * HEIGHT * 4 exp() calls with (WIDTH + HEIGHT) * 4.
    let mut wx = [[0.0f32; WIDTH as usize]; 4];
    let mut wy = [[0.0f32; HEIGHT as usize]; 4];
    let inv_w = 1.0 / WIDTH as f32;
    let inv_h = 1.0 / HEIGHT as f32;
    for (index, &(cx, cy, sx, sy)) in fields.iter().enumerate() {
        let inv_sx = 1.0 / sx;
        let inv_sy = 1.0 / sy;
        for x in 0..WIDTH as usize {
            let dx = (x as f32 * inv_w - cx) * inv_sx;
            wx[index][x] = (-0.5 * dx * dx).exp();
        }
        for y in 0..HEIGHT as usize {
            let dy = (y as f32 * inv_h - cy) * inv_sy;
            wy[index][y] = (-0.5 * dy * dy).exp();
        }
    }

    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT as usize {
        let row_base = y * WIDTH as usize;
        for x in 0..WIDTH as usize {
            let mut color = base;
            for index in (0..4).rev() {
                let alpha = wx[index][x] * wy[index][y];
                for channel in 0..3 {
                    color[channel] += (colors[index][channel] - color[channel]) * alpha;
                }
            }
            let luminance = color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722;
            let mut hash = (row_base + x) as u32;
            hash ^= hash >> 16;
            hash = hash.wrapping_mul(0x7feb352d);
            hash ^= hash >> 15;
            hash = hash.wrapping_mul(0x846ca68b);
            hash ^= hash >> 16;
            let dither = hash as f32 * INV_U32_MAX;
            let quantize = |channel: f32| {
                // Dither BEFORE 8-bit quantization to avoid contour banding.
                let value = luminance + (channel - luminance) * saturation;
                (value + dither).floor().clamp(0.0, 255.0) as u8
            };
            // GPUI RenderImage uses BGRA.
            pixels.extend([
                quantize(color[2]),
                quantize(color[1]),
                quantize(color[0]),
                255,
            ]);
        }
    }
    let image = RgbaImage::from_raw(WIDTH, HEIGHT, pixels).expect("wallpaper BGRA buffer");
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_themes_skip_texture_cache() {
        for theme in [
            ThemePreset::DarkIndigo,
            ThemePreset::DarkMidnight,
            ThemePreset::JetBrainsDark,
        ] {
            assert!(!theme.has_gradient_wallpaper());
            let _ = wallpaper(theme);
            assert!(
                CACHE[theme.index()].get().is_none(),
                "solid theme {} should not allocate wallpaper texture",
                theme.id()
            );
        }
    }

    #[test]
    fn separable_render_matches_dimensions_and_samples_corners() {
        let theme = ThemePreset::LiquidGlassLight;
        let _ = wallpaper(theme);
        let image = CACHE[theme.index()].get().expect("cached wallpaper");
        let bytes = image.as_bytes(0).expect("BGRA bytes");
        assert_eq!(bytes.len(), (WIDTH * HEIGHT * 4) as usize);

        // Out-of-range coordinates clamp safely instead of panicking.
        let _ = color_at(theme, -0.5, -0.5);
        let _ = color_at(theme, 0.0, 0.0);
        let _ = color_at(theme, 0.5, 0.5);
        let _ = color_at(theme, 1.5, 1.5);
    }
}
