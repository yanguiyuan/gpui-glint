use super::*;
use gpui_glint::components::{
    CollapsePanel, InputField, MenuItem, PromptEditor, Select, SelectEvent, SelectOption, Skeleton,
    Switch, ThemeSelector, ThemeSelectorEvent,
};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ChatGptAuth {
    Login,
    Check,
    SignOut,
}

fn more_settings_content(
    response_timeout: Entity<TextEntry>,
    max_output_tokens: Entity<TextEntry>,
    theme: ThemePreset,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyElement {
    move |_, _| {
        let muted = theme.palette().text_muted;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .debug_selector(|| "provider-response-timeout".to_owned())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .w(px(128.))
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(muted))
                                    .child("响应空闲超时（秒）"),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    InputField::new("")
                                        .control(response_timeout.clone())
                                        .theme(theme)
                                        .render()
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(144.))
                            .text_size(px(11.))
                            .text_color(rgb(muted))
                            .child("连续未收到数据时的等待上限，默认 180 秒，可设 1–86400 秒。持续输出时不限制总时长。"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .debug_selector(|| "provider-max-output-tokens".to_owned())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .w(px(128.))
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(muted))
                                    .child("最大输出 token"),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    InputField::new("")
                                        .control(max_output_tokens.clone())
                                        .theme(theme)
                                        .render()
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(144.))
                            .text_size(px(11.))
                            .text_color(rgb(muted))
                            .child("单次回复输出上限，留空由模型或协议默认决定；可填正整数或 16K、32K（上限 1000000）。"),
                    ),
            )
            .into_any_element()
    }
}

fn parse_response_timeout(value: &str) -> Result<u64, String> {
    value
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|seconds| (1..=86400).contains(seconds))
        .ok_or_else(|| "响应空闲超时必须为 1–86400 秒的整数".into())
}

fn parse_max_output_tokens(value: &str) -> Result<Option<u64>, String> {
    let err = || "最大输出 token 必须为 1–1000000 的正整数（可用 16K、32K），或留空使用默认".into();
    match parse_context_window(value).map_err(|_| err())? {
        None => Ok(None),
        Some(tokens) if (1..=1_000_000).contains(&tokens) => Ok(Some(tokens)),
        Some(_) => Err(err()),
    }
}

fn parse_context_window(value: &str) -> Result<Option<u64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let cleaned = value.replace([',', '_'], "");
    let (number, multiplier) = match cleaned.chars().last() {
        Some('k' | 'K') => (&cleaned[..cleaned.len() - 1], 1_000_u64),
        Some('m' | 'M') => (&cleaned[..cleaned.len() - 1], 1_000_000_u64),
        _ => (cleaned.as_str(), 1_u64),
    };
    let parse = || -> Option<u64> {
        let (whole, fraction) = number.trim().split_once('.').unwrap_or((number.trim(), ""));
        if whole.is_empty()
            || !whole.bytes().all(|ch| ch.is_ascii_digit())
            || !fraction.bytes().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
        let base = whole.parse::<u64>().ok()?.checked_mul(multiplier)?;
        let extra = if fraction.is_empty() {
            0
        } else {
            let divisor = 10_u64.checked_pow(u32::try_from(fraction.len()).ok()?)?;
            let scaled = fraction.parse::<u64>().ok()?.checked_mul(multiplier)?;
            if scaled % divisor != 0 {
                return None;
            }
            scaled / divisor
        };
        base.checked_add(extra).filter(|value| *value > 0)
    };
    parse()
        .map(Some)
        .ok_or_else(|| "请输入正数 token 数，可用 256K、1M，或留空自动获取".into())
}

/// Index of the \"窗口外观\" segment that matches the current window theme. Every light
/// preset selects 浅色 and every dark preset selects 深色; only the two anchors are offered.
fn appearance_segment(theme: ThemePreset) -> usize {
    usize::from(theme.is_dark())
}

fn available_model_row(
    model: &str,
    added: bool,
    theme: ThemePreset,
    on_add: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let selector: SharedString = format!("add-model:{model}").into();
    div()
        .id(SharedString::from(format!("available-model:{model}")))
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex_1().child(model.to_owned()))
        .child(
            Button::new(if added { "已添加" } else { "添加" })
                .icon(if added { Icon::CheckCircle } else { Icon::Plus })
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Mini)
                .theme(theme)
                .when(added, |button| button.disabled())
                .render()
                .debug_selector(move || selector.to_string())
                .when(!added, |button| button.on_click(on_add)),
        )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    LanguageTools,
    Layout,
    Storage,
    Vault,
    Shortcuts,
    Memory,
    Skills,
    Mcp,
    ExternalAgents,
    Tools,
    Provider,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Appearance => "外观",
            Self::LanguageTools => "语言服务与格式化",
            Self::Layout => "布局",
            Self::Storage => "存储",
            Self::Vault => "密码箱",
            Self::Shortcuts => "键盘快捷键",
            Self::Memory => "记忆",
            Self::Skills => "技能",
            Self::Mcp => "MCP",
            Self::ExternalAgents => "外部 Agent",
            Self::Tools => "工具",
            Self::Provider => "供应商",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum ProviderTab {
    #[default]
    Connection,
    Models,
}

pub struct Settings {
    pub shortcut_recording: Option<crate::shortcuts::ProjectAction>,
    pub shortcut_message: Option<String>,
    pub theme_selector: Entity<ThemeSelector>,
    pub terminal_ai_select: Entity<Select>,
    pub(crate) pending_host_selection: Option<SharedString>,
    pub compaction_threshold: Entity<TextEntry>,
    compaction_message: Option<String>,
    pub max_calls_per_turn: Entity<TextEntry>,
    pub max_rounds_per_turn: Entity<TextEntry>,
    tool_budget_message: Option<String>,
    /// Optional override for the commit-message system prompt.
    pub commit_prompt: Entity<PromptEditor>,
    pub discovered: Vec<discovery::DiscoveredProvider>,
    pub selected: Option<Uuid>,
    original: provider::Config,
    drafts: HashMap<Uuid, (provider::Config, String, bool)>,
    pub models: Vec<String>,
    default_model: String,
    available_models: Vec<String>,
    context_windows: HashMap<String, u64>,
    context_origin: String,
    window_inputs: HashMap<String, Entity<TextEntry>>,
    new_model_window: Entity<TextEntry>,
    pub discovering: Option<Task<()>>,
    pub section: Section,
    /// Whether the "+" dropdown in the provider list header is open.
    add_menu_open: bool,
    /// Provider awaiting confirmation in the remove dialog.
    pub(crate) confirming_remove: Option<Uuid>,
    tab: ProviderTab,
    pub search: Entity<TextEntry>,
    pub kind: provider::Kind,
    protocol: provider::Protocol,
    pub name: Entity<TextEntry>,
    pub url: Entity<TextEntry>,
    response_timeout: Entity<TextEntry>,
    max_output_tokens: Entity<TextEntry>,
    more_settings: Entity<CollapsePanel>,
    pub model: Entity<TextEntry>,
    pub key: Entity<TextEntry>,
    pub key_env: Entity<TextEntry>,
    pub web_search_base_url: Entity<TextEntry>,
    pub web_search_api_key: Entity<TextEntry>,
    pub web_search_message: Option<String>,
    use_env: bool,
    pub message: Option<String>,
    pub testing: Option<Task<()>>,
    pub auth_task: Option<Task<()>>,
    pub deepseek_balances: HashMap<Uuid, Result<provider::DeepSeekBalance, String>>,
    pub balance_task: Option<Task<()>>,
    chatgpt_account: Option<String>,
}

impl Settings {
    pub fn new(
        config: Option<&provider::Config>,
        discovered: Vec<discovery::DiscoveredProvider>,
        cx: &mut Context<AgentWorkspace>,
    ) -> Self {
        let selected = config.map(|config| config.id);
        let config = config.cloned().unwrap_or_default();
        let response_timeout = cx.new(|cx| {
            TextEntry::new(
                cx,
                "默认 180 秒",
                config.response_timeout_seconds.to_string(),
            )
        });
        let max_output_tokens = cx.new(|cx| {
            TextEntry::new(
                cx,
                "跟随模型默认",
                config
                    .max_output_tokens
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            )
        });
        let more_settings = cx.new(|cx| {
            CollapsePanel::new("更多设置")
                .compact()
                .guard_line(true)
                .content(more_settings_content(
                    response_timeout.clone(),
                    max_output_tokens.clone(),
                    gpui_glint::theme::active_theme(cx),
                ))
        });
        let commit_prompt = cx.new(|cx| {
            PromptEditor::new(cx, commit_message::DEFAULT_PROMPT)
                .font_size(13.)
                .min_rows(3)
        });
        let mut last_prompt = String::new();
        let mut was_composing = false;
        cx.observe(&commit_prompt, move |_, editor, cx| {
            let editor = editor.read(cx);
            let composing = editor.is_composing();
            if editor.value() != last_prompt || composing != was_composing {
                last_prompt = editor.value().to_owned();
                was_composing = composing;
                cx.notify();
            }
        })
        .detach();
        let theme_selector = cx.new(|cx| {
            ThemeSelector::new(cx)
                .selected(ThemePreset::DEFAULT_LIGHT)
                .width(260.)
        });
        cx.subscribe(
            &theme_selector,
            |_, _, event: &ThemeSelectorEvent, cx| {
                let ThemeSelectorEvent::Changed(theme) = *event;
                gpui_glint::theme::set_active_theme(cx, theme);
            },
        )
        .detach();
        let terminal_ai_select = cx.new(|cx| {
            Select::new([SelectOption::new("", "跟随当前对话模型")], cx)
                .selected("")
                .placeholder("跟随当前对话模型")
                .searchable(true)
                .width(260.)
        });
        cx.subscribe(&terminal_ai_select, |this, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            let agents = &this.external_agent_ui.read(cx).catalog;
            let mut catalog = this.catalog.clone();
            if catalog
                .select_terminal(value, agents)
                .and_then(|_| catalog.save(&this.catalog_path()))
                .is_ok()
            {
                this.catalog = catalog;
            }
            let options = terminal_ai_options(&this.catalog, agents);
            this.provider_settings
                .sync_terminal_ai_select(&this.catalog, options, cx);
            cx.notify();
        })
        .detach();
        let mut entry = |hint: &str, value: &str| {
            cx.new(|cx| TextEntry::new(cx, hint.to_owned(), value.to_owned()))
        };
        Self {
            shortcut_recording: None,
            shortcut_message: None,
            theme_selector,
            terminal_ai_select,
            pending_host_selection: None,
            compaction_threshold: entry("1–99，例如 75", "75"),
            compaction_message: None,
            max_calls_per_turn: entry(
                &format!(
                    "{}–{}，默认 {}",
                    model::MIN_MAX_CALLS_PER_TURN,
                    model::MAX_MAX_CALLS_PER_TURN,
                    model::DEFAULT_MAX_CALLS_PER_TURN
                ),
                &model::DEFAULT_MAX_CALLS_PER_TURN.to_string(),
            ),
            max_rounds_per_turn: entry(
                &format!(
                    "{}–{}，默认 {}",
                    model::MIN_MAX_ROUNDS_PER_TURN,
                    model::MAX_MAX_ROUNDS_PER_TURN,
                    model::DEFAULT_MAX_ROUNDS_PER_TURN
                ),
                &model::DEFAULT_MAX_ROUNDS_PER_TURN.to_string(),
            ),
            tool_budget_message: None,
            commit_prompt,
            selected,
            discovered,
            models: config.models.clone(),
            default_model: config.model.clone(),
            drafts: HashMap::new(),
            available_models: vec![],
            context_windows: config.model_context_windows.clone(),
            context_origin: config.base_url.clone(),
            window_inputs: config
                .models
                .iter()
                .map(|model| {
                    let value = config
                        .context_window_overrides
                        .get(model)
                        .map(u64::to_string)
                        .unwrap_or_default();
                    (model.clone(), entry("自动获取", &value))
                })
                .collect(),
            new_model_window: entry("例如 1M，留空自动", ""),
            discovering: None,
            section: Section::General,
            add_menu_open: false,
            confirming_remove: None,
            tab: ProviderTab::Connection,
            kind: config.kind,
            protocol: config.protocol,
            search: entry("搜索设置或供应商…", ""),
            name: entry("供应商名称", &config.name),
            url: entry("https://your-provider.example/v1", &config.base_url),
            response_timeout,
            max_output_tokens,
            more_settings,
            model: entry("输入模型 ID", ""),
            key: entry("输入或替换 API Key", ""),
            key_env: entry(
                "例如 DEEPSEEK_API_KEY",
                config.api_key_env.as_deref().unwrap_or(""),
            ),
            web_search_base_url: entry("默认 https://api.deepseek.com", ""),
            web_search_api_key: entry("留空自动复用 DeepSeek 供应商或环境变量", ""),
            web_search_message: None,
            use_env: config.api_key_env.is_some(),
            chatgpt_account: chatgpt::saved_account_label(&config),
            original: config,
            message: None,
            testing: None,
            auth_task: None,
            deepseek_balances: HashMap::new(),
            balance_task: None,
        }
    }

    pub(crate) fn load(
        &mut self,
        config: provider::Config,
        key: String,
        use_env: bool,
        cx: &mut Context<AgentWorkspace>,
    ) {
        self.more_settings
            .update(cx, |panel, cx| panel.set_expanded(false, cx));
        self.discovering = None;
        self.testing = None;
        self.auth_task = None;
        self.balance_task = None;
        self.selected = Some(config.id);
        self.chatgpt_account = chatgpt::saved_account_label(&config);
        self.kind = config.kind;
        self.protocol = config.protocol;
        self.models = config.models.clone();
        self.context_windows = config.model_context_windows.clone();
        self.context_origin = config.base_url.clone();
        self.window_inputs = config
            .models
            .iter()
            .map(|model| {
                let value = config
                    .context_window_overrides
                    .get(model)
                    .map(u64::to_string)
                    .unwrap_or_default();
                let entry = cx
                    .new(|cx| TextEntry::new(cx, "自动获取", value).theme(ThemePreset::Moonstone));
                (model.clone(), entry)
            })
            .collect();
        self.new_model_window
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.default_model = config.model.clone();
        self.use_env = use_env;
        self.available_models.clear();
        self.message = None;
        self.name
            .update(cx, |entry, cx| entry.set_value(config.name.clone(), cx));
        self.url
            .update(cx, |entry, cx| entry.set_value(config.base_url.clone(), cx));
        self.response_timeout.update(cx, |entry, cx| {
            entry.set_value(config.response_timeout_seconds.to_string(), cx)
        });
        self.max_output_tokens.update(cx, |entry, cx| {
            entry.set_value(
                config
                    .max_output_tokens
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
                cx,
            )
        });
        self.key_env.update(cx, |entry, cx| {
            entry.set_value(config.api_key_env.clone().unwrap_or_default(), cx)
        });
        self.key.update(cx, |entry, cx| entry.set_value(key, cx));
        self.model.update(cx, |entry, cx| entry.set_value("", cx));
        self.original = config;
    }

    pub(crate) fn is_deepseek(&self, cx: &App) -> bool {
        self.kind == provider::Kind::Compatible
            && (self.original.discovery_id.as_deref() == Some("deepseek")
                || reqwest::Url::parse(self.url.read(cx).value().trim())
                    .ok()
                    .and_then(|url| url.host_str().map(provider::is_deepseek_host))
                    .unwrap_or(false))
    }

    pub fn sync_terminal_ai_select(
        &self,
        catalog: &provider_catalog::ProviderCatalog,
        options: Vec<SelectOption>,
        cx: &mut Context<AgentWorkspace>,
    ) {
        let selected = catalog.terminal_selection_value();
        self.terminal_ai_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(Some(selected.into()), cx);
        });
    }

    pub fn sync_theme_controls(&self, theme: ThemePreset, cx: &mut Context<AgentWorkspace>) {
        self.theme_selector.update(cx, |selector, cx| {
            selector.set_selected(theme, cx);
        });
        self.more_settings.update(cx, |panel, cx| {
            panel.set_content(
                more_settings_content(
                    self.response_timeout.clone(),
                    self.max_output_tokens.clone(),
                    theme,
                ),
                cx,
            );
        });
    }
}


/// Builds Code Review model choices `(value, full_label, short_label)` where `""`
/// means follow the active Agent chat model.
pub(crate) fn review_model_entries(
    catalog: &provider_catalog::ProviderCatalog,
    active_provider: &provider::Config,
) -> Vec<(String, String, String)> {
    let active_model = if active_provider.enabled && !active_provider.model.trim().is_empty() {
        active_provider.model.clone()
    } else if active_provider.enabled && active_provider.kind == provider::Kind::ChatGpt {
        active_provider.name.clone()
    } else {
        "未配置模型".to_owned()
    };
    let mut out = vec![(
        String::new(),
        format!("跟随当前对话模型 ({active_model})"),
        active_model,
    )];
    for prov in &catalog.providers {
        if !prov.enabled {
            continue;
        }
        let models: Vec<String> = if prov.models.is_empty() {
            if !prov.model.trim().is_empty() {
                vec![prov.model.clone()]
            } else if prov.kind == provider::Kind::ChatGpt {
                vec![String::new()]
            } else {
                Vec::new()
            }
        } else {
            prov.models.clone()
        };
        for m in models {
            let short = if m.is_empty() {
                "默认模型".to_owned()
            } else {
                m.clone()
            };
            let value = format!("{}::{m}", prov.id);
            let label = format!("{short} · {}", prov.name);
            out.push((value, label, short));
        }
    }
    out
}

pub(super) fn external_model_options(
    agents: &crate::external_agent::ExternalAgentCatalog,
    selected_default: Option<&str>,
) -> Vec<(String, String)> {
    let mut options = Vec::new();
    for (id, agent) in agents.enabled_agents() {
        let alias = if id == "antigravity" {
            "antigravity (agy)"
        } else {
            id
        };
        let mut add = |model: &str, name: &str| {
            options.push((
                provider_catalog::external_selection(id, model),
                format!("{alias} · {name}"),
            ));
        };
        if agent.models.is_empty()
            || selected_default == Some(id)
        {
            add("", "默认模型");
        }
        for model in &agent.models {
            add(&model.id, model.display_name());
        }
    }
    options
}

pub(super) fn terminal_ai_options(
    catalog: &provider_catalog::ProviderCatalog,
    agents: &crate::external_agent::ExternalAgentCatalog,
) -> Vec<SelectOption> {
    let mut options = vec![SelectOption::new("", "跟随当前对话模型")];
    for profile in catalog
        .providers
        .iter()
        .filter(|profile| profile.enabled && profile.validate().is_ok())
    {
        let models = if profile.models.is_empty() && profile.kind == provider::Kind::ChatGpt {
            vec![String::new()]
        } else {
            profile.models.clone()
        };
        for model in models {
            let display_model = if model.is_empty() {
                "默认模型"
            } else {
                &model
            };
            let label = format!(
                "{} · {}",
                profile.name,
                crate::composer_chips::short_model_name(display_model)
            );
            options.push(SelectOption::new(format!("{}:{model}", profile.id), label));
        }
    }
    options.extend(external_model_options(agents, catalog.terminal_external_agent.as_deref().filter(|_| catalog.terminal_model.is_empty())).into_iter().map(|(value, label)| SelectOption::new(value, label)));
    if let Some(id) = &catalog.terminal_external_agent {
        let selected = catalog.terminal_selection_value();
        if !options.iter().any(|o| o.value.as_ref() == selected) {
            options.push(
                SelectOption::new(
                    selected,
                    format!("{id} · {}（不可用）", catalog.terminal_model),
                )
                .disabled(true),
            );
        }
    }
    options
}

mod actions;
mod appearance;
mod contributor;
mod overview;
mod render;
mod shortcuts;
mod sidebar;
#[cfg(test)]
mod tests;

pub use contributor::{AgentSettingsContributor, settings_ids};
