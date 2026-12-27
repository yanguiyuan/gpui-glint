use super::code::{CodeColors, DiffBridgeColors, DiffColors};
use super::palette::{ThemePalette, ThemeTokens};

/// Ambient wallpaper field layout behind translucent chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperPattern {
    CornerGlow,
    TopAurora,
    LiquidCaustics,
}

/// Declarative chrome, material, radius, blur, and wallpaper behavior for a theme preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeChrome {
    pub jetbrains_islands: bool,
    pub liquid_glass: bool,
    pub floating_islands: bool,
    pub solid_ide_dark: bool,
    pub has_wallpaper: bool,
    pub glass_blur: bool,
    pub island_radius: f32,
    pub island_gap: f32,
    pub control_radius: f32,
    pub island_blur: f32,
    pub sidebar_blur: f32,
    pub overlay_blur: f32,
    pub panel_material: u32,
    pub workspace_material: u32,
    pub menu_material: u32,
    pub glass_line: u32,
    pub rim_highlight: u32,
    pub shadow_color: u32,
    pub wallpaper_pattern: WallpaperPattern,
    pub wallpaper_saturation: f32,
    pub active_tab_bg: Option<u32>,
}

/// Complete compile-time specification for a single [`super::ThemePreset`].
#[derive(Clone, Copy, Debug)]
pub struct ThemeSpec {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub description_zh: &'static str,
    pub description_en: &'static str,
    pub dark: bool,
    pub palette: ThemePalette,
    pub tokens: ThemeTokens,
    pub code: CodeColors,
    pub diff: DiffColors,
    pub diff_bridge: DiffBridgeColors,
    pub wallpaper_colors: [u32; 4],
    pub chrome: ThemeChrome,
}
