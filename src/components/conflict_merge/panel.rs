//! Self-contained merge conflict resolver panel (`ConflictMergePanel`) with
//! cached side-by-side read-only previews and an editable merged result buffer.

use super::parser::{
    ConflictChoice, ConflictHunk, ConflictKind, has_conflict_markers, parse_conflict_hunks,
    resolve_all_hunks, resolve_hunk_in_text,
};
use crate::components::{
    Button, ButtonKind, ButtonSize, CodeCard, CodeCardEvent, Icon, IconButton, RoundedCard, Tooltip,
};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, Render, ScrollHandle, SharedString, Window, div, prelude::*, px, rgb,
};
use std::collections::HashMap;
use std::rc::Rc;

/// Renderable content placed in [`ConflictMergePanel`]'s header toolbar.
#[derive(Clone)]
pub enum ConflictMergeToolbarContent {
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

/// Extensible item registered into [`ConflictMergePanel`]'s header bar.
#[derive(Clone)]
pub struct ConflictMergeToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: ConflictMergeToolbarContent,
}

impl ConflictMergeToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: ConflictMergeToolbarContent::Icon {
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
            content: ConflictMergeToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: ConflictMergeToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let ConflictMergeToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let ConflictMergeToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Configuration for [`ConflictMergePanel`].
#[derive(Clone)]
pub struct ConflictMergePanelConfig {
    pub label: SharedString,
    pub language: SharedString,
    pub kind: ConflictKind,
    pub original: String,
    pub notice: Option<String>,
    pub background_visible: bool,
    pub theme: Option<ThemePreset>,
}

impl Default for ConflictMergePanelConfig {
    fn default() -> Self {
        Self {
            label: "冲突文件".into(),
            language: "text".into(),
            kind: ConflictKind::BothModified,
            original: String::new(),
            notice: None,
            background_visible: true,
            theme: None,
        }
    }
}

/// Events emitted by [`ConflictMergePanel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictMergePanelEvent {
    Resolved { content: String },
    SaveRequested { content: String },
    DirtyChanged(bool),
}

struct RegisteredToolbarEntry {
    item: ConflictMergeToolbarItem,
    seq: u64,
}

fn trim_trailing_newline(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

/// Interactive merge conflict resolver panel with hunk action buttons, cached
/// read-only side-by-side previews, and an editable merged result buffer.
pub struct ConflictMergePanel {
    config: ConflictMergePanelConfig,
    original: String,
    editor: Entity<CodeCard>,
    hunks: Result<Vec<ConflictHunk>, String>,
    has_markers: bool,
    dirty: bool,
    side_previews: HashMap<(usize, u8), Entity<CodeCard>>,
    scroll: ScrollHandle,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    _editor_sub: gpui::Subscription,
    focus: FocusHandle,
}

impl EventEmitter<ConflictMergePanelEvent> for ConflictMergePanel {}

impl Focusable for ConflictMergePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ConflictMergePanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_config(ConflictMergePanelConfig::default(), cx)
    }

    pub fn with_config(config: ConflictMergePanelConfig, cx: &mut Context<Self>) -> Self {
        let original = config.original.clone();
        let language = config.language.clone();
        let theme = config.theme;
        let editor = cx.new(|cx| {
            let mut card = CodeCard::new(cx, language, original.clone()).show_header(false);
            if let Some(theme) = theme {
                card.set_theme(theme, cx);
            }
            card
        });
        let editor_sub = cx.subscribe(&editor, |this, _, event: &CodeCardEvent, cx| {
            if matches!(event, CodeCardEvent::Changed(_)) {
                this.sync_from_editor(cx);
            }
        });
        let hunks = parse_conflict_hunks(&original);
        let has_markers = has_conflict_markers(&original);
        let mut panel = Self {
            config,
            original,
            editor,
            hunks,
            has_markers,
            dirty: false,
            side_previews: HashMap::new(),
            scroll: ScrollHandle::new(),
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            _editor_sub: editor_sub,
            focus: cx.focus_handle(),
        };
        panel.rebuild_side_previews(cx);
        panel
    }

    pub fn set_content(
        &mut self,
        label: impl Into<SharedString>,
        language: impl Into<SharedString>,
        kind: ConflictKind,
        content: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.config.label = label.into();
        self.config.language = language.into();
        self.config.kind = kind;
        let content = content.into();
        self.original = content.clone();
        self.editor
            .update(cx, |card, cx| card.set_content(content, cx));
        self.sync_from_editor(cx);
    }

    pub fn set_notice(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        if self.config.notice != notice {
            self.config.notice = notice;
            cx.notify();
        }
    }

    pub fn content(&self, cx: &App) -> String {
        self.editor.read(cx).content().to_owned()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn has_markers(&self) -> bool {
        self.has_markers
    }

    pub fn hunk_count(&self) -> usize {
        self.hunks.as_ref().map_or(0, Vec::len)
    }

    fn sync_from_editor(&mut self, cx: &mut Context<Self>) {
        let content = self.editor.read(cx).content().to_owned();
        let next_dirty = content != self.original;
        let dirty_changed = next_dirty != self.dirty;
        self.dirty = next_dirty;
        self.has_markers = has_conflict_markers(&content);
        let next_hunks = parse_conflict_hunks(&content);
        if next_hunks != self.hunks {
            self.hunks = next_hunks;
            self.rebuild_side_previews(cx);
        }
        if dirty_changed {
            cx.emit(ConflictMergePanelEvent::DirtyChanged(next_dirty));
        }
        cx.notify();
    }

    fn rebuild_side_previews(&mut self, cx: &mut Context<Self>) {
        self.side_previews.clear();
        let Ok(hunks) = &self.hunks else {
            return;
        };
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let ours_tint = if theme.is_dark() { 0x193d32 } else { 0xd9efe3 };
        let theirs_tint = if theme.is_dark() { 0x20384f } else { 0xdcedfc };
        let language = self.config.language.clone();
        for (idx, hunk) in hunks.iter().enumerate() {
            let ours_text = trim_trailing_newline(&hunk.ours).to_owned();
            let theirs_text = trim_trailing_newline(&hunk.theirs).to_owned();
            let ours_start = hunk.start_line + 1;
            let theirs_start = ours_start
                + hunk.ours.lines().count()
                + hunk.base.as_ref().map_or(0, |b| b.lines().count() + 1)
                + 1;
            let lang_ours = language.clone();
            let ours_card = cx.new(|cx| {
                let mut card = CodeCard::new(cx, lang_ours, ours_text)
                    .read_only(true)
                    .show_header(false);
                if let Some(t) = self.config.theme {
                    card.set_theme(t, cx);
                }
                card.set_inline_preview(ours_start, Some(ours_tint), cx);
                card
            });
            let lang_theirs = language.clone();
            let theirs_card = cx.new(|cx| {
                let mut card = CodeCard::new(cx, lang_theirs, theirs_text)
                    .read_only(true)
                    .show_header(false);
                if let Some(t) = self.config.theme {
                    card.set_theme(t, cx);
                }
                card.set_inline_preview(theirs_start, Some(theirs_tint), cx);
                card
            });
            self.side_previews.insert((idx, 0), ours_card);
            self.side_previews.insert((idx, 1), theirs_card);
        }
    }

    pub fn resolve_hunk(
        &mut self,
        index: usize,
        choice: ConflictChoice,
        cx: &mut Context<Self>,
    ) {
        let Ok(hunks) = &self.hunks else {
            return;
        };
        let Some(hunk) = hunks.get(index).cloned() else {
            return;
        };
        let current = self.editor.read(cx).content().to_owned();
        let next = resolve_hunk_in_text(&current, &hunk, choice);
        self.editor
            .update(cx, |card, cx| card.set_content(next, cx));
        self.sync_from_editor(cx);
    }

    pub fn resolve_all(&mut self, choice: ConflictChoice, cx: &mut Context<Self>) {
        let current = self.editor.read(cx).content().to_owned();
        match resolve_all_hunks(&current, choice) {
            Ok(next) => {
                self.editor
                    .update(cx, |card, cx| card.set_content(next, cx));
                self.sync_from_editor(cx);
            }
            Err(err) => {
                self.config.notice = Some(err);
                cx.notify();
            }
        }
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        let original = self.original.clone();
        self.editor
            .update(cx, |card, cx| card.set_content(original, cx));
        self.sync_from_editor(cx);
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let content = self.editor.read(cx).content().to_owned();
        if self.has_markers {
            cx.emit(ConflictMergePanelEvent::SaveRequested { content });
        } else {
            cx.emit(ConflictMergePanelEvent::Resolved { content });
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.config.theme = Some(theme);
        self.editor.update(cx, |c, cx| c.set_theme(theme, cx));
        self.rebuild_side_previews(cx);
        cx.notify();
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = None;
        self.editor.update(cx, |c, cx| c.clear_theme(cx));
        self.rebuild_side_previews(cx);
        cx.notify();
    }

    pub fn register_toolbar_item(
        &mut self,
        item: ConflictMergeToolbarItem,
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
                ConflictMergeToolbarContent::Icon {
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
                            "conflict-merge-toolbar-{}",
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
                ConflictMergeToolbarContent::View(view) => view.into_any_element(),
                ConflictMergeToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }

    fn render_header(&self, theme: ThemePreset, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme.tokens();
        let kind_color = self.config.kind.color(theme);
        let remaining = self.hunk_count();
        let has_hunks = remaining > 0;
        let has_markers = self.has_markers;
        let dirty = self.dirty;
        let toolbar_els = self.render_toolbar_items(theme, window, cx);

        div()
            .debug_selector(|| "glint-conflict-merge-header".into())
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
            .child(Icon::GitConflict.render(14.).text_color(rgb(kind_color)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(t.text))
                    .child(self.config.label.clone()),
            )
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .bg(rgb(t.surface_subtle))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(kind_color))
                    .child(self.config.kind.label()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(if has_markers { t.warning } else { t.success }))
                    .child(if has_hunks {
                        format!("剩余 {remaining} 处冲突")
                    } else if has_markers {
                        "存在未解析的冲突标记".to_owned()
                    } else {
                        "已无冲突标记".to_owned()
                    }),
            )
            .when(has_hunks, |bar| {
                bar.child(
                    Button::new("全部采用当前")
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Tinted)
                        .theme(theme)
                        .render()
                        .id("conflict-merge-all-ours")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.resolve_all(ConflictChoice::Ours, cx);
                        })),
                )
                .child(
                    Button::new("全部采用传入")
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Tinted)
                        .theme(theme)
                        .render()
                        .id("conflict-merge-all-theirs")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.resolve_all(ConflictChoice::Theirs, cx);
                        })),
                )
            })
            .children(toolbar_els)
            .when(dirty, |bar| {
                bar.child(
                    Button::new("重置")
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Plain)
                        .theme(theme)
                        .render()
                        .id("conflict-merge-reset")
                        .debug_selector(|| "conflict-merge-reset".into())
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                )
            })
            .child(
                Button::new(if has_markers {
                    "保存草稿"
                } else {
                    "保存并标记已解决"
                })
                .size(ButtonSize::Small)
                .kind(if has_markers {
                    ButtonKind::Tinted
                } else {
                    ButtonKind::Primary
                })
                .theme(theme)
                .render()
                .id("conflict-merge-save")
                .debug_selector(|| "conflict-merge-save".into())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
    }

    fn render_hunk_card(
        &self,
        theme: ThemePreset,
        index: usize,
        hunk: &ConflictHunk,
        cx: &mut Context<Self>,
    ) -> RoundedCard {
        let t = theme.tokens();
        let ours_preview = self.side_previews.get(&(index, 0)).cloned();
        let theirs_preview = self.side_previews.get(&(index, 1)).cloned();
        let header = div()
            .px_3()
            .py_2()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .bg(rgb(t.surface_subtle))
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .child(
                div()
                    .mr_2()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(t.text_muted))
                    .child(format!("冲突 {} · L{}", index + 1, hunk.start_line)),
            )
            .child(
                Button::new("采用当前")
                    .size(ButtonSize::Small)
                    .kind(ButtonKind::Tinted)
                    .theme(theme)
                    .render()
                    .id(SharedString::from(format!("conflict-hunk-ours-{index}")))
                    .debug_selector(move || format!("conflict-hunk-ours-{index}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.resolve_hunk(index, ConflictChoice::Ours, cx);
                    })),
            )
            .child(
                Button::new("采用传入")
                    .size(ButtonSize::Small)
                    .kind(ButtonKind::Tinted)
                    .theme(theme)
                    .render()
                    .id(SharedString::from(format!("conflict-hunk-theirs-{index}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.resolve_hunk(index, ConflictChoice::Theirs, cx);
                    })),
            )
            .child(
                Button::new("保留双方")
                    .size(ButtonSize::Small)
                    .kind(ButtonKind::Plain)
                    .theme(theme)
                    .render()
                    .id(SharedString::from(format!("conflict-hunk-both-{index}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.resolve_hunk(index, ConflictChoice::Both, cx);
                    })),
            );

        let sides = div()
            .w_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(rgb(t.border_subtle))
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.success))
                            .bg(rgb(t.panel))
                            .border_b_1()
                            .border_color(rgb(t.border_subtle))
                            .child("当前侧 (Ours)"),
                    )
                    .when_some(ours_preview, |el, card| el.child(card)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.accent))
                            .bg(rgb(t.panel))
                            .border_b_1()
                            .border_color(rgb(t.border_subtle))
                            .child("传入侧 (Theirs)"),
                    )
                    .when_some(theirs_preview, |el, card| el.child(card)),
            );

        RoundedCard::new()
            .theme(theme)
            .outer_bg(t.canvas)
            .bg(t.surface)
            .border_color(t.border_subtle)
            .child(header)
            .child(sides)
    }
}

impl Render for ConflictMergePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let t = theme.tokens();
        let notice = self.config.notice.clone();

        let mut stack = div()
            .id("conflict-merge-scroll")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_3();

        if let Some(msg) = notice {
            stack = stack.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(rgb(t.accent_tint))
                    .text_size(px(11.5))
                    .text_color(rgb(t.accent))
                    .child(msg),
            );
        }

        match &self.hunks {
            Ok(hunks) => {
                for (idx, hunk) in hunks.iter().enumerate() {
                    stack = stack.child(self.render_hunk_card(theme, idx, hunk, cx));
                }
            }
            Err(err) => {
                stack = stack.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.))
                        .bg(rgb(t.surface_subtle))
                        .border_1()
                        .border_color(rgb(t.danger))
                        .text_size(px(11.5))
                        .text_color(rgb(t.danger))
                        .child(err.clone()),
                );
            }
        }

        let result_card = RoundedCard::new()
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
                            .child("合并结果"),
                    )
                    .when(self.dirty, |row| {
                        row.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(t.warning))
                                .child("未保存"),
                        )
                    }),
            )
            .child(self.editor.clone());

        stack = stack.child(result_card);

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(t.canvas)))
            .child(self.render_header(theme, window, cx))
            .child(stack)
    }
}
