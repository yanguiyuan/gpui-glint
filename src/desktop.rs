//! Platform appearance preferences shared by Glint hosts and components.
use crate::{locale::GlintLocale, theme::ThemePreset};
use gpui::{App, Global};

struct ReduceTransparency(bool);
impl Global for ReduceTransparency {}

struct ActiveTheme(ThemePreset);
impl Global for ActiveTheme {}

struct ActiveLocale(GlintLocale);
impl Global for ActiveLocale {}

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

/// Returns the application-wide UI locale shared across hosted workspaces and components.
pub fn locale(cx: &App) -> GlintLocale {
    cx.try_global::<ActiveLocale>()
        .map_or_else(GlintLocale::default, |active| active.0)
}

/// Updates the application-wide UI locale when changed.
pub fn set_locale(cx: &mut App, locale_value: GlintLocale) {
    if locale(cx) != locale_value || cx.try_global::<ActiveLocale>().is_none() {
        cx.set_global(ActiveLocale(locale_value));
        cx.refresh_windows();
    }
}

/// Platform-appropriate label for revealing a file or folder in the OS file manager.
pub fn reveal_in_file_manager_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中显示"
    } else if cfg!(target_os = "windows") {
        "在文件资源管理器中显示"
    } else {
        "在文件管理器中显示"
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
