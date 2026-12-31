//! Standalone, virtualized file directory tree panel (`FileTreePanel`) with
//! pluggable async loading, optional Git status indicators, sticky ancestor
//! headers, fold animations, and extensible header/context-menu slots.

use super::loader::{FileTreeEntry, FileTreeLoadPage, FileTreeLoader, LocalFileTreeLoader};
use crate::components::file_preview::file_or_folder_icon;
use crate::components::{
    Icon, IconButton, PopupMenuAction, PopupMenuEntry, Skeleton, Tooltip, TreeGitStatus,
    context_menu_surface_with_preferences, open_context_popup,
};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, Render, SharedString, Task, UniformListScrollHandle, Window, div, prelude::*, px,
    rgb,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ROW_HEIGHT: f32 = 26.;
const MAX_STICKY_DEPTH: usize = 5;
const FOLD_ANIM_DURATION: Duration = Duration::from_millis(160);

/// Renderable content placed in [`FileTreePanel`]'s header toolbar.
#[derive(Clone)]
pub enum FileTreeToolbarContent {
    Icon {
        icon: Icon,
        tooltip: SharedString,
        active: Option<Rc<dyn Fn(&App) -> bool>>,
        debug_selector: Option<SharedString>,
        on_click: Rc<dyn Fn(&mut Window, &mut App)>,
    },
    View(AnyView),
    Builder(Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> AnyElement>),
}

/// Extensible item registered into [`FileTreePanel`]'s header bar.
#[derive(Clone)]
pub struct FileTreeToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: FileTreeToolbarContent,
}

impl FileTreeToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: FileTreeToolbarContent::Icon {
                icon,
                tooltip: tooltip.into(),
                active: None,
                debug_selector: None,
                on_click: Rc::new(on_click),
            },
        }
    }

    pub fn view(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: FileTreeToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: FileTreeToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let FileTreeToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let FileTreeToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Metadata passed to a custom [`FileTreeContextMenuBuilder`].
#[derive(Clone, Debug)]
pub struct FileTreeContextMenuInfo {
    pub path: String,
    pub name: String,
    pub directory: bool,
    pub previewable: bool,
    pub expanded: bool,
}

/// Hook allowing hosts to append custom right-click menu entries to tree nodes.
pub type FileTreeContextMenuBuilder =
    Rc<dyn Fn(&FileTreeContextMenuInfo, &App) -> Vec<PopupMenuEntry>>;

/// Configuration for [`FileTreePanel`].
#[derive(Clone)]
pub struct FileTreePanelConfig {
    pub root: Option<PathBuf>,
    pub title: SharedString,
    pub show_header: bool,
    pub background_visible: bool,
    pub show_refresh_button: bool,
    pub show_collapse_all_button: bool,
    pub show_git_status: bool,
    pub history_action: bool,
    pub reveal_in_project_action: bool,
    pub auto_load: bool,
    pub theme: Option<ThemePreset>,
    pub loader: Option<Arc<dyn FileTreeLoader>>,
    pub entry_debug_selector_prefix: SharedString,
    pub sticky_debug_selector_prefix: SharedString,
    pub git_status_debug_selector_prefix: SharedString,
}

impl Default for FileTreePanelConfig {
    fn default() -> Self {
        Self {
            root: None,
            title: "文件目录".into(),
            show_header: true,
            background_visible: true,
            show_refresh_button: true,
            show_collapse_all_button: true,
            show_git_status: true,
            history_action: false,
            reveal_in_project_action: false,
            auto_load: true,
            theme: None,
            loader: None,
            entry_debug_selector_prefix: "preview-entry".into(),
            sticky_debug_selector_prefix: "preview-sticky-entry".into(),
            git_status_debug_selector_prefix: "preview-git-status".into(),
        }
    }
}

/// Events emitted by [`FileTreePanel`] to its host layout or workspace.
#[derive(Clone, Debug)]
pub enum FileTreePanelEvent {
    OpenFile(String),
    HistoryRequested { path: String },
    RevealInProject { path: String },
    GitStatusesUpdated { has_changes: bool },
    DirectoryRefreshed { silent: bool, elapsed: Duration },
}

#[derive(Clone, Copy)]
struct FolderFoldAnimation {
    opening: bool,
    generation: usize,
}

#[derive(Default)]
struct FolderNode {
    expanded: bool,
    entries: Option<Vec<FileTreeEntry>>,
    loading: Option<u64>,
    error: Option<String>,
}

struct TreeContextMenu {
    path: String,
    name: String,
    directory: bool,
    previewable: bool,
    window: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    focus: FocusHandle,
}

struct RegisteredToolbarEntry {
    item: FileTreeToolbarItem,
    seq: u64,
}

/// Standalone directory tree panel with lazy async folder loading, optional
/// Git status indicators, sticky ancestor headers, fold animations, and
/// extensible toolbar / context menu slots.
pub struct FileTreePanel {
    config: FileTreePanelConfig,
    loader: Arc<dyn FileTreeLoader>,
    root_path: String,
    root_entries: Vec<FileTreeEntry>,
    loading: bool,
    error: Option<String>,
    selected_path: String,
    hovered_path: Option<String>,
    folders: HashMap<String, FolderNode>,
    folder_animations: HashMap<String, (FolderFoldAnimation, Task<()>)>,
    git_statuses: HashMap<String, TreeGitStatus>,
    has_git_changes: bool,
    next_request: u64,
    root_task: Option<Task<()>>,
    silent_refresh_task: Option<Task<()>>,
    git_status_task: Option<Task<()>>,
    folder_tasks: HashMap<u64, Task<()>>,
    scroll: UniformListScrollHandle,
    tree_menu: Option<TreeContextMenu>,
    context_menu_builder: Option<FileTreeContextMenuBuilder>,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    focus: FocusHandle,
}

impl EventEmitter<FileTreePanelEvent> for FileTreePanel {}

impl Focusable for FileTreePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FileTreePanel {
    pub fn new(root: impl Into<PathBuf>, cx: &mut Context<Self>) -> Self {
        let config = FileTreePanelConfig {
            root: Some(root.into()),
            ..FileTreePanelConfig::default()
        };
        Self::with_config(config, cx)
    }

    pub fn with_config(config: FileTreePanelConfig, cx: &mut Context<Self>) -> Self {
        let loader: Arc<dyn FileTreeLoader> = config
            .loader
            .clone()
            .unwrap_or_else(|| Arc::new(LocalFileTreeLoader::default()));
        let root_path = config
            .root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let auto_load = config.auto_load && config.root.is_some();

        let mut panel = Self {
            config,
            loader,
            root_path,
            root_entries: Vec::new(),
            loading: false,
            error: None,
            selected_path: String::new(),
            hovered_path: None,
            folders: HashMap::new(),
            folder_animations: HashMap::new(),
            git_statuses: HashMap::new(),
            has_git_changes: false,
            next_request: 0,
            root_task: None,
            silent_refresh_task: None,
            git_status_task: None,
            folder_tasks: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            tree_menu: None,
            context_menu_builder: None,
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            focus: cx.focus_handle(),
        };
        if auto_load {
            panel.refresh(cx);
        }
        panel
    }

    pub fn root(&self) -> Option<&PathBuf> {
        self.config.root.as_ref()
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.config.root == root {
            return;
        }
        self.config.root = root.clone();
        self.root_path = root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.root_entries.clear();
        self.loading = false;
        self.error = None;
        self.selected_path.clear();
        self.hovered_path = None;
        self.folders.clear();
        self.folder_animations.clear();
        self.folder_tasks.clear();
        self.root_task = None;
        self.silent_refresh_task = None;
        self.git_status_task = None;
        self.git_statuses.clear();
        self.has_git_changes = false;
        self.tree_menu = None;
        self.scroll = UniformListScrollHandle::new();
        if self.config.auto_load && self.config.root.is_some() {
            self.refresh(cx);
        } else {
            cx.notify();
        }
    }

    pub fn set_loader(&mut self, loader: Arc<dyn FileTreeLoader>, cx: &mut Context<Self>) {
        self.loader = loader;
        cx.notify();
    }

    pub fn set_header_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.config.show_header != visible {
            self.config.show_header = visible;
            cx.notify();
        }
    }

    pub fn set_background_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.config.background_visible != visible {
            self.config.background_visible = visible;
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: Option<ThemePreset>, cx: &mut Context<Self>) {
        if self.config.theme != theme {
            self.config.theme = theme;
            cx.notify();
        }
    }

    pub fn set_context_menu_builder(&mut self, builder: Option<FileTreeContextMenuBuilder>) {
        self.context_menu_builder = builder;
    }

    pub fn selected_path(&self) -> &str {
        &self.selected_path
    }

    pub fn set_selected_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        let next = path.into();
        if self.selected_path != next {
            self.selected_path = next;
            cx.notify();
        }
    }

    pub fn git_statuses(&self) -> &HashMap<String, TreeGitStatus> {
        &self.git_statuses
    }

    pub fn set_git_statuses(
        &mut self,
        statuses: HashMap<String, TreeGitStatus>,
        cx: &mut Context<Self>,
    ) {
        let has_changes = statuses
            .values()
            .any(|s| *s != TreeGitStatus::Ignored);
        if self.git_statuses != statuses || self.has_git_changes != has_changes {
            self.git_statuses = statuses;
            self.has_git_changes = has_changes;
            cx.notify();
        }
    }

    pub fn has_git_changes(&self) -> bool {
        self.has_git_changes
    }

    pub fn is_loading(&self) -> bool {
        self.loading || self.root_task.is_some()
    }

    pub fn is_silent_refreshing(&self) -> bool {
        self.silent_refresh_task.is_some()
    }

    pub fn is_git_status_loading(&self) -> bool {
        self.git_status_task.is_some()
    }

    pub fn expanded_directory_paths(&self) -> Vec<String> {
        self.folders
            .iter()
            .filter(|(_, node)| node.expanded && node.loading.is_none())
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub fn set_entries(
        &mut self,
        root_path: impl Into<String>,
        mut entries: Vec<FileTreeEntry>,
        truncated: bool,
        cx: &mut Context<Self>,
    ) {
        Self::append_truncation(&mut entries, truncated);
        self.root_path = root_path.into();
        self.root_entries = entries;
        self.loading = false;
        self.error = None;
        cx.notify();
    }

    pub fn set_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.loading = false;
        self.error = Some(error.into());
        cx.notify();
    }

    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        for node in self.folders.values_mut() {
            if node.expanded {
                node.expanded = false;
                changed = true;
            }
        }
        self.folder_animations.clear();
        if changed {
            cx.notify();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let target_dir = if self.root_path.is_empty() {
            root.to_string_lossy().into_owned()
        } else {
            self.root_path.clone()
        };
        self.folder_tasks.clear();
        for node in self.folders.values_mut() {
            if node.loading.take().is_some() {
                node.expanded = false;
            }
        }
        self.loading = true;
        self.error = None;
        if self.config.show_git_status {
            self.refresh_git_statuses(cx);
        }
        let started = Instant::now();
        let future = self.loader.read_directory(root.clone(), target_dir);
        let work = cx.background_executor().spawn(future);
        self.root_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let elapsed = started.elapsed();
            let _ = weak.update(cx, |this, cx| {
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                if let Some(task) = this.root_task.take() {
                    task.detach();
                }
                this.loading = false;
                match result {
                    Ok(mut page) => {
                        Self::append_truncation(&mut page.entries, page.truncated);
                        this.root_entries = page.entries;
                        this.error = None;
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.emit(FileTreePanelEvent::DirectoryRefreshed {
                    silent: false,
                    elapsed,
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn refresh_silent(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        if self.is_loading() || self.is_silent_refreshing() {
            return;
        }
        let target_root = if self.root_path.is_empty() {
            root.to_string_lossy().into_owned()
        } else {
            self.root_path.clone()
        };
        let expanded_dirs = self.expanded_directory_paths();
        let loader = self.loader.clone();
        let started = Instant::now();
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            let root_page = loader
                .read_directory(work_root.clone(), target_root)
                .await
                .ok()?;
            let mut refreshed_folders = Vec::with_capacity(expanded_dirs.len());
            for dir_path in expanded_dirs {
                let page = loader
                    .read_directory(work_root.clone(), dir_path.clone())
                    .await
                    .ok();
                refreshed_folders.push((dir_path, page));
            }
            Some((root_page, refreshed_folders))
        });
        self.silent_refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let elapsed = started.elapsed();
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.silent_refresh_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                if let Some((mut root_page, refreshed_folders)) = result {
                    Self::append_truncation(&mut root_page.entries, root_page.truncated);
                    this.root_entries = root_page.entries;
                    for (dir_path, page) in refreshed_folders {
                        match page {
                            Some(mut p) => {
                                if let Some(node) = this.folders.get_mut(&dir_path)
                                    && node.loading.is_none()
                                {
                                    Self::append_truncation(&mut p.entries, p.truncated);
                                    node.entries = Some(p.entries);
                                    node.error = None;
                                }
                            }
                            None => {
                                this.folders.remove(&dir_path);
                            }
                        }
                    }
                    // Invalidate cached entries for collapsed folders so they reload fresh next time.
                    for node in this.folders.values_mut() {
                        if !node.expanded && node.loading.is_none() {
                            node.entries = None;
                        }
                    }
                }
                cx.emit(FileTreePanelEvent::DirectoryRefreshed {
                    silent: true,
                    elapsed,
                });
                cx.notify();
            });
        }));
    }

    pub fn refresh_git_statuses(&mut self, cx: &mut Context<Self>) {
        if !self.config.show_git_status {
            return;
        }
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let future = self.loader.load_git_statuses(root.clone());
        let work = cx.background_executor().spawn(future);
        self.git_status_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.git_status_task.take() {
                    task.detach();
                }
                if this.config.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(statuses) = result {
                    let has_changes = statuses
                        .values()
                        .any(|s| *s != TreeGitStatus::Ignored);
                    this.git_statuses = statuses;
                    this.has_git_changes = has_changes;
                    cx.emit(FileTreePanelEvent::GitStatusesUpdated { has_changes });
                    cx.notify();
                }
            });
        }));
    }

    fn start_folder_animation(&mut self, path: String, opening: bool, cx: &mut Context<Self>) {
        let generation = self
            .folder_animations
            .get(&path)
            .map_or(0, |(anim, _)| anim.generation)
            .wrapping_add(1);
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FOLD_ANIM_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .folder_animations
                    .get(&key)
                    .is_some_and(|(anim, _)| anim.generation == generation)
                {
                    this.folder_animations.remove(&key);
                    cx.notify();
                }
            });
        });
        self.folder_animations.insert(
            path,
            (
                FolderFoldAnimation {
                    opening,
                    generation,
                },
                task,
            ),
        );
    }

    pub fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let need_load = {
            let node = self.folders.entry(path.clone()).or_default();
            node.expanded = !node.expanded;
            if node.expanded && node.entries.is_none() && node.loading.is_none() {
                self.next_request = self.next_request.saturating_add(1);
                node.loading = Some(self.next_request);
                node.error = None;
                Some(self.next_request)
            } else {
                None
            }
        };
        let opening = self
            .folders
            .get(&path)
            .is_some_and(|node| node.expanded);
        if let Some(request_id) = need_load
            && let Some(root) = self.config.root.clone()
        {
            if self.config.show_git_status {
                self.refresh_git_statuses(cx);
            }
            let dir_path = path.clone();
            let future = self.loader.read_directory(root.clone(), dir_path.clone());
            let work = cx.background_executor().spawn(future);
            let task = cx.spawn(async move |weak, cx| {
                let result: Result<FileTreeLoadPage, String> = work.await;
                let _ = weak.update(cx, |this, cx| {
                    if let Some(task) = this.folder_tasks.remove(&request_id) {
                        task.detach();
                    }
                    if this.config.root.as_ref() != Some(&root) {
                        return;
                    }
                    let Some(node) = this
                        .folders
                        .get_mut(&dir_path)
                        .filter(|n| n.loading == Some(request_id))
                    else {
                        return;
                    };
                    node.loading = None;
                    match result {
                        Ok(mut page) => {
                            Self::append_truncation(&mut page.entries, page.truncated);
                            node.entries = Some(page.entries);
                            node.error = None;
                        }
                        Err(err) => {
                            node.error = Some(err);
                        }
                    }
                    cx.notify();
                });
            });
            self.folder_tasks.insert(request_id, task);
        }
        self.start_folder_animation(path, opening, cx);
        cx.notify();
    }

    fn append_truncation(entries: &mut Vec<FileTreeEntry>, truncated: bool) {
        if truncated {
            entries.push(FileTreeEntry {
                name: "仅显示前 1000 项".into(),
                path: String::new(),
                directory: false,
                previewable: false,
            });
        }
    }

    pub fn register_toolbar_item(&mut self, item: FileTreeToolbarItem, cx: &mut Context<Self>) {
        let seq = self.next_toolbar_seq;
        self.next_toolbar_seq = self.next_toolbar_seq.saturating_add(1);
        if let Some(existing) = self.toolbar_items.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.toolbar_items.push(RegisteredToolbarEntry { item, seq });
        }
        self.toolbar_items.sort_by_key(|e| (e.item.order, e.seq));
        cx.notify();
    }

    pub fn register_toolbar_icon(
        &mut self,
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(FileTreeToolbarItem::icon(id, icon, tooltip, on_click), cx);
    }

    pub fn register_toolbar_view(
        &mut self,
        id: impl Into<SharedString>,
        view: impl Into<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(FileTreeToolbarItem::view(id, view), cx);
    }

    pub fn register_toolbar_element(
        &mut self,
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(FileTreeToolbarItem::custom(id, render_fn), cx);
    }

    pub fn unregister_toolbar_item(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self.toolbar_items.iter().position(|e| e.item.id.as_ref() == id) else {
            return false;
        };
        self.toolbar_items.remove(pos);
        cx.notify();
        true
    }

    pub fn clear_toolbar_items(&mut self, cx: &mut Context<Self>) {
        if !self.toolbar_items.is_empty() {
            self.toolbar_items.clear();
            cx.notify();
        }
    }

    pub fn toolbar_item_ids(&self) -> Vec<&str> {
        self.toolbar_items
            .iter()
            .map(|e| e.item.id.as_ref())
            .collect()
    }

    fn tree_rows_animated(
        &self,
        entries: &[FileTreeEntry],
        depth: usize,
        active_anim: Option<FolderFoldAnimation>,
        rows: &mut Vec<(FileTreeEntry, usize, Option<FolderFoldAnimation>)>,
    ) {
        if depth >= 64 {
            return;
        }
        for entry in entries {
            rows.push((entry.clone(), depth, active_anim));
            let closing = self
                .folder_animations
                .get(&entry.path)
                .is_some_and(|(anim, _)| !anim.opening);
            if let Some(node) = self
                .folders
                .get(&entry.path)
                .filter(|node| entry.directory && (node.expanded || closing))
            {
                let child_anim = self
                    .folder_animations
                    .get(&entry.path)
                    .map(|(anim, _)| *anim)
                    .or(active_anim);
                if let Some(children) = &node.entries {
                    if children.is_empty() {
                        rows.push((
                            FileTreeEntry {
                                name: "空目录".into(),
                                path: String::new(),
                                directory: false,
                                previewable: false,
                            },
                            depth + 1,
                            child_anim,
                        ));
                    } else {
                        self.tree_rows_animated(children, depth + 1, child_anim, rows);
                    }
                } else {
                    rows.push((
                        FileTreeEntry {
                            name: node
                                .error
                                .as_ref()
                                .map(|error| format!("读取失败：{error}（收起后展开重试）"))
                                .unwrap_or_else(|| "正在读取…".into()),
                            path: String::new(),
                            directory: false,
                            previewable: false,
                        },
                        depth + 1,
                        child_anim,
                    ));
                }
            }
        }
    }

    fn sticky_tree_ancestors(
        rows: &[(FileTreeEntry, usize)],
        scroll_top: f32,
    ) -> Vec<(FileTreeEntry, usize)> {
        if scroll_top <= 0.5 || rows.is_empty() {
            return Vec::new();
        }
        let max_row = rows.len() - 1;
        let ancestors_at = |probe: usize| -> Vec<usize> {
            let mut chain = Vec::new();
            let mut needed_depth = rows[probe].1;
            for idx in (0..probe).rev() {
                if needed_depth == 0 {
                    break;
                }
                let (ref entry, depth) = rows[idx];
                if entry.directory && depth < needed_depth {
                    chain.push(idx);
                    needed_depth = depth;
                }
            }
            chain.reverse();
            if chain.len() > MAX_STICKY_DEPTH {
                chain.truncate(MAX_STICKY_DEPTH);
            }
            chain
        };
        let base_probe = ((scroll_top / ROW_HEIGHT).floor() as usize).min(max_row);
        let mut ancestors = ancestors_at(base_probe);
        while !ancestors.is_empty() {
            let probe = (((scroll_top + ancestors.len() as f32 * ROW_HEIGHT) / ROW_HEIGHT).floor()
                as usize)
                .min(max_row);
            let next = ancestors_at(probe);
            let prev_len = ancestors.len();
            ancestors.retain(|idx| next.contains(idx));
            if ancestors.len() == prev_len {
                break;
            }
        }
        ancestors
            .into_iter()
            .filter_map(|idx| rows.get(idx).cloned())
            .collect()
    }

    fn entry_git_visual(
        &self,
        entry: &FileTreeEntry,
        sticky: bool,
        theme: ThemePreset,
    ) -> (bool, u32, Option<AnyElement>) {
        let p = theme.palette();
        let git_status = self.git_statuses.get(&entry.path).copied();
        let is_ignored = git_status == Some(TreeGitStatus::Ignored) || entry.name == ".git";
        let dimmed = if self.git_statuses.is_empty() {
            entry.name.starts_with('.') && entry.path != self.selected_path
        } else {
            is_ignored && entry.path != self.selected_path
        };
        let status_color = git_status.and_then(|status| status.color(theme));
        let text_color = status_color.unwrap_or_else(|| {
            if is_ignored || (!entry.directory && !entry.previewable) {
                p.text_muted
            } else {
                p.text
            }
        });
        let git_prefix = self.config.git_status_debug_selector_prefix.clone();
        let trailing = status_color.and_then(|color| {
            let path = entry.path.clone();
            if entry.directory {
                let mut dot = div()
                    .size(px(6.))
                    .rounded_full()
                    .flex_shrink_0()
                    .mr_1()
                    .bg(rgb(color));
                if !sticky && !path.is_empty() {
                    dot = dot.debug_selector(move || format!("{git_prefix}:{path}"));
                }
                Some(dot.into_any_element())
            } else {
                let badge = git_status?.badge()?;
                let mut label = div()
                    .flex_shrink_0()
                    .pr_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(color))
                    .child(badge);
                if !sticky && !path.is_empty() {
                    label = label.debug_selector(move || format!("{git_prefix}:{path}"));
                }
                Some(label.into_any_element())
            }
        });
        (dimmed, text_color, trailing)
    }

    fn relative_tree_path(&self, path: &str) -> Option<String> {
        if self.root_path.is_empty() {
            return None;
        }
        let relative = Path::new(path)
            .strip_prefix(Path::new(&self.root_path))
            .ok()?
            .to_string_lossy()
            .into_owned();
        (!relative.is_empty() && relative != path).then_some(relative)
    }

    fn tree_menu_entries(&self, state: &TreeContextMenu, cx: &Context<Self>) -> Vec<PopupMenuEntry> {
        let path = state.path.clone();
        let name = state.name.clone();
        let relative_path = self.relative_tree_path(&path);
        let expanded = state.directory && self.folders.get(&path).is_some_and(|node| node.expanded);
        let mut items = Vec::new();
        if state.directory {
            let toggle_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-toggle-dir",
                    if expanded {
                        "收起目录"
                    } else {
                        "展开目录"
                    },
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        this.toggle_folder(toggle_path.clone(), cx);
                    },
                )
                .into(),
            );
        } else if state.previewable {
            let open_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-open-file",
                    "打开文件",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FileTreePanelEvent::OpenFile(open_path.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.config.reveal_in_project_action {
            let reveal_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal-in-project",
                    "转到项目",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FileTreePanelEvent::RevealInProject {
                            path: reveal_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.config.history_action {
            let history_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-file-history",
                    "查看文件改动历史",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FileTreePanelEvent::HistoryRequested {
                            path: history_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let copy_path = path.clone();
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-path",
                if state.directory {
                    "复制目录路径"
                } else {
                    "复制文件路径"
                },
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if let Some(rel) = relative_path {
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-copy-relative",
                    "复制相对路径",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(rel.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-name",
                "复制名称",
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(name.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if !path.starts_with("ssh://") {
            items.push(PopupMenuEntry::Separator);
            let reveal_label = crate::desktop::reveal_in_file_manager_label();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal",
                    reveal_label,
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        #[cfg(target_os = "macos")]
                        let _ = std::process::Command::new("open")
                            .arg("-R")
                            .arg(&path)
                            .spawn();
                        #[cfg(target_os = "windows")]
                        let _ = std::process::Command::new("explorer")
                            .arg(format!("/select,{path}"))
                            .spawn();
                        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                        if let Some(parent) = Path::new(&path).parent() {
                            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                        }
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if let Some(builder) = &self.context_menu_builder {
            let info = FileTreeContextMenuInfo {
                path: state.path.clone(),
                name: state.name.clone(),
                directory: state.directory,
                previewable: state.previewable,
                expanded,
            };
            let extra = builder(&info, cx);
            if !extra.is_empty() {
                items.push(PopupMenuEntry::Separator);
                items.extend(extra);
            }
        }
        items
    }

    fn tree_context_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.tree_menu.as_ref()?;
        if state.window != window.window_handle().window_id() {
            return None;
        }
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let menu = context_menu_surface_with_preferences("file-tree-panel-menu", theme, 212., cx)
            .debug_selector(|| "file-tree-panel-menu".into())
            .track_focus(&state.focus)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tree_menu = None;
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.tree_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .children(
                self.tree_menu_entries(state, cx)
                    .into_iter()
                    .map(|entry| entry.render(theme)),
            );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(40)
            .into_any_element(),
        )
    }

    fn render_tree_row(
        &self,
        entry: FileTreeEntry,
        depth: usize,
        expanded: bool,
        sticky: bool,
        row_anim: Option<FolderFoldAnimation>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let p = theme.palette();
        let path = entry.path.clone();
        let id_prefix = if sticky { "tree-sticky" } else { "tree-entry" };
        let sel_prefix = if sticky {
            self.config.sticky_debug_selector_prefix.clone()
        } else {
            self.config.entry_debug_selector_prefix.clone()
        };
        let anim_key = if entry.path.is_empty() {
            format!("{id_prefix}:{depth}:{}", entry.name)
        } else {
            format!("{id_prefix}:{}", entry.path)
        };
        let selected = !entry.path.is_empty() && entry.path == self.selected_path;
        let (dimmed, text_color, trailing) = self.entry_git_visual(&entry, sticky, theme);
        let row = div()
            .id(SharedString::from(format!("{id_prefix}:{path}")))
            .debug_selector(move || format!("{sel_prefix}:{path}"))
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .pl(px(8. + depth as f32 * 16.))
            .pr_2()
            .py_1()
            .rounded(px(6.))
            .when(selected, |row| row.bg(rgb(p.accent_tint)))
            .when(dimmed, |row| row.opacity(0.55))
            .when(
                !selected
                    && (self.hovered_path.as_deref() == Some(entry.path.as_str())
                        || self
                            .tree_menu
                            .as_ref()
                            .is_some_and(|menu| menu.path == entry.path))
                    && (entry.directory || entry.previewable || !entry.path.is_empty()),
                |row| row.bg(rgb(p.surface_subtle)),
            )
            .text_color(rgb(text_color))
            .child(
                div()
                    .w(px(14.))
                    .flex_shrink_0()
                    .when(entry.directory, |row| {
                        row.child(Icon::disclosure(12., expanded))
                    }),
            )
            .child(file_or_folder_icon(entry.directory, &entry.name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .children(trailing)
            .when(entry.directory || entry.previewable, |row| {
                let click_path = entry.path.clone();
                let hover_path = entry.path.clone();
                let is_dir = entry.directory;
                row.cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        let prev = this.hovered_path.clone();
                        if *hovered {
                            this.hovered_path = Some(hover_path.clone());
                        } else if this.hovered_path.as_deref() == Some(hover_path.as_str()) {
                            this.hovered_path = None;
                        }
                        if prev != this.hovered_path {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_dir {
                            this.toggle_folder(click_path.clone(), cx);
                        } else {
                            this.selected_path = click_path.clone();
                            cx.emit(FileTreePanelEvent::OpenFile(click_path.clone()));
                            cx.notify();
                        }
                    }))
            })
            .when(!entry.path.is_empty(), |row| {
                let right_path = entry.path.clone();
                let right_name = entry.name.clone();
                let is_directory = entry.directory;
                let is_previewable = entry.previewable;
                row.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        let state = TreeContextMenu {
                            path: right_path.clone(),
                            name: right_name.clone(),
                            directory: is_directory,
                            previewable: is_previewable,
                            window: window.window_handle().window_id(),
                            position: event.position,
                            focus,
                        };
                        let items = this.tree_menu_entries(&state, cx);
                        this.tree_menu =
                            (!open_context_popup(items, event.position, window, cx))
                                .then_some(state);
                        cx.notify();
                    }),
                )
            });
        if let Some(anim) = row_anim.filter(|_| !sticky) {
            use gpui::AnimationExt as _;
            return row
                .with_animation(
                    SharedString::from(format!(
                        "file-tree-panel-row-{}-{}:{anim_key}",
                        if anim.opening { "enter" } else { "exit" },
                        anim.generation
                    )),
                    gpui::Animation::new(FOLD_ANIM_DURATION).with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        let opacity = if anim.opening { t } else { 1. - t };
                        el.opacity(opacity)
                    },
                )
                .into_any_element();
        }
        row.into_any_element()
    }

    fn render_toolbar_items(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme.palette();
        let cloned: Vec<FileTreeToolbarItem> =
            self.toolbar_items.iter().map(|e| e.item.clone()).collect();
        cloned
            .into_iter()
            .map(|item| match item.content {
                FileTreeToolbarContent::Icon {
                    icon,
                    tooltip,
                    active,
                    debug_selector,
                    on_click,
                } => {
                    let is_active = active.as_ref().is_some_and(|pred| pred(cx));
                    let selector = debug_selector.unwrap_or_else(|| item.id.clone());
                    let btn = IconButton::new(icon, tooltip.clone())
                        .plain()
                        .theme(theme)
                        .render()
                        .id(SharedString::from(format!("glint-file-tree-tb-{}", item.id)))
                        .debug_selector(move || selector.to_string())
                        .when(is_active, |b| {
                            b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                        })
                        .on_click(move |_, window, cx| {
                            on_click(window, cx);
                        });
                    Tooltip::new(btn, tooltip)
                        .theme(theme)
                        .render(cx)
                        .into_any_element()
                }
                FileTreeToolbarContent::View(view) => view.into_any_element(),
                FileTreeToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }
}

impl Render for FileTreePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let p = theme.palette();
        let t = theme.tokens();

        let header = if self.config.show_header {
            let extras = self.render_toolbar_items(theme, window, cx);
            Some(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(rgb(t.border_subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(self.config.title.clone()),
                    )
                    .children(extras)
                    .when(self.config.show_collapse_all_button, |bar| {
                        bar.child(
                            IconButton::new(Icon::ChevronUp, "全部收起")
                                .plain()
                                .theme(theme)
                                .render()
                                .id("glint-file-tree-collapse-all")
                                .debug_selector(|| "glint-file-tree-collapse-all".into())
                                .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                        )
                    })
                    .when(self.config.show_refresh_button, |bar| {
                        bar.child(
                            IconButton::new(Icon::Refresh, "刷新目录")
                                .plain()
                                .theme(theme)
                                .render()
                                .id("glint-file-tree-refresh")
                                .debug_selector(|| "glint-file-tree-refresh".into())
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        )
                    }),
            )
        } else {
            None
        };

        let body: AnyElement = if self.loading && self.root_entries.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(Skeleton::new("ft-skel-1").width(140.).height(14.).theme(theme))
                .child(Skeleton::new("ft-skel-2").width(180.).height(14.).theme(theme))
                .child(Skeleton::new("ft-skel-3").width(120.).height(14.).theme(theme))
                .into_any_element()
        } else if let Some(err) = &self.error {
            div()
                .flex_1()
                .min_h_0()
                .p_4()
                .text_size(px(12.))
                .text_color(rgb(t.danger))
                .child(err.clone())
                .into_any_element()
        } else {
            let mut rows = Vec::new();
            self.tree_rows_animated(&self.root_entries, 0, None, &mut rows);
            if rows.is_empty() {
                div()
                    .id("file-preview-tree")
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("空目录")
                    .into_any_element()
            } else {
                let plain_rows: Vec<(FileTreeEntry, usize)> = rows
                    .iter()
                    .map(|(entry, depth, _)| (entry.clone(), *depth))
                    .collect();
                let base = &self.scroll.0.borrow().base_handle;
                let max_y = f32::from(base.max_offset().y).max(0.0);
                let scroll_top = (-f32::from(base.offset().y)).clamp(0.0, max_y);
                let sticky_rows = Self::sticky_tree_ancestors(&plain_rows, scroll_top);
                let rows = Rc::new(rows);
                let count = rows.len();
                div()
                    .id("file-preview-tree")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px(px(6.))
                    .py_1()
                    .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(
                        gpui::uniform_list(
                            "file-preview-tree-rows",
                            count,
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                range
                                    .map(|index| {
                                        let (entry, depth, row_anim) = rows[index].clone();
                                        let expanded = this
                                            .folders
                                            .get(&entry.path)
                                            .is_some_and(|node| node.expanded);
                                        this.render_tree_row(
                                            entry, depth, expanded, false, row_anim, cx,
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .h_full()
                        .w_full()
                        .track_scroll(&self.scroll),
                    )
                    .when(!sticky_rows.is_empty(), |tree| {
                        let sticky_items = sticky_rows
                            .into_iter()
                            .map(|(entry, depth)| {
                                let expanded = self
                                    .folders
                                    .get(&entry.path)
                                    .is_some_and(|node| node.expanded);
                                self.render_tree_row(entry, depth, expanded, true, None, cx)
                            })
                            .collect::<Vec<_>>();
                        tree.child(
                            div()
                                .debug_selector(|| "file-preview-tree-sticky".into())
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .px(px(6.))
                                .bg(rgb(p.panel))
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .shadow_sm()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                )
                                .children(sticky_items),
                        )
                    })
                    .into_any_element()
            }
        };

        let menu = self.tree_context_menu(window, cx);
        div()
            .id("glint-file-tree-panel")
            .debug_selector(|| "glint-file-tree-panel".into())
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(p.panel)))
            .text_size(px(12.5))
            .track_focus(&self.focus)
            .children(header)
            .child(body)
            .children(menu)
    }
}
