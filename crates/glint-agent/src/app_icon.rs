#[cfg(target_os = "macos")]
const ICON_PNG: &[u8] = include_bytes!("../assets/glint-agent-icon.png");

/// Embedded so direct `cargo run` launches have the same Dock icon as a bundle.
pub fn install() {
    #[cfg(target_os = "macos")]
    gpui_glint::desktop::set_application_icon(ICON_PNG);
}
