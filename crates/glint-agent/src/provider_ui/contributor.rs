//! [`SettingsContributor`] adapter exposing Agent settings and dynamic provider entries
//! to a host Settings shell (L1).

use super::{Section, provider};
use crate::AgentWorkspace;
use gpui::{AnyElement, App, Entity, SharedString, Subscription, Window, prelude::*};
use gpui_glint::components::{
    Icon, SettingsContributor, SettingsGroupHeader, SettingsSectionItem,
};
use std::rc::Rc;
use uuid::Uuid;

pub mod settings_ids {
    use uuid::Uuid;

    pub const GENERAL: &str = "agent.general";
    pub const APPEARANCE: &str = "agent.appearance";
    pub const LANGUAGE_TOOLS: &str = "agent.language_tools";
    pub const LAYOUT: &str = "agent.layout";
    pub const STORAGE: &str = "agent.storage";
    pub const MEMORY: &str = "agent.memory";
    pub const SKILLS: &str = "agent.skills";
    pub const MCP: &str = "agent.mcp";
    pub const EXTERNAL_AGENTS: &str = "agent.external_agents";
    pub const TOOLS: &str = "agent.tools";
    pub const SHORTCUTS: &str = "agent.shortcuts";
    pub const PROVIDER_GROUP: &str = "供应商";
    pub const PROVIDER_PREFIX: &str = "agent.provider:";

    pub fn provider_item_id(id: Uuid) -> String {
        format!("{PROVIDER_PREFIX}{id}")
    }
}

fn section_for_id(item_id: &str) -> Option<Section> {
    match item_id {
        settings_ids::GENERAL => Some(Section::General),
        settings_ids::APPEARANCE => Some(Section::Appearance),
        settings_ids::LANGUAGE_TOOLS => Some(Section::LanguageTools),
        settings_ids::LAYOUT => Some(Section::Layout),
        settings_ids::STORAGE => Some(Section::Storage),
        settings_ids::MEMORY => Some(Section::Memory),
        settings_ids::SKILLS => Some(Section::Skills),
        settings_ids::MCP => Some(Section::Mcp),
        settings_ids::EXTERNAL_AGENTS => Some(Section::ExternalAgents),
        settings_ids::TOOLS => Some(Section::Tools),
        settings_ids::SHORTCUTS => Some(Section::Shortcuts),
        _ => None,
    }
}

fn parse_provider_id(item_id: &str) -> Option<Uuid> {
    item_id
        .strip_prefix(settings_ids::PROVIDER_PREFIX)
        .and_then(|raw| Uuid::parse_str(raw).ok())
}

pub struct AgentSettingsContributor {
    agent: Entity<AgentWorkspace>,
}

impl AgentSettingsContributor {
    pub fn new(agent: Entity<AgentWorkspace>) -> Self {
        Self { agent }
    }
}

impl SettingsContributor for AgentSettingsContributor {
    fn contributor_id(&self) -> &'static str {
        "glint-agent"
    }

    fn items(&self, cx: &App) -> Vec<SettingsSectionItem> {
        let mut items = vec![
            SettingsSectionItem::new(settings_ids::GENERAL, "常规", Icon::Settings).order(10),
            SettingsSectionItem::new(settings_ids::APPEARANCE, "外观", Icon::HalfCircle).order(20),
            SettingsSectionItem::new(settings_ids::LANGUAGE_TOOLS, "语言服务与格式化", Icon::Code)
                .keywords("lsp formatter rustfmt gofmt prettier 语言 格式化")
                .order(30),
            SettingsSectionItem::new(settings_ids::LAYOUT, "布局", Icon::Sidebar).order(40),
            SettingsSectionItem::new(settings_ids::STORAGE, "存储", Icon::Folder).order(50),
            SettingsSectionItem::new(settings_ids::MEMORY, "记忆", Icon::Database).order(70),
            SettingsSectionItem::new(settings_ids::SKILLS, "技能", Icon::Sparkles).order(80),
            SettingsSectionItem::new(settings_ids::MCP, "MCP", Icon::Workflow).order(90),
            SettingsSectionItem::new(
                settings_ids::EXTERNAL_AGENTS,
                "外部 Agent",
                Icon::External,
            )
            .order(100),
            SettingsSectionItem::new(settings_ids::TOOLS, "工具", Icon::Puzzle).order(110),
            SettingsSectionItem::new(settings_ids::SHORTCUTS, "键盘快捷键", Icon::Code).order(120),
        ];

        let agent = self.agent.read(cx);
        for (idx, profile) in agent.catalog.providers.iter().enumerate() {
            let detected = agent.provider_settings.discovered.iter().any(|found| {
                found.config.kind == profile.kind && found.config.base_url == profile.base_url
            });
            let balance_suffix = agent
                .provider_settings
                .deepseek_balances
                .get(&profile.id)
                .and_then(|res| res.as_ref().ok())
                .and_then(|b| b.compact_total())
                .map(|total| format!(" · {total}"))
                .unwrap_or_default();
            let subtitle = format!(
                "{} 个模型{}{balance_suffix}",
                profile.models.len(),
                if agent.provider_file_state.is_injected(profile.id) {
                    " · 配置文件"
                } else if detected {
                    " · 自动发现"
                } else {
                    ""
                }
            );
            let icon = if profile.kind == provider::Kind::ChatGpt {
                Icon::User
            } else {
                Icon::Globe
            };
            let id = profile.id;
            items.push(
                SettingsSectionItem::new(
                    settings_ids::provider_item_id(id),
                    profile.name.clone(),
                    icon,
                )
                .group(settings_ids::PROVIDER_GROUP)
                .subtitle(subtitle)
                .keywords(format!(
                    "{} {} 供应商 provider",
                    profile.name, profile.base_url
                ))
                .order(200 + idx as i32)
                .active_badge(agent.catalog.active == Some(id))
                .debug_selector(format!("provider-{id}")),
            );
        }

        items
    }

    fn group_headers(&self, _window: &mut Window, cx: &mut App) -> Vec<SettingsGroupHeader> {
        let trailing = self
            .agent
            .update(cx, |agent, cx| agent.add_provider_menu(cx).into_any_element());
        vec![SettingsGroupHeader::new(settings_ids::PROVIDER_GROUP, 200).trailing(trailing)]
    }

    fn render_item_trailing(
        &self,
        item_id: &str,
        row_group: SharedString,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let id = parse_provider_id(item_id)?;
        self.agent
            .update(cx, |agent, cx| agent.provider_remove_button(id, row_group, cx))
    }

    fn on_select(&self, item_id: &str, window: &mut Window, cx: &mut App) {
        self.agent.update(cx, |agent, cx| {
            agent.host_settings_active = true;
            if let Some(section) = section_for_id(item_id) {
                agent.provider_settings.section = section;
                match section {
                    Section::Mcp => {
                        let project = agent.history.active().project.clone();
                        agent.mcp_ui.update(cx, |view, cx| {
                            view.set_active_project(project);
                            view.reload_mcp(cx);
                        });
                    }
                    Section::ExternalAgents => {
                        let project = agent.history.active().project.clone();
                        agent.external_agent_ui.update(cx, |view, cx| {
                            view.set_active_project(project);
                            view.reload_external_agents(cx);
                        });
                    }
                    Section::Skills => {
                        agent.reload_skills(cx);
                    }
                    Section::Memory => {
                        let project = agent.history.active().project.clone();
                        agent.memory_ui.update(cx, |view, cx| {
                            view.set_active_project(project);
                            view.reload_memories(cx);
                        });
                    }
                    _ => {}
                }
                cx.notify();
            } else if let Some(id) = parse_provider_id(item_id) {
                agent.select_provider(id, window, cx);
            }
        });
    }

    fn on_deselect(&self, cx: &mut App) {
        self.agent.update(cx, |agent, cx| {
            agent.host_settings_active = false;
            agent.provider_settings.shortcut_recording = None;
            cx.notify();
        });
    }

    fn take_pending_selection(&self, cx: &mut App) -> Option<SharedString> {
        self.agent
            .update(cx, |agent, _| agent.provider_settings.pending_host_selection.take())
    }

    fn render_page(
        &self,
        item_id: &str,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(section) = section_for_id(item_id) {
            return Some(
                self.agent
                    .update(cx, |agent, cx| {
                        agent.provider_settings.section = section;
                        agent.settings_page(cx).into_any_element()
                    }),
            );
        }
        if let Some(id) = parse_provider_id(item_id) {
            return Some(
                self.agent
                    .update(cx, |agent, cx| {
                        agent.provider_settings.section = Section::Provider;
                        if agent.provider_settings.selected != Some(id) {
                            let draft = agent
                                .provider_settings
                                .drafts
                                .get(&id)
                                .cloned()
                                .or_else(|| {
                                    agent
                                        .catalog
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
                                agent.provider_settings.load(config, key, use_env, cx);
                            }
                        }
                        agent.settings_page(cx).into_any_element()
                    }),
            );
        }
        None
    }

    fn render_overlay(&self, _window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let confirming = self
            .agent
            .read(cx)
            .provider_settings
            .confirming_remove
            .is_some();
        confirming.then(|| {
            self.agent
                .update(cx, |agent, cx| agent.provider_remove_dialog(cx))
        })
    }

    fn observe(&self, on_change: Rc<dyn Fn(&mut App)>, cx: &mut App) -> Vec<Subscription> {
        vec![cx.observe(&self.agent, move |_, cx| on_change(cx))]
    }
}
