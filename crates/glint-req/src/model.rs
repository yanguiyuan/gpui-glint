use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    #[default]
    Local,
    Plugin,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceConfig {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub kind: SourceKind,
    #[serde(default)]
    pub plugin_dir: String,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Present when this source is synced from the central Plugin Manager.
    #[serde(skip)]
    pub managed_identity: Option<String>,
    #[serde(skip)]
    pub managed_plugin: Option<glint_plugin::Plugin>,
}

impl PartialEq for SourceConfig {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.kind == other.kind
            && self.plugin_dir == other.plugin_dir
            && self.settings == other.settings
            && self.enabled == other.enabled
            && self.managed_identity == other.managed_identity
    }
}

impl Eq for SourceConfig {}

fn default_true() -> bool {
    true
}

impl SourceConfig {
    pub fn local_default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "本地需求池".into(),
            kind: SourceKind::Local,
            plugin_dir: String::new(),
            settings: BTreeMap::new(),
            enabled: true,
            managed_identity: None,
            managed_plugin: None,
        }
    }

    pub fn is_managed(&self) -> bool {
        self.managed_identity.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSettingField {
    pub id: String,
    pub title: String,
    pub default: String,
    pub description: Option<String>,
    pub placeholder: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDescriptor {
    pub id: String,
    pub name: String,
    pub version: String,
    pub settings: Vec<PluginSettingField>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusCategory {
    #[default]
    Todo,
    InProgress,
    Done,
    Cancelled,
}

impl StatusCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "未开始",
            Self::InProgress => "进行中",
            Self::Done => "已完成",
            Self::Cancelled => "已取消",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorityLevel {
    Urgent,
    High,
    #[default]
    Normal,
    Low,
}

impl PriorityLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Urgent => "最高",
            Self::High => "较高",
            Self::Normal => "普通",
            Self::Low => "较低",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub count: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusOption {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: StatusCategory,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderMeta {
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub current_user: Option<String>,
    #[serde(default)]
    pub supports_hierarchy: bool,
    #[serde(default)]
    pub supports_write: bool,
    #[serde(default)]
    pub views: Vec<ViewDef>,
    #[serde(default)]
    pub statuses: Vec<StatusOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldValue {
    #[serde(alias = "key")]
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebLink {
    #[serde(alias = "name")]
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    pub id: String,
    #[serde(default)]
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub item_type: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub children_count: u32,
    #[serde(default)]
    pub status_id: String,
    #[serde(default)]
    pub status_name: String,
    #[serde(default)]
    pub status_category: StatusCategory,
    #[serde(default)]
    pub status_color: Option<String>,
    #[serde(default)]
    pub priority_level: PriorityLevel,
    #[serde(default)]
    pub priority_label: String,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub iteration: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub web_links: Vec<WebLink>,
    #[serde(default)]
    pub created_at: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub extra_fields: Vec<FieldValue>,
}

impl WorkItem {
    pub fn resolved_web_links(&self) -> Vec<WebLink> {
        let mut links: Vec<WebLink> = Vec::new();
        for link in &self.web_links {
            let url = link.url.trim();
            if url.is_empty() || links.iter().any(|existing| existing.url == url) {
                continue;
            }
            let label = link.label.trim();
            links.push(WebLink {
                label: if label.is_empty() {
                    "打开网页".into()
                } else {
                    label.to_owned()
                },
                url: url.to_owned(),
            });
        }
        if let Some(primary) = self.web_url.as_deref().map(str::trim) {
            if !primary.is_empty() && !links.iter().any(|existing| existing.url == primary) {
                links.insert(
                    0,
                    WebLink {
                        label: "打开网页".into(),
                        url: primary.to_owned(),
                    },
                );
            }
        }
        links
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentItem {
    pub id: String,
    pub author: String,
    pub body: String,
    #[serde(default)]
    pub created_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionOption {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub target_status_id: Option<String>,
    #[serde(default)]
    pub target_status_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItemDetail {
    pub item: WorkItem,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    pub children: Vec<WorkItem>,
    #[serde(default)]
    pub comments: Vec<CommentItem>,
    #[serde(default)]
    pub transitions: Vec<TransitionOption>,
}

impl WorkItemDetail {
    pub(crate) fn merge_enrichment(&mut self, blocks: Vec<EnrichResult>) {
        for block in blocks {
            for link in block.web_links {
                let url = link.url.trim();
                if !url.is_empty() && !self.item.web_links.iter().any(|x| x.url.trim() == url) {
                    self.item.web_links.push(link);
                }
            }
            for field in block.fields {
                if !field.name.trim().is_empty()
                    && !field.value.trim().is_empty()
                    && !self
                        .fields
                        .iter()
                        .any(|x| x.name == field.name && x.value == field.value)
                {
                    self.fields.push(field);
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRequest {
    pub view_id: String,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub status_category: Option<StatusCategory>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default = "default_page_size")]
    pub page_size: u32,
}

fn default_page_size() -> u32 {
    50
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListResponse {
    #[serde(default)]
    pub items: Vec<WorkItem>,
    #[serde(default)]
    pub next_cursor: Option<String>,
    #[serde(default)]
    pub total: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload", rename_all = "snake_case")]
pub enum MutateRequest {
    Create {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        item_type: String,
        #[serde(default)]
        priority_level: PriorityLevel,
        #[serde(default)]
        parent_id: Option<String>,
    },
    Transition {
        item_id: String,
        transition_id: String,
        #[serde(default)]
        target_status_id: Option<String>,
    },
    Comment {
        item_id: String,
        body: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutMode {
    #[default]
    List,
    Kanban,
}

#[derive(Clone, Debug)]
pub struct EnricherPlugin {
    pub identity: String,
    pub session_id: Uuid,
    pub plugin: glint_plugin::Plugin,
    pub settings: BTreeMap<String, String>,
    pub hook: String,
}

impl PartialEq for EnricherPlugin {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.settings == other.settings
            && self.hook == other.hook
            && self.plugin.manifest.version == other.plugin.manifest.version
            && self.plugin.source == other.plugin.source
    }
}

impl Eq for EnricherPlugin {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrichResult {
    #[serde(default)]
    pub web_links: Vec<WebLink>,
    #[serde(default)]
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    pub error: Option<String>,
}
