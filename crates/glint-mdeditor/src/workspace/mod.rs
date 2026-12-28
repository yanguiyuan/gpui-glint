use crate::storage;
use gpui::{
    App, AppContext, Context, Entity, Focusable, FontWeight, PathPromptOptions, Subscription,
    Window, div, prelude::*, px, rgb, rgba,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, CodeCard, CodeCardEvent, DocumentContentWidth,
        DocumentEditor, DocumentEvent, DocumentTocStyle, DropdownGroup, DropdownItem,
        GroupedDropdown, Icon,
        IconButton, MenuItem, ResizableDivider, SearchInput, SegmentOption, SegmentedControl,
        ShellRenderer, TextEntry, Toast, ToastHost, ToastKind, Tooltip, WorkspaceSlots,
        bind_document_editor_keys, bind_text_entry_keys,
        menu_separator,
    },
    theme::ThemePreset,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::SystemTime,
};

pub type SendToAgentHandler = Rc<dyn Fn(String, String, &mut Window, &mut App)>;
pub type RegisterDefaultAppHandler = Rc<dyn Fn(&mut Window, &mut App) -> Result<String, String>>;

const SIDEBAR_DEFAULT_WIDTH: f32 = 256.;
const SIDEBAR_MIN_WIDTH: f32 = 240.;
const SIDEBAR_MAX_WIDTH: f32 = 420.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum EditorMode {
    #[default]
    Visual,
    Source,
    Split,
}

gpui::actions!(
    markdown_workspace,
    [
        NewDocument,
        OpenDocument,
        SaveDocument,
        CloseDocument,
        FindInDocument,
        JumpToHeading,
        ToggleSourceMode,
        QuitWorkspace
    ]
);

fn source_heading_ratios(markdown: &str) -> Vec<f32> {
    let lines: Vec<&str> = markdown.split('\n').collect();
    let total = lines.len();
    if total <= 1 {
        return Vec::new();
    }
    let denom = (total - 1) as f32;
    let mut in_fence = false;
    let mut ratios = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes)
            && trimmed
                .as_bytes()
                .get(hashes)
                .is_some_and(|&b| b == b' ' || b == b'\t')
        {
            ratios.push((idx as f32 / denom).clamp(0.0, 1.0));
        }
    }
    ratios
}

fn interpolate_anchor_ratio(ratio: f32, anchors: &[(f32, f32)], forward: bool) -> f32 {
    let r = ratio.clamp(0.0, 1.0);
    if anchors.is_empty() {
        return r;
    }
    let mut prev_x = 0.0f32;
    let mut prev_y = 0.0f32;
    for &(sx, py) in anchors {
        let (x, y) = if forward { (sx, py) } else { (py, sx) };
        if x < prev_x || y < prev_y {
            continue;
        }
        if r <= x {
            let span = x - prev_x;
            if span <= 1e-5 {
                return y;
            }
            let t = ((r - prev_x) / span).clamp(0.0, 1.0);
            return (prev_y + (y - prev_y) * t).clamp(0.0, 1.0);
        }
        prev_x = x;
        prev_y = y;
    }
    let span = 1.0 - prev_x;
    if span <= 1e-5 {
        return 1.0;
    }
    let t = ((r - prev_x) / span).clamp(0.0, 1.0);
    (prev_y + (1.0 - prev_y) * t).clamp(0.0, 1.0)
}

fn markdown_stats(text: &str) -> (usize, usize) {
    (text.split('\n').count(), text.chars().count())
}

struct OpenDoc {
    title_rename: Option<gpui::Task<()>>,
    id: u64,
    path: PathBuf,
    markdown: String,
    line_count: usize,
    char_count: usize,
    persistence: Arc<storage::SaveSession>,
    autosave: Option<gpui::Task<()>>,
    preview_sync: Option<gpui::Task<()>>,
    editor: Entity<DocumentEditor>,
    source: Entity<CodeCard>,
    split_preview: Option<Entity<DocumentEditor>>,
    mode: EditorMode,
    disk_conflict: bool,
    _subscriptions: Vec<Subscription>,
}

struct SidebarMenu {
    path: PathBuf,
    position: gpui::Point<gpui::Pixels>,
    confirm_delete: bool,
}

struct TabMenu {
    doc_id: u64,
    position: gpui::Point<gpui::Pixels>,
}

pub struct MarkdownWorkspace {
    pub focus: gpui::FocusHandle,
    shell: Option<ShellRenderer>,
    more_menu: Entity<GroupedDropdown>,
    root: PathBuf,
    recent: Vec<PathBuf>,
    pinned: Vec<PathBuf>,
    modified: HashMap<PathBuf, SystemTime>,
    sidebar_filter: usize,
    sidebar_width: f32,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    sidebar_menu: Option<SidebarMenu>,
    tab_menu: Option<TabMenu>,
    tabs_overflow_menu: Option<gpui::Point<gpui::Pixels>>,
    tabs_scroll: gpui::ScrollHandle,
    tabs_scroll_anim: Option<gpui::Task<()>>,
    tabs_scroll_state: std::cell::Cell<(bool, bool)>,
    pending_reveal_tab: std::cell::Cell<Option<u64>>,
    send_to_agent: Option<SendToAgentHandler>,
    register_default_app: Option<RegisterDefaultAppHandler>,
    documents: Vec<OpenDoc>,
    active: Option<u64>,
    next_id: u64,
    theme: ThemePreset,
    toc_style: DocumentTocStyle,
    content_width: DocumentContentWidth,
    split_sync_scroll: bool,
    split_ratio: f32,
    split_resize: Option<(gpui::Pixels, f32)>,
    split_row_width: std::cell::Cell<f32>,
    split_sync_doc_id: std::cell::Cell<Option<u64>>,
    split_last_source_ratio: std::cell::Cell<f32>,
    split_last_preview_ratio: std::cell::Cell<f32>,
    pending_agent_send: Option<(String, String)>,
    _disk_watch_task: Option<gpui::Task<()>>,
    sidebar_visible: bool,
    search: Entity<TextEntry>,
    doc_search: Entity<TextEntry>,
    doc_search_open: bool,
    doc_search_match: Option<(usize, usize)>,
    notice: String,
    toasts: Entity<ToastHost>,
    status_breadcrumb: Entity<gpui_glint::components::PathBreadcrumb>,
    _status_breadcrumb_subscription: Subscription,
    search_query: String,
    search_matches: HashSet<PathBuf>,
    search_task: Option<gpui::Task<()>>,
    _search_subscription: Subscription,
    _doc_search_subscription: Subscription,
}

impl MarkdownWorkspace {
    pub fn default_library_root() -> PathBuf {
        let root = storage::library_path().expect("无法确定文档库位置");
        let new_library = !root.exists();
        fs::create_dir_all(&root).expect("无法创建文档库");
        if new_library {
            storage::create(&root, "示例文档", include_str!("../welcome.md"))
                .expect("无法创建欢迎文档");
        }
        root
    }

    pub fn hosted(shell: ShellRenderer, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(Self::default_library_root(), cx);
        this.shell = Some(shell);
        this
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }

    pub fn host_toc_style(&self) -> DocumentTocStyle {
        self.toc_style
    }

    pub fn set_host_toc_style(&mut self, style: DocumentTocStyle, cx: &mut Context<Self>) {
        if self.toc_style == style {
            return;
        }
        self.toc_style = style;
        for doc in &self.documents {
            doc.editor
                .update(cx, |editor, cx| editor.set_toc_style(style, cx));
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    pub fn host_content_width(&self) -> DocumentContentWidth {
        self.content_width
    }

    pub fn set_host_content_width(
        &mut self,
        width: DocumentContentWidth,
        cx: &mut Context<Self>,
    ) {
        if self.content_width == width {
            return;
        }
        self.content_width = width;
        for doc in &self.documents {
            doc.editor
                .update(cx, |editor, cx| editor.set_content_width(width, cx));
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    pub fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        let ids: Vec<_> = self.documents.iter().map(|doc| doc.id).collect();
        let mut saved = true;
        for id in ids {
            saved &= self.save(id);
        }
        self.persist_session();
        cx.notify();
        saved
    }

    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索文档内容或标题", ""));
        let subscription = cx.observe(&search, |this, search, cx| {
            let query = search.read(cx).value().trim().to_owned();
            if this.search_query == query {
                return;
            }
            this.search_query = query.clone();
            this.refresh_search(cx);
            for doc in &this.documents {
                doc.editor
                    .update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
                doc.source
                    .update(cx, |source, cx| source.set_search_query(query.clone(), cx));
                if let Some(preview) = &doc.split_preview {
                    preview.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
                }
            }
            cx.notify();
        });
        let doc_search = cx.new(|cx| TextEntry::new(cx, "在当前文档中查找", ""));
        let doc_search_subscription = cx.observe(&doc_search, |this, _, cx| {
            this.sync_doc_search(true, cx);
        });
        let owner = cx.weak_entity();
        let more_menu = cx.new(|_| {
            GroupedDropdown::new("更多")
                .trigger_icon(Icon::More)
                .align_right()
                .show_selection(false)
                .on_select(move |label, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.menu_action(&label, window, cx));
                })
        });
        let toasts = cx.new(|_| ToastHost::new());
        let status_breadcrumb = cx.new(|_| {
            gpui_glint::components::PathBreadcrumb::new("")
                .above(true)
                .compact(true)
                .theme(ThemePreset::Sage)
        });
        let status_breadcrumb_subscription = cx.subscribe(
            &status_breadcrumb,
            |this, _, event: &gpui_glint::components::PathBreadcrumbEvent, cx| match event {
                gpui_glint::components::PathBreadcrumbEvent::OpenPath(path) => {
                    let target = PathBuf::from(path);
                    if target.is_file() {
                        this.open_external(target, cx);
                    }
                }
                gpui_glint::components::PathBreadcrumbEvent::DirectoryRequested(dir_path) => {
                    this.status_breadcrumb.update(cx, |breadcrumb, cx| {
                        breadcrumb.set_directory_error(dir_path.clone(), "目录不可用", cx);
                    });
                }
            },
        );
        let mut this = Self {
            toasts,
            status_breadcrumb,
            _status_breadcrumb_subscription: status_breadcrumb_subscription,
            focus: cx.focus_handle(),
            shell: None,
            more_menu,
            recent: Vec::new(),
            pinned: Vec::new(),
            modified: HashMap::new(),
            sidebar_filter: 0,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            sidebar_resize: None,
            sidebar_menu: None,
            tab_menu: None,
            tabs_overflow_menu: None,
            tabs_scroll: gpui::ScrollHandle::new(),
            tabs_scroll_anim: None,
            tabs_scroll_state: std::cell::Cell::new((false, false)),
            pending_reveal_tab: std::cell::Cell::new(None),
            send_to_agent: None,
            register_default_app: None,
            documents: Vec::new(),
            active: None,
            next_id: 1,
            theme: ThemePreset::Sage,
            toc_style: DocumentTocStyle::default(),
            content_width: DocumentContentWidth::default(),
            split_sync_scroll: true,
            split_ratio: 0.5,
            split_resize: None,
            split_row_width: std::cell::Cell::new(0.0),
            split_sync_doc_id: std::cell::Cell::new(None),
            split_last_source_ratio: std::cell::Cell::new(0.0),
            split_last_preview_ratio: std::cell::Cell::new(0.0),
            pending_agent_send: None,
            _disk_watch_task: None,
            sidebar_visible: true,
            root,
            search,
            doc_search,
            doc_search_open: false,
            doc_search_match: None,
            notice: "改动自动保存到本机".into(),
            search_query: String::new(),
            search_matches: HashSet::new(),
            search_task: None,
            _search_subscription: subscription,
            _doc_search_subscription: doc_search_subscription,
        };
        let session = fs::read_to_string(this.root.join("session.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        if let Some(recent) = session
            .as_ref()
            .and_then(|session| session["recent"].as_array())
        {
            this.recent = recent
                .iter()
                .filter_map(|value| value.as_str())
                .map(PathBuf::from)
                .filter(|path| path.is_file())
                .collect();
        }
        // First launch (or a session from before the recent list existed):
        // seed the history with the default workspace documents.
        if this.recent.is_empty()
            && let Ok(mut files) = storage::list(&this.root)
        {
            files.sort();
            this.recent = files;
        }
        let restore_session = session.is_some();
        if let Some(session) = session {
            this.sidebar_visible = session["sidebar_visible"].as_bool().unwrap_or(true);
            if let Some(width) = session["sidebar_width"].as_f64() {
                this.sidebar_width = (width as f32).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
            }
            if let Some(ratio) = session["split_ratio"].as_f64() {
                this.split_ratio = (ratio as f32).clamp(0.25, 0.75);
            }
            this.sidebar_filter = match session["sidebar_filter"].as_u64() {
                Some(1) => 1,
                Some(2) => 2,
                _ => 0,
            };
            if let Some(theme) = session["theme"].as_str().and_then(ThemePreset::from_id) {
                this.theme = theme;
            }
            if let Ok(toc_style) =
                serde_json::from_value::<DocumentTocStyle>(session["toc_style"].clone())
            {
                this.toc_style = toc_style;
            }
            if let Ok(content_width) =
                serde_json::from_value::<DocumentContentWidth>(session["content_width"].clone())
            {
                this.content_width = content_width;
            }
            if let Some(pinned) = session["pinned"].as_array() {
                this.pinned = pinned
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(PathBuf::from)
                    .filter(|path| path.is_file())
                    .collect();
            }
            let resolve_session_path = |raw: &str, recent: &[PathBuf]| -> Option<PathBuf> {
                let candidate = PathBuf::from(raw);
                recent
                    .iter()
                    .find(|p| **p == candidate)
                    .or_else(|| {
                        recent
                            .iter()
                            .find(|p| p.file_name().is_some_and(|n| n == raw))
                    })
                    .cloned()
                    .or_else(|| candidate.is_file().then_some(candidate))
            };
            // Only restore tabs explicitly persisted by the topbar tab strip.
            // Older sessions accumulated every ever-viewed file into legacy `tabs`;
            // migrate those by restoring only the single last active document.
            if let Some(tabs) = session["topbar_tabs"].as_array() {
                for tab in tabs.iter().filter_map(|v| v.as_str()) {
                    if let Some(path) = resolve_session_path(tab, &this.recent) {
                        this.open_path(path, cx);
                    }
                }
            } else if let Some(active) = session["active"].as_str()
                && let Some(path) = resolve_session_path(active, &this.recent)
            {
                this.open_path(path, cx);
            }
            if let Some(active) = session["active"].as_str() {
                let active_path = PathBuf::from(active);
                this.active = this
                    .documents
                    .iter()
                    .find(|d| d.path == active_path)
                    .or_else(|| {
                        this.documents
                            .iter()
                            .find(|d| d.path.file_name().is_some_and(|n| n == active))
                    })
                    .map(|d| d.id)
                    .or(this.active);
            }
        }
        if !restore_session
            && this.documents.is_empty()
            && let Some(path) = this.recent.first().cloned()
        {
            this.open_path(path, cx);
        }
        this.search
            .update(cx, |entry, cx| entry.set_theme(this.theme, cx));
        this.doc_search
            .update(cx, |entry, cx| entry.set_theme(this.theme, cx));
        this.more_menu
            .update(cx, |menu, cx| menu.set_theme(this.theme, cx));
        let recent = this.recent.clone();
        for path in recent {
            this.refresh_modified(&path);
        }
        this._disk_watch_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let Ok(Some((doc_id, path, known_mtime))) = this.update(cx, |this, _| {
                    let doc = this.documents.iter().find(|d| Some(d.id) == this.active)?;
                    Some((doc.id, doc.path.clone(), this.modified.get(&doc.path).copied()))
                }) else {
                    break;
                };
                let check = cx
                    .background_executor()
                    .spawn(async move {
                        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
                        if known_mtime.is_some_and(|prev| prev == mtime) {
                            return None;
                        }
                        let content = fs::read_to_string(&path).ok()?;
                        Some((mtime, content))
                    })
                    .await;
                let Some((mtime, disk_content)) = check else {
                    continue;
                };
                let _ = this.update(cx, |this, cx| {
                    this.apply_disk_change(doc_id, mtime, disk_content, cx);
                });
            }
        }));
        this
    }

    /// Moves a path to the front of the recent history (deduplicated).
    fn touch_recent(&mut self, path: PathBuf) {
        self.recent.retain(|recent| recent != &path);
        self.recent.insert(0, path);
        self.recent.truncate(50);
    }

    fn session_json(&self) -> String {
        serde_json::json!({
            "theme": self.theme.id(),
            "toc_style": self.toc_style,
            "content_width": self.content_width,
            "sidebar_visible": self.sidebar_visible,
            "sidebar_width": self.sidebar_width,
            "split_ratio": self.split_ratio,
            "recent": self.recent.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "pinned": self.pinned.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "sidebar_filter": self.sidebar_filter,
            "topbar_tabs": self.documents.iter().map(|d| d.path.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "active": self.documents.iter().find(|d| Some(d.id) == self.active).map(|d| d.path.to_string_lossy().into_owned()),
        })
        .to_string()
    }

    fn persist_session(&mut self) {
        if let Err(error) =
            storage::atomic_write(&self.root.join("session.json"), &self.session_json())
        {
            self.notice = format!("保存工作区状态失败：{error}");
        }
    }

    fn persist_session_async(&self, cx: &mut Context<Self>) {
        let path = self.root.join("session.json");
        let payload = self.session_json();
        cx.background_executor()
            .spawn(async move {
                let _ = storage::atomic_write(&path, &payload);
            })
            .detach();
    }

    pub fn set_send_to_agent(&mut self, handler: SendToAgentHandler) {
        self.send_to_agent = Some(handler);
    }

    pub fn set_register_default_app(&mut self, handler: RegisterDefaultAppHandler) {
        self.register_default_app = Some(handler);
    }

    fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.search
            .update(cx, |entry, cx| entry.set_theme(theme, cx));
        self.doc_search
            .update(cx, |entry, cx| entry.set_theme(theme, cx));
        self.more_menu
            .update(cx, |menu, cx| menu.set_theme(theme, cx));
        self.status_breadcrumb
            .update(cx, |breadcrumb, cx| breadcrumb.set_theme(theme, cx));
        for doc in &self.documents {
            doc.editor
                .update(cx, |editor, cx| editor.set_theme(self.theme, cx));
            doc.source
                .update(cx, |source, cx| source.set_theme(theme, cx));
            if let Some(preview) = &doc.split_preview {
                preview.update(cx, |editor, cx| editor.set_theme(theme, cx));
            }
        }
        self.persist_session();
        cx.notify();
    }
}


pub fn bind_workspace_keys(cx: &mut App) {
    bind_text_entry_keys(cx);
    bind_document_editor_keys(cx);
    for modifier in ["cmd", "ctrl"] {
        cx.bind_keys([
            gpui::KeyBinding::new(
                &format!("{modifier}-n"),
                NewDocument,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-o"),
                OpenDocument,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-s"),
                SaveDocument,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-w"),
                CloseDocument,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-f"),
                FindInDocument,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-shift-o"),
                JumpToHeading,
                Some("MarkdownWorkspace"),
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-\\"),
                ToggleSourceMode,
                Some("MarkdownWorkspace"),
            ),
        ]);
    }
}

#[allow(dead_code)]
pub fn open_external(workspace: &Entity<MarkdownWorkspace>, path: PathBuf, cx: &mut App) {
    workspace.update(cx, |workspace, cx| workspace.open_external(path, cx));
}

/// `~/...` abbreviation for paths under the home directory.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match std::env::var_os("HOME") {
        Some(home) => text
            .strip_prefix(home.to_string_lossy().as_ref())
            .map(|rest| format!("~{rest}"))
            .unwrap_or(text),
        None => text,
    }
}

fn format_relative_time(modified: SystemTime, now: SystemTime) -> String {
    let seconds = now.duration_since(modified).unwrap_or_default().as_secs();
    if seconds < 60 {
        "刚刚".to_owned()
    } else if seconds < 3600 {
        format!("{} 分钟前", seconds / 60)
    } else if seconds < 86_400 {
        format!("{} 小时前", seconds / 3600)
    } else if seconds < 86_400 * 30 {
        format!("{} 天前", seconds / 86_400)
    } else if seconds < 86_400 * 365 {
        format!("{} 个月前", seconds / (86_400 * 30))
    } else {
        format!("{} 年前", seconds / (86_400 * 365))
    }
}


mod documents;
mod io_and_modes;
mod render;
mod search;
mod tabs_and_menus;
#[cfg(test)]
mod tests;
