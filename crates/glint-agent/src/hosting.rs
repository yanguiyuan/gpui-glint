//! Public embedding surface; conversation state stays alive between page switches.
use super::*;

/// Background-preloaded Agent state (SQLite history, providers, external agents), safe to build off the UI thread.
pub struct PreloadedAgent {
    pub(crate) path: PathBuf,
    pub(crate) history: History,
    pub(crate) storage_error: Option<String>,
    pub(crate) storage_readable: bool,
    pub(crate) discovered: Vec<discovery::DiscoveredProvider>,
    pub(crate) catalog: provider_catalog::ProviderCatalog,
    pub(crate) provider_file_state: provider_file::State,
    pub(crate) provider_error: Option<String>,
    pub(crate) external_agents: external_agent::ExternalAgentCatalog,
}

impl PreloadedAgent {
    pub(crate) fn load(path: PathBuf) -> Self {
        let (history, storage_error, storage_readable) = match History::load_lazy(&path) {
            Ok(history) => (history, None, true),
            Err(error) => (
                History::default(),
                Some(format!(
                    "无法读取会话记录：{error}。当前修改仅保留在内存中。"
                )),
                false,
            ),
        };
        let discovered = discovery::DiscoveryRegistry::default().discover();
        let (mut catalog, provider_error) = match provider_catalog::ProviderCatalog::load(
            &path.with_file_name("providers.json"),
            &discovered,
        ) {
            Ok(catalog) => (catalog, None),
            Err(error) => (
                provider_catalog::ProviderCatalog {
                    providers: vec![],
                    active: None,
                    active_model: String::new(),
                    terminal_provider: None,
                    terminal_model: String::new(),
                },
                Some(error),
            ),
        };
        let mut provider_file_state = provider_file::State::default();
        provider_file::ensure_config();
        provider_file::apply(&path, &mut catalog, &mut provider_file_state);
        let provider_error = match provider_file_state.error.clone() {
            Some(error) => Some(match provider_error {
                Some(previous) => format!("{previous}；{error}"),
                None => error,
            }),
            None => provider_error,
        };
        let external_agents =
            external_agent::ExternalAgentCatalog::load(&external_agent::config_path(&path))
                .unwrap_or_default();
        Self {
            path,
            history,
            storage_error,
            storage_readable,
            discovered,
            catalog,
            provider_file_state,
            provider_error,
            external_agents,
        }
    }
}

/// Loads Agent SQLite metadata, active session, providers, and external agents off the UI thread.
pub fn preload_workspace() -> PreloadedAgent {
    PreloadedAgent::load(history_path())
}

/// Fast startup peek of the saved theme preset without loading sessions or messages.
pub fn peek_active_theme() -> gpui_glint::theme::ThemePreset {
    database::peek_active_theme(&history_path())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Chat,
    Projects,
    Workflows,
    Calendar,
    Partners,
    Channels,
    Settings,
    Vault,
}

/// A UI-only, explicit credential import; values must never enter model tool output.
pub type WpsCredentialSource = std::rc::Rc<dyn Fn(&App) -> Result<(String, String), String>>;
impl AgentWorkspace {
    pub fn set_wps_channel_credential_source(&mut self, source: WpsCredentialSource) {
        self.channels.credential_source = Some(source);
    }

    /// Applies to the next request, including scheduled requests and delegated tools.
    pub fn set_host_tools(&mut self, tools: std::sync::Arc<dyn crate::host_tools::HostTools>) {
        self.host_tools = Some(tools);
    }

    /// Sync language servers / formatters contributed by enabled host plugins.
    pub fn set_plugin_language_tools(
        &mut self,
        plugin_tools: Vec<PluginLanguageTool>,
        cx: &mut Context<Self>,
    ) {
        let tools = self.language_tools.set_plugin_tools(plugin_tools);
        self.for_each_project_files(
            |files, cx| {
                files.update(cx, |files, cx| files.set_language_tools(tools.clone(), cx));
            },
            cx,
        );
        cx.notify();
    }

    /// Notify open project views to repaint after syntax language packs change.
    pub fn refresh_syntax_highlighting(&mut self, cx: &mut Context<Self>) {
        self.for_each_project_files(
            |files, cx| {
                files.update(cx, |_, cx| cx.notify());
            },
            cx,
        );
        cx.notify();
    }
    pub fn hosted(shell: gpui_glint::components::ShellRenderer, cx: &mut Context<Self>) -> Self {
        Self::hosted_with_vault(shell, None, cx)
    }

    pub fn hosted_with_vault(
        shell: gpui_glint::components::ShellRenderer,
        vault: Option<Entity<glint_vault::VaultPage>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::with_path_vault(history_path(), vault, cx);
        this.host_shell = Some(shell);
        this
    }

    pub fn hosted_with_preloaded(
        shell: gpui_glint::components::ShellRenderer,
        preloaded: PreloadedAgent,
        vault: Option<Entity<glint_vault::VaultPage>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::with_preloaded_vault(preloaded, vault, cx);
        this.host_shell = Some(shell);
        this
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub(super) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.project_files.update(cx, |files, cx| {
            files.set_visible(page == Page::Projects, cx)
        });
        self.page = page;
        self.workspace_picker = None;
        self.git_ui.picker_open = false;
        if page == Page::Chat {
            self.sync_skill_context(cx);
        }
    }

    pub fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.set_page(page, cx);
        match page {
            Page::Projects => {
                self.open_browser_project(cx);
                window.focus(&self.focus, cx);
            }
            Page::Chat => {
                window.focus(&self.composer.focus_handle(cx), cx);
            }
            Page::Settings => self.open_settings(window, cx),
            Page::Partners => {
                self.open_partners(cx);
                window.focus(&self.focus, cx);
            }
            Page::Channels => {
                self.open_channels(cx);
                window.focus(&self.focus, cx);
            }
            Page::Workflows => {
                self.open_workflows(cx);
                window.focus(&self.focus, cx);
            }
            Page::Vault => {
                window.focus(&self.focus, cx);
            }
            Page::Calendar => {
                self.layout.show_auxiliary_sidebar = true;
                self.refresh_calendar(cx);
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    pub fn open_workflows(&mut self, cx: &mut Context<Self>) {
        self.set_page(crate::Page::Workflows, cx);
        let project = self.history.active().project.clone();
        self.workflow_ui.update(cx, |view, cx| {
            view.set_active_project(project);
            view.reload_workflows(cx);
        });
    }

    pub fn create_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_session(window, cx);
    }

    pub fn toggle_project_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_ui.open {
            self.terminal_ui.open = false;
            window.focus(&self.focus, cx);
            cx.notify();
        } else {
            self.open_project_terminal(window, cx);
        }
    }

    pub fn project_terminal_open(&self) -> bool {
        self.terminal_ui.open
    }

    pub fn project_agent_open(&self) -> bool {
        self.layout.project_agent_open
    }

    pub fn set_host_split_pane(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.host_split_pane != split {
            self.host_split_pane = split;
            cx.notify();
        }
    }

    pub fn set_project_agent_open(
        &mut self,
        open: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.layout.project_agent_open != open {
            self.toggle_project_agent_sidebar(window, cx);
        }
    }

    pub fn toggle_project_git_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != crate::Page::Projects {
            self.navigate(crate::Page::Projects, window, cx);
        }
        self.bottom_review_open = false;
        self.project_files
            .update(cx, |files, cx| files.toggle_git_log_bottom(cx));
        cx.notify();
    }

    pub fn project_git_log_open(&self, cx: &App) -> bool {
        self.project_files.read(cx).is_git_log_bottom_open()
    }

    pub(crate) fn apply_theme_to_children(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.set_git_theme(theme, cx);
        self.composer
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        self.search
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        self.project_picker_search
            .update(cx, |entry, cx| entry.set_theme(theme, cx));
        self.provider_settings.set_theme(theme, cx);
        self.partners_ui.set_theme(theme, cx);
        self.channels.set_theme(theme, cx);
        self.skills_ui
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.memory_ui
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.mcp_ui
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.external_agent_ui
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.workflow_ui
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.sync_skill_context(cx);
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        let changed = self.history.theme_preferences.select_theme(theme);
        self.apply_theme_to_children(theme, cx);
        if changed {
            self.save(cx);
        }
        cx.notify();
    }

    pub fn set_host_dark_mode(&mut self, dark: bool, cx: &mut Context<Self>) -> ThemePreset {
        let next = self.history.theme_preferences.set_dark_mode(dark);
        self.apply_theme_to_children(next, cx);
        self.save(cx);
        cx.notify();
        next
    }

    pub fn toggle_host_theme(&mut self, cx: &mut Context<Self>) -> ThemePreset {
        self.set_host_dark_mode(!self.theme.is_dark(), cx)
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn host_light_theme(&self) -> ThemePreset {
        self.history.theme_preferences.light_theme()
    }

    pub fn host_dark_theme(&self) -> ThemePreset {
        self.history.theme_preferences.dark_theme()
    }

    pub fn host_toc_style(&self) -> gpui_glint::components::DocumentTocStyle {
        self.history.toc_style
    }

    pub fn host_content_width(&self) -> gpui_glint::components::DocumentContentWidth {
        self.history.content_width
    }

    pub fn set_host_content_width(
        &mut self,
        width: gpui_glint::components::DocumentContentWidth,
        cx: &mut Context<Self>,
    ) {
        if self.history.content_width == width {
            return;
        }
        self.history.content_width = width;
        self.apply_content_width(cx);
        self.save(cx);
    }

    pub fn active_session_busy(&self) -> bool {
        self.active_run().busy()
    }

    pub fn active_project_path(&self) -> Option<std::path::PathBuf> {
        self.history.active().project.clone()
    }

    pub(super) fn send_context_to_chat(
        &mut self,
        label: String,
        content: String,
        cx: &mut Context<Self>,
    ) {
        self.send_context_to_chat_for(None, label, content, cx);
    }

    pub(super) fn send_context_to_chat_for(
        &mut self,
        project: Option<&std::path::Path>,
        label: String,
        content: String,
        cx: &mut Context<Self>,
    ) {
        if self.page == Page::Projects {
            if let Some(root) = project
                .map(std::path::Path::to_path_buf)
                .or_else(|| self.browser_repositories.selected_root())
                .or_else(|| self.browser_project.clone())
            {
                self.ensure_project_agent_session(&root, cx);
            }
            self.layout.project_agent_open = true;
            self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        } else {
            self.page = Page::Chat;
        }
        let reference = gpui_glint::components::ComposerReference::pasted_text(label, &content);
        self.composer
            .update(cx, |composer, cx| composer.add_reference(reference, cx));
        self.capture_draft(cx);
        self.save_draft(cx);
        let focus = self.composer.focus_handle(cx);
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
        }
        cx.notify();
    }

    pub fn attach_document_context(
        &mut self,
        title: &str,
        markdown: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(Page::Chat, window, cx);
        self.attach_pasted_reference(title, markdown, window, cx);
    }

    /// Opens the Projects page's built-in right-hand Agent sidebar bound to `project_root`
    /// (ensuring the session belongs to that project) and attaches a review finding reference.
    pub fn attach_project_review_context(
        &mut self,
        project_root: Option<PathBuf>,
        title: &str,
        markdown: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = project_root {
            if self.page != Page::Projects {
                self.navigate(Page::Projects, window, cx);
            }
            if self.project_files.read(cx).root() != Some(root.as_path()) {
                if self.select_browser_repository(&root, cx) {
                    self.open_browser_directory(root.clone(), cx);
                } else {
                    self.choose_project(root.clone(), cx);
                }
            }
            self.ensure_project_agent_session(&root, cx);
            self.layout.project_agent_open = true;
            self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        } else if self.page == Page::Projects {
            if let Some(root) = self.active_browser_project_root(cx) {
                self.ensure_project_agent_session(&root, cx);
            }
            self.layout.project_agent_open = true;
            self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        } else {
            self.navigate(Page::Chat, window, cx);
        }
        self.attach_pasted_reference(title, markdown, window, cx);
    }

    fn attach_pasted_reference(
        &mut self,
        title: &str,
        markdown: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = title.trim();
        let name = if trimmed.is_empty() {
            "未命名文档.md".to_owned()
        } else if trimmed.ends_with(".md") || trimmed.ends_with(".markdown") {
            trimmed.to_owned()
        } else {
            format!("{trimmed}.md")
        };
        let reference = gpui_glint::components::ComposerReference::pasted_text(name, markdown);
        self.composer
            .update(cx, |composer, cx| composer.add_reference(reference, cx));
        self.capture_draft(cx);
        self.save_draft(cx);
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// Runs a single-shot LLM completion on the shared Tokio runtime using the active chat provider.
    /// Returns `(response_text, model_name)`.
    /// Lists enabled AI models configured in the Agent catalog for Code Review selection.
    /// Returns `(value, full_label, short_label)` where `""` means follow active Agent model.
    pub fn available_review_models(&self) -> Vec<(String, String, String)> {
        let active_model = if self.provider.model.trim().is_empty() {
            "未配置模型".to_owned()
        } else {
            self.provider.model.clone()
        };
        let mut out = vec![(
            String::new(),
            format!("跟随 Agent ({active_model})"),
            active_model,
        )];
        for prov in &self.catalog.providers {
            if !prov.enabled {
                continue;
            }
            let models: Vec<&str> = if prov.models.is_empty() {
                if prov.model.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![prov.model.as_str()]
                }
            } else {
                prov.models.iter().map(String::as_str).collect()
            };
            for m in models {
                let value = format!("{}::{m}", prov.id);
                let label = format!("{m} · {}", prov.name);
                out.push((value, label, m.to_owned()));
            }
        }
        out
    }

    pub fn complete_oneshot(
        &self,
        system_prompt: String,
        user_prompt: String,
    ) -> Result<glint_ide::async_job::Job<(String, String)>, String> {
        self.complete_oneshot_with_options(system_prompt, user_prompt, None, None)
    }

    pub fn complete_oneshot_with_options(
        &self,
        system_prompt: String,
        user_prompt: String,
        model_override: Option<String>,
        thinking: Option<String>,
    ) -> Result<glint_ide::async_job::Job<(String, String)>, String> {
        let mut config = self.provider.clone();
        if let Some(raw) = model_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some((prov_id, model)) = raw.split_once("::") {
                if let Ok(uuid) = uuid::Uuid::parse_str(prov_id)
                    && let Some(found) = self
                        .catalog
                        .providers
                        .iter()
                        .find(|p| p.id == uuid && p.enabled)
                {
                    config = found.clone();
                    config.credential_store = Some(self.path.clone());
                }
                if !model.trim().is_empty() {
                    config.model = model.trim().to_owned();
                }
            } else {
                config.model = raw.to_owned();
            }
        }
        if !config.enabled {
            return Err("当前未启用 AI 模型，已仅执行本地确定性规则扫描".to_owned());
        }
        let model_name = config.model.clone();
        let thinking_mode = thinking
            .as_deref()
            .map(provider::Thinking::from_value)
            .unwrap_or(provider::Thinking::Default);
        let key = if config.kind == provider::Kind::ChatGpt {
            String::new()
        } else {
            config.key()?
        };
        glint_ide::async_job::Job::start(async move {
            let messages = vec![
                serde_json::json!({ "role": "system", "content": system_prompt }),
                serde_json::json!({ "role": "user", "content": user_prompt }),
            ];
            let completion = provider::Request::start(config, key, messages, thinking_mode)?
                .response()
                .await?;
            Ok((completion.text, model_name))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn hosted_pages_keep_session_draft_and_change_topbar(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        // Keep this UI test offline even when the developer has provider keys in the environment.
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let vault = cx.new(|cx| {
            glint_vault::VaultPage::new(directory.path().join("vault"), ThemePreset::Moonstone, cx)
        });
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path_vault(
                directory.path().join("sessions.json"),
                Some(vault.clone()),
                cx,
            );
            host.host_shell = Some(std::rc::Rc::new(|slots| {
                gpui_glint::components::AppLayout::from_slots(slots)
                    .navigation_rail(div().debug_selector(|| "host-navigation".into()))
                    .into_any_element()
            }));
            host
        });
        let (session, composer) = host.update(window, |host, cx| {
            host.composer
                .update(cx, |composer, cx| composer.set_value("保留这条草稿", cx));
            (host.history.active, host.composer.entity_id())
        });
        for page in [
            Page::Calendar,
            Page::Partners,
            Page::Channels,
            Page::Settings,
            Page::Chat,
        ] {
            window.update(|window, cx| host.update(cx, |host, cx| host.navigate(page, window, cx)));
            window.run_until_parked();
            assert!(window.debug_bounds("host-navigation").is_some());
            if page == Page::Calendar {
                window.update(|window, cx| assert!(host.read(cx).focus.is_focused(window)));
            }
            host.read_with(window, |host, cx| {
                assert_eq!(host.vault.entity_id(), vault.entity_id());
                assert_eq!(host.page(), page);
                assert_eq!(host.history.active, session);
                assert_eq!(host.composer.entity_id(), composer);
                assert_eq!(host.composer.read(cx).value(cx), "保留这条草稿");
            });
            assert_eq!(
                window.debug_bounds("agent-topbar-project").is_some(),
                page == Page::Chat
            );
            assert_eq!(
                window.debug_bounds("agent-topbar-session").is_some(),
                page == Page::Chat
            );
            assert_eq!(
                window.debug_bounds("agent-topbar-search").is_some(),
                matches!(page, Page::Chat | Page::Settings)
            );
            assert_eq!(
                window.debug_bounds("chat-partner").is_some(),
                page == Page::Chat
            );
        }
    }

    #[gpui::test]
    fn attach_document_context_switches_to_chat_and_attaches_reference(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path_vault(directory.path().join("sessions.json"), None, cx)
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.navigate(Page::Settings, window, cx);
                host.attach_document_context("设计方案", "# 架构\n\n内容", window, cx);
            });
        });
        window.run_until_parked();
        host.read_with(window, |host, cx| {
            assert_eq!(host.page(), Page::Chat);
            let refs = host.composer.read(cx).references(cx);
            assert_eq!(refs.len(), 1);
            assert_eq!(refs[0].path, "设计方案.md");
            assert_eq!(refs[0].excerpt.as_deref(), Some("# 架构\n\n内容"));
        });
    }
}
