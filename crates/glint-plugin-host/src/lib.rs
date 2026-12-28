//! General-purpose plugin host shared by Glint desktop modules.
//!
//! Domain-specific extensions (such as API request hooks or OAuth presets) stay in
//! their own crates and plug into [`PluginHost`] via bundled plugins, validators,
//! and [`PluginWorkspaceExtensions`].

mod catalog;
mod host;
mod specs;
mod store;
mod ui;
pub mod worker;

pub use catalog::{
    ManifestValidator, data_dir, install_local_plugin, install_local_plugin_into, load_catalog,
    local_plugin_directory, plugins_directory, registry_store, uninstall_local_plugin,
    uninstall_local_plugin_from,
};
pub use gpui_glint::plugins::{
    Approval, Contribution, HostRegistry, Limits, ManagedApp, ManagedAppSpec, Manifest, Origin,
    Plugin, PluginError, PluginRuntime,
};
pub use host::{PluginHost, PreloadedPluginHost, preload, preload_with_store};
pub use specs::{
    AgentTool, EditorActionContribution, EditorActionTarget, LanguageServerSpec, MAX_SETTING_VALUE,
    PluginSettingConfig, PluginSettingSpec, ResolvedEditorAction, ResolvedLanguageServer,
    ResolvedWebSidebar, ResolvedWebTweak, ResolvedWebTweakToolbarAction, SyntaxLanguageSpec,
    TextTransformContribution, WebSidebarContribution, WebSidebarGroupBy, WebSidebarPanel,
    WebTweakContribution, WebTweakMatchSpec, WebTweakToolbarActionSpec, is_universal_capability,
    plugin_setting_configs, plugin_setting_key, resolved_plugin_settings,
    validate_universal_contribution, validate_universal_manifest,
};
pub use store::PluginStateStore;
pub use ui::{PluginWorkspace, PluginWorkspaceExtensions, RegistrySnapshot};

pub const AGENT_TOOL: &str = "agent.tool";
pub const REQUIREMENTS_PROVIDER: &str = "requirements.provider";
pub const REQUIREMENTS_ENRICHER: &str = "requirements.enricher";
pub const SYNTAX_LANGUAGE: &str = "syntax.language";
pub const LANGUAGE_SERVER: &str = "language.server";
pub const TEXT_TRANSFORM: &str = "text.transform";
pub const WEB_TWEAK: &str = "web.tweak";
pub const WEB_SIDEBAR: &str = "web.sidebar";
pub const EDITOR_ACTION: &str = "editor.action";
pub const MANAGED_APP: &str = "app.managed";
pub const PLUGIN_SETTING: &str = "plugin.setting";

#[cfg(test)]
mod tests;
