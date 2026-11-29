//! Platform appearance preferences shared by Glint hosts and components.
use gpui::{App, Global};

struct ReduceTransparency(bool);
impl Global for ReduceTransparency {}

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
