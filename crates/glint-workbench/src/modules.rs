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
                    if let Some(apps) = self.views.get::<glint_app::Applications>(ModuleKind::Apps) {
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
                if !self.try_dispatch_route_via_command_bus(route, window, cx) {
                    self.dispatch(Action::Navigate(route), window, cx);
                }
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
                if self.panes.secondary.is_some() {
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
                self.popout_route(self.panes.primary, window, cx);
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

    pub(super) fn vault(&self) -> Option<Entity<glint_vault::VaultPage>> {
        self.platform.shared_services.get("vault")
    }

    pub(super) fn plugin_host(&self) -> Option<Entity<glint_plugin_host::PluginHost>> {
        self.platform.shared_services.get("plugin_host")
    }

    fn try_dispatch_route_via_command_bus(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command_id = match route {
            Route::Plugins => "plugins.open",
            Route::Settings => "settings.open",
            Route::Apps => "app.open_manager",
            Route::Api(glint_api::Page::Vault) => "vault.open",
            _ => return false,
        };
        let ctx = glint_platform::command::CommandContext {
            caller: glint_platform::command::CommandCaller::User,
            active_scope: glint_platform::command::CommandScope::Application,
            workspace: Some(self.platform.workspace_session.epoch().workspace.clone()),
        };
        let Ok(result) = self
            .platform
            .command_bus
            .invoke(command_id, &ctx, &serde_json::json!({}))
        else {
            return false;
        };
        if let Some(uri) = result["resource_uri"].as_str()
            && let Ok(resource) = uri.parse::<glint_platform::resource::ResourceId>()
        {
            return self
                .open_resource(
                    &resource,
                    &glint_platform::resource::OpenOptions::default(),
                    window,
                    cx,
                )
                .is_ok();
        }
        self.dispatch(Action::Navigate(route), window, cx);
        true
    }

    pub(super) fn sync_disabled_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        let (disabled_ids, enabled_ids): (Vec<String>, Vec<String>) = {
            let host_ref = plugin_host.read(cx);
            let disabled = host_ref.disabled().iter().cloned().collect();
            let enabled = host_ref
                .enabled_catalog()
                .into_iter()
                .map(|p| p.manifest.id)
                .collect();
            (disabled, enabled)
        };
        for id in &enabled_ids {
            self.platform.command_bus.set_feature_enabled(id, true);
        }
        if disabled_ids.is_empty() {
            return;
        }
        let settings = self
            .views
            .get::<settings_ui::SettingsWorkspace>(ModuleKind::Settings);
        for id in &disabled_ids {
            self.platform.command_bus.set_feature_enabled(id, false);
            if let Some(settings) = &settings {
                settings.update(cx, |ws, cx| {
                    ws.unregister_owner(id, cx);
                });
            }
        }
    }

    pub(super) fn sync_language_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        let (syntax_specs, language_servers, text_transforms) = {
            let host_ref = plugin_host.read(cx);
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

    fn subscribe_review(&mut self, review: Entity<glint_review::ReviewWorkspace>, cx: &mut Context<Self>) {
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
                    this.set_route_and_persist(Route::Agent(glint_agent::Page::Projects), true, cx);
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
                    this.set_route_and_persist(Route::Agent(glint_agent::Page::Projects), true, cx);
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
                    this.set_route_and_persist(Route::Apps, true, cx);
                    let apps = this.module_entity::<glint_app::Applications>(ModuleKind::Apps, cx);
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
        if let Some(review) = self.views.get::<glint_review::ReviewWorkspace>(ModuleKind::Review) {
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
                if let Some(review) = this.views.get::<glint_review::ReviewWorkspace>(ModuleKind::Review) {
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

    fn register_settings(&mut self, settings: Entity<settings_ui::SettingsWorkspace>, cx: &mut Context<Self>) {
        let review_settings = self.ensure_review_settings(cx);
        let agent = self.agent.clone();
        let vault = self.vault();
        let weak_wb = cx.entity().downgrade();
        let on_before_open_review: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
            let weak_wb = weak_wb.clone();
            cx.defer(move |cx| {
                let _ = weak_wb.update(cx, |this, cx| {
                    this.sync_review_model_options(cx);
                });
            });
        });
        settings.update(cx, |ws, cx| {
            ws.register_for_owner(
                "glint.agent",
                Box::new(glint_agent::AgentSettingsContributor::new(agent)),
                cx,
            );
            ws.register_for_owner(
                "glint.review",
                Box::new(glint_review::ReviewSettingsContributor::new(
                    review_settings,
                    Some(on_before_open_review),
                )),
                cx,
            );
            if let Some(vault) = vault {
                ws.register_for_owner(
                    "glint.vault",
                    Box::new(glint_vault::VaultSettingsContributor::new(vault)),
                    cx,
                );
            }
        });
    }

    pub(super) fn open_settings_section(
        &mut self,
        section_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let settings = self.module_entity::<settings_ui::SettingsWorkspace>(ModuleKind::Settings, cx);
        if let Some(id) = section_id {
            settings.update(cx, |ws, cx| ws.select_section(id, None, cx));
        }
        self.set_route_and_persist(Route::Settings, true, cx);
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(super) fn sync_web_tweaks(&self, cx: &mut Context<Self>) {
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        if let Some(web) = self.views.get::<glint_web::WebWorkspace>(ModuleKind::Web) {
            let tweaks = application::web_tweaks(plugin_host.read(cx));
            web.update(cx, |web, cx| web.sync_managed_tweaks(tweaks, cx));
        }
    }

    pub(super) fn sync_web_sidebars(&mut self, cx: &mut Context<Self>) {
        let Some(web) = self.views.get::<glint_web::WebWorkspace>(ModuleKind::Web) else {
            return;
        };
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        let specs = plugin_host.read(cx).web_sidebar_plugins();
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
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        let actions: Vec<gpui_glint::components::EditorContextAction> = plugin_host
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
                    if let Some(review) = this.views.get::<glint_review::ReviewWorkspace>(ModuleKind::Review) {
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
                    let review = this.module_entity::<glint_review::ReviewWorkspace>(ModuleKind::Review, cx);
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
        let Some(plugin_host) = self.plugin_host() else {
            return;
        };
        let Some(spec) = plugin_host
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
                let web = self.module_entity::<glint_web::WebWorkspace>(ModuleKind::Web, cx);
                self.set_route_and_persist(Route::Web, true, cx);
                web.update(cx, |web, cx| {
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
                self.set_route_and_persist(Route::Agent(glint_agent::Page::Chat), true, cx);
                self.sync_navigation(cx);
                cx.notify();
            }
        }
    }

    // Hook up cross-feature interactions once, after the view is in the registry.
    pub(super) fn on_module_mounted(&mut self, kind: ModuleKind, cx: &mut Context<Self>) {
        match kind {
            ModuleKind::Db => {
                let split = self.panes.secondary.is_some();
                if let Some(db) = self.views.get::<glint_db::DbWorkspace>(kind) {
                    db.update(cx, |db, cx| db.set_host_split_pane(split, cx));
                }
            }
            ModuleKind::Review => {
                if let Some(review) = self.views.get::<glint_review::ReviewWorkspace>(kind) {
                    self.subscribe_review(review, cx);
                }
            }
            ModuleKind::Settings => {
                if let Some(settings) = self.views.get::<settings_ui::SettingsWorkspace>(kind) {
                    self.register_settings(settings, cx);
                }
            }
            ModuleKind::Apps => {
                if let (Some(tasks), Some(apps)) = (
                    self.task_menu_slot.get(),
                    self.views.get::<glint_app::Applications>(kind),
                ) {
                    tasks.update(cx, |tasks, cx| tasks.set_apps(apps, cx));
                }
            }
            ModuleKind::Web => {
                self.synced_web_sidebars.clear();
                self.sync_web_sidebars(cx);
            }
            #[cfg(feature = "markdown")]
            ModuleKind::Markdown => application::markdown::connect(self, cx),
            _ => {}
        }
    }
    pub(super) fn open_resource(
        &mut self,
        resource: &glint_platform::resource::ResourceId,
        options: &glint_platform::resource::OpenOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), glint_platform::resource::OpenError> {
        let resolved = self.platform.openers.resolve(resource, options)?;
        match resolved.target {
            resources::OpenRouteAction::Navigate(route) => {
                self.dispatch(Action::Navigate(route), window, cx);
            }
            #[cfg(feature = "markdown")]
            resources::OpenRouteAction::OpenMarkdownFile(path) => {
                application::markdown::open(self, vec![path], window, cx);
            }
            resources::OpenRouteAction::OpenApiRequest { .. } => {
                self.dispatch(
                    Action::Navigate(Route::Api(glint_api::Page::Requests)),
                    window,
                    cx,
                );
            }
            resources::OpenRouteAction::OpenApiEnvironment { .. } => {
                self.dispatch(
                    Action::Navigate(Route::Api(glint_api::Page::Environments)),
                    window,
                    cx,
                );
            }
            resources::OpenRouteAction::OpenDbQuery { .. } => {
                let id = self.platform.tabs.allocate_item_id();
                if let Ok(item) = self.platform.item_registry.create(
                    glint_db::items::DB_QUERY_ITEM_TYPE,
                    id,
                    Some(resource),
                    cx,
                ) {
                    tab_bar_ui::open_tab_item(
                        self,
                        item,
                        glint_workbench_core::pane::OpenMode::ReuseExisting,
                        cx,
                    );
                } else {
                    self.dispatch(Action::Navigate(Route::Db), window, cx);
                }
            }
            resources::OpenRouteAction::OpenDbTable { .. } => {
                let id = self.platform.tabs.allocate_item_id();
                if let Ok(item) = self.platform.item_registry.create(
                    glint_db::items::DB_TABLE_ITEM_TYPE,
                    id,
                    Some(resource),
                    cx,
                ) {
                    tab_bar_ui::open_tab_item(
                        self,
                        item,
                        glint_workbench_core::pane::OpenMode::ReuseExisting,
                        cx,
                    );
                } else {
                    self.dispatch(Action::Navigate(Route::Db), window, cx);
                }
            }
            resources::OpenRouteAction::OpenWebBrowser { .. } => {
                let id = self.platform.tabs.allocate_item_id();
                if let Ok(item) = self.platform.item_registry.create(
                    glint_web::browser_item::WEB_BROWSER_ITEM_TYPE,
                    id,
                    Some(resource),
                    cx,
                ) {
                    tab_bar_ui::open_tab_item(
                        self,
                        item,
                        glint_workbench_core::pane::OpenMode::ReuseExisting,
                        cx,
                    );
                } else {
                    self.dispatch(Action::Navigate(Route::Web), window, cx);
                }
            }
            resources::OpenRouteAction::OpenIdeFile { .. } => {
                let id = self.platform.tabs.allocate_item_id();
                if let Ok(item) = self.platform.item_registry.create(
                    glint_ide::items::IDE_EDITOR_ITEM_TYPE,
                    id,
                    Some(resource),
                    cx,
                ) {
                    tab_bar_ui::open_tab_item(
                        self,
                        item,
                        glint_workbench_core::pane::OpenMode::ReuseExisting,
                        cx,
                    );
                } else {
                    self.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Projects)),
                        window,
                        cx,
                    );
                }
            }
            resources::OpenRouteAction::OpenAgentSession { .. } => {
                let id = self.platform.tabs.allocate_item_id();
                if let Ok(item) = self.platform.item_registry.create(
                    glint_agent::items::AGENT_SESSION_ITEM_TYPE,
                    id,
                    Some(resource),
                    cx,
                ) {
                    tab_bar_ui::open_tab_item(
                        self,
                        item,
                        glint_workbench_core::pane::OpenMode::ReuseExisting,
                        cx,
                    );
                } else {
                    self.dispatch(
                        Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                        window,
                        cx,
                    );
                }
            }
            resources::OpenRouteAction::OpenVault { .. } => {
                self.dispatch(
                    Action::Navigate(Route::Api(glint_api::Page::Vault)),
                    window,
                    cx,
                );
            }
            resources::OpenRouteAction::OpenPlugins { .. } => {
                self.dispatch(Action::Navigate(Route::Plugins), window, cx);
            }
            resources::OpenRouteAction::OpenSettings { section_id } => {
                self.open_settings_section(section_id, cx);
            }
        }
        Ok(())
    }

    pub(super) fn open_markdown_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = glint_platform::resource::OpenOptions {
            external_caller: true,
            ..Default::default()
        };
        for path in paths {
            let resource = glint_platform::resource::ResourceId::local_file(&path);
            if let Err(err) = self.open_resource(&resource, &options, window, cx) {
                tracing::warn!(uri = %resource.as_str(), error = ?err, "failed to open external file");
            }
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
                if !self.panes.secondary.is_some_and(|sec| sec.module() == next.module()) {
                    self.deactivate_leaving_route(next, window, cx);
                }
                self.activate_route_entity(next, window, cx);
                self.set_route_and_persist(next, true, cx);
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
                    self.panes.primary,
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
        if let Some(vault) = self.vault() {
            vault.update(cx, |vault, cx| {
                vault.set_visible(
                    matches!(
                        self.panes.primary,
                        Route::Api(glint_api::Page::Vault) | Route::Agent(glint_agent::Page::Vault)
                    ) || matches!(
                        self.panes.secondary,
                        Some(Route::Api(glint_api::Page::Vault))
                            | Some(Route::Agent(glint_agent::Page::Vault))
                    ),
                    cx,
                );
            });
        }
        self.route_indicator.update(cx, |indicator, cx| {
            indicator.set_state(
                !self.panes.history().is_empty(),
                self.panes.can_forward(),
                self.panes.secondary.is_some(),
                cx,
            );
        });
        let popped_modules: HashSet<ModuleKind> = self.popouts.keys().copied().collect();
        let git_log_open = self.agent.read(cx).project_git_log_open(cx);
        let terminal_open = self.agent.read(cx).project_terminal_open();
        let terminal_running = self.agent.read(cx).project_terminal_running(cx);
        self.navigation.update(cx, |navigation, cx| {
            navigation.set_state(self.panes.primary, cx);
            navigation.set_multi_context_state(self.panes.secondary, &popped_modules, cx);
            navigation.set_git_log_open(git_log_open, cx);
            navigation.set_terminal_state(terminal_open, terminal_running, cx);
            navigation.set_customizer_open(self.customizer_open, cx);
            navigation.set_hidden_ids(&self.hidden_nav_ids, cx);
        });
    }
}
