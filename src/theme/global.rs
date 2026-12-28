use super::{ThemePalette, ThemePreset, ThemeTokens};
use gpui::{App, Global};

/// Application-wide active theme preset stored as a GPUI [`Global`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveTheme(pub ThemePreset);

impl Global for ActiveTheme {}

/// Returns the application-wide active theme preset, falling back to [`ThemePreset::default`].
pub fn active_theme(cx: &App) -> ThemePreset {
    cx.try_global::<ActiveTheme>()
        .map_or_else(ThemePreset::default, |active| active.0)
}

/// Resolves an optional local theme override against the global [`ActiveTheme`].
#[inline]
pub fn resolve_theme(override_theme: Option<ThemePreset>, cx: &App) -> ThemePreset {
    override_theme.unwrap_or_else(|| active_theme(cx))
}

/// Updates the application-wide active theme preset and refreshes all windows when changed.
pub fn set_active_theme(cx: &mut App, theme: ThemePreset) {
    let changed = cx
        .try_global::<ActiveTheme>()
        .is_none_or(|current| current.0 != theme);
    if changed {
        cx.set_global(ActiveTheme(theme));
        cx.refresh_windows();
    }
}

/// Convenience accessors for reading the active Glint theme from [`App`] or `&Context<T>`.
pub trait GlintThemeExt {
    fn active_theme(&self) -> ThemePreset;
    fn theme_palette(&self) -> ThemePalette;
    fn theme_tokens(&self) -> ThemeTokens;
}

impl GlintThemeExt for App {
    #[inline]
    fn active_theme(&self) -> ThemePreset {
        active_theme(self)
    }

    #[inline]
    fn theme_palette(&self) -> ThemePalette {
        active_theme(self).palette()
    }

    #[inline]
    fn theme_tokens(&self) -> ThemeTokens {
        active_theme(self).tokens()
    }
}
