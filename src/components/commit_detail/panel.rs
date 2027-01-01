//! Self-contained commit detail panel (`CommitDetailPanel`) with copyable hash,
//! metadata header, prose commit body, and lazy-loading collapsible file diffs.

use super::loader::{CommitDetailLoader, LocalCommitDetailLoader};
use crate::components::{
    ChangeStatus, CodeCard, DiffCard, DiffStyle, GitCommitDetails, Icon, IconButton, RoundedCard,
    Tooltip,
};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, Render, ScrollHandle, SharedString, Task, Window, div, prelude::*, px,
    rgb,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Maximum number of changed files auto-expanded when commit details load.
pub const AUTO_EXPAND_FILE_LIMIT: usize = 10;

/// Renderable content placed in [`CommitDetailPanel`]'s header toolbar.
#[derive(Clone)]
pub enum CommitDetailToolbarContent {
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

/// Extensible item registered into [`CommitDetailPanel`]'s header bar.
#[derive(Clone)]
pub struct CommitDetailToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: CommitDetailToolbarContent,
}

impl CommitDetailToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: CommitDetailToolbarContent::Icon {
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
            content: CommitDetailToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: CommitDetailToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let CommitDetailToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let CommitDetailToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Configuration for [`CommitDetailPanel`].
#[derive(Clone)]
pub struct CommitDetailPanelConfig {
    pub root: Option<PathBuf>,
    pub commit: String,
    pub diff_style: DiffStyle,
    pub soft_wrap: bool,
    pub auto_expand_limit: usize,
    pub auto_load: bool,
    pub background_visible: bool,
    pub theme: Option<ThemePreset>,
    pub loader: Option<Arc<dyn CommitDetailLoader>>,
}

impl Default for CommitDetailPanelConfig {
    fn default() -> Self {
        Self {
            root: None,
            commit: String::new(),
            diff_style: DiffStyle::Classic,
            soft_wrap: true,
            auto_expand_limit: AUTO_EXPAND_FILE_LIMIT,
            auto_load: true,
            background_visible: true,
            theme: None,
            loader: None,
        }
    }
}

/// Events emitted by [`CommitDetailPanel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitDetailPanelEvent {
    OpenSingleFileDiff { commit: String, path: String },
    OpenSourceFile { path: String },
    DiffStyleChanged(DiffStyle),
    SoftWrapChanged(bool),
    DetailsLoaded { commit: String, file_count: usize },
}

struct CommitFileEntry {
    path: String,
    additions: Option<usize>,
    deletions: Option<usize>,
    status: Option<ChangeStatus>,
    collapsed: bool,
    loading: bool,
    card: Option<Entity<DiffCard>>,
    binary: bool,
    notice: Option<String>,
    error: Option<String>,
}

struct RegisteredToolbarEntry {
    item: CommitDetailToolbarItem,
    seq: u64,
}

fn format_commit_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 16 && trimmed.as_bytes().get(10).is_some_and(|b| *b == b'T' || *b == b' ') {
        format!("{} {}", &trimmed[..10], &trimmed[11..16])
    } else if trimmed.len() >= 10 {
        trimmed[..10].to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn split_message(msg: &str) -> (&str, Option<&str>) {
    let trimmed = msg.trim();
    if let Some((subject, body)) = trimmed.split_once('\n') {
        let body = body.trim();
        (subject.trim(), (!body.is_empty()).then_some(body))
    } else {
        (trimmed, None)
    }
}

/// Standalone panel displaying a commit's metadata, body, and collapsible file diffs.
pub struct CommitDetailPanel {
    config: CommitDetailPanelConfig,
    loader: Arc<dyn CommitDetailLoader>,
    details: Option<GitCommitDetails>,
    error: Option<String>,
    loading: bool,
    files: Vec<CommitFileEntry>,
    body_editor: Entity<CodeCard>,
    copied_hash: bool,
    copied_message: bool,
    scroll: ScrollHandle,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    load_gen: u64,
    _details_task: Option<Task<()>>,
    file_tasks: Vec<Task<()>>,
    focus: FocusHandle,
}

impl EventEmitter<CommitDetailPanelEvent> for CommitDetailPanel {}

impl Focusable for CommitDetailPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CommitDetailPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_config(CommitDetailPanelConfig::default(), cx)
    }

    pub fn with_config(config: CommitDetailPanelConfig, cx: &mut Context<Self>) -> Self {
        let loader = config
            .loader
            .clone()
            .unwrap_or_else(|| Arc::new(LocalCommitDetailLoader));
        let theme = config.theme;
        let body_editor = cx.new(|cx| {
            let mut card = CodeCard::new(cx, "text", "")
                .read_only(true)
                .show_header(false)
                .prose(true)
                .inherit_style(true);
            if let Some(theme) = theme {
                card.set_theme(theme, cx);
            }
            card
        });
        let auto_load = config.auto_load && config.root.is_some() && !config.commit.is_empty();
        let mut panel = Self {
            config,
            loader,
            details: None,
            error: None,
            loading: false,
            files: Vec::new(),
            body_editor,
            copied_hash: false,
            copied_message: false,
            scroll: ScrollHandle::new(),
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            load_gen: 0,
            _details_task: None,
            file_tasks: Vec::new(),
            focus: cx.focus_handle(),
        };
        if auto_load {
            panel.refresh(cx);
        }
        panel
    }

    pub fn set_commit(
        &mut self,
        root: Option<PathBuf>,
        commit: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.config.root = root;
        self.config.commit = commit.into();
        self.refresh(cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (Some(root), commit) = (self.config.root.clone(), self.config.commit.clone()) else {
            return;
        };
        if commit.is_empty() {
            return;
        }
        self.load_gen = self.load_gen.wrapping_add(1);
        let request_gen = self.load_gen;
        self.loading = true;
        self.error = None;
        self.copied_hash = false;
        self.copied_message = false;
        self.file_tasks.clear();
        let loader = self.loader.clone();
        self._details_task = Some(cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { loader.load_details(root, commit).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.load_gen != request_gen {
                    return;
                }
                this.loading = false;
                this.apply_details_result(result, cx);
            });
        }));
        cx.notify();
    }

    fn apply_details_result(
        &mut self,
        result: Result<GitCommitDetails, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(details) => {
                let commit_id = details.id.clone();
                self.config.commit = commit_id.clone();
                self.error = None;
                let limit = self.config.auto_expand_limit;
                let mut to_load = Vec::new();
                self.files = details
                    .files
                    .iter()
                    .enumerate()
                    .map(|(idx, f)| {
                        let collapsed = idx >= limit;
                        if !collapsed {
                            to_load.push(idx);
                        }
                        CommitFileEntry {
                            path: f.path.clone(),
                            additions: f.additions,
                            deletions: f.deletions,
                            status: f.status,
                            collapsed,
                            loading: false,
                            card: None,
                            binary: false,
                            notice: None,
                            error: None,
                        }
                    })
                    .collect();
                let body = split_message(&details.message).1.unwrap_or("").to_owned();
                let file_count = self.files.len();
                self.details = Some(details);
                self.body_editor
                    .update(cx, |card, cx| card.set_content(body, cx));
                cx.emit(CommitDetailPanelEvent::DetailsLoaded {
                    commit: commit_id,
                    file_count,
                });
                for idx in to_load {
                    self.load_file_diff(idx, cx);
                }
            }
            Err(err) => {
                self.error = Some(err);
                self.details = None;
                self.files.clear();
            }
        }
        cx.notify();
    }

    fn load_file_diff(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(root) = self.config.root.clone() else {
            return;
        };
        let commit = self.config.commit.clone();
        let Some(item) = self.files.get_mut(idx) else {
            return;
        };
        if item.loading || item.card.is_some() || item.binary || item.notice.is_some() || item.error.is_some() {
            return;
        }
        item.loading = true;
        let path = item.path.clone();
        let request_gen = self.load_gen;
        let loader = self.loader.clone();
        let task = cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { loader.load_file_diff(root, commit, path).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.load_gen != request_gen {
                    return;
                }
                let diff_style = this.config.diff_style;
                let soft_wrap = this.config.soft_wrap;
                let theme = this.config.theme;
                let Some(item) = this.files.get_mut(idx) else {
                    return;
                };
                item.loading = false;
                match result {
                    Ok(super::loader::CommitFileDiff::Lines(lines)) => {
                        let file_path = item.path.clone();
                        let card = cx.new(|cx| {
                            let mut card = DiffCard::from_lines(cx, "text", lines)
                                .path(file_path)
                                .diff_style(diff_style)
                                .soft_wrap(soft_wrap)
                                .header_visible(false)
                                .bridge_topbar_visible(false);
                            if let Some(theme) = theme {
                                card = card.theme(theme);
                            }
                            card
                        });
                        item.card = Some(card);
                    }
                    Ok(super::loader::CommitFileDiff::Binary) => {
                        item.binary = true;
                    }
                    Ok(super::loader::CommitFileDiff::Notice(msg)) => {
                        item.notice = Some(msg);
                    }
                    Err(err) => {
                        item.error = Some(err);
                    }
                }
                cx.notify();
            });
        });
        self.file_tasks.push(task);
    }

    pub fn toggle_file(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(item) = self.files.get_mut(idx) else {
            return;
        };
        item.collapsed = !item.collapsed;
        let expanded = !item.collapsed;
        if expanded {
            self.load_file_diff(idx, cx);
        }
        cx.notify();
    }

    pub fn set_all_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let mut to_load = Vec::new();
        for (idx, item) in self.files.iter_mut().enumerate() {
            item.collapsed = collapsed;
            if !collapsed {
                to_load.push(idx);
            }
        }
        for idx in to_load {
            self.load_file_diff(idx, cx);
        }
        cx.notify();
    }

    pub fn set_diff_style(&mut self, style: DiffStyle, cx: &mut Context<Self>) {
        if self.config.diff_style == style {
            return;
        }
        self.config.diff_style = style;
        for item in &self.files {
            if let Some(card) = &item.card {
                card.update(cx, |c, cx| c.set_diff_style(style, cx));
            }
        }
        cx.notify();
    }

    pub fn set_soft_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.soft_wrap == enabled {
            return;
        }
        self.config.soft_wrap = enabled;
        for item in &self.files {
            if let Some(card) = &item.card {
                card.update(cx, |c, cx| c.set_soft_wrap(enabled, cx));
            }
        }
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.config.theme = Some(theme);
        self.body_editor.update(cx, |c, cx| c.set_theme(theme, cx));
        for item in &self.files {
            if let Some(card) = &item.card {
                card.update(cx, |c, cx| c.set_theme(theme, cx));
            }
        }
        cx.notify();
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = None;
        self.body_editor.update(cx, |c, cx| c.clear_theme(cx));
        for item in &self.files {
            if let Some(card) = &item.card {
                card.update(cx, |c, cx| c.clear_theme(cx));
            }
        }
        cx.notify();
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn is_file_collapsed(&self, idx: usize) -> Option<bool> {
        self.files.get(idx).map(|f| f.collapsed)
    }

    pub fn file_has_card(&self, idx: usize) -> bool {
        self.files.get(idx).is_some_and(|f| f.card.is_some())
    }

    pub fn register_toolbar_item(
        &mut self,
        item: CommitDetailToolbarItem,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = self
            .toolbar_items
            .iter_mut()
            .find(|entry| entry.item.id == item.id)
        {
            existing.item = item;
        } else {
            let seq = self.next_toolbar_seq;
            self.next_toolbar_seq += 1;
            self.toolbar_items
                .push(RegisteredToolbarEntry { item, seq });
            self.toolbar_items
                .sort_by_key(|entry| (entry.item.order, entry.seq));
        }
        cx.notify();
    }

    pub fn unregister_toolbar_item(&mut self, id: &str, cx: &mut Context<Self>) {
        let prev = self.toolbar_items.len();
        self.toolbar_items
            .retain(|entry| entry.item.id.as_ref() != id);
        if self.toolbar_items.len() != prev {
            cx.notify();
        }
    }

    pub fn toolbar_item_ids(&self) -> Vec<SharedString> {
        self.toolbar_items
            .iter()
            .map(|entry| entry.item.id.clone())
            .collect()
    }

    fn short_hash(&self) -> String {
        let src = self
            .details
            .as_ref()
            .map(|d| d.id.as_str())
            .unwrap_or(self.config.commit.as_str());
        src.chars().take(8).collect()
    }

    fn render_toolbar_items(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme.palette();
        let items: Vec<_> = self
            .toolbar_items
            .iter()
            .map(|entry| entry.item.clone())
            .collect();
        items
            .into_iter()
            .map(|item| match item.content {
                CommitDetailToolbarContent::Icon {
                    icon,
                    tooltip,
                    active,
                    debug_selector,
                    on_click,
                } => {
                    let is_active = active.as_ref().is_some_and(|pred| pred(cx));
                    let btn = IconButton::new(icon, tooltip.clone())
                        .plain()
                        .theme(theme)
                        .render()
                        .id(SharedString::from(format!(
                            "commit-detail-toolbar-{}",
                            item.id
                        )))
                        .size(px(22.))
                        .when(is_active, |b| {
                            b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                        })
                        .on_click(move |_, window, cx| on_click(window, cx));
                    let el = if let Some(selector) = debug_selector {
                        btn.debug_selector(move || selector.to_string())
                    } else {
                        btn
                    };
                    Tooltip::new(el, tooltip)
                        .theme(theme)
                        .render(cx)
                        .into_any_element()
                }
                CommitDetailToolbarContent::View(view) => view.into_any_element(),
                CommitDetailToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }

    fn render_header(&self, theme: ThemePreset, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme.tokens();
        let short_hash = self.short_hash();
        let full_hash = self
            .details
            .as_ref()
            .map(|d| d.id.clone())
            .unwrap_or_else(|| self.config.commit.clone());
        let copied = self.copied_hash;
        let subject = self
            .details
            .as_ref()
            .map(|d| split_message(&d.message).0.to_owned())
            .unwrap_or_else(|| {
                if self.config.commit.is_empty() {
                    "未选择提交".to_owned()
                } else {
                    format!("正在加载提交 {short_hash}…")
                }
            });
        let author_meta = self
            .details
            .as_ref()
            .map(|d| format!("{} · {}", d.author, format_commit_date(&d.authored_at)));
        let total_files = self.files.len();
        let total_adds: usize = self.files.iter().filter_map(|f| f.additions).sum();
        let total_dels: usize = self.files.iter().filter_map(|f| f.deletions).sum();
        let all_collapsed = !self.files.is_empty() && self.files.iter().all(|f| f.collapsed);
        let soft_wrap = self.config.soft_wrap;
        let is_split = self.config.diff_style != DiffStyle::Classic;
        let toolbar_els = self.render_toolbar_items(theme, window, cx);

        div()
            .debug_selector(|| "glint-commit-detail-header".into())
            .min_h(px(38.))
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.border))
            .when(!short_hash.is_empty(), |bar| {
                bar.child(
                    Tooltip::new(
                        div()
                            .id("commit-detail-copy-hash")
                            .px_1p5()
                            .py(px(2.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .bg(rgb(t.accent_tint))
                            .text_color(rgb(t.accent))
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    full_hash.clone(),
                                ));
                                this.copied_hash = true;
                                cx.notify();
                            }))
                            .child(if copied {
                                Icon::CheckCircle.render(11.).text_color(rgb(t.accent))
                            } else {
                                Icon::GitBranch.render(11.).text_color(rgb(t.accent))
                            })
                            .child(short_hash),
                        if copied {
                            "已复制完整提交哈希"
                        } else {
                            "点击复制完整提交哈希"
                        },
                    )
                    .theme(theme)
                    .render(cx),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text))
                            .child(subject),
                    )
                    .when_some(author_meta, |row, meta| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(meta),
                        )
                    }),
            )
            .when(self.details.is_some(), |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(11.))
                        .font_family(crate::code_font::family())
                        .child(
                            div()
                                .text_color(rgb(t.text_muted))
                                .child(format!("{total_files} 个文件")),
                        )
                        .when(total_adds > 0, |s| {
                            s.child(div().text_color(rgb(t.success)).child(format!("+{total_adds}")))
                        })
                        .when(total_dels > 0, |s| {
                            s.child(div().text_color(rgb(t.danger)).child(format!("−{total_dels}")))
                        }),
                )
            })
            .children(toolbar_els)
            .child(
                div()
                    .id("commit-detail-style-toggle")
                    .debug_selector(|| "commit-detail-style-toggle".into())
                    .h(px(22.))
                    .px(px(8.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(t.border))
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(t.accent)).border_color(rgb(t.accent)))
                    .child(if is_split { "分栏" } else { "单栏" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = if this.config.diff_style == DiffStyle::Classic {
                            DiffStyle::Bridge
                        } else {
                            DiffStyle::Classic
                        };
                        this.set_diff_style(next, cx);
                        cx.emit(CommitDetailPanelEvent::DiffStyleChanged(next));
                    })),
            )
            .child(
                div()
                    .id("commit-detail-wrap-toggle")
                    .debug_selector(|| "commit-detail-wrap-toggle".into())
                    .h(px(22.))
                    .px(px(8.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(if soft_wrap { t.accent } else { t.border }))
                    .text_size(px(11.))
                    .text_color(rgb(if soft_wrap { t.accent } else { t.text_muted }))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(t.accent)))
                    .child("折行")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.config.soft_wrap;
                        this.set_soft_wrap(next, cx);
                        cx.emit(CommitDetailPanelEvent::SoftWrapChanged(next));
                    })),
            )
            .when(!self.files.is_empty(), |bar| {
                bar.child(
                    div()
                        .id("commit-detail-toggle-all")
                        .debug_selector(|| "commit-detail-toggle-all".into())
                        .h(px(22.))
                        .px(px(8.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                        .child(if all_collapsed {
                            "全部展开"
                        } else {
                            "全部折叠"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_all_collapsed(!all_collapsed, cx);
                        })),
                )
            })
    }

    fn render_file_card(
        &self,
        theme: ThemePreset,
        file_idx: usize,
        item: &CommitFileEntry,
        cx: &mut Context<Self>,
    ) -> RoundedCard {
        let t = theme.tokens();
        let collapsed = item.collapsed;
        let file_name = Path::new(&item.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.path);
        let file_icon = Icon::for_file_name(file_name);
        let status_color = item.status.map(|s| s.color(theme));
        let file_color = status_color.or_else(|| Icon::color_for_file_name(file_name));
        let binary = item.binary || (item.additions.is_none() && item.deletions.is_none());
        let open_diff_commit = self.config.commit.clone();
        let open_diff_path = item.path.clone();
        let open_source_path = item.path.clone();

        let header = div()
            .id(("commit-detail-file-header", file_idx))
            .h(px(34.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .bg(rgb(t.panel))
            .when(!collapsed, |h| h.border_b_1().border_color(rgb(t.border_subtle)))
            .hover(|s| s.bg(rgb(t.surface_subtle)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_file(file_idx, cx)))
            .child(
                if collapsed {
                    Icon::ChevronRight.render(13.)
                } else {
                    Icon::ChevronDown.render(13.)
                }
                .text_color(rgb(t.text_muted)),
            )
            .child(
                file_icon
                    .render(13.5)
                    .text_color(rgb(file_color.unwrap_or(t.text_muted))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(crate::code_font::family())
                    .text_size(px(11.5))
                    .text_color(rgb(status_color.unwrap_or(t.text)))
                    .child(item.path.clone()),
            )
            .when_some(item.status, |row, status| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(12.))
                        .text_align(gpui::TextAlign::Center)
                        .font_family(crate::code_font::family())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(10.5))
                        .text_color(rgb(status.color(theme)))
                        .child(status.short_label()),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .font_family(crate::code_font::family())
                    .text_size(px(11.))
                    .when(binary, |s| {
                        s.child(div().text_color(rgb(t.text_muted)).child("二进制"))
                    })
                    .when_some(item.additions.filter(|&n| n > 0), |s, adds| {
                        s.child(div().text_color(rgb(t.success)).child(format!("+{adds}")))
                    })
                    .when_some(item.deletions.filter(|&n| n > 0), |s, dels| {
                        s.child(div().text_color(rgb(t.danger)).child(format!("−{dels}")))
                    }),
            )
            .child(
                div()
                    .id(("commit-detail-open-diff", file_idx))
                    .px_1p5()
                    .py(px(2.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(rgb(t.text_muted))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.accent)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(CommitDetailPanelEvent::OpenSingleFileDiff {
                            commit: open_diff_commit.clone(),
                            path: open_diff_path.clone(),
                        });
                    }))
                    .child("差异"),
            )
            .child(
                div()
                    .id(("commit-detail-open-source", file_idx))
                    .px_1p5()
                    .py(px(2.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(rgb(t.text_muted))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.accent)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(CommitDetailPanelEvent::OpenSourceFile {
                            path: open_source_path.clone(),
                        });
                    }))
                    .child("源码"),
            );

        let mut card = RoundedCard::new()
            .theme(theme)
            .outer_bg(t.canvas)
            .bg(t.surface)
            .border_color(t.border_subtle)
            .child(header);

        if !collapsed {
            let body = if item.loading {
                div()
                    .px_3()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(11.5))
                    .text_color(rgb(t.text_muted))
                    .child(Icon::Spinner.render(12.).text_color(rgb(t.accent)))
                    .child("正在加载文件差异…")
                    .into_any_element()
            } else if let Some(err) = &item.error {
                div()
                    .px_3()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(t.danger))
                    .child(err.clone())
                    .into_any_element()
            } else if item.binary {
                div()
                    .px_3()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(t.text_muted))
                    .child("二进制文件，无法显示文本差异")
                    .into_any_element()
            } else if let Some(notice) = &item.notice {
                div()
                    .px_3()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(t.text_muted))
                    .child(notice.clone())
                    .into_any_element()
            } else if let Some(diff_card) = &item.card {
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(diff_card.clone())
                    .into_any_element()
            } else {
                div()
                    .px_3()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(t.text_muted))
                    .child("暂无差异内容")
                    .into_any_element()
            };
            card = card.child(body);
        }
        card
    }
}

impl Render for CommitDetailPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let t = theme.tokens();
        let message_body = self
            .details
            .as_ref()
            .and_then(|d| split_message(&d.message).1.map(str::to_owned));
        let full_message = self
            .details
            .as_ref()
            .map(|d| d.message.clone())
            .unwrap_or_default();
        let copied_msg = self.copied_message;

        let content = if self.loading {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_size(px(12.))
                .text_color(rgb(t.text_muted))
                .child(Icon::Spinner.render(14.).text_color(rgb(t.accent)))
                .child("正在加载提交详情…")
                .into_any_element()
        } else if let Some(err) = &self.error {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .px_6()
                .text_size(px(12.))
                .text_color(rgb(t.danger))
                .child(err.clone())
                .into_any_element()
        } else if self.details.is_none() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(t.text_muted))
                .child("未选择提交")
                .into_any_element()
        } else {
            let mut stack = div()
                .id("commit-detail-scroll")
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_3()
                .flex()
                .flex_col()
                .gap_3();

            if message_body.is_some() {
                let copy_msg = full_message.clone();
                let msg_card = RoundedCard::new()
                    .theme(theme)
                    .outer_bg(t.canvas)
                    .bg(t.surface)
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .h(px(30.))
                            .px_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .bg(rgb(t.panel))
                            .border_b_1()
                            .border_color(rgb(t.border_subtle))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.text_muted))
                                    .child("提交说明"),
                            )
                            .child(
                                div()
                                    .id("commit-detail-copy-message")
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .text_color(rgb(if copied_msg { t.accent } else { t.text_muted }))
                                    .hover(|s| s.bg(rgb(t.surface_hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            copy_msg.clone(),
                                        ));
                                        this.copied_message = true;
                                        cx.notify();
                                    }))
                                    .child(if copied_msg { "已复制" } else { "复制" }),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .text_size(px(12.))
                            .text_color(rgb(t.text))
                            .child(self.body_editor.clone()),
                    );
                stack = stack.child(msg_card);
            }

            for (idx, item) in self.files.iter().enumerate() {
                stack = stack.child(self.render_file_card(theme, idx, item, cx));
            }
            stack.into_any_element()
        };

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(t.canvas)))
            .child(self.render_header(theme, window, cx))
            .child(content)
    }
}
