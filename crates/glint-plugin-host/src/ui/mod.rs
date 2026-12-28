use crate::Plugin;
use gpui::{AnyElement, App, SharedString, Window};
use gpui_glint::theme::ThemePreset;
use std::rc::Rc;

mod manager;
mod registry;

pub use manager::{PluginWorkspace, RegistrySnapshot};

/// Optional host-specific extensions mounted inside [`PluginWorkspace`].
#[derive(Clone)]
pub struct PluginWorkspaceExtensions {
    pub extra_badges: Option<Rc<dyn Fn(&Plugin, &App) -> Vec<SharedString>>>,
    pub extra_detail_sections:
        Option<Rc<dyn Fn(&Plugin, ThemePreset, &mut Window, &mut App) -> Vec<AnyElement>>>,
    pub on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub close_label: SharedString,
    pub host_app_id: String,
    pub host_app_version: String,
}

impl Default for PluginWorkspaceExtensions {
    fn default() -> Self {
        Self {
            extra_badges: None,
            extra_detail_sections: None,
            on_close: None,
            close_label: "返回请求".into(),
            host_app_id: "glint-api".into(),
            host_app_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}
