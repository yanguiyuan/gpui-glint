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
        bind_document_editor_keys, bind_text_entry_keys, context_menu_surface_with_preferences,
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

    fn apply_disk_change(
        &mut self,
        doc_id: u64,
        mtime: SystemTime,
        disk_content: String,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.documents.iter().position(|d| d.id == doc_id) else {
            return;
        };
        let path = self.documents[index].path.clone();
        self.modified.insert(path.clone(), mtime);
        if self.documents[index].markdown == disk_content {
            return;
        }
        let is_clean = self.documents[index].autosave.is_none()
            && self.documents[index]
                .persistence
                .is_clean(&self.documents[index].markdown);
        if !is_clean {
            if !self.documents[index].disk_conflict {
                self.documents[index].disk_conflict = true;
                self.notice = "磁盘文件已更新，请重新加载".into();
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("磁盘文件已更新")
                            .kind(ToastKind::Warning)
                            .description("当前有未保存改动，可点击顶部「重新加载」同步磁盘版本"),
                        cx,
                    );
                });
                cx.notify();
            }
            return;
        }
        let (line_count, char_count) = markdown_stats(&disk_content);
        let doc = &mut self.documents[index];
        let mode = doc.mode;
        let saved_ratio = match mode {
            EditorMode::Visual => doc.editor.read(cx).scroll_ratio_y(),
            EditorMode::Source | EditorMode::Split => doc.source.read(cx).scroll_ratio_y(),
        };
        doc.persistence = Arc::new(storage::SaveSession::new(disk_content.clone()));
        doc.markdown = disk_content.clone();
        doc.line_count = line_count;
        doc.char_count = char_count;
        doc.disk_conflict = false;
        let editor = doc.editor.clone();
        let source = doc.source.clone();
        let split_preview = doc.split_preview.clone();
        editor.update(cx, |ed, cx| {
            ed.set_markdown(&disk_content, cx);
            if mode == EditorMode::Visual {
                ed.set_scroll_ratio_y(saved_ratio, cx);
            }
        });
        if mode != EditorMode::Visual {
            source.update(cx, |src, cx| {
                src.sync_content(disk_content.clone(), cx);
                src.set_scroll_ratio_y(saved_ratio, cx);
            });
        }
        if let Some(preview) = split_preview {
            preview.update(cx, |ed, cx| {
                ed.sync_preview_markdown(&disk_content, cx);
                if mode == EditorMode::Split {
                    ed.set_scroll_ratio_y(saved_ratio, cx);
                }
            });
        }
        self.notice = "已自动同步磁盘变更".into();
        cx.notify();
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

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(doc) = self.documents.iter().find(|d| d.path == path) {
            self.active = Some(doc.id);
            self.pending_reveal_tab.set(Some(doc.id));
        } else {
            let markdown = match fs::read_to_string(&path) {
                Ok(source) => source,
                Err(error) => {
                    self.notice = format!("打开失败：{error}");
                    cx.notify();
                    return;
                }
            };
            let (saved, markdown) = match storage::read_recovery(&path) {
                Ok(Some((saved, source))) if source != markdown => {
                    self.notice = "已恢复未保存改动。可尝试保存，或导出到其他位置".into();
                    (saved, source)
                }
                Ok(_) => (markdown.clone(), markdown),
                Err(error) => {
                    self.notice = format!("读取恢复记录失败：{error}");
                    (markdown.clone(), markdown)
                }
            };
            let id = self.next_id;
            self.next_id += 1;
            let title_editable = path.starts_with(&self.root);
            let editor = cx.new(|cx| {
                DocumentEditor::new(cx, &markdown)
                    .theme(self.theme)
                    .status_bar_visible(false)
                    .rounded_corners(false)
                    .toc_collapsed(true)
                    .toc_style(self.toc_style)
                    .content_width(self.content_width)
                    .title_editable(title_editable)
                    .title(storage::title(&path), cx)
            });
            let source = cx.new(|cx| {
                CodeCard::new(cx, "markdown", "")
                    .show_header(false)
                    .viewport()
                    .theme(self.theme)
            });
            let query = self.search.read(cx).value().trim().to_owned();
            let send_enabled = self.send_to_agent.is_some();
            editor.update(cx, |editor, cx| {
                editor.set_search_query(query.clone(), cx);
                editor.set_send_to_agent_enabled(send_enabled, cx);
            });
            source.update(cx, |source, cx| source.set_search_query(query, cx));
            let visual_subscription =
                cx.subscribe(&editor, move |this, _, event, cx| match event {
                    DocumentEvent::Changed(content) => this.changed(id, content.to_string(), cx),
                    DocumentEvent::TitleChanged(title) => {
                        let title = title.to_string();
                        let timer = cx
                            .background_executor()
                            .timer(std::time::Duration::from_millis(500));
                        let task = cx.spawn(async move |this, cx| {
                            timer.await;
                            let _ = this.update(cx, |this, cx| this.rename_title(id, &title, cx));
                        });
                        if let Some(doc) = this.documents.iter_mut().find(|doc| doc.id == id) {
                            doc.title_rename = Some(task);
                        }
                    }
                    DocumentEvent::Mermaid(event) => {
                        let toast = match event {
                            gpui_glint::components::MermaidEvent::SourceCopied(_) => {
                                Toast::new("已复制源码").kind(ToastKind::Success)
                            }
                            gpui_glint::components::MermaidEvent::PngExported(path) => {
                                Toast::new("已导出 PNG")
                                    .kind(ToastKind::Success)
                                    .description(path.display().to_string())
                            }
                            gpui_glint::components::MermaidEvent::ExportFailed(error) => {
                                Toast::new("导出失败")
                                    .kind(ToastKind::Error)
                                    .description(error.clone())
                            }
                        };
                        this.toasts.update(cx, |host, cx| {
                            host.push(toast, cx);
                        });
                    }
                    DocumentEvent::LinkActivated(url) => {
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                        }
                    }
                    DocumentEvent::ContentWidthChanged(width) => {
                        this.set_host_content_width(*width, cx);
                    }
                    DocumentEvent::TocStyleChanged(style) => {
                        this.set_host_toc_style(*style, cx);
                    }
                    DocumentEvent::SyncScrollToggled(enabled) => {
                        this.set_split_sync_scroll(*enabled, cx);
                    }
                    DocumentEvent::SectionCopied(title) => {
                        this.notice = format!("已复制本节：{title}");
                        this.toasts.update(cx, |host, cx| {
                            host.push(
                                Toast::new("已复制本节 Markdown")
                                    .kind(ToastKind::Success)
                                    .description(title.clone()),
                                cx,
                            );
                        });
                        cx.notify();
                    }
                    DocumentEvent::SendToAgent { title, content } => {
                        this.pending_agent_send = Some((title.to_string(), content.to_string()));
                        cx.notify();
                    }
                });
            let source_subscription = cx.subscribe(&source, move |this, _, event, cx| match event {
                CodeCardEvent::Changed(content) => {
                    this.changed(id, content.to_string(), cx);
                }
                CodeCardEvent::SyncScrollToggled(enabled) => {
                    this.set_split_sync_scroll(*enabled, cx);
                }
                _ => {}
            });
            let source_observer = cx.observe(&source, move |this, _, cx| {
                this.sync_split_scroll(id, true, cx);
            });
            let (line_count, char_count) = markdown_stats(&markdown);
            self.documents.push(OpenDoc {
                id,
                path: path.clone(),
                persistence: Arc::new(storage::SaveSession::new(saved)),
                autosave: None,
                preview_sync: None,
                markdown,
                line_count,
                char_count,
                editor,
                source,
                split_preview: None,
                mode: EditorMode::Visual,
                disk_conflict: false,
                _subscriptions: vec![visual_subscription, source_subscription, source_observer],
                title_rename: None,
            });
            self.refresh_modified(&path);
            self.touch_recent(path);
            self.active = Some(id);
            self.pending_reveal_tab.set(Some(id));
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    /// Opens a markdown file from anywhere on disk (the CLI path argument).
    /// Files outside the library stay outside it: they open in place and are
    /// not listed in the sidebar.
    fn open_external(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // Keep the user's spelling of the path for display; resolve only to
        // verify the file exists.
        let exists = path
            .canonicalize()
            .map(|resolved| resolved.is_file())
            .unwrap_or(false);
        if !exists {
            self.notice = format!("无法打开 {}：文件不存在", path.display());
            cx.notify();
            return;
        }
        self.open_path(path, cx);
    }

    fn active_doc_query(&self, cx: &gpui::App) -> String {
        if self.doc_search_open {
            self.doc_search.read(cx).value().to_owned()
        } else {
            self.search_query.clone()
        }
    }

    fn sync_doc_search(&mut self, reveal_first: bool, cx: &mut Context<Self>) {
        let query = self.active_doc_query(cx);
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            self.doc_search_match = None;
            return;
        };
        let editor = doc.editor.clone();
        let source = doc.source.clone();
        let split_preview = doc.split_preview.clone();
        let mode = doc.mode;
        editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
        source.update(cx, |source, cx| source.set_search_query(query.clone(), cx));
        if let Some(preview) = split_preview {
            preview.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
        }
        if query.is_empty() {
            self.doc_search_match = None;
        } else if mode != EditorMode::Visual {
            self.doc_search_match = source.update(cx, |source, cx| {
                let count = source.search_match_count();
                if count == 0 {
                    None
                } else if reveal_first {
                    source.reveal_search_match(0, cx).then_some((0, count))
                } else {
                    Some((0, count))
                }
            });
        } else {
            self.doc_search_match = editor.update(cx, |editor, cx| {
                let count = editor.search_match_count();
                if count == 0 {
                    None
                } else if reveal_first {
                    editor.reveal_search_match(0, cx).then_some((0, count))
                } else {
                    Some((0, count))
                }
            });
        }
        cx.notify();
    }

    fn step_doc_search(&mut self, previous: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let Some((current, count)) = self.doc_search_match else {
            return;
        };
        if count == 0 {
            return;
        }
        let next = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        if doc.mode != EditorMode::Visual {
            doc.source
                .update(cx, |source, cx| source.reveal_search_match(next, cx));
        } else {
            doc.editor
                .update(cx, |editor, cx| editor.reveal_search_match(next, cx));
        }
        self.doc_search_match = Some((next, count));
        cx.notify();
    }

    fn open_doc_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.is_none() {
            return;
        }
        self.doc_search_open = true;
        let focus = self.doc_search.focus_handle(cx);
        window.focus(&focus, cx);
        self.sync_doc_search(true, cx);
    }

    fn close_doc_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.doc_search_open = false;
        self.doc_search_match = None;
        self.sync_doc_search(false, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn refresh_search(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        self.search_matches.clear();
        let query = self.search_query.to_lowercase();
        if query.is_empty() {
            return;
        }
        let paths = self.recent.clone();
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let matches = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .filter(|path| {
                            storage::title(path).to_lowercase().contains(&query)
                                || fs::read_to_string(path)
                                    .is_ok_and(|s| s.to_lowercase().contains(&query))
                        })
                        .collect::<HashSet<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.search_matches = matches;
                cx.notify();
            });
        }));
    }

    fn changed(&mut self, id: u64, content: String, cx: &mut Context<Self>) {
        self.apply_document_change(id, content, true, false, cx);
    }

    fn changed_from_split_preview(&mut self, id: u64, content: String, cx: &mut Context<Self>) {
        self.apply_document_change(id, content, false, true, cx);
    }

    fn apply_document_change(
        &mut self,
        id: u64,
        content: String,
        sync_split_preview: bool,
        sync_source: bool,
        cx: &mut Context<Self>,
    ) {
        let mut live_preview = None;
        let mut live_source = None;
        let debounce_preview = content.len() >= 4096;
        let (line_count, char_count) = markdown_stats(&content);
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            if doc.markdown == content {
                return;
            }
            doc.markdown = content.clone();
            doc.line_count = line_count;
            doc.char_count = char_count;
            if sync_source {
                doc.preview_sync = None;
                live_source = Some(doc.source.clone());
            } else if sync_split_preview && doc.mode == EditorMode::Split {
                if debounce_preview {
                    doc.preview_sync = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(120))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(doc) = this.documents.iter().find(|d| d.id == id)
                                && doc.mode == EditorMode::Split
                                && let Some(preview) = &doc.split_preview
                            {
                                let markdown = doc.markdown.clone();
                                preview.update(cx, |editor, cx| {
                                    editor.sync_preview_markdown(&markdown, cx);
                                });
                            }
                        });
                    }));
                } else {
                    doc.preview_sync = None;
                    live_preview = doc.split_preview.clone();
                }
            }
            let revision = doc.persistence.advance();
            let persistence = doc.persistence.clone();
            let path = doc.path.clone();
            doc.autosave = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                let Ok(Some(source)) = this.update(cx, |this, _| {
                    this.documents
                        .iter()
                        .find(|doc| doc.id == id)
                        .map(|doc| doc.markdown.clone())
                }) else {
                    return;
                };
                let saved_path = path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { persistence.save(&path, &source, revision) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(true) => {
                            this.refresh_modified(&saved_path);
                            if let Some(doc) = this.documents.iter_mut().find(|d| d.id == id) {
                                doc.disk_conflict = false;
                            }
                            this.notice = "已保存到本机".into();
                        }
                        Ok(false) => return,
                        Err(error) => {
                            if let Some(doc) = this.documents.iter_mut().find(|d| d.id == id) {
                                doc.disk_conflict = true;
                            }
                            this.notice = format!("保存失败，改动仍在当前标签中：{error}")
                        }
                    }
                    cx.notify();
                });
            }));
        }
        if let Some(source) = live_source {
            source.update(cx, |editor, cx| editor.sync_content(content.clone(), cx));
        }
        if let Some(preview) = live_preview {
            preview.update(cx, |editor, cx| editor.sync_preview_markdown(&content, cx));
        }
        cx.notify();
    }

    // Explicit save/close/quit must flush the latest snapshot before proceeding.
    fn save(&mut self, id: u64) -> bool {
        let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) else {
            return true;
        };
        doc.autosave = None;
        let revision = doc.persistence.advance();
        let path = doc.path.clone();
        match doc.persistence.save(&doc.path, &doc.markdown, revision) {
            Ok(_) => {
                doc.disk_conflict = false;
                self.refresh_modified(&path);
                self.notice = "已保存到本机".into();
                true
            }
            Err(error) => {
                doc.disk_conflict = true;
                self.notice = format!("保存失败，改动仍在当前标签中：{error}");
                false
            }
        }
    }

    fn create_document(&mut self, cx: &mut Context<Self>) {
        match storage::create(&self.root, "未命名文档", "") {
            Ok(path) => {
                self.open_path(path, cx);
            }
            Err(error) => {
                self.notice = format!("新建失败：{error}");
                cx.notify();
            }
        }
    }

    fn delete_document(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !path.starts_with(&self.root) {
            self.remove_from_recent(path, cx);
            return;
        }
        if let Err(error) = storage::delete(path) {
            let message = format!("删除失败：{error}");
            self.notice = message.clone();
            self.toasts.update(cx, |host, cx| {
                host.push(
                    Toast::new("删除失败")
                        .kind(ToastKind::Error)
                        .description(error.to_string()),
                    cx,
                );
            });
            cx.notify();
            return;
        }
        if let Some(index) = self.documents.iter().position(|d| d.path == path) {
            let removed = self.documents.remove(index);
            if self.active == Some(removed.id) {
                self.active = self
                    .documents
                    .get(index.min(self.documents.len().saturating_sub(1)))
                    .map(|d| d.id);
            }
        }
        self.recent.retain(|p| p != path);
        self.pinned.retain(|p| p != path);
        self.modified.remove(path);
        self.refresh_search(cx);
        self.persist_session_async(cx);
        self.notice = "已删除文档".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已删除文档").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    fn remove_from_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(id) = self.documents.iter().find(|d| d.path == path).map(|d| d.id) {
            self.close_document(id, cx);
        }
        self.recent.retain(|p| p != path);
        self.pinned.retain(|p| p != path);
        self.modified.remove(path);
        self.refresh_search(cx);
        self.persist_session_async(cx);
        self.notice = "已从最近列表移除".into();
        cx.notify();
    }

    fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(index) = self.pinned.iter().position(|p| p == path) {
            self.pinned.remove(index);
            self.notice = "已取消置顶".into();
        } else {
            self.pinned.insert(0, path.to_path_buf());
            self.notice = "已置顶文档".into();
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    fn reload_document(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == id) else {
            return;
        };
        let path = self.documents[index].path.clone();
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) => {
                self.notice = format!("重新加载失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("重新加载失败")
                            .kind(ToastKind::Error)
                            .description(error.to_string()),
                        cx,
                    );
                });
                cx.notify();
                return;
            }
        };
        storage::clear_recovery(&path);
        let (line_count, char_count) = markdown_stats(&source);
        let doc = &mut self.documents[index];
        doc.autosave = None;
        doc.preview_sync = None;
        doc.persistence = Arc::new(storage::SaveSession::new(source.clone()));
        doc.markdown = source.clone();
        doc.line_count = line_count;
        doc.char_count = char_count;
        doc.disk_conflict = false;
        doc.editor
            .update(cx, |editor, cx| editor.set_markdown(&source, cx));
        doc.source
            .update(cx, |card, cx| card.sync_content(source.clone(), cx));
        if let Some(preview) = &doc.split_preview {
            preview.update(cx, |editor, cx| editor.sync_preview_markdown(&source, cx));
        }
        self.refresh_modified(&path);
        self.refresh_search(cx);
        self.notice = "已从磁盘重新加载".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已从磁盘重新加载").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    fn focus_active_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active)
            && doc.mode == EditorMode::Visual
        {
            doc.editor
                .update(cx, |editor, cx| editor.focus_title(window, cx));
        }
    }

    pub fn set_send_to_agent(&mut self, handler: SendToAgentHandler) {
        self.send_to_agent = Some(handler);
    }

    pub fn set_register_default_app(&mut self, handler: RegisterDefaultAppHandler) {
        self.register_default_app = Some(handler);
    }

    fn refresh_modified(&mut self, path: &Path) {
        match fs::metadata(path).and_then(|meta| meta.modified()) {
            Ok(time) => {
                self.modified.insert(path.to_path_buf(), time);
            }
            Err(_) => {
                self.modified.remove(path);
            }
        }
    }

    fn document_markdown(&self, path: &Path) -> Result<String, String> {
        if let Some(doc) = self.documents.iter().find(|d| d.path == path) {
            return Ok(doc.markdown.clone());
        }
        fs::read_to_string(path).map_err(|error| error.to_string())
    }

    fn copy_document_markdown(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.document_markdown(path) {
            Ok(content) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(content));
                self.notice = "已复制 Markdown".into();
                self.toasts.update(cx, |host, cx| {
                    host.push(Toast::new("已复制 Markdown").kind(ToastKind::Success), cx);
                });
            }
            Err(error) => {
                self.notice = format!("复制失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("复制失败")
                            .kind(ToastKind::Error)
                            .description(error),
                        cx,
                    );
                });
            }
        }
        cx.notify();
    }

    fn copy_document_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            path.to_string_lossy().into_owned(),
        ));
        self.notice = "已复制路径".into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new("已复制路径").kind(ToastKind::Success), cx);
        });
        cx.notify();
    }

    fn send_path_to_agent(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handler) = self.send_to_agent.clone() else {
            return;
        };
        match self.document_markdown(path) {
            Ok(content) => {
                let title = storage::title(path);
                window.defer(cx, move |window, cx| handler(title, content, window, cx));
            }
            Err(error) => {
                self.notice = format!("读取文档失败：{error}");
                self.toasts.update(cx, |host, cx| {
                    host.push(
                        Toast::new("读取文档失败")
                            .kind(ToastKind::Error)
                            .description(error),
                        cx,
                    );
                });
                cx.notify();
            }
        }
    }

    fn rename_document_at(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path(path, cx);
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            doc.mode = EditorMode::Visual;
            doc.editor
                .update(cx, |editor, cx| editor.focus_title(window, cx));
        }
        cx.notify();
    }

    fn sidebar_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.sidebar_menu.as_ref()?;
        let path = state.path.clone();
        let is_workspace = path.starts_with(&self.root);
        let reveal_label = if cfg!(target_os = "macos") {
            "在访达中显示"
        } else if cfg!(target_os = "windows") {
            "在文件资源管理器中显示"
        } else {
            "在文件管理器中显示"
        };
        let open_path = path.clone();
        let pin_path = path.clone();
        let rename_path = path.clone();
        let copy_path = path.clone();
        let copy_file_path = path.clone();
        let send_path = path.clone();
        let reveal_path = path.clone();
        let remove_path = path.clone();
        let is_pinned = self.pinned.iter().any(|p| p == &path);
        let confirm_delete = state.confirm_delete;
        let can_send = self.send_to_agent.is_some();
        let menu =
            context_menu_surface_with_preferences("markdown-sidebar-menu", self.theme, 196., cx)
                .debug_selector(|| "markdown-sidebar-menu".into())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.sidebar_menu = None;
                    cx.notify();
                }))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    MenuItem::new("sidebar-menu-open", "打开")
                        .icon(Icon::Text)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar_menu = None;
                            this.open_path(open_path.clone(), cx);
                        })),
                )
                .child(
                    MenuItem::new(
                        "sidebar-menu-pin",
                        if is_pinned {
                            "取消置顶"
                        } else {
                            "置顶文档"
                        },
                    )
                    .icon(Icon::Star)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "sidebar-menu-pin".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        this.toggle_pin(&pin_path, cx);
                    })),
                )
                .when(is_workspace, |menu| {
                    menu.child(
                        MenuItem::new("sidebar-menu-rename", "重命名")
                            .icon(Icon::Pencil)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.sidebar_menu = None;
                                this.rename_document_at(rename_path.clone(), window, cx);
                            })),
                    )
                })
                .child(
                    MenuItem::new("sidebar-menu-copy", "复制 Markdown")
                        .icon(Icon::Copy)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar_menu = None;
                            this.copy_document_markdown(&copy_path, cx);
                        })),
                )
                .child(
                    MenuItem::new("sidebar-menu-copy-path", "复制路径")
                        .icon(Icon::Copy)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "sidebar-menu-copy-path".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar_menu = None;
                            this.copy_document_path(&copy_file_path, cx);
                        })),
                )
                .when(can_send, |menu| {
                    menu.child(
                        MenuItem::new("sidebar-menu-send", "发给 Agent")
                            .icon(Icon::Sparkles)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "sidebar-menu-send-to-agent".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.sidebar_menu = None;
                                this.send_path_to_agent(&send_path, window, cx);
                            })),
                    )
                })
                .child(menu_separator(self.theme))
                .child(
                    MenuItem::new("sidebar-menu-reveal", reveal_label)
                        .icon(Icon::FolderOpen)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar_menu = None;
                            cx.reveal_path(&reveal_path);
                            cx.notify();
                        })),
                )
                .child(menu_separator(self.theme))
                .child(if is_workspace {
                    MenuItem::new(
                        "sidebar-menu-delete",
                        if confirm_delete {
                            "确认删除？"
                        } else {
                            "删除文档"
                        },
                    )
                    .icon(Icon::Trash)
                    .theme(self.theme)
                    .render()
                    .when(confirm_delete, |row| {
                        let p = self.theme.palette();
                        row.bg(rgb(if self.theme.is_dark() {
                            0x492b2d
                        } else {
                            0xffe9e7
                        }))
                        .text_color(rgb(p.text))
                    })
                    .debug_selector(|| "sidebar-menu-delete".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = this.sidebar_menu.as_mut()
                            && !menu.confirm_delete
                        {
                            menu.confirm_delete = true;
                            cx.notify();
                            return;
                        }
                        this.sidebar_menu = None;
                        this.delete_document(&remove_path, cx);
                    }))
                } else {
                    MenuItem::new("sidebar-menu-remove", "从列表移除")
                        .icon(Icon::Close)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "sidebar-menu-remove".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar_menu = None;
                            this.remove_from_recent(&remove_path, cx);
                        }))
                });
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    fn tab_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.tab_menu.as_ref()?;
        let anchor_id = state.doc_id;
        let anchor_index = self.documents.iter().position(|d| d.id == anchor_id)?;
        let has_left = anchor_index > 0;
        let has_right = anchor_index + 1 < self.documents.len();
        let has_others = self.documents.len() > 1;
        let menu = context_menu_surface_with_preferences("markdown-tab-menu", self.theme, 168., cx)
            .debug_selector(|| "markdown-tab-menu".into())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tab_menu = None;
                cx.notify();
            }))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                MenuItem::new("tab-menu-close", "关闭当前")
                    .icon(Icon::Close)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "tab-menu-close".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab_menu = None;
                        this.close_document(anchor_id, cx);
                    })),
            )
            .child(menu_separator(self.theme))
            .child(
                MenuItem::new("tab-menu-close-left", "关闭左侧")
                    .icon(Icon::ArrowLeft)
                    .disabled(!has_left)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "tab-menu-close-left".into())
                    .when(has_left, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.tab_menu = None;
                            this.close_documents_to_left(anchor_id, cx);
                        }))
                    }),
            )
            .child(
                MenuItem::new("tab-menu-close-right", "关闭右侧")
                    .icon(Icon::ChevronRight)
                    .disabled(!has_right)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "tab-menu-close-right".into())
                    .when(has_right, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.tab_menu = None;
                            this.close_documents_to_right(anchor_id, cx);
                        }))
                    }),
            )
            .child(
                MenuItem::new("tab-menu-close-others", "关闭其他")
                    .icon(Icon::Close)
                    .disabled(!has_others)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "tab-menu-close-others".into())
                    .when(has_others, |item| {
                        item.on_click(cx.listener(move |this, _, _, cx| {
                            this.tab_menu = None;
                            this.close_other_documents(anchor_id, cx);
                        }))
                    }),
            );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    fn tabs_overflow_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let pos = self.tabs_overflow_menu?;
        let mut menu =
            context_menu_surface_with_preferences("markdown-tabs-overflow-menu", self.theme, 224., cx)
                .debug_selector(|| "markdown-tabs-overflow-menu".into())
                .max_h(px(320.))
                .overflow_y_scroll()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tabs_overflow_menu = None;
                    cx.notify();
                }))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (idx, doc) in self.documents.iter().enumerate() {
            let doc_id = doc.id;
            let is_active = self.active == Some(doc_id);
            let title = storage::title(&doc.path);
            menu = menu.child(
                MenuItem::new(("tabs-overflow-item", doc_id), title)
                    .icon(if is_active {
                        Icon::CheckCircle
                    } else {
                        Icon::Text
                    })
                    .theme(self.theme)
                    .render()
                    .debug_selector(move || format!("tabs-overflow-item:{idx}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tabs_overflow_menu = None;
                        this.activate_document(doc_id, cx);
                    })),
            );
        }
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    fn animate_tabs_scroll_to(&mut self, target_x: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
        let target_x = target_x.clamp(-max_x, 0.);
        let start_x = f32::from(self.tabs_scroll.offset().x);
        if (target_x - start_x).abs() < 0.5 {
            self.tabs_scroll_anim = None;
            self.tabs_scroll.set_offset(gpui::point(px(target_x), px(0.)));
            cx.notify();
            return;
        }
        let duration = std::time::Duration::from_millis(180);
        let frame = std::time::Duration::from_millis(16);
        let started = std::time::Instant::now();
        self.tabs_scroll_anim = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(frame).await;
                let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
                let eased = 1.0 - (1.0 - progress).powi(3);
                let next_x = start_x + (target_x - start_x) * eased;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let max_now = f32::from(this.tabs_scroll.max_offset().x).max(0.);
                        let clamped = next_x.clamp(-max_now, 0.);
                        this.tabs_scroll.set_offset(gpui::point(px(clamped), px(0.)));
                        if progress >= 1.0 {
                            this.tabs_scroll_anim = None;
                        }
                        cx.notify();
                        progress < 1.0
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn scroll_tabs_by_step(&mut self, direction: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
        if max_x <= 1.0 {
            return;
        }
        let viewport_w = f32::from(self.tabs_scroll.bounds().size.width).max(160.);
        let step = (viewport_w * 0.72).clamp(140., 420.);
        let cur_x = f32::from(self.tabs_scroll.offset().x);
        let mut target = (cur_x + direction * step).clamp(-max_x, 0.);
        if target > -28. {
            target = 0.;
        } else if target < -(max_x - 28.) {
            target = -max_x;
        }
        self.animate_tabs_scroll_to(target, cx);
    }

    fn activate_document(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.documents.iter().any(|d| d.id == id) {
            return;
        }
        self.pending_reveal_tab.set(Some(id));
        if self.active == Some(id) {
            cx.notify();
            return;
        }
        self.active = Some(id);
        if self.doc_search_open {
            self.sync_doc_search(false, cx);
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    fn close_document(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.save(id) {
            cx.notify();
            return;
        }
        if let Some(index) = self.documents.iter().position(|d| d.id == id) {
            self.documents.remove(index);
            if self.active == Some(id) {
                self.active = self
                    .documents
                    .get(index.min(self.documents.len().saturating_sub(1)))
                    .map(|d| d.id);
            }
        }
        self.refresh_search(cx);
        self.persist_session();
        cx.notify();
    }

    fn close_documents(&mut self, ids: Vec<u64>, fallback_active: Option<u64>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let mut closed_any = false;
        for id in ids {
            if !self.save(id) {
                continue;
            }
            if let Some(index) = self.documents.iter().position(|d| d.id == id) {
                self.documents.remove(index);
                closed_any = true;
            }
        }
        if let Some(active) = self.active
            && !self.documents.iter().any(|d| d.id == active)
        {
            self.active = fallback_active
                .filter(|id| self.documents.iter().any(|d| d.id == *id))
                .or_else(|| self.documents.last().map(|d| d.id));
        }
        if closed_any {
            if self.doc_search_open {
                self.sync_doc_search(false, cx);
            }
            self.refresh_search(cx);
            self.persist_session();
        }
        cx.notify();
    }

    fn close_documents_to_left(&mut self, anchor_id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == anchor_id) else {
            return;
        };
        let ids: Vec<u64> = self.documents[..index].iter().map(|d| d.id).collect();
        self.close_documents(ids, Some(anchor_id), cx);
    }

    fn close_documents_to_right(&mut self, anchor_id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == anchor_id) else {
            return;
        };
        let ids: Vec<u64> = self.documents[index + 1..].iter().map(|d| d.id).collect();
        self.close_documents(ids, Some(anchor_id), cx);
    }

    fn close_other_documents(&mut self, keep_id: u64, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .documents
            .iter()
            .filter(|d| d.id != keep_id)
            .map(|d| d.id)
            .collect();
        self.close_documents(ids, Some(keep_id), cx);
        if self.documents.iter().any(|d| d.id == keep_id) {
            self.active = Some(keep_id);
            self.persist_session_async(cx);
            cx.notify();
        }
    }

    fn rename_title(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        if !self.save(id) {
            cx.notify();
            return;
        }
        let mut renamed_paths = None;
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            if !doc.path.starts_with(&self.root) {
                return;
            }
            match storage::rename(&doc.path, name) {
                Ok(path) => {
                    let old_path = doc.path.clone();
                    if let Some(recent) = self.recent.iter_mut().find(|recent| **recent == doc.path)
                    {
                        *recent = path.clone();
                    }
                    if let Some(pinned) = self.pinned.iter_mut().find(|pinned| **pinned == doc.path)
                    {
                        *pinned = path.clone();
                    }
                    doc.path = path.clone();
                    doc.editor.update(cx, |editor, cx| {
                        editor.set_title(storage::title(&doc.path), cx)
                    });
                    renamed_paths = Some((old_path, path));
                    self.notice = "文档已重命名".into();
                }
                Err(error) => {
                    self.notice = format!("重命名失败：{error}");
                    doc.editor.update(cx, |editor, cx| {
                        editor.set_title(storage::title(&doc.path), cx)
                    });
                    self.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("重命名失败")
                                .kind(ToastKind::Error)
                                .description(error.to_string()),
                            cx,
                        );
                    });
                }
            }
        }
        if let Some((old_path, new_path)) = renamed_paths {
            self.modified.remove(&old_path);
            self.refresh_modified(&new_path);
        }
        self.refresh_search(cx);
        self.persist_session();
        cx.notify();
    }

    fn open_local_documents(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("打开本地 Markdown 文件（原地编辑）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            if !path.extension().is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("md")
                                    || ext.eq_ignore_ascii_case("markdown")
                            }) {
                                this.notice = "请选择 .md 或 .markdown 格式的文档".into();
                                continue;
                            }
                            this.open_external(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("打开文件选择器失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_documents(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("导入 Markdown 文档（保留原文件）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            if !path.extension().is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("md")
                                    || ext.eq_ignore_ascii_case("markdown")
                            }) {
                                this.notice = "请选择 .md 或 .markdown 格式的文档".into();
                                continue;
                            }
                            let result = fs::read_to_string(&path).and_then(|source| {
                                storage::create(&this.root, &storage::title(&path), &source)
                            });
                            match result {
                                Ok(copy) => {
                                    this.open_path(copy, cx);
                                    this.notice = "已导入副本，原文件保留".into();
                                }
                                Err(error) => {
                                    this.notice = format!("导入 {} 失败：{error}", path.display())
                                }
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("打开文件选择器失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_document(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let name = doc.path.file_name().unwrap().to_string_lossy().into_owned();
        let content = doc.markdown.clone();
        let picker = cx.prompt_for_new_path(&self.root, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(path))) => {
                        if this.documents.iter().any(|d| d.path == path) {
                            this.notice = "请选择文档库以外的位置或其他文件名导出".into();
                        } else {
                            this.notice = match storage::atomic_write(&path, &content) {
                                Ok(()) => format!("已导出到 {}", path.display()),
                                Err(error) => format!("导出失败：{error}"),
                            };
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("导出失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_html_document(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) else {
            return;
        };
        let title = storage::title(&doc.path);
        let html_name = format!("{title}.html");
        let html = DocumentEditor::export_standalone_html(&title, &doc.markdown);
        let picker = cx.prompt_for_new_path(&self.root, Some(&html_name));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(path))) => match storage::atomic_write(&path, &html) {
                        Ok(()) => {
                            let display = path.display().to_string();
                            this.notice = format!("已导出 HTML 到 {display}");
                            this.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("已导出 HTML")
                                        .kind(ToastKind::Success)
                                        .description(display),
                                    cx,
                                );
                            });
                        }
                        Err(error) => {
                            this.notice = format!("导出 HTML 失败：{error}");
                            this.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("导出 HTML 失败")
                                        .kind(ToastKind::Error)
                                        .description(error.to_string()),
                                    cx,
                                );
                            });
                        }
                    },
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.notice = format!("导出 HTML 失败：{error}"),
                    Err(error) => this.notice = format!("文件选择器异常：{error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_dropped_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut opened = 0usize;
        for path in paths {
            if path.is_file()
                && path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                })
            {
                self.open_external(path.clone(), cx);
                opened += 1;
            }
        }
        if opened == 0 {
            self.notice = "请拖入 .md 或 .markdown 格式的文档".into();
            self.toasts.update(cx, |host, cx| {
                host.push(
                    Toast::new("无法打开拖入的文件")
                        .kind(ToastKind::Warning)
                        .description("仅支持 .md 或 .markdown 文件"),
                    cx,
                );
            });
            cx.notify();
        }
    }

    fn sync_split_scroll(&mut self, doc_id: u64, from_source: bool, cx: &mut Context<Self>) {
        if !self.split_sync_scroll || self.active != Some(doc_id) {
            return;
        }
        let Some(doc) = self.documents.iter().find(|d| d.id == doc_id) else {
            return;
        };
        if doc.mode != EditorMode::Split {
            return;
        }
        let Some(preview) = doc.split_preview.clone() else {
            return;
        };
        let source = doc.source.clone();
        let src_ratio = source.read(cx).scroll_ratio_y();
        let prev_ratio = preview.read(cx).scroll_ratio_y();
        let src_headings = source_heading_ratios(&doc.markdown);
        let prev_headings = preview.read(cx).heading_anchor_ratios();
        let anchors: Vec<(f32, f32)> = if !src_headings.is_empty()
            && src_headings.len() == prev_headings.len()
        {
            src_headings
                .into_iter()
                .zip(prev_headings.into_iter().map(|(_, r)| r))
                .collect()
        } else {
            Vec::new()
        };
        if self.split_sync_doc_id.get() != Some(doc_id) {
            self.split_sync_doc_id.set(Some(doc_id));
            self.split_last_source_ratio.set(src_ratio);
            self.split_last_preview_ratio.set(prev_ratio);
        }
        if from_source {
            if (src_ratio - self.split_last_source_ratio.get()).abs() <= 0.001 {
                return;
            }
            self.split_last_source_ratio.set(src_ratio);
            let target = interpolate_anchor_ratio(src_ratio, &anchors, true);
            let actual = preview.update(cx, |editor, cx| {
                editor.set_scroll_ratio_y(target, cx);
                editor.scroll_ratio_y()
            });
            self.split_last_preview_ratio.set(actual);
        } else {
            if (prev_ratio - self.split_last_preview_ratio.get()).abs() <= 0.001 {
                return;
            }
            self.split_last_preview_ratio.set(prev_ratio);
            let target = interpolate_anchor_ratio(prev_ratio, &anchors, false);
            let actual = source.update(cx, |source, cx| {
                source.set_scroll_ratio_y(target, cx);
                source.scroll_ratio_y()
            });
            self.split_last_source_ratio.set(actual);
        }
    }

    pub fn set_split_sync_scroll(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.split_sync_scroll == enabled {
            return;
        }
        self.split_sync_scroll = enabled;
        for doc in &self.documents {
            if doc.mode == EditorMode::Split {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(Some(enabled), cx);
                });
                if let Some(preview) = &doc.split_preview {
                    preview.update(cx, |editor, cx| {
                        editor.set_split_sync_scroll(Some(enabled), cx);
                    });
                }
            }
        }
        if enabled
            && let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active)
            && doc.mode == EditorMode::Split
            && let Some(preview) = &doc.split_preview
        {
            let ratio = doc.source.read(cx).scroll_ratio_y();
            let actual = preview.update(cx, |editor, cx| {
                editor.set_scroll_ratio_y(ratio, cx);
                editor.scroll_ratio_y()
            });
            self.split_sync_doc_id.set(Some(doc.id));
            self.split_last_source_ratio.set(ratio);
            self.split_last_preview_ratio.set(actual);
        }
        self.toasts.update(cx, |host, cx| {
            host.push(
                Toast::new(if enabled {
                    "已开启分屏同步滚动"
                } else {
                    "已关闭分屏同步滚动"
                }),
                cx,
            );
        });
        cx.notify();
    }

    fn set_editor_mode(&mut self, mode: EditorMode, cx: &mut Context<Self>) {
        let theme = self.theme;
        let query = self.active_doc_query(cx);
        let sync_scroll = self.split_sync_scroll;
        let mut new_split_preview: Option<(u64, Entity<DocumentEditor>)> = None;
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            if doc.mode == mode {
                return;
            }
            if doc.mode == EditorMode::Visual {
                if doc.source.read(cx).content() != doc.markdown {
                    doc.source.update(cx, |source, cx| {
                        source.sync_content(doc.markdown.clone(), cx)
                    });
                }
            } else if mode == EditorMode::Visual && doc.editor.read(cx).markdown() != doc.markdown {
                doc.editor
                    .update(cx, |editor, cx| editor.set_markdown(&doc.markdown, cx));
            }
            if mode == EditorMode::Split {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(Some(sync_scroll), cx);
                });
                if let Some(preview) = &doc.split_preview {
                    preview.update(cx, |editor, cx| {
                        editor.sync_preview_markdown(&doc.markdown, cx);
                        editor.set_theme(theme, cx);
                        editor.set_search_query(query, cx);
                        editor.set_split_sync_scroll(Some(sync_scroll), cx);
                    });
                } else {
                    let markdown = doc.markdown.clone();
                    let send_enabled = self.send_to_agent.is_some();
                    let preview = cx.new(|cx| {
                        let mut editor =
                            DocumentEditor::virtualized_preview(cx, &markdown).theme(theme);
                        editor.set_preview(false, cx);
                        editor.set_split_sync_scroll(Some(sync_scroll), cx);
                        editor.set_send_to_agent_enabled(send_enabled, cx);
                        if !query.is_empty() {
                            editor.set_search_query(query, cx);
                        }
                        editor
                    });
                    new_split_preview = Some((doc.id, preview.clone()));
                    doc.split_preview = Some(preview);
                }
            } else {
                doc.source.update(cx, |source, cx| {
                    source.set_split_sync_scroll(None, cx);
                });
            }
            doc.mode = mode;
        }
        if let Some((doc_id, preview)) = new_split_preview {
            let preview_subscription = cx.subscribe(&preview, move |this, _, event, cx| match event {
                DocumentEvent::Changed(content) => {
                    this.changed_from_split_preview(doc_id, content.to_string(), cx);
                }
                DocumentEvent::Mermaid(event) => {
                    let toast = match event {
                        gpui_glint::components::MermaidEvent::SourceCopied(_) => {
                            Toast::new("已复制源码").kind(ToastKind::Success)
                        }
                        gpui_glint::components::MermaidEvent::PngExported(path) => {
                            Toast::new("已导出 PNG")
                                .kind(ToastKind::Success)
                                .description(path.display().to_string())
                        }
                        gpui_glint::components::MermaidEvent::ExportFailed(error) => {
                            Toast::new("导出失败")
                                .kind(ToastKind::Error)
                                .description(error.clone())
                        }
                    };
                    this.toasts.update(cx, |host, cx| {
                        host.push(toast, cx);
                    });
                }
                DocumentEvent::LinkActivated(url) => {
                    if url.starts_with("https://") || url.starts_with("http://") {
                        cx.open_url(url);
                    }
                }
                DocumentEvent::ContentWidthChanged(width) => {
                    this.set_host_content_width(*width, cx);
                }
                DocumentEvent::TocStyleChanged(style) => {
                    this.set_host_toc_style(*style, cx);
                }
                DocumentEvent::SyncScrollToggled(enabled) => {
                    this.set_split_sync_scroll(*enabled, cx);
                }
                DocumentEvent::SectionCopied(title) => {
                    this.notice = format!("已复制本节：{title}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("已复制本节 Markdown")
                                .kind(ToastKind::Success)
                                .description(title.clone()),
                            cx,
                        );
                    });
                    cx.notify();
                }
                DocumentEvent::SendToAgent { title, content } => {
                    this.pending_agent_send = Some((title.to_string(), content.to_string()));
                    cx.notify();
                }
                _ => {}
            });
            let preview_observer = cx.observe(&preview, move |this, _, cx| {
                this.sync_split_scroll(doc_id, false, cx);
            });
            if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                doc._subscriptions.push(preview_subscription);
                doc._subscriptions.push(preview_observer);
            }
        }
        self.split_sync_doc_id.set(None);
        cx.notify();
    }

    fn set_editor_mode_and_focus(
        &mut self,
        mode: EditorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_editor_mode(mode, cx);
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
            if doc.mode == EditorMode::Visual {
                doc.editor.update(cx, |editor, cx| editor.focus(window, cx));
            } else {
                let focus = doc.source.focus_handle(cx);
                window.focus(&focus, cx);
            }
        }
    }

    fn toggle_source_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self
            .documents
            .iter()
            .find(|d| Some(d.id) == self.active)
            .map(|doc| match doc.mode {
                EditorMode::Visual => EditorMode::Source,
                EditorMode::Source => EditorMode::Split,
                EditorMode::Split => EditorMode::Visual,
            });
        if let Some(mode) = next {
            self.set_editor_mode_and_focus(mode, window, cx);
        }
    }

    fn menu_action(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            "新建文档" => {
                self.create_document(cx);
                self.focus_active_title(window, cx);
            }
            "打开 Markdown…" => self.open_local_documents(cx),
            "导入副本到工作区…" => self.import_documents(cx),
            "打开文档库" => cx.reveal_path(&self.root),
            "设为 .md 默认打开方式" => {
                if let Some(handler) = self.register_default_app.clone() {
                    match handler(window, cx) {
                        Ok(msg) => {
                            self.notice = msg.clone();
                            self.toasts.update(cx, |host, cx| {
                                host.push(Toast::new(msg).kind(ToastKind::Success), cx);
                            });
                        }
                        Err(err) => {
                            self.notice = err.clone();
                            self.toasts.update(cx, |host, cx| {
                                host.push(
                                    Toast::new("关联失败")
                                        .kind(ToastKind::Error)
                                        .description(err),
                                    cx,
                                );
                            });
                        }
                    }
                }
            }
            "从磁盘重新加载" => {
                if let Some(id) = self.active {
                    self.reload_document(id, cx);
                }
            }
            "导出 Markdown…" => self.export_document(cx),
            "导出为 HTML…" => self.export_html_document(cx),
            "关闭文档" => {
                if let Some(id) = self.active {
                    self.close_document(id, cx);
                }
            }
            "保存" => {
                if let Some(id) = self.active {
                    self.save(id);
                }
            }
            "复制 Markdown" => {
                if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(doc.markdown.clone()));
                    self.notice = "已复制 Markdown".into();
                }
            }
            _ => {
                if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
                    doc.editor.update(cx, |editor, cx| match action {
                        "撤销" => editor.undo(cx),
                        "重做" => editor.redo(cx),
                        "完成编辑" => editor.finish_editing(cx),
                        "预览" | "返回编辑" => editor.set_preview(!editor.is_preview(), cx),
                        _ => {}
                    });
                }
            }
        }
        cx.notify();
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


mod render;
#[cfg(test)]
mod tests;
