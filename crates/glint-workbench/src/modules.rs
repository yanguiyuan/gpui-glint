use super::*;

impl Workbench {
    pub(super) fn handle_background_tasks_event(
        &mut self,
        _: &Entity<background_tasks_ui::BackgroundTasksView>,
        event: &background_tasks_ui::BackgroundTasksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use background_tasks_ui::BackgroundTasksEvent;
        match event {
            BackgroundTasksEvent::OpenChanged(open) => self.set_tasks_menu_open(*open, cx),
            BackgroundTasksEvent::Selected(id) => {
                if let Some(id) = id.strip_prefix("api/") {
                    self.dispatch(
                        Action::Navigate(Route::Api(glint_api::Page::Requests)),
                        window,
                        cx,
                    );
                    self.api
                        .update(cx, |api, cx| api.focus_background_task(id, window, cx));
                    self.set_route_and_persist(Route::Api(self.api.read(cx).page()), false, cx);
                } else if let Some(id) = id.strip_prefix("apps/") {
                    self.dispatch(Action::Navigate(Route::Apps), window, cx);
                    if let Some(apps) = &self.apps {
                        apps.update(cx, |page, cx| page.focus_background_task(id, cx));
                    }
                } else if let Some(id) = id.strip_prefix("agent/") {
                    self.deactivate_leaving_route(
                        Route::Agent(glint_agent::Page::Chat),
                        window,
                        cx,
                    );
                    self.agent
                        .update(cx, |agent, cx| agent.focus_background_task(id, window, cx));
                    self.set_route_and_persist(Route::Agent(self.agent.read(cx).page()), false, cx);
                }
                self.sync_navigation(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.customizer_open {
            self.customizer_open = false;
            self.sync_navigation(cx);
        }
        self.rail_menu = None;
        self.switcher.update(cx, |palette, cx| {
            if palette.is_open() {
                palette.close(window, cx);
            } else {
                palette.open(window, cx);
            }
        });
        self.sync_web_occlusion(cx);
        cx.notify();
    }

    pub(super) fn run_switcher_command(
        &mut self,
        cmd: switcher::SwitcherCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            switcher::SwitcherCommand::Navigate(route) => {
                self.dispatch(Action::Navigate(route), window, cx);
            }
            switcher::SwitcherCommand::ToggleSplit => {
                self.toggle_split(window, cx);
            }
            switcher::SwitcherCommand::SwapSplitPanes => {
                self.swap_split_panes(window, cx);
            }
            switcher::SwitcherCommand::NavBack => {
                self.navigate_back(window, cx);
            }
            switcher::SwitcherCommand::NavForward => {
                self.navigate_forward(window, cx);
            }
            switcher::SwitcherCommand::OpenProjectsWithAgent => {
                if self.secondary_route.is_some() {
                    self.close_split(window, cx);
                }
                self.dispatch(
                    Action::Navigate(Route::Agent(glint_agent::Page::Projects)),
                    window,
                    cx,
                );
                self.agent.update(cx, |agent, cx| {
                    agent.set_project_agent_open(true, Some(window), cx);
                });
            }
            switcher::SwitcherCommand::PopoutCurrent => {
                self.popout_route(self.route, window, cx);
            }
            switcher::SwitcherCommand::ToggleGitLog => {
                self.dispatch(Action::ToggleGitLog, window, cx);
            }
            switcher::SwitcherCommand::ToggleTerminal => {
                self.dispatch(Action::ToggleTerminal, window, cx);
            }
            switcher::SwitcherCommand::ToggleTheme => {
                self.dispatch(Action::ToggleTheme, window, cx);
            }
            switcher::SwitcherCommand::ToggleRailCustomizer => {
                self.dispatch(Action::ToggleRailCustomizer, window, cx);
            }
            switcher::SwitcherCommand::ResetRailVisibility => {
                self.reset_rail_visibility(cx);
            }
        }
    }

    pub(super) fn switch_slot(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(route) = navigation::route_for_slot(slot) {
            self.dispatch(Action::Navigate(route), window, cx);
        }
    }

    pub(super) fn sync_language_plugins(&mut self, cx: &mut Context<Self>) {
        let (syntax_specs, language_servers, text_transforms) = {
            let host_ref = self.plugin_host.read(cx);
            (
                host_ref.syntax_language_plugins(),
                host_ref.language_server_plugins(),
                host_ref.text_transform_plugins(),
            )
        };
        if syntax_specs != self.synced_syntax_plugins {
            gpui_glint::syntax::set_plugin_languages(&syntax_specs);
            self.synced_syntax_plugins = syntax_specs;
            self.agent
                .update(cx, |agent, cx| agent.refresh_syntax_highlighting(cx));
        }
        if language_servers != self.synced_language_servers {
            let tools: Vec<glint_agent::PluginLanguageTool> = language_servers
                .iter()
                .map(|server| glint_agent::PluginLanguageTool {
                    language: server.language.clone(),
                    extensions: server.extensions.clone(),
                    command: server.command.clone(),
                    formatter: server.formatter.clone(),
                })
                .collect();
            self.synced_language_servers = language_servers;
            self.agent.update(cx, |agent, cx| {
                agent.set_plugin_language_tools(tools, cx)
            });
        }
        if text_transforms != self.synced_text_transforms {
            gpui_glint::text_transform::set_plugin_transforms(&text_transforms);
            self.synced_text_transforms = text_transforms;
        }
    }

    pub(crate) fn ensure_db(&mut self, cx: &mut Context<Self>) -> Entity<glint_db::DbWorkspace> {
        if let Some(db) = &self.db {
            return db.clone();
        }
        let shell = self.make_module_shell(ModuleKind::Db, cx);
        let is_split = self.secondary_route.is_some();
        let db = cx.new(|cx| {
            let mut db = glint_db::DbWorkspace::hosted(shell, cx);
            db.set_host_split_pane(is_split, cx);
            db
        });
        self.db = Some(db.clone());
        db
    }

    pub(super) fn ensure_markdown(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<glint_mdeditor::MarkdownWorkspace> {
        if let Some(markdown) = &self.markdown {
            return markdown.clone();
        }
        let workbench = cx.entity().downgrade();
        let agent_handle = self.agent.clone();
        let toc_style = self.toc_style;
        let content_width = self.content_width;
        let shell = self.make_module_shell(ModuleKind::Markdown, cx);
        let markdown = cx.new(|cx| {
            let mut markdown = glint_mdeditor::MarkdownWorkspace::hosted(shell, cx);
            markdown.set_host_toc_style(toc_style, cx);
            markdown.set_host_content_width(content_width, cx);
            markdown.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
                let _ = workbench.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                        window,
                        cx,
                    );
                });
                agent_handle.update(cx, |agent, cx| {
                    agent.attach_document_context(&title, &content, window, cx);
                });
            }));
            #[cfg(target_os = "windows")]
            markdown.set_register_default_app(std::rc::Rc::new(|_, _| {
                match md_association::register_current_exe(true)? {
                    md_association::RegisterOutcome::Registered => {
                        Ok("已将 Glint Workbench 绑定为 .md / .markdown 默认打开方式".to_owned())
                    }
                    md_association::RegisterOutcome::RegisteredNeedsUserChoice => Ok(
                        "已注册 .md 文件关联，请在打开的 Windows 默认应用设置中确认设为默认"
                            .to_owned(),
                    ),
                }
            }));
            markdown
        });
        let sub = cx.observe(&markdown, |this, _, cx| {
            if let Some(markdown) = &this.markdown {
                let content_width = markdown.read(cx).host_content_width();
                if content_width != this.content_width {
                    this.content_width = content_width;
                    this.agent
                        .update(cx, |agent, cx| agent.set_host_content_width(content_width, cx));
                    cx.notify();
                }
            }
        });
        self._subscriptions.push(sub);
        self.markdown = Some(markdown.clone());
        markdown
    }

    pub(super) fn ensure_req(&mut self, cx: &mut Context<Self>) -> Entity<glint_req::ReqWorkspace> {
        if let Some(req) = &self.req {
            return req.clone();
        }
        let workbench = cx.entity().downgrade();
        let workbench_for_plugins = workbench.clone();
        let agent_handle = self.agent.clone();
        let shell = self.make_module_shell(ModuleKind::Requirements, cx);
        let host_ref = self.plugin_host.read(cx);
        let providers = host_ref.requirements_provider_plugins();
        let enrichers = host_ref.requirements_enricher_plugins();
        let req = cx.new(|cx| {
            let mut req = glint_req::ReqWorkspace::hosted(shell, cx);
            req.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
                let _ = workbench.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                        window,
                        cx,
                    );
                });
                agent_handle.update(cx, |agent, cx| {
                    agent.attach_document_context(&title, &content, window, cx);
                });
            }));
            req.set_open_plugins(std::rc::Rc::new(move |window, cx| {
                let _ = workbench_for_plugins.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Plugins),
                        window,
                        cx,
                    );
                });
            }));
            req.sync_managed_plugins(providers, cx);
            req.sync_managed_enrichers(enrichers, cx);
            req
        });
        self.req = Some(req.clone());
        req
    }

    pub(super) fn ensure_review(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<glint_review::ReviewWorkspace> {
        if let Some(review) = &self.review {
            return review.clone();
        }
        struct WorkbenchReviewBridge {
            workbench: gpui::WeakEntity<Workbench>,
            agent: Entity<glint_agent::AgentWorkspace>,
        }
        impl glint_review::ReviewAgentBridge for WorkbenchReviewBridge {
            fn active_project_root(&self, cx: &App) -> Option<std::path::PathBuf> {
                self.agent.read(cx).active_browser_project_root(cx)
            }

            fn available_review_models(&self, cx: &App) -> Vec<glint_review::ReviewModelOption> {
                self.agent
                    .read(cx)
                    .available_review_models()
                    .into_iter()
                    .map(|(value, label, short_label)| glint_review::ReviewModelOption {
                        value,
                        label,
                        short_label,
                    })
                    .collect()
            }

            fn complete_review_prompt(
                &self,
                req: glint_review::ReviewLlmRequest,
                cx: &App,
            ) -> Result<glint_ide::async_job::Job<glint_review::ReviewLlmResponse>, String> {
                let inner = self
                    .agent
                    .read(cx)
                    .complete_oneshot_with_options(
                        req.system_prompt,
                        req.user_prompt,
                        req.model_override,
                        req.thinking,
                    )?;
                glint_ide::async_job::Job::start(async move {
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
                let _ = self.workbench.update(cx, |this, cx| {
                    if this.route != Route::Agent(target_page) {
                        this.dispatch(Action::Navigate(Route::Agent(target_page)), window, cx);
                    }
                });
                self.agent.update(cx, |agent, cx| {
                    agent.attach_project_review_context(repo_root, &title, &content, window, cx);
                });
            }
        }

        let workbench = cx.entity().downgrade();
        let agent = self.agent.clone();
        let shell = self.make_module_shell(ModuleKind::Review, cx);
        let bridge: glint_review::ReviewAgentBridgeHandle =
            std::rc::Rc::new(WorkbenchReviewBridge { workbench, agent });
        let review = cx.new(|cx| {
            let mut review = glint_review::ReviewWorkspace::hosted(shell, cx);
            review.set_bridge(bridge, cx);
            review
        });
        let sub = cx.observe(&review, |this, _, cx| {
            // Refresh Projects page status bar badge (`代码审查 · 扫描中` / count).
            this.agent.update(cx, |_, cx| cx.notify());
        });
        let event_sub = cx.subscribe(
            &review,
            |this, _, event: &glint_review::ReviewEvent, cx| match event {
                glint_review::ReviewEvent::OpenFileAtLine {
                    repo_root,
                    rel_path,
                    line,
                } => {
                    this.route = Route::Agent(glint_agent::Page::Projects);
                    this.agent.update(cx, |agent, cx| {
                        agent.open_project_file_at_line(
                            repo_root.clone(),
                            rel_path.clone(),
                            *line,
                            cx,
                        );
                    });
                    this.sync_navigation(cx);
                    cx.notify();
                }
                glint_review::ReviewEvent::OpenDiffAtLine {
                    repo_root,
                    rel_path,
                    line,
                    staged,
                } => {
                    this.route = Route::Agent(glint_agent::Page::Projects);
                    this.agent.update(cx, |agent, cx| {
                        agent.open_project_diff_at_line(
                            repo_root.clone(),
                            rel_path.clone(),
                            *staged,
                            *line,
                            cx,
                        );
                    });
                    this.sync_navigation(cx);
                    cx.notify();
                }
                glint_review::ReviewEvent::ReportUpdated {
                    repo_root,
                    findings,
                } => {
                    let markers: Vec<glint_ide::workspace::DiffReviewMarker> = findings
                        .iter()
                        .map(|f| glint_ide::workspace::DiffReviewMarker {
                            id: f.id.clone(),
                            rule_id: f.rule_id.clone(),
                            title: f.rule_title.clone(),
                            message: f.message.clone(),
                            suggestion: f.suggestion.clone(),
                            file_path: f.file_path.clone(),
                            line: f.line,
                            severity: match f.severity {
                                glint_review::Severity::Error => {
                                    glint_ide::workspace::ReviewMarkerSeverity::Error
                                }
                                glint_review::Severity::Warning => {
                                    glint_ide::workspace::ReviewMarkerSeverity::Warning
                                }
                                glint_review::Severity::Info => {
                                    glint_ide::workspace::ReviewMarkerSeverity::Info
                                }
                            },
                        })
                        .collect();
                    let target_root = repo_root.clone();
                    this.agent.update(cx, |agent, cx| {
                        agent.set_project_review_markers(target_root, markers, cx);
                    });
                }
                glint_review::ReviewEvent::OpenToolManager { tool_name } => {
                    this.route = Route::Apps;
                    let apps = this.ensure_apps(cx);
                    apps.update(cx, |apps, cx| {
                        apps.focus_tool_query(tool_name, cx);
                    });
                    this.sync_navigation(cx);
                    cx.notify();
                }
                glint_review::ReviewEvent::OpenAiSettings => {
                    this.open_settings_section(
                        Some(glint_review::REVIEW_SETTINGS_ITEM_ID.to_owned()),
                        cx,
                    );
                }
            },
        );
        self._subscriptions.push(sub);
        self._subscriptions.push(event_sub);
        self.review = Some(review.clone());
        review
    }

    pub(super) fn sync_review_model_options(&mut self, cx: &mut Context<Self>) {
        let (options, valid_ids) = {
            let agent = self.agent.read(cx);
            let options = agent
                .available_review_models()
                .into_iter()
                .map(|(value, label, short_label)| glint_review::ReviewModelOption {
                    value,
                    label,
                    short_label,
                })
                .collect();
            let valid_ids: std::collections::HashSet<String> = agent
                .provider_ids()
                .into_iter()
                .map(|id| id.to_string())
                .collect();
            (options, valid_ids)
        };
        if let Some(settings) = self.review_settings.clone() {
            settings.update(cx, |view, cx| {
                view.set_model_options(options, cx);
                view.clear_model_if_provider_missing(&valid_ids, cx);
            });
        }
        if let Some(review) = self.review.clone() {
            review.update(cx, |review, cx| {
                review.reload_ai_config(cx);
            });
        }
    }

    pub(super) fn ensure_review_settings(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<glint_review::ReviewSettingsView> {
        if let Some(existing) = &self.review_settings {
            return existing.clone();
        }
        let view = cx.new(|cx| {
            glint_review::ReviewSettingsView::new(
                glint_review::rule_store::RuleStore::default(),
                cx,
            )
        });
        let sub = cx.subscribe(
            &view,
            |this, _, event: &glint_review::ReviewSettingsEvent, cx| {
                let glint_review::ReviewSettingsEvent::ConfigChanged(cfg) = event;
                if let Some(review) = this.review.clone() {
                    review.update(cx, |review, cx| {
                        review.set_ai_config(cfg.clone(), cx);
                    });
                }
            },
        );
        self._subscriptions.push(sub);
        self.review_settings = Some(view.clone());
        self.sync_review_model_options(cx);
        view
    }

    pub(super) fn ensure_settings(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<settings_ui::SettingsWorkspace> {
        if let Some(existing) = &self.settings {
            return existing.clone();
        }
        let shell = self.make_module_shell(ModuleKind::Settings, cx);
        let review_settings = self.ensure_review_settings(cx);
        let agent = self.agent.clone();
        let vault = self.vault.clone();
        let weak_wb = cx.entity().downgrade();
        let on_before_open_review: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
            let weak_wb = weak_wb.clone();
            cx.defer(move |cx| {
                let _ = weak_wb.update(cx, |this, cx| {
                    this.sync_review_model_options(cx);
                });
            });
        });
        let settings = cx.new(|cx| {
            let mut ws = settings_ui::SettingsWorkspace::new(Some(shell), cx);
            ws.register(
                Box::new(glint_agent::AgentSettingsContributor::new(agent)),
                cx,
            );
            ws.register(
                Box::new(glint_review::ReviewSettingsContributor::new(
                    review_settings,
                    Some(on_before_open_review),
                )),
                cx,
            );
            ws.register(
                Box::new(glint_vault::VaultSettingsContributor::new(vault)),
                cx,
            );
            ws
        });
        self.settings = Some(settings.clone());
        settings
    }

    pub(super) fn open_settings_section(
        &mut self,
        section_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .secondary_route
            .is_some_and(|sec| sec.module() == ModuleKind::Settings)
        {
            let old_primary = self.route;
            self.secondary_route =
                (old_primary.module() != ModuleKind::Settings).then_some(old_primary);
        }
        let settings = self.ensure_settings(cx);
        if let Some(id) = section_id {
            settings.update(cx, |ws, cx| ws.select_section(id, None, cx));
        }
        self.set_route_and_persist(Route::Settings, true, cx);
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(super) fn resolve_web_tweaks(&self, cx: &App) -> Vec<glint_web::model::WebTweakSpec> {
        self.plugin_host
            .read(cx)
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

    pub(super) fn sync_web_tweaks(&self, cx: &mut Context<Self>) {
        if let Some(web) = &self.web {
            let tweaks = self.resolve_web_tweaks(cx);
            web.update(cx, |web, cx| web.sync_managed_tweaks(tweaks, cx));
        }
    }

    pub(super) fn sync_web_sidebars(&mut self, cx: &mut Context<Self>) {
        let Some(web) = self.web.clone() else {
            return;
        };
        let specs = self.plugin_host.read(cx).web_sidebar_plugins();
        if specs == self.synced_web_sidebars && !self.web_history_sidebars.is_empty() {
            return;
        }
        if specs == self.synced_web_sidebars && specs.is_empty() {
            return;
        }
        let active_keys: std::collections::HashSet<String> =
            specs.iter().map(|s| s.sidebar_key()).collect();
        self.web_history_sidebars
            .retain(|k, _| active_keys.contains(k));

        let mut panels = Vec::with_capacity(specs.len());
        for spec in &specs {
            let key = spec.sidebar_key();
            match spec.panel {
                glint_api::WebSidebarPanel::ToolHistory => {
                    let entity = if let Some(existing) = self.web_history_sidebars.get(&key) {
                        let existing = existing.clone();
                        let updated = spec.clone();
                        existing.update(cx, |s, cx| {
                            s.update_config(updated, cx);
                        });
                        existing
                    } else {
                        let created_spec = spec.clone();
                        let created = cx.new(|cx| glint_api::ToolHistorySidebar::new(created_spec, cx));
                        self.web_history_sidebars
                            .insert(key.clone(), created.clone());
                        created
                    };
                    let weak_panel = entity.downgrade();
                    panels.push(glint_web::WebRightSidebar {
                        id: key,
                        title: spec.title.clone(),
                        app_ids: spec.app_ids.clone(),
                        url_patterns: spec.url_patterns.clone(),
                        default_open: spec.default_open,
                        width: spec.width as f32,
                        view: entity.into(),
                        on_active_changed: Some(std::rc::Rc::new(move |active, cx| {
                            let _ = weak_panel.update(cx, |panel, cx| {
                                panel.set_active(active, cx);
                            });
                        })),
                    });
                }
            }
        }
        self.synced_web_sidebars = specs;
        web.update(cx, |web, cx| web.set_right_sidebars(panels, cx));
    }

    pub(super) fn sync_editor_actions(&self, cx: &mut Context<Self>) {
        let actions: Vec<gpui_glint::components::EditorContextAction> = self
            .plugin_host
            .read(cx)
            .editor_action_plugins()
            .into_iter()
            .map(|a| gpui_glint::components::EditorContextAction {
                id: a.action_key().into(),
                label: a.title.into(),
                requires_selection: a.requires_selection,
            })
            .collect();
        self.agent.update(cx, |agent, cx| {
            agent.set_editor_context_actions(actions, cx);
        });
    }

    pub(super) fn install_editor_action_handler(&self, cx: &mut Context<Self>) {
        let weak_workbench = cx.entity().downgrade();
        let weak_for_review = cx.entity().downgrade();
        let weak_for_project_switch = cx.entity().downgrade();
        let weak_for_open_settings = cx.entity().downgrade();
        self.agent.update(cx, |agent, _| {
            agent.set_editor_action_handler(std::rc::Rc::new(move |event, cx| {
                let _ = weak_workbench.update(cx, |this, cx| {
                    this.handle_editor_action(event, cx);
                });
            }));
            agent.set_project_changed_handler(std::rc::Rc::new(move |project_root, cx| {
                let _ = weak_for_project_switch.update(cx, |this, cx| {
                    if let Some(review) = this.review.clone() {
                        review.update(cx, |review, cx| {
                            review.set_repo_root(project_root, cx);
                        });
                    }
                });
            }));
            agent.set_open_settings_handler(std::rc::Rc::new(move |section_id, cx| {
                let _ = weak_for_open_settings.update(cx, |this, cx| {
                    this.open_settings_section(section_id, cx);
                });
            }));
            agent.set_open_review_handler(std::rc::Rc::new(move |project_root, _window, cx| {
                let _ = weak_for_review.update(cx, |this, cx| {
                    let already_open = this.agent.read(cx).is_bottom_review_open();
                    if already_open {
                        this.agent
                            .update(cx, |agent, cx| agent.set_bottom_review_open(false, cx));
                        return;
                    }
                    let review = this.ensure_review(cx);
                    review.update(cx, |review, cx| {
                        review.reload_ai_config(cx);
                        if let Some(root) = project_root {
                            review.set_repo_root(root, cx);
                        } else {
                            review.sync_active_project(cx);
                        }
                    });

                    let weak_close = cx.entity().downgrade();
                    let weak_expand = cx.entity().downgrade();
                    let weak_git = cx.entity().downgrade();
                    let weak_term = cx.entity().downgrade();
                    let callbacks = glint_review::ReviewBottomPanelCallbacks {
                        on_close: std::rc::Rc::new(move |_window, cx| {
                            let _ = weak_close.update(cx, |wb, cx| {
                                wb.agent.update(cx, |agent, cx| {
                                    agent.set_bottom_review_open(false, cx);
                                });
                            });
                        }),
                        on_expand_full_page: std::rc::Rc::new(move |window, cx| {
                            let _ = weak_expand.update(cx, |wb, cx| {
                                wb.agent.update(cx, |agent, cx| {
                                    agent.set_bottom_review_open(false, cx);
                                });
                                wb.dispatch(Action::Navigate(Route::Review), window, cx);
                            });
                        }),
                        on_switch_git_log: Some(std::rc::Rc::new(move |window, cx| {
                            let _ = weak_git.update(cx, |wb, cx| {
                                wb.agent.update(cx, |agent, cx| {
                                    agent.set_bottom_review_open(false, cx);
                                    if !agent.project_git_log_open(cx) {
                                        agent.toggle_project_git_log(window, cx);
                                    }
                                });
                            });
                        })),
                        on_switch_terminal: Some(std::rc::Rc::new(move |window, cx| {
                            let _ = weak_term.update(cx, |wb, cx| {
                                wb.agent.update(cx, |agent, cx| {
                                    agent.set_bottom_review_open(false, cx);
                                    agent.toggle_project_terminal(window, cx);
                                });
                            });
                        })),
                    };

                    let panel = cx.new(|cx| {
                        glint_review::ReviewBottomPanel::new(review.clone(), callbacks, cx)
                    });
                    let review_for_status = review.clone();
                    let status_provider: glint_agent::ReviewStatusProvider =
                        std::rc::Rc::new(move |root, cx| {
                            review_for_status.read(cx).status_summary_for(root)
                        });

                    this.agent.update(cx, |agent, cx| {
                        agent.set_bottom_review_panel(panel.into(), status_provider);
                        agent.set_bottom_review_open(true, cx);
                    });
                });
            }));
        });
    }

    pub(super) fn handle_editor_action(
        &mut self,
        event: glint_agent::ProjectEditorAction,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = self
            .plugin_host
            .read(cx)
            .editor_action_plugins()
            .into_iter()
            .find(|a| a.action_key() == event.action_id)
        else {
            return;
        };
        let project_root =
            (!event.project.as_os_str().is_empty()).then_some(event.project.as_path());
        let project_str = gpui_glint::paths::display_path(&event.project);
        let path_str = gpui_glint::paths::display_full_path(&event.path, project_root);
        let relative_path = gpui_glint::paths::display_relative_path(&event.path, project_root);
        let language = std::path::Path::new(&path_str)
            .extension()
            .and_then(|e| e.to_str())
            .map(|ext| {
                let lower = ext.to_ascii_lowercase();
                match lower.as_str() {
                    "rs" => "rust".to_string(),
                    "py" => "python".to_string(),
                    "ts" | "tsx" => "ts".to_string(),
                    "js" | "jsx" => "js".to_string(),
                    "go" => "go".to_string(),
                    "cpp" | "cc" | "cxx" | "hpp" => "cpp".to_string(),
                    "c" | "h" => "c".to_string(),
                    "java" => "java".to_string(),
                    "kt" => "kotlin".to_string(),
                    "md" => "markdown".to_string(),
                    "yml" | "yaml" => "yaml".to_string(),
                    "toml" => "toml".to_string(),
                    "json" => "json".to_string(),
                    "sh" | "bash" => "bash".to_string(),
                    "ps1" => "powershell".to_string(),
                    "sql" => "sql".to_string(),
                    "html" => "html".to_string(),
                    "css" => "css".to_string(),
                    _ => lower,
                }
            })
            .unwrap_or_default();
        let prompt = spec
            .prompt_template
            .replace("{{project}}", &project_str)
            .replace("{{path}}", &path_str)
            .replace("{{relative_path}}", &relative_path)
            .replace("{{start_line}}", &event.selection.start_line.to_string())
            .replace("{{end_line}}", &event.selection.end_line.to_string())
            .replace("{{language}}", &language)
            .replace("{{selection}}", &event.selection.text);

        match spec.target {
            glint_api::EditorActionTarget::Web => {
                self.route = Route::Web;
                let web = self.ensure_web(cx);
                web.update(cx, |web, cx| {
                    web.set_host_active(true, cx);
                    web.receive_prompt(spec.app_id.as_deref(), prompt, cx);
                });
                self.sync_navigation(cx);
                cx.notify();
            }
            glint_api::EditorActionTarget::Clipboard => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt));
            }
            glint_api::EditorActionTarget::Agent => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt));
                self.route = Route::Agent(glint_agent::Page::Chat);
                self.sync_navigation(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn ensure_plugins(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<glint_plugin_host::PluginWorkspace> {
        if let Some(page) = &self.plugins_page {
            return page.clone();
        }
        let shell = self.make_module_shell(ModuleKind::Plugins, cx);
        let extensions = glint_api::Workbench::plugin_manager_extensions(&self.api);
        let host = self.plugin_host.clone();
        let page = cx.new(|cx| {
            let mut ws = glint_plugin_host::PluginWorkspace::new(host, extensions, cx);
            ws.set_host_shell(shell);
            ws.set_show_agent_approval(true);
            ws
        });
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            let page_owner = page.downgrade();
            let panel = cx.new(|cx| {
                desktop_adapter::Panel::new(
                    self.agent.clone(),
                    (
                        include_bytes!("../adapters/dsh-pet/adapter.json"),
                        include_bytes!("../adapters/dsh-pet/bootstrap.cjs"),
                    ),
                    move |open, cx| {
                        let _ =
                            page_owner.update(cx, |ws, cx| ws.set_host_plugin_detail(open, cx));
                    },
                    cx,
                )
            });
            page.update(cx, |ws, _| ws.set_host_plugin_panel(panel.into()));
        }
        self.plugins_page = Some(page.clone());
        page
    }

    pub(super) fn ensure_apps(&mut self, cx: &mut Context<Self>) -> Entity<glint_app::Applications> {
        if let Some(apps) = &self.apps {
            return apps.clone();
        }
        let shell = self.make_module_shell(ModuleKind::Apps, cx);
        let tools = self.plugin_host.read(cx).managed_app_plugins();
        let active_project = self.agent.read(cx).active_project_path();
        let apps = cx.new(|cx| glint_app::Applications::new(shell, tools, cx));
        apps.update(cx, |page, cx| page.set_workspace_root(active_project, cx));
        if let Some(tasks) = self.task_menu_slot.get() {
            tasks.update(cx, |tasks, cx| tasks.set_apps(apps.clone(), cx));
        }
        self.apps = Some(apps.clone());
        apps
    }

    pub(super) fn ensure_web(&mut self, cx: &mut Context<Self>) -> Entity<glint_web::WebWorkspace> {
        if let Some(web) = &self.web {
            return web.clone();
        }
        let workbench = cx.entity().downgrade();
        let workbench_for_plugins = workbench.clone();
        let agent_handle = self.agent.clone();
        let shell = self.make_module_shell(ModuleKind::Web, cx);
        let tweaks = self.resolve_web_tweaks(cx);
        let web = cx.new(|cx| {
            let mut web = glint_web::WebWorkspace::hosted(shell, cx);
            web.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
                let _ = workbench.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                        window,
                        cx,
                    );
                });
                agent_handle.update(cx, |agent, cx| {
                    agent.attach_document_context(&title, &content, window, cx);
                });
            }));
            web.set_open_plugins(std::rc::Rc::new(move |window, cx| {
                let _ = workbench_for_plugins.update(cx, |this, cx| {
                    this.dispatch(
                        Action::Navigate(Route::Plugins),
                        window,
                        cx,
                    );
                });
            }));
            web.sync_managed_tweaks(tweaks, cx);
            web
        });
        self.web = Some(web.clone());
        self.synced_web_sidebars.clear();
        self.sync_web_sidebars(cx);
        web
    }

    pub(super) fn open_markdown_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !paths.is_empty() {
            self.deactivate_leaving_route(Route::Markdown, window, cx);
            self.set_route_and_persist(Route::Markdown, true, cx);
            let markdown = self.ensure_markdown(cx);
            for path in paths {
                glint_mdeditor::open_external(&markdown, path, cx);
            }
            let focus = markdown.read(cx).focus.clone();
            window.focus(&focus, cx);
            self.sync_navigation(cx);
            cx.notify();
        }
        window.activate_window();
        cx.activate(true);
    }

    pub(super) fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Navigate(next) => {
                // If this module is already popped out into an independent window, focus
                // that window directly and keep the main window on its current page.
                if self.popouts.contains_key(&next.module()) {
                    self.activate_route_entity(next, window, cx);
                    self.focus_popout(next.module(), cx);
                    return;
                }
                // If user clicks a module already shown in the right split pane, swap panes cleanly.
                if self
                    .secondary_route
                    .is_some_and(|sec| sec.module() == next.module())
                {
                    let old_primary = self.route;
                    self.secondary_route = (old_primary.module() != next.module()).then_some(old_primary);
                    self.activate_route_entity(next, window, cx);
                    self.set_route_and_persist(next, true, cx);
                } else {
                    self.deactivate_leaving_route(next, window, cx);
                    self.activate_route_entity(next, window, cx);
                    self.set_route_and_persist(next, true, cx);
                }
            }
            Action::OpenInSplit(target) => {
                self.open_in_split(target, window, cx);
                return;
            }
            Action::OpenRailMenu { route, position } => {
                self.rail_menu = Some((route, position));
                self.sync_web_occlusion(cx);
                cx.notify();
                return;
            }
            Action::ToggleGitLog => {
                let next = Route::Agent(glint_agent::Page::Projects);
                self.deactivate_leaving_route(next, window, cx);
                self.set_route_and_persist(next, true, cx);
                self.agent
                    .update(cx, |agent, cx| agent.toggle_project_git_log(window, cx));
            }
            Action::ToggleTerminal => {
                if !matches!(
                    self.route,
                    Route::Agent(glint_agent::Page::Chat | glint_agent::Page::Projects)
                ) {
                    let next = Route::Agent(glint_agent::Page::Chat);
                    self.deactivate_leaving_route(next, window, cx);
                    self.set_route_and_persist(next, true, cx);
                    self.agent.update(cx, |agent, cx| {
                        agent.navigate(glint_agent::Page::Chat, window, cx)
                    });
                }
                self.agent
                    .update(cx, |agent, cx| agent.toggle_project_terminal(window, cx));
            }
            Action::ToggleRailCustomizer => {
                self.set_customizer_open(!self.customizer_open, cx);
                return;
            }
            Action::ToggleTheme => {
                self.agent
                    .update(cx, |agent, cx| {
                        agent.toggle_host_theme(cx);
                    });
            }
        }
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(super) fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub(super) fn sync_navigation(&self, cx: &mut Context<Self>) {
        self.vault.update(cx, |vault, cx| {
            vault.set_visible(
                matches!(
                    self.route,
                    Route::Api(glint_api::Page::Vault) | Route::Agent(glint_agent::Page::Vault)
                ) || matches!(
                    self.secondary_route,
                    Some(Route::Api(glint_api::Page::Vault))
                        | Some(Route::Agent(glint_agent::Page::Vault))
                ),
                cx,
            );
        });
        self.route_indicator.update(cx, |indicator, cx| {
            indicator.set_state(
                !self.route_back.is_empty(),
                !self.route_forward.is_empty(),
                self.secondary_route.is_some(),
                cx,
            );
        });
        let popped_modules: HashSet<ModuleKind> = self.popouts.keys().copied().collect();
        let git_log_open = self.agent.read(cx).project_git_log_open(cx);
        let terminal_open = self.agent.read(cx).project_terminal_open();
        let terminal_running = self.agent.read(cx).project_terminal_running(cx);
        self.navigation.update(cx, |navigation, cx| {
            navigation.set_state(self.route, cx);
            navigation.set_multi_context_state(self.secondary_route, &popped_modules, cx);
            navigation.set_git_log_open(git_log_open, cx);
            navigation.set_terminal_state(terminal_open, terminal_running, cx);
            navigation.set_customizer_open(self.customizer_open, cx);
            navigation.set_hidden_ids(&self.hidden_nav_ids, cx);
        });
    }
}
