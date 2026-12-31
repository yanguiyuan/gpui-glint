mod ask_question;
mod background_tasks_ui;
mod history_rows;
pub mod host_tools;
mod hosting;
pub mod items_ui;
pub mod tool_windows_ui;
pub use items_ui as items;
mod shortcuts;
pub use hosting::{Page, PreloadedAgent, WpsCredentialSource, peek_active_theme, preload_workspace};
pub use language_tools::PluginLanguageTool;
pub use provider_ui::{AgentSettingsContributor, settings_ids};
pub use workflow::{
    WorkflowLlmFn, WorkflowReviewHandler, WorkflowReviewInput, set_workflow_review_handler,
};

mod agentspace;
mod app_icon;
mod app_tools_ui;
pub(crate) use glint_ide::{
    atomic_file, child_process, git_changes_ui, git_project, go_definition,
    merge_conflicts, project_changes, ssh_project, user_path, workspace_diff,
    workspace_tree,
};
mod channels;
mod chatgpt;
mod code_fonts;
mod code_fonts_ui;
mod language_tools;
mod code_mode;
mod command_output;
mod command_runner;
mod commit_message;
mod api_tool_ui;
mod db_tool_ui;
mod schedule_memory_tool_ui;
mod session_tool_ui;
mod skill_tool_ui;
mod tool_ui_shared;
mod executable;
mod external_agent;
mod external_agent_ui;
mod panel_repositories;
mod vault_environment;
pub use code_mode::worker_main as run_code_mode_worker;
mod commands;
mod compaction;
mod context_usage;
mod database;
mod discovery;
mod edit_journal;
mod edits;
mod edits_ui;
mod file_preview;
mod generation;
mod git_ui;
mod images;
mod mcp;
mod mcp_ui;
mod memory;
mod memory_recall;
mod memory_ui;
mod message_retry;
mod model;
mod outline;
mod partner_chat;
mod partner_model;
mod partner_transfer;
mod partner_ui;
mod partners;
mod project_actions;
mod project_context;
mod project_files;
mod project_grouping;
mod project_search;
mod project_ui;
mod projects_page;
mod provider;
mod provider_catalog;
mod provider_file;
mod provider_ui;
mod queue_ui;
mod quick_replies;
mod schedule_ui;
mod schedules;
mod scroll_follow;
mod agent_lsp;
mod session_changes;
mod session_history;
mod session_trajectory;
mod side_chat;
mod system_metrics;
mod skills;
mod skills_ui;
mod ssh_ui;
mod steering_ui;
mod storage;
mod subagent;
mod subagent_ui;
mod system_feed;
mod terminal_ui;
mod titles;
mod todo;
mod tool_registry;
mod tools;
mod web_search;
mod web_search_tool_ui;
mod trajectory;
mod undo;
mod workflow;
mod composer_chips;
mod conversation_view;
mod session_dispatch;
mod workflow_ui;
mod workspace_chrome;
use composer_chips::*;
#[cfg(test)]
use conversation_view::new_session_layout;

use gpui::{
    AnimationExt, App, AppContext, Bounds, Context, Entity, Focusable, FontWeight, Image,
    ImageFormat, KeyBinding, ObjectFit, ScrollHandle, SharedString, Subscription, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, img, point, prelude::*, px, rgb,
    size,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, Composer, ComposerChip,
        ComposerContextEntry, ComposerContextSection, ComposerEvent, ComposerSubmission,
        GlintAssets, GroupList, GroupListEvent, Icon, IconButton, Popover, SearchInput,
        SegmentOption, SegmentedControl, ShimmerText, TextEntry, Tooltip, bind_composer_keys,
        bind_prompt_editor_keys, bind_text_entry_keys, island_corners, window_drag_region,
    },
    theme::ThemePreset,
};
use model::{History, Role};
use std::path::PathBuf;
use uuid::Uuid;

gpui::actions!(agent_workspace, [NewSession, SearchSessions, OpenSettings]);

#[derive(Default)]
struct SessionRun {
    preparing_queue: Option<(u64, ComposerSubmission)>,
    steering_sender: Option<(Uuid, async_channel::Sender<provider::Steering>)>,
    todo_live: todo::Store,
    running_schedule: Option<Uuid>,
    tool_listener: Option<Task<()>>,
    checkpoint: Option<(bool, Task<()>)>,
    checkpoint_start: usize,
    tool_activity: Vec<tools::ToolRecord>,
    transcript: Vec<generation::ContentBlock>,
    segment_start: usize,
    segment_tool_start: usize,
    steering_waiting: bool,
    steering_message: Option<usize>,
    steering_anchor: Option<usize>,
    thinking_timings: generation::ThinkingTimings,
    approval: Option<app_tools_ui::Approval>,
    questions: Vec<app_tools_ui::Question>,
    pending: Option<(Uuid, Task<()>)>,
    preparing: Option<(Uuid, Task<()>)>,
    compacting: bool,
    retry_status: Option<String>,
    subagents: subagent::Registry,
}

impl SessionRun {
    fn waiting_for_answer(&self) -> bool {
        self.questions
            .iter()
            .any(|q| !q.request.respond.is_closed())
    }

    fn waiting_for_approval(&self) -> bool {
        self.approval.as_ref().is_some_and(|a| !a.respond.is_closed())
    }

    // User input always takes precedence over the last streamed action.
    fn pending_status(&self) -> Option<String> {
        if self.steering_waiting {
            self.live_process_pending_status()
                .or_else(|| Some("等待应用补充要求…".into()))
        } else {
            self.live_process_pending_status()
        }
    }

    pub(crate) fn live_process_pending_status(&self) -> Option<String> {
        if self.waiting_for_approval() {
            Some("等待你批准工具调用".into())
        } else if self.waiting_for_answer() {
            Some("等待你的回答".into())
        } else if self.compacting {
            Some("正在压缩上下文…".into())
        } else if self.preparing.is_some() {
            Some("正在准备请求…".into())
        } else {
            self.retry_status.clone()
        }
    }

    fn activity_label(&self) -> String {
        if let Some(status) = self.pending_status() {
            return status;
        }
        let blocks = self.visible_transcript();
        if blocks.is_empty() {
            if let Ok(traces) = self.subagents.lock() {
                if traces
                    .iter()
                    .any(|t| t.status == subagent::Status::WaitingApproval)
                {
                    return "子代理正在等待批准…".into();
                }
                if traces.iter().any(|t| t.status.active()) {
                    return "子代理正在执行任务…".into();
                }
            }
            return "正在等待模型回复…".into();
        }
        app_tools_ui::latest_working_action_label(blocks, self.visible_tools())
    }

    fn busy(&self) -> bool {
        self.pending.is_some() || self.preparing.is_some()
    }
}

pub use project_files::ProjectEditorAction;
pub type EditorActionHandler =
    std::rc::Rc<dyn Fn(project_files::ProjectEditorAction, &mut gpui::App)>;
pub type OpenReviewHandler =
    std::rc::Rc<dyn Fn(Option<std::path::PathBuf>, &mut gpui::Window, &mut gpui::App)>;
pub type ReviewStatusProvider =
    std::rc::Rc<dyn Fn(Option<&std::path::Path>, &gpui::App) -> (bool, usize)>;
pub type ProjectChangedHandler = std::rc::Rc<dyn Fn(std::path::PathBuf, &mut gpui::App)>;
pub type OpenSettingsHandler = std::rc::Rc<dyn Fn(Option<String>, &mut gpui::App)>;

pub struct AgentWorkspace {
    runs: std::collections::HashMap<Uuid, SessionRun>,
    idle_run: SessionRun,
    side_chats: std::collections::HashMap<Uuid, side_chat::State>,
    side_mode: bool,
    trajectory: trajectory::State,
    git_ui: git_ui::State,
    commands: commands::State,
    layout: ConversationLayoutState,
    panel_repositories: panel_repositories::State,
    file_preview: file_preview::State,
    git_commit: Entity<git_changes_ui::GitCommitState>,
    project_files: Entity<project_files::ProjectFiles>,
    editor_context_actions: Vec<gpui_glint::components::EditorContextAction>,
    on_editor_action: Option<EditorActionHandler>,
    on_open_review: Option<OpenReviewHandler>,
    on_project_changed: Option<ProjectChangedHandler>,
    on_open_settings: Option<OpenSettingsHandler>,
    pub(crate) host_settings_active: bool,
    bottom_review_open: bool,
    bottom_review_view: Option<gpui::AnyView>,
    review_status_provider: Option<ReviewStatusProvider>,
    project_workspaces: Vec<projects_page::ProjectWorkspaceTab>,
    project_workspace_seq: u64,
    project_tabs_ui: projects_page::ProjectTabsUiState,
    terminal_ui: terminal_ui::State,
    background_tasks: background_tasks_ui::BackgroundTasksHost,
    project_actions: project_actions::State,
    ssh_dialog: Entity<ssh_ui::SshDialog>,
    channels: channels::ui::State,
    page: crate::Page,
    host_tools: Option<std::sync::Arc<dyn host_tools::HostTools>>,
    focus: gpui::FocusHandle,
    host_shell: Option<gpui_glint::components::ShellRenderer>,
    pub(crate) host_split_pane: bool,
    edits_ui: edits_ui::State,
    code_fonts: code_fonts_ui::State,
    language_tools: language_tools::State,
    queued_requests: std::collections::HashMap<u64, (Uuid, provider::Config)>,
    group_list: Entity<GroupList>,
    session_context_menu: Option<project_ui::SessionContextMenu>,
    schedule: schedule_ui::ScheduleHost,
    workflow_ui: Entity<workflow_ui::WorkflowView>,

    vault: glint_platform::vault::VaultHandle,
    host_owns_vault: bool,
    subagent_ui: subagent_ui::State,
    markdown_views:
        std::cell::RefCell<std::collections::HashMap<String, app_tools_ui::MarkdownView>>,
    image_views: std::cell::RefCell<images::PreviewCache>,
    image_loading: std::cell::RefCell<std::collections::HashSet<String>>,
    image_failed: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Full-window view of a message image opened from its thumbnail.
    image_preview: Entity<gpui_glint::components::ImageLightbox>,
    process_panels:
        std::cell::RefCell<std::collections::HashMap<String, app_tools_ui::ProcessPanel>>,
    tool_panels: std::cell::RefCell<std::collections::HashMap<String, app_tools_ui::ToolPanel>>,
    outline_cache: std::cell::RefCell<Option<((Uuid, usize, u64), usize, ThemePreset)>>,
    access: std::sync::Arc<std::sync::Mutex<tools::AccessMode>>,
    catalog: provider_catalog::ProviderCatalog,
    provider_file_state: provider_file::State,
    provider_file_task: Option<Task<()>>,
    history: History,
    provider: provider::Config,
    thinking: provider::Thinking,
    provider_settings: provider_ui::Settings,
    provider_error: Option<String>,

    path: PathBuf,
    storage_error: Option<String>,
    // Do not overwrite a file that failed to load.
    storage_readable: bool,
    composer: Entity<Composer>,
    message_edit: Option<message_retry::Edit>,
    confirm_rollback: Option<(Uuid, usize)>,
    search: Entity<TextEntry>,
    project_picker_search: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
    workspace_picker: Option<project_ui::WorkspacePicker>,
    browser_project: Option<PathBuf>,
    browser_repositories: projects_page::Repositories,
    project_grouping: project_grouping::State,
    outline: Entity<outline::ConversationOutline>,
    titles: Entity<titles::TitleGenerator>,
    quick_reply_jobs: std::collections::HashMap<Uuid, Task<()>>,
    save: storage::SaveState,
    context_models: Option<Task<()>>,
    partners_ui: partner_ui::PartnerHost,
    memory_runtime: MemoryRuntime,
    memory_ui: Entity<memory_ui::MemoryView>,
    skills_ui: Entity<skills_ui::SkillsView>,
    mcp_ui: Entity<mcp_ui::McpView>,
    external_agent_ui: Entity<external_agent_ui::ExternalAgentView>,
    project_context: project_context::State,
    system_metrics: system_metrics::State,
}

struct ConversationLayoutState {
    right_sidebar_width: f32,
    right_sidebar_resize: Option<(gpui::Pixels, f32)>,
    scroll: ScrollHandle,
    sessions_scroll: ScrollHandle,
    message_layout: MessageLayout,
    conversation_layouts: Vec<(Uuid, ScrollHandle, MessageLayout)>,
    show_sessions: bool,
    show_auxiliary_sidebar: bool,
    project_agent_open: bool,
}

struct MemoryRuntime {
    repository: memory::Repository,
    recall_runner: Entity<memory_recall::RecallRunner>,
    task: Option<Task<()>>,
    last_probe: Option<std::time::Instant>,
}

/// Measured rows keep their exact height while distant history is unmounted.
#[derive(Default)]
struct MessageLayout {
    context: Option<(Uuid, ThemePreset, usize)>,
    width: gpui::Pixels,
    measure_passes: u8,
    /// Conversation that should open at its newest message and keep following
    /// until the reader scrolls it away.
    pin: Option<PinnedEnd>,
}

fn estimated_message_height(message: &model::Message) -> f32 {
    let mut height = 56.0;
    if !message.tools.is_empty() || message.blocks.len() > 1 {
        height += 44.0;
    }
    if !message.images.is_empty() {
        height += 84.0;
    }
    let text_len = message.text.len();
    let newlines = message.text.bytes().filter(|&b| b == b'\n').count();
    let wrapped_lines = (text_len / 72).max(1) + newlines;
    height += (wrapped_lines as f32 * 21.0).min(900.0);
    height.clamp(68.0, 1100.0)
}

/// Landing on the newest message only works once the rows measured, so the pin
/// records the geometry it scrolled to: a changed extent means the layout
/// reflowed and should be followed, while an unchanged extent with the offset
/// somewhere else means the reader scrolled away.
#[derive(Clone, Copy)]
struct PinnedEnd {
    session: Uuid,
    /// Offset this view asked for; the scroll container applies it a frame
    /// later, so it cannot be read back in the same pass.
    target: gpui::Pixels,
    /// Extent the target was computed from.
    extent: gpui::Pixels,
    /// Passes still allowed for the engine to land on the target before an
    /// offset elsewhere is treated as the reader's own scroll.
    settle: u8,
}

impl PinnedEnd {
    fn new(session: Uuid) -> Self {
        Self {
            session,
            target: px(0.),
            extent: px(0.),
            settle: 0,
        }
    }
}

impl AgentWorkspace {
    pub fn set_editor_context_actions(
        &mut self,
        actions: Vec<gpui_glint::components::EditorContextAction>,
        cx: &mut Context<Self>,
    ) {
        if self.editor_context_actions == actions {
            return;
        }
        self.editor_context_actions = actions.clone();
        self.file_preview.view.update(cx, |view, cx| {
            view.set_extra_context_actions(actions.clone(), cx);
        });
        self.for_each_project_files(
            |files, cx| {
                files.update(cx, |files, cx| {
                    files.set_extra_context_actions(actions.clone(), cx);
                });
            },
            cx,
        );
        cx.notify();
    }

    pub fn set_editor_action_handler(&mut self, handler: EditorActionHandler) {
        self.on_editor_action = Some(handler);
    }

    pub fn set_open_review_handler(&mut self, handler: OpenReviewHandler) {
        self.on_open_review = Some(handler);
    }

    pub fn set_project_changed_handler(&mut self, handler: ProjectChangedHandler) {
        self.on_project_changed = Some(handler);
    }

    pub fn set_open_settings_handler(&mut self, handler: OpenSettingsHandler) {
        self.on_open_settings = Some(handler);
    }

    pub fn provider_ids(&self) -> Vec<Uuid> {
        self.catalog.providers.iter().map(|p| p.id).collect()
    }

    pub fn set_bottom_review_panel(
        &mut self,
        view: gpui::AnyView,
        status_provider: ReviewStatusProvider,
    ) {
        self.bottom_review_view = Some(view);
        self.review_status_provider = Some(status_provider);
    }

    pub fn is_bottom_review_open(&self) -> bool {
        self.bottom_review_open
    }

    pub fn set_bottom_review_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            self.hide_bottom_terminal_immediately();
            self.project_files
                .update(cx, |files, cx| files.close_git_log_bottom(cx));
        }
        self.bottom_review_open = open;
        cx.notify();
    }

    pub fn set_project_review_markers(
        &mut self,
        repo_root: std::path::PathBuf,
        markers: Vec<glint_ide::workspace::DiffReviewMarker>,
        cx: &mut Context<Self>,
    ) {
        self.for_each_project_files(
            |files, cx| {
                if files.read(cx).root() == Some(repo_root.as_path()) {
                    files.update(cx, |f, cx| f.set_review_markers(markers.clone(), cx));
                }
            },
            cx,
        );
    }

    pub fn active_browser_project_root(&self, cx: &gpui::App) -> Option<std::path::PathBuf> {
        self.project_files
            .read(cx)
            .root()
            .map(std::path::PathBuf::from)
            .or_else(|| self.browser_project.clone())
            .or_else(|| self.active_project_path())
    }

    pub(crate) fn dispatch_editor_action(
        &self,
        action: project_files::ProjectEditorAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(handler) = self.on_editor_action.clone() {
            cx.defer(move |cx| handler(action, cx));
        }
    }

    pub(crate) fn apply_diff_style(&mut self, cx: &mut Context<Self>) {
        let style = self.history.diff_style;
        self.for_each_project_files(|files, cx| {
            files.update(cx, |files, cx| files.set_diff_style(style, cx));
        }, cx);
        if let Some(card) = self.git_ui.diff.as_ref().and_then(|d| d.card.as_ref()) {
            card.update(cx, |card, cx| card.set_diff_style(style, cx));
        }
        let views: Vec<_> = self
            .edits_ui
            .file_views
            .borrow()
            .values()
            .cloned()
            .collect();
        for view in views {
            view.update(cx, |view, cx| view.set_diff_style(style, cx));
        }
        cx.notify();
    }

    pub(crate) fn apply_toc_style(&mut self, cx: &mut Context<Self>) {
        let style = self.history.toc_style;
        self.for_each_project_files(|files, cx| {
            files.update(cx, |files, cx| files.set_toc_style(style, cx));
        }, cx);
        self.file_preview
            .view
            .update(cx, |view, cx| view.set_toc_style(style, cx));
        cx.notify();
    }

    pub(crate) fn apply_content_width(&mut self, cx: &mut Context<Self>) {
        let width = self.history.content_width;
        self.for_each_project_files(|files, cx| {
            files.update(cx, |files, cx| files.set_md_content_width(width, cx));
        }, cx);
        self.file_preview
            .view
            .update(cx, |view, cx| view.set_content_width(width, cx));
        cx.notify();
    }

    pub(crate) fn apply_workbench_settings(&mut self, cx: &mut Context<Self>) {
        let settings = self.history.workbench_settings.clone();
        cx.set_global(settings.editor);
        cx.set_global(settings.clone());
        let features = settings.features;
        self.for_each_project_files(
            |files, cx| {
                files.update(cx, |files, cx| files.apply_feature_toggles(&features, cx));
            },
            cx,
        );
        self.sync_system_metrics(cx);
        self.save(cx);
        cx.notify();
    }

    fn new(cx: &mut Context<Self>) -> Self {
        Self::with_path(history_path(), cx)
    }

    fn with_path(path: PathBuf, cx: &mut Context<Self>) -> Self {
        Self::with_path_vault(path, None, cx)
    }

    fn with_path_vault(
        path: PathBuf,
        vault: Option<glint_platform::vault::VaultHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_preloaded_vault(hosting::PreloadedAgent::load(path), vault, cx)
    }

    fn with_preloaded_vault(
        preloaded: hosting::PreloadedAgent,
        vault: Option<glint_platform::vault::VaultHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let hosting::PreloadedAgent {
            path,
            history,
            storage_error,
            storage_readable,
            discovered,
            catalog,
            provider_file_state,
            provider_error,
            external_agents,
        } = preloaded;
        let provider = catalog.current();
        let editing = catalog
            .providers
            .iter()
            .find(|profile| Some(profile.id) == catalog.active)
            .or(catalog.providers.first());
        let mut provider_settings = provider_ui::Settings::new(editing, discovered, cx);
        web_search_tool_ui::install_web_link_icon_resolver();
        let ws_config = web_search::Config::load(&path).unwrap_or_default();
        provider_settings
            .web_search_base_url
            .update(cx, |entry, cx| entry.set_value(ws_config.base_url, cx));
        provider_settings.sync_terminal_ai_select(&catalog, cx);
        provider_settings.message = provider_error.clone();
        provider_settings
            .compaction_threshold
            .update(cx, |entry, cx| {
                entry.set_value(
                    history.compaction_settings.threshold_percent.to_string(),
                    cx,
                );
            });
        provider_settings
            .max_calls_per_turn
            .update(cx, |entry, cx| {
                entry.set_value(history.tool_budget.max_calls_per_turn.to_string(), cx);
            });
        provider_settings
            .max_rounds_per_turn
            .update(cx, |entry, cx| {
                entry.set_value(history.tool_budget.max_rounds_per_turn.to_string(), cx);
            });
        let commit_prompt = history.commit_message.prompt().to_owned();
        provider_settings
            .commit_prompt
            .update(cx, |editor, cx| editor.set_value(commit_prompt, cx));
        let theme = history.theme_preferences.active_theme();
        gpui_glint::theme::set_active_theme(cx, theme);
        let memory = memory::Repository::new(path.clone());
        let initial_memory_project = history.active().project.clone();
        let memory_ui = cx.new(|cx| {
            memory_ui::MemoryView::new(memory.clone(), initial_memory_project, cx)
        });
        let group_list = cx.new(|_| GroupList::new(project_ui::session_groups(&history, "", None)));
        let schedule = schedule_ui::ScheduleHost::new(&path, cx);
        let workflow_ui = cx.new(|cx| workflow_ui::WorkflowView::new(&path, cx));
        let draft = history.active().draft.clone();
        let initial_external = history
            .active()
            .partner_id
            .is_none()
            .then(|| history.active().external_agent.clone())
            .flatten();
        let initial_external_model = initial_external
            .as_ref()
            .and_then(|_| history.active().external_model.clone());
        let initial_disabled = !initial_external
            .as_deref()
            .is_some_and(|id| external_agents.get_enabled(id).is_some())
            && !provider.enabled;
        let access = std::sync::Arc::new(std::sync::Mutex::new(history.access_mode));
        let composer = cx.new(|cx| {
            Composer::new("描述任务，或继续追问…", cx)
                .clear_on_submit(false)
                .stop_on_busy(true)
                .managed_queue(true)
                .side_question(true)
                .chip(ComposerChip::new("attach").icon(Icon::Plus))
                .context_panel(
                    "attach",
                    "添加上下文",
                    [ComposerContextSection::untitled([
                        ComposerContextEntry::new("file", "文件")
                            .icon(Icon::Text)
                            .description("选择文件作为上下文")
                            .insert_mention(false),
                        ComposerContextEntry::new("directory", "目录")
                            .icon(Icon::Folder)
                            .description("选择目录作为上下文")
                            .insert_mention(false),
                    ])],
                )
                .context_on_at(true)
                .context_hints([("@", "添加文件、目录、会话或技能")])
                .chip(
                    ComposerChip::new("access")
                        .icon(Icon::Shield)
                        .option("ask", "请求批准")
                        .option("auto", "自动批准")
                        .option("full", "完全访问权限")
                        .default_selected(history.access_mode.value())
                        .chevron(),
                )
                .chip(side_chat::side_mode_chip(false))
                .menu_chip(model_chip(
                    &catalog,
                    &external_agents,
                    initial_external.as_deref(),
                    initial_external_model.as_deref(),
                ))
                .menu_chip(thinking_chip())
                .disabled(initial_disabled)
        });
        composer.update(cx, |editor, cx| editor.set_value(draft, cx));
        let search = cx.new(|cx| TextEntry::new(cx, "搜索会话…", ""));
        let project_picker_search = cx.new(|cx| TextEntry::new(cx, "搜索项目…", ""));
        let outline = cx.new(|_| outline::ConversationOutline::new(theme));
        let titles = cx.new(|_| titles::TitleGenerator::new());
        let recall_runner = cx.new(|_| memory_recall::RecallRunner::default());
        let recall_subscription = cx.subscribe(
            &recall_runner,
            |this, _, event: &memory_recall::Recalled, cx| {
                if let Some(message) = this
                    .history
                    .sessions
                    .iter_mut()
                    .find(|session| session.id == event.session)
                    .and_then(|session| session.messages.get_mut(event.message))
                    .filter(|message| message.role == Role::User)
                {
                    message.memory_recall =
                        (!event.recall.matches.is_empty()).then(|| event.recall.clone());
                    if this.history.active == event.session {
                        this.memory_ui
                .update(cx, |view, cx| view.set_notice(event.recall.notice.clone(), cx));
                    }
                    this.save(cx);
                    cx.notify();
                }
            },
        );
        let ssh_dialog = cx.new(ssh_ui::SshDialog::new);
        let focus = cx.focus_handle();
        let partners_ui = partner_ui::PartnerHost::new(
            path.clone(),
            schedule.schedules.clone(),
            focus.clone(),
            composer.focus_handle(cx),
            cx,
        );
        let mut subscriptions = vec![
            cx.subscribe(&partners_ui.view, Self::handle_partner_event),
            recall_subscription,
            cx.subscribe(&ssh_dialog, |this, _, event: &ssh_ui::SshEvent, cx| {
                if let ssh_ui::SshEvent::Connected(path) = event {
                    this.choose_project(path.clone(), cx);
                }
                cx.notify();
            }),
            cx.subscribe(&outline, |this, _, event: &outline::Jump, cx| {
                this.layout.message_layout.pin = None;
                this.layout.scroll.scroll_to_top_of_item(event.0);
                cx.notify();
            }),
            cx.subscribe(&titles, |this, _, event: &titles::GeneratedTitle, cx| {
                if let Some(session) = this.history.sessions.iter_mut().find(|session| {
                    session.id == event.session
                        && session.title == event.previous
                        && session.title != event.title
                }) {
                    session.title = event.title.clone();
                    this.save(cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&group_list, |this, _, event: &GroupListEvent, cx| {
                if let GroupListEvent::ItemSelected { item, .. } = event {
                    if let Ok(id) = Uuid::parse_str(item) {
                        this.switch(id, cx);
                    }
                }
                if let GroupListEvent::HeaderAction { group, index } = event {
                    if *index == 1 {
                        if let Some(path) = this
                            .history
                            .projects
                            .iter()
                            .find(|path| format!("project:{}", path.display()) == group.as_ref())
                            .cloned()
                        {
                            this.edit_project_group(path, cx);
                        }
                    }
                    if let Some(key) = group.strip_prefix("partner:") {
                        this.partner_group_action(key, *index, cx);
                    }
                }
                if let GroupListEvent::HeaderMenuAction { group, index } = event {
                    if let Some(path) = this
                        .history
                        .projects
                        .iter()
                        .find(|path| format!("project:{}", path.display()) == group.as_ref())
                        .cloned()
                    {
                        match index {
                            0 => this.edit_project_group(path, cx),
                            1 => {
                                this.project_grouping.editing = None;
                                this.project_grouping.removing = Some(path);
                                cx.notify();
                            }
                            _ => {}
                        }
                    }
                }
                if let GroupListEvent::HeaderAction { group, index: 0 } = event {
                    if let Some(path) = this
                        .history
                        .projects
                        .iter()
                        .find(|path| format!("project:{}", path.display()) == group.as_ref())
                        .cloned()
                    {
                        this.capture_draft(cx);
                        this.history.new_session_for(Some(path));
                        this.restore_draft(cx);
                        this.page = crate::Page::Chat;
                        this.save_session(this.history.active, cx);
                        cx.notify();
                    }
                }
                if let GroupListEvent::ItemAction { item, .. } = event
                    && let Ok(id) = Uuid::parse_str(item)
                {
                    this.delete_session(id, cx);
                }
                if let GroupListEvent::HeaderContextMenu { group, position } = event {
                    this.session_context_menu = Some(project_ui::SessionContextMenu {
                        target: project_ui::SessionContextTarget::Header(group.clone()),
                        position: *position,
                        focus: cx.focus_handle(),
                    });
                    cx.notify();
                }
                if let GroupListEvent::ItemContextMenu { item, position, .. } = event {
                    this.session_context_menu = Some(project_ui::SessionContextMenu {
                        target: project_ui::SessionContextTarget::Item(item.clone()),
                        position: *position,
                        focus: cx.focus_handle(),
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&schedule.view, Self::handle_schedule_event),
            cx.subscribe(
                &composer,
                |this, _, event: &ComposerEvent, cx| match event {
                    ComposerEvent::Changed(value) => {
                        if this.history.active().draft != value.as_ref() {
                            this.history.active_mut().draft = value.to_string();
                            // Only save status transitions need a workspace refresh.
                            let references = this.composer.read(cx).references(cx);
                            if this.history.active().draft_references != references {
                                this.history.active_mut().draft_references = references;
                                this.save_draft_attachments(cx);
                            } else {
                                this.save_draft(cx);
                            }
                        }
                    }
                    ComposerEvent::ReferenceHovered(reference) => {
                        this.load_reference_preview(reference.clone(), cx)
                    }
                    ComposerEvent::AttachmentsChanged => {
                        this.capture_draft(cx);
                        this.save_draft_attachments(cx);
                    }
                    ComposerEvent::AttachmentError(error) => {
                        this.provider_error = Some(error.to_string());
                        cx.notify();
                    }
                    ComposerEvent::Submitted(submission) => this.send(submission.clone(), cx),
                    ComposerEvent::SideQuestion(submission) => {
                        this.ask_side_question(submission.clone(), cx)
                    }
                    ComposerEvent::QueueAdded { id, submission } => {
                        this.remember_queued(*id, submission, cx);
                    }
                    ComposerEvent::QueueEdited { id, submission } => {
                        this.edit_queued(*id, submission, cx);
                    }
                    ComposerEvent::QueueMoved { source, target } => {
                        this.move_queued(*source, *target, cx);
                    }
                    ComposerEvent::QueueSteerRequested { id, submission } => {
                        let target = this.queued_requests.get(id).map(|(session, _)| *session);
                        if target.is_some_and(|session| this.missing_queue_images(session, *id)) {
                            this.provider_error = Some(queue_ui::MISSING_IMAGES.into());
                            cx.notify();
                            return;
                        }
                        let text = submission.prompt_text();
                        // 引导与普通发送共用图片校验/编码；失败时保留队列项并提示原因。
                        let images = match images::prepare(&submission.images) {
                            Ok(images) => images,
                            Err(error) => {
                                this.provider_error = Some(error);
                                cx.notify();
                                return;
                            }
                        };
                        let sent = target
                            .and_then(|id| this.run(id).steering_sender.as_ref())
                            .is_some_and(|(session, sender)| {
                                Some(*session) == target
                                    && sender
                                        .try_send(provider::Steering {
                                            text: text.clone(),
                                            images: images.clone(),
                                        })
                                        .is_ok()
                            });
                        if sent {
                            if let Some(session) = this.forget_queued(*id) {
                                this.begin_steering_turn(session);
                                if let Some(session) = this
                                    .history
                                    .sessions
                                    .iter_mut()
                                    .find(|item| item.id == session)
                                {
                                    session.push_message(Role::User, text.clone(), images);
                                    session.messages.last_mut().unwrap().display =
                                        model::MessageDisplay::from_submission(submission);
                                }
                            }
                            this.composer
                                .update(cx, |composer, cx| composer.remove_queued(*id, cx));
                            this.save(cx);
                        } else {
                            this.provider_error = Some(
                                "引导未发送：只能引导同一会话中仍在执行的任务，消息已保留在队列。"
                                    .into(),
                            );
                            cx.notify();
                        }
                    }
                    ComposerEvent::QueueRemoved(id) => {
                        if let Some(session) = this.forget_queued(*id) {
                            this.save_session(session, cx);
                            cx.notify();
                        }
                    }
                    ComposerEvent::QueueSubmitted { id, submission } => {
                        this.dispatch_queued(*id, submission.clone(), cx);
                    }
                    ComposerEvent::StopRequested => this.stop(cx),
                    ComposerEvent::ContextOpened => {
                        this.reload_skills(cx);
                        this.refresh_project_context(cx);
                    }
                    ComposerEvent::ContextQueryChanged(query) => {
                        this.filter_project_context(query, cx)
                    }
                    ComposerEvent::ContextSelected { id, .. } if id.starts_with("partner:") => {
                        this.select_partner_key(&id[8..], true, cx);
                    }
                    ComposerEvent::ContextSelected { id, .. }
                        if id.as_ref() == "manage-partners" =>
                    {
                        this.open_partners(cx);
                    }
                    ComposerEvent::ContextSelected { id, .. }
                        if id.starts_with("project-path:") =>
                    {
                        this.select_project_context(&id[13..], cx)
                    }
                    ComposerEvent::ContextSelected { id, .. } if id.starts_with("session:") => {
                        this.select_session_context(&id[8..], cx)
                    }
                    ComposerEvent::ContextSelected { id, .. } if id.as_ref() == "manage-skills" => {
                        if let Some(handler) = this.on_open_settings.clone() {
                            cx.defer(move |cx| {
                                handler(Some(provider_ui::settings_ids::SKILLS.to_owned()), cx)
                            });
                        } else {
                            this.page = crate::Page::Settings;
                            this.layout.show_auxiliary_sidebar = true;
                            this.provider_settings.section = provider_ui::Section::Skills;
                            this.reload_skills(cx);
                            cx.notify();
                        }
                    }
                    ComposerEvent::ContextSelected { id, .. } if id.starts_with("skill:") => {
                        this.select_skill_context(&id[6..], cx)
                    }
                    ComposerEvent::ContextSelected { id, .. }
                        if matches!(id.as_ref(), "file" | "directory") =>
                    {
                        this.pick_context(id.as_ref() == "directory", cx);
                    }
                    ComposerEvent::ChipSelected { chip, value } if chip.as_ref() == "partner" => {
                        this.select_partner_key(value, false, cx);
                    }
                    ComposerEvent::ChipSelected { chip, value } if chip.as_ref() == "access" => {
                        let mode = tools::AccessMode::from_value(value);
                        this.history.access_mode = mode;
                        *this.access.lock().unwrap() = mode;
                        if mode != tools::AccessMode::Ask {
                            for run in this.runs.values_mut() {
                                if let Some(approval) = run.approval.take() {
                                    let _ = approval.respond.send(true);
                                }
                            }
                        }
                        this.save_draft(cx);
                        cx.notify();
                    }
                    ComposerEvent::ChipSelected { chip, value } if chip.as_ref() == "model" => {
                        this.choose_model(value, cx)
                    }
                    ComposerEvent::ChipSelected { chip, value } if chip.as_ref() == "thinking" => {
                        this.thinking = provider::Thinking::from_value(value);
                        cx.notify();
                    }
                    ComposerEvent::ChipClicked(chip) if chip.as_ref() == "side_mode" => {
                        this.toggle_side_mode(cx);
                    }
                    ComposerEvent::ChipClicked(chip) if chip.as_ref() == "model" => {
                        if let Some(handler) = this.on_open_settings.clone() {
                            let target = this
                                .catalog
                                .active
                                .or_else(|| this.catalog.providers.first().map(|p| p.id))
                                .map(provider_ui::settings_ids::provider_item_id);
                            cx.defer(move |cx| handler(target, cx));
                        } else {
                            this.page = crate::Page::Settings;
                            this.provider_settings.section = provider_ui::Section::Provider;
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            ),
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.observe(&project_picker_search, |_, _, cx| cx.notify()),
            cx.observe(&provider_settings.search, |_, _, cx| cx.notify()),
        ];
        // The session restored on launch opens at its newest message too.
        let opened_session = history.active;
        let git_commit = cx.new(|_| git_changes_ui::GitCommitState::default());
        let (language_tools, tools) = language_tools::State::load(&path, cx);
        let mut workspace = Self {
            trajectory: Default::default(),
            commands: commands::State::new(cx),
            layout: ConversationLayoutState {
                right_sidebar_width: 480.,
                right_sidebar_resize: None,
                scroll: ScrollHandle::new(),
                sessions_scroll: ScrollHandle::new(),
                message_layout: MessageLayout {
                    pin: Some(PinnedEnd::new(opened_session)),
                    ..Default::default()
                },
                conversation_layouts: Vec::new(),
                show_sessions: true,
                show_auxiliary_sidebar: true,
                project_agent_open: false,
            },
            panel_repositories: Default::default(),
            file_preview: file_preview::State::new(cx),
            git_commit: git_commit.clone(),
            project_files: {
                cx.set_global(history.workbench_settings.editor);
                cx.set_global(history.workbench_settings.clone());
                let owner = cx.entity().downgrade();
                let diff_style = history.diff_style;
                let toc_style = history.toc_style;
                let content_width = history.content_width;
                let commit_state = git_commit.clone();
                cx.new(|cx| {
                    let mut files = project_files::ProjectFiles::new(cx);
                    files.set_language_tools(tools, cx);
                    if let Some(upgraded) = owner.upgrade() {
                        cx.observe(&upgraded, |_, _, cx| cx.notify()).detach();
                    }
                    files.set_bridge(
                        project_files::bridge_adapter::WorkspaceAgentBridge::new(owner),
                    );
                    files.set_commit_state(commit_state, cx);
                    files.set_diff_style(diff_style, cx);
                    files.set_toc_style(toc_style, cx);
                    files.set_md_content_width(content_width, cx);
                    files
                })
            },
            editor_context_actions: Vec::new(),
            on_editor_action: None,
            on_open_review: None,
            on_project_changed: None,
            on_open_settings: None,
            host_settings_active: false,
            bottom_review_open: false,
            bottom_review_view: None,
            review_status_provider: None,
            project_workspaces: history
                .open_project_workspaces
                .iter()
                .filter(|path| {
                    !history.removed_projects.contains(*path)
                        && (ssh_project::is_remote(path) || path.is_dir())
                })
                .cloned()
                .map(projects_page::ProjectWorkspaceTab::deferred)
                .collect(),
            project_workspace_seq: 0,
            project_tabs_ui: projects_page::ProjectTabsUiState::default(),
            terminal_ui: terminal_ui::State::new(history.terminal_default_position),
            background_tasks: background_tasks_ui::BackgroundTasksHost::new(cx),
            project_actions: project_actions::State::new(&path, cx),
            ssh_dialog,
            channels: channels::ui::State::new(&path, cx),
            host_tools: None,
            focus,
            host_shell: None,
            host_split_pane: false,
            page: crate::Page::Chat,
            group_list,
            session_context_menu: None,
            schedule,
            workflow_ui,

            host_owns_vault: vault.is_some(),
            vault: {
                let vault = vault.unwrap_or_else(|| {
                    glint_platform::vault::VaultHandle::unavailable(cx)
                });
                let weak_self = cx.weak_entity();
                subscriptions.push(vault.observe(cx, move |cx| {
                    let _ = weak_self.update(cx, |this, cx| {
                        if this.page == Page::Vault {
                            cx.notify();
                        }
                    });
                }));
                vault_environment::bind(vault.environment(cx));
                vault
            },
            runs: Default::default(),
            idle_run: Default::default(),
            side_chats: Default::default(),
            side_mode: false,
            queued_requests: Default::default(),
            edits_ui: Default::default(),
            code_fonts: code_fonts_ui::State::new(&path, cx),
            language_tools,
            message_edit: None,
            confirm_rollback: None,
            subagent_ui: Default::default(),
            markdown_views: std::cell::RefCell::new(std::collections::HashMap::new()),
            image_views: std::cell::RefCell::new(images::PreviewCache::default()),
            image_preview: {
                let image_preview = cx.new(gpui_glint::components::ImageLightbox::new);
                subscriptions.push(cx.subscribe(
                    &image_preview,
                    |this, _, event: &gpui_glint::components::ImageLightboxEvent, cx| match event {
                        gpui_glint::components::ImageLightboxEvent::CloseRequested => cx.notify(),
                        gpui_glint::components::ImageLightboxEvent::CopyRequested(_) => {
                            this.git_ui.toasts.update(cx, |toasts, cx| {
                                toasts.push(gpui_glint::components::Toast::new("已复制图片"), cx);
                            });
                        }
                        gpui_glint::components::ImageLightboxEvent::SaveRequested(image, index) => {
                            this.save_lightbox_image(image.clone(), *index, cx);
                        }
                    },
                ));
                image_preview
            },
            process_panels: std::cell::RefCell::new(std::collections::HashMap::new()),
            tool_panels: std::cell::RefCell::new(std::collections::HashMap::new()),
            image_loading: Default::default(),
            image_failed: Default::default(),
            outline_cache: Default::default(),
            access,
            history,
            catalog,
            provider_file_state,
            provider_file_task: None,
            provider,
            thinking: provider::Thinking::Default,
            provider_settings,
            provider_error,

            path: path.clone(),
            storage_error,
            storage_readable,
            composer,
            search,
            project_picker_search,
            _subscriptions: subscriptions,
            workspace_picker: None,
            browser_project: None,
            browser_repositories: Default::default(),
            project_grouping: project_grouping::State::new(cx),
            git_ui: git_ui::State::new(cx),
            outline,
            titles,
            quick_reply_jobs: Default::default(),
            save: storage::SaveState::new(&path),
            context_models: None,
            partners_ui,
            memory_runtime: MemoryRuntime {
                repository: memory,
                recall_runner,
                task: None,
                last_probe: None,
            },
            memory_ui,
            skills_ui: cx.new(|cx| skills_ui::SkillsView::new(path.clone(), cx)),
            mcp_ui: cx.new(|cx| mcp_ui::McpView::new(path.clone(), cx)),
            external_agent_ui: cx.new(|cx| {
                external_agent_ui::ExternalAgentView::new(path.clone(), external_agents, cx)
            }),
            project_context: Default::default(),
            system_metrics: Default::default(),
        };
        workspace.sync_theme_state(cx);
        workspace._subscriptions.push(cx.observe_global::<gpui_glint::theme::ActiveTheme>(
            |this, cx| {
                this.sync_theme_state(cx);
            },
        ));
        if workspace.history.content_width != gpui_glint::components::DocumentContentWidth::default() {
            workspace.apply_content_width(cx);
        }
        if workspace.history.toc_style != gpui_glint::components::DocumentTocStyle::default() {
            workspace.apply_toc_style(cx);
        }
        let weak = cx.entity().downgrade();
        workspace
            ._subscriptions
            .push(cx.intercept_keystrokes(move |event, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.focus.contains_focused(window, cx)
                        || (this.host_settings_active
                            && this.provider_settings.shortcut_recording.is_some())
                    {
                        this.project_shortcut(event, window, cx);
                    }
                });
            }));
        workspace._subscriptions.push(cx.observe_self(|this, cx| {
            this.notify_finished_background_tasks(cx);
            if !this.host_owns_vault {
                this.vault.set_visible(this.page == crate::Page::Vault, cx);
            }
        }));
        workspace._subscriptions.push(cx.observe(&workspace.git_commit, |_, _, cx| cx.notify()));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.git_commit,
            |this, _, event: &git_changes_ui::GitCommitEvent, cx| match event {
                git_changes_ui::GitCommitEvent::Mutated { root } => {
                    if this.diff_repository_root().as_ref() == Some(root) {
                        this.refresh_workspace_edits(cx);
                    }
                    cx.notify();
                }
                git_changes_ui::GitCommitEvent::WorkspaceChanged { root, origin } => {
                    if *origin != git_changes_ui::ChangeOrigin::DiffSidebar
                        && this.edits_ui.open
                        && this.edits_ui.workspace_mode
                        && this.diff_repository_root().as_ref() == Some(root)
                    {
                        this.load_workspace_edits(true, cx);
                    }
                }
            },
        ));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.project_files,
            |this, _, excerpt: &project_files::ProjectExcerpt, cx| {
                this.quote_project_excerpt(excerpt, cx);
            },
        ));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.project_files,
            |this, _, action: &project_files::ProjectEditorAction, cx| {
                this.dispatch_editor_action(action.clone(), cx);
            },
        ));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.skills_ui,
            |this, _, _: &skills_ui::SkillsViewEvent, cx| {
                this.sync_skill_context(cx);
            },
        ));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.memory_ui,
            |this, _, event: &memory_ui::MemoryViewEvent, cx| match event {
                memory_ui::MemoryViewEvent::RunArchiveNow => this.tick_memory(true, cx),
                memory_ui::MemoryViewEvent::CancelRecall => {
                    this.memory_runtime
                        .recall_runner
                        .update(cx, |runner, _| runner.cancel_all());
                }
            },
        ));
        workspace._subscriptions.push(cx.observe(&workspace.external_agent_ui, |_, _, cx| cx.notify()));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.external_agent_ui,
            |this, _, event: &external_agent_ui::ExternalAgentViewEvent, cx| match event {
                external_agent_ui::ExternalAgentViewEvent::CatalogChanged => {
                    this.sync_provider(cx);
                    cx.notify();
                }
                external_agent_ui::ExternalAgentViewEvent::ModelsCached {
                    agent_id,
                    models,
                    default_model,
                } => {
                    this.cache_external_agent_models(
                        agent_id,
                        models.clone(),
                        default_model.clone(),
                        cx,
                    );
                }
            },
        ));
        workspace._subscriptions.push(cx.observe(&workspace.workflow_ui, |_, _, cx| cx.notify()));
        workspace._subscriptions.push(cx.subscribe(
            &workspace.workflow_ui,
            |this, view, event: &workflow_ui::WorkflowViewEvent, cx| match event {
                workflow_ui::WorkflowViewEvent::RequestExecution { run_id, mode } => {
                    let run_id = *run_id;
                    let mode = mode.clone();
                    let provider = this.provider.clone();
                    let thinking = this.thinking;
                    let access = this.access.clone();
                    view.update(cx, |v, cx| {
                        v.launch_execution(run_id, mode, provider, thinking, access, cx);
                    });
                }
            },
        ));
        {
            let weak_self = cx.weak_entity();
            if let Some(sub) = workspace.vault.subscribe_navigation(cx, move |cx| {
                let _ = weak_self.update(cx, |this, cx| {
                    if !this.host_owns_vault {
                        this.page = crate::Page::Vault;
                        cx.notify();
                    }
                });
            }) {
                workspace._subscriptions.push(sub);
            }
        }
        workspace.start_storage(cx);
        workspace.start_background_tasks_refresh(cx);
        workspace.refresh_project_metadata(workspace.history.projects.clone(), cx);
        workspace.restore_code_font(cx);
        workspace.load_paused_queues(cx);
        workspace.restore_draft(cx);
        workspace.refresh_calendar(cx);
        workspace.start_scheduler(cx);
        workspace.start_channels(cx);
        workspace.start_provider_file_watcher(cx);
        workspace.start_partner_worker(cx);
        workspace.sync_context_usage(cx);
        workspace.refresh_context_models(cx);
        workspace
    }

    fn start_provider_file_watcher(&mut self, cx: &mut Context<Self>) {
        self.provider_file_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let (bytes, signature) = cx
                    .background_executor()
                    .spawn(async { provider_file::snapshot() })
                    .await;
                let Ok(unchanged) = weak.read_with(cx, |this, _| {
                    this.provider_file_state.matches_signature(&signature)
                }) else {
                    break;
                };
                if unchanged {
                    continue;
                }
                if weak
                    .update(cx, |this, cx| {
                        this.apply_provider_snapshot(bytes, signature, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn apply_provider_snapshot(
        &mut self,
        bytes: Vec<u8>,
        signature: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        let anchor = self.path.clone();
        let previous_model = self.feed_selection(cx);
        if !provider_file::apply_snapshot(
            &anchor,
            &mut self.catalog,
            &mut self.provider_file_state,
            bytes,
            signature,
        ) {
            return;
        }
        self.provider = self.catalog.current();
        self.record_model_change(previous_model, cx);
        if let Some(selected) = self.provider_settings.selected {
            let present = self
                .catalog
                .providers
                .iter()
                .find(|provider| provider.id == selected)
                .cloned();
            match present {
                Some(config) => {
                    // 配置文件里的供应商变了，设置页跟着刷新。
                    if self.provider_file_state.is_injected(selected) {
                        self.provider_settings
                            .load(config, String::new(), false, cx);
                    }
                }
                None => match self.catalog.providers.first().cloned() {
                    Some(config) => self
                        .provider_settings
                        .load(config, String::new(), false, cx),
                    None => self.provider_settings.selected = None,
                },
            }
        }
        if let Some(error) = &self.provider_file_state.error {
            self.provider_error = Some(error.clone());
        } else if self
            .provider_error
            .as_deref()
            .is_some_and(|error| error.contains("供应商配置文件"))
        {
            self.provider_error = None;
        }
        self.provider_settings.message = self.provider_error.clone();
        cx.notify();
    }

    fn capture_draft(&mut self, cx: &App) {
        let composer = self.composer.read(cx);
        let session = self.history.active_mut();
        session.draft = composer.value(cx).to_string();
        session.draft_images = composer.attachments().to_vec();
        session.draft_references = composer.references(cx);
    }

    fn restore_draft(&mut self, cx: &mut Context<Self>) {
        self.clear_edit_review();
        self.trajectory.reset_review();
        // The trajectory has no approval controls or question form.
        if self.active_run().waiting_for_answer() || self.active_run().waiting_for_approval() {
            self.trajectory.open = false;
        }
        self.message_edit = None;
        self.terminal_ui.open = false;
        self.git_ui.picker_open = false;
        self.file_preview.hover_task = None;
        self.file_preview.open = false;
        self.sync_todos(cx);
        self.subagent_ui.selected = None;
        self.subagent_ui.picker_open = false;
        self.sync_model_chip(cx);
        if let Some(ext_id) = self.session_external_agent(self.history.active) {
            self.maybe_fetch_external_models(ext_id, cx);
        }
        self.sync_context_usage(cx);
        let session = self.history.active();
        let text = session.draft.clone();
        let images = session.draft_images.clone();
        let references = session.draft_references.clone();
        self.composer.update(cx, |composer, cx| {
            composer.set_draft(text, images, cx);
            composer.set_references(references, cx);
        });
        self.reset_skill_context(cx);
        self.reset_project_context(cx);
        self.sync_composer_run(cx);
    }

    fn sync_model_chip(&self, cx: &mut Context<Self>) {
        let active_external = self.session_external_agent(self.history.active);
        let active_external_model = self.session_external_model(self.history.active);
        let chip = model_chip(
            &self.catalog,
            &self.external_agent_ui.read(cx).catalog,
            active_external.as_deref(),
            active_external_model.as_deref(),
        );
        self.composer
            .update(cx, |composer, cx| composer.set_menu_chip(chip, cx));
        self.provider_settings
            .sync_terminal_ai_select(&self.catalog, cx);
    }

    pub(crate) fn maybe_fetch_external_models(&mut self, agent_id: String, cx: &mut Context<Self>) {
        let Some(config) = self.external_agent_ui.update(cx, |view, _| {
            let config = view.catalog.get_enabled(&agent_id).cloned()?;
            if !config.models.is_empty() || !view.auto_fetched.insert(agent_id.clone()) {
                return None;
            }
            Some(config)
        }) else {
            return;
        };
        let root = self.history.active().project.clone();
        let Ok(job) = provider::Job::start(async move {
            external_agent::driver::discover_models(&config, root.as_deref()).await
        }) else {
            return;
        };
        let task = cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok((_, models, default_model)) = result
                    && !models.is_empty()
                {
                    this.cache_external_agent_models(&agent_id, models, default_model, cx);
                }
            });
        });
        self.external_agent_ui
            .update(cx, |view, _| view.auto_fetch_task = Some(task));
    }

    pub(crate) fn cache_external_agent_models(
        &mut self,
        agent_id: &str,
        models: Vec<external_agent::ExternalModelOption>,
        default_model: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if models.is_empty() {
            return;
        }
        let path = external_agent::config_path(&self.path);
        let catalog_to_save = self.external_agent_ui.update(cx, |view, cx| {
            let mut catalog_changed = false;
            if let Some(entry) = view.catalog.agents.get_mut(agent_id)
                && (entry.models != models || entry.default_model != default_model)
            {
                entry.models = models.clone();
                entry.default_model = default_model.clone();
                catalog_changed = true;
            }
            if view.selected.as_deref() == Some(agent_id) {
                view.models = models;
                view.default_model = default_model.clone();
                cx.notify();
            }
            catalog_changed.then(|| view.catalog.clone())
        });
        if let Some(catalog) = catalog_to_save {
            cx.background_executor()
                .spawn(async move {
                    let _ = catalog.save(&path);
                })
                .detach();
        }
        if self.history.active_external_agent.as_deref() == Some(agent_id)
            && self.history.active_external_model.is_none()
        {
            self.history.active_external_model = default_model.clone();
        }
        let mut session_updated = false;
        if let Some(default) = default_model {
            for session in &mut self.history.sessions {
                if session.partner_id.is_none()
                    && session.external_agent.as_deref() == Some(agent_id)
                    && session.external_model.is_none()
                {
                    session.external_model = Some(default.clone());
                    session_updated = true;
                }
            }
        }
        if session_updated {
            self.save(cx);
        }
        self.sync_model_chip(cx);
        cx.notify();
    }
}

fn history_path() -> PathBuf {
    if let Some(path) = std::env::var_os("GLINT_AGENT_DATA_DIR") {
        return PathBuf::from(path).join("sessions.json");
    }
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    base.unwrap_or_else(|| PathBuf::from("."))
        .join("Glint Agent/sessions.json")
}

#[cfg(target_os = "macos")]
pub mod macos_desktop;

fn open_agent_window(cx: &mut App) -> gpui::WindowHandle<AgentWorkspace> {
    let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1000.), px(680.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Glint Agent".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| {
            let app = cx.new(AgentWorkspace::new);
            window.focus(&app.read(cx).composer.focus_handle(cx), cx);
            app
        },
    )
    .expect("无法打开 Glint Agent 窗口")
}

pub fn run() {
    glint_runtime::logging::init("glint-agent");
    let app = gpui_platform::application().with_assets(GlintAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(macos_desktop::reopen);
    app.run(|cx: &mut App| {
        app_icon::install();
        gpui_glint::desktop::install_appearance_preferences(cx);
        initialize(cx);
        #[cfg(target_os = "macos")]
        macos_desktop::install(
            cx,
            "Glint Agent",
            open_agent_window,
            |_, _, cx| cx.entity(),
            |_, _| true,
        );
        #[cfg(not(target_os = "macos"))]
        {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            open_agent_window(cx);
        }
        cx.activate(true);
    });
}

const RICH_DISPLAY_COMPONENTS_PROMPT: &str = "\n\n界面支持以下原生 Markdown 结构化展示组件，仅在它们比纯文本或普通表格明显更清晰时按需使用（简单问答不要滥用）：\n\
1) 语义提示卡 Callout：直接作为引用块输出，不要包在 `markdown` 代码块中。写法：`> [!NOTE|TIP|IMPORTANT|WARNING|CAUTION|DECISION|EVIDENCE] 可选标题`，标记后紧跟 `-` 默认折叠、`+` 默认展开；末尾若是仅包含链接的无序列表（`- [说明](路径或URL)`），会渲染为可点击的依据芯片。\n\
2) 关键指标卡组（`metric` 围栏块）：YAML 列表项支持 `- label:`、`value:`，可选 `delta:`、`trend: positive|negative|neutral`、`note:`、`sparkline: [n1, n2, ...]`。\n\
3) 数据图表卡（`chart` 围栏块）：支持 `type: bar|hbar|line|area|donut`、可选 `title:`、`x:`、`y:`；多系列用 `series:` 下 `- name:` + `data: [标签: 数值, ...]`，单系列可直接写 `data: [标签: 数值, ...]`。\n\
4) 时间轴与瀑布卡（`timeline` 围栏块）：可选 `title:`、`view: vertical|waterfall`，`items:` 下每项支持 `- time:`、`title:`，可选 `status: success|warning|error|info|pending`、`duration:`（如 `120ms`/`5s`/`10m`）、`start:`、`detail:`。\n\
5) 流程图/时序图/状态图：使用 `mermaid` 围栏块。\n\
6) 多视角标签页卡（`tabs` 围栏块）：可选 `title:`，`tabs:` 下每项支持 `- label:`、可选 `lang:`、`content:`（多行可用 `|`）。适合多平台命令或多语言示例。\n\
7) 可点击目录树卡（`tree` 围栏块）：可选首行 `title:`，下面直接写缩进或 `├──`/`└──` 目录行，可带 `[A]`/`[M]`/`[D]` 状态标记与 `# 说明`，点击文件会在侧栏打开。\n\
8) 分步操作卡（`steps` 围栏块）：可选 `title:`，`steps:` 下每项支持 `- title:`，可选 `status: done|current|pending|warning`、`detail:`、`command:`（带一键复制）、`expected:`。\n\
9) 规格与属性卡（`kv` 围栏块）：可选 `title:`，`items:` 下每项支持 `- key:`、`value:`，可选 `tone: success|warning|danger|accent`、`secret: true`、`mono: true`，或直接写 `Key: Value` 行。\n\
10) 接口摘要卡（`http` 围栏块）：可选 `title:`、`method:`、`url:`、`status:`、`duration:`、`headers:`、`body:`、`response:`，或首行直接写 `GET /path`。\n\
11) 方案对比决策卡（`compare` 围栏块）：可选 `title:`，`options:` 下每项支持 `- name:`、可选 `recommended: true`、`score:`、`summary:`、`pros: [...]`、`cons: [...]`。\n\
12) 交互式评审清单（`review` 围栏块）：可选 `title:`，`items:` 下每项支持 `- severity: p0|p1|p2|info`、`title:`、可选 `file:`、`detail:`、`decision: approved|rejected|pending`（支持「提交给 Agent」）。\n\
13) 原生数学公式：支持行内 `$...$` 与块级 `$$...$$`（分数、根号、上下标、希腊字母与求和/积分）。\n\
14) 热力图/矩阵卡（`heatmap` 围栏块）：`cols: [...]` + `rows:` 下 `- 行名: [n1, n2, ...]`，可选 `title:`、`unit:`。\n\
15) 漏斗/拆解卡（`funnel` 围栏块）：`stages:` 下 `- 阶段名: 数值`，可选 `title:`、`unit:`。\n\
16) 日志与堆栈卡（`log` 围栏块）：直接贴原始日志行，自动按 `ERROR`/`WARN`/`INFO` 着色并提供过滤芯片与可点击 `path:line`。\n\
17) Schema 浏览器（`schema` 围栏块）：JSON Schema 或缩进字段行（`id!: u64 # 说明`），可折叠并一键复制 JSONPath。\n\
18) 参数试算卡（`calc` 围栏块）：`inputs:`（`id`/`label`/`value`/`min`/`max`/`step`/`unit`）+ `outputs:`（`label`/`expr`/`unit`），支持交互实时联动。\n\
19) 收集表单卡（`form` 围栏块）：`fields:`（`name`/`label`/`type: text|select|toggle`/`options`/`default`），提交后回传结构化确认。\n\
20) 轻量看板卡（`kanban` 围栏块）：`列名:` 下 `- 任务 [P0|P1|P2] [标签] @负责人`。\n\
21) 图片前后对比卡（`before-after` 围栏块）：`before:`、`after:`、`before_label:`、`after_label:`。";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_display_prompt_documents_all_structured_components() {
        for marker in [
            "NOTE|TIP|IMPORTANT|WARNING|CAUTION|DECISION|EVIDENCE",
            "不要包在 `markdown` 代码块中",
            "`metric`",
            "`chart`",
            "`timeline`",
            "`mermaid`",
            "`tabs`",
            "`tree`",
            "`steps`",
            "`kv`",
            "`http`",
            "`compare`",
            "`review`",
            "$$...$$",
            "`heatmap`",
            "`funnel`",
            "`log`",
            "`schema`",
            "`calc`",
            "`form`",
            "`kanban`",
            "`before-after`",
        ] {
            assert!(
                RICH_DISPLAY_COMPONENTS_PROMPT.contains(marker),
                "missing {marker} in RICH_DISPLAY_COMPONENTS_PROMPT"
            );
        }
    }

    struct NewSessionLayoutTest;
    impl Render for NewSessionLayoutTest {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            new_session_layout(div().h(px(48.)), div().h(px(140.)), div().h(px(32.)))
        }
    }

    #[gpui::test]
    fn new_session_composer_is_centered_with_suggestions_below(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, _| NewSessionLayoutTest);
        view.update(window, |_, cx| cx.notify());
        let composer = window.debug_bounds("new-session-composer").unwrap();
        let suggestions = window.debug_bounds("new-session-suggestions").unwrap();
        let size = window.update(|window, _| window.viewport_size());
        assert_eq!(composer.center().x, size.width / 2.);
        assert!((composer.center().y - size.height / 2.).abs() <= px(24.));
        assert!(suggestions.top() > composer.bottom());
        assert!(composer.size.width <= px(800.));
    }

    #[test]
    fn session_titles_are_cleaned_and_bounded() {
        assert_eq!(
            session_title("\u{201c}把工具调用上限移除\u{201d}"),
            Some("把工具调用上限移除".into())
        );
        assert_eq!(
            session_title("# **重构 provider 模块**\n说明文字"),
            Some("重构 provider 模块".into())
        );
        assert_eq!(
            session_title("一".repeat(40).as_str()),
            Some(format!("{}…", "一".repeat(24)))
        );
        assert_eq!(session_title("  \n \"。\" \n更多"), Some("。".into()));
        assert_eq!(session_title("   "), None);
        assert_eq!(session_title(""), None);
    }

    #[test]
    fn model_chip_groups_options_by_provider() {
        let p1 = provider::Config {
            id: Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap(),
            name: "Zhipu".into(),
            base_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            model: "glm-5.3".into(),
            models: vec!["glm-5.3".into(), "glm-5.3-flashx".into()],
            enabled: true,
            ..Default::default()
        };
        let p2 = provider::Config {
            id: Uuid::parse_str("22222222-2222-2222-2222-222222222222").unwrap(),
            name: "ChatGPT".into(),
            kind: provider::Kind::ChatGpt,
            base_url: "https://chatgpt.com".into(),
            enabled: true,
            ..Default::default()
        };
        let catalog = provider_catalog::ProviderCatalog {
            providers: vec![p1, p2],
            active: Some(Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap()),
            active_model: "glm-5.3".into(),
            terminal_provider: None,
            terminal_model: String::new(),
        };

        let chip = model_chip(
            &catalog,
            &external_agent::ExternalAgentCatalog::default(),
            None,
            None,
        );
        assert_eq!(chip.options.len(), 3);
        assert_eq!(chip.options[0].group.as_deref(), Some("Zhipu"));
        assert_eq!(chip.options[0].label.as_ref(), "glm-5.3");
        assert_eq!(
            chip.options[0].value.as_ref(),
            "11111111-1111-1111-1111-111111111111:glm-5.3"
        );

        assert_eq!(chip.options[1].group.as_deref(), Some("Zhipu"));
        assert_eq!(chip.options[1].label.as_ref(), "glm-5.3-flashx");

        assert_eq!(chip.options[2].group.as_deref(), Some("ChatGPT"));
        assert_eq!(chip.options[2].label.as_ref(), "默认模型");

        assert_eq!(
            chip.default_selected.as_deref(),
            Some("11111111-1111-1111-1111-111111111111:glm-5.3")
        );

        let mut external_agents = external_agent::ExternalAgentCatalog::default();
        external_agents.agents.insert(
            "antigravity".into(),
            external_agent::ExternalAgentConfig {
                command: "agy".into(),
                args: vec!["acp".into()],
                enabled: true,
                models: vec![
                    external_agent::ExternalModelOption {
                        id: "gemini-4-neon".into(),
                        name: "Gemini 4 Neon".into(),
                    },
                    external_agent::ExternalModelOption {
                        id: "claude-sonnet-5-5".into(),
                        name: "Claude Sonnet 5.5".into(),
                    },
                ],
                default_model: Some("gemini-4-neon".into()),
                ..Default::default()
            },
        );
        external_agents.agents.insert(
            "opencode".into(),
            external_agent::ExternalAgentConfig {
                command: "opencode".into(),
                args: vec!["acp".into()],
                enabled: true,
                ..Default::default()
            },
        );
        external_agents.agents.insert(
            "disabled-agent".into(),
            external_agent::ExternalAgentConfig {
                command: "codex-acp".into(),
                enabled: false,
                ..Default::default()
            },
        );
        let ext_chip = model_chip(
            &catalog,
            &external_agents,
            Some("antigravity"),
            Some("claude-sonnet-5-5"),
        );
        assert_eq!(ext_chip.options.len(), 6);
        assert_eq!(ext_chip.options[0].category.as_deref(), Some("外部 Agent"));
        assert_eq!(ext_chip.options[0].group.as_deref(), Some("antigravity · ACP"));
        assert_eq!(ext_chip.options[0].label.as_ref(), "Gemini 4 Neon");
        assert_eq!(
            ext_chip.options[1].value.as_ref(),
            "external:antigravity:claude-sonnet-5-5"
        );
        assert_eq!(
            ext_chip.options[1].chip_label.as_deref(),
            Some("antigravity · Claude Sonnet 5.5")
        );
        assert_eq!(ext_chip.options[2].group.as_deref(), Some("外部 Agent"));
        assert_eq!(ext_chip.options[2].label.as_ref(), "opencode");
        assert_eq!(ext_chip.options[2].badge.as_deref(), Some("ACP"));
        assert_eq!(ext_chip.options[3].category.as_deref(), Some("内置模型"));
        assert_eq!(
            ext_chip.default_selected.as_deref(),
            Some("external:antigravity:claude-sonnet-5-5")
        );
    }
}

/// Registers Agent editor shortcuts in the hosting application.
pub fn initialize(cx: &mut App) {
    // Warm up syntax language packs off the UI thread so the first window paints immediately.
    let _ = std::thread::Builder::new()
        .name("glint-syntax-warmup".into())
        .spawn(|| {
            let _ = gpui_glint::syntax::global();
        });
    // Resolve the login shell PATH off the UI thread so the first command can
    // use toolchains a Finder-launched application cannot see.
    user_path::warm_up();
    gpui_glint::components::bind_code_card_keys(cx);
    bind_text_entry_keys(cx);
    bind_prompt_editor_keys(cx);
    cx.bind_keys([KeyBinding::new(
        "enter",
        gpui_glint::components::PromptEditorNewline,
        Some("DiffCommitMessage > GlassPromptEditor"),
    )]);
    terminal_ui::bind_keys(cx);
    bind_composer_keys(cx);
    for modifier in ["cmd", "ctrl"] {
        cx.bind_keys([
            KeyBinding::new(
                &format!("{modifier}-,"),
                OpenSettings,
                Some("AgentWorkspace"),
            ),
            KeyBinding::new(&format!("{modifier}-n"), NewSession, Some("AgentWorkspace")),
            KeyBinding::new(
                &format!("{modifier}-k"),
                SearchSessions,
                Some("AgentWorkspace"),
            ),
        ]);
    }
}

mod feature;
pub use feature::NAVIGATION;
