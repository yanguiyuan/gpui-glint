//! Build window-local factories. The closures capture services and event sinks,
//! never a mutable borrow of the parent view.
use super::*;
use std::rc::Rc;

type Navigate = Rc<dyn Fn(Route, &mut Window, &mut App)>;

pub(crate) struct Services {
    #[cfg(feature = "agent")]
    pub agent: Entity<glint_agent::AgentWorkspace>,
    #[cfg(feature = "api")]
    pub api: Entity<glint_api::ApiView>,
    #[cfg(all(feature = "vault", not(feature = "api")))]
    pub vault: Entity<glint_vault::VaultPage>,
    pub plugins: Entity<glint_plugin_host::PluginHost>,
    #[allow(dead_code)]
    pub navigate: Navigate,
}

impl Services {
    #[cfg(any(feature = "req", feature = "web"))]
    pub(super) fn send_to_agent(
        &self,
    ) -> Rc<dyn Fn(String, String, &mut Window, &mut App)> {
        #[cfg(feature = "agent")]
        {
            let navigate = self.navigate.clone();
            let agent = self.agent.clone();
            Rc::new(move |title, content, window, cx| {
                navigate(Route::Agent(glint_agent::Page::Chat), window, cx);
                agent.update(cx, |agent, cx| {
                    agent.attach_document_context(&title, &content, window, cx)
                });
            })
        }
        #[cfg(not(feature = "agent"))]
        {
            Rc::new(|_, _, _, _| {})
        }
    }

    #[cfg(any(feature = "req", feature = "web"))]
    fn open_plugins(&self) -> Rc<dyn Fn(&mut Window, &mut App)> {
        let navigate = self.navigate.clone();
        Rc::new(move |window, cx| navigate(Route::Plugins, window, cx))
    }
}

#[cfg(feature = "agent")]
pub(super) fn agent(services: &Services, _: ShellRenderer) -> ViewFactory {
    let view = services.agent.clone();
    Box::new(move |_| view.into())
}

#[cfg(feature = "api")]
pub(super) fn api(services: &Services, _: ShellRenderer) -> ViewFactory {
    let view = services.api.clone();
    Box::new(move |_| view.into())
}

#[cfg(all(feature = "vault", not(feature = "api")))]
pub(super) fn vault(services: &Services, _: ShellRenderer) -> ViewFactory {
    let view = services.vault.clone();
    Box::new(move |_| view.into())
}

#[cfg(feature = "db")]
pub(super) fn db(_: &Services, shell: ShellRenderer) -> ViewFactory {
    Box::new(move |cx| cx.new(|cx| glint_db::DbWorkspace::hosted(shell, cx)).into())
}

#[cfg(feature = "req")]
pub(super) fn req(services: &Services, shell: ShellRenderer) -> ViewFactory {
    let send = services.send_to_agent();
    let open = services.open_plugins();
    let plugins = services.plugins.clone();
    Box::new(move |cx| {
        let providers = plugins.read(cx).requirements_provider_plugins();
        let enrichers = plugins.read(cx).requirements_enricher_plugins();
        cx.new(|cx| {
            let mut req = glint_req::ReqWorkspace::hosted(shell, cx);
            req.set_send_to_agent(send);
            req.set_open_plugins(open);
            req.sync_managed_plugins(providers, cx);
            req.sync_managed_enrichers(enrichers, cx);
            req
        })
        .into()
    })
}

#[cfg(all(feature = "review", feature = "agent"))]
struct WorkbenchReviewBridge {
    navigate: Navigate,
    agent: Entity<glint_agent::AgentWorkspace>,
}
#[cfg(all(feature = "review", feature = "agent"))]
impl glint_review::ReviewAgentBridge for WorkbenchReviewBridge {
    fn active_project_root(&self, cx: &App) -> Option<std::path::PathBuf> {
        self.agent.read(cx).active_browser_project_root(cx)
    }

    fn available_review_models(&self, cx: &App) -> Vec<glint_review::ReviewModelOption> {
        self.agent
            .read(cx)
            .available_review_models()
            .into_iter()
            .map(
                |(value, label, short_label)| glint_review::ReviewModelOption {
                    value,
                    label,
                    short_label,
                },
            )
            .collect()
    }

    fn complete_review_prompt(
        &self,
        req: glint_review::ReviewLlmRequest,
        cx: &App,
    ) -> Result<glint_runtime::async_job::Job<glint_review::ReviewLlmResponse>, String> {
        let inner = self.agent.read(cx).complete_oneshot_with_options(
            req.system_prompt,
            req.user_prompt,
            req.model_override,
            req.thinking,
        )?;
        glint_runtime::async_job::Job::start(async move {
            let (content, model_used) = inner.result().await?;
            Ok(glint_review::ReviewLlmResponse {
                content,
                model_used,
            })
        })
    }

    fn send_finding_to_agent(
        &self,
        repo_root: Option<std::path::PathBuf>,
        title: String,
        content: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        let target_page = if repo_root.is_some() {
            glint_agent::Page::Projects
        } else {
            glint_agent::Page::Chat
        };
        (self.navigate)(Route::Agent(target_page), window, cx);
        self.agent.update(cx, |agent, cx| {
            agent.attach_project_review_context(repo_root, &title, &content, window, cx);
        });
    }
}

#[cfg(feature = "review")]
pub(super) fn review(services: &Services, shell: ShellRenderer) -> ViewFactory {
    #[cfg(feature = "agent")]
    let agent = services.agent.clone();
    #[cfg(feature = "agent")]
    let navigate = services.navigate.clone();
    #[cfg(not(feature = "agent"))]
    let _ = services;
    Box::new(move |cx| {
        cx.new(|cx| {
            let mut review = glint_review::ReviewWorkspace::hosted(shell, cx);
            #[cfg(feature = "agent")]
            review.set_bridge(Rc::new(WorkbenchReviewBridge { navigate, agent }), cx);
            review
        })
        .into()
    })
}

pub(super) fn settings(_: &Services, shell: ShellRenderer) -> ViewFactory {
    Box::new(move |cx| {
        cx.new(|cx| settings_ui::SettingsWorkspace::new(Some(shell), cx))
            .into()
    })
}

pub(super) fn plugins(services: &Services, shell: ShellRenderer) -> ViewFactory {
    #[cfg(feature = "api")]
    let api = services.api.clone();
    let plugin_host = services.plugins.clone();
    #[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "agent"))]
    let agent = services.agent.clone();
    Box::new(move |cx| {
        #[cfg(feature = "api")]
        let extensions = glint_api::ApiView::plugin_manager_extensions(&api);
        #[cfg(not(feature = "api"))]
        let extensions = Default::default();
        let host = plugin_host;
        let page = cx.new(|cx| {
            let mut ws = glint_plugin_host::PluginWorkspace::new(host, extensions, cx);
            ws.set_host_shell(shell);
            ws.set_show_agent_approval(cfg!(feature = "agent"));
            ws
        });
        #[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "agent"))]
        {
            let page_owner = page.downgrade();
            let panel = cx.new(|cx| {
                desktop_adapter::Panel::new(
                    agent,
                    (
                        include_bytes!("../../adapters/dsh-pet/adapter.json"),
                        include_bytes!("../../adapters/dsh-pet/bootstrap.cjs"),
                    ),
                    move |open, cx| {
                        let _ = page_owner.update(cx, |ws, cx| ws.set_host_plugin_detail(open, cx));
                    },
                    cx,
                )
            });
            page.update(cx, |ws, _| ws.set_host_plugin_panel(panel.into()));
        }

        page.into()
    })
}

#[cfg(feature = "apps")]
pub(super) fn apps(services: &Services, shell: ShellRenderer) -> ViewFactory {
    let plugins = services.plugins.clone();
    #[cfg(feature = "agent")]
    let agent = services.agent.clone();
    Box::new(move |cx| {
        let tools = plugins.read(cx).managed_app_plugins();
        #[cfg(feature = "agent")]
        let root = agent.read(cx).active_project_path();
        #[cfg(not(feature = "agent"))]
        let root = None;
        let apps = cx.new(|cx| glint_app::Applications::new(shell, tools, cx));
        apps.update(cx, |page, cx| page.set_workspace_root(root, cx));
        apps.into()
    })
}

#[cfg(feature = "web")]
pub(super) fn web(services: &Services, shell: ShellRenderer) -> ViewFactory {
    let send = services.send_to_agent();
    let open = services.open_plugins();
    let plugins = services.plugins.clone();
    Box::new(move |cx| {
        let tweaks = web_tweaks(plugins.read(cx));
        cx.new(|cx| {
            let mut web = glint_web::WebWorkspace::hosted(shell, cx);
            web.set_send_to_agent(send);
            web.set_open_plugins(open);
            web.sync_managed_tweaks(tweaks, cx);
            web
        })
        .into()
    })
}

#[cfg(feature = "web")]
pub(crate) fn web_tweaks(
    plugins: &glint_plugin_host::PluginHost,
) -> Vec<glint_web::model::WebTweakSpec> {
    plugins
        .web_tweak_plugins()
        .into_iter()
        .map(|t| glint_web::model::WebTweakSpec {
            plugin_id: t.plugin_id,
            contribution_id: t.contribution_id,
            title: t.title,
            app_ids: t.app_ids,
            url_patterns: t.url_patterns,
            hide_selectors: t.hide_selectors,
            css: t.css,
            js: t.js,
            allowed_script_hosts: t.allowed_script_hosts,
            settings: t.settings,
            toolbar_actions: t
                .toolbar_actions
                .into_iter()
                .map(|a| glint_web::model::WebTweakToolbarAction {
                    id: a.id,
                    title: a.title,
                    icon: a.icon,
                })
                .collect(),
        })
        .collect()
}
