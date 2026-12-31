//! Self-contained Git history panel (`GitHistoryPanel`) with pluggable async
//! loader, pagination, commit details loading, and extensible header slots.

use super::loader::{
    DEFAULT_HISTORY_PAGE_SIZE, GitHistoryLoadResult, GitHistoryLoader, GitHistoryQuery,
    LocalGitHistoryLoader,
};
use crate::components::{
    GitCommitDetails, GitGraph, GitGraphData, GitGraphEvent, Icon, IconButton, Tooltip,
};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, Render, SharedString, Subscription, Task, Window, div, prelude::*, px,
    rgb,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// Renderable content placed in [`GitHistoryPanel`]'s header leading or trailing slot.
#[derive(Clone)]
pub enum GitHistoryToolbarContent {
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

/// Extensible item registered into [`GitHistoryPanel`]'s header bar.
#[derive(Clone)]
pub struct GitHistoryToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: GitHistoryToolbarContent,
}

impl GitHistoryToolbarItem {
    /// Creates an icon button item with tooltip and click handler.
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitHistoryToolbarContent::Icon {
                icon,
                tooltip: tooltip.into(),
                active: None,
                debug_selector: None,
                on_click: Rc::new(on_click),
            },
        }
    }

    /// Creates a toolbar entry wrapping an arbitrary GPUI view entity.
    pub fn view(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitHistoryToolbarContent::View(view.into()),
        }
    }

    /// Creates a toolbar entry rendered lazily by a closure.
    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: GitHistoryToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// Dynamically highlights an icon toolbar button when `predicate` returns `true`.
    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let GitHistoryToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let GitHistoryToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Configuration for [`GitHistoryPanel`].
#[derive(Clone)]
pub struct GitHistoryPanelConfig {
    pub root: Option<PathBuf>,
    pub compare_branch: String,
    pub page_size: usize,
    pub horizontal: bool,
    pub show_header: bool,
    pub background_visible: bool,
    pub title: SharedString,
    pub show_hints: bool,
    pub hints: Vec<(SharedString, SharedString)>,
    pub show_refresh_button: bool,
    pub show_close_button: bool,
    pub panel_debug_selector: Option<SharedString>,
    pub close_debug_selector: Option<SharedString>,
    pub auto_load: bool,
    pub theme: Option<ThemePreset>,
    pub loader: Option<Arc<dyn GitHistoryLoader>>,
}

impl Default for GitHistoryPanelConfig {
    fn default() -> Self {
        Self {
            root: None,
            compare_branch: "master".into(),
            page_size: DEFAULT_HISTORY_PAGE_SIZE,
            horizontal: true,
            show_header: true,
            background_visible: true,
            title: "Git 日志".into(),
            show_hints: true,
            hints: vec![
                ("单击".into(), "查看提交".into()),
                ("点击文件".into(), "打开差异".into()),
            ],
            show_refresh_button: true,
            show_close_button: true,
            panel_debug_selector: Some("glint-git-history-panel".into()),
            close_debug_selector: Some("glint-git-history-close".into()),
            auto_load: true,
            theme: None,
            loader: None,
        }
    }
}

/// Events emitted by [`GitHistoryPanel`] to its host layout or workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitHistoryPanelEvent {
    CompareBranchChanged(String),
    SelectCommit {
        commit_id: String,
        file_path: Option<String>,
    },
    OpenCommit(String),
    OpenFile {
        commit: String,
        path: String,
    },
    OpenComparedFile {
        base: String,
        path: String,
    },
    OpenFilePreview {
        path: String,
    },
    CloseRequested,
}

struct RegisteredToolbarEntry {
    item: GitHistoryToolbarItem,
    seq: u64,
}

/// Self-contained Git history panel wrapping [`GitGraph`] with async loading,
/// pagination, commit details fetching, and customizable header slots.
pub struct GitHistoryPanel {
    config: GitHistoryPanelConfig,
    loader: Arc<dyn GitHistoryLoader>,
    graph: Entity<GitGraph>,
    compare_branch: String,
    history_limit: usize,
    file_filter: Option<String>,
    file_paths: HashMap<String, String>,
    graph_task: Option<Task<()>>,
    details_task: Option<Task<()>>,
    leading_items: Vec<RegisteredToolbarEntry>,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    focus: FocusHandle,
    _graph_sub: Subscription,
}

impl EventEmitter<GitHistoryPanelEvent> for GitHistoryPanel {}

impl Focusable for GitHistoryPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl GitHistoryPanel {
    pub fn new(root: impl Into<PathBuf>, cx: &mut Context<Self>) -> Self {
        let config = GitHistoryPanelConfig {
            root: Some(root.into()),
            ..GitHistoryPanelConfig::default()
        };
        Self::with_config(config, cx)
    }

    pub fn with_config(config: GitHistoryPanelConfig, cx: &mut Context<Self>) -> Self {
        let loader: Arc<dyn GitHistoryLoader> = config
            .loader
            .clone()
            .unwrap_or_else(|| Arc::new(LocalGitHistoryLoader));
        let initial_horizontal = config.horizontal;
        let initial_theme = config.theme;
        let compare_branch = config.compare_branch.clone();
        let page_size = config.page_size.max(1);
        let auto_load = config.auto_load && config.root.is_some();

        let graph = cx.new(|cx| {
            let mut graph = GitGraph::new(cx)
                .header_visible(false)
                .background_visible(false);
            graph.set_horizontal(initial_horizontal, cx);
            if let Some(theme) = initial_theme {
                graph.set_theme(theme, cx);
            }
            graph
        });

        let graph_sub = cx.subscribe(&graph, |this, _, event: &GitGraphEvent, cx| match event {
            GitGraphEvent::CompareBranch(branch) => {
                this.compare_branch = branch.clone();
                this.refresh(cx);
                cx.emit(GitHistoryPanelEvent::CompareBranchChanged(branch.clone()));
            }
            GitGraphEvent::SelectCommit(id) => {
                this.load_commit_details(id.clone(), cx);
                let file_path = this
                    .file_filter
                    .as_ref()
                    .and_then(|_| this.file_paths.get(id).cloned());
                cx.emit(GitHistoryPanelEvent::SelectCommit {
                    commit_id: id.clone(),
                    file_path,
                });
            }
            GitGraphEvent::OpenCommit(id) => {
                cx.emit(GitHistoryPanelEvent::OpenCommit(id.clone()));
            }
            GitGraphEvent::OpenFile { commit, path } => {
                cx.emit(GitHistoryPanelEvent::OpenFile {
                    commit: commit.clone(),
                    path: path.clone(),
                });
            }
            GitGraphEvent::OpenComparedFile { base, path } => {
                cx.emit(GitHistoryPanelEvent::OpenComparedFile {
                    base: base.clone(),
                    path: path.clone(),
                });
            }
            GitGraphEvent::OpenFilePreview { path } => {
                cx.emit(GitHistoryPanelEvent::OpenFilePreview { path: path.clone() });
            }
            GitGraphEvent::RefreshFiles => {
                this.reload_silent(cx);
            }
            GitGraphEvent::Refresh => {
                this.refresh(cx);
            }
            GitGraphEvent::LoadMore => {
                this.history_limit = this.history_limit.saturating_add(this.config.page_size.max(1));
                this.reload_silent(cx);
            }
            GitGraphEvent::ClearFileFilter => {
                this.clear_file_filter(cx);
            }
            GitGraphEvent::CloseRequested => {
                cx.emit(GitHistoryPanelEvent::CloseRequested);
            }
        });

        let mut panel = Self {
            config,
            loader,
            graph,
            compare_branch,
            history_limit: page_size,
            file_filter: None,
            file_paths: HashMap::new(),
            graph_task: None,
            details_task: None,
            leading_items: Vec::new(),
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            focus: cx.focus_handle(),
            _graph_sub: graph_sub,
        };
        if auto_load {
            panel.refresh(cx);
        }
        panel
    }

    pub fn graph(&self) -> &Entity<GitGraph> {
        &self.graph
    }

    pub fn root(&self) -> Option<&PathBuf> {
        self.config.root.as_ref()
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.config.root == root {
            return;
        }
        self.config.root = root;
        self.compare_branch = self.config.compare_branch.clone();
        self.history_limit = self.config.page_size.max(1);
        self.file_filter = None;
        self.file_paths.clear();
        self.graph_task = None;
        self.details_task = None;
        self.graph.update(cx, |g, cx| g.reset(cx));
        if self.config.auto_load && self.config.root.is_some() {
            self.refresh(cx);
        } else {
            cx.notify();
        }
    }

    pub fn set_loader(&mut self, loader: Arc<dyn GitHistoryLoader>, cx: &mut Context<Self>) {
        self.loader = loader;
        cx.notify();
    }

    pub fn set_horizontal(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        self.config.horizontal = horizontal;
        self.graph
            .update(cx, |g, cx| g.set_horizontal(horizontal, cx));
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
            self.graph.update(cx, |g, cx| match theme {
                Some(t) => g.set_theme(t, cx),
                None => g.clear_theme(cx),
            });
            cx.notify();
        }
    }

    pub fn set_compare_branch(&mut self, branch: impl Into<String>, cx: &mut Context<Self>) {
        self.compare_branch = branch.into();
        self.refresh(cx);
    }

    pub fn show_file_history(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.file_filter = Some(path.into());
        self.file_paths.clear();
        self.history_limit = self.config.page_size.max(1);
        self.refresh(cx);
    }

    pub fn clear_file_filter(&mut self, cx: &mut Context<Self>) {
        self.file_filter = None;
        self.file_paths.clear();
        self.history_limit = self.config.page_size.max(1);
        self.refresh(cx);
    }

    pub fn select_commit(&mut self, id: &str, cx: &mut Context<Self>) {
        self.graph.update(cx, |g, cx| g.select_commit(id, cx));
    }

    pub fn set_data(&mut self, data: GitGraphData, cx: &mut Context<Self>) {
        self.graph.update(cx, |g, cx| g.set_data(data, cx));
    }

    pub fn set_commit_details(&mut self, details: GitCommitDetails, cx: &mut Context<Self>) {
        self.graph
            .update(cx, |g, cx| g.set_commit_details(details, cx));
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load_history(true, cx);
    }

    pub fn reload_silent(&mut self, cx: &mut Context<Self>) {
        self.load_history(false, cx);
    }

    fn load_history(&mut self, show_loading: bool, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        self.graph_task = None;
        if show_loading {
            self.graph.update(cx, |g, cx| g.set_loading(cx));
        }
        let query = GitHistoryQuery {
            root,
            compare_branch: self.compare_branch.clone(),
            limit: self.history_limit.max(1),
            file_filter: self.file_filter.clone(),
        };
        let future = self.loader.load_history(query);
        let work = cx.background_executor().spawn(future);
        let graph = self.graph.downgrade();
        self.graph_task = Some(cx.spawn(async move |weak, cx| {
            let result: Result<GitHistoryLoadResult, String> = work.await;
            match result {
                Ok(loaded) => {
                    let _ = weak.update(cx, |this, _| {
                        this.file_paths = loaded.file_paths;
                    });
                    let _ = graph.update(cx, |g, cx| g.set_data(loaded.data, cx));
                }
                Err(error) => {
                    let _ = graph.update(cx, |g, cx| g.set_error(error, cx));
                }
            }
        }));
    }

    fn load_commit_details(&mut self, commit_id: String, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let id = commit_id.clone();
        let future = self.loader.load_commit_details(root, commit_id);
        let work = cx.background_executor().spawn(future);
        let graph = self.graph.downgrade();
        self.details_task = Some(cx.spawn(async move |_, cx| {
            let result = work.await;
            let _ = graph.update(cx, |g, cx| match result {
                Ok(details) => g.set_commit_details(details, cx),
                Err(error) => g.set_details(&id, error, cx),
            });
        }));
    }

    fn upsert_entry(
        list: &mut Vec<RegisteredToolbarEntry>,
        next_seq: &mut u64,
        item: GitHistoryToolbarItem,
    ) {
        let seq = *next_seq;
        *next_seq = next_seq.saturating_add(1);
        if let Some(existing) = list.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            list.push(RegisteredToolbarEntry { item, seq });
        }
        list.sort_by_key(|e| (e.item.order, e.seq));
    }

    pub fn register_leading_item(
        &mut self,
        item: GitHistoryToolbarItem,
        cx: &mut Context<Self>,
    ) {
        Self::upsert_entry(&mut self.leading_items, &mut self.next_toolbar_seq, item);
        cx.notify();
    }

    pub fn unregister_leading_item(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self.leading_items.iter().position(|e| e.item.id.as_ref() == id) else {
            return false;
        };
        self.leading_items.remove(pos);
        cx.notify();
        true
    }

    pub fn clear_leading_items(&mut self, cx: &mut Context<Self>) {
        if !self.leading_items.is_empty() {
            self.leading_items.clear();
            cx.notify();
        }
    }

    pub fn leading_item_ids(&self) -> Vec<&str> {
        self.leading_items
            .iter()
            .map(|e| e.item.id.as_ref())
            .collect()
    }

    pub fn register_toolbar_item(
        &mut self,
        item: GitHistoryToolbarItem,
        cx: &mut Context<Self>,
    ) {
        Self::upsert_entry(&mut self.toolbar_items, &mut self.next_toolbar_seq, item);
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
        self.register_toolbar_item(GitHistoryToolbarItem::icon(id, icon, tooltip, on_click), cx);
    }

    pub fn register_toolbar_view(
        &mut self,
        id: impl Into<SharedString>,
        view: impl Into<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(GitHistoryToolbarItem::view(id, view), cx);
    }

    pub fn register_toolbar_element(
        &mut self,
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(GitHistoryToolbarItem::custom(id, render_fn), cx);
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

    fn render_items(
        items: &[RegisteredToolbarEntry],
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme.palette();
        let cloned: Vec<GitHistoryToolbarItem> = items.iter().map(|e| e.item.clone()).collect();
        cloned
            .into_iter()
            .map(|item| match item.content {
                GitHistoryToolbarContent::Icon {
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
                        .id(SharedString::from(format!("glint-git-hist-tb-{}", item.id)))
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
                GitHistoryToolbarContent::View(view) => view.into_any_element(),
                GitHistoryToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }
}

impl Render for GitHistoryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let t = theme.tokens();
        let panel_selector = self.config.panel_debug_selector.clone();
        let close_selector = self
            .config
            .close_debug_selector
            .clone()
            .unwrap_or_else(|| "glint-git-history-close".into());

        let header = if self.config.show_header {
            let leading = Self::render_items(&self.leading_items, theme, window, cx);
            let trailing = Self::render_items(&self.toolbar_items, theme, window, cx);
            let hints = self.config.show_hints.then(|| {
                self.config
                    .hints
                    .iter()
                    .map(|(key, label)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(3.))
                                    .bg(rgb(t.surface_subtle))
                                    .text_size(px(10.))
                                    .text_color(rgb(t.text_muted))
                                    .child(key.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(t.text_muted))
                                    .child(label.clone()),
                            )
                    })
                    .collect::<Vec<_>>()
            });
            Some(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .h(px(22.))
                            .px_2()
                            .rounded(px(5.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::Workflow.render(12.).text_color(rgb(t.accent)))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.text))
                                    .child(self.config.title.clone()),
                            ),
                    )
                    .children(leading)
                    .child(div().flex_1())
                    .when_some(hints, |bar, items| bar.children(items))
                    .children(trailing)
                    .when(self.config.show_refresh_button, |bar| {
                        bar.child(
                            IconButton::new(Icon::Refresh, "刷新 Git 日志")
                                .plain()
                                .theme(theme)
                                .render()
                                .debug_selector(|| "glint-git-history-refresh".into())
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        )
                    })
                    .when(self.config.show_close_button, |bar| {
                        bar.child(
                            IconButton::new(Icon::Close, "关闭底部 Git 日志")
                                .plain()
                                .theme(theme)
                                .render()
                                .debug_selector(move || close_selector.to_string())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(GitHistoryPanelEvent::CloseRequested);
                                })),
                        )
                    }),
            )
        } else {
            None
        };

        div()
            .id("glint-git-history-panel")
            .when_some(panel_selector, |el, sel| {
                el.debug_selector(move || sel.to_string())
            })
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .when(self.config.background_visible, |el| el.bg(rgb(t.panel)))
            .track_focus(&self.focus)
            .children(header)
            .child(div().flex_1().min_h_0().w_full().child(self.graph.clone()))
    }
}
