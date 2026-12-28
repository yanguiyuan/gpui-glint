//! Glint UI: a refined component library for GPUI-CE.
//!
//! Import controls and their events from [`components`], and use
//! [`theme::ThemePreset`] for consistent light and dark styles. The host application
//! owns window creation, state, persistence, and GPUI's asset source.
//!
//! Register [`components::GlintAssets`] to load embedded icons and bind the keyboard
//! shortcuts required by the editors your application uses. See the
//! [component guide](https://github.com/yanguiyuan/gpui-glint/blob/main/docs/components.md)
//! and [examples](https://github.com/yanguiyuan/gpui-glint/tree/main/examples)
//! for integration patterns.
//!
//! Enable the optional `webview` feature for native webview integration on macOS
//! and Windows.
#[cfg(target_os = "macos")]
mod apple;
pub(crate) mod ascii;
pub mod code_font;
pub mod components;
pub mod desktop;
pub mod locale;
pub mod paths;
pub mod process;
pub mod syntax;
pub mod text_transform;
pub mod theme;
pub use locale::{GlintLocale, UiLabels};

/// Application-independent plugin contracts and optional JavaScript runtime.
#[cfg(feature = "plugins")]
pub use glint_plugin as plugins;

/// Optional signed-source and installation SDK; does not require the JavaScript runtime.
#[cfg(feature = "plugin-registry")]
pub use glint_plugin_registry as plugin_registry;

/// Shared infrastructure for image download and transform caches.
pub mod image_cache;
