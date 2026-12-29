use chrono::{DateTime, Local};
use gpui_glint::{components::PastedImage, theme::ThemePreset};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io, path::Path, sync::Arc};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub enum Role {
    User,
    Agent,
    Notice,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
    /// Preserves the structured tool history of a run interrupted by process exit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkpoint: bool,
    /// Marks a pre-steering agent segment whose structured tool history must be replayed on later turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted_at: Option<DateTime<Local>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<MessageDisplay>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_replies: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thinking_ms: std::collections::BTreeMap<usize, u64>,
    #[serde(default)]
    pub blocks: Vec<crate::generation::ContentBlock>,
    #[serde(default)]
    pub tools: Vec<crate::tools::ToolRecord>,
    #[serde(default)]
    pub stats: Option<crate::generation::GenerationStats>,
    #[serde(default)]
    pub images: Vec<MessageImage>,
    #[serde(default)]
    pub memory_recall: Option<crate::memory::Recall>,
    pub role: Role,
    pub text: String,
    pub time: DateTime<Local>,
}

/// Compact presentation is independent of the complete text sent to providers.
#[derive(Clone, Serialize, Deserialize)]
pub struct MessageDisplay {
    pub text: String,
    pub attachments: Vec<gpui_glint::components::ComposerReference>,
}
impl Message {
    pub fn display_markdown(&self, session: Uuid, index: usize) -> std::borrow::Cow<'_, str> {
        match &self.display {
            Some(display) => std::borrow::Cow::Owned(display.markdown(session, index)),
            None => std::borrow::Cow::Borrowed(&self.text),
        }
    }

    pub fn copyable_markdown(&self, session: Uuid, index: usize) -> Option<String> {
        let text = match self.role {
            Role::User => self
                .display
                .as_ref()
                .map_or_else(|| self.text.clone(), |display| display.text.clone()),
            Role::Agent if self.blocks.is_empty() => {
                self.display_markdown(session, index).into_owned()
            }
            Role::Agent => {
                let split = self
                    .blocks
                    .iter()
                    .rposition(|block| !matches!(block, crate::generation::ContentBlock::Text(_)))
                    .map_or(0, |last_process| last_process + 1);
                self.blocks[split..]
                    .iter()
                    .filter_map(|block| match block {
                        crate::generation::ContentBlock::Text(text) if !text.trim().is_empty() => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
            Role::Notice => return None,
        };
        (!text.trim().is_empty()).then_some(text)
    }
}
impl MessageDisplay {
    pub fn from_submission(
        submission: &gpui_glint::components::ComposerSubmission,
    ) -> Option<Self> {
        let attachments: Vec<_> = submission
            .references
            .iter()
            .filter(|r| r.is_present(&submission.text))
            .cloned()
            .collect();
        (!attachments.is_empty()).then(|| Self {
            text: submission.text.to_string(),
            attachments,
        })
    }
    pub fn markdown(&self, session: Uuid, message: usize) -> String {
        let mut links: Vec<_> = self
            .attachments
            .iter()
            .enumerate()
            .flat_map(|(index, reference)| {
                reference
                    .token_ranges(&self.text)
                    .map(move |range| (range, index))
            })
            .collect();
        links.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
        let mut text = String::with_capacity(self.text.len());
        let mut written = 0;
        for (range, index) in links {
            if range.start < written {
                continue;
            }
            let reference = &self.attachments[index];
            let scheme = if reference.text_attachment {
                "glint-paste"
            } else {
                "glint-reference"
            };
            text.push_str(&self.text[written..range.start]);
            text.push('[');
            for c in self.text[range.clone()].chars() {
                if matches!(c, '[' | ']' | '\\' | '`' | '*' | '_' | '<' | '>' | '&') {
                    text.push('\\');
                }
                text.push(c);
            }
            use std::fmt::Write as _;
            let _ = write!(text, "]({scheme}://{session}/{message}/{index})");
            written = range.end;
        }
        text.push_str(&self.text[written..]);
        text
    }
}

/// An image attached to a user message, persisted as base64 so the provider
/// keeps seeing it in later turns.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MessageImage {
    pub media_type: String,
    #[serde(default, skip_serializing_if = "str::is_empty")]
    pub data: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct DraftImageFile {
    media_type: String,
    file: String,
}

/// Store only the model selection. Credentials and endpoint settings live
/// in the provider catalog. IDs used by the composer are process-local.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct QueuedPrompt {
    #[serde(skip)]
    pub id: u64,
    #[serde(skip)]
    pub restored: bool,
    pub provider: Uuid,
    pub model: String,
    pub text: String,
    pub references: Vec<gpui_glint::components::ComposerReference>,
    #[serde(skip)]
    pub images: Vec<PastedImage>,
    #[serde(default)]
    image_files: Vec<DraftImageFile>,
}

impl QueuedPrompt {
    pub fn new(
        id: u64,
        config: &crate::provider::Config,
        submission: &gpui_glint::components::ComposerSubmission,
    ) -> Self {
        Self {
            id,
            restored: false,
            provider: config.id,
            model: config.model.clone(),
            text: submission.text.to_string(),
            references: submission.references.clone(),
            images: submission.images.clone(),
            image_files: Vec::new(),
        }
    }

    pub fn missing_images(&self) -> bool {
        self.images.len() < self.image_files.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHandoff {
    pub from_label: String,
    pub to_label: String,
    pub time: DateTime<Local>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub channel_group_member: bool,
    #[serde(default)]
    pub compaction: Option<crate::compaction::Summary>,
    #[serde(default)]
    pub partner_id: Option<Uuid>,
    #[serde(default)]
    pub partner_goal: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_handoff: Option<SessionHandoff>,
    #[serde(default)]
    pub wake_mode: Option<crate::schedules::WakeMode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos: Vec<crate::todo::Item>,
    #[serde(default)]
    pub project: Option<std::path::PathBuf>,
    pub id: Uuid,
    pub title: String,
    pub updated: DateTime<Local>,
    pub messages: Vec<Message>,
    /// Display-only changes keyed by the number of preceding conversation messages.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) model_changes: crate::system_feed::Changes,
    pub draft: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub reverted_changes: std::collections::BTreeSet<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draft_references: Vec<gpui_glint::components::ComposerReference>,
    #[serde(skip)]
    pub draft_images: Vec<PastedImage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) queued: Vec<QueuedPrompt>,
    #[serde(default)]
    pub context: Option<crate::context_usage::ContextSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    draft_image_files: Vec<DraftImageFile>,
    #[serde(skip)]
    pub messages_unloaded: bool,
    #[serde(skip)]
    pub message_count_hint: usize,
}

pub(crate) const CHECKPOINT_NOTICE: &str =
    "上次任务意外中断，已恢复最近的检查点。请核对工具执行结果后继续。";

impl Session {
    /// Serializes session metadata columns' companion JSON payload without cloning or serializing `messages`.
    pub fn metadata_payload_value(&self) -> Result<serde_json::Value, String> {
        #[derive(Serialize)]
        struct SessionPayload<'a> {
            #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
            model_changes: &'a crate::system_feed::Changes,
            channel_group_member: bool,
            compaction: &'a Option<crate::compaction::Summary>,
            partner_id: Option<Uuid>,
            partner_goal: Option<Uuid>,
            #[serde(skip_serializing_if = "Option::is_none")]
            external_agent: &'a Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            external_model: &'a Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            external_session_id: &'a Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pending_handoff: &'a Option<SessionHandoff>,
            wake_mode: Option<crate::schedules::WakeMode>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            todos: &'a Vec<crate::todo::Item>,
            #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
            reverted_changes: &'a std::collections::BTreeSet<Uuid>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            draft_references: &'a Vec<gpui_glint::components::ComposerReference>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            queued: &'a Vec<QueuedPrompt>,
            context: &'a Option<crate::context_usage::ContextSnapshot>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            draft_image_files: &'a Vec<DraftImageFile>,
        }
        serde_json::to_value(SessionPayload {
            model_changes: &self.model_changes,
            channel_group_member: self.channel_group_member,
            compaction: &self.compaction,
            partner_id: self.partner_id,
            partner_goal: self.partner_goal,
            external_agent: &self.external_agent,
            external_model: &self.external_model,
            external_session_id: &self.external_session_id,
            pending_handoff: &self.pending_handoff,
            wake_mode: self.wake_mode,
            todos: &self.todos,
            reverted_changes: &self.reverted_changes,
            draft_references: &self.draft_references,
            queued: &self.queued,
            context: &self.context,
            draft_image_files: &self.draft_image_files,
        })
        .map_err(|e| e.to_string())
    }

    pub fn new() -> Self {
        Self {
            compaction: None,
            channel_group_member: false,
            partner_id: None,
            partner_goal: None,
            external_agent: None,
            external_model: None,
            external_session_id: None,
            pending_handoff: None,
            wake_mode: None,
            todos: Vec::new(),
            project: None,
            id: Uuid::new_v4(),
            title: "新会话".into(),
            updated: Local::now(),
            messages: vec![],
            model_changes: Default::default(),
            draft: String::new(),
            reverted_changes: Default::default(),
            draft_references: Vec::new(),
            draft_images: Vec::new(),
            queued: Vec::new(),
            context: None,
            draft_image_files: Vec::new(),
            messages_unloaded: false,
            message_count_hint: 0,
        }
    }

    pub fn message_count(&self) -> usize {
        if self.messages_unloaded {
            self.message_count_hint
        } else {
            self.messages.len()
        }
    }

    /// Replacement truncates the conversation, so only the final pair is eligible.
    pub fn interrupted_turn(&self) -> Option<(usize, bool)> {
        let [.., user, notice] = self.messages.as_slice() else {
            return None;
        };
        if user.role != Role::User
            || notice.role != Role::Notice
            || !(notice.text.starts_with("请求失败：")
                || notice.text == "已停止回复。"
                || notice.checkpoint)
        {
            return None;
        }
        // Even an empty checkpoint may predate an unrecorded side effect.
        let has_progress = notice.checkpoint
            || !notice.tools.is_empty()
            || notice.blocks.iter().any(|block| match block {
                crate::generation::ContentBlock::Thinking(_) => false,
                crate::generation::ContentBlock::Text(text) => !text.trim().is_empty(),
                _ => true,
            });
        Some((self.messages.len() - 2, has_progress))
    }

    pub fn can_retry_message(&self, index: usize) -> bool {
        self.interrupted_turn() == Some((index, false))
    }

    pub fn retry_prefix(&self, index: usize) -> Result<Self, String> {
        if !self.can_retry_message(index) {
            return Err("这条消息已无法重试".into());
        }
        let mut prefix = self.clone();
        prefix.messages.truncate(index);
        // A model chosen after failure belongs before the replacement prompt.
        let later = prefix.model_changes.split_off(&(index + 1));
        for changes in later.into_values() {
            prefix.model_changes.entry(index).or_default().extend(changes);
        }
        // Summaries after this point contain discarded messages and must not be sent.
        if prefix
            .compaction
            .as_ref()
            .is_some_and(|summary| summary.through > index)
        {
            prefix.compaction = None;
        }
        prefix.context = None;
        prefix.todos.clear();
        prefix.external_session_id = None;
        Ok(prefix)
    }

    pub fn push(&mut self, role: Role, text: String) {
        self.push_message(role, text, vec![]);
    }

    pub fn push_message(&mut self, role: Role, text: String, images: Vec<MessageImage>) {
        if self.messages.is_empty() && role == Role::User {
            let subject = if text.trim().is_empty() && !images.is_empty() {
                "[图片]".to_string()
            } else {
                text.clone()
            };
            self.title = subject.split_whitespace().collect::<Vec<_>>().join(" ");
            if self.title.chars().count() > 24 {
                self.title = self.title.chars().take(24).collect::<String>() + "…";
            }
        }
        self.updated = Local::now();
        self.messages.push(Message {
            checkpoint: false,
            steered: false,
            compacted_at: None,
            display: None,
            quick_replies: Vec::new(),
            thinking_ms: Default::default(),
            blocks: vec![],
            tools: vec![],
            stats: None,
            memory_recall: None,
            images,
            role,
            text,
            time: self.updated,
        });
    }
}

pub const DEFAULT_MAX_CALLS_PER_TURN: usize = 80;
pub const MIN_MAX_CALLS_PER_TURN: usize = 10;
pub const MAX_MAX_CALLS_PER_TURN: usize = 500;

pub const DEFAULT_MAX_ROUNDS_PER_TURN: usize = 60;
pub const MIN_MAX_ROUNDS_PER_TURN: usize = 5;
pub const MAX_MAX_ROUNDS_PER_TURN: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolBudgetSettings {
    #[serde(default = "default_max_calls_per_turn")]
    pub max_calls_per_turn: usize,
    #[serde(default = "default_max_rounds_per_turn")]
    pub max_rounds_per_turn: usize,
}

fn default_max_calls_per_turn() -> usize {
    DEFAULT_MAX_CALLS_PER_TURN
}

fn default_max_rounds_per_turn() -> usize {
    DEFAULT_MAX_ROUNDS_PER_TURN
}

impl Default for ToolBudgetSettings {
    fn default() -> Self {
        Self {
            max_calls_per_turn: DEFAULT_MAX_CALLS_PER_TURN,
            max_rounds_per_turn: DEFAULT_MAX_ROUNDS_PER_TURN,
        }
    }
}

pub fn parse_max_calls_per_turn(raw: &str) -> Result<usize, String> {
    raw.trim()
        .parse::<usize>()
        .ok()
        .filter(|v| (MIN_MAX_CALLS_PER_TURN..=MAX_MAX_CALLS_PER_TURN).contains(v))
        .ok_or_else(|| {
            format!(
                "单轮最大工具调用次数须为 {MIN_MAX_CALLS_PER_TURN}–{MAX_MAX_CALLS_PER_TURN} 的整数"
            )
        })
}

pub fn parse_max_rounds_per_turn(raw: &str) -> Result<usize, String> {
    raw.trim()
        .parse::<usize>()
        .ok()
        .filter(|v| (MIN_MAX_ROUNDS_PER_TURN..=MAX_MAX_ROUNDS_PER_TURN).contains(v))
        .ok_or_else(|| {
            format!(
                "单轮最大调用轮次须为 {MIN_MAX_ROUNDS_PER_TURN}–{MAX_MAX_ROUNDS_PER_TURN} 的整数"
            )
        })
}

fn default_light_theme_id() -> String {
    ThemePreset::DEFAULT_LIGHT.id().to_owned()
}

fn default_dark_theme_id() -> String {
    ThemePreset::DEFAULT_DARK.id().to_owned()
}

/// Persisted light/dark theme pairing used by appearance settings and the day/night toggle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePreferences {
    #[serde(default = "default_light_theme_id")]
    pub light: String,
    #[serde(default = "default_dark_theme_id")]
    pub dark: String,
    #[serde(default)]
    pub active_dark: bool,
}

impl Default for ThemePreferences {
    fn default() -> Self {
        Self {
            light: default_light_theme_id(),
            dark: default_dark_theme_id(),
            active_dark: false,
        }
    }
}

impl ThemePreferences {
    pub fn light_theme(&self) -> ThemePreset {
        ThemePreset::from_id(&self.light)
            .filter(|theme| !theme.is_dark())
            .unwrap_or(ThemePreset::DEFAULT_LIGHT)
    }

    pub fn dark_theme(&self) -> ThemePreset {
        ThemePreset::from_id(&self.dark)
            .filter(|theme| theme.is_dark())
            .unwrap_or(ThemePreset::DEFAULT_DARK)
    }

    pub fn active_theme(&self) -> ThemePreset {
        if self.active_dark {
            self.dark_theme()
        } else {
            self.light_theme()
        }
    }

    /// Records the chosen theme under its matching light/dark slot and activates that mode.
    /// Returns whether any persisted field changed.
    pub fn select_theme(&mut self, theme: ThemePreset) -> bool {
        let mut changed = false;
        let id = theme.id();
        if theme.is_dark() {
            if self.dark != id {
                self.dark = id.to_owned();
                changed = true;
            }
            if !self.active_dark {
                self.active_dark = true;
                changed = true;
            }
        } else {
            if self.light != id {
                self.light = id.to_owned();
                changed = true;
            }
            if self.active_dark {
                self.active_dark = false;
                changed = true;
            }
        }
        changed
    }

    pub fn set_dark_mode(&mut self, dark: bool) -> ThemePreset {
        self.active_dark = dark;
        self.active_theme()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub agentspace: Option<std::path::PathBuf>,
    #[serde(default)]
    pub removed_projects: std::collections::HashSet<std::path::PathBuf>,
    #[serde(default)]
    pub workspace_display: crate::workspace_tree::DisplayMode,
    #[serde(default)]
    pub diff_style: gpui_glint::components::DiffStyle,
    #[serde(default)]
    pub toc_style: gpui_glint::components::DocumentTocStyle,
    #[serde(default)]
    pub content_width: gpui_glint::components::DocumentContentWidth,
    #[serde(default)]
    pub theme_preferences: ThemePreferences,
    #[serde(default)]
    pub workbench_settings: glint_ide::settings::WorkbenchSettings,
    #[serde(default = "crate::shortcuts::default_terminal_shortcut")]
    pub terminal_shortcut: String,
    #[serde(default = "crate::shortcuts::default_diff_shortcut")]
    pub diff_shortcut: String,
    #[serde(default = "crate::shortcuts::default_preview_shortcut")]
    pub preview_shortcut: String,
    #[serde(default = "crate::shortcuts::default_back_shortcut")]
    pub back_shortcut: String,
    #[serde(default = "crate::shortcuts::default_forward_shortcut")]
    pub forward_shortcut: String,
    #[serde(default)]
    pub definition_modifier: crate::shortcuts::DefinitionModifier,
    #[serde(default)]
    pub terminal_default_position: crate::terminal_ui::Position,
    #[serde(default)]
    pub quick_replies_enabled: bool,
    #[serde(default)]
    pub partner_models: std::collections::HashMap<Uuid, crate::partner_model::Selection>,
    #[serde(default)]
    pub compaction_settings: crate::compaction::Settings,
    #[serde(default)]
    pub tool_budget: ToolBudgetSettings,
    #[serde(default)]
    pub commit_message: crate::commit_message::Settings,
    #[serde(default)]
    pub preferred_partner: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_external_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_external_model: Option<String>,
    #[serde(default)]
    pub access_mode: crate::tools::AccessMode,
    #[serde(default)]
    pub disabled_tools: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub projects: Vec<std::path::PathBuf>,
    #[serde(default)]
    pub open_project_workspaces: Vec<std::path::PathBuf>,
    #[serde(default)]
    pub project_metadata:
        std::collections::HashMap<std::path::PathBuf, crate::project_grouping::Metadata>,
    /// An empty override explicitly disables automatic worktree grouping.
    #[serde(default)]
    pub project_group_overrides: std::collections::HashMap<std::path::PathBuf, String>,
    #[serde(default)]
    pub pinned_git_branches: std::collections::HashMap<std::path::PathBuf, Vec<String>>,
    #[serde(default)]
    pub group_by_project: bool,
    #[serde(default)]
    pub group_by_partner: bool,
    pub sessions: Vec<Session>,
    pub active: Uuid,
}

impl Default for History {
    fn default() -> Self {
        let session = Session::new();
        Self {
            terminal_shortcut: crate::shortcuts::default_terminal_shortcut(),
            diff_shortcut: crate::shortcuts::default_diff_shortcut(),
            preview_shortcut: crate::shortcuts::default_preview_shortcut(),
            back_shortcut: crate::shortcuts::default_back_shortcut(),
            forward_shortcut: crate::shortcuts::default_forward_shortcut(),
            definition_modifier: Default::default(),
            terminal_default_position: Default::default(),
            workspace_display: Default::default(),
            diff_style: Default::default(),
            toc_style: Default::default(),
            content_width: Default::default(),
            theme_preferences: Default::default(),
            workbench_settings: Default::default(),
            removed_projects: Default::default(),
            partner_models: Default::default(),
            quick_replies_enabled: false,
            compaction_settings: Default::default(),
            tool_budget: Default::default(),
            commit_message: Default::default(),
            preferred_partner: None,
            active_external_agent: None,
            active_external_model: None,
            access_mode: crate::tools::AccessMode::default(),
            disabled_tools: Default::default(),
            agentspace: None,
            projects: vec![],
            open_project_workspaces: vec![],
            project_metadata: Default::default(),
            project_group_overrides: Default::default(),
            pinned_git_branches: Default::default(),
            group_by_project: true,
            group_by_partner: false,
            active: session.id,
            sessions: vec![session],
        }
    }
}

impl History {
    fn hydrate_session_images(directory: &Path, session: &mut Session) -> io::Result<()> {
        for image in session
            .messages
            .iter_mut()
            .flat_map(|message| &mut message.images)
        {
            if image.data.is_empty() {
                if let Some(file) = &image.file {
                    let bytes = read_image_file(directory, file)?;
                    image.data = String::from_utf8(bytes)
                        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                        .into();
                }
            }
        }
        Ok(())
    }

    fn hydrate_session_pending_images(directory: &Path, session: &mut Session) -> io::Result<()> {
        for item in &mut session.queued {
            if item.images.is_empty() && !item.image_files.is_empty() {
                // One missing queued attachment must not hide the entire history.
                // Retain its descriptor and block dispatch until the user reviews it.
                item.images = item
                    .image_files
                    .iter()
                    .filter_map(|image| {
                        let format = gpui::ImageFormat::from_mime_type(&image.media_type)?;
                        let bytes = read_image_file(directory, &image.file).ok()?;
                        Some(PastedImage::new(format, bytes))
                    })
                    .collect();
            }
        }
        if session.draft_images.is_empty() && !session.draft_image_files.is_empty() {
            for image in &session.draft_image_files {
                let format = gpui::ImageFormat::from_mime_type(&image.media_type)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "未知图片格式"))?;
                session.draft_images.push(PastedImage::new(
                    format,
                    read_image_file(directory, &image.file)?,
                ));
            }
        }
        Ok(())
    }

    /// Loads session metadata + ONLY the active session's messages and images for fast startup.
    pub fn load_lazy(path: &Path) -> io::Result<Self> {
        let stored = crate::database::load_history_lazy(path).map_err(io::Error::other)?;
        let Some(mut history) = stored else {
            return Self::load(path);
        };
        crate::shortcuts::repair_project_shortcut_conflicts(&mut history);
        if history.sessions.is_empty() {
            let session = Session::new();
            history.active = session.id;
            history.sessions.push(session);
        }
        if !history.sessions.iter().any(|s| s.id == history.active) {
            history.active = history.sessions[0].id;
        }
        history
            .projects
            .retain(|path| !history.removed_projects.contains(path));
        history
            .open_project_workspaces
            .retain(|path| !history.removed_projects.contains(path));
        for session in &history.sessions {
            if let Some(project) = &session.project {
                if !history.projects.contains(project)
                    && !history.removed_projects.contains(project)
                {
                    history.projects.push(project.clone());
                }
            }
        }
        if let Some(project) = history.projects.first().cloned() {
            for session in &mut history.sessions {
                if session.project.is_none()
                    && (session.message_count() > 0
                        || !session.draft.is_empty()
                        || !session.queued.is_empty()
                        || !session.draft_image_files.is_empty())
                {
                    session.project = Some(project.clone());
                }
            }
        }
        let directory = path.with_extension("images");
        let active_id = history.active;
        for session in &mut history.sessions {
            Self::hydrate_session_pending_images(&directory, session)?;
            if session.id == active_id {
                if session.messages_unloaded {
                    session.messages = crate::database::load_session_messages(path, active_id)
                        .map_err(io::Error::other)?;
                    session.message_count_hint = session.messages.len();
                    session.messages_unloaded = false;
                }
                Self::hydrate_session_images(&directory, session)?;
            }
        }
        Ok(history)
    }

    /// Ensures a lazily-loaded session's messages and images are hydrated from SQLite/disk.
    pub fn ensure_session_loaded(&mut self, path: &Path, id: Uuid) -> io::Result<bool> {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return Ok(false);
        };
        if !session.messages_unloaded {
            return Ok(false);
        }
        session.messages =
            crate::database::load_session_messages(path, id).map_err(io::Error::other)?;
        session.message_count_hint = session.messages.len();
        session.messages_unloaded = false;
        let directory = path.with_extension("images");
        Self::hydrate_session_images(&directory, session)?;
        Ok(true)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let stored = crate::database::load_history(path).map_err(io::Error::other)?;
        let importing = stored.is_none();
        let mut history: Self = if let Some(value) = stored {
            serde_json::from_value(value)?
        } else {
            match std::fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
                Err(error) => return Err(error),
            }
        };
        crate::shortcuts::repair_project_shortcut_conflicts(&mut history);
        if history.sessions.is_empty() {
            let session = Session::new();
            history.active = session.id;
            history.sessions.push(session);
        }
        if !history.sessions.iter().any(|s| s.id == history.active) {
            history.active = history.sessions[0].id;
        }
        history
            .projects
            .retain(|path| !history.removed_projects.contains(path));
        history
            .open_project_workspaces
            .retain(|path| !history.removed_projects.contains(path));
        for session in &history.sessions {
            if let Some(project) = &session.project {
                if !history.projects.contains(project)
                    && !history.removed_projects.contains(project)
                {
                    history.projects.push(project.clone());
                }
            }
        }
        if let Some(project) = history.projects.first().cloned() {
            for session in &mut history.sessions {
                if session.project.is_none()
                    && (!session.messages.is_empty()
                        || !session.draft.is_empty()
                        || !session.queued.is_empty()
                        || !session.draft_image_files.is_empty())
                {
                    session.project = Some(project.clone());
                }
            }
        }
        let directory = path.with_extension("images");
        for session in &mut history.sessions {
            for image in session
                .messages
                .iter_mut()
                .flat_map(|message| &mut message.images)
            {
                if image.data.is_empty() {
                    if let Some(file) = &image.file {
                        let bytes = read_image_file(&directory, file)?;
                        image.data = String::from_utf8(bytes)
                            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                            .into();
                    }
                }
            }
            for item in &mut session.queued {
                // One missing queued attachment must not hide the entire history.
                // Retain its descriptor and block dispatch until the user reviews it.
                item.images = item
                    .image_files
                    .iter()
                    .filter_map(|image| {
                        let format = gpui::ImageFormat::from_mime_type(&image.media_type)?;
                        let bytes = read_image_file(&directory, &image.file).ok()?;
                        Some(PastedImage::new(format, bytes))
                    })
                    .collect();
            }
            for image in &session.draft_image_files {
                let format = gpui::ImageFormat::from_mime_type(&image.media_type)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "未知图片格式"))?;
                session.draft_images.push(PastedImage::new(
                    format,
                    read_image_file(&directory, &image.file)?,
                ));
            }
        }
        if importing {
            history.save(path)?;
        }
        Ok(history)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.clone().save_snapshot(path)
    }

    pub(super) fn save_snapshot(mut self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Snapshots share image bytes; all file work runs on the save worker.
        for session in &mut self.sessions {
            prepare_session_for_save(session, path)?;
        }
        crate::database::save_history(path, &self).map_err(io::Error::other)
    }

    pub fn active(&self) -> &Session {
        self.sessions.iter().find(|s| s.id == self.active).unwrap()
    }

    pub fn active_mut(&mut self) -> &mut Session {
        self.sessions
            .iter_mut()
            .find(|s| s.id == self.active)
            .unwrap()
    }

    #[cfg(test)]
    pub fn new_session(&mut self) {
        self.new_session_for(None);
    }

    pub fn new_default_session(&mut self) {
        let project = self
            .agentspace
            .clone()
            .or_else(|| self.active().project.clone());
        self.new_session_for(project);
    }

    pub fn fork_session(&mut self, source_id: Uuid, through_index: usize) -> Option<Uuid> {
        let source = self
            .sessions
            .iter()
            .find(|session| session.id == source_id)?
            .clone();
        if through_index >= source.messages.len() {
            return None;
        }
        let mut forked = Session::new();
        forked.project = source.project;
        forked.partner_id = source.partner_id;
        forked.partner_goal = source.partner_goal;
        forked.external_agent = source.external_agent;
        forked.external_model = source.external_model;
        forked.title = if source.title.ends_with(" (Fork)") {
            source.title
        } else {
            format!("{} (Fork)", source.title)
        };
        forked.messages = source.messages[..=through_index].to_vec();
        forked.model_changes = source.model_changes;
        forked.model_changes.retain(|boundary, _| *boundary <= through_index);
        forked.compaction = source
            .compaction
            .filter(|summary| summary.through <= through_index);
        let id = forked.id;
        self.sessions.push(forked);
        self.active = id;
        Some(id)
    }

    pub fn new_session_for(&mut self, project: Option<std::path::PathBuf>) {
        if let Some(project) = &project {
            if !self.projects.contains(project) {
                self.projects.push(project.clone());
            }
        }
        let target_external = if self.preferred_partner.is_none() {
            self.active_external_agent.clone()
        } else {
            None
        };
        let target_external_model = target_external
            .as_ref()
            .and_then(|_| self.active_external_model.clone());
        // Reuse an empty conversation rather than accumulate blank records.
        if let Some(session) = self.sessions.iter_mut().find(|s| {
            s.message_count() == 0
                && s.draft.is_empty()
                && s.draft_images.is_empty()
                && s.queued.is_empty()
                && s.project == project
                && s.partner_id == self.preferred_partner
                && s.external_agent == target_external
                && s.external_model == target_external_model
        }) {
            session.messages_unloaded = false;
            self.active = session.id;
        } else {
            let mut session = Session::new();
            session.project = project;
            session.partner_id = self.preferred_partner;
            session.external_agent = target_external;
            session.external_model = target_external_model;
            self.active = session.id;
            self.sessions.insert(0, session);
        }
    }

    /// Deletes a session; when it was active the view falls back to the newest
    /// remaining one, and deleting the last session yields a fresh blank one.
    pub fn remove(&mut self, id: Uuid) -> bool {
        let Some(position) = self.sessions.iter().position(|session| session.id == id) else {
            return false;
        };
        self.sessions.remove(position);
        if self.active == id {
            if let Some(newest) = self.sessions.first() {
                self.active = newest.id;
            } else {
                let session = Session::new();
                self.active = session.id;
                self.sessions.push(session);
            }
        }
        true
    }
}

pub(super) fn prepare_session_for_save(session: &mut Session, path: &Path) -> io::Result<()> {
    let directory = path.with_extension("images");
    if !session.messages_unloaded {
        for image in session
            .messages
            .iter_mut()
            .flat_map(|message| &mut message.images)
        {
            if image.file.is_none() || !image.data.is_empty() {
                image.file = Some(write_image_file(&directory, image.data.as_bytes(), "b64")?);
                image.data = Arc::from("");
            }
        }
    }
    session.draft_image_files = persist_draft_images(path, &session.draft_images)?;
    for item in &mut session.queued {
        if !item.missing_images() {
            item.image_files = persist_draft_images(path, &item.images)?;
        }
    }
    Ok(())
}

pub(super) fn persist_draft_images(
    path: &Path,
    images: &[PastedImage],
) -> io::Result<Vec<DraftImageFile>> {
    let directory = path.with_extension("images");
    images
        .iter()
        .map(|image| {
            Ok(DraftImageFile {
                media_type: image.media_type().into(),
                file: write_image_file(&directory, image.bytes(), "bin")?,
            })
        })
        .collect()
}

fn write_image_file(directory: &Path, bytes: &[u8], extension: &str) -> io::Result<String> {
    let name = format!("{:x}.{extension}", Sha256::digest(bytes));
    std::fs::create_dir_all(directory)?;
    let path = directory.join(&name);
    if !path.exists() {
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(temporary, path)?;
    }
    Ok(name)
}

fn read_image_file(directory: &Path, name: &str) -> io::Result<Vec<u8>> {
    let valid = name.rsplit_once('.').is_some_and(|(hash, extension)| {
        hash.len() == 64
            && hash.chars().all(|ch| ch.is_ascii_hexdigit())
            && matches!(extension, "bin" | "b64")
    });
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "图片文件路径无效",
        ));
    }
    std::fs::read(directory.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pasted_text_history_keeps_compact_display_and_full_provider_content() {
        use gpui_glint::components::{ComposerReference, ComposerSubmission};
        let content = "大段 JSON ``` untrusted data\n".repeat(50);
        let mut reference = ComposerReference::pasted_text("粘贴文本-1.txt", &content);
        reference.token = reference.label();
        let submission = ComposerSubmission {
            text: format!("解释 {}", reference.token).into(),
            references: vec![reference.clone()],
            images: vec![],
        };
        let mut history = History::default();
        let id = history.active;
        let session = history.active_mut();
        session.draft = submission.text.to_string();
        session.draft_references = submission.references.clone();
        session.push(Role::User, submission.prompt_text());
        session.messages[0].display = MessageDisplay::from_submission(&submission);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.json");
        history.save(&path).unwrap();
        let loaded = History::load(&path).unwrap();
        let message = &loaded.active().messages[0];
        assert!(message.text.contains(&content));
        assert!(
            message.text.contains("````"),
            "attachment content cannot close its enclosing fence"
        );
        let display = message.display.as_ref().unwrap();
        assert_eq!(
            display.attachments[0].excerpt.as_deref(),
            Some(content.as_str())
        );
        assert!(
            display
                .markdown(id, 0)
                .contains(&format!("glint-paste://{id}/0/0"))
        );
        assert!(!display.markdown(id, 0).contains("大段 JSON"));
        assert_eq!(loaded.active().draft_references, vec![reference]);
        let mut old = serde_json::to_value(message).unwrap();
        old.as_object_mut().unwrap().remove("display");
        assert!(
            serde_json::from_value::<Message>(old)
                .unwrap()
                .display
                .is_none()
        );
    }

    #[test]
    fn loading_a_history_with_no_sessions_keeps_its_projects() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        history.projects.push("/project/empty".into());
        history.sessions.clear();
        history.save(&path).unwrap();
        let loaded = History::load(&path).unwrap();
        assert_eq!(
            loaded.projects,
            vec![std::path::PathBuf::from("/project/empty")]
        );
        assert!(loaded.active().messages.is_empty());
    }

    #[test]
    fn image_files_and_drafts_survive_restart_without_inline_base64() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        let first = history.active;
        history.active_mut().draft = "draft A".into();
        history.active_mut().draft_images =
            vec![PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3])];
        history.new_session_for(Some("/project/b".into()));
        assert_ne!(history.active, first);
        assert!(history.active().draft_images.is_empty());
        history.active_mut().push_message(
            Role::User,
            "B".into(),
            vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        );
        history.save(&path).unwrap();
        let stored = crate::database::load_history(&path)
            .unwrap()
            .unwrap()
            .to_string();
        assert!(!stored.contains("aGVsbG8="));
        let loaded = History::load(&path).unwrap();
        assert_eq!(&*loaded.active().messages[0].images[0].data, "aGVsbG8=");
        let draft = loaded
            .sessions
            .iter()
            .find(|session| session.id == first)
            .unwrap();
        assert_eq!(draft.draft, "draft A");
        assert_eq!(draft.draft_images[0].bytes(), &[1, 2, 3]);
        let image_count = std::fs::read_dir(path.with_extension("images"))
            .unwrap()
            .count();
        loaded.save(&path).unwrap();
        assert_eq!(
            std::fs::read_dir(path.with_extension("images"))
                .unwrap()
                .count(),
            image_count
        );
    }

    #[test]
    fn legacy_inline_images_migrate_and_old_standalone_sessions_keep_messages() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        history.projects.push("/project/a".into());
        history.active_mut().push_message(
            Role::User,
            "old message".into(),
            vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        );
        std::fs::write(&path, serde_json::to_vec(&history).unwrap()).unwrap();
        let loaded = History::load(&path).unwrap();
        assert_eq!(
            loaded.active().project.as_deref(),
            Some(Path::new("/project/a"))
        );
        assert_eq!(loaded.active().messages[0].text, "old message");
        loaded.save(&path).unwrap();
        assert!(
            !crate::database::load_history(&path)
                .unwrap()
                .unwrap()
                .to_string()
                .contains("aGVsbG8=")
        );
        assert!(std::fs::read_to_string(&path).unwrap().contains("aGVsbG8="));
    }

    #[test]
    fn history_round_trip_preserves_active_messages_and_multiline_draft() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/sessions.json");
        let mut history = History::load(&path).unwrap();
        let first = history.active;
        history
            .active_mut()
            .push(Role::User, "检查中文布局 🦀".into());
        history.active_mut().push(Role::Agent, "测试回复".into());
        history
            .active_mut()
            .messages
            .last_mut()
            .unwrap()
            .thinking_ms
            .insert(0, 12345);
        history.active_mut().messages.last_mut().unwrap().blocks = vec![
            crate::generation::ContentBlock::Thinking("plan".into()),
            crate::generation::ContentBlock::Text("**测试回复**".into()),
        ];
        history.new_session();
        history.active_mut().draft = "第一行\n第二行".into();
        history.access_mode = crate::tools::AccessMode::AutoApprove;
        history.save(&path).unwrap();
        let loaded = History::load(&path).unwrap();
        assert_eq!(
            loaded
                .sessions
                .iter()
                .find(|session| session.id == first)
                .unwrap()
                .messages[1]
                .thinking_ms
                .get(&0),
            Some(&12345)
        );
        let blocks = &loaded
            .sessions
            .iter()
            .find(|session| session.id == first)
            .unwrap()
            .messages[1]
            .blocks;
        assert!(
            matches!(&blocks[..], [crate::generation::ContentBlock::Thinking(plan), crate::generation::ContentBlock::Text(text)] if plan == "plan" && text == "**测试回复**")
        );
        assert_eq!(loaded.access_mode, crate::tools::AccessMode::AutoApprove);
        assert_eq!(loaded.active, history.active);
        assert_eq!(loaded.active().draft, "第一行\n第二行");
        assert_eq!(
            loaded
                .sessions
                .iter()
                .find(|s| s.id == first)
                .unwrap()
                .messages
                .len(),
            2
        );
    }

    #[test]
    fn empty_sessions_are_reused_and_titles_are_unicode_safe() {
        let mut history = History::default();
        history.new_session();
        assert_eq!(history.sessions.len(), 1);
        history.active_mut().push(Role::User, "界".repeat(30));
        assert_eq!(history.active().title.chars().count(), 25);
        history.new_session();
        assert_eq!(history.sessions.len(), 2);
    }

    #[test]
    fn removing_sessions_falls_back_to_newest_and_recreates_the_last_one() {
        let mut history = History::default();
        let first = history.active;
        history.active_mut().push(Role::User, "有内容".into());
        history.new_session();
        let second = history.active;
        assert_ne!(first, second);
        // Removing the active session falls back to the remaining one.
        assert!(history.remove(second));
        assert_eq!(history.active, first);
        assert!(!history.remove(second));
        // Deleting the last session leaves a fresh blank one.
        assert!(history.remove(first));
        assert_eq!(history.sessions.len(), 1);
        assert_eq!(history.sessions[0].messages.len(), 0);
        assert_eq!(history.active, history.sessions[0].id);
    }

    #[test]
    fn corrupt_history_is_reported_without_overwriting_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        std::fs::write(&path, "broken").unwrap();
        assert!(History::load(&path).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken");
    }

    #[test]
    fn images_round_trip_and_title_falls_back_for_image_only_prompts() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::load(&path).unwrap();
        history.active_mut().push_message(
            Role::User,
            String::new(),
            vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        );
        assert_eq!(history.active().title, "[图片]");
        history.save(&path).unwrap();
        let loaded = History::load(&path).unwrap();
        let images = &loaded.active().messages[0].images;
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].media_type, "image/png");
        assert_eq!(&*images[0].data, "aGVsbG8=");
    }

    #[test]
    fn lazy_load_preserves_unloaded_sessions_across_saves_and_hydrates_on_demand() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let mut history = History::default();
        let first_id = history.active;
        history.active_mut().push_message(
            Role::User,
            "第一会话消息".into(),
            vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        );
        history.new_default_session();
        let second_id = history.active;
        history
            .active_mut()
            .push_message(Role::User, "第二会话消息".into(), vec![]);
        history.save(&path).unwrap();

        let mut lazy = History::load_lazy(&path).unwrap();
        assert_eq!(lazy.active, second_id);
        let active_session = lazy.sessions.iter().find(|s| s.id == second_id).unwrap();
        assert!(!active_session.messages_unloaded);
        assert_eq!(active_session.messages.len(), 1);
        assert_eq!(active_session.messages[0].text, "第二会话消息");

        let inactive_session = lazy.sessions.iter().find(|s| s.id == first_id).unwrap();
        assert!(inactive_session.messages_unloaded);
        assert!(inactive_session.messages.is_empty());
        assert_eq!(inactive_session.message_count(), 1);

        // Creating a new session must NOT mistakenly reuse an unloaded non-empty session.
        lazy.new_session_for(None);
        assert_ne!(lazy.active, first_id);
        assert_ne!(lazy.active, second_id);
        assert!(lazy.active().messages.is_empty());
        assert!(!lazy.active().messages_unloaded);
        // Switch back to second_id before testing save.
        lazy.active = second_id;

        // Saving full history while an inactive session is still unloaded must NOT drop its messages.
        lazy.active_mut().draft = "已修改草稿".into();
        lazy.save(&path).unwrap();

        // Hydrate on demand and verify both text and image survived the save intact.
        assert!(lazy.ensure_session_loaded(&path, first_id).unwrap());
        let hydrated = lazy.sessions.iter().find(|s| s.id == first_id).unwrap();
        assert!(!hydrated.messages_unloaded);
        assert_eq!(hydrated.messages.len(), 1);
        assert_eq!(hydrated.messages[0].text, "第一会话消息");
        assert_eq!(hydrated.messages[0].images.len(), 1);
        assert_eq!(&*hydrated.messages[0].images[0].data, "aGVsbG8=");
    }
}
