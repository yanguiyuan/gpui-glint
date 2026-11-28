use crate::storage;
use gpui::{
    App, AppContext, Context, Entity, Focusable, FontWeight, PathPromptOptions, Subscription,
    Window, div, prelude::*, px, rgb, rgba,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, CodeCard, CodeCardEvent, DocumentEditor,
        DocumentEvent, DropdownGroup, DropdownItem, GroupedDropdown, Icon, IconButton, MenuItem,
        SearchInput, SegmentOption, SegmentedControl, ShellRenderer, TextEntry, Toast, ToastHost,
        ToastKind, Tooltip, WorkspaceSlots, bind_document_editor_keys, bind_text_entry_keys,
        context_menu_surface, menu_separator,
    },
    theme::ThemePreset,
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

gpui::actions!(
    markdown_workspace,
    [
        NewDocument,
        OpenDocument,
        SaveDocument,
        CloseDocument,
        FindInDocument,
        QuitWorkspace
    ]
);

struct OpenDoc {
    title_rename: Option<gpui::Task<()>>,
    id: u64,
    path: PathBuf,
    markdown: String,
    persistence: Arc<storage::SaveSession>,
    autosave: Option<gpui::Task<()>>,
    editor: Entity<DocumentEditor>,
    source: Entity<CodeCard>,
    source_mode: bool,
    _subscriptions: Vec<Subscription>,
}

struct SidebarMenu {
    path: PathBuf,
    position: gpui::Point<gpui::Pixels>,
}

pub struct MarkdownWorkspace {
    pub focus: gpui::FocusHandle,
    shell: Option<ShellRenderer>,
    more_menu: Entity<GroupedDropdown>,
    root: PathBuf,
    recent: Vec<PathBuf>,
    sidebar_filter: usize,
    sidebar_menu: Option<SidebarMenu>,
    documents: Vec<OpenDoc>,
    active: Option<u64>,
    next_id: u64,
    theme: ThemePreset,
    sidebar_visible: bool,
    search: Entity<TextEntry>,
    doc_search: Entity<TextEntry>,
    doc_search_open: bool,
    doc_search_match: Option<(usize, usize)>,
    notice: String,
    toasts: Entity<ToastHost>,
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
        let mut this = Self {
            toasts,
            focus: cx.focus_handle(),
            shell: None,
            more_menu,
            recent: Vec::new(),
            sidebar_filter: 0,
            sidebar_menu: None,
            documents: Vec::new(),
            active: None,
            next_id: 1,
            theme: ThemePreset::Sage,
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
            this.sidebar_filter = match session["sidebar_filter"].as_u64() {
                Some(1) => 1,
                Some(2) => 2,
                _ => 0,
            };
            if let Some(theme) = session["theme"].as_str().and_then(ThemePreset::from_id) {
                this.theme = theme;
            }
            if let Some(tabs) = session["tabs"].as_array() {
                for tab in tabs.iter().filter_map(|v| v.as_str()) {
                    if let Some(path) = this
                        .recent
                        .iter()
                        .find(|p| p.file_name().is_some_and(|n| n == tab))
                        .cloned()
                    {
                        this.open_path(path, cx);
                    }
                }
            }
            if let Some(active) = session["active"].as_str() {
                this.active = this
                    .documents
                    .iter()
                    .find(|d| d.path.file_name().is_some_and(|n| n == active))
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
        this
    }

    /// Moves a path to the front of the recent history (deduplicated).
    fn touch_recent(&mut self, path: PathBuf) {
        self.recent.retain(|recent| recent != &path);
        self.recent.insert(0, path);
        self.recent.truncate(50);
    }

    fn persist_session(&mut self) {
        let session = serde_json::json!({
            "theme": self.theme.id(),
            "sidebar_visible": self.sidebar_visible,
            "recent": self.recent.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "sidebar_filter": self.sidebar_filter,
            "tabs": self.documents.iter().map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "active": self.documents.iter().find(|d| Some(d.id) == self.active).map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned()),
        });
        if let Err(error) =
            storage::atomic_write(&self.root.join("session.json"), &session.to_string())
        {
            self.notice = format!("保存工作区状态失败：{error}");
        }
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(doc) = self.documents.iter().find(|d| d.path == path) {
            self.active = Some(doc.id);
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
            let editor = cx.new(|cx| {
                DocumentEditor::new(cx, &markdown)
                    .theme(self.theme)
                    .rounded_corners(false)
                    .toc_collapsed(true)
                    .title(storage::title(&path), cx)
            });
            let source =
                cx.new(|cx| CodeCard::new(cx, "markdown", markdown.clone()).theme(self.theme));
            let query = self.search.read(cx).value().trim().to_owned();
            editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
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
                });
            let source_subscription = cx.subscribe(&source, move |this, _, event, cx| {
                if let CodeCardEvent::Changed(content) = event {
                    this.changed(id, content.to_string(), cx);
                }
            });
            self.documents.push(OpenDoc {
                id,
                path: path.clone(),
                persistence: Arc::new(storage::SaveSession::new(saved)),
                autosave: None,
                markdown,
                editor,
                source,
                source_mode: false,
                _subscriptions: vec![visual_subscription, source_subscription],
                title_rename: None,
            });
            self.touch_recent(path);
            self.active = Some(id);
        }
        self.persist_session();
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
        let source_mode = doc.source_mode;
        editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
        source.update(cx, |source, cx| source.set_search_query(query.clone(), cx));
        if query.is_empty() {
            self.doc_search_match = None;
        } else if source_mode {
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
        if doc.source_mode {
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
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            doc.markdown = content;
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
                let result = cx
                    .background_executor()
                    .spawn(async move { persistence.save(&path, &source, revision) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(true) => this.notice = "已保存到本机".into(),
                        Ok(false) => return,
                        Err(error) => {
                            this.notice = format!("保存失败，改动仍在当前标签中：{error}")
                        }
                    }
                    cx.notify();
                });
            }));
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
        match doc.persistence.save(&doc.path, &doc.markdown, revision) {
            Ok(_) => {
                self.notice = "已保存到本机".into();
                true
            }
            Err(error) => {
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
        self.refresh_search(cx);
        self.persist_session();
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
        self.refresh_search(cx);
        self.persist_session();
        self.notice = "已从最近列表移除".into();
        cx.notify();
    }

    fn rename_document_at(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_path(path, cx);
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            doc.source_mode = false;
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
        let rename_path = path.clone();
        let reveal_path = path.clone();
        let remove_path = path.clone();
        let menu = context_menu_surface("markdown-sidebar-menu", self.theme, 196.)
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
                MenuItem::new("sidebar-menu-delete", "删除文档")
                    .icon(Icon::Trash)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "sidebar-menu-delete".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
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

    fn rename_title(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        if !self.save(id) {
            cx.notify();
            return;
        }
        if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
            match storage::rename(&doc.path, name) {
                Ok(path) => {
                    if let Some(recent) = self.recent.iter_mut().find(|recent| **recent == doc.path)
                    {
                        *recent = path.clone();
                    }
                    doc.path = path;
                    doc.editor.update(cx, |editor, cx| {
                        editor.set_title(storage::title(&doc.path), cx)
                    });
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
        self.refresh_search(cx);
        self.persist_session();
        cx.notify();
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

    fn set_source_mode(&mut self, source_mode: bool, cx: &mut Context<Self>) {
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| Some(d.id) == self.active)
        {
            if doc.source_mode == source_mode {
                return;
            }
            if doc.source_mode {
                if doc.editor.read(cx).markdown() != doc.markdown {
                    doc.editor
                        .update(cx, |editor, cx| editor.set_markdown(&doc.markdown, cx));
                }
            } else if doc.source.read(cx).content() != doc.markdown {
                doc.source.update(cx, |source, cx| {
                    source.sync_content(doc.markdown.clone(), cx)
                });
            }
            doc.source_mode = source_mode;
        }
        cx.notify();
    }

    fn menu_action(&mut self, action: &str, _window: &mut Window, cx: &mut Context<Self>) {
        match action {
            "新建文档" => self.create_document(cx),
            "打开 Markdown…" => self.import_documents(cx),
            "打开文档库" => cx.reveal_path(&self.root),
            "导出 Markdown…" => self.export_document(cx),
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
        for doc in &self.documents {
            doc.editor
                .update(cx, |editor, cx| editor.set_theme(self.theme, cx));
            doc.source
                .update(cx, |source, cx| source.set_theme(theme, cx));
        }
        self.persist_session();
        cx.notify();
    }
}

impl Render for MarkdownWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.toasts
            .update(cx, |host, cx| host.set_theme(self.theme, cx));
        let p = self.theme.palette();
        let active_doc = self.documents.iter().find(|d| Some(d.id) == self.active);
        let title = active_doc
            .map(|d| storage::title(&d.path))
            .unwrap_or_else(|| "文档工作区".into());
        window.set_window_title(&format!("{title} — Glint Markdown"));
        let source_mode = active_doc.is_some_and(|d| d.source_mode);
        let preview = active_doc.is_some_and(|d| d.editor.read(cx).is_preview());
        let has_document = active_doc.is_some();
        let mut groups = vec![
            DropdownGroup::new("工作区")
                .item(DropdownItem::new("新建文档").icon(Icon::Plus))
                .item(DropdownItem::new("打开 Markdown…").icon(Icon::Upload))
                .item(DropdownItem::new("打开文档库").icon(Icon::Folders)),
        ];
        if has_document {
            groups.push(
                DropdownGroup::new("当前文档")
                    .item(DropdownItem::new("保存").icon(Icon::CheckCircle))
                    .item(DropdownItem::new("复制 Markdown").icon(Icon::Copy))
                    .item(DropdownItem::new("导出 Markdown…").icon(Icon::Download))
                    .item(DropdownItem::new("关闭文档").icon(Icon::Close)),
            );
            if !source_mode {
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
                            this.persist_session();
                            cx.notify();
                        }))
                        .child(Icon::Sidebar.render(18.).text_color(rgb(p.text_muted))),
                    if self.sidebar_visible {
                        "收起文档列表"
                    } else {
                        "展开文档列表"
                    },
                )
                .render(cx),
            )
            .child(
                if active_doc.is_some_and(|doc| !doc.path.starts_with(&self.root)) {
                    div()
                        .min_w_0()
                        .max_w(px(420.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(
                            active_doc
                                .map(|doc| display_path(&doc.path))
                                .unwrap_or_default(),
                        )
                } else {
                    div().child("本机工作区")
                },
            )
            .child(gpui_glint::components::window_drag_region())
            .when(has_document, |bar| {
                bar.child(
                    SegmentedControl::new([SegmentOption::new("排版"), SegmentOption::new("源码")])
                        .id("markdown-editor-mode")
                        .theme(self.theme)
                        .selected(usize::from(source_mode))
                        .on_change(move |index, _, cx| {
                            workspace.update(cx, |this, cx| this.set_source_mode(index == 1, cx));
                        }),
                )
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
        let visible_paths: Vec<&PathBuf> = self
            .recent
            .iter()
            .filter(|path| match self.sidebar_filter {
                1 => path.starts_with(&self.root),
                2 => !path.starts_with(&self.root),
                _ => true,
            })
            .collect();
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
            let path = path.clone();
            let right_path = path.clone();
            list = list.child(
                div()
                    .id(("library-document", matches))
                    .debug_selector({
                        let title = name.clone();
                        move || format!("library-document:{title}")
                    })
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .bg(if dark {
                        rgba(if selected { 0xffffff26 } else { 0x00000000 })
                    } else {
                        rgb(if selected { p.surface } else { p.panel })
                    })
                    .text_color(rgb(if selected { p.text } else { p.text_muted }))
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
                            });
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_path(path.clone(), cx)))
                    .child(Icon::Text.render(14.))
                    .child(div().min_w_0().text_ellipsis().child(name)),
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
                                .on_click(cx.listener(|this, _, _, cx| this.create_document(cx))),
                            "新建文档 · ⌘/Ctrl N",
                        )
                        .render(cx),
                    ),
            )
            .child(
                SearchInput::new("搜索文档")
                    .theme(self.theme)
                    .width(218.)
                    .control(self.search.clone())
                    .render(),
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
                        .theme(self.theme)
                        .selected(self.sidebar_filter)
                        .on_change(move |index, _, cx| {
                            workspace_entity.update(cx, |this, cx| {
                                this.sidebar_filter = index;
                                this.persist_session();
                                cx.notify();
                            });
                        })
                        .render(),
                    )
            })
            .child(list)
            .child(
                Button::new("打开 Markdown…")
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.import_documents(cx))),
            );

        let mut content = div().relative().size_full().min_w_0();
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
            if doc.source_mode {
                content = content.child(
                    div()
                        .id("markdown-source-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .child(doc.source.clone()),
                );
            } else {
                let status_message = self.notice.clone();
                doc.editor.update(cx, |editor, cx| {
                    editor.set_status_message(Some(status_message), cx)
                });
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
                    .child(
                        Button::new("新建文档")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.create_document(cx))),
                    ),
            );
        }
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context("MarkdownWorkspace")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.sidebar_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }),
            )
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.sidebar_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &NewDocument, _, cx| this.create_document(cx)))
            .on_action(cx.listener(|this, _: &OpenDocument, _, cx| this.import_documents(cx)))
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
            .child(if let Some(shell) = &self.shell {
                shell(WorkspaceSlots {
                    topbar: topbar.into_any_element(),
                    sidebar: sidebar.into_any_element(),
                    sidebar_width: 244.,
                    sidebar_visible: self.sidebar_visible,
                    sidebar_resize_handle: None,
                    content: content.into_any_element(),
                    theme: self.theme,
                })
            } else {
                AppLayout::new(topbar, sidebar, content)
                    .sidebar_width(244.)
                    .sidebar_visible(self.sidebar_visible)
                    .theme(self.theme)
                    .into_any_element()
            })
            .child(self.toasts.clone())
            .children(self.sidebar_context_menu(cx))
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
        ]);
    }
}

#[allow(dead_code)]
pub fn open_external(
    workspace: &Entity<MarkdownWorkspace>,
    path: PathBuf,
    cx: &mut App,
) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[gpui::test]
    fn ctrl_f_opens_document_search_steps_matches_and_escape_closes(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_workspace_keys);
        let dir = tempfile::tempdir().unwrap();
        storage::create(
            dir.path(),
            "测试文档",
            "第一段 关键词\n\n第二段 关键词\n",
        )
        .unwrap();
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
    fn sidebar_context_menu_deletes_workspace_document(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = storage::create(dir.path(), "旧文档", "正文\n").unwrap();
        let (workspace, window) =
            cx.add_window_view(|_, cx| MarkdownWorkspace::new(dir.path().to_path_buf(), cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();
        let row = window
            .debug_bounds("library-document:旧文档")
            .expect("sidebar item must render");
        window.simulate_mouse_down(
            row.center(),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let delete_item = window
            .debug_bounds("sidebar-menu-delete")
            .expect("context menu must offer delete");
        window.simulate_click(delete_item.center(), Default::default());
        window.run_until_parked();
        assert!(!path.exists(), "workspace file must be deleted from disk");
        workspace.read_with(window, |ws, _| {
            assert!(!ws.recent.contains(&path));
            assert!(!ws.documents.iter().any(|d| d.path == path));
        });
    }
}
