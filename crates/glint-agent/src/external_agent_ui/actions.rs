use super::*;

impl ExternalAgentView {
    pub fn reload_external_agents(&mut self, cx: &mut Context<Self>) {
        self.invalidate();
        let path = crate::external_agent::config_path(&self.anchor);
        match ExternalAgentCatalog::load(&path) {
            Ok(catalog) => {
                self.catalog = catalog;
                let selected = self
                    .selected
                    .clone()
                    .filter(|id| self.catalog.agents.contains_key(id))
                    .or_else(|| self.catalog.agents.keys().next().cloned());
                self.select_external_agent(selected, cx);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.emit(ExternalAgentViewEvent::CatalogChanged);
        cx.notify();
    }

    pub(crate) fn select_external_agent(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.invalidate();
        self.notice = None;
        let config = id
            .as_ref()
            .and_then(|name| self.catalog.agents.get(name))
            .cloned()
            .unwrap_or_default();
        let state = self;
        state.protocol = config.protocol;
        state.enabled = config.enabled;
        state.models = config.models;
        state.default_model = config.default_model;
        state.name.update(cx, |entry, cx| {
            entry.set_value(id.clone().unwrap_or_default(), cx)
        });
        state
            .command
            .update(cx, |entry, cx| entry.set_value(config.command, cx));
        state.args.update(cx, |entry, cx| {
            entry.set_value(
                serde_json::to_string(&config.args).unwrap_or_else(|_| "[]".into()),
                cx,
            )
        });
        state.env.update(cx, |entry, cx| {
            entry.set_value(
                serde_json::to_string(&config.env).unwrap_or_else(|_| "{}".into()),
                cx,
            )
        });
        state.auth_method.update(cx, |entry, cx| {
            entry.set_value(config.auth_method.unwrap_or_default(), cx)
        });
        state
            .description
            .update(cx, |entry, cx| entry.set_value(config.description, cx));
        state.timeout.update(cx, |entry, cx| {
            entry.set_value(config.timeout_seconds.to_string(), cx)
        });
        state.selected = id;
        cx.notify();
    }

    pub(crate) fn apply_external_agent_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let (id, protocol, command, args, auth_method, description) = match preset {
            "antigravity" => (
                "antigravity",
                Protocol::Acp,
                "agy",
                "[\"acp\"]",
                "oauth-personal",
                "Google Antigravity ACP 外部代理（支持 Gemini / Claude / GPT 多模型与原生工具）",
            ),
            "claude-cli" => (
                "claude-code",
                Protocol::ClaudeCli,
                "claude",
                "[]",
                "",
                "Claude Code 原生 CLI 驱动（支持 stream-json 实时事件与原生 --resume 续接）",
            ),
            "codex-cli" => (
                "codex",
                Protocol::CodexCli,
                "codex",
                "[]",
                "",
                "OpenAI Codex 原生 CLI 驱动（支持 JSONL 实时事件与原生 exec resume 续接）",
            ),
            "claude-code" => (
                "claude-code-acp",
                Protocol::Acp,
                "claude-agent-acp",
                "[]",
                "",
                "Claude Code ACP 外部代理（擅长复杂重构与架构审查）",
            ),
            "codex" => (
                "codex-acp",
                Protocol::Acp,
                "codex-acp",
                "[]",
                "",
                "OpenAI Codex ACP 外部代理（擅长代码实现、测试与调试）",
            ),
            _ => (
                "opencode",
                Protocol::Acp,
                "opencode",
                "[\"acp\"]",
                "",
                "OpenCode ACP 外部代理",
            ),
        };
        self.select_external_agent(None, cx);
        let state = self;
        state.protocol = protocol;
        state.name.update(cx, |entry, cx| entry.set_value(id, cx));
        state
            .command
            .update(cx, |entry, cx| entry.set_value(command, cx));
        state.args.update(cx, |entry, cx| entry.set_value(args, cx));
        state
            .auth_method
            .update(cx, |entry, cx| entry.set_value(auth_method, cx));
        state
            .description
            .update(cx, |entry, cx| entry.set_value(description, cx));
        state.notice = Some("已填入预设模板，请确认本机命令可用后点击“保存配置”。".into());
        cx.notify();
    }

    pub(crate) fn save_external_agent(&mut self, remove: bool, cx: &mut Context<Self>) {
        let previous_selected = self.selected.clone();
        let mut evicted_id: Option<String> = None;
        let result = (|| {
            let path = crate::external_agent::config_path(&self.anchor);
            let mut catalog = ExternalAgentCatalog::load(&path)?;
            let mut saved_name = None;
            if remove {
                let target = self
                    .selected
                    .as_deref()
                    .ok_or("请先选择要删除的外部代理")?;
                evicted_id = Some(target.to_owned());
                catalog.agents.remove(target);
            } else {
                let (id, mut config) = self.form_entry(cx)?;
                if self.selected.as_deref() != Some(&id)
                    && catalog.agents.contains_key(&id)
                {
                    return Err("同名外部代理已存在。".into());
                }
                let previous = self
                    .selected
                    .as_deref()
                    .and_then(|old| catalog.agents.get(old))
                    .cloned();
                let keep_cached = previous.as_ref().is_none_or(|old| {
                    old.launch_config_matches(&config)
                        || self.models != old.models
                });
                if keep_cached {
                    config.models = self.models.clone();
                    config.default_model = self.default_model.clone();
                } else {
                    self.models.clear();
                    self.default_model = None;
                }
                if config.models.is_empty() {
                    self.auto_fetched.remove(&id);
                }
                if let Some(old) = &self.selected {
                    catalog.agents.remove(old);
                }
                evicted_id = Some(id.clone());
                catalog.agents.insert(id.clone(), config);
                saved_name = Some(id);
            }
            catalog.save(&path)?;
            self.catalog = catalog;
            self.selected = saved_name;
            Ok::<_, String>(())
        })();
        self.notice = Some(match result {
            Ok(()) => {
                self.invalidate();
                if let Some(old) = previous_selected.as_deref() {
                    crate::external_agent::driver::evict_agent(old);
                }
                if let Some(cur) = evicted_id.as_deref() {
                    crate::external_agent::driver::evict_agent(cur);
                }
                if remove {
                    let next = self.catalog.agents.keys().next().cloned();
                    self.select_external_agent(next, cx);
                }
                cx.emit(ExternalAgentViewEvent::CatalogChanged);
                "已保存，可在输入框模型菜单选择直连对话，或由主 Agent 按需委派。".into()
            }
            Err(error) => error,
        });
        cx.notify();
    }

    pub(crate) fn install_external_agent(
        &mut self,
        recipe: InstallRecipe,
        installed_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(package) = recipe.package else {
            cx.open_url(recipe.docs_url);
            return;
        };
        if self.installing.is_some() {
            return;
        }
        let label = recipe.label;
        let updating = installed_path.is_some();
        let prefer_npm = recipe.prefers_npm_for(installed_path.as_deref());
        let pm_hint = self.resolved_package_manager(prefer_npm);
        let display_cmd = if updating {
            recipe
                .update_command_for(pm_hint)
                .unwrap_or_else(|| format!("npm install -g {package}@latest"))
        } else {
            recipe
                .command_for(pm_hint)
                .unwrap_or_else(|| format!("npm install -g {package}"))
        };
        let action_label = if updating { "更新" } else { "安装" };
        match provider::Job::start(async move {
            run_package_global_install(package, prefer_npm, installed_path).await
        }) {
            Err(error) => {
                self.notice = Some(error);
            }
            Ok(task) => {
                self.installing_bun = false;
                self.install_log = None;
                self.notice = Some(format!(
                    "正在{action_label} {label}（{display_cmd}），请稍候…"
                ));
                self.installing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.installing = None;
                        this.detected_command.borrow_mut().take();
                        this.detected_pm.borrow_mut().take();
                        match result {
                            Ok((pm, log)) => {
                                if !log.is_empty() {
                                    this.install_log = Some(log);
                                }
                                this.notice = Some(format!(
                                    "{label} 已通过 {} {action_label}完成，正在自动测试连接…",
                                    pm.label()
                                ));
                                this.test_external_agent(cx);
                            }
                            Err(error) => {
                                if let Some((headline, tail)) = error.split_once('\n') {
                                    this.notice = Some(headline.to_owned());
                                    this.install_log = Some(tail.to_owned());
                                } else {
                                    this.notice = Some(error);
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn install_bun(&mut self, cx: &mut Context<Self>) {
        if self.installing.is_some() {
            return;
        }
        match provider::Job::start(async move { run_bun_install().await }) {
            Err(error) => {
                self.notice = Some(error);
            }
            Ok(task) => {
                self.installing_bun = true;
                self.install_log = None;
                self.notice = Some(format!(
                    "正在安装 Bun（{BUN_INSTALL_DISPLAY_COMMAND}），请稍候…"
                ));
                self.installing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.installing = None;
                        this.installing_bun = false;
                        this.detected_command.borrow_mut().take();
                        this.detected_pm.borrow_mut().take();
                        match result {
                            Ok(log) => {
                                if !log.is_empty() {
                                    this.install_log = Some(log);
                                }
                                if detect_command_installed("bun").is_some() {
                                    this.notice = Some(
                                        "Bun 安装完成，现在可点击「一键安装」极速安装外部代理。"
                                            .into(),
                                    );
                                } else {
                                    this.notice = Some(
                                        "Bun 安装脚本已执行完成；若尚未识别，请重启应用后再试。"
                                            .into(),
                                    );
                                }
                            }
                            Err(error) => {
                                if let Some((headline, tail)) = error.split_once('\n') {
                                    this.notice = Some(headline.to_owned());
                                    this.install_log = Some(tail.to_owned());
                                } else {
                                    this.notice = Some(error);
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn test_external_agent(&mut self, cx: &mut Context<Self>) {
        let result = self
            .form_entry(cx)
            .and_then(|(_, config)| {
                let root = self.active_project.clone();
                provider::Job::start(async move {
                    crate::external_agent::driver::probe(&config, root.as_deref()).await
                })
            });
        match result {
            Err(error) => self.notice = Some(error),
            Ok(task) => {
                self.invalidate();
                let generation = self.generation;
                self.notice = Some(format!(
                    "正在执行 {} 探测…",
                    self.protocol.label()
                ));
                self.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        this.testing = None;
                        match result {
                            Ok(info) => {
                                let name = info.agent_name.as_deref().unwrap_or("ACP Agent");
                                let ver = info
                                    .agent_version
                                    .as_deref()
                                    .map(|v| format!(" {v}"))
                                    .unwrap_or_default();
                                this.notice = Some(format!(
                                    "连接成功 · {name}{ver} (ACP v{})",
                                    info.protocol_version
                                ));
                                this.probe_info = Some(info);
                            }
                            Err(e) => this.notice = Some(e),
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn sync_external_agent_models(&mut self, cx: &mut Context<Self>) {
        let result = self
            .form_entry(cx)
            .and_then(|(id, config)| {
                let root = self.active_project.clone();
                provider::Job::start(async move {
                    crate::external_agent::driver::discover_models(&config, root.as_deref())
                        .await
                        .map(|res| (id, config, res))
                })
            });
        match result {
            Err(error) => self.notice = Some(error),
            Ok(task) => {
                self.invalidate();
                self.syncing_models = true;
                let generation = self.generation;
                self.notice = Some("正在拉取外部代理可用模型列表…".into());
                self.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        this.testing = None;
                        this.syncing_models = false;
                        match result {
                            Ok((id, config, (info, models, default_model))) => {
                                this.probe_info = Some(info);
                                this.models = models.clone();
                                this.default_model = default_model.clone();
                                if models.is_empty() {
                                    this.notice = Some(
                                        "连接成功，但该外部代理未上报模型列表（对话将使用其默认模型）。".into(),
                                    );
                                } else {
                                    let count = models.len();
                                    let default_hint = default_model
                                        .as_deref()
                                        .unwrap_or("-");
                                    this.notice = Some(format!(
                                        "已同步 {count} 个可用模型（默认：{default_hint}）。"
                                    ));
                                    if this
                                        .catalog
                                        .agents
                                        .get(&id)
                                        .is_some_and(|saved| saved.launch_config_matches(&config))
                                    {
                                        cx.emit(ExternalAgentViewEvent::ModelsCached { agent_id: id, models, default_model });
                                    }
                                }
                            }
                            Err(e) => this.notice = Some(e),
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn set_default_model(&mut self, model_id: String, cx: &mut Context<Self>) {
        if self.default_model.as_deref() == Some(model_id.as_str()) {
            return;
        }
        self.default_model = Some(model_id.clone());
        if let Some(agent_id) = self.selected.clone() {
            let path = crate::external_agent::config_path(&self.anchor);
            if let Ok(mut catalog) = ExternalAgentCatalog::load(&path)
                && let Some(entry) = catalog.agents.get_mut(&agent_id)
            {
                entry.default_model = Some(model_id.clone());
                if catalog.save(&path).is_ok() {
                    self.catalog = catalog;
                    cx.emit(ExternalAgentViewEvent::ModelsCached {
                        agent_id,
                        models: self.models.clone(),
                        default_model: self.default_model.clone(),
                    });
                }
            }
        }
        cx.notify();
    }

}
