use super::*;
use serde_json::{Value, json};

pub struct McpView {
    anchor: PathBuf,
    active_project: Option<PathBuf>,
    config: Value,
    selected: Option<String>,
    name: Entity<TextEntry>,
    endpoint: Entity<TextEntry>,
    args: Entity<TextEntry>,
    env: Entity<TextEntry>,
    http: bool,
    enabled: bool,
    notice: Option<String>,
    tools: Vec<(String, String)>,
    testing: Option<Task<()>>,
    generation: u64,
    confirm_delete: bool,
    advanced: bool,
    show_path: bool,
}

impl McpView {
    fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub fn new(anchor: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut entry = |hint: &str, value: &str| {
            let input = cx.new(|cx| TextEntry::new(cx, hint.to_owned(), value.to_owned()));
            cx.observe(&input, |this, _, cx| {
                this.invalidate();
                cx.notify();
            })
            .detach();
            input
        };
        Self {
            anchor,
            active_project: None,
            config: json!({"mcpServers":{}}),
            selected: None,
            name: entry("服务器名称", ""),
            endpoint: entry("程序绝对路径或 MCP URL", ""),
            args: entry("JSON 数组，例如 [\"--port\",\"8000\"]", "[]"),
            env: entry("JSON 对象，例如 {\"SETTING\":\"value\"}", "{}"),
            http: false,
            enabled: true,
            notice: None,
            tools: vec![],
            testing: None,
            generation: 0,
            confirm_delete: false,
            advanced: false,
            show_path: false,
        }
    }

    pub fn set_active_project(&mut self, project: Option<PathBuf>) {
        self.active_project = project;
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.testing = None;
        self.tools.clear();
        self.confirm_delete = false;
    }

    fn server(&self, cx: &App) -> Result<(String, Value), String> {
        parse_server(
            self.name.read(cx).value(),
            self.endpoint.read(cx).value(),
            self.args.read(cx).value(),
            self.env.read(cx).value(),
            self.http,
            self.enabled,
        )
    }

    fn apply_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        self.invalidate();
        self.selected = None;
        self.enabled = true;
        match preset {
            "filesystem" => {
                self.http = false;
                self.advanced = true;
                self.name.update(cx, |e, cx| e.set_value("filesystem", cx));
                self.endpoint.update(cx, |e, cx| e.set_value("npx", cx));
                self.args.update(cx, |e, cx| {
                    e.set_value(r#"["-y","@modelcontextprotocol/server-filesystem","."]"#, cx)
                });
                self.env.update(cx, |e, cx| e.set_value("{}", cx));
                self.notice = Some("已填入 Filesystem 预设，请确认允许访问的目录后点击「保存连接」。".into());
            }
            "playwright" => {
                self.http = false;
                self.advanced = true;
                self.name.update(cx, |e, cx| e.set_value("playwright", cx));
                self.endpoint.update(cx, |e, cx| e.set_value("npx", cx));
                self.args.update(cx, |e, cx| {
                    e.set_value(r#"["-y","@playwright/mcp@latest"]"#, cx)
                });
                self.env.update(cx, |e, cx| e.set_value("{}", cx));
                self.notice = Some("已填入 Playwright 预设，请确认本机已安装 Node.js/npx 后点击「保存连接」。".into());
            }
            "remote-http" => {
                self.http = true;
                self.advanced = false;
                self.name.update(cx, |e, cx| e.set_value("remote-mcp", cx));
                self.endpoint
                    .update(cx, |e, cx| e.set_value("https://example.com/mcp", cx));
                self.args.update(cx, |e, cx| e.set_value("[]", cx));
                self.env.update(cx, |e, cx| e.set_value("{}", cx));
                self.notice = Some("已填入远程 HTTP 预设，请替换为实际 MCP 端点地址后点击「保存连接」。".into());
            }
            _ => return,
        }
        cx.notify();
    }
}

fn parse_server(
    name: &str,
    endpoint: &str,
    args: &str,
    env: &str,
    http: bool,
    enabled: bool,
) -> Result<(String, Value), String> {
    let name = name.trim().to_owned();
    let endpoint = endpoint.trim();
    if name.is_empty() || endpoint.is_empty() {
        return Err("请填写服务器名称和连接地址。".into());
    }
    if http {
        let url = reqwest::Url::parse(endpoint).map_err(|_| "请输入有效的 HTTP / HTTPS 地址")?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("远程连接仅支持 HTTP / HTTPS。".into());
        }
        Ok((name, json!({"url":endpoint,"enabled":enabled})))
    } else {
        let args: Vec<String> =
            serde_json::from_str(args).map_err(|_| "参数必须是 JSON 字符串数组。")?;
        let env: std::collections::BTreeMap<String, String> =
            serde_json::from_str(env).map_err(|_| "环境变量必须是 JSON 字符串对象。")?;
        Ok((
            name,
            json!({"command":endpoint,"args":args,"env":env,"enabled":enabled}),
        ))
    }
}

impl McpView {
    pub fn reload_mcp(&mut self, cx: &mut Context<Self>) {
        self.invalidate();
        match mcp::Client::new(self.anchor.with_file_name("mcp.json"))
            .read_config()
            .and_then(|source| serde_json::from_str::<Value>(&source).map_err(|e| e.to_string()))
        {
            Ok(mut config)
                if config.is_object()
                    && (config["mcpServers"].is_null() || config["mcpServers"].is_object()) =>
            {
                if config["mcpServers"].is_null() {
                    config["mcpServers"] = json!({});
                }
                let next_selected = {
                    let servers = config["mcpServers"].as_object();
                    self.selected
                        .clone()
                        .filter(|id| servers.is_some_and(|map| map.contains_key(id)))
                        .or_else(|| servers.and_then(|map| map.keys().next().cloned()))
                };
                self.config = config;
                self.select_mcp(next_selected, cx);
            }
            Ok(_) => self.notice = Some("配置格式无效：mcpServers 必须是对象。".into()),
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    fn select_mcp(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.invalidate();
        self.notice = None;
        let server = name
            .as_ref()
            .map(|n| self.config["mcpServers"][n].clone())
            .unwrap_or(json!({}));
        let state = self;
        state.http = server["url"].is_string();
        state.enabled = server["enabled"].as_bool().unwrap_or(true);
        state.name.update(cx, |entry, cx| {
            entry.set_value(name.clone().unwrap_or_default(), cx)
        });
        state.endpoint.update(cx, |entry, cx| {
            entry.set_value(
                server[if state.http { "url" } else { "command" }]
                    .as_str()
                    .unwrap_or(""),
                cx,
            )
        });
        state.args.update(cx, |entry, cx| {
            entry.set_value(server.get("args").unwrap_or(&json!([])).to_string(), cx)
        });
        state.env.update(cx, |entry, cx| {
            entry.set_value(server.get("env").unwrap_or(&json!({})).to_string(), cx)
        });
        state.selected = name;
        cx.notify();
    }

    fn save_mcp(&mut self, remove: bool, cx: &mut Context<Self>) {
        let result = (|| {
            let client = mcp::Client::new(self.anchor.with_file_name("mcp.json"));
            // Read current disk content to preserve changes made by the agent.
            let mut config: Value =
                serde_json::from_str(&client.read_config()?).map_err(|e| e.to_string())?;
            if config["mcpServers"].is_null() {
                config["mcpServers"] = json!({});
            }
            let servers = config["mcpServers"]
                .as_object_mut()
                .ok_or("mcpServers 必须是对象")?;
            let mut saved_name = None;
            if remove {
                servers.remove(self.selected.as_deref().ok_or("请先选择服务器")?);
            } else {
                let (name, server) = self.server(cx)?;
                if self.selected.as_deref() != Some(&name) && servers.contains_key(&name) {
                    return Err("同名服务器已存在。".into());
                }
                if let Some(old) = &self.selected {
                    servers.remove(old);
                }
                servers.insert(name.clone(), server);
                saved_name = Some(name);
            }
            client.write_config(&config)?;
            self.config = config;
            self.selected = saved_name;
            Ok::<_, String>(())
        })();
        self.notice = Some(match result {
            Ok(()) => {
                self.invalidate();
                if remove {
                    let next = self.config["mcpServers"]
                        .as_object()
                        .and_then(|map| map.keys().next().cloned());
                    self.select_mcp(next, cx);
                }
                "已保存，将在下次对话请求中生效。".into()
            }
            Err(error) => error,
        });
        cx.notify();
    }

    fn test_mcp(&mut self, cx: &mut Context<Self>) {
        let result = self.server(cx).and_then(|(name, server)| {
            let root = self.active_project.clone();
            provider::Job::start(mcp::Client::probe(name, server, root))
        });
        match result {
            Err(error) => self.notice = Some(error),
            Ok(task) => {
                self.invalidate();
                let generation = self.generation;
                self.notice = Some("正在连接并读取工具…".into());
                self.testing = Some(cx.spawn(async move |weak, cx| {
                    let result = task.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        this.testing = None;
                        match result {
                            Ok(tools) => {
                                this.notice = Some(format!(
                                    "连接成功 · {} 个工具（本次检查结果）",
                                    tools.len()
                                ));
                                this.tools = tools;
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
}

impl gpui::Render for McpView {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::ColorExt as _;
        use gpui_glint::components::{
            BadgeTone, CountBadge, InlineConfirm, InputField, SegmentOption, SegmentedControl,
            Switch, ToneBadge, settings_card, settings_page_container,
        };

        let theme = self.theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        let dark = theme.is_dark();
        let state = &*self;
        let servers = state.config["mcpServers"].as_object();
        let count = servers.map_or(0, |s| s.len());
        let creating = state.selected.is_none();
        let mono_family = gpui_glint::code_font::family();
        let config_path = gpui_glint::paths::display_path(self.anchor.with_file_name("mcp.json"));

        let label_col = |label: &str, hint: &str| {
            div()
                .w(px(136.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(label.to_owned()),
                )
                .when(!hint.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(hint.to_owned()),
                    )
                })
        };

        let form_row = |label: &str, hint: &str, control: gpui::AnyElement| {
            div()
                .py_3p5()
                .flex()
                .items_center()
                .gap_4()
                .child(label_col(label, hint))
                .child(div().flex_1().min_w_0().child(control))
        };

        let input_row = |label: &str, hint: &str, input: &Entity<TextEntry>, mono: bool| {
            let control = div()
                .w_full()
                .min_w_0()
                .when(mono, |el| el.font_family(mono_family.clone()))
                .child(
                    InputField::new("")
                        .control(input.clone())
                        .theme(theme)
                        .render()
                        .w_full(),
                )
                .into_any_element();
            form_row(label, hint, control)
        };

        // 1. Page header
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("MCP"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("接入本地 stdio 或远程 Streamable HTTP MCP 服务器，为 Agent 扩展外部工具。"),
                    ),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new("刷新")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.reload_mcp(cx))),
                    )
                    .child(
                        Button::new("添加服务器")
                            .icon(Icon::Plus)
                            .kind(if creating {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Glass
                            })
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("mcp-server-add")
                            .on_click(cx.listener(|this, _, _, cx| this.select_mcp(None, cx))),
                    ),
            );

        // 2. Horizontal server profile strip
        let server_strip = if count == 0 {
            div()
                .w_full()
                .px_4()
                .py_3p5()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("还没有已配置的 MCP 服务器"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child("从下方快速预设中选择一个模板，或手动填写连接信息。"),
                        ),
                )
        } else {
            let mut strip = div().w_full().flex().flex_wrap().gap_2p5();
            for (index, (name, server)) in servers.into_iter().flatten().enumerate() {
                let selected = state.selected.as_ref() == Some(name);
                let name_click = name.clone();
                let selector = format!("mcp-server-{name}");
                let is_http = server["url"].is_string();
                let enabled = server["enabled"].as_bool().unwrap_or(true);
                let endpoint_preview = server[if is_http { "url" } else { "command" }]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                let dot_color = if enabled { t.success } else { p.text_muted };

                strip = strip.child(
                    div()
                        .id(("mcp-server", index))
                        .debug_selector(move || selector.clone())
                        .min_w(px(196.))
                        .max_w(px(268.))
                        .flex_1()
                        .px_3p5()
                        .py_2p5()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if selected {
                            rgb(p.accent).opacity(0.65)
                        } else {
                            rgb(p.border)
                        })
                        .when(selected, |s| s.bg(rgb(p.accent_tint)))
                        .when(!selected, |s| {
                            s.bg(if dark {
                                rgb(p.surface_subtle).opacity(0.28)
                            } else {
                                rgb(p.panel)
                            })
                            .hover(|h| h.bg(rgb(p.surface_subtle)))
                        })
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(6.))
                                        .h(px(6.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(dot_color)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(name.clone()),
                                )
                                .child(
                                    ToneBadge::new(if is_http { "HTTP" } else { "stdio" })
                                        .tone(if selected {
                                            BadgeTone::Accent
                                        } else {
                                            BadgeTone::Neutral
                                        })
                                        .theme(theme)
                                        .render(),
                                ),
                        )
                        .child(
                            div()
                                .pl(px(14.))
                                .font_family(mono_family.clone())
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(if !enabled {
                                    "已停用".to_owned()
                                } else if endpoint_preview.is_empty() {
                                    "未配置地址".to_owned()
                                } else {
                                    endpoint_preview
                                }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_mcp(Some(name_click.clone()), cx)
                        })),
                );
            }
            strip
        };

        // 3. Preset quick-start cards when creating a new connection
        let active_name = state.name.read(cx).value().trim().to_owned();
        let preset_card =
            |id: &'static str, expected_name: &'static str, title: &'static str, tag: &'static str| {
                let active = active_name == expected_name;
                let selector = format!("mcp-preset-{id}");
                div()
                    .id(SharedString::from(format!("mcp-preset-{id}")))
                    .debug_selector(move || selector.clone())
                    .flex_1()
                    .min_w(px(180.))
                    .px_3p5()
                    .py_2p5()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if active {
                        rgb(p.accent).opacity(0.65)
                    } else {
                        rgb(p.border)
                    })
                    .when(active, |el| el.bg(rgb(p.accent_tint)))
                    .when(!active, |el| {
                        el.bg(if dark {
                            rgb(p.surface_subtle).opacity(0.28)
                        } else {
                            rgb(p.panel)
                        })
                        .hover(|h| h.bg(rgb(p.surface_subtle)))
                    })
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(tag),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_preset(id, cx)))
            };
        let presets = div()
            .debug_selector(|| "mcp-presets".into())
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_muted))
                    .child("快速预设"),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(preset_card(
                        "filesystem",
                        "filesystem",
                        "Filesystem",
                        "本地 · stdio（npx）",
                    ))
                    .child(preset_card(
                        "playwright",
                        "playwright",
                        "Playwright",
                        "本地 · stdio（npx）",
                    ))
                    .child(preset_card(
                        "remote-http",
                        "remote-mcp",
                        "远程 HTTP",
                        "远程 · Streamable HTTP",
                    )),
            );

        // 4. Identity & primary action bar
        let identity_title = state
            .selected
            .clone()
            .unwrap_or_else(|| "新建 MCP 连接".to_owned());
        let switch_weak = cx.entity().downgrade();
        let identity_bar = div()
            .pt_1()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(identity_title),
                            )
                            .child(
                                ToneBadge::new(if state.http {
                                    "远程 · HTTP"
                                } else {
                                    "本地 · stdio"
                                })
                                .tone(BadgeTone::Accent)
                                .theme(theme)
                                .render(),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("保存后将在下次对话请求中生效"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        Switch::new("启用")
                            .checked(state.enabled)
                            .theme(theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = switch_weak.update(cx, |this, cx| {
                                    this.enabled = enabled;
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                    .child(
                        Button::new(if state.testing.is_some() {
                            "检查中…"
                        } else {
                            "检查连接"
                        })
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .when(state.testing.is_some(), |b| b.disabled())
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.test_mcp(cx))),
                    )
                    .child(
                        Button::new("保存连接")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "mcp-save-button".into())
                            .on_click(cx.listener(|this, _, _, cx| this.save_mcp(false, cx))),
                    ),
            );

        // 5. Connection card (aligned macOS Settings key-value rows)
        let transport_weak = cx.entity().downgrade();
        let transport_control = SegmentedControl::new([
            SegmentOption::new("本地程序"),
            SegmentOption::new("远程服务"),
        ])
        .id("mcp-transport")
        .selected(usize::from(state.http))
        .theme(theme)
        .on_change(move |index, _, cx| {
            let _ = transport_weak.update(cx, |this, cx| {
                this.http = index == 1;
                this.invalidate();
                cx.notify();
            });
        })
        .render();

        let mut configured = Vec::new();
        let args_val = state.args.read(cx).value().trim().to_owned();
        if !args_val.is_empty() && args_val != "[]" {
            configured.push("启动参数");
        }
        let env_val = state.env.read(cx).value().trim().to_owned();
        if !env_val.is_empty() && env_val != "{}" {
            configured.push("环境变量");
        }
        let advanced_summary = if configured.is_empty() {
            "启动参数 · 环境变量".to_owned()
        } else {
            format!("已配置：{}", configured.join(" · "))
        };

        let connection_card = settings_card(theme)
            .child(form_row(
                "连接方式",
                "本地进程或远程服务",
                transport_control.into_any_element(),
            ))
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(input_row("服务器名称", "对话中的工具来源标识", &state.name, true))
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(input_row(
                if state.http {
                    "服务器地址"
                } else {
                    "启动程序"
                },
                if state.http {
                    "Streamable HTTP 端点"
                } else {
                    "建议填绝对路径"
                },
                &state.endpoint,
                true,
            ))
            .when(!state.http, |card| {
                card.child(div().border_t_1().border_color(rgb(p.border)))
                    .child(
                        div()
                            .id("mcp-advanced")
                            .debug_selector(|| "mcp-advanced".into())
                            .py_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Icon::disclosure(12., state.advanced))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("参数与环境变量"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(advanced_summary),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.advanced = !this.advanced;
                                cx.notify();
                            })),
                    )
                    .when(state.advanced, |card| {
                        card.child(
                            div()
                                .debug_selector(|| "mcp-advanced-fields".into())
                                .pb_2()
                                .border_t_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .flex_col()
                                .child(input_row(
                                    "启动参数",
                                    "JSON 字符串数组",
                                    &state.args,
                                    true,
                                ))
                                .child(div().border_t_1().border_color(rgb(p.border)))
                                .child(input_row(
                                    "环境变量",
                                    "JSON 对象，仅存本机",
                                    &state.env,
                                    true,
                                )),
                        )
                    })
            });

        // 6. Notice banner
        let notice_banner = state.notice.as_ref().map(|notice| {
            div()
                .w_full()
                .px_4()
                .py_2p5()
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface_subtle))
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .child(notice.clone())
        });

        // 7. Discovered tools card
        let tools_card = (!state.tools.is_empty()).then(|| {
            let mut card = settings_card(theme).child(
                div()
                    .py_3p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("可用工具"),
                            )
                            .child(
                                CountBadge::new(state.tools.len().to_string())
                                    .theme(theme)
                                    .render(),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("最近一次检查结果"),
                    ),
            );
            for (name, description) in &state.tools {
                card = card
                    .child(div().border_t_1().border_color(rgb(p.border)))
                    .child(
                        div()
                            .py_2p5()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .font_family(mono_family.clone())
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.clone()),
                            )
                            .when(!description.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.text_muted))
                                        .child(description.clone()),
                                )
                            }),
                    );
            }
            card
        });

        // 8. Quiet footer with config path & demoted destructive delete
        let copy_path = config_path.clone();
        let footer = div()
            .pt_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div()
                                    .id("mcp-config-location")
                                    .flex_shrink_0()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.text_muted))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .hover(|s| s.text_color(rgb(p.text)))
                                    .child(Icon::disclosure(11., state.show_path))
                                    .child("配置文件位置")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_path = !this.show_path;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child("检查连接会运行程序或访问远程服务，请仅连接可信的服务器"),
                            ),
                    )
                    .when(state.selected.is_some(), |row| {
                        row.child(
                            InlineConfirm::new("mcp-server-delete", state.confirm_delete)
                                .idle_label("删除服务器")
                                .confirm_label("确认删除")
                                .theme(theme)
                                .on_request(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = true;
                                    cx.notify();
                                }))
                                .on_confirm(cx.listener(|this, _, _, cx| {
                                    this.save_mcp(true, cx);
                                }))
                                .on_cancel(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = false;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(state.show_path, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_family.clone())
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(config_path),
                        )
                        .child(
                            Button::new("复制路径")
                                .icon(Icon::Copy)
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        copy_path.clone(),
                                    ));
                                    this.notice = Some("已复制 mcp.json 路径".into());
                                    cx.notify();
                                })),
                        ),
                )
            });

        settings_page_container(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_5()
                .child(header)
                .child(server_strip)
                .when(creating, |page| page.child(presets))
                .child(identity_bar)
                .child(connection_card)
                .when_some(notice_banner, |page, banner| page.child(banner))
                .when_some(tools_card, |page, card| page.child(card))
                .child(footer),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_forms_validate_transport_and_preserve_arguments() {
        let (_, local) = parse_server(
            "local",
            "/bin/server",
            r#"["argument with spaces"]"#,
            r#"{"SETTING":"hello"}"#,
            false,
            true,
        )
        .unwrap();
        assert_eq!(local["args"][0], "argument with spaces");
        assert_eq!(local["env"]["SETTING"], "hello");
        assert!(local.get("url").is_none());
        let (_, remote) = parse_server(
            "remote",
            "https://example.com/mcp",
            "invalid ignored",
            "",
            true,
            false,
        )
        .unwrap();
        assert_eq!(remote["enabled"], false);
        assert!(remote.get("command").is_none());
        for (name, endpoint, args, env, http) in [
            ("", "x", "[]", "{}", false),
            ("x", "", "[]", "{}", false),
            ("x", "file:///tmp/mcp", "[]", "{}", true),
            ("x", "command", "[1]", "{}", false),
            ("x", "command", "[]", "{invalid}", false),
        ] {
            assert!(parse_server(name, endpoint, args, env, http, true).is_err());
        }
    }

    #[gpui::test]
    fn mcp_view_saves_lists_and_toggles_advanced_fields(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let (view, window) = cx.add_window_view(|_, cx| McpView::new(anchor.clone(), cx));
        window.simulate_resize(gpui::size(px(1280.), px(900.)));
        window.run_until_parked();

        assert!(window.debug_bounds("mcp-presets").is_some());
        let preset_btn = window.debug_bounds("mcp-preset-filesystem").unwrap();
        window.simulate_click(preset_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        assert!(window.debug_bounds("mcp-advanced-fields").is_some());
        view.read_with(window, |v, cx| {
            assert_eq!(v.name.read(cx).value(), "filesystem");
            assert_eq!(v.endpoint.read(cx).value(), "npx");
        });

        let save_btn = window.debug_bounds("mcp-save-button").unwrap();
        window.simulate_click(save_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        assert!(window.debug_bounds("mcp-server-filesystem").is_some());
        let raw = std::fs::read_to_string(dir.path().join("mcp.json")).unwrap();
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved["mcpServers"]["filesystem"]["command"], "npx");
    }
}
