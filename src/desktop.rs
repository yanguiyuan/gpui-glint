//! Platform appearance preferences shared by Glint hosts and components.
use crate::theme::ThemePreset;
use gpui::{App, Global};

struct ReduceTransparency(bool);
impl Global for ReduceTransparency {}

struct ActiveTheme(ThemePreset);
impl Global for ActiveTheme {}

/// Returns the application-wide active theme preset shared across hosted workspaces.
pub fn active_theme(cx: &App) -> ThemePreset {
    cx.try_global::<ActiveTheme>()
        .map_or_else(ThemePreset::default, |active| active.0)
}

/// Updates the application-wide active theme preset when changed.
pub fn set_active_theme(cx: &mut App, theme: ThemePreset) {
    if active_theme(cx) != theme || cx.try_global::<ActiveTheme>().is_none() {
        cx.set_global(ActiveTheme(theme));
    }
}

pub fn install_appearance_preferences(cx: &mut App) {
    #[cfg(target_os = "macos")]
    crate::apple::preferences::observe(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

pub fn reduce_transparency(cx: &App) -> bool {
    cx.try_global::<ReduceTransparency>()
        .is_some_and(|setting| setting.0)
}

#[cfg(target_os = "macos")]
pub(crate) fn set_reduce_transparency(cx: &mut App, enabled: bool) {
    if enabled != reduce_transparency(cx) {
        cx.set_global(ReduceTransparency(enabled));
        cx.refresh_windows();
    }
}

/// Sets the macOS Dock/application icon from encoded PNG bytes (no-op on other platforms).
pub fn set_application_icon(png_bytes: &[u8]) {
    #[cfg(target_os = "macos")]
    crate::apple::icon::set_application_icon(png_bytes);
    #[cfg(not(target_os = "macos"))]
    let _ = png_bytes;
}
