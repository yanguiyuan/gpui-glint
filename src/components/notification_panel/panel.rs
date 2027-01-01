//! Self-contained notification timeline panel (`NotificationPanel`).

use crate::components::{Icon, IconButton, Tooltip};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, Render, SharedString, Window, div, prelude::*, px, rgb,
};
use std::rc::Rc;

/// Severity level for a notification item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// Interactive button rendered inside a notification card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationActionItem {
    pub id: SharedString,
    pub label: SharedString,
    pub secondary: bool,
}

impl NotificationActionItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            secondary: false,
        }
    }

    pub fn secondary(mut self, secondary: bool) -> Self {
        self.secondary = secondary;
        self
    }
}

/// Single notification card displayed in [`NotificationPanel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationItem {
    pub id: u64,
    pub key: Option<String>,
    pub level: NotificationLevel,
    pub title: SharedString,
    pub detail: SharedString,
    pub timestamp: SharedString,
    pub read: bool,
    pub busy: bool,
    pub actions: Vec<NotificationActionItem>,
}

/// Renderable content placed in [`NotificationPanel`]'s header toolbar.
#[derive(Clone)]
pub enum NotificationToolbarContent {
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

/// Extensible item registered into [`NotificationPanel`]'s header bar.
#[derive(Clone)]
pub struct NotificationToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: NotificationToolbarContent,
}

impl NotificationToolbarItem {
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: NotificationToolbarContent::Icon {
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
            content: NotificationToolbarContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: NotificationToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let NotificationToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let NotificationToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Optional builder rendering a call-to-action control inside the empty state.
pub type NotificationEmptyActionBuilder =
    Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> Option<AnyElement>>;

/// Configuration for [`NotificationPanel`].
#[derive(Clone)]
pub struct NotificationPanelConfig {
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub empty_label: SharedString,
    pub max_items: usize,
    pub show_header: bool,
    pub background_visible: bool,
    pub show_clear_button: bool,
    pub show_close_button: bool,
    pub clear_label: SharedString,
    pub close_label: SharedString,
    pub clear_debug_selector: Option<SharedString>,
    pub close_debug_selector: Option<SharedString>,
    pub theme: Option<ThemePreset>,
}

impl Default for NotificationPanelConfig {
    fn default() -> Self {
        Self {
            title: "通知".into(),
            subtitle: Some("时间线".into()),
            empty_label: "暂无通知".into(),
            max_items: 50,
            show_header: true,
            background_visible: true,
            show_clear_button: true,
            show_close_button: true,
            clear_label: "全部清除".into(),
            close_label: "关闭".into(),
            clear_debug_selector: Some("glint-notifications-clear".into()),
            close_debug_selector: Some("glint-notifications-close".into()),
            theme: None,
        }
    }
}

/// Events emitted by [`NotificationPanel`] to its host layout or workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationPanelEvent {
    ActionClicked {
        notification_id: u64,
        action_id: SharedString,
    },
    Dismissed {
        notification_id: u64,
    },
    Cleared,
    CloseRequested,
    UnreadChanged {
        count: usize,
        highest_level: Option<NotificationLevel>,
    },
}

struct RegisteredToolbarEntry {
    item: NotificationToolbarItem,
    seq: u64,
}

fn current_timestamp() -> SharedString {
    #[cfg(feature = "temporal")]
    {
        chrono::Local::now().format("%H:%M").to_string().into()
    }
    #[cfg(not(feature = "temporal"))]
    {
        SharedString::default()
    }
}

/// Reusable notification timeline panel with built-in key deduplication,
/// unread tracking, action buttons, and extensible header/empty-state slots.
pub struct NotificationPanel {
    config: NotificationPanelConfig,
    items: Vec<NotificationItem>,
    next_id: u64,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    empty_action_builder: Option<NotificationEmptyActionBuilder>,
    focus: FocusHandle,
}

impl EventEmitter<NotificationPanelEvent> for NotificationPanel {}

impl Focusable for NotificationPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NotificationPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_config(NotificationPanelConfig::default(), cx)
    }

    pub fn with_config(config: NotificationPanelConfig, cx: &mut Context<Self>) -> Self {
        Self {
            config,
            items: Vec::new(),
            next_id: 0,
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            empty_action_builder: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn items(&self) -> &[NotificationItem] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|item| !item.read).count()
    }

    pub fn highest_unread_level(&self) -> Option<NotificationLevel> {
        self.items
            .iter()
            .filter(|item| !item.read)
            .map(|item| item.level)
            .max()
    }

    fn emit_unread(&self, cx: &mut Context<Self>) {
        cx.emit(NotificationPanelEvent::UnreadChanged {
            count: self.unread_count(),
            highest_level: self.highest_unread_level(),
        });
    }

    /// Inserts a new notification or updates an existing one sharing `key`,
    /// moving it to the top of the timeline.
    pub fn upsert(
        &mut self,
        key: Option<String>,
        level: NotificationLevel,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        busy: bool,
        actions: Vec<NotificationActionItem>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let timestamp = current_timestamp();
        let title = title.into();
        let detail = detail.into();
        let id = if let Some(ref k) = key
            && let Some(pos) = self
                .items
                .iter()
                .position(|item| item.key.as_deref() == Some(k.as_str()))
        {
            let mut existing = self.items.remove(pos);
            existing.level = level;
            existing.title = title;
            existing.detail = detail;
            existing.timestamp = timestamp;
            existing.read = false;
            existing.busy = busy;
            existing.actions = actions;
            let id = existing.id;
            self.items.insert(0, existing);
            id
        } else {
            self.next_id = self.next_id.saturating_add(1);
            let id = self.next_id;
            self.items.insert(
                0,
                NotificationItem {
                    id,
                    key,
                    level,
                    title,
                    detail,
                    timestamp,
                    read: false,
                    busy,
                    actions,
                },
            );
            let limit = self.config.max_items.max(1);
            if self.items.len() > limit {
                self.items.truncate(limit);
            }
            id
        };
        self.emit_unread(cx);
        cx.notify();
        id
    }

    /// Convenience wrapper around [`Self::upsert`] without a deduplication key.
    pub fn push(
        &mut self,
        level: NotificationLevel,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        actions: Vec<NotificationActionItem>,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.upsert(None, level, title, detail, false, actions, cx)
    }

    /// Replaces the displayed notification list directly (for hosts owning an
    /// external store).
    pub fn set_items(&mut self, items: Vec<NotificationItem>, cx: &mut Context<Self>) {
        if self.items != items {
            let max_id = items.iter().map(|i| i.id).max().unwrap_or(0);
            self.next_id = self.next_id.max(max_id);
            self.items = items;
            self.emit_unread(cx);
            cx.notify();
        }
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        if self.items.len() != before {
            cx.emit(NotificationPanelEvent::Dismissed {
                notification_id: id,
            });
            self.emit_unread(cx);
            cx.notify();
        }
    }

    /// Clears all non-busy notifications, preserving in-progress entries.
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        let before = self.items.len();
        self.items.retain(|item| item.busy);
        if self.items.len() != before {
            cx.emit(NotificationPanelEvent::Cleared);
            self.emit_unread(cx);
            cx.notify();
        }
    }

    pub fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let had_unread = self.unread_count() > 0;
        if had_unread {
            for item in &mut self.items {
                item.read = true;
            }
            self.emit_unread(cx);
            cx.notify();
        }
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

    pub fn set_empty_action_builder(
        &mut self,
        builder: Option<NotificationEmptyActionBuilder>,
        cx: &mut Context<Self>,
    ) {
        self.empty_action_builder = builder;
        cx.notify();
    }

    pub fn register_toolbar_item(
        &mut self,
        item: NotificationToolbarItem,
        cx: &mut Context<Self>,
    ) {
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
        self.register_toolbar_item(
            NotificationToolbarItem::icon(id, icon, tooltip, on_click),
            cx,
        );
    }

    pub fn register_toolbar_view(
        &mut self,
        id: impl Into<SharedString>,
        view: impl Into<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(NotificationToolbarItem::view(id, view), cx);
    }

    pub fn register_toolbar_element(
        &mut self,
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(NotificationToolbarItem::custom(id, render_fn), cx);
    }

    pub fn unregister_toolbar_item(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self
            .toolbar_items
            .iter()
            .position(|e| e.item.id.as_ref() == id)
        else {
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

    fn render_toolbar_items(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme.palette();
        let cloned: Vec<NotificationToolbarItem> =
            self.toolbar_items.iter().map(|e| e.item.clone()).collect();
        cloned
            .into_iter()
            .map(|item| match item.content {
                NotificationToolbarContent::Icon {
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
                        .id(SharedString::from(format!("glint-notif-tb-{}", item.id)))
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
                NotificationToolbarContent::View(view) => view.into_any_element(),
                NotificationToolbarContent::Builder(builder) => builder(theme, window, cx),
            })
            .collect()
    }
}

impl Render for NotificationPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let t = theme.tokens();
        let has_items = !self.items.is_empty();

        let header = if self.config.show_header {
            let extras = self.render_toolbar_items(theme, window, cx);
            let clear_selector = self
                .config
                .clear_debug_selector
                .clone()
                .unwrap_or_else(|| "glint-notifications-clear".into());
            let close_selector = self
                .config
                .close_debug_selector
                .clone()
                .unwrap_or_else(|| "glint-notifications-close".into());
            Some(
                div()
                    .h(px(34.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(t.border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(t.text))
                                    .child(self.config.title.clone()),
                            )
                            .when_some(self.config.subtitle.clone(), |el, sub| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(t.text_muted))
                                        .child(sub),
                                )
                            }),
                    )
                    .child(div().flex_1())
                    .children(extras)
                    .when(has_items && self.config.show_clear_button, |bar| {
                        bar.child(
                            div()
                                .id("glint-notifications-clear-btn")
                                .debug_selector(move || clear_selector.to_string())
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(t.accent))
                                .hover(|s| s.bg(rgb(t.surface_subtle)))
                                .on_click(cx.listener(|this, _, _, cx| this.clear_all(cx)))
                                .child(self.config.clear_label.clone()),
                        )
                    })
                    .when(self.config.show_close_button, |bar| {
                        bar.child(
                            div()
                                .id("glint-notifications-close-btn")
                                .debug_selector(move || close_selector.to_string())
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(NotificationPanelEvent::CloseRequested);
                                }))
                                .child(self.config.close_label.clone()),
                        )
                    }),
            )
        } else {
            None
        };

        let mut list = div()
            .id("glint-notifications-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2();

        if !has_items {
            let empty_action = self
                .empty_action_builder
                .as_ref()
                .and_then(|builder| builder(theme, window, cx));
            list = list.child(
                div()
                    .py_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(self.config.empty_label.clone())
                    .when_some(empty_action, |el, cta| el.child(cta)),
            );
        } else {
            for item in &self.items {
                let (icon, icon_color) = if item.busy {
                    (Icon::Spinner, t.accent)
                } else {
                    match item.level {
                        NotificationLevel::Info => (Icon::Bell, t.accent),
                        NotificationLevel::Success => (Icon::CheckCircle, 0x22c55eu32),
                        NotificationLevel::Warning => (Icon::Shield, t.warning),
                        NotificationLevel::Error => (Icon::Close, t.danger),
                    }
                };
                let item_id = item.id;
                let show_actions = !item.busy && !item.actions.is_empty();
                let mut actions_row = div().flex().items_center().flex_wrap().gap_3().pt_1();
                if show_actions {
                    for (idx, action) in item.actions.iter().enumerate() {
                        let action_id = action.id.clone();
                        let label = action.label.clone();
                        let secondary = action.secondary;
                        actions_row = actions_row.child(
                            div()
                                .id(SharedString::from(format!("notif-action-{item_id}-{idx}")))
                                .debug_selector(move || format!("notif-action-{item_id}-{idx}"))
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(rgb(if secondary {
                                    t.text_secondary
                                } else {
                                    t.accent
                                }))
                                .hover(|s| s.bg(rgb(t.surface_hover)))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(NotificationPanelEvent::ActionClicked {
                                        notification_id: item_id,
                                        action_id: action_id.clone(),
                                    });
                                }))
                                .child(label),
                        );
                    }
                }

                list = list.child(
                    div()
                        .id(SharedString::from(format!("notif-card-{item_id}")))
                        .debug_selector(move || format!("notif-card-{item_id}"))
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(rgb(t.surface_subtle))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .flex()
                        .items_start()
                        .gap_2p5()
                        .child(
                            div()
                                .pt(px(2.))
                                .flex_shrink_0()
                                .child(icon.render(14.).text_color(rgb(icon_color))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.text))
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .when(!item.timestamp.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(rgb(t.text_muted))
                                                            .child(item.timestamp.clone()),
                                                    )
                                                })
                                                .when(!item.busy, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "notif-dismiss-{item_id}"
                                                            )))
                                                            .debug_selector(move || {
                                                                format!("notif-dismiss-{item_id}")
                                                            })
                                                            .p(px(2.))
                                                            .rounded(px(4.))
                                                            .cursor_pointer()
                                                            .text_color(rgb(t.text_muted))
                                                            .hover(|s| {
                                                                s.bg(rgb(t.surface_hover))
                                                                    .text_color(rgb(t.text))
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.dismiss(item_id, cx);
                                                                },
                                                            ))
                                                            .child(Icon::Close.render(11.)),
                                                    )
                                                }),
                                        ),
                                )
                                .when(!item.detail.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(t.text_secondary))
                                            .child(item.detail.clone()),
                                    )
                                })
                                .when(show_actions, |el| el.child(actions_row)),
                        ),
                );
            }
        }

        div()
            .id("glint-notification-panel")
            .debug_selector(|| "glint-notification-panel".into())
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(self.config.background_visible, |el| el.bg(rgb(t.panel)))
            .track_focus(&self.focus)
            .children(header)
            .child(list)
    }
}
