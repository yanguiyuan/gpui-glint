use super::*;

impl AgentWorkspace {
    pub fn reload_external_agents(&mut self, cx: &mut Context<Self>) {
        self.external_agent_ui.invalidate();
        let path = crate::external_agent::config_path(&self.path);
        match ExternalAgentCatalog::load(&path) {
            Ok(catalog) => {
                self.external_agent_ui.catalog = catalog;
                let selected = self
                    .external_agent_ui
                    .selected
                    .clone()
                    .filter(|id| self.external_agent_ui.catalog.agents.contains_key(id))
                    .or_else(|| self.external_agent_ui.catalog.agents.keys().next().cloned());
                self.select_external_agent(selected, cx);
            }
            Err(error) => self.external_agent_ui.notice = Some(error),
        }
        self.sync_provider(cx);
        cx.notify();
    }

    pub(crate) fn select_external_agent(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.external_agent_ui.invalidate();
        self.external_agent_ui.notice = None;
        let config = id
            .as_ref()
            .and_then(|name| self.external_agent_ui.catalog.agents.get(name))
            .cloned()
            .unwrap_or_default();
        let state = &mut self.external_agent_ui;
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
        let state = &mut self.external_agent_ui;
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
        let previous_selected = self.external_agent_ui.selected.clone();
        let mut evicted_id: Option<String> = None;
        let result = (|| {
            let path = crate::external_agent::config_path(&self.path);
            let mut catalog = ExternalAgentCatalog::load(&path)?;
            let mut saved_name = None;
            if remove {
                let target = self
                    .external_agent_ui
                    .selected
                    .as_deref()
                    .ok_or("请先选择要删除的外部代理")?;
                evicted_id = Some(target.to_owned());
                catalog.agents.remove(target);
            } else {
                let (id, mut config) = self.external_agent_ui.form_entry(cx)?;
                if self.external_agent_ui.selected.as_deref() != Some(&id)
                    && catalog.agents.contains_key(&id)
                {
                    return Err("同名外部代理已存在。".into());
                }
                let previous = self
                    .external_agent_ui
                    .selected
                    .as_deref()
                    .and_then(|old| catalog.agents.get(old))
                    .cloned();
                let keep_cached = previous.as_ref().is_none_or(|old| {
                    old.launch_config_matches(&config)
                        || self.external_agent_ui.models != old.models
                });
                if keep_cached {
                    config.models = self.external_agent_ui.models.clone();
                    config.default_model = self.external_agent_ui.default_model.clone();
                } else {
                    self.external_agent_ui.models.clear();
                    self.external_agent_ui.default_model = None;
                }
                if config.models.is_empty() {
                    self.external_agent_ui.auto_fetched.remove(&id);
                }
                if let Some(old) = &self.external_agent_ui.selected {
                    catalog.agents.remove(old);
                }
                evicted_id = Some(id.clone());
                catalog.agents.insert(id.clone(), config);
                saved_name = Some(id);
            }
            catalog.save(&path)?;
            self.external_agent_ui.catalog = catalog;
            self.external_agent_ui.selected = saved_name;
            Ok::<_, String>(())
        })();
        self.external_agent_ui.notice = Some(match result {
            Ok(()) => {
                self.external_agent_ui.invalidate();
                if let Some(old) = previous_selected.as_deref() {
                    crate::external_agent::driver::evict_agent(old);
                }
                if let Some(cur) = evicted_id.as_deref() {
                    crate::external_agent::driver::evict_agent(cur);
                }
                if remove {
                    let next = self.external_agent_ui.catalog.agents.keys().next().cloned();
                    self.select_external_agent(next, cx);
                }
                self.sync_provider(cx);
                "已保存，可在输入框模型菜单选择直连对话，或由主 Agent 按需委派。".into()
            }
            Err(error) => error,
        });
        cx.notify();
    }

    pub(crate) fn install_external_agent(&mut self, recipe: InstallRecipe, cx: &mut Context<Self>) {
        let Some(package) = recipe.package else {
            cx.open_url(recipe.docs_url);
            return;
        };
        if self.external_agent_ui.installing.is_some() {
            return;
        }
        let label = recipe.label;
        let prefer_npm = recipe.prefers_npm();
        let pm_hint = self.external_agent_ui.resolved_package_manager(prefer_npm);
        let display_cmd = recipe
            .command_for(pm_hint)
            .unwrap_or_else(|| format!("npm install -g {package}"));
        match provider::Job::start(
            async move { run_package_global_install(package, prefer_npm).await },
        ) {
            Err(error) => {
                self.external_agent_ui.notice = Some(error);
            }
            Ok(task) => {
                self.external_agent_ui.installing_bun = false;
                self.external_agent_ui.install_log = None;
                self.external_agent_ui.notice = Some(format!(
                    "正在安装 {label}（{display_cmd}），请稍候…"
                ));
                self.external_agent_ui.installing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.external_agent_ui.installing = None;
                        this.external_agent_ui.detected_command.borrow_mut().take();
                        this.external_agent_ui.detected_pm.borrow_mut().take();
                        match result {
                            Ok((pm, log)) => {
                                if !log.is_empty() {
                                    this.external_agent_ui.install_log = Some(log);
                                }
                                this.external_agent_ui.notice = Some(format!(
                                    "{label} 已通过 {} 安装完成，正在自动测试连接…",
                                    pm.label()
                                ));
                                this.test_external_agent(cx);
                            }
                            Err(error) => {
                                if let Some((headline, tail)) = error.split_once('\n') {
                                    this.external_agent_ui.notice = Some(headline.to_owned());
                                    this.external_agent_ui.install_log = Some(tail.to_owned());
                                } else {
                                    this.external_agent_ui.notice = Some(error);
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
        if self.external_agent_ui.installing.is_some() {
            return;
        }
        match provider::Job::start(async move { run_bun_install().await }) {
            Err(error) => {
                self.external_agent_ui.notice = Some(error);
            }
            Ok(task) => {
                self.external_agent_ui.installing_bun = true;
                self.external_agent_ui.install_log = None;
                self.external_agent_ui.notice = Some(format!(
                    "正在安装 Bun（{BUN_INSTALL_DISPLAY_COMMAND}），请稍候…"
                ));
                self.external_agent_ui.installing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.external_agent_ui.installing = None;
                        this.external_agent_ui.installing_bun = false;
                        this.external_agent_ui.detected_command.borrow_mut().take();
                        this.external_agent_ui.detected_pm.borrow_mut().take();
                        match result {
                            Ok(log) => {
                                if !log.is_empty() {
                                    this.external_agent_ui.install_log = Some(log);
                                }
                                if detect_command_installed("bun").is_some() {
                                    this.external_agent_ui.notice = Some(
                                        "Bun 安装完成，现在可点击「一键安装」极速安装外部代理。"
                                            .into(),
                                    );
                                } else {
                                    this.external_agent_ui.notice = Some(
                                        "Bun 安装脚本已执行完成；若尚未识别，请重启应用后再试。"
                                            .into(),
                                    );
                                }
                            }
                            Err(error) => {
                                if let Some((headline, tail)) = error.split_once('\n') {
                                    this.external_agent_ui.notice = Some(headline.to_owned());
                                    this.external_agent_ui.install_log = Some(tail.to_owned());
                                } else {
                                    this.external_agent_ui.notice = Some(error);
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
            .external_agent_ui
            .form_entry(cx)
            .and_then(|(_, config)| {
                let root = self.history.active().project.clone();
                provider::Job::start(async move {
                    crate::external_agent::driver::probe(&config, root.as_deref()).await
                })
            });
        match result {
            Err(error) => self.external_agent_ui.notice = Some(error),
            Ok(task) => {
                self.external_agent_ui.invalidate();
                let generation = self.external_agent_ui.generation;
                self.external_agent_ui.notice = Some(format!(
                    "正在执行 {} 探测…",
                    self.external_agent_ui.protocol.label()
                ));
                self.external_agent_ui.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.external_agent_ui.generation != generation {
                            return;
                        }
                        this.external_agent_ui.testing = None;
                        match result {
                            Ok(info) => {
                                let name = info.agent_name.as_deref().unwrap_or("ACP Agent");
                                let ver = info
                                    .agent_version
                                    .as_deref()
                                    .map(|v| format!(" {v}"))
                                    .unwrap_or_default();
                                this.external_agent_ui.notice = Some(format!(
                                    "连接成功 · {name}{ver} (ACP v{})",
                                    info.protocol_version
                                ));
                                this.external_agent_ui.probe_info = Some(info);
                            }
                            Err(e) => this.external_agent_ui.notice = Some(e),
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
            .external_agent_ui
            .form_entry(cx)
            .and_then(|(id, config)| {
                let root = self.history.active().project.clone();
                provider::Job::start(async move {
                    crate::external_agent::driver::discover_models(&config, root.as_deref())
                        .await
                        .map(|res| (id, config, res))
                })
            });
        match result {
            Err(error) => self.external_agent_ui.notice = Some(error),
            Ok(task) => {
                self.external_agent_ui.invalidate();
                self.external_agent_ui.syncing_models = true;
                let generation = self.external_agent_ui.generation;
                self.external_agent_ui.notice = Some("正在拉取外部代理可用模型列表…".into());
                self.external_agent_ui.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.external_agent_ui.generation != generation {
                            return;
                        }
                        this.external_agent_ui.testing = None;
                        this.external_agent_ui.syncing_models = false;
                        match result {
                            Ok((id, config, (info, models, default_model))) => {
                                this.external_agent_ui.probe_info = Some(info);
                                this.external_agent_ui.models = models.clone();
                                this.external_agent_ui.default_model = default_model.clone();
                                if models.is_empty() {
                                    this.external_agent_ui.notice = Some(
                                        "连接成功，但该外部代理未上报模型列表（对话将使用其默认模型）。".into(),
                                    );
                                } else {
                                    let count = models.len();
                                    let default_hint = default_model
                                        .as_deref()
                                        .unwrap_or("-");
                                    this.external_agent_ui.notice = Some(format!(
                                        "已同步 {count} 个可用模型（默认：{default_hint}）。"
                                    ));
                                    if this
                                        .external_agent_ui
                                        .catalog
                                        .agents
                                        .get(&id)
                                        .is_some_and(|saved| saved.launch_config_matches(&config))
                                    {
                                        this.cache_external_agent_models(
                                            &id,
                                            models,
                                            default_model,
                                            cx,
                                        );
                                    }
                                }
                            }
                            Err(e) => this.external_agent_ui.notice = Some(e),
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

}
