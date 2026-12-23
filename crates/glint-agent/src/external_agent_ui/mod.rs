//! Settings UI for configuring external ACP-compatible coding agents.
use super::*;
use crate::external_agent::{
    ExternalAgentCatalog, ExternalAgentConfig, ExternalModelOption, ProbeInfo, Protocol,
    installer::{
        BUN_DOCS_URL, BUN_INSTALL_DISPLAY_COMMAND, InstallRecipe, PackageManager,
        detect_command_installed, install_recipe_for, run_bun_install, run_package_global_install,
    },
};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

pub enum ExternalAgentViewEvent {
    CatalogChanged,
    ModelsCached {
        agent_id: String,
        models: Vec<ExternalModelOption>,
        default_model: Option<String>,
    },
}

pub struct ExternalAgentView {
    pub(super) anchor: PathBuf,
    pub(super) theme: ThemePreset,
    pub(super) active_project: Option<PathBuf>,
    pub(crate) catalog: ExternalAgentCatalog,
    pub(crate) selected: Option<String>,
    name: Entity<TextEntry>,
    command: Entity<TextEntry>,
    args: Entity<TextEntry>,
    env: Entity<TextEntry>,
    auth_method: Entity<TextEntry>,
    description: Entity<TextEntry>,
    timeout: Entity<TextEntry>,
    protocol: Protocol,
    enabled: bool,
    pub(crate) models: Vec<ExternalModelOption>,
    pub(crate) default_model: Option<String>,
    pub(crate) auto_fetched: HashSet<String>,
    pub(crate) auto_fetch_task: Option<Task<()>>,
    notice: Option<String>,
    probe_info: Option<ProbeInfo>,
    testing: Option<Task<()>>,
    installing: Option<Task<()>>,
    installing_bun: bool,
    install_log: Option<String>,
    detected_command: std::cell::RefCell<Option<(String, Option<PathBuf>)>>,
    detected_pm: std::cell::RefCell<Option<(bool, bool)>>,
    syncing_models: bool,
    generation: u64,
    confirm_delete: bool,
    show_path: bool,
    show_advanced: bool,
}

impl gpui::EventEmitter<ExternalAgentViewEvent> for ExternalAgentView {}

impl ExternalAgentView {
    pub fn new(
        anchor: PathBuf,
        theme: ThemePreset,
        catalog: ExternalAgentCatalog,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut entry = |hint: &str, value: &str| {
            let input =
                cx.new(|cx| TextEntry::new(cx, hint.to_owned(), value.to_owned()).theme(theme));
            cx.observe(&input, |this, _, cx| {
                this.invalidate();
                cx.notify();
            })
            .detach();
            input
        };
        Self {
            anchor,
            theme,
            active_project: None,
            catalog,
            selected: None,
            name: entry("例如 claude-code 或 codex", ""),
            command: entry("程序名称或绝对路径，例如 claude-agent-acp", ""),
            args: entry("JSON 字符串数组，例如 [\"acp\"]", "[]"),
            env: entry("JSON 对象，例如 {\"ANTHROPIC_API_KEY\":\"...\"}", "{}"),
            auth_method: entry("留空自动协商，例如 oauth-personal / gemini-api-key", ""),
            description: entry("简短描述该代理的专长，供主 Agent 编排参考", ""),
            timeout: entry("1–3600 秒，默认 300", "300"),
            protocol: Protocol::Acp,
            enabled: true,
            models: Vec::new(),
            default_model: None,
            auto_fetched: HashSet::new(),
            auto_fetch_task: None,
            notice: None,
            probe_info: None,
            testing: None,
            installing: None,
            installing_bun: false,
            install_log: None,
            detected_command: std::cell::RefCell::new(None),
            detected_pm: std::cell::RefCell::new(None),
            syncing_models: false,
            generation: 0,
            confirm_delete: false,
            show_path: false,
            show_advanced: false,
        }
    }

    pub fn set_active_project(&mut self, project: Option<PathBuf>) {
        self.active_project = project;
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        for input in [
            &self.name,
            &self.command,
            &self.args,
            &self.env,
            &self.auth_method,
            &self.description,
            &self.timeout,
        ] {
            input.update(cx, |entry, cx| entry.set_theme(theme, cx));
        }
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.testing = None;
        self.syncing_models = false;
        self.probe_info = None;
        self.confirm_delete = false;
        self.detected_command.borrow_mut().take();
        self.detected_pm.borrow_mut().take();
    }

    fn resolved_command_path(&self, command: &str) -> Option<PathBuf> {
        let key = command.trim();
        if key.is_empty() {
            return None;
        }
        let mut cache = self.detected_command.borrow_mut();
        if let Some((cached_cmd, cached_path)) = cache.as_ref()
            && cached_cmd == key
        {
            return cached_path.clone();
        }
        let found = detect_command_installed(key);
        *cache = Some((key.to_owned(), found.clone()));
        found
    }

    fn detected_pm_flags(&self) -> (bool, bool) {
        let mut cache = self.detected_pm.borrow_mut();
        if let Some(cached) = *cache {
            return cached;
        }
        let flags = (
            detect_command_installed("bun").is_some(),
            detect_command_installed("npm").is_some(),
        );
        *cache = Some(flags);
        flags
    }

    fn resolved_package_manager(&self, prefer_npm: bool) -> Option<PackageManager> {
        let (has_bun, has_npm) = self.detected_pm_flags();
        if prefer_npm {
            if has_npm {
                Some(PackageManager::Npm)
            } else if has_bun {
                Some(PackageManager::Bun)
            } else {
                None
            }
        } else if has_bun {
            Some(PackageManager::Bun)
        } else if has_npm {
            Some(PackageManager::Npm)
        } else {
            None
        }
    }

    fn form_entry(&self, cx: &App) -> Result<(String, ExternalAgentConfig), String> {
        parse_agent_form_with_protocol(
            self.name.read(cx).value(),
            self.protocol,
            self.command.read(cx).value(),
            self.args.read(cx).value(),
            self.env.read(cx).value(),
            self.auth_method.read(cx).value(),
            self.description.read(cx).value(),
            self.timeout.read(cx).value(),
            self.enabled,
        )
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_agent_form(
    name: &str,
    command: &str,
    args: &str,
    env: &str,
    auth_method: &str,
    description: &str,
    timeout: &str,
    enabled: bool,
) -> Result<(String, ExternalAgentConfig), String> {
    parse_agent_form_with_protocol(
        name,
        Protocol::Acp,
        command,
        args,
        env,
        auth_method,
        description,
        timeout,
        enabled,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_agent_form_with_protocol(
    name: &str,
    protocol: Protocol,
    command: &str,
    args: &str,
    env: &str,
    auth_method: &str,
    description: &str,
    timeout: &str,
    enabled: bool,
) -> Result<(String, ExternalAgentConfig), String> {
    let id = name.trim().to_owned();
    crate::external_agent::validate_agent_id(&id)?;
    let command = command.trim().to_owned();
    if command.is_empty() {
        return Err("请填写启动程序名称或绝对路径。".into());
    }
    let args: Vec<String> = if args.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(args).map_err(|_| "启动参数必须是 JSON 字符串数组。".to_owned())?
    };
    let env: BTreeMap<String, String> = if env.trim().is_empty() {
        BTreeMap::new()
    } else {
        serde_json::from_str(env).map_err(|_| "环境变量必须是 JSON 字符串对象。".to_owned())?
    };
    let auth_method = {
        let trimmed = auth_method.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let timeout_seconds: u64 = timeout
        .trim()
        .parse()
        .map_err(|_| "超时必须是 1–3600 之间的整数秒。".to_owned())?;
    let config = ExternalAgentConfig {
        protocol,
        command,
        args,
        env,
        auth_method,
        description: description.trim().to_owned(),
        enabled,
        timeout_seconds,
        models: Vec::new(),
        default_model: None,
    };
    config.validate(&id)?;
    Ok((id, config))
}


mod actions;
mod render;
#[cfg(test)]
mod tests;
