//! Settings UI for configuring external ACP-compatible coding agents.
use super::*;
use crate::external_agent::{
    ExternalAgentCatalog, ExternalAgentConfig, ExternalModelOption, ProbeInfo, Protocol,
};
use std::collections::{BTreeMap, HashSet};

pub struct State {
    pub(super) catalog: ExternalAgentCatalog,
    pub(super) selected: Option<String>,
    name: Entity<TextEntry>,
    command: Entity<TextEntry>,
    args: Entity<TextEntry>,
    env: Entity<TextEntry>,
    auth_method: Entity<TextEntry>,
    description: Entity<TextEntry>,
    timeout: Entity<TextEntry>,
    protocol: Protocol,
    enabled: bool,
    pub(super) models: Vec<ExternalModelOption>,
    pub(super) default_model: Option<String>,
    pub(super) auto_fetched: HashSet<String>,
    pub(super) auto_fetch_task: Option<Task<()>>,
    notice: Option<String>,
    probe_info: Option<ProbeInfo>,
    testing: Option<Task<()>>,
    syncing_models: bool,
    generation: u64,
    confirm_delete: bool,
    show_path: bool,
    show_advanced: bool,
}

impl State {
    pub fn new(theme: ThemePreset, cx: &mut Context<AgentWorkspace>) -> Self {
        let mut entry = |hint: &str, value: &str| {
            let input =
                cx.new(|cx| TextEntry::new(cx, hint.to_owned(), value.to_owned()).theme(theme));
            cx.observe(&input, |this, _, cx| {
                this.external_agent_ui.invalidate();
                cx.notify();
            })
            .detach();
            input
        };
        Self {
            catalog: ExternalAgentCatalog::default(),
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
            syncing_models: false,
            generation: 0,
            confirm_delete: false,
            show_path: false,
            show_advanced: false,
        }
    }

    pub fn set_theme(&self, theme: ThemePreset, cx: &mut Context<AgentWorkspace>) {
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

    fn select_external_agent(&mut self, id: Option<String>, cx: &mut Context<Self>) {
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

    fn apply_external_agent_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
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

    fn save_external_agent(&mut self, remove: bool, cx: &mut Context<Self>) {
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

    fn test_external_agent(&mut self, cx: &mut Context<Self>) {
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

    fn sync_external_agent_models(&mut self, cx: &mut Context<Self>) {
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

    pub fn external_agents_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::ColorExt as _;
        use gpui_glint::components::Switch;
        let p = self.theme.palette();
        let dark = self.theme.is_dark();
        let theme = self.theme;
        let state = &self.external_agent_ui;
        let agents = &state.catalog.agents;
        let count = agents.len();
        let quiet = |label: &str| {
            Button::new(label.to_owned())
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
        };
        let caption = |text: &str| {
            div()
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(text.to_owned())
        };
        let input_bg = if dark {
            rgb(p.surface_subtle)
        } else {
            rgb(p.surface)
        };
        let field = |label: &str, hint: &str, input: &Entity<TextEntry>, mono: bool| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(34.))
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(input_bg)
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .when(mono, |s| s.font_family("monospace"))
                        .child(input.clone()),
                )
                .when(!hint.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(hint.to_owned()),
                    )
                })
        };

        let mut list =
            div()
                .w(px(208.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h(px(30.))
                        .mb_2()
                        .px_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child(format!("代理 · {count}")),
                        )
                        .child(quiet("刷新").on_click(
                            cx.listener(|this, _, _, cx| this.reload_external_agents(cx)),
                        )),
                );
        for (index, (id, config)) in agents.iter().enumerate() {
            let selected = state.selected.as_ref() == Some(id);
            let id_click = id.clone();
            let status_text = if !config.enabled {
                "已停用".to_owned()
            } else if !config.models.is_empty() {
                format!("已启用 · {} 个模型", config.models.len())
            } else {
                format!("已启用 · {}", config.protocol.label())
            };
            list =
                list.child(
                    div()
                        .id(("external-agent-item", index))
                        .w_full()
                        .px_3()
                        .py(px(9.))
                        .flex()
                        .gap_3()
                        .items_center()
                        .rounded(px(9.))
                        .border_1()
                        .border_color(if selected {
                            rgb(p.border)
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .cursor_pointer()
                        .when(selected, |s| s.bg(rgb(p.surface_subtle)))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(
                            if config.enabled {
                                p.accent
                            } else {
                                p.text_muted
                            },
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(id.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(status_text),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_external_agent(Some(id_click.clone()), cx)
                        })),
                );
        }
        if count == 0 {
            list = list.child(
                div()
                    .px_3()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_size(px(13.)).child("还没有外部代理"))
                    .child(caption(
                        "接入本地 ACP 编码代理，由主 Agent 编排协同或隔离执行。",
                    )),
            );
        }
        let creating = state.selected.is_none();
        list = list.child(
            div().mt_2().child(
                div()
                    .id("external-agent-add")
                    .w_full()
                    .h(px(34.))
                    .rounded(px(9.))
                    .border_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(creating, |s| {
                        s.bg(rgb(p.accent_tint))
                            .border_color(rgb(p.accent).opacity(0.45))
                            .text_color(rgb(p.accent))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!creating, |s| {
                        s.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                            .border_color(rgb(p.border))
                            .text_color(rgb(p.text))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                    })
                    .child("＋ 添加代理")
                    .on_click(cx.listener(|this, _, _, cx| this.select_external_agent(None, cx))),
            ),
        );

        let active_name = state.name.read(cx).value().trim().to_owned();
        let preset_button = |id: &'static str, label: &'static str| {
            Button::new(label)
                .kind(if active_name == id {
                    ButtonKind::Tinted
                } else {
                    ButtonKind::Glass
                })
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .on_click(
                    cx.listener(move |this, _, _, cx| this.apply_external_agent_preset(id, cx)),
                )
        };
        let presets = div()
            .debug_selector(|| "external-agent-presets".into())
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(if dark {
                rgb(p.surface_subtle).opacity(0.35)
            } else {
                rgb(p.surface_subtle).opacity(0.4)
            })
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("快速预设"),
            )
            .child(preset_button("claude-cli", "Claude Code CLI"))
            .child(preset_button("codex-cli", "Codex CLI"))
            .child(preset_button("antigravity", "Antigravity ACP"))
            .child(preset_button("opencode", "OpenCode ACP"));

        let mut configured = Vec::new();
        let env_val = state.env.read(cx).value().trim().to_owned();
        if !env_val.is_empty() && env_val != "{}" {
            configured.push("环境变量");
        }
        if !state.auth_method.read(cx).value().trim().is_empty() {
            configured.push("认证方式");
        }
        if !state.description.read(cx).value().trim().is_empty() {
            configured.push("能力描述");
        }
        let timeout_val = state.timeout.read(cx).value().trim().to_owned();
        if !timeout_val.is_empty() && timeout_val != "300" {
            configured.push("超时");
        }
        let advanced_summary = if configured.is_empty() {
            "环境变量 · 认证方式 · 能力描述 · 超时".to_owned()
        } else {
            format!("已配置：{}", configured.join(" · "))
        };

        let switch_weak = cx.entity().downgrade();
        let selected_protocol = state.protocol;
        let caps = selected_protocol.capabilities();
        let mut cap_labels = Vec::new();
        if caps.native_resume {
            cap_labels.push("原生续接");
        }
        if caps.structured_stream {
            cap_labels.push("流式事件");
        }
        if caps.interactive_approval {
            cap_labels.push("交互审批");
        }
        if caps.persistent_process {
            cap_labels.push("常驻进程池");
        }
        let protocol_row = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("驱动协议 (AgentDriver)"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(cap_labels.join(" · ")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(Protocol::all().into_iter().map(|proto| {
                        let active = selected_protocol == proto;
                        Button::new(proto.label())
                            .size(ButtonSize::Small)
                            .kind(if active {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Glass
                            })
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.external_agent_ui.protocol = proto;
                                this.external_agent_ui.invalidate();
                                cx.notify();
                            }))
                    })),
            );
        let form = div()
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(protocol_row)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(div().w(px(190.)).flex_shrink_0().child(field(
                        "代理 ID",
                        "主 Agent 委派标识",
                        &state.name,
                        true,
                    )))
                    .child(div().flex_1().min_w_0().child(field(
                        "启动命令",
                        "可执行文件名或绝对路径",
                        &state.command,
                        true,
                    ))),
            )
            .child(field(
                "启动参数",
                "JSON 字符串数组，例如 [\"acp\"]",
                &state.args,
                true,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .id("external-agent-advanced-toggle")
                            .debug_selector(|| "external-agent-advanced-toggle".into())
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .bg(if dark {
                                rgb(p.surface_subtle).opacity(0.4)
                            } else {
                                rgb(p.surface_subtle).opacity(0.45)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(Icon::disclosure(11., state.show_advanced))
                                    .child("高级设置"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(advanced_summary),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.external_agent_ui.show_advanced =
                                    !this.external_agent_ui.show_advanced;
                                cx.notify();
                            })),
                    )
                    .when(state.show_advanced, |s| {
                        s.child(
                            div()
                                .debug_selector(|| "external-agent-advanced-fields".into())
                                .flex()
                                .flex_col()
                                .gap_3()
                                .pt_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap_3()
                                        .child(div().flex_1().min_w_0().child(field(
                                            "认证方式（可选）",
                                            "如 oauth-personal / gemini-api-key，留空自动协商",
                                            &state.auth_method,
                                            true,
                                        )))
                                        .child(div().w(px(150.)).flex_shrink_0().child(field(
                                            "默认超时（秒）",
                                            "1–3600，审批期间暂停",
                                            &state.timeout,
                                            true,
                                        ))),
                                )
                                .child(field(
                                    "环境变量",
                                    "JSON 字符串对象；以明文保存在本机，不会注入主模型提示词",
                                    &state.env,
                                    true,
                                ))
                                .child(field(
                                    "能力描述",
                                    "说明该外部代理适合的任务类型（例如：架构审查、大型重构）",
                                    &state.description,
                                    false,
                                )),
                        )
                    }),
            );

        let mut card = div()
            .flex_1()
            .min_w_0()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.panel))
            .overflow_hidden()
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if state.selected.is_some() {
                                        "编辑外部代理"
                                    } else {
                                        "新建外部代理"
                                    }),
                            )
                            .child(caption(
                                "通过标准 ACP (stdio NDJSON) 作为异构子代理协同执行任务",
                            )),
                    )
                    .child(Icon::External.render(18.).text_color(rgb(p.text_muted))),
            )
            .when(creating, |card| card.child(presets))
            .child(form)
            .child(
                div()
                    .mx_5()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(13.)).child("允许主 Agent 委派"))
                            .child(caption("启用后，将在下次请求对主 Agent 公开该代理能力")),
                    )
                    .child(
                        Switch::new("")
                            .checked(state.enabled)
                            .theme(theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = switch_weak.update(cx, |this, cx| {
                                    this.external_agent_ui.enabled = enabled;
                                    cx.notify();
                                });
                            })
                            .render(),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().when(state.selected.is_some(), |s| {
                        s.child(
                            Button::new(if state.confirm_delete {
                                "确认删除"
                            } else {
                                "删除代理"
                            })
                            .kind(ButtonKind::DangerTinted)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(
                                |this, _, _, cx| {
                                    if this.external_agent_ui.confirm_delete {
                                        this.save_external_agent(true, cx);
                                    } else {
                                        this.external_agent_ui.confirm_delete = true;
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(if state.testing.is_some() && !state.syncing_models {
                                    "探测中…"
                                } else {
                                    "测试连接"
                                })
                                .kind(ButtonKind::Plain)
                                .theme(theme)
                                .when(state.testing.is_some(), |b| b.disabled())
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.test_external_agent(cx)),
                                ),
                            )
                            .child(
                                Button::new(if state.testing.is_some() && state.syncing_models {
                                    "同步中…"
                                } else {
                                    "同步模型"
                                })
                                .kind(ButtonKind::Plain)
                                .theme(theme)
                                .when(state.testing.is_some(), |b| b.disabled())
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.sync_external_agent_models(cx)
                                    }),
                                ),
                            )
                            .child(Button::new("保存配置").theme(theme).render().on_click(
                                cx.listener(|this, _, _, cx| this.save_external_agent(false, cx)),
                            )),
                    ),
            );
        if let Some(notice) = &state.notice {
            card = card.child(
                div()
                    .px_5()
                    .py_3()
                    .bg(rgb(p.surface_subtle))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_size(px(12.))
                    .child(notice.clone()),
            );
        }

        let mut detail = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(card)
            .child(caption(
                "测试连接仅发送 ACP initialize 握手；实际任务仍遵守当前对话的权限模式与审批弹窗（外部代理自身沙箱规则同时生效）。",
            ));

        if let Some(info) = &state.probe_info {
            let caps = if info.capabilities.is_empty() {
                "未声明额外扩展能力".to_owned()
            } else {
                info.capabilities.join(" · ")
            };
            detail = detail.child(
                div()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("握手信息"),
                    )
                    .child(caption(&format!(
                        "协议版本：v{} · 名称：{} {}",
                        info.protocol_version,
                        info.agent_name.as_deref().unwrap_or("未知"),
                        info.agent_version.as_deref().unwrap_or("")
                    )))
                    .child(caption(&format!("声明能力：{caps}")))
                    .when(!info.auth_methods.is_empty(), |card| {
                        card.child(caption(&format!(
                            "可用认证方式：{}",
                            info.auth_methods.join(" · ")
                        )))
                    }),
            );
        }

        if !state.models.is_empty() {
            let list_preview = state
                .models
                .iter()
                .map(|m| m.display_name().to_owned())
                .collect::<Vec<_>>()
                .join(" · ");
            let default_label = state
                .default_model
                .as_deref()
                .map(|def| format!(" · 默认：{def}"))
                .unwrap_or_default();
            detail = detail.child(
                div()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "已同步模型 ({}){default_label}",
                                state.models.len()
                            )),
                    )
                    .child(caption(&list_preview)),
            );
        }

        self.settings_container(
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("外部 Agent"),
                        )
                        .child(caption(
                            "接入本机已登录的 Antigravity / Claude Code / Codex / OpenCode 等 ACP 编码代理；支持在输入框模型菜单直接对话，或由主 Agent 按需并行委派与 Worktree 协同。",
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap_5()
                        .child(list)
                        .child(detail),
                )
                .child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .id("external-agent-config-location")
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::disclosure(11., state.show_path))
                                .child("配置文件位置")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.external_agent_ui.show_path =
                                        !this.external_agent_ui.show_path;
                                    cx.notify();
                                })),
                        )
                        .when(state.show_path, |s| {
                            s.child(caption(&gpui_glint::paths::display_path(
                                crate::external_agent::config_path(&self.path),
                            )))
                        }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_validation_accepts_valid_acp_and_rejects_bad_inputs() {
        let (id, cfg) = parse_agent_form(
            " claude-code ",
            " claude-agent-acp ",
            "[\"--acp\"]",
            "{\"FOO\":\"bar\"}",
            " oauth-personal ",
            "  reviewer  ",
            "600",
            true,
        )
        .unwrap();
        assert_eq!(id, "claude-code");
        assert_eq!(cfg.command, "claude-agent-acp");
        assert_eq!(cfg.args, vec!["--acp"]);
        assert_eq!(cfg.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(cfg.auth_method.as_deref(), Some("oauth-personal"));
        assert_eq!(cfg.description, "reviewer");
        assert_eq!(cfg.timeout_seconds, 600);
        assert!(cfg.enabled);

        let (_, empty_auth) =
            parse_agent_form("agy", "agy", "[\"acp\"]", "{}", "   ", "", "300", true).unwrap();
        assert_eq!(empty_auth.auth_method, None);

        assert!(parse_agent_form("a", "", "[]", "{}", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "not-json", "{}", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "not-json", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "{}", "", "", "0", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "{}", "", "", "3601", true).is_err());
        assert!(parse_agent_form("a/b", "cmd", "[]", "{}", "", "", "300", true).is_err());
    }
}
