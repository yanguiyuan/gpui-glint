mod chrome;
mod code;
mod global;
mod palette;
mod presets;
#[cfg(test)]
mod tests;

pub use chrome::{ThemeChrome, ThemeSpec, WallpaperPattern};
pub use code::{CodeColors, DiffBridgeColors, DiffColors};
pub use global::{ActiveTheme, GlintThemeExt, active_theme, resolve_theme, set_active_theme};
pub use palette::{ThemePalette, ThemeTokens};
pub(crate) use palette::{jetbrains, midnight};

/// Eight light surface palettes and ten dark appearances.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreset {
    FogWhite,
    ShallowBay,
    #[default]
    Sage,
    Linen,
    SilverGray,
    Moonstone,
    JetBrainsLight,
    LiquidGlassLight,
    DarkFogWhite,
    DarkShallowBay,
    DarkLinen,
    DarkSilverGray,
    DarkObsidian,
    DarkAmber,
    DarkIndigo,
    DarkMidnight,
    JetBrainsDark,
    LiquidGlassDark,
}

impl ThemePreset {
    pub const COUNT: usize = 18;
    pub const DEFAULT_LIGHT: Self = Self::Moonstone;
    pub const DEFAULT_DARK: Self = Self::DarkMidnight;

    pub const ALL: [Self; Self::COUNT] = [
        Self::FogWhite,
        Self::ShallowBay,
        Self::Sage,
        Self::Linen,
        Self::SilverGray,
        Self::Moonstone,
        Self::JetBrainsLight,
        Self::LiquidGlassLight,
        Self::DarkFogWhite,
        Self::DarkShallowBay,
        Self::DarkLinen,
        Self::DarkSilverGray,
        Self::DarkObsidian,
        Self::DarkAmber,
        Self::DarkIndigo,
        Self::DarkMidnight,
        Self::JetBrainsDark,
        Self::LiquidGlassDark,
    ];

    /// Zero-based index matching the preset table and wallpaper cache slot.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Complete compile-time specification for this preset.
    pub const fn spec(self) -> &'static ThemeSpec {
        &presets::PRESETS[self as usize]
    }

    /// Declarative chrome, material, radius, blur, and wallpaper behavior.
    pub const fn chrome(self) -> ThemeChrome {
        self.spec().chrome
    }

    /// Whether this theme uses JetBrains Islands floating-card workbench layout.
    pub const fn is_jetbrains_islands(self) -> bool {
        self.chrome().jetbrains_islands
    }

    /// Whether this theme uses macOS Liquid Glass frosted floating islands and capsule controls.
    pub const fn is_liquid_glass(self) -> bool {
        self.chrome().liquid_glass
    }

    /// Whether this theme uses floating rounded workbench islands with gaps.
    pub const fn uses_floating_islands(self) -> bool {
        self.chrome().floating_islands
    }

    /// Whether this theme renders the soft ambient wallpaper behind the shell.
    pub const fn has_wallpaper(self) -> bool {
        self.chrome().has_wallpaper
    }

    /// Whether the wallpaper contains a gradient texture distinct from its solid canvas color.
    pub const fn has_gradient_wallpaper(self) -> bool {
        let spec = self.spec();
        let c = spec.palette.canvas;
        let w = spec.wallpaper_colors;
        w[0] != c || w[1] != c || w[2] != c || w[3] != c
    }

    /// Wallpaper field pattern used by the ambient backdrop renderer.
    pub const fn wallpaper_pattern(self) -> WallpaperPattern {
        self.chrome().wallpaper_pattern
    }

    /// Whether frosted glass overlays and popovers should apply backdrop blur.
    pub const fn uses_glass_blur(self) -> bool {
        self.chrome().glass_blur
    }

    /// Outer corner radius for floating island cards in pixels.
    pub const fn island_radius(self) -> f32 {
        self.chrome().island_radius
    }

    /// Gap between adjacent floating island cards in pixels.
    pub const fn island_gap(self) -> f32 {
        self.chrome().island_gap
    }

    /// Translucent workspace material color (RRGGBBAA) for glass islands.
    pub const fn workspace_material(self) -> u32 {
        self.chrome().workspace_material
    }

    /// Specular inset top-edge gleam color (RRGGBBAA) for Liquid Glass surfaces.
    pub const fn glass_rim_highlight(self) -> u32 {
        self.chrome().rim_highlight
    }

    /// Soft ambient outer shadow color (RRGGBBAA) for floating glass islands.
    pub const fn glass_shadow_color(self) -> u32 {
        self.chrome().shadow_color
    }

    /// Whether this theme uses opaque, flat IDE dark chrome (no translucent wallpaper glass).
    pub const fn is_solid_ide_dark(self) -> bool {
        self.chrome().solid_ide_dark
    }

    /// Dedicated active-tab background fill for IDE themes.
    pub const fn active_tab_bg(self) -> Option<u32> {
        self.chrome().active_tab_bg
    }

    pub fn name(self) -> &'static str {
        self.name_in(crate::locale::GlintLocale::ZhCn)
    }

    pub fn name_in(self, locale: crate::locale::GlintLocale) -> &'static str {
        let spec = self.spec();
        match locale {
            crate::locale::GlintLocale::ZhCn => spec.name_zh,
            crate::locale::GlintLocale::EnUs => spec.name_en,
        }
    }

    pub fn description(self) -> &'static str {
        self.description_in(crate::locale::GlintLocale::ZhCn)
    }

    pub fn description_in(self, locale: crate::locale::GlintLocale) -> &'static str {
        let spec = self.spec();
        match locale {
            crate::locale::GlintLocale::ZhCn => spec.description_zh,
            crate::locale::GlintLocale::EnUs => spec.description_en,
        }
    }

    pub const fn palette(self) -> ThemePalette {
        self.spec().palette
    }

    pub const fn is_dark(self) -> bool {
        self.spec().dark
    }

    /// Resolve the original light component tokens to the dark semantic colors.
    /// Light presets retain their existing component appearance.
    pub const fn color(self, value: u32) -> u32 {
        if !self.is_dark() {
            value
        } else {
            self.tokens().resolve(value)
        }
    }

    pub const fn code_colors(self) -> CodeColors {
        self.spec().code
    }

    pub const fn diff_colors(self) -> DiffColors {
        self.spec().diff
    }

    pub const fn diff_bridge_colors(self) -> DiffBridgeColors {
        self.spec().diff_bridge
    }

    /// Ambient wallpaper colors for this preset.
    pub const fn wallpaper_colors(self) -> [u32; 4] {
        self.spec().wallpaper_colors
    }

    /// Ultra-thin glass: the HTML demo surface is rgba(30,32,38,.44).
    pub const fn panel_material(self) -> u32 {
        self.chrome().panel_material
    }

    /// Nearly opaque menu glass carrying the preset's dark hue, so popovers
    /// follow the wallpaper instead of one shared graphite. The HTML demo
    /// surface is rgba(30,32,38,.95) (--g-menu); each dark preset shifts it.
    pub const fn menu_material(self) -> u32 {
        self.chrome().menu_material
    }

    pub const fn glass_line(self) -> u32 {
        self.chrome().glass_line
    }

    pub fn id(self) -> &'static str {
        self.spec().id
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.id() == id)
    }

    /// Returns semantic design tokens for surfaces, text, accents, and status indicators.
    pub const fn tokens(self) -> ThemeTokens {
        self.spec().tokens
    }
}
