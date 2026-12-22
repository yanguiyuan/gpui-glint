use crate::storage;
use gpui::{
    App, AppContext, Context, Entity, Focusable, FontWeight, PathPromptOptions, Subscription,
    Window, div, prelude::*, px, rgb, rgba,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, CodeCard, CodeCardEvent, DocumentEditor,
        DocumentEvent, DocumentTocStyle, DropdownGroup, DropdownItem, GroupedDropdown, Icon,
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
            storage::create(&root, "示例文档", include_str!("welcome.md"))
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
                    DocumentEvent::ContentWidthChanged(_) => {}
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

impl Render for MarkdownWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((title, content)) = self.pending_agent_send.take()
            && let Some(handler) = self.send_to_agent.clone()
        {
            window.defer(cx, move |window, cx| handler(title, content, window, cx));
        }
        self.toasts
            .update(cx, |host, cx| host.set_theme(self.theme, cx));
        let p = self.theme.palette();
        let active_doc = self.documents.iter().find(|d| Some(d.id) == self.active);
        let title = active_doc
            .map(|d| storage::title(&d.path))
            .unwrap_or_else(|| "文档工作区".into());
        window.set_window_title(&format!("{title} — Glint Markdown"));
        let editor_mode = active_doc.map(|d| d.mode).unwrap_or_default();
        let visual_mode = editor_mode == EditorMode::Visual;
        let preview = active_doc.is_some_and(|d| d.editor.read(cx).is_preview());
        let active_path = active_doc.map(|d| d.path.clone());
        let has_document = active_path.is_some();
        let can_send = self.send_to_agent.is_some();
        let mut workspace_group = DropdownGroup::new("工作区")
            .item(DropdownItem::new("新建文档").icon(Icon::Plus))
            .item(DropdownItem::new("打开 Markdown…").icon(Icon::Folders))
            .item(DropdownItem::new("导入副本到工作区…").icon(Icon::Upload))
            .item(DropdownItem::new("打开文档库").icon(Icon::FolderOpen));
        if self.register_default_app.is_some() {
            workspace_group =
                workspace_group.item(DropdownItem::new("设为 .md 默认打开方式").icon(Icon::Settings));
        }
        let mut groups = vec![workspace_group];
        if has_document {
            groups.push(
                DropdownGroup::new("当前文档")
                    .item(DropdownItem::new("保存").icon(Icon::CheckCircle))
                    .item(DropdownItem::new("从磁盘重新加载").icon(Icon::Refresh))
                    .item(DropdownItem::new("复制 Markdown").icon(Icon::Copy))
                    .item(DropdownItem::new("导出 Markdown…").icon(Icon::Download))
                    .item(DropdownItem::new("导出为 HTML…").icon(Icon::Download))
                    .item(DropdownItem::new("关闭文档").icon(Icon::Close)),
            );
            if visual_mode {
                groups.push(
                    DropdownGroup::new("编辑")
                        .item(DropdownItem::new("撤销").icon(Icon::ArrowLeft))
                        .item(DropdownItem::new("重做").icon(Icon::ChevronRight))
                        .item(DropdownItem::new("完成编辑").icon(Icon::CheckCircle))
                        .item(
                            DropdownItem::new(if preview { "返回编辑" } else { "预览" })
                                .icon(Icon::Eye),
                        ),
                );
            }
        }
        self.more_menu
            .update(cx, |menu, cx| menu.set_groups(groups, cx));
        let workspace = cx.entity();
        let hosted = self.shell.is_some();
        let mut topbar = div()
            .size_full()
            .pl(px(if hosted {
                0.
            } else if cfg!(target_os = "macos") {
                84.
            } else {
                16.
            }))
            .pr_4()
            .flex()
            .items_center()
            .gap_3()
            .text_size(px(12.))
            .text_color(rgb(p.text_muted));
        if !hosted {
            topbar = topbar
                .child(div().size(px(8.)).rounded(px(3.)).bg(rgb(p.accent)))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child("GLINT MARKDOWN"),
                );
        }
        let external_active = active_doc.is_some_and(|doc| !doc.path.starts_with(&self.root));
        let location_label = if external_active {
            active_doc
                .map(|doc| display_path(&doc.path))
                .unwrap_or_default()
        } else {
            "本机工作区".to_owned()
        };
        let reveal_target = if external_active {
            active_path.clone().unwrap_or_else(|| self.root.clone())
        } else {
            self.root.clone()
        };
        let reveal_tooltip = if external_active {
            let path_text = active_doc
                .map(|doc| display_path(&doc.path))
                .unwrap_or_default();
            if cfg!(target_os = "macos") {
                format!("在访达中显示：{path_text}")
            } else if cfg!(target_os = "windows") {
                format!("在文件资源管理器中显示：{path_text}")
            } else {
                format!("在文件管理器中显示：{path_text}")
            }
        } else if cfg!(target_os = "macos") {
            "在访达中显示本机工作区".to_owned()
        } else if cfg!(target_os = "windows") {
            "在文件资源管理器中显示本机工作区".to_owned()
        } else {
            "在文件管理器中显示本机工作区".to_owned()
        };
        let search_open = self.doc_search_open;
        let disk_conflict = active_doc.is_some_and(|d| d.disk_conflict);
        let active_id = active_doc.map(|d| d.id);
        let has_tabs = !self.documents.is_empty();
        let is_jb_dark = self.theme == ThemePreset::JetBrainsDark;
        let topbar = topbar
            .child(
                Tooltip::new(
                    div()
                        .id("markdown-toggle-sidebar")
                        .size(px(28.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_visible = !this.sidebar_visible;
                            this.persist_session_async(cx);
                            cx.notify();
                        }))
                        .child(Icon::Sidebar.render(18.).text_color(rgb(p.text_muted))),
                    if self.sidebar_visible {
                        "收起文档列表"
                    } else {
                        "展开文档列表"
                    },
                )
                .theme(self.theme)
                .render(cx),
            )
            .child(
                Tooltip::new(
                    div()
                        .id("markdown-reveal-location")
                        .flex_shrink_0()
                        .when(has_tabs, |el| {
                            el.size(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .child(Icon::FolderOpen.render(14.).text_color(rgb(p.text_muted)))
                        })
                        .when(!has_tabs, |el| {
                            el.min_w_0()
                                .max_w(px(240.))
                                .px_2()
                                .py_1()
                                .rounded(px(6.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(location_label)
                        })
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.reveal_path(&reveal_target);
                        })),
                    reveal_tooltip,
                )
                .theme(self.theme)
                .render(cx),
            )
            .when(has_tabs, |bar| {
                let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
                let cur_x = f32::from(self.tabs_scroll.offset().x);
                let can_scroll_left = max_x > 1.0 && -cur_x > 1.0;
                let can_scroll_right = max_x > 1.0 && -cur_x < max_x - 1.0;
                let has_overflow = can_scroll_left || can_scroll_right;
                self.tabs_scroll_state.set((can_scroll_left, can_scroll_right));
                let weak_prepaint = cx.entity().downgrade();
                let tabs_scroll_for_prepaint = self.tabs_scroll.clone();
                bar.child(div().w(px(1.)).h(px(14.)).flex_shrink_0().bg(rgb(p.border)))
                    .when(can_scroll_left, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-prev")
                                    .debug_selector(|| "markdown-topbar-tabs-prev".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_tabs_by_step(1., cx);
                                    }))
                                    .child(
                                        Icon::ChevronRight
                                            .render(13.)
                                            .with_transformation(gpui::Transformation::rotate(
                                                gpui::percentage(0.5),
                                            )),
                                    ),
                                "向左滚动标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        div()
                            .id("markdown-topbar-tabs")
                            .debug_selector(|| "markdown-topbar-tabs".into())
                            .track_scroll(&self.tabs_scroll)
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .flex_shrink_1()
                            .overflow_x_scroll()
                            .on_scroll_wheel(cx.listener(
                                |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                    let max_x =
                                        f32::from(this.tabs_scroll.max_offset().x).max(0.);
                                    if max_x <= 1.0 {
                                        return;
                                    }
                                    let delta = event.delta.pixel_delta(px(28.));
                                    this.tabs_scroll_anim = None;
                                    if delta.x.abs() <= px(0.01) && delta.y.abs() > px(0.01) {
                                        let cur_x = f32::from(this.tabs_scroll.offset().x);
                                        let next_x =
                                            (cur_x + f32::from(delta.y)).clamp(-max_x, 0.);
                                        this.tabs_scroll
                                            .set_offset(gpui::point(px(next_x), px(0.)));
                                        cx.stop_propagation();
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_children_prepainted(move |children, _, cx| {
                                let max_x = f32::from(tabs_scroll_for_prepaint.max_offset().x).max(0.);
                                let cur_x = f32::from(tabs_scroll_for_prepaint.offset().x);
                                let next_state = (
                                    max_x > 1.0 && -cur_x > 1.0,
                                    max_x > 1.0 && -cur_x < max_x - 1.0,
                                );
                                let viewport = tabs_scroll_for_prepaint.bounds();
                                let mut reveal_target: Option<f32> = None;
                                let mut needs_notify = false;
                                if let Some(entity) = weak_prepaint.upgrade() {
                                    let ws = entity.read(cx);
                                    if ws.tabs_scroll_state.get() != next_state {
                                        ws.tabs_scroll_state.set(next_state);
                                        needs_notify = true;
                                    }
                                    if let Some(target_id) = ws.pending_reveal_tab.take()
                                        && max_x > 1.0
                                        && let Some(idx) =
                                            ws.documents.iter().position(|d| d.id == target_id)
                                        && let Some(item) = children.get(idx)
                                    {
                                        if item.left() < viewport.left() {
                                            reveal_target = Some(
                                                (cur_x + f32::from(viewport.left() - item.left()) + 8.)
                                                    .clamp(-max_x, 0.),
                                            );
                                        } else if item.right() > viewport.right() {
                                            reveal_target = Some(
                                                (cur_x - f32::from(item.right() - viewport.right()) - 8.)
                                                    .clamp(-max_x, 0.),
                                            );
                                        }
                                    }
                                }
                                if let Some(target_x) = reveal_target {
                                    let weak = weak_prepaint.clone();
                                    cx.defer(move |cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.animate_tabs_scroll_to(target_x, cx);
                                        });
                                    });
                                } else if needs_notify {
                                    let weak = weak_prepaint.clone();
                                    cx.defer(move |cx| {
                                        let _ = weak.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            })
                                    .children(self.documents.iter().enumerate().map(|(idx, doc)| {
                                let doc_id = doc.id;
                                let is_active = self.active == Some(doc_id);
                                let title = storage::title(&doc.path);
                                let path_tip = display_path(&doc.path);
                                let is_external = !doc.path.starts_with(&self.root);
                                let has_pending = doc.autosave.is_some() || doc.disk_conflict;
                                let tab = div()
                                    .id(("markdown-topbar-tab", doc_id))
                                    .debug_selector(move || format!("markdown-topbar-tab:{idx}"))
                                    .h(px(24.))
                                    .px_2()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if is_active {
                                        if is_jb_dark {
                                            gpui::rgba(0xffffff14)
                                        } else {
                                            rgb(p.border).into()
                                        }
                                    } else {
                                        gpui::rgba(0x00000000)
                                    })
                                    .bg(if is_active {
                                        if is_jb_dark {
                                            gpui::rgba(0xffffff0c)
                                        } else {
                                            rgb(p.surface_subtle).into()
                                        }
                                    } else {
                                        gpui::rgba(0x00000000)
                                    })
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.activate_document(doc_id, cx);
                                    }))
                                    .on_mouse_down(
                                        gpui::MouseButton::Middle,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.tab_menu = None;
                                            this.close_document(doc_id, cx);
                                        }),
                                    )
                                    .on_mouse_down(
                                        gpui::MouseButton::Right,
                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_menu = None;
                                            this.tab_menu = Some(TabMenu {
                                                doc_id,
                                                position: event.position,
                                            });
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::Text.render(12.).flex_shrink_0().text_color(rgb(
                                        if is_active {
                                            if is_external { p.accent } else { p.text }
                                        } else {
                                            p.text_muted
                                        },
                                    )))
                                    .child(
                                        div()
                                            .max_w(px(140.))
                                            .truncate()
                                            .text_size(px(11.5))
                                            .when(is_active, |d| {
                                                d.font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text))
                                            })
                                            .when(!is_active, |d| d.text_color(rgb(p.text_muted)))
                                            .child(title),
                                    )
                                    .when(has_pending, |row| {
                                        row.child(
                                            div()
                                                .size(px(5.))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(rgb(self.theme.color(0xd97706))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("markdown-topbar-tab-close", doc_id))
                                            .debug_selector(move || {
                                                format!("markdown-topbar-tab-close:{idx}")
                                            })
                                            .size(px(16.))
                                            .flex_shrink_0()
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .hover(|s| {
                                                s.bg(rgb(p.border)).text_color(rgb(p.text))
                                            })
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                |_, _, cx| cx.stop_propagation(),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_document(doc_id, cx);
                                            }))
                                            .child(Icon::Close.render(10.)),
                                    );
                                Tooltip::new(tab, path_tip).theme(self.theme).render(cx)
                            })),
                            ),
                    )
                    .when(can_scroll_right, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-next")
                                    .debug_selector(|| "markdown-topbar-tabs-next".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_tabs_by_step(-1., cx);
                                    }))
                                    .child(Icon::ChevronRight.render(13.)),
                                "向右滚动标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .when(has_overflow, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-overflow")
                                    .debug_selector(|| "markdown-topbar-tabs-overflow".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_menu = None;
                                            this.tab_menu = None;
                                            this.tabs_overflow_menu =
                                                if this.tabs_overflow_menu.is_some() {
                                                    None
                                                } else {
                                                    Some(gpui::point(
                                                        event.position.x,
                                                        event.position.y + px(14.),
                                                    ))
                                                };
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::ChevronDown.render(12.)),
                                "查看全部已打开标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        Tooltip::new(
                            div()
                                .id("markdown-topbar-new-tab")
                                .debug_selector(|| "markdown-topbar-new-tab".into())
                                .size(px(24.))
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(rgb(p.text_muted))
                                .hover(|s| {
                                    s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_document(cx);
                                    this.focus_active_title(window, cx);
                                }))
                                .child(Icon::Plus.render(12.)),
                            "新建文档 · ⌘/Ctrl N",
                        )
                        .theme(self.theme)
                        .render(cx),
                    )
            })
            .child(gpui_glint::components::window_drag_region())
            .when(has_document, |bar| {
                bar.child(
                    Tooltip::new(
                        div()
                            .id("markdown-topbar-search")
                            .debug_selector(|| "markdown-topbar-search".into())
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .when(search_open, |s| s.bg(rgb(p.surface_subtle)))
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.doc_search_open {
                                    this.close_doc_search(window, cx);
                                } else {
                                    this.open_doc_search(window, cx);
                                }
                            }))
                            .child(Icon::Search.render(15.).text_color(rgb(if search_open {
                                p.accent
                            } else {
                                p.text_muted
                            }))),
                        "在文档中查找 · ⌘/Ctrl F",
                    )
                    .render(cx),
                )
                .when(visual_mode, |bar| {
                    bar.child(
                        Tooltip::new(
                            div()
                                .id("markdown-topbar-preview")
                                .debug_selector(|| "markdown-topbar-preview".into())
                                .size(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(7.))
                                .cursor_pointer()
                                .when(preview, |s| s.bg(rgb(p.surface_subtle)))
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(doc) =
                                        this.documents.iter().find(|d| Some(d.id) == this.active)
                                    {
                                        doc.editor.update(cx, |editor, cx| {
                                            editor.set_preview(!editor.is_preview(), cx)
                                        });
                                        cx.notify();
                                    }
                                }))
                                .child(Icon::Eye.render(15.).text_color(rgb(if preview {
                                    p.accent
                                } else {
                                    p.text_muted
                                }))),
                            if preview {
                                "返回编辑"
                            } else {
                                "只读预览"
                            },
                        )
                        .render(cx),
                    )
                })
                .child(
                    SegmentedControl::new([
                        SegmentOption::new("排版"),
                        SegmentOption::new("源码"),
                        SegmentOption::new("分屏"),
                    ])
                    .id("markdown-editor-mode")
                    .theme(self.theme)
                    .selected(editor_mode as usize)
                    .on_change(move |index, window, cx| {
                        let mode = match index {
                            1 => EditorMode::Source,
                            2 => EditorMode::Split,
                            _ => EditorMode::Visual,
                        };
                        workspace.update(cx, |this, cx| {
                            this.set_editor_mode_and_focus(mode, window, cx)
                        });
                    }),
                )
                .when(disk_conflict, |bar| {
                    bar.child(
                        Button::new("重新加载")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "markdown-reload-disk".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(id) = active_id {
                                    this.reload_document(id, cx);
                                }
                            })),
                    )
                })
                .when(can_send, |bar| {
                    let send_path = active_path.clone();
                    bar.child(
                        Button::new("发给 Agent")
                            .icon(Icon::Sparkles)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "markdown-send-to-agent".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(path) = send_path.as_ref() {
                                    this.send_path_to_agent(path, window, cx);
                                }
                            })),
                    )
                })
            })
            .child(self.more_menu.clone());

        let query = self.search.read(cx).value().trim().to_lowercase();
        let dark = self.theme.is_dark();
        let mut list = div()
            .id("markdown-library-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        let mut matches = 0usize;
        let filter_matches = |path: &&PathBuf| match self.sidebar_filter {
            1 => path.starts_with(&self.root),
            2 => !path.starts_with(&self.root),
            _ => true,
        };
        let mut visible_paths: Vec<&PathBuf> = self
            .pinned
            .iter()
            .filter(|path| self.recent.contains(path) && filter_matches(path))
            .collect();
        visible_paths.extend(
            self.recent
                .iter()
                .filter(|path| filter_matches(path) && !self.pinned.contains(path)),
        );
        let now = SystemTime::now();
        for path in visible_paths {
            let name = storage::title(path);
            let open_doc = self.documents.iter().find(|d| &d.path == path);
            let content_matches = !query.is_empty()
                && open_doc
                    .map(|d| d.markdown.to_lowercase().contains(&query))
                    .unwrap_or_else(|| self.search_matches.contains(path));
            if !query.is_empty() && !name.to_lowercase().contains(&query) && !content_matches {
                continue;
            }
            matches += 1;
            let selected = open_doc.is_some_and(|d| Some(d.id) == self.active);
            let is_external = !path.starts_with(&self.root);
            let is_pinned = self.pinned.iter().any(|p| p == path);
            let menu_open = self
                .sidebar_menu
                .as_ref()
                .is_some_and(|menu| &menu.path == path);
            let time_label = self
                .modified
                .get(path)
                .map(|time| format_relative_time(*time, now));
            let subtitle = match (is_external, time_label) {
                (true, Some(time)) => format!("外部 · {time}"),
                (true, None) => "外部".to_owned(),
                (false, Some(time)) => time,
                (false, None) => "工作区".to_owned(),
            };
            let group_name = gpui::SharedString::from(format!("library-doc:{matches}"));
            let path = path.clone();
            let right_path = path.clone();
            let more_path = path.clone();
            let more_name = name.clone();
            list = list.child(
                div()
                    .id(("library-document", matches))
                    .group(group_name.clone())
                    .debug_selector({
                        let title = name.clone();
                        move || format!("library-document:{title}")
                    })
                    .w_full()
                    .px_3()
                    .py(px(7.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .bg(if dark {
                        rgba(if selected { 0xffffff26 } else { 0x00000000 })
                    } else {
                        rgb(if selected { p.surface } else { p.panel })
                    })
                    .hover(move |s| {
                        s.bg(if dark {
                            rgba(0xffffff14)
                        } else {
                            rgb(p.surface_subtle)
                        })
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.sidebar_menu = Some(SidebarMenu {
                                path: right_path.clone(),
                                position: event.position,
                                confirm_delete: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_path(path.clone(), cx)))
                    .child(
                        if is_external {
                            Icon::External
                        } else {
                            Icon::Text
                        }
                        .render(14.)
                        .flex_shrink_0()
                        .text_color(rgb(if selected {
                            p.text
                        } else {
                            p.text_muted
                        })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .when(selected, |s| s.font_weight(FontWeight::MEDIUM))
                                            .text_color(rgb(if selected {
                                                p.text
                                            } else {
                                                p.text_muted
                                            }))
                                            .child(name),
                                    )
                                    .when(is_pinned, |row| {
                                        row.child(
                                            Icon::Star
                                                .render(10.)
                                                .flex_shrink_0()
                                                .text_color(rgb(p.accent)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id(("library-document-more", matches))
                            .debug_selector(move || format!("library-document-more:{more_name}"))
                            .size(px(22.))
                            .flex_shrink_0()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(if menu_open { 1. } else { 0. })
                            .group_hover(group_name, |s| s.opacity(1.))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_menu = Some(SidebarMenu {
                                        path: more_path.clone(),
                                        position: event.position,
                                        confirm_delete: false,
                                    });
                                    cx.notify();
                                }),
                            )
                            .child(Icon::More.render(13.).text_color(rgb(p.text_muted))),
                    ),
            );
        }
        if matches == 0 {
            list = list.child(
                div()
                    .p_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("没有匹配的文档"),
            );
        }
        let sidebar = div()
            .id("markdown-sidebar-root")
            .debug_selector(|| "markdown-sidebar-root".into())
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .bg(if dark {
                rgba(self.theme.panel_material())
            } else {
                rgb(p.panel)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("文档")
                    .child(
                        Tooltip::new(
                            IconButton::new(Icon::Plus, "新建文档")
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_document(cx);
                                    this.focus_active_title(window, cx);
                                })),
                            "新建文档 · ⌘/Ctrl N",
                        )
                        .render(cx),
                    ),
            )
            .child(
                SearchInput::new("搜索文档")
                    .theme(self.theme)
                    .control(self.search.clone())
                    .render()
                    .w_full(),
            )
            .child({
                let visible = self
                    .recent
                    .iter()
                    .filter(|path| match self.sidebar_filter {
                        1 => path.starts_with(&self.root),
                        2 => !path.starts_with(&self.root),
                        _ => true,
                    })
                    .count();
                let workspace_entity = cx.entity();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("最近 · {visible}")),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("全部"),
                            SegmentOption::new("工作区"),
                            SegmentOption::new("外部"),
                        ])
                        .id("markdown-sidebar-filter")
                        .compact()
                        .theme(self.theme)
                        .selected(self.sidebar_filter)
                        .on_change(move |index, _, cx| {
                            workspace_entity.update(cx, |this, cx| {
                                this.sidebar_filter = index;
                                this.persist_session_async(cx);
                                cx.notify();
                            });
                        })
                        .render()
                        .debug_selector(|| "markdown-sidebar-filter".into()),
                    )
            })
            .child(list)
            .child(
                Button::new("打开 Markdown…")
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.open_local_documents(cx))),
            );

        let mut content = div().relative().size_full().min_w_0();
        let status_bar;
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
            let progress_ratio = match doc.mode {
                EditorMode::Visual => doc.editor.read(cx).scroll_ratio_y(),
                EditorMode::Source | EditorMode::Split => doc.source.read(cx).scroll_ratio_y(),
            };
            let progress_suffix = if progress_ratio > 0.005 {
                format!("  ·  {}%", (progress_ratio * 100.0).round() as u32)
            } else {
                String::new()
            };
            let summary = if doc.mode == EditorMode::Visual {
                let editor = doc.editor.read(cx);
                format!(
                    "{} 个块  ·  {} 字符{progress_suffix}",
                    editor.blocks().len(),
                    editor.character_count()
                )
            } else {
                format!(
                    "{} 行  ·  {} 字符{progress_suffix}",
                    doc.line_count, doc.char_count
                )
            };
            let doc_path_str = doc.path.to_string_lossy().into_owned();
            self.status_breadcrumb.update(cx, |breadcrumb, cx| {
                breadcrumb.set_path(doc_path_str, true, cx);
            });
            let left_status = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(self.status_breadcrumb.clone())
                .when(!self.notice.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(self.theme.tokens().text_muted))
                            .child(format!("·  {}", self.notice)),
                    )
                });
            status_bar = gpui_glint::components::WorkspaceStatusBar::new(
                left_status,
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!("{summary}  ·  UTF-8  ·  Markdown")),
            );
            if doc.mode != EditorMode::Visual {
                let split_preview = (doc.mode == EditorMode::Split)
                    .then(|| doc.split_preview.clone())
                    .flatten();
                let split_ratio = self.split_ratio;
                let ws_for_split_width = cx.weak_entity();
                let split_divider = split_preview.is_some().then(|| {
                    ResizableDivider::horizontal("markdown-split-resize")
                        .debug_selector("markdown-split-resize")
                        .theme(self.theme)
                        .dragging(self.split_resize.is_some())
                        .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.split_ratio = 0.5;
                                this.split_resize = None;
                                this.persist_session_async(cx);
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            this.split_resize = Some((event.position.x, this.split_ratio));
                            cx.stop_propagation();
                        }))
                });
                content = content.child(
                    div()
                        .id("markdown-source-pane")
                        .debug_selector(|| "markdown-source-pane".into())
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .bg(if dark {
                            rgba(0x00000000)
                        } else {
                            rgb(p.canvas)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .on_children_prepainted(move |children, _, cx| {
                                    let total_w: f32 = children
                                        .iter()
                                        .map(|b| f32::from(b.size.width))
                                        .sum();
                                    if total_w > 10.0 {
                                        let _ = ws_for_split_width.read_with(cx, |this, _| {
                                            this.split_row_width.set(total_w);
                                        });
                                    }
                                })
                                .child(
                                    div()
                                        .id("markdown-source-editor")
                                        .debug_selector(|| "markdown-source-editor".into())
                                        .when(split_preview.is_some(), |el| {
                                            el.w(gpui::relative(split_ratio)).flex_shrink_0()
                                        })
                                        .when(split_preview.is_none(), |el| el.flex_1())
                                        .min_w_0()
                                        .h_full()
                                        .child(doc.source.clone()),
                                )
                                .when_some(split_preview, |row, preview| {
                                    row.children(split_divider).child(
                                        div()
                                            .id("markdown-split-preview")
                                            .debug_selector(|| "markdown-split-preview".into())
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .overflow_hidden()
                                            .px_5()
                                            .py_4()
                                            .bg(if dark {
                                                rgba(self.theme.panel_material())
                                            } else {
                                                rgb(p.surface)
                                            })
                                            .child(preview),
                                    )
                                }),
                        ),
                );
            } else {
                content = content.child(
                    div()
                        .size_full()
                        .overflow_hidden()
                        .child(doc.editor.clone()),
                );
            }
            if self.doc_search_open {
                let status = self.doc_search_match.map_or_else(
                    || "无匹配".to_owned(),
                    |(index, count)| format!("{} / {count}", index + 1),
                );
                let has_query = !self.doc_search.read(cx).value().is_empty();
                content = content.child(
                    div()
                        .debug_selector(|| "markdown-doc-search-bar".into())
                        .absolute()
                        .top(px(12.))
                        .right(px(16.))
                        .px_2()
                        .py_1()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .shadow_md()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("markdown-doc-search-input")
                                .w(px(200.))
                                .h(px(28.))
                                .on_key_down(cx.listener(
                                    |this, event: &gpui::KeyDownEvent, window, cx| {
                                        if event.keystroke.key == "escape" {
                                            this.close_doc_search(window, cx);
                                            cx.stop_propagation();
                                        } else if event.keystroke.key == "enter" {
                                            this.step_doc_search(
                                                event.keystroke.modifiers.shift,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .child(self.doc_search.clone()),
                        )
                        .when(has_query, |bar| {
                            bar.child(
                                div()
                                    .px_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(status),
                            )
                        })
                        .when(self.doc_search_match.is_some(), |bar| {
                            bar.children(
                                [
                                    (Icon::ChevronUp, "上一个匹配", true),
                                    (Icon::ChevronDown, "下一个匹配", false),
                                ]
                                .map(|(icon, label, previous)| {
                                    IconButton::new(icon, label)
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.step_doc_search(previous, cx)
                                        }))
                                }),
                            )
                        })
                        .child(
                            IconButton::new(Icon::Close, "关闭搜索")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_doc_search(window, cx);
                                })),
                        ),
                );
            }
        } else {
            status_bar = gpui_glint::components::WorkspaceStatusBar::text("Markdown", self.notice.clone());
            content = content.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Text.render(32.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .text_color(rgb(p.text))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("下一篇，从这里开始"),
                    )
                    .child("新建一篇文档，或从左侧打开已有 Markdown。")
                    .child(Button::new("新建文档").theme(self.theme).render().on_click(
                        cx.listener(|this, _, window, cx| {
                            this.create_document(cx);
                            this.focus_active_title(window, cx);
                        }),
                    )),
            );
        }
        let resize_handle = ResizableDivider::horizontal("markdown-sidebar-resize")
            .debug_selector("markdown-sidebar-resize")
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }));
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context("MarkdownWorkspace")
            .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| {
                style.border_2().border_color(rgb(p.accent))
            })
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.open_dropped_paths(paths.paths(), cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    if event.dragging() {
                        this.sidebar_width = (start_w + f32::from(event.position.x - start_x))
                            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    } else {
                        this.sidebar_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_x, start_ratio)) = this.split_resize {
                    if event.dragging() {
                        let total_w = this.split_row_width.get().max(200.0);
                        let delta = f32::from(event.position.x - start_x) / total_w;
                        this.split_ratio = (start_ratio + delta).clamp(0.25, 0.75);
                    } else {
                        this.split_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sidebar_resize.take().is_some() || this.split_resize.take().is_some() {
                        this.persist_session_async(cx);
                    }
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.sidebar_menu = None;
                    this.tab_menu = None;
                    this.tabs_overflow_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }),
            )
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.sidebar_menu = None;
                    this.tab_menu = None;
                    this.tabs_overflow_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &NewDocument, window, cx| {
                this.create_document(cx);
                this.focus_active_title(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenDocument, _, cx| this.open_local_documents(cx)))
            .on_action(cx.listener(|this, _: &SaveDocument, _, cx| {
                if let Some(id) = this.active {
                    this.save(id);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseDocument, _, cx| {
                if let Some(id) = this.active {
                    this.close_document(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FindInDocument, window, cx| {
                this.open_doc_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &JumpToHeading, window, cx| {
                if let Some(doc) = this.documents.iter().find(|d| Some(d.id) == this.active) {
                    if doc.mode == EditorMode::Split
                        && let Some(preview) = &doc.split_preview
                    {
                        preview.update(cx, |ed, cx| ed.open_toc_filter(window, cx));
                    } else {
                        doc.editor
                            .update(cx, |ed, cx| ed.open_toc_filter(window, cx));
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceMode, window, cx| {
                this.toggle_source_mode(window, cx);
            }))
            .child(if let Some(shell) = &self.shell {
                shell(WorkspaceSlots {
                    topbar: topbar.into_any_element(),
                    sidebar: sidebar.into_any_element(),
                    status_bar: Some(status_bar),
                    sidebar_width: self.sidebar_width,
                    sidebar_visible: self.sidebar_visible,
                    sidebar_resize_handle: Some(resize_handle.into_any_element()),
                    content: content.into_any_element(),
                    content_manages_islands: false,
                    theme: self.theme,
                })
            } else {
                AppLayout::new(topbar, sidebar, content)
                    .status_bar(status_bar)
                    .sidebar_width(self.sidebar_width)
                    .sidebar_visible(self.sidebar_visible)
                    .sidebar_resize_handle(resize_handle)
                    .theme(self.theme)
                    .into_any_element()
            })
            .child(self.toasts.clone())
            .children(self.sidebar_context_menu(cx))
            .children(self.tab_context_menu(cx))
            .children(self.tabs_overflow_context_menu(cx))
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[gpui::test]
    fn ctrl_f_opens_document_search_steps_matches_and_escape_closes(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workspace_keys);
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "测试文档", "第一段 关键词\n\n第二段 关键词\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_none());
        let focus = workspace.read_with(window, |ws, _| ws.focus.clone());
        window.update(|window, cx| window.focus(&focus, cx));
        window.simulate_keystrokes("ctrl-f");
        window.run_until_parked();
        assert!(
            window.debug_bounds("markdown-doc-search-bar").is_some(),
            "ctrl-f must open the document search bar"
        );
        workspace.update(window, |ws, cx| {
            ws.doc_search
                .update(cx, |entry, cx| entry.set_value("关键词", cx));
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.doc_search_match, Some((0, 2)));
        });
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.doc_search_match, Some((1, 2)));
        });
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert!(
            window.debug_bounds("markdown-doc-search-bar").is_none(),
            "escape must close the document search bar"
        );
    }

    #[gpui::test]
    fn toc_starts_collapsed_and_expands_on_click(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "目录测试", "# 标题\n\n正文\n").unwrap();
        let (_workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        let expand = window
            .debug_bounds("document-expand-toc")
            .expect("TOC expand toggle must be visible by default");
        assert!(
            window.debug_bounds("document-collapse-toc").is_none(),
            "TOC sidebar must start collapsed"
        );
        window.simulate_click(expand.center(), Default::default());
        window.run_until_parked();
        assert!(
            window.debug_bounds("document-collapse-toc").is_some(),
            "clicking expand toggle must open the TOC sidebar"
        );
        assert!(window.debug_bounds("document-expand-toc").is_none());
    }

    #[gpui::test]
    fn new_document_starts_with_empty_body_and_hides_toc_without_headings(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        workspace.update(window, |ws, cx| ws.create_document(cx));
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .expect("created document must be active");
            assert_eq!(doc.editor.read(cx).markdown(), "");
        });
        assert!(
            window.debug_bounds("document-expand-toc").is_none(),
            "TOC toggle must be hidden when document has no headings"
        );
    }

    #[gpui::test]
    fn host_toc_style_switches_open_and_newly_opened_documents(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "一", "# 第一篇\n\n正文\n").unwrap();
        let second = storage::create(dir.path(), "二", "# 第二篇\n\n正文\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        assert!(window.debug_bounds("document-expand-toc").is_some());
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());

        workspace.update(window, |ws, cx| {
            ws.set_host_toc_style(DocumentTocStyle::Floating, cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("document-expand-toc").is_none());
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());

        workspace.update(window, |ws, cx| {
            let next = if ws.documents.iter().any(|d| d.path == second) {
                first
            } else {
                second
            };
            ws.open_path(next, cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());
    }

    #[gpui::test]
    fn sidebar_context_menu_requires_confirmation_before_deleting_document(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = storage::create(dir.path(), "旧文档", "正文\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        let more_btn = window
            .debug_bounds("library-document-more:旧文档")
            .expect("sidebar more button must render");
        window.simulate_click(more_btn.center(), Default::default());
        window.run_until_parked();
        let delete_item = window
            .debug_bounds("sidebar-menu-delete")
            .expect("context menu must offer delete");
        window.simulate_click(delete_item.center(), Default::default());
        window.run_until_parked();
        assert!(path.exists(), "first click must arm delete confirmation");
        let confirm_item = window
            .debug_bounds("sidebar-menu-delete")
            .expect("menu must remain open for confirmation");
        window.simulate_click(confirm_item.center(), Default::default());
        window.run_until_parked();
        assert!(!path.exists(), "second click must delete workspace file");
        workspace.read_with(window, |ws, _| {
            assert!(!ws.recent.contains(&path));
            assert!(!ws.documents.iter().any(|d| d.path == path));
        });
    }

    #[gpui::test]
    fn pin_external_title_guard_reload_and_toggle_source_work(cx: &mut gpui::TestAppContext) {
        cx.update(bind_workspace_keys);
        let dir = tempfile::tempdir().unwrap();
        let external_dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "Alpha", "a").unwrap();
        let second = storage::create(dir.path(), "Beta", "b").unwrap();
        let ext_same_name = external_dir.path().join("Alpha.md");
        fs::write(&ext_same_name, "# External\n").unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        // Pin Beta and verify it moves above Alpha in rendered bounds.
        let more_beta = window.debug_bounds("library-document-more:Beta").unwrap();
        window.simulate_click(more_beta.center(), Default::default());
        window.run_until_parked();
        let pin_item = window.debug_bounds("sidebar-menu-pin").unwrap();
        window.simulate_click(pin_item.center(), Default::default());
        window.run_until_parked();
        let alpha_bounds = window.debug_bounds("library-document:Alpha").unwrap();
        let beta_bounds = window.debug_bounds("library-document:Beta").unwrap();
        assert!(
            beta_bounds.top() < alpha_bounds.top(),
            "pinned item must appear first"
        );

        // Open external Alpha.md, verify title rename guard.
        workspace.update(window, |ws, cx| {
            ws.open_external(ext_same_name.clone(), cx);
            let ext_id = ws.active.unwrap();
            ws.rename_title(ext_id, "RenamedShouldBeIgnored", cx);
        });
        window.run_until_parked();
        assert!(
            ext_same_name.exists(),
            "external file must not be renamed by title edits"
        );

        // External disk edit conflict + reload_document recovery loop.
        fs::write(&first, "disk-updated\n").unwrap();
        workspace.update(window, |ws, cx| {
            ws.open_path(first.clone(), cx);
            let doc_id = ws.active.unwrap();
            ws.changed(doc_id, "local-edit\n".into(), cx);
            assert!(!ws.save(doc_id));
        });
        window.run_until_parked();
        let reload_btn = window
            .debug_bounds("markdown-reload-disk")
            .expect("disk conflict must expose topbar reload button");
        window.simulate_click(reload_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws.documents.iter().find(|d| d.path == first).unwrap();
            assert!(!doc.disk_conflict);
            assert_eq!(doc.editor.read(cx).markdown(), "disk-updated");
            assert_eq!(doc.source.read(cx).content(), "disk-updated\n");
        });

        // Toggle source mode via shortcut.
        let focus = workspace.read_with(window, |ws, _| ws.focus.clone());
        window.update(|window, cx| window.focus(&focus, cx));
        window.simulate_keystrokes("ctrl-\\");
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(doc.mode, EditorMode::Source);
        });

        // Reopen workspace from persisted session.json and verify pinned + active full-path restore.
        workspace.update(window, |ws, cx| ws.open_external(ext_same_name.clone(), cx));
        window.run_until_parked();
        let (reopened, window2) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window2.run_until_parked();
        reopened.read_with(window2, |ws, _| {
            assert_eq!(ws.pinned, vec![second.clone()]);
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, ext_same_name);
        });
    }

    #[gpui::test]
    fn topbar_search_preview_and_send_to_agent_work(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "方案文档", "# 方案\n\n正文细节\n").unwrap();
        let sent = std::rc::Rc::new(std::cell::RefCell::new(None::<(String, String)>));
        let sent_capture = sent.clone();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut ws = MarkdownWorkspace::new(dir.path().to_path_buf(), cx);
            ws.set_send_to_agent(Rc::new(move |title, content, _, _| {
                *sent_capture.borrow_mut() = Some((title, content));
            }));
            ws
        });
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        let search_btn = window
            .debug_bounds("markdown-topbar-search")
            .expect("topbar search button must be visible");
        window.simulate_click(search_btn.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_some());
        window.simulate_click(search_btn.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-doc-search-bar").is_none());

        let preview_btn = window
            .debug_bounds("markdown-topbar-preview")
            .expect("topbar preview button must be visible");
        window.simulate_click(preview_btn.center(), Default::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert!(doc.editor.read(cx).is_preview());
        });

        let send_btn = window
            .debug_bounds("markdown-send-to-agent")
            .expect("send-to-agent button must be visible when handler is set");
        window.simulate_click(send_btn.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            sent.borrow().as_ref(),
            Some(&("方案文档".to_owned(), "# 方案\n\n正文细节\n".to_owned()))
        );
    }

    #[test]
    fn relative_time_formats_human_readable_buckets() {
        use std::time::Duration;
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(40_000_000);
        assert_eq!(
            format_relative_time(now - Duration::from_secs(20), now),
            "刚刚"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(5 * 60), now),
            "5 分钟前"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(3 * 3600), now),
            "3 小时前"
        );
        assert_eq!(
            format_relative_time(now - Duration::from_secs(4 * 86_400), now),
            "4 天前"
        );
    }

    #[gpui::test]
    fn source_mode_fills_full_height_even_for_short_document(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "短文档", "#").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        workspace.update(window, |ws, cx| ws.set_editor_mode(EditorMode::Source, cx));
        window.run_until_parked();
        let editor = window
            .debug_bounds("markdown-source-editor")
            .expect("source editor container must render");
        assert!(
            editor.size.height > px(500.),
            "source editor must fill pane height even for a 1-line file, got {:?}",
            editor.size.height
        );
    }

    #[gpui::test]
    fn split_mode_drop_and_sidebar_resize_persist(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let external_dir = tempfile::tempdir().unwrap();
        storage::create(dir.path(), "SplitDoc", "# 初始\n").unwrap();
        let dropped_md = external_dir.path().join("Dropped.md");
        let dropped_txt = external_dir.path().join("Ignore.txt");
        fs::write(&dropped_md, "# 拖入文件\n").unwrap();
        fs::write(&dropped_txt, "ignored").unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        // Split mode renders both source editor and live preview and updates preview on source changes.
        workspace.update(window, |ws, cx| {
            ws.set_editor_mode(EditorMode::Split, cx);
            let doc_id = ws.active.unwrap();
            ws.changed(doc_id, "# 实时标题\n\n新段落".into(), cx);
        });
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-source-editor").is_some());
        assert!(window.debug_bounds("markdown-split-preview").is_some());
        workspace.read_with(window, |ws, cx| {
            let doc = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            let preview = doc.split_preview.as_ref().unwrap();
            assert_eq!(preview.read(cx).markdown(), "# 实时标题\n\n新段落");
        });

        // Drag-and-drop opens markdown externally and rejects non-markdown files cleanly.
        assert!(window.debug_bounds("markdown-sidebar-resize").is_some());
        workspace.update(window, |ws, cx| {
            ws.open_dropped_paths(std::slice::from_ref(&dropped_txt), cx);
            assert!(ws.notice.contains("拖入"));
            ws.open_dropped_paths(&[dropped_txt.clone(), dropped_md.clone()], cx);
            ws.sidebar_width = SIDEBAR_MIN_WIDTH;
            cx.notify();
        });
        window.run_until_parked();
        let sidebar_bounds = window.debug_bounds("markdown-sidebar-root").unwrap();
        let filter_bounds = window.debug_bounds("markdown-sidebar-filter").unwrap();
        assert!(
            filter_bounds.right() <= sidebar_bounds.right(),
            "filter segmented control ({filter_bounds:?}) must stay inside sidebar ({sidebar_bounds:?}) at min width"
        );
        workspace.update(window, |ws, _| {
            ws.sidebar_width = 120.;
            ws.persist_session();
        });
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, dropped_md);
        });

        let (reopened, window2) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window2.run_until_parked();
        reopened.read_with(window2, |ws, _| {
            assert_eq!(ws.sidebar_width, SIDEBAR_MIN_WIDTH);
        });
    }

    #[gpui::test]
    fn topbar_document_tabs_switch_create_and_close_files(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let first = storage::create(dir.path(), "文档一", "# 第一篇").unwrap();
        let second = storage::create(dir.path(), "文档二", "# 第二篇").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(1280.), px(800.)));
        workspace.update(window, |ws, cx| {
            ws.open_path(first.clone(), cx);
            ws.open_path(second.clone(), cx);
        });
        window.run_until_parked();

        assert!(window.debug_bounds("markdown-topbar-tabs").is_some());
        let tab0 = window.debug_bounds("markdown-topbar-tab:0").unwrap();
        let _tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();

        // Click first tab to switch active document
        window.simulate_click(tab0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, first);
        });

        // Close first tab via its close button
        let close0 = window.debug_bounds("markdown-topbar-tab-close:0").unwrap();
        window.simulate_click(close0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, second);
            assert_eq!(ws.active, Some(ws.documents[0].id));
        });

        // Create a new tab via the topbar '+' button
        let new_tab = window.debug_bounds("markdown-topbar-new-tab").unwrap();
        window.simulate_click(new_tab.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 2);
            assert_eq!(ws.active, Some(ws.documents[1].id));
        });
    }

    #[gpui::test]
    fn legacy_session_does_not_open_all_files_and_tab_context_menu_closes_sides_and_others(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let a = storage::create(dir.path(), "A", "# A").unwrap();
        let b = storage::create(dir.path(), "B", "# B").unwrap();
        let c = storage::create(dir.path(), "C", "# C").unwrap();
        let d = storage::create(dir.path(), "D", "# D").unwrap();

        // Simulate a legacy session.json that had accumulated all files under `tabs`
        let legacy = serde_json::json!({
            "recent": [
                a.to_string_lossy(),
                b.to_string_lossy(),
                c.to_string_lossy(),
                d.to_string_lossy(),
            ],
            "tabs": [
                a.to_string_lossy(),
                b.to_string_lossy(),
                c.to_string_lossy(),
                d.to_string_lossy(),
            ],
            "active": b.to_string_lossy(),
        });
        fs::write(dir.path().join("session.json"), legacy.to_string()).unwrap();

        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(1280.), px(800.)));
        window.run_until_parked();

        // Legacy `tabs` are not bulk-opened; only the single active document opens initially.
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, b);
        });

        // Manually open A, C, D (giving order B, A, C, D)
        workspace.update(window, |ws, cx| {
            ws.open_path(a.clone(), cx);
            ws.open_path(c.clone(), cx);
            ws.open_path(d.clone(), cx);
        });
        window.run_until_parked();

        // Right-click tab 1 (A) -> Close Left (closes B)
        let tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();
        window.simulate_mouse_down(
            tab1.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_left = window.debug_bounds("tab-menu-close-left").unwrap();
        window.simulate_click(close_left.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let paths: Vec<_> = ws.documents.iter().map(|doc| doc.path.clone()).collect();
            assert_eq!(paths, vec![a.clone(), c.clone(), d.clone()]);
        });

        // Right-click tab 1 (C) -> Close Right (closes D)
        let tab1 = window.debug_bounds("markdown-topbar-tab:1").unwrap();
        window.simulate_mouse_down(
            tab1.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_right = window.debug_bounds("tab-menu-close-right").unwrap();
        window.simulate_click(close_right.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let paths: Vec<_> = ws.documents.iter().map(|doc| doc.path.clone()).collect();
            assert_eq!(paths, vec![a.clone(), c.clone()]);
        });

        // Right-click tab 0 (A) -> Close Others (keeps only A and activates it)
        let tab0 = window.debug_bounds("markdown-topbar-tab:0").unwrap();
        window.simulate_mouse_down(
            tab0.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        let close_others = window.debug_bounds("tab-menu-close-others").unwrap();
        window.simulate_click(close_others.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert_eq!(ws.documents.len(), 1);
            assert_eq!(ws.documents[0].path, a);
            assert_eq!(ws.active, Some(ws.documents[0].id));
        });
    }

    #[gpui::test]
    fn topbar_tabs_overflow_arrows_wheel_and_dropdown_work(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut docs = Vec::new();
        for i in 1..=8 {
            docs.push(storage::create(dir.path(), &format!("长标题文档编号 {i}"), "# 内容").unwrap());
        }
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(gpui::size(px(960.), px(720.)));
        workspace.update(window, |ws, cx| {
            for path in &docs {
                ws.open_path(path.clone(), cx);
            }
            // Reset scroll to left edge to test right arrow & wheel scrolling deterministically
            ws.tabs_scroll_anim = None;
            ws.pending_reveal_tab.set(None);
            ws.tabs_scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        });
        window.run_until_parked();
        window.run_until_parked();

        workspace.read_with(window, |ws, _| {
            assert!(
                ws.tabs_scroll.max_offset().x > px(10.),
                "8 long tabs in 960px window should overflow horizontally"
            );
        });
        assert!(window.debug_bounds("markdown-topbar-tabs-prev").is_none());
        assert!(window.debug_bounds("markdown-topbar-tabs-next").is_some());
        assert!(window.debug_bounds("markdown-topbar-tabs-overflow").is_some());

        // Vertical wheel over tab strip translates to horizontal scroll
        let strip = window.debug_bounds("markdown-topbar-tabs").unwrap();
        window.simulate_event(gpui::ScrollWheelEvent {
            position: strip.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
            ..Default::default()
        });
        window.run_until_parked();
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            assert!(ws.tabs_scroll.offset().x < px(0.));
        });
        assert!(window.debug_bounds("markdown-topbar-tabs-prev").is_some());

        // Overflow dropdown lists all tabs and switches to tab 0 on click
        let overflow = window.debug_bounds("markdown-topbar-tabs-overflow").unwrap();
        window.simulate_mouse_down(
            overflow.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("markdown-tabs-overflow-menu").is_some());
        let item0 = window.debug_bounds("tabs-overflow-item:0").unwrap();
        window.simulate_click(item0.center(), gpui::Modifiers::default());
        window.run_until_parked();
        workspace.read_with(window, |ws, _| {
            let active = ws
                .documents
                .iter()
                .find(|d| Some(d.id) == ws.active)
                .unwrap();
            assert_eq!(active.path, docs[0]);
            assert!(ws.tabs_overflow_menu.is_none());
        });
    }

    #[gpui::test]
    fn split_mode_sync_scroll_follows_and_toggles(cx: &mut gpui::TestAppContext) {
        let root = std::env::temp_dir().join(format!(
            "glint-mdeditor-split-sync-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let mut long_md = String::from("# 同步滚动测试\n\n");
        for i in 1..=60 {
            long_md.push_str(&format!(
                "## 第 {i} 节\n\n这是第 {i} 节的正文内容，用于制造足够的纵向滚动高度以验证分屏同步滚动。\n\n"
            ));
        }
        let doc_path = root.join("sync.md");
        fs::write(&doc_path, &long_md).unwrap();

        let (workspace, window) = cx.add_window_view(|_, cx| MarkdownWorkspace::new(root.clone(), cx));
        window.simulate_resize(gpui::size(px(1200.), px(640.)));
        workspace.update(window, |ws, cx| {
            ws.open_path(doc_path.clone(), cx);
            ws.set_editor_mode(EditorMode::Split, cx);
        });
        window.run_until_parked();
        window.run_until_parked();

        let (source, preview) = workspace.read_with(window, |ws, _| {
            assert!(ws.split_sync_scroll, "split sync scroll should be enabled by default");
            let doc = ws.documents.iter().find(|d| Some(d.id) == ws.active).unwrap();
            (doc.source.clone(), doc.split_preview.clone().unwrap())
        });

        // Source -> Preview sync
        source.update(window, |s, cx| s.set_scroll_ratio_y(0.5, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_ratio = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_ratio - 0.5).abs() < 0.08,
            "preview should follow source scroll to ~0.5, got {preview_ratio}"
        );

        // Preview -> Source sync
        preview.update(window, |p, cx| p.set_scroll_ratio_y(0.85, cx));
        window.run_until_parked();
        window.run_until_parked();
        let source_ratio = source.read_with(window, |s, _| s.scroll_ratio_y());
        assert!(
            (source_ratio - 0.85).abs() < 0.08,
            "source should follow preview scroll to ~0.85, got {source_ratio}"
        );

        // Disable sync scroll: scrolling source should no longer move preview
        workspace.update(window, |ws, cx| ws.set_split_sync_scroll(false, cx));
        window.run_until_parked();
        source.update(window, |s, cx| s.set_scroll_ratio_y(0.1, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_after_disable = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_after_disable - 0.85).abs() < 0.08,
            "preview should stay near 0.85 when sync scroll is disabled, got {preview_after_disable}"
        );

        // Re-enable sync scroll: preview immediately aligns with source
        workspace.update(window, |ws, cx| ws.set_split_sync_scroll(true, cx));
        window.run_until_parked();
        window.run_until_parked();
        let preview_after_reenable = preview.read_with(window, |p, _| p.scroll_ratio_y());
        assert!(
            (preview_after_reenable - 0.1).abs() < 0.08,
            "preview should align to source (~0.1) on re-enable, got {preview_after_reenable}"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
