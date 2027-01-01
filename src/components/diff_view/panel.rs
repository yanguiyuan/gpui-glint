//! Self-contained diff viewer panel (`DiffViewPanel`) wrapping [`DiffCard`]
//! with a unified context bar, hunk navigation, peer switching, and slots.

use crate::components::{DiffCard, DiffLine, DiffStyle, Icon, IconButton, Tooltip};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, Render, SharedString, Task, Window, div, prelude::*, px, rgb,
};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

/// Boxed `Send` future returned by [`DiffViewLoader`].
pub type DiffViewFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;

/// Content payload returned by [`DiffViewLoader::load_diff`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffViewContent {
    Lines(Vec<DiffLine>),
    Notice(String),
}

/// Pluggable async data source for [`DiffViewPanel`].
pub trait DiffViewLoader: Send + Sync + 'static {
    fn load_diff(&self, path: String) -> DiffViewFuture<DiffViewContent>;
}

/// Peer file entry used for previous/next navigation in the context bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffViewPeer {
    pub label: SharedString,
    pub path: SharedString,
}

impl DiffViewPeer {
    pub fn new(label: impl Into<SharedString>, path: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
        }
    }
}

/// Renderable content placed in [`DiffViewPanel`]'s context bar slot.
#[derive(Clone)]
pub enum DiffViewToolbarContent {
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

/// Extensible item registered into [`DiffViewPanel`]'s context bar.
#[derive(Clone)]
pub struct DiffViewToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: DiffViewToolbarContent,
}

impl DiffViewToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: DiffViewToolbarContent::Icon {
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
            content: DiffViewToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: DiffViewToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let DiffViewToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let DiffViewToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Configuration for [`DiffViewPanel`].
#[derive(Clone)]
pub struct DiffViewPanelConfig {
    pub badge: SharedString,
    pub path: SharedString,
    pub language: SharedString,
    pub left_title: SharedString,
    pub right_title: SharedString,
    pub diff_style: DiffStyle,
    pub soft_wrap: bool,
    pub hide_whitespace: bool,
    pub show_context_bar: bool,
    pub show_style_toggle: bool,
    pub show_wrap_toggle: bool,
    pub show_edit_source_button: bool,
    pub edit_source_label: SharedString,
    pub background_visible: bool,
    pub empty_label: SharedString,
    pub theme: Option<ThemePreset>,
    pub loader: Option<Arc<dyn DiffViewLoader>>,
}

impl Default for DiffViewPanelConfig {
    fn default() -> Self {
        Self {
            badge: "DIFF".into(),
            path: SharedString::default(),
            language: "text".into(),
            left_title: "修改前".into(),
            right_title: "修改后".into(),
            diff_style: DiffStyle::Classic,
            soft_wrap: true,
            hide_whitespace: false,
            show_context_bar: true,
            show_style_toggle: true,
            show_wrap_toggle: true,
            show_edit_source_button: false,
            edit_source_label: "打开编辑源码".into(),
            background_visible: true,
            empty_label: "暂无差异内容".into(),
            theme: None,
            loader: None,
        }
    }
}

/// Events emitted by [`DiffViewPanel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffViewPanelEvent {
    OpenSourceFile { path: SharedString },
    NavigatePeer { index: usize, path: SharedString },
    DiffStyleChanged(DiffStyle),
    SoftWrapChanged(bool),
    HideWhitespaceChanged(bool),
    Loaded { additions: usize, deletions: usize },
}

struct RegisteredToolbarEntry {
    item: DiffViewToolbarItem,
    seq: u64,
}

/// Standalone diff viewer pane combining a context bar with [`DiffCard`].
pub struct DiffViewPanel {
    config: DiffViewPanelConfig,
    card: Option<Entity<DiffCard>>,
    loading: bool,
    notice: Option<String>,
    error: Option<String>,
    peers: Vec<DiffViewPeer>,
    peer_index: usize,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    load_gen: u64,
    _load_task: Option<Task<()>>,
    focus: FocusHandle,
}

impl EventEmitter<DiffViewPanelEvent> for DiffViewPanel {}

impl Focusable for DiffViewPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffViewPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_config(DiffViewPanelConfig::default(), cx)
    }

    pub fn with_config(config: DiffViewPanelConfig, cx: &mut Context<Self>) -> Self {
        Self {
            config,
            card: None,
            loading: false,
            notice: None,
            error: None,
            peers: Vec::new(),
            peer_index: 0,
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            load_gen: 0,
            _load_task: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn from_lines(
        language: impl Into<SharedString>,
        lines: Vec<DiffLine>,
        mut config: DiffViewPanelConfig,
        cx: &mut Context<Self>,
    ) -> Self {
        config.language = language.into();
        let mut panel = Self::with_config(config, cx);
        panel.set_lines(lines, cx);
        panel
    }

    fn build_card(&self, lines: Vec<DiffLine>, cx: &mut Context<Self>) -> Entity<DiffCard> {
        let language = self.config.language.clone();
        let path = self.config.path.clone();
        let left_title = self.config.left_title.clone();
        let right_title = self.config.right_title.clone();
        let diff_style = self.config.diff_style;
        let soft_wrap = self.config.soft_wrap;
        let hide_whitespace = self.config.hide_whitespace;
        let theme = self.config.theme;
        cx.new(|cx| {
            let mut card = DiffCard::from_lines(cx, language, lines)
                .path(path)
                .left_title(left_title)
                .right_title(right_title)
                .diff_style(diff_style)
                .soft_wrap(soft_wrap)
                .hide_whitespace(hide_whitespace)
                .header_visible(false)
                .bridge_topbar_visible(false)
                .fill_height(true);
            if let Some(theme) = theme {
                card = card.theme(theme);
            }
            card
        })
    }

    pub fn card(&self) -> Option<&Entity<DiffCard>> {
        self.card.as_ref()
    }

    pub fn load(&mut self, path: impl Into<SharedString>, cx: &mut Context<Self>) {
        let path = path.into();
        self.config.path = path.clone();
        let Some(loader) = self.config.loader.clone() else {
            return;
        };
        self.load_gen = self.load_gen.wrapping_add(1);
        let request_gen = self.load_gen;
        self.loading = true;
        self.notice = None;
        self.error = None;
        let path_str = path.to_string();
        let task = cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { loader.load_diff(path_str).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.load_gen != request_gen {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(DiffViewContent::Lines(lines)) => this.set_lines(lines, cx),
                    Ok(DiffViewContent::Notice(msg)) => this.set_notice(msg, cx),
                    Err(err) => this.set_error(err, cx),
                }
            });
        });
        self._load_task = Some(task);
        cx.notify();
    }

    pub fn set_diff(
        &mut self,
        old_text: impl Into<SharedString>,
        new_text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let old_text = old_text.into();
        let new_text = new_text.into();
        let lines = crate::components::diff_lines(&old_text, &new_text);
        self.set_lines(lines, cx);
    }

    pub fn set_lines(&mut self, lines: Vec<DiffLine>, cx: &mut Context<Self>) {
        self.loading = false;
        self.notice = None;
        self.error = None;
        let stats = if let Some(card) = &self.card {
            card.update(cx, |c, cx| {
                c.set_lines(lines, cx);
                c.set_path(self.config.path.clone(), cx);
                c.set_titles(
                    self.config.left_title.clone(),
                    self.config.right_title.clone(),
                    cx,
                );
                c.set_diff_style(self.config.diff_style, cx);
                c.set_soft_wrap(self.config.soft_wrap, cx);
                c.set_hide_whitespace(self.config.hide_whitespace, cx);
                c.stats()
            })
        } else {
            let card = self.build_card(lines, cx);
            let stats = card.read(cx).stats();
            self.card = Some(card);
            stats
        };
        cx.emit(DiffViewPanelEvent::Loaded {
            additions: stats.0,
            deletions: stats.1,
        });
        cx.notify();
    }

    pub fn set_notice(&mut self, notice: impl Into<String>, cx: &mut Context<Self>) {
        self.loading = false;
        self.card = None;
        self.error = None;
        self.notice = Some(notice.into());
        cx.notify();
    }

    pub fn set_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.loading = false;
        self.card = None;
        self.notice = None;
        self.error = Some(error.into());
        cx.notify();
    }

    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }

    pub fn set_badge(&mut self, badge: impl Into<SharedString>, cx: &mut Context<Self>) {
        let badge = badge.into();
        if self.config.badge != badge {
            self.config.badge = badge;
            cx.notify();
        }
    }

    pub fn set_path(&mut self, path: impl Into<SharedString>, cx: &mut Context<Self>) {
        let path = path.into();
        if self.config.path != path {
            self.config.path = path.clone();
            if let Some(card) = &self.card {
                card.update(cx, |c, cx| c.set_path(path, cx));
            }
            cx.notify();
        }
    }

    pub fn set_peers(
        &mut self,
        peers: Vec<DiffViewPeer>,
        active_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.peer_index = if peers.is_empty() {
            0
        } else {
            active_index.min(peers.len() - 1)
        };
        self.peers = peers;
        cx.notify();
    }

    pub fn set_diff_style(&mut self, style: DiffStyle, cx: &mut Context<Self>) {
        if self.config.diff_style != style {
            self.config.diff_style = style;
            if let Some(card) = &self.card {
                card.update(cx, |c, cx| c.set_diff_style(style, cx));
            }
            cx.notify();
        }
    }

    pub fn set_soft_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.soft_wrap != enabled {
            self.config.soft_wrap = enabled;
            if let Some(card) = &self.card {
                card.update(cx, |c, cx| c.set_soft_wrap(enabled, cx));
            }
            cx.notify();
        }
    }

    pub fn set_hide_whitespace(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.hide_whitespace != enabled {
            self.config.hide_whitespace = enabled;
            if let Some(card) = &self.card {
                card.update(cx, |c, cx| c.set_hide_whitespace(enabled, cx));
            }
            cx.notify();
        }
    }

    pub fn jump_change(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(card) = &self.card {
            card.update(cx, |c, cx| c.jump_change(delta, cx));
            cx.notify();
        }
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = &self.card {
            card.update(cx, |c, cx| c.expand_all(cx));
            cx.notify();
        }
    }

    pub fn reveal_new_line(
        &mut self,
        line: usize,
        expand_annotation: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(card) = &self.card {
            card.update(cx, |c, cx| c.reveal_new_line(line, expand_annotation, cx));
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.config.theme = Some(theme);
        if let Some(card) = &self.card {
            card.update(cx, |c, cx| c.set_theme(theme, cx));
        }
        cx.notify();
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = None;
        if let Some(card) = &self.card {
            card.update(cx, |c, cx| c.clear_theme(cx));
        }
        cx.notify();
    }

    pub fn register_toolbar_item(
        &mut self,
        item: DiffViewToolbarItem,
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
                DiffViewToolbarContent::Icon {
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
                            "diff-view-toolbar-{}",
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
                DiffViewToolbarContent::View(view) => view.into_any_element(),
                DiffViewToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }

    fn render_context_bar(&self, theme: ThemePreset, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme.tokens();
        let sep = || {
            div()
                .w(px(1.))
                .h(px(14.))
                .flex_shrink_0()
                .bg(rgb(t.border_subtle))
        };
        let badge = self.config.badge.clone();
        let path_text = self.config.path.clone();
        let toolbar_els = self.render_toolbar_items(theme, window, cx);

        let card_info = self.card.as_ref().map(|card| {
            let c = card.read(cx);
            (
                c.stats(),
                c.change_progress(),
                c.whitespace_changed_pairs(),
                c.has_folded_hunks(),
            )
        });
        let has_card = card_info.is_some();
        let is_split = self.config.diff_style != DiffStyle::Classic;
        let soft_wrap = self.config.soft_wrap;
        let hide_ws = self.config.hide_whitespace;

        let mut bar = div()
            .debug_selector(|| "glint-diff-view-context-bar".into())
            .h(px(34.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.border))
            .when(!badge.is_empty(), |b| {
                b.child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.))
                        .bg(rgb(t.accent_tint))
                        .text_color(rgb(t.accent))
                        .font_family(crate::code_font::family())
                        .text_size(px(10.))
                        .flex_shrink_0()
                        .child(badge),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(path_text),
            )
            .children(toolbar_els);

        if let Some(((adds, dels), (active_change, total_changes), ws_pairs, has_folds)) = card_info {
            bar = bar
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .font_family(crate::code_font::family())
                        .text_size(px(11.))
                        .when(adds > 0, |s| {
                            s.child(div().text_color(rgb(t.success)).child(format!("+{adds}")))
                        })
                        .when(dels > 0, |s| {
                            s.child(div().text_color(rgb(t.danger)).child(format!("−{dels}")))
                        }),
                )
                .when(total_changes > 0, |b| {
                    let prev_btn = Tooltip::new(
                        IconButton::new(Icon::ChevronUp, "上一处修改")
                            .plain()
                            .theme(theme)
                            .render()
                            .id("diff-view-prev-change")
                            .debug_selector(|| "diff-view-prev-change".into())
                            .size(px(22.))
                            .on_click(cx.listener(|this, _, _, cx| this.jump_change(-1, cx))),
                        "上一处修改",
                    )
                    .theme(theme)
                    .render(cx);
                    let next_btn = Tooltip::new(
                        IconButton::new(Icon::ChevronDown, "下一处修改")
                            .plain()
                            .theme(theme)
                            .render()
                            .id("diff-view-next-change")
                            .debug_selector(|| "diff-view-next-change".into())
                            .size(px(22.))
                            .on_click(cx.listener(|this, _, _, cx| this.jump_change(1, cx))),
                        "下一处修改",
                    )
                    .theme(theme)
                    .render(cx);
                    b.child(sep())
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .px_1()
                                        .text_size(px(11.))
                                        .font_family(crate::code_font::family())
                                        .text_color(rgb(t.text_muted))
                                        .child(format!("{}/{}", active_change + 1, total_changes)),
                                )
                                .child(prev_btn)
                                .child(next_btn),
                        )
                })
                .when(ws_pairs > 0, |b| {
                    b.child(
                        div()
                            .id("diff-view-hide-whitespace")
                            .h(px(22.))
                            .px(px(7.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .rounded(px(11.))
                            .border_1()
                            .border_color(rgb(if hide_ws { t.accent } else { t.border }))
                            .text_size(px(11.))
                            .text_color(rgb(if hide_ws { t.accent } else { t.text_muted }))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(t.accent)))
                            .child(format!("忽略空白 ({ws_pairs})"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = !this.config.hide_whitespace;
                                this.set_hide_whitespace(next, cx);
                                cx.emit(DiffViewPanelEvent::HideWhitespaceChanged(next));
                            })),
                    )
                })
                .when(self.config.show_style_toggle, |b| {
                    b.child(
                        div()
                            .id("diff-view-style-toggle")
                            .debug_selector(|| "diff-view-style-toggle".into())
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
                                cx.emit(DiffViewPanelEvent::DiffStyleChanged(next));
                            })),
                    )
                })
                .when(self.config.show_wrap_toggle, |b| {
                    b.child(
                        div()
                            .id("diff-view-wrap-toggle")
                            .debug_selector(|| "diff-view-wrap-toggle".into())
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
                                cx.emit(DiffViewPanelEvent::SoftWrapChanged(next));
                            })),
                    )
                })
                .when(has_folds, |b| {
                    b.child(
                        div()
                            .id("diff-view-expand-all")
                            .h(px(22.))
                            .px(px(7.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                            .child("展开全部")
                            .on_click(cx.listener(|this, _, _, cx| this.expand_all(cx))),
                    )
                });
        }

        if self.config.show_edit_source_button {
            let label = self.config.edit_source_label.clone();
            bar = bar.when(has_card, |b| b.child(sep())).child(
                div()
                    .id("diff-view-edit-source")
                    .debug_selector(|| "diff-view-edit-source".into())
                    .px_2()
                    .py(px(2.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .hover(|s| s.bg(rgb(t.surface_subtle)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(DiffViewPanelEvent::OpenSourceFile {
                            path: this.config.path.clone(),
                        });
                    }))
                    .child(label),
            );
        }

        if self.peers.len() > 1 {
            let total = self.peers.len();
            let idx = self.peer_index.min(total - 1);
            let prev_btn = IconButton::new(Icon::ChevronLeft, "上一个文件")
                .plain()
                .theme(theme)
                .render()
                .id("diff-view-peer-prev")
                .debug_selector(|| "diff-view-peer-prev".into())
                .size(px(22.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.peers.is_empty() {
                        return;
                    }
                    let next = (this.peer_index + this.peers.len() - 1) % this.peers.len();
                    this.peer_index = next;
                    let path = this.peers[next].path.clone();
                    cx.emit(DiffViewPanelEvent::NavigatePeer { index: next, path });
                    cx.notify();
                }));
            let next_btn = IconButton::new(Icon::ChevronRight, "下一个文件")
                .plain()
                .theme(theme)
                .render()
                .id("diff-view-peer-next")
                .debug_selector(|| "diff-view-peer-next".into())
                .size(px(22.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.peers.is_empty() {
                        return;
                    }
                    let next = (this.peer_index + 1) % this.peers.len();
                    this.peer_index = next;
                    let path = this.peers[next].path.clone();
                    cx.emit(DiffViewPanelEvent::NavigatePeer { index: next, path });
                    cx.notify();
                }));
            bar = bar.child(sep()).child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .px_1()
                            .text_size(px(11.))
                            .font_family(crate::code_font::family())
                            .text_color(rgb(t.text_muted))
                            .child(format!("{} / {total}", idx + 1)),
                    )
                    .child(prev_btn)
                    .child(next_btn),
            );
        }

        bar
    }
}

impl Render for DiffViewPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let t = theme.tokens();
        let body = if self.loading {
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
                .child("正在加载差异…")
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
        } else if let Some(notice) = &self.notice {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .px_6()
                .text_size(px(12.))
                .text_color(rgb(t.text_muted))
                .child(notice.clone())
                .into_any_element()
        } else if let Some(card) = &self.card {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(card.clone())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(t.text_muted))
                .child(self.config.empty_label.clone())
                .into_any_element()
        };

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(t.canvas)))
            .when(self.config.show_context_bar, |el| {
                el.child(self.render_context_bar(theme, window, cx))
            })
            .child(body)
    }
}
