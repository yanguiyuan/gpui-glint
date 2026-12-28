use super::super::*;
use super::{McpOutcome, flag, name, optional_text, text};
use serde_json::{Value, json};

impl Workbench {
    pub(super) fn mcp_call_env_and_system(
        &mut self,
        operation: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<McpOutcome, String> {
        let value = match operation {
            "environment_create" => {
                let title = name(text(&args, "name")?)?;
                let parent = args.get("parent").and_then(Value::as_str);
                let selected = self.selected_environment(cx);
                self.workspace.create_environment_with_parent(&title, parent)?;
                self.variables.rows.push(vec![]);
                self.add_proxy_input(cx);
                self.sync_parent_binding_options(cx);
                self.mcp_environment_options(selected, cx);
                json!({"environment":title,"parent":parent})
            }
            "environment_parent_set" => {
                let i = self.mcp_environment(&args)?;
                if self.has_unsaved_environment(cx) {
                    return Err("环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into());
                }
                let parent = match args.get("parent") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) if s.trim().is_empty() => None,
                    Some(Value::String(s)) => Some(s.as_str()),
                    _ => return Err("parent 须为环境名称或 null".into()),
                };
                self.workspace.set_environment_parent(i, parent)?;
                self.reset_environment_rows(i, cx);
                self.sync_parent_binding_options(cx);
                let selected = self.selected_environment(cx);
                self.mcp_environment_options(selected, cx);
                json!({"environment":self.workspace.environments[i].name,"parent":self.workspace.environments[i].variables.parent})
            }
            "environment_get" => {
                let i = self.mcp_environment(&args)?;
                let scope = args["collection"].as_str();
                let variables = if let Some(name) = scope {
                    let collection = self
                        .workspace
                        .collections
                        .iter()
                        .find(|c| c.collection == name)
                        .ok_or("集合不存在")?;
                    collection
                        .environments
                        .get(self.environment_name(i))
                        .cloned()
                        .unwrap_or_default()
                } else {
                    self.workspace.environments[i].variables.clone()
                };
                let inherited: Vec<Value> = self
                    .workspace
                    .inherited_environment_variables(i, scope)
                    .into_iter()
                    .map(|(source, var)| {
                        json!({"source": source, "name": var.name, "value": var.value, "secret": var.secret, "expires_at": var.expires_at})
                    })
                    .collect();
                json!({"name":self.workspace.environments[i].name,"parent":self.workspace.environments[i].variables.parent,"collection":scope,"variables":variables.variables,"inherited_variables":inherited,"proxy_id":self.workspace.environments[i].variables.proxy_id,"proxy":self.effective_proxy(i),"available_proxies":self.workspace.proxies,"editor":if self.variables.editing_collection.as_deref()==scope { self.mcp_environment_editor(i,cx) } else { Value::Null }})
            }
            "environment_select" => {
                let i = self.mcp_environment(&args)?;
                self.mcp_environment_options(i, cx);
                json!({"environment":self.workspace.environments[i].name})
            }
            "environment_rename" | "environment_delete" => {
                let i = self.mcp_environment(&args)?;
                if i == 0 {
                    return Err("不能修改内置的不使用环境项".into());
                }
                if self.has_unsaved_environment(cx) {
                    return Err("环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into());
                }
                let selected = self.selected_environment(cx);
                if operation.ends_with("rename") {
                    let title = name(text(&args, "name")?)?;
                    self.workspace.rename_environment(i, &title)?;
                    for (idx, input) in self.variables.parent_inputs.iter_mut().enumerate() {
                        input.parent = self.workspace.environments[idx].variables.parent.clone();
                    }
                    self.sync_parent_binding_options(cx);
                    self.mcp_environment_options(selected, cx);
                } else {
                    // Running HTTP post-actions capture environment indices.
                    self.mcp_idle()?;
                    self.workspace.delete_environment(i)?;
                    self.variables.rows.remove(i);
                    self.variables.proxy_inputs.remove(i);
                    if i < self.variables.parent_inputs.len() {
                        self.variables.parent_inputs.remove(i);
                    }
                    for (idx, input) in self.variables.parent_inputs.iter_mut().enumerate() {
                        input.parent = self.workspace.environments[idx].variables.parent.clone();
                    }
                    self.sync_parent_binding_options(cx);
                    self.variables.editing_environment = 0;
                    self.mcp_environment_options(
                        if selected == i {
                            0
                        } else {
                            selected - usize::from(selected > i)
                        },
                        cx,
                    );
                    self.sync_variable_table(cx);
                }
                json!({"updated":true})
            }
            "environment_variable_set"
            | "environment_variable_delete"
            | "environment_variables_replace"
            | "environment_proxy_set"
            | "environment_draft" => {
                let i = self.mcp_environment(&args)?;
                let scope = args["collection"].as_str().map(str::to_owned);
                if scope.as_ref().is_some_and(|name| {
                    !self
                        .workspace
                        .collections
                        .iter()
                        .any(|c| &c.collection == name)
                }) {
                    return Err("集合不存在".into());
                }
                if i == 0 && scope.is_none() {
                    return Err("不使用环境时不能设置变量或代理".into());
                }
                if operation == "environment_draft" {
                    self.set_variable_scope(scope.clone(), cx)?;
                    if text(&args, "action")? == "save" {
                        self.variables.editing_environment = i;
                        self.save_environment_variables(cx);
                        if let Some(error) = &self.variables.error {
                            return Err(error.clone());
                        }
                    } else {
                        self.reset_environment_rows(i, cx);
                    }
                } else {
                    if self.has_unsaved_environment(cx) {
                        return Err(
                            "环境编辑器有未保存修改，请先 environment_draft 保存或放弃".into()
                        );
                    }
                    let saved = self.scoped_environment_mut(i, scope.as_deref())?.clone();
                    match operation {
                        "environment_variable_set" => {
                            let variable_name = text(&args, "name")?;
                            let id = args["variable_id"].as_u64().or_else(|| {
                                saved
                                    .variables
                                    .iter()
                                    .find(|v| v.name == variable_name)
                                    .map(|v| v.id)
                            });
                            let secret = args["secret"].as_bool().unwrap_or_else(|| {
                                saved
                                    .variables
                                    .iter()
                                    .find(|v| Some(v.id) == id)
                                    .is_some_and(|v| v.secret)
                            });
                            self.scoped_environment_mut(i, scope.as_deref())?.save(
                                id,
                                variable_name,
                                text(&args, "value")?,
                                secret,
                            )?;
                        }
                        "environment_variable_delete" => {
                            let variable_name = text(&args, "name")?;
                            let position = saved
                                .variables
                                .iter()
                                .position(|v| v.name == variable_name)
                                .ok_or("变量不存在")?;
                            self.scoped_environment_mut(i, scope.as_deref())?
                                .variables
                                .remove(position);
                        }
                        "environment_variables_replace" => {
                            let rows = args["variables"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|v| {
                                    Ok((
                                        text(v, "name")?.into(),
                                        text(v, "value")?.into(),
                                        flag(v, "secret"),
                                    ))
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            self.scoped_environment_mut(i, scope.as_deref())?
                                .replace(&rows)?;
                        }
                        _ => {
                            if let Some(binding) = args.get("proxy_id") {
                                let id = if binding.is_null() {
                                    None
                                } else {
                                    Some(
                                        binding
                                            .as_str()
                                            .ok_or("proxy_id 必须为字符串或 null")?
                                            .to_owned(),
                                    )
                                };
                                if id.as_ref().is_some_and(|id| {
                                    !self.workspace.proxies.iter().any(|p| &p.id == id)
                                }) {
                                    return Err("代理不存在".into());
                                }
                                self.workspace.environments[i].variables.proxy_id = id;
                                self.workspace.environments[i].variables.proxy = Default::default();
                            } else {
                                let proxy = environment::ProxySettings {
                                    enabled: flag(&args, "enabled"),
                                    built_in: flag(&args, "built_in"),
                                    mappings: serde_json::from_value(
                                        args.get("mappings").cloned().unwrap_or(json!([])),
                                    )
                                    .map_err(|e| e.to_string())?,
                                    url: args
                                        .get("url")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .into(),
                                    skip_tls_verification: flag(&args, "skip_tls_verification"),
                                    listener: Default::default(),
                                };
                                proxy.validate()?;
                                if self.has_unsaved_proxies(cx) {
                                    return Err("代理管理中有未保存修改，请先保存或丢弃".into());
                                }
                                let id = self.workspace.environments[i]
                                    .variables
                                    .proxy_id
                                    .clone()
                                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                                if let Some(profile) =
                                    self.workspace.proxies.iter_mut().find(|p| p.id == id)
                                {
                                    profile.settings = proxy;
                                } else {
                                    self.workspace.proxies.push(environment::ProxyProfile {
                                        id: id.clone(),
                                        name: format!(
                                            "{} 代理 {}",
                                            self.workspace.environments[i].name,
                                            &id[..8]
                                        ),
                                        settings: proxy,
                                    });
                                }
                                self.workspace.environments[i].variables.proxy_id = Some(id);
                                self.workspace.environments[i].variables.proxy = Default::default();
                                self.reset_proxy_profiles(cx);
                            }
                        }
                    }
                    if self.variables.editing_collection == scope {
                        self.reset_environment_rows(i, cx);
                    }
                }
                self.sync_reference_inputs(cx);
                json!({"saved":true})
            }
            "websocket_send" | "websocket_read" | "websocket_clear" => {
                let i = self.mcp_request_index(&args)?;
                let request_id = self.workspace.entries[i].request.id.clone();
                self.with_ws_request(&request_id, cx, |this, cx| -> Result<Value, String> {
                Ok(match operation {
                    "websocket_send" => {
                        if !this.ws.connected {
                            return Err("WebSocket 尚未连接".into());
                        }
                        let message = text(&args, "text")?;
                        let message = if args["resolve_templates"] != false {
                            template::TemplateResolver::for_request(
                                &this.websocket_variables(cx),
                                &if this.background_tasks.ws_background_update { this.workspace.entries[this.active].request.draft.clone() } else { this.snapshot(cx) },
                            )?
                            .resolve(message)?
                        } else {
                            message.into()
                        };
                        if message.len() > 1024 * 1024 {
                            return Err("消息超过 1 MiB".into());
                        }
                        this.ws.commands
                            .as_ref()
                            .ok_or("WebSocket 未连接")?
                            .try_send(websocket::Command::Text(message))
                            .map_err(|_| "发送队列已满或连接已关闭")?;
                        json!({"queued":true})
                    }
                    "websocket_read" => {
                        let after = args["after"].as_u64().unwrap_or(0);
                        json!({"connected":this.ws.connected,"next_after":this.ws.sequence,"messages":this.ws.log.iter().filter(|event| event.id > after).map(|event| event.mcp_value()).collect::<Vec<_>>()})
                    }
                    _ => {
                        this.clear_websocket_messages(cx);
                        json!({"cleared":true})
                    }
                })
                }).ok_or("该请求没有 WebSocket 会话")??
            }
            "plugins_list" => {
                let host = self.plugin_host.read(cx);
                let reg = self.plugin_workspace.read(cx).registry_snapshot();
                json!({"plugins":host.catalog().iter().map(|p|json!({"identity":p.identity(),"manifest":p.manifest,"origin":p.origin,"enabled":host.plugin_enabled(p)})).collect::<Vec<_>>(),"errors":host.errors(),"sources":reg.sources,"releases":reg.releases,"running":reg.running,"message":reg.message})
            }
            "plugin_bind" | "plugin_bindings_reorder" => {
                let i = self.mcp_request_index(&args)?;
                if i == self.active {
                    self.mcp_idle()?;
                }
                if operation == "plugin_bind" {
                    let identity = text(&args, "identity")?;
                    let action = optional_text(&args, "action_id");
                    let bindings = &mut self.workspace.entries[i].request.draft.plugins;
                    let existing = bindings
                        .iter()
                        .position(|b| b.id == identity && b.action_id == action);
                    if flag(&args, "remove") {
                        let position = existing.ok_or("绑定不存在")?;
                        bindings.remove(position);
                    } else {
                        let plugin = self
                            .plugin_host
                            .read(cx)
                            .catalog()
                            .iter()
                            .find(|p| p.identity() == identity)
                            .cloned()
                            .ok_or("已安装插件不存在")?;
                        if !plugin.manifest.contributions.is_empty()
                            && !plugin
                                .manifest
                                .contributions
                                .iter()
                                .any(|c| c.id == action && c.kind == plugins::HOOK)
                        {
                            return Err("插件动作不存在".into());
                        }
                        let binding = model::BeforeAction {
                            environment_bindings: existing
                                .and_then(|position| bindings.get(position))
                                .map(|binding| binding.environment_bindings.clone())
                                .unwrap_or_default(),
                            approval: gpui_glint::plugins::Approval::for_plugin(&plugin),
                            action_id: action.into(),
                            enabled: args["enabled"] != false,
                        };
                        if let Some(position) = existing {
                            bindings[position] = binding;
                        } else {
                            bindings.push(binding);
                        }
                    }
                } else {
                    let order = args["order"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_u64().unwrap() as usize)
                        .collect::<Vec<_>>();
                    let mut sorted = order.clone();
                    sorted.sort_unstable();
                    if sorted
                        != (0..self.workspace.entries[i].request.draft.plugins.len())
                            .collect::<Vec<_>>()
                    {
                        return Err("order 必须包含所有现有索引且不重复".into());
                    }
                    let plugins = &mut self.workspace.entries[i].request.draft.plugins;
                    *plugins = order.iter().map(|&j| plugins[j].clone()).collect();
                }
                json!({"bindings":self.workspace.entries[i].request.draft.plugins})
            }
            "registry_source_add" | "registry_source_remove" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                let store = plugins::registry_store()?;
                let mut removed = None;
                if operation.ends_with("add") {
                    store.add_source(glint_plugin_registry::Source {
                        name: text(&args, "name")?.into(),
                        url: text(&args, "url")?.into(),
                        public_key: text(&args, "public_key")?.into(),
                        allow_http: flag(&args, "allow_http"),
                    })?;
                } else {
                    let name = text(&args, "name")?;
                    store.remove_source(name)?;
                    removed = Some(name.to_owned());
                }
                let sources = store.sources()?;
                self.plugin_workspace.update(cx, |ws, cx| {
                    ws.set_registry_sources(sources.clone(), removed.as_deref(), cx);
                });
                json!({"sources":sources})
            }
            "registry_refresh" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                self.plugin_workspace
                    .update(cx, |ws, cx| ws.trigger_registry_refresh(cx));
                json!({"started":true})
            }
            "plugin_install" | "plugin_uninstall" => {
                if self.plugin_workspace.read(cx).is_registry_running() {
                    return Err("插件源操作正在执行".into());
                }
                let source = text(&args, "source")?.to_owned();
                let id = text(&args, "plugin_id")?.to_owned();
                let version = text(&args, "version")?.to_owned();
                let install = operation == "plugin_install";
                let store = plugins::registry_store()?;
                let configured = if install {
                    Some(store.source(&source)?)
                } else {
                    None
                };
                self.plugin_workspace.update(cx, |ws, cx| {
                    ws.run_registry_operation(
                        move || {
                            if install {
                                store.install(
                                    &glint_plugin_registry::Client::new()?,
                                    configured.as_ref().unwrap(),
                                    &id,
                                    &version,
                                    "glint-api",
                                    updater::VERSION,
                                )?;
                            } else {
                                store.uninstall(&source, &id, &version)?;
                            }
                            Ok(vec![])
                        },
                        true,
                        cx,
                    );
                });
                json!({"started":true})
            }
            "ui_set" => {
                if let Some(theme) = args["theme"].as_str() {
                    self.set_theme(
                        if theme == "dark" {
                            ThemePreset::DEFAULT_DARK
                        } else {
                            ThemePreset::Moonstone
                        },
                        cx,
                    );
                }
                if let Some(section) = args["section"].as_str() {
                    self.page = match section {
                        "proxies" => crate::Page::Proxies,
                        "mcp" => crate::Page::Mcp,
                        "plugins" => crate::Page::Plugins,
                        "environments" => crate::Page::Environments,
                        _ => crate::Page::Requests,
                    };
                    self.directory_settings = None;
                    if self.page == crate::Page::Mcp {
                        self.reload_mcp_history(cx);
                    }
                }
                if let Some(tab) = args["config_tab"].as_u64() {
                    self.config = tab as usize;
                }
                if let Some(tab) = args["response_tab"].as_u64() {
                    self.response_tab = tab as usize;
                }
                if let Some(show) = args["show_activity"].as_bool() {
                    self.show_activity = show;
                }
                if let Some(activity) = args["activity"].as_u64() {
                    self.activity = activity as usize;
                }
                if let Some(filter) = args["filter"].as_str() {
                    self.filter
                        .update(cx, |input, cx| input.set_value(filter, cx));
                }
                json!({"updated":true})
            }
            "update_check" => {
                self.check_for_updates(false, cx);
                json!({"started":true})
            }
            "update_status" => self.mcp_update_status(),
            "update_download" => {
                let update = match &self.update.state {
                    update_ui::UpdateState::Available(update) => update.clone(),
                    _ => return Err("没有可下载的更新".into()),
                };
                if !updater::can_install() {
                    return Err("此构建不支持应用内安装更新".into());
                }
                self.download_update(update, cx);
                self.mcp_update_status()
            }
            "update_cancel" => {
                self.update.task = None;
                self.update.state = update_ui::UpdateState::Idle;
                json!({"cancelled":true})
            }
            "update_install" => {
                if !matches!(self.update.state, update_ui::UpdateState::Ready { .. }) {
                    return Err("更新尚未下载完成".into());
                }
                self.install_update(cx);
                if let Some(error) = &self.update.error {
                    return Err(error.clone());
                }
                json!({"restarting":true})
            }
            _ => return Ok(McpOutcome::Unhandled),
        };
        Ok(McpOutcome::Handled(value))
    }
}
