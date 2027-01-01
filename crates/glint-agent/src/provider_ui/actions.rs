use super::*;

impl AgentWorkspace {
    /// The "+" menu above the provider list: an API provider or a ChatGPT subscription.
    pub(crate) fn add_provider_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let content = div()
            .flex()
            .flex_col()
            .child(
                MenuItem::new("add-api-provider", "添加 API 供应商")
                    .icon(Icon::Globe)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "add-api-provider".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.provider_settings.add_menu_open = false;
                        this.add_provider(provider::Kind::Compatible, window, cx);
                    })),
            )
            .child(
                MenuItem::new("add-chatgpt-provider", "连接 ChatGPT 订阅")
                    .icon(Icon::User)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "add-chatgpt-provider".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.provider_settings.add_menu_open = false;
                        this.add_provider(provider::Kind::ChatGpt, window, cx);
                    })),
            )
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("订阅授权保存在本机，无需 API Key"),
            );
        let trigger = IconButton::new(Icon::Plus, "添加供应商")
            .plain()
            .theme(self.theme(cx))
            .render()
            .debug_selector(|| "add-provider-trigger".into());
        let weak = cx.entity().downgrade();
        div().flex_shrink_0().child(
            Popover::new("provider-add-menu", trigger, content)
                .open(self.provider_settings.add_menu_open)
                .width(196.)
                .padding(4.)
                .theme(self.theme(cx))
                .on_open_change(move |open, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.provider_settings.add_menu_open = open;
                        cx.notify();
                    });
                }),
        )
    }

    pub(crate) fn catalog_path(&self) -> PathBuf {
        self.path.with_file_name("providers.json")
    }

    pub(crate) fn sync_provider(&mut self, cx: &mut Context<Self>) {
        self.provider = self.catalog.current();
        let options = terminal_ai_options(&self.catalog, &self.external_agent_ui.read(cx).catalog);
        self.provider_settings
            .sync_terminal_ai_select(&self.catalog, options, cx);
        let active_external = self.session_external_agent(self.history.active);
        let active_external_model = self.session_external_model(self.history.active);
        let chip = model_chip(
            &self.catalog,
            &self.external_agent_ui.read(cx).catalog,
            active_external.as_deref(),
            active_external_model.as_deref(),
        );
        let model_enabled = self.active_model_enabled(cx);
        self.composer.update(cx, |composer, cx| {
            composer.set_menu_chip(chip, cx);
            composer.set_disabled(
                !model_enabled || self.active_run().preparing.is_some(),
                cx,
            );
        });
        self.sync_context_usage(cx);
        self.context_models = None;
        self.refresh_context_models(cx);
        cx.notify();
    }

    pub(crate) fn cache_context_windows(
        &mut self,
        id: Uuid,
        origin: &str,
        models: Vec<String>,
        windows: HashMap<String, u64>,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self
            .catalog
            .providers
            .iter_mut()
            .find(|profile| profile.id == id && profile.base_url == origin)
        else {
            return;
        };
        let changed = profile.model_context_windows != windows;
        profile.model_context_windows = windows.clone();
        if changed {
            let _ = self.catalog.save(&self.catalog_path());
        }
        if self.provider_settings.selected == Some(id)
            && self
                .provider_settings
                .url
                .read(cx)
                .value()
                .trim()
                .trim_end_matches('/')
                == origin
        {
            self.provider_settings.available_models = models;
            self.provider_settings.context_windows = windows;
            self.provider_settings.context_origin = origin.to_owned();
        }
        if self.provider.id == id {
            self.provider = self.catalog.current();
        }
        self.sync_context_usage(cx);
        cx.notify();
    }

    pub(crate) fn choose_model(&mut self, value: &str, cx: &mut Context<Self>) {
        let previous_model = self.feed_selection(cx);
        let result = (|| {
            if self.session_busy(self.history.active) {
                return Err("请先停止当前回复，再切换模型".to_owned());
            }
            if let Some(rest) = value.strip_prefix("external:") {
                if self.history.active().partner_id.is_some() {
                    return Err(
                        "伙伴会话暂不支持切换为外部 Agent，请新建普通会话或使用内置模型。"
                            .to_owned(),
                    );
                }
                let needs_reload = {
                    let catalog = &self.external_agent_ui.read(cx).catalog;
                    !catalog.agents.contains_key(rest)
                        && !rest
                            .split_once(':')
                            .is_some_and(|(id, _)| catalog.agents.contains_key(id))
                };
                if needs_reload {
                    if let Ok(loaded) = crate::external_agent::ExternalAgentCatalog::load(
                        &crate::external_agent::config_path(&self.path),
                    ) {
                        self.external_agent_ui
                            .update(cx, |view, _| view.catalog = loaded);
                    }
                }
                let (agent_id, chosen_model): (String, Option<String>) = {
                    let catalog = &self.external_agent_ui.read(cx).catalog;
                    if catalog.agents.contains_key(rest) {
                        (rest.to_owned(), None)
                    } else if let Some(prefix_match) = catalog
                        .agents
                        .keys()
                        .filter(|id| {
                            rest.strip_prefix(id.as_str())
                                .is_some_and(|tail| tail.starts_with(':'))
                        })
                        .max_by_key(|id| id.len())
                        .cloned()
                    {
                        let model = rest[prefix_match.len() + 1..].to_owned();
                        (prefix_match, (!model.is_empty()).then_some(model))
                    } else if let Some((id, model)) = rest.split_once(':') {
                        (
                            id.to_owned(),
                            (!model.is_empty()).then_some(model.to_owned()),
                        )
                    } else {
                        (rest.to_owned(), None)
                    }
                };
                let Some(ext_cfg) = self
                    .external_agent_ui
                    .read(cx)
                    .catalog
                    .get_enabled(&agent_id)
                    .cloned()
                else {
                    return Err(format!("外部代理 `{agent_id}` 未启用或已删除"));
                };
                let effective_model = chosen_model.or_else(|| {
                    ext_cfg
                        .default_model
                        .clone()
                        .or_else(|| ext_cfg.models.first().map(|m| m.id.clone()))
                });
                self.history.active_external_agent = Some(agent_id.clone());
                self.history.active_external_model = effective_model.clone();
                let active_id = self.history.active;
                let from_label = previous_model
                    .as_ref()
                    .map(|sel| sel.compact_label())
                    .unwrap_or_else(|| "原代理".into());
                let to_label = match &effective_model {
                    Some(m) => format!("外部代理 {agent_id} ({m})"),
                    None => format!("外部代理 {agent_id}"),
                };
                let changed_agent = {
                    let session = self.history.active_mut();
                    let agent_changed = session.external_agent.as_deref() != Some(&agent_id);
                    let had_messages = !session.messages.is_empty();
                    session.external_agent = Some(agent_id.clone());
                    session.external_model = effective_model;
                    if agent_changed {
                        session.external_session_id = None;
                        if had_messages {
                            session.pending_handoff = Some(model::SessionHandoff {
                                from_label,
                                to_label,
                                time: chrono::Local::now(),
                            });
                        }
                    }
                    agent_changed
                };
                if changed_agent {
                    crate::external_agent::driver::evict_session(active_id);
                }
                self.save(cx);
                if ext_cfg.models.is_empty() {
                    self.maybe_fetch_external_models(agent_id, cx);
                }
                return Ok::<_, String>(());
            }

            let (id, model) = value.split_once(':').ok_or("模型选择无效")?;
            let id = Uuid::parse_str(id).map_err(|_| "供应商 ID 无效")?;
            let mut next = self.catalog.clone();
            next.activate(id, model.to_owned())?;
            next.save(&self.catalog_path())?;
            self.catalog = next;
            self.history.active_external_agent = None;
            self.history.active_external_model = None;
            let active_id = self.history.active;
            let from_label = previous_model
                .as_ref()
                .map(|sel| sel.compact_label())
                .unwrap_or_else(|| "外部代理".into());
            let to_label = format!("{} ({model})", self.catalog.current().name);
            let mut changed = false;
            {
                let session = self.history.active_mut();
                if session.partner_id.is_none() && session.external_agent.is_some() {
                    let had_messages = !session.messages.is_empty();
                    session.external_agent = None;
                    session.external_model = None;
                    session.external_session_id = None;
                    if had_messages {
                        session.pending_handoff = Some(model::SessionHandoff {
                            from_label,
                            to_label,
                            time: chrono::Local::now(),
                        });
                    }
                    changed = true;
                }
            }
            if changed {
                crate::external_agent::driver::evict_session(active_id);
            }
            self.save(cx);
            Ok::<_, String>(())
        })();
        self.provider_error = result.err();
        self.sync_provider(cx);
        if self.provider_error.is_none() {
            self.record_model_change(previous_model, cx);
        }
    }

    pub(crate) fn edited_provider(&self, cx: &App) -> provider::Config {
        let settings = &self.provider_settings;
        let url = settings
            .url
            .read(cx)
            .value()
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let mut config = settings.original.clone();
        config.credential_store = Some(self.path.clone());
        config.kind = settings.kind;
        config.protocol = settings.protocol;
        config.enabled = true;
        config.response_timeout_seconds =
            parse_response_timeout(settings.response_timeout.read(cx).value())
                .unwrap_or(settings.original.response_timeout_seconds);
        config.max_output_tokens =
            parse_max_output_tokens(settings.max_output_tokens.read(cx).value())
                .unwrap_or(settings.original.max_output_tokens);
        config.name = settings.name.read(cx).value().trim().to_owned();
        config.model = settings.default_model.clone();
        config.models = settings.models.clone();
        config.model_context_windows = if settings.context_origin == url {
            settings.context_windows.clone()
        } else {
            HashMap::new()
        };
        config.context_window_overrides = settings
            .models
            .iter()
            .filter_map(|model| {
                let input = settings.window_inputs.get(model)?;
                parse_context_window(input.read(cx).value())
                    .ok()
                    .flatten()
                    .map(|value| (model.clone(), value))
            })
            .collect();
        config.api_key_env = if settings.use_env {
            Some(settings.key_env.read(cx).value().trim().to_owned())
        } else {
            None
        };
        if url != config.base_url {
            config.credential_id = Uuid::new_v4();
            let old = reqwest::Url::parse(&config.base_url).ok();
            let new = reqwest::Url::parse(&url).ok();
            if old.as_ref().map(|url| url.origin()) != new.as_ref().map(|url| url.origin()) {
                config.models_url = None;
            }
        }
        config.base_url = url;
        config
    }

    pub(crate) fn stash_provider(&mut self, cx: &App) {
        if let Some(id) = self.provider_settings.selected {
            let config = self.edited_provider(cx);
            let key = self.provider_settings.key.read(cx).value().to_owned();
            self.provider_settings
                .drafts
                .insert(id, (config, key, self.provider_settings.use_env));
        }
    }

    pub(crate) fn select_provider(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_provider(cx);
        let draft = self.provider_settings.drafts.get(&id).cloned().or_else(|| {
            self.catalog
                .providers
                .iter()
                .find(|provider| provider.id == id)
                .cloned()
                .map(|config| {
                    let use_env = config.api_key_env.is_some();
                    (config, String::new(), use_env)
                })
        });
        if let Some((config, key, use_env)) = draft {
            let prefetch = config.clone();
            self.provider_settings.load(config, key, use_env, cx);
            self.provider_settings.section = Section::Provider;
            self.maybe_prefetch_deepseek_balance(&prefetch, cx);
            window.focus(&self.provider_settings.name.focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(crate) fn add_provider(&mut self, kind: provider::Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_provider(cx);
        let config = provider::Config {
            kind,
            credential_store: Some(self.path.clone()),
            name: if kind == provider::Kind::ChatGpt {
                "ChatGPT"
            } else {
                "新供应商"
            }
            .into(),
            ..provider::Config::default()
        };
        let id = config.id;
        self.catalog.providers.push(config.clone());
        self.provider_settings
            .load(config, String::new(), false, cx);
        self.provider_settings.section = Section::Provider;
        self.provider_settings.tab = ProviderTab::Connection;
        self.provider_settings.pending_host_selection =
            Some(provider_ui::settings_ids::provider_item_id(id).into());
        window.focus(&self.provider_settings.name.focus_handle(cx), cx);
        debug_assert_eq!(self.provider_settings.selected, Some(id));
        cx.notify();
    }

    pub(crate) fn provider_remove_button(
        &self,
        id: Uuid,
        row_group: SharedString,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.provider_file_state.is_injected(id) {
            return None;
        }
        let p = self.theme(cx).palette();
        Some(
            div()
                .id(gpui::SharedString::from(format!("remove-provider-{id}")))
                .debug_selector(move || format!("remove-provider-{id}"))
                .size(px(22.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .opacity(0.)
                .group_hover(row_group, |style| style.opacity(1.))
                .hover(|style| style.bg(rgb(p.border)))
                .cursor_pointer()
                .child(Icon::Trash.render(13.).text_color(rgb(p.text_muted)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.request_remove_provider(id, cx);
                }))
                .into_any_element(),
        )
    }

    /// 侧栏的「移除」先弹确认框，避免误删。
    pub(crate) fn request_remove_provider(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.provider_settings.confirming_remove = Some(id);
        cx.notify();
    }

    pub(crate) fn dismiss_remove_provider(&mut self, cx: &mut Context<Self>) {
        self.provider_settings.confirming_remove = None;
        cx.notify();
    }

    /// 删除供应商：清掉本地密钥和 ChatGPT 授权，正在使用的会自动换到别的供应商。
    pub(crate) fn remove_provider(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let previous_model = self.feed_selection(cx);
        if self.provider_settings.confirming_remove != Some(id) {
            return;
        }
        self.provider_settings.confirming_remove = None;
        let mut warning = None;
        let next = (|| {
            if self.provider_file_state.is_injected(id) {
                return Err("这个供应商来自供应商配置文件，请在 Magpie 里移除".to_owned());
            }
            if self.catalog.active == Some(id) && self.any_run_busy() {
                return Err("请先停止当前回复，再移除正在使用的供应商".to_owned());
            }
            let mut catalog = self.catalog.clone();
            let removed = catalog.remove(id).ok_or("供应商不存在")?;
            if removed.kind == provider::Kind::ChatGpt {
                warning = chatgpt::forget(&removed).err();
            }
            if let Err(error) = removed.remove_key() {
                warning.get_or_insert(error);
            }
            catalog.save(&self.catalog_path())?;
            Ok::<_, String>(catalog)
        })();
        match next {
            Ok(catalog) => {
                self.catalog = catalog;
                self.provider_settings.drafts.remove(&id);
                self.sync_provider(cx);
                self.record_model_change(previous_model, cx);
                if self.provider_settings.selected == Some(id) {
                    match self.catalog.providers.first().cloned() {
                        Some(config) => {
                            self.provider_settings
                                .load(config, String::new(), false, cx)
                        }
                        None => {
                            self.provider_settings.selected = None;
                            self.provider_settings.kind = provider::Kind::Compatible;
                        }
                    }
                }
                self.provider_settings.message =
                    Some(warning.unwrap_or_else(|| "已移除供应商。".into()));
            }
            Err(error) => self.provider_settings.message = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn provider_remove_dialog(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(id) = self.provider_settings.confirming_remove else {
            return gpui::div().into_any_element();
        };
        let name = self
            .catalog
            .providers
            .iter()
            .find(|provider| provider.id == id)
            .map(|provider| provider.name.clone())
            .unwrap_or_else(|| "这个供应商".into());
        let active = self.catalog.active == Some(id);
        let description = if active {
            "将删除这个供应商的配置和已保存的密钥，当前对话会切换到其他可用的供应商。聊天记录会保留。"
        } else {
            "将删除这个供应商的配置和已保存的密钥。聊天记录会保留。"
        };
        let weak_cancel = cx.entity().downgrade();
        let weak_confirm = cx.entity().downgrade();
        gpui_glint::components::ConfirmDialog::new(
            "provider-remove-dialog",
            format!("移除“{name}”？"),
        )
        .description(description)
        .confirm_label("移除供应商")
        .danger(true)
        .cancel_debug_selector("cancel-remove-provider")
        .confirm_debug_selector("confirm-remove-provider")
        .width(460.)
        .theme(self.theme(cx))
        .on_cancel(move |_, cx| {
            let _ = weak_cancel.update(cx, |this, cx| this.dismiss_remove_provider(cx));
        })
        .on_confirm(move |_, cx| {
            let _ = weak_confirm.update(cx, |this, cx| this.remove_provider(id, cx));
        })
        .render()
    }

    pub(crate) fn save_provider(&mut self, activate: bool, cx: &mut Context<Self>) {
        let previous_model = self.feed_selection(cx);
        let config = self.edited_provider(cx);
        let result = (|| {
            parse_response_timeout(self.provider_settings.response_timeout.read(cx).value())?;
            parse_max_output_tokens(self.provider_settings.max_output_tokens.read(cx).value())?;
            for model in &self.provider_settings.models {
                if let Some(input) = self.provider_settings.window_inputs.get(model) {
                    parse_context_window(input.read(cx).value())
                        .map_err(|error| format!("{model}：{error}"))?;
                }
            }
            if (self.session_busy(self.history.active))
                && (activate || self.catalog.active == Some(config.id))
            {
                return Err("请先停止当前回复，再修改正在使用的供应商".into());
            }
            config.validate()?;
            if config.kind == provider::Kind::Compatible
                && config.api_key_env.as_deref() == Some("")
            {
                return Err("请输入 API Key 环境变量名，或切换到 API Key 认证".into());
            }
            if config.kind == provider::Kind::Compatible && !self.provider_settings.use_env {
                let key = self.provider_settings.key.read(cx).value().trim();
                if !key.is_empty() {
                    config.save_key(key)?;
                }
            }
            let mut catalog = self.catalog.clone();
            catalog.upsert(config.clone());
            if activate || catalog.active.is_none() {
                catalog.activate(config.id, config.model.clone())?;
            } else if catalog.active == Some(config.id)
                && !config.models.contains(&catalog.active_model)
            {
                catalog.active_model = config.model.clone();
            }
            catalog.save(&self.catalog_path())?;
            self.catalog = catalog;
            Ok::<_, String>(())
        })();
        match result {
            Ok(()) => {
                self.provider_settings.original = config.clone();
                self.provider_settings.drafts.remove(&config.id);
                self.provider_settings
                    .key
                    .update(cx, |entry, cx| entry.set_value("", cx));
                self.provider_settings.message = Some(
                    if activate {
                        "已保存，当前对话将使用此供应商。"
                    } else {
                        "已保存供应商与模型列表。"
                    }
                    .into(),
                );
                self.provider_error = None;
                if config.is_deepseek() {
                    self.provider_settings.deepseek_balances.remove(&config.id);
                    self.maybe_prefetch_deepseek_balance(&config, cx);
                }
                self.sync_provider(cx);
                self.record_model_change(previous_model, cx);
            }
            Err(error) => self.provider_settings.message = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn add_model(&mut self, model: String, cx: &mut Context<Self>) {
        let model = model.trim().to_owned();
        if model.is_empty() {
            return;
        }
        if !self.provider_settings.models.contains(&model) {
            self.provider_settings.models.push(model.clone());
            self.provider_settings.window_inputs.insert(
                model.clone(),
                cx.new(|cx| TextEntry::new(cx, "自动获取", "")),
            );
        }
        if self.provider_settings.default_model.is_empty() {
            self.provider_settings.default_model = model.clone();
        }
        self.provider_settings.message = Some(format!("已添加 {model}，点击保存后即可用于对话。"));
        self.provider_settings
            .model
            .update(cx, |entry, cx| entry.set_value("", cx));
        cx.notify();
    }

    pub(crate) fn refresh_models(&mut self, cx: &mut Context<Self>) {
        if self.provider_settings.discovering.is_some() || self.provider_settings.selected.is_none()
        {
            return;
        }
        let config = self.edited_provider(cx);
        let id = config.id;
        let provided = self
            .provider_settings
            .key
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let result = if config.kind == provider::Kind::ChatGpt {
            let auth_config = config.clone();
            provider::Job::start(async move { chatgpt::models(&auth_config).await })
        } else {
            let key = if !self.provider_settings.use_env && !provided.is_empty() {
                Ok(provided)
            } else {
                config.key()
            };
            key.and_then(|key| {
                provider::Job::start(provider::list_model_catalog(config.clone(), key))
            })
        };
        match result {
            Err(error) => self.provider_settings.message = Some(error),
            Ok(job) => {
                self.provider_settings.message = Some("正在获取模型列表…".into());
                self.provider_settings.discovering = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.provider_settings.discovering = None;
                        if this.provider_settings.selected != Some(id) {
                            return;
                        }
                        if this
                            .provider_settings
                            .url
                            .read(cx)
                            .value()
                            .trim()
                            .trim_end_matches('/')
                            != config.base_url
                        {
                            return;
                        }
                        match result {
                            Ok(models) => {
                                this.provider_settings.available_models = models.models;
                                this.provider_settings.context_windows = models.context_windows;
                                this.provider_settings.context_origin = config.base_url.clone();
                                this.provider_settings.message = None;
                            }
                            Err(error) => this.provider_settings.message = Some(error),
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn refresh_deepseek_balance(&mut self, cx: &mut Context<Self>) {
        if self.provider_settings.balance_task.is_some() {
            self.provider_settings.balance_task = None;
            cx.notify();
            return;
        }
        let config = self.edited_provider(cx);
        let id = config.id;
        let provided = self
            .provider_settings
            .key
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let key = if !self.provider_settings.use_env && !provided.is_empty() {
            Ok(provided)
        } else {
            config.key()
        };
        match key {
            Err(error) => {
                self.provider_settings
                    .deepseek_balances
                    .insert(id, Err(error));
            }
            Ok(key) => {
                self.provider_settings.balance_task = Some(cx.spawn(async move |weak, cx| {
                    let result = match provider::Job::start(provider::fetch_deepseek_balance(
                        config, key,
                    )) {
                        Ok(job) => job.result().await,
                        Err(error) => Err(error),
                    };
                    let _ = weak.update(cx, |this, cx| {
                        this.provider_settings.balance_task = None;
                        this.provider_settings
                            .deepseek_balances
                            .insert(id, result);
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn maybe_prefetch_deepseek_balance(
        &mut self,
        config: &provider::Config,
        cx: &mut Context<Self>,
    ) {
        if !config.is_deepseek()
            || self
                .provider_settings
                .deepseek_balances
                .contains_key(&config.id)
        {
            return;
        }
        let Ok(key) = config.key() else {
            return;
        };
        if key.trim().is_empty() {
            return;
        }
        let id = config.id;
        let config = config.clone();
        self.provider_settings.balance_task = Some(cx.spawn(async move |weak, cx| {
            let result = match provider::Job::start(provider::fetch_deepseek_balance(config, key))
            {
                Ok(job) => job.result().await,
                Err(error) => Err(error),
            };
            let _ = weak.update(cx, |this, cx| {
                this.provider_settings.balance_task = None;
                this.provider_settings
                    .deepseek_balances
                    .insert(id, result);
                cx.notify();
            });
        }));
    }

    pub(crate) fn test_provider(&mut self, cx: &mut Context<Self>) {
        if self.provider_settings.testing.is_some() {
            self.provider_settings.testing = None;
            self.provider_settings.message = Some("已取消测试".into());
            cx.notify();
            return;
        }
        let config = self.edited_provider(cx);
        let id = config.id;
        let provided = self
            .provider_settings
            .key
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let result = (|| {
            let key = if config.kind == provider::Kind::ChatGpt {
                String::new()
            } else if !self.provider_settings.use_env && !provided.is_empty() {
                provided
            } else {
                config.key()?
            };
            provider::Request::start(
                config,
                key,
                vec![serde_json::json!({"role":"user","content":"Reply with OK."})],
                provider::Thinking::Default,
            )
        })();
        match result {
            Err(error) => self.provider_settings.message = Some(error),
            Ok(request) => {
                self.provider_settings.message = Some("正在测试默认模型…".into());
                self.provider_settings.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = request.response().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.provider_settings.testing = None;
                        if this.provider_settings.selected == Some(id) {
                            this.provider_settings.message = Some(match result {
                                Ok(_) => "连接成功，模型已返回回复。".into(),
                                Err(error) => error,
                            });
                        }
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(crate) fn chatgpt_auth(&mut self, action: ChatGptAuth, cx: &mut Context<Self>) {
        if self.provider_settings.auth_task.is_some() {
            self.provider_settings.auth_task = None;
            cx.notify();
            return;
        }
        let id = self.provider_settings.selected;
        let config = self.edited_provider(cx);
        self.provider_settings.message = Some("正在连接 ChatGPT…".into());
        self.provider_settings.auth_task = Some(cx.spawn(async move |weak, cx| {
            let result = async {
                if action == ChatGptAuth::Login {
                    let (connection, url) =
                        provider::Job::start(async move { chatgpt::start_login(&config).await })?
                            .result()
                            .await?;
                    weak.update(cx, |this, cx| {
                        this.provider_settings.message =
                            Some("请在浏览器中完成 ChatGPT 登录。".into());
                        cx.open_url(&url);
                        cx.notify();
                    })
                    .map_err(|_| "窗口已关闭".to_owned())?;
                    provider::Job::start(chatgpt::finish_login(connection))?
                        .result()
                        .await
                } else if action == ChatGptAuth::SignOut {
                    provider::Job::start(async move { chatgpt::sign_out(&config).await })?
                        .result()
                        .await
                } else {
                    provider::Job::start(async move { chatgpt::account(&config).await })?
                        .result()
                        .await
                }
            }
            .await;
            let _ = weak.update(cx, |this, cx| {
                this.provider_settings.auth_task = None;
                if this.provider_settings.selected == id {
                    this.provider_settings.chatgpt_account =
                        chatgpt::saved_account_label(&this.edited_provider(cx));
                    this.provider_settings.message = Some(match result {
                        Ok(message) | Err(message) => message,
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn collect_toggleable_tools(&self) -> Vec<(&'static str, Vec<(String, String)>)> {
        let builtin: Vec<(String, String)> = crate::tools::definitions(true)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let name = t["name"].as_str()?.to_owned();
                let desc = t["description"].as_str().unwrap_or("").to_owned();
                Some((name, desc))
            })
            .collect();

        let mut db_tools = Vec::new();
        let mut review_tools = Vec::new();
        let mut api_tools = Vec::new();
        if let Some(host) = &self.host_tools {
            for tool in host.catalog() {
                let Some(name) = tool["name"].as_str() else {
                    continue;
                };
                let desc = tool["description"].as_str().unwrap_or("").to_owned();
                if name.starts_with("glint_db_") {
                    db_tools.push((name.to_owned(), desc));
                } else if name.starts_with("glint_review_") {
                    review_tools.push((name.to_owned(), desc));
                } else {
                    api_tools.push((name.to_owned(), desc));
                }
            }
        }

        let mut groups = vec![("内置工具", builtin)];
        if !review_tools.is_empty() {
            groups.push(("代码审查工具", review_tools));
        }
        if !db_tools.is_empty() {
            groups.push(("数据库工具", db_tools));
        }
        if !api_tools.is_empty() {
            groups.push(("API 与插件工具", api_tools));
        }
        groups
    }

    pub(crate) fn save_web_search_settings(&mut self, cx: &mut Context<Self>) {
        let base_url = self
            .provider_settings
            .web_search_base_url
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let api_key = self
            .provider_settings
            .web_search_api_key
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let result = (|| {
            let config = crate::web_search::Config { base_url };
            config.save(&self.path)?;
            if !api_key.is_empty() {
                crate::web_search::Config::save_key(&self.path, &api_key)?;
            }
            Ok::<_, String>(!api_key.is_empty())
        })();
        match result {
            Ok(saved_key) => {
                if saved_key {
                    self.provider_settings
                        .web_search_api_key
                        .update(cx, |entry, cx| entry.set_value("", cx));
                }
                self.provider_settings.web_search_message = Some(
                    if saved_key {
                        "已保存网页搜索配置与 API Key。"
                    } else {
                        "已保存网页搜索配置。"
                    }
                    .into(),
                );
            }
            Err(error) => {
                self.provider_settings.web_search_message = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn clear_web_search_key(&mut self, cx: &mut Context<Self>) {
        self.provider_settings.web_search_message = Some(
            match crate::web_search::Config::remove_key(&self.path) {
                Ok(()) => "已清除网页搜索专用 API Key。".into(),
                Err(error) => error,
            },
        );
        cx.notify();
    }

    pub(crate) fn tools_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui_glint::components::{
            SettingsCard, SettingsFormRow, SettingsPage, SettingsPageHeader, SettingsRow,
            SettingsSection,
        };

        let theme = self.theme(cx);
        let mono_family = gpui_glint::code_font::family();
        let query = self
            .provider_settings
            .search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let groups = self.collect_toggleable_tools();
        let all_names: Vec<String> = groups
            .iter()
            .flat_map(|(_, items)| items.iter().map(|(n, _)| n.clone()))
            .collect();
        let total = all_names.len();
        let enabled_count = all_names
            .iter()
            .filter(|n| !self.history.disabled_tools.contains(*n))
            .count();

        let header = SettingsPageHeader::new("工具启用", theme)
            .subtitle(format!(
                "默认全部启用，已启用 {enabled_count} / {total} 个工具（关闭后模型将不可见且无法调用）。"
            ))
            .action(
                Button::new("全部停用")
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "settings-tools-disable-all".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        for name in &all_names {
                            this.history.disabled_tools.insert(name.clone());
                        }
                        this.save(cx);
                        cx.notify();
                    })),
            )
            .action(
                Button::new("全部启用")
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "settings-tools-enable-all".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history.disabled_tools.clear();
                        this.save(cx);
                        cx.notify();
                    })),
            );

        let mut page = SettingsPage::new(header);

        let show_web_search = query.is_empty()
            || "web_search web_fetch 网页搜索 网页抓取 deepseek search fetch".contains(&query)
            || "web_search".contains(&query)
            || "web_fetch".contains(&query)
            || "网页搜索".contains(&query)
            || "网页抓取".contains(&query);
        if show_web_search {
            let p = theme.palette();
            let saved_config = crate::web_search::Config::load(&self.path).unwrap_or_default();
            let source =
                crate::web_search::key_source(&self.path, self.catalog.active, &saved_config);
            let source_label = crate::web_search::key_source_label(&source);
            let status_text = self
                .provider_settings
                .web_search_message
                .clone()
                .unwrap_or_default();
            let card = SettingsCard::new(theme)
                .row(
                    div()
                        .px_4()
                        .py_3()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(source_label),
                )
                .row(
                    SettingsFormRow::input(
                        "API 地址",
                        &self.provider_settings.web_search_base_url,
                        false,
                        theme,
                    )
                    .hint("默认 https://api.deepseek.com（自动补全 /v1/tools/search 与 /v1/tools/fetch）。"),
                )
                .row(
                    div()
                        .flex()
                        .flex_col()
                        .child(SettingsFormRow::new(
                            "API Key",
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        InputField::new("")
                                            .control(
                                                self.provider_settings.web_search_api_key.clone(),
                                            )
                                            .theme(theme)
                                            .render()
                                            .w_full(),
                                    ),
                                )
                                .child(
                                    IconButton::new(Icon::Trash, "清除网页搜索专用密钥")
                                        .plain()
                                        .theme(theme)
                                        .render()
                                        .debug_selector(|| "clear-web-search-key".into())
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.clear_web_search_key(cx)
                                            }),
                                        ),
                                ),
                            theme,
                        ))
                        .child(
                            div()
                                .pl(px(152.))
                                .pb_3()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(
                                    "留空保持已有密钥，或自动复用 DeepSeek 供应商 / DEEPSEEK_API_KEY；密钥仅保存在本机 SQLite。",
                                ),
                        ),
                )
                .row(
                    div()
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            Button::new("保存搜索配置")
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .render()
                                .debug_selector(|| "save-web-search-settings".into())
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.save_web_search_settings(cx)
                                    }),
                                ),
                        )
                        .when(!status_text.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(status_text),
                            )
                        }),
                );
            page = page.child(SettingsSection::new("网页搜索与抓取（DeepSeek Search / Fetch）", theme).child(card));
        }

        for (group_title, items) in groups {
            let filtered: Vec<(String, String)> = items
                .into_iter()
                .filter(|(name, desc)| {
                    query.is_empty()
                        || name.to_lowercase().contains(&query)
                        || desc.to_lowercase().contains(&query)
                })
                .collect();
            if filtered.is_empty() {
                continue;
            }
            let count = filtered.len();
            let mut card = SettingsCard::new(theme);
            for (name, desc) in filtered {
                let enabled = !self.history.disabled_tools.contains(&name);
                let toggle_name = name.clone();
                let weak = cx.entity().downgrade();
                let row = SettingsRow::new(name.clone(), theme)
                    .id(SharedString::from(format!("settings-tool:{name}")))
                    .mono_title(mono_family.clone())
                    .description(desc)
                    .truncate_description()
                    .trailing(
                        Switch::new("")
                            .checked(enabled)
                            .theme(theme)
                            .on_change(move |next, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if next {
                                        this.history.disabled_tools.remove(&toggle_name);
                                    } else {
                                        this.history.disabled_tools.insert(toggle_name.clone());
                                    }
                                    this.save(cx);
                                    cx.notify();
                                });
                            })
                            .render(),
                    );
                card = card.row(row);
            }
            page = page.child(SettingsSection::new(group_title, theme).count(count).child(card));
        }

        page.render()
    }

}
