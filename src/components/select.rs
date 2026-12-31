use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt as _, App, AppContext, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, deferred, div, px, rgb,
};

use super::{Icon, TextEntry};
use crate::theme::ThemePreset;

/// A stable value and its display label. Values should be unique within a Select.
#[derive(Clone, Debug)]
pub struct SelectOption {
    pub value: SharedString,
    pub label: SharedString,
    pub disabled: bool,
    /// 可选的 0xRRGGBB 文字色，用于选项及选中后的触发器。
    pub color: Option<u32>,
    /// 可选的级联子选项。悬停时在右侧展开子菜单，父项与子项均可直接点击选中。
    pub children: Vec<SelectOption>,
}
impl SelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            color: None,
            children: Vec::new(),
        }
    }
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn children(mut self, children: impl IntoIterator<Item = SelectOption>) -> Self {
        self.children = children.into_iter().collect();
        self
    }
}

#[derive(Clone, Debug)]
pub enum SelectEvent {
    Changed(SharedString),
}

/// Controlled single selection. Subscribe to Changed and commit with set_selected.
/// Search uses TextEntry; register bind_text_entry_keys once in the application.
pub struct Select {
    options: Vec<SelectOption>,
    selected: Option<SharedString>,
    placeholder: SharedString,
    searchable: bool,
    disabled: bool,
    open: bool,
    was_open: bool,
    closing_until: Option<std::time::Instant>,
    closing_task: Option<gpui::Task<()>>,
    active: Option<usize>,
    open_path: Vec<usize>,
    scroll: ScrollHandle,
    scroll_pending: bool,
    width: f32,
    min_width: f32,
    full_width: bool,
    embedded: bool,
    theme: Option<ThemePreset>,
    focus: FocusHandle,
    search: Entity<TextEntry>,
    _search_subscription: Subscription,
}
impl EventEmitter<SelectEvent> for Select {}
impl Focusable for Select {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Select {
    pub fn new(options: impl IntoIterator<Item = SelectOption>, cx: &mut Context<Self>) -> Self {
        let labels = crate::desktop::locale(cx).labels();
        let search = cx.new(|cx| TextEntry::new(cx, labels.select_search_placeholder, ""));
        let subscription = cx.observe(&search, |this, _, cx| {
            this.scroll_pending = true;
            if !this
                .visible(cx)
                .contains(&this.active.unwrap_or(usize::MAX))
            {
                this.active = this
                    .visible(cx)
                    .into_iter()
                    .find(|&i| !this.options[i].disabled);
            }
            cx.notify();
        });
        Self {
            options: options.into_iter().collect(),
            selected: None,
            placeholder: labels.select_placeholder.into(),
            searchable: false,
            disabled: false,
            open: false,
            was_open: false,
            closing_until: None,
            closing_task: None,
            active: None,
            open_path: Vec::new(),
            scroll: ScrollHandle::new(),
            scroll_pending: true,
            width: 220.,
            min_width: 100.,
            full_width: false,
            embedded: false,
            theme: None,
            focus: cx.focus_handle(),
            search,
            _search_subscription: subscription,
        }
    }
    pub(crate) fn embedded(mut self, width: f32) -> Self {
        self.embedded = true;
        self.width = width.max(0.);
        self.min_width = 60.;
        self
    }
    pub fn selected(mut self, value: impl Into<SharedString>) -> Self {
        self.selected = Some(value.into());
        self
    }
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(0.);
        self
    }
    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.width = width.max(0.);
        cx.notify();
    }
    /// Minimum trigger width in pixels (100 by default). Can be lowered for table cells.
    /// Applied independently of builder order; the popup follows the effective width.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width.max(0.);
        self
    }
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }
    pub fn set_full_width(&mut self, full_width: bool, cx: &mut Context<Self>) {
        self.full_width = full_width;
        cx.notify();
    }
    pub fn set_min_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.min_width = width.max(0.);
        cx.notify();
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = Some(theme);
        self.search
            .update(cx, |input, cx| input.set_theme(theme, cx));
        cx.notify();
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            self.search.update(cx, |input, cx| input.clear_theme(cx));
            cx.notify();
        }
    }
    pub fn theme_preset(&self) -> ThemePreset {
        self.theme.unwrap_or_default()
    }
    pub fn value(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }
    pub fn set_selected(&mut self, value: Option<SharedString>, cx: &mut Context<Self>) {
        self.selected = value;
        cx.notify();
    }
    /// Unknown selected values display the placeholder until a matching option is supplied.
    pub fn set_options(
        &mut self,
        options: impl IntoIterator<Item = SelectOption>,
        cx: &mut Context<Self>,
    ) {
        self.options = options.into_iter().collect();
        self.open_path.clear();
        self.scroll_pending = true;
        self.active = self
            .visible(cx)
            .into_iter()
            .find(|&i| !self.options[i].disabled);
        cx.notify();
    }
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        if disabled {
            self.open = false;
            self.open_path.clear();
        }
        cx.notify();
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.open_path.clear();
        cx.notify();
    }
    fn visible(&self, cx: &App) -> Vec<usize> {
        matching_options(
            &self.options,
            if self.searchable {
                self.search.read(cx).value()
            } else {
                ""
            },
        )
    }
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.search
            .update(cx, |search, cx| search.set_value("", cx));
        self.open_path = self
            .selected
            .as_deref()
            .and_then(|value| option_ancestor_path(&self.options, value))
            .unwrap_or_default();
        self.active = self
            .options
            .iter()
            .position(|o| !o.disabled && Some(&o.value) == self.selected.as_ref())
            .or_else(|| self.open_path.first().copied())
            .or_else(|| self.options.iter().position(|o| !o.disabled));
        self.open = true;
        self.scroll_pending = true;
        if self.searchable {
            window.focus(&self.search.focus_handle(cx), cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    fn choose_value(&mut self, value: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.open_path.clear();
        window.focus(&self.focus, cx);
        if Some(&value) != self.selected.as_ref() {
            cx.emit(SelectEvent::Changed(value));
        }
        cx.notify();
    }
    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(option) = self.options.get(index).filter(|o| !o.disabled) {
            let value = option.value.clone();
            self.choose_value(value, window, cx);
        }
    }
    fn hover_cascade(&mut self, depth: usize, index: usize, has_children: bool, cx: &mut Context<Self>) {
        let mut next = self.open_path.clone();
        next.truncate(depth);
        if has_children {
            next.push(index);
        }
        if next != self.open_path {
            self.open_path = next;
            cx.notify();
        }
    }
    fn keyboard(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.disabled {
            return false;
        }
        match key {
            "escape" if self.open => {
                self.close(cx);
                window.focus(&self.focus, cx);
            }
            "enter" | "space" if !self.open => self.open(window, cx),
            "enter" if self.open => {
                if let Some(i) = self.active {
                    self.choose(i, window, cx);
                }
            }
            "up" | "down" | "home" | "end" => {
                if !self.open {
                    self.open(window, cx);
                }
                let enabled: Vec<_> = self
                    .visible(cx)
                    .into_iter()
                    .filter(|&i| !self.options[i].disabled)
                    .collect();
                self.active = next_option(&enabled, self.active, key);
                self.scroll_pending = true;
                cx.notify();
            }
            "tab" if self.open => {
                self.close(cx);
                return false;
            }
            _ => return false,
        }
        true
    }
}
fn find_option_by_value<'a>(options: &'a [SelectOption], value: &str) -> Option<&'a SelectOption> {
    for option in options {
        if option.value.as_ref() == value {
            return Some(option);
        }
        if let Some(found) = find_option_by_value(&option.children, value) {
            return Some(found);
        }
    }
    None
}
fn option_contains_value(option: &SelectOption, value: &str) -> bool {
    option.value.as_ref() == value
        || option
            .children
            .iter()
            .any(|child| option_contains_value(child, value))
}
fn option_ancestor_path(options: &[SelectOption], value: &str) -> Option<Vec<usize>> {
    for (index, option) in options.iter().enumerate() {
        if option.value.as_ref() == value {
            return Some(Vec::new());
        }
        if let Some(mut sub) = option_ancestor_path(&option.children, value) {
            sub.insert(0, index);
            return Some(sub);
        }
    }
    None
}
fn matching_options(options: &[SelectOption], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    options
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            o.label.to_lowercase().contains(&query) || o.value.to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect()
}
fn next_option(enabled: &[usize], active: Option<usize>, key: &str) -> Option<usize> {
    if enabled.is_empty() {
        return None;
    }
    let position = active.and_then(|a| enabled.iter().position(|&i| i == a));
    let index = match key {
        "home" => 0,
        "end" => enabled.len() - 1,
        "up" => position.map_or(enabled.len() - 1, |p| p.saturating_sub(1)),
        _ => position.map_or(0, |p| (p + 1).min(enabled.len() - 1)),
    };
    Some(enabled[index])
}
impl Render for Select {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(120);
        if self.open {
            self.was_open = true;
            self.closing_until = None;
            self.closing_task = None;
        } else if self.was_open {
            self.was_open = false;
            self.closing_until = Some(std::time::Instant::now() + CLOSE);
            self.closing_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CLOSE).await;
                let _ = this.update(cx, |this, cx| {
                    this.closing_until = None;
                    cx.notify();
                });
            }));
        }
        let closing = !self.open
            && self
                .closing_until
                .is_some_and(|until| until > std::time::Instant::now());
        let is_open_now = self.open;
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let override_theme = self.theme;
        self.search.update(cx, |input, cx| match override_theme {
            Some(t) => input.set_theme(t, cx),
            None => input.clear_theme(cx),
        });
        let p = theme.palette();
        let option = self
            .selected
            .as_deref()
            .and_then(|value| find_option_by_value(&self.options, value));
        let label = option
            .map(|o| o.label.clone())
            .unwrap_or(self.placeholder.clone());
        let mut trigger = div()
            .id("select-trigger")
            .h(px(30.))
            .w_full()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .when(theme.is_liquid_glass(), |el| el.rounded_full())
            .when(!theme.is_liquid_glass(), |el| el.rounded(px(7.)))
            .border_1()
            .border_color(rgb(if self.open { p.accent } else { p.border }))
            .bg(rgb(p.surface))
            .text_size(px(13.))
            .text_color(rgb(if self.disabled || option.is_none() {
                p.text_muted
            } else {
                option.and_then(|option| option.color).unwrap_or(p.text)
            }))
            .when(!self.disabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
            })
            .when_some((!self.open && option.is_some()).then(|| label.clone()), move |el, tip| {
                el.tooltip(move |_, cx| super::tooltip::tooltip_view(tip.clone(), theme, cx))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if this.open {
                    this.close(cx);
                } else {
                    this.open(window, cx);
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .child(Icon::disclosure(12., self.open)),
            );
        if self.embedded {
            trigger = trigger
                .border_0()
                .rounded(px(0.))
                .bg(gpui::rgba(0x00000000));
        }
        let mut root = div()
            .id("glass-select")
            .relative()
            .when(self.full_width, |el| el.w_full().min_w(px(self.min_width)))
            .when(!self.full_width, |el| {
                el.w(px(self.width.max(self.min_width))).flex_shrink_0()
            })
            .track_focus(&self.focus)
            .tab_index(if self.disabled { -1 } else { 0 })
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                // Home/End remain text navigation while searching.
                if this.searchable
                    && this.open
                    && matches!(event.keystroke.key.as_str(), "home" | "end" | "space")
                {
                    return;
                }
                if this.keyboard(&event.keystroke.key, window, cx) {
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }))
            .child(trigger);
        if self.open || closing {
            let panel_width = if self.embedded {
                self.width.max(self.min_width).max(150.)
            } else {
                self.width.max(self.min_width)
            };
            let menu_shell = |cx: &Context<Self>| {
                super::ThemeSurfaceExt::glass_overlay(
                    div().w(px(panel_width)).flex_shrink_0().p(px(7.)),
                    theme,
                    super::OverlaySurface::Select,
                    crate::desktop::reduce_transparency(cx),
                )
                .shadow_lg()
                // Keep wheel events inside the popup from scrolling the page
                // content behind it.
                .occlude()
                .flex()
                .flex_col()
                .gap(px(5.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
            };
            let mut menu = menu_shell(cx);
            if self.searchable {
                menu = menu.child(
                    div()
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface_subtle))
                        .child(Icon::Search.render(13.))
                        .child(div().flex_1().min_w_0().child(self.search.clone())),
                );
            }
            let visible = self.visible(cx);
            if self.scroll_pending {
                if let Some(position) = visible.iter().position(|&i| Some(i) == self.active) {
                    self.scroll.scroll_to_item(position);
                }
                self.scroll_pending = false;
            }
            let mut list = div()
                .id("select-options")
                .max_h(px(188.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .gap(px(1.));
            if visible.is_empty() {
                list = list.child(
                    div()
                        .p_3()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(crate::desktop::locale(cx).labels().select_empty),
                );
            }
            let render_row = |depth: usize,
                              index: usize,
                              o: &SelectOption,
                              active: bool,
                              expanded: bool,
                              cx: &mut Context<Self>| {
                let selected = Some(&o.value) == self.selected.as_ref();
                let contains_selected = self
                    .selected
                    .as_deref()
                    .is_some_and(|value| !selected && option_contains_value(o, value));
                let has_children = !o.children.is_empty();
                let value = o.value.clone();
                let disabled = o.disabled;
                let row_id = if depth == 0 {
                    ("select-option", index)
                } else {
                    ("select-suboption", depth * 10_000 + index)
                };
                let option_tip = o.label.clone();
                div()
                    .id(row_id)
                    .tooltip(move |_, cx| {
                        super::tooltip::tooltip_view(option_tip.clone(), theme, cx)
                    })
                    .h(px(30.))
                    .flex_shrink_0()
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .rounded(px(5.))
                    .text_size(px(13.))
                    .text_color(rgb(if disabled {
                        p.text_muted
                    } else {
                        o.color.unwrap_or(if selected || contains_selected {
                            p.accent
                        } else {
                            p.text
                        })
                    }))
                    .when(active && !disabled, |el| {
                        el.bg(rgb(p.accent)).text_color(rgb(0xffffff))
                    })
                    .when(!active && expanded && !disabled, |el| {
                        el.bg(rgb(p.surface_subtle))
                    })
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.accent)).text_color(rgb(0xffffff)))
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.hover_cascade(depth, index, has_children, cx);
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_value(value.clone(), window, cx);
                            }))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(o.label.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(selected, |el| el.child("✓"))
                            .when(has_children, |el| {
                                el.child(Icon::ChevronRight.render(12.))
                            }),
                    )
            };
            let active_root = self.active;
            let open_root = self.open_path.first().copied();
            let root_options: Vec<(usize, SelectOption)> = visible
                .into_iter()
                .map(|i| (i, self.options[i].clone()))
                .collect();
            for (i, o) in root_options {
                let expanded = open_root == Some(i) && !o.children.is_empty();
                list = list.child(render_row(
                    0,
                    i,
                    &o,
                    active_root == Some(i) && open_root.is_none(),
                    expanded,
                    cx,
                ));
            }

            let mut cascade_row = div()
                .flex()
                .flex_row()
                .items_start()
                .child(menu.child(list));

            // Render expanded submenu levels to the right of their parent panel.
            let mut sub_panels: Vec<(usize, Option<usize>, Vec<SelectOption>)> = Vec::new();
            let mut slice = self.options.as_slice();
            for (depth, &idx) in self.open_path.iter().enumerate() {
                let Some(parent) = slice.get(idx) else {
                    break;
                };
                if parent.children.is_empty() {
                    break;
                }
                let next_expanded = self.open_path.get(depth + 1).copied();
                sub_panels.push((depth + 1, next_expanded, parent.children.clone()));
                slice = parent.children.as_slice();
            }
            for (depth, expanded_idx, items) in sub_panels {
                let mut sub_list = div()
                    .id(("select-submenu-options", depth))
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.));
                for (i, item) in items.iter().enumerate() {
                    let expanded = expanded_idx == Some(i) && !item.children.is_empty();
                    sub_list = sub_list.child(render_row(depth, i, item, false, expanded, cx));
                }
                cascade_row = cascade_row.child(
                    div()
                        .pl(px(4.))
                        .flex_shrink_0()
                        .child(menu_shell(cx).child(sub_list)),
                );
            }

            // Include the trigger in the outside-click bounds so it still toggles closed.
            let popup = div()
                .absolute()
                .top_0()
                .left_0()
                .pt(px(36.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
                .child(cascade_row);
            root = root.child(
                deferred(
                    popup.with_animation(
                        if is_open_now {
                            "select-popup-enter"
                        } else {
                            "select-popup-enter-out"
                        },
                        Animation::new(std::time::Duration::from_millis(140))
                            .with_easing(gpui::ease_out_quint()),
                        move |el, t| el.opacity(if is_open_now { t } else { 1. - t }),
                    ),
                )
                .with_priority(10),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_matches_labels_and_values_case_insensitively() {
        let options = [
            SelectOption::new("staging", "预发布环境"),
            SelectOption::new("prod", "生产环境"),
        ];
        assert_eq!(matching_options(&options, " STAG "), vec![0]);
        assert_eq!(matching_options(&options, "生产"), vec![1]);
        assert!(matching_options(&options, "missing").is_empty());
    }
    #[test]
    fn navigation_handles_filtered_gaps_and_boundaries() {
        let enabled = [1, 4, 8];
        assert_eq!(next_option(&enabled, Some(1), "down"), Some(4));
        assert_eq!(next_option(&enabled, Some(8), "down"), Some(8));
        assert_eq!(next_option(&enabled, Some(1), "up"), Some(1));
        assert_eq!(next_option(&enabled, Some(2), "up"), Some(8));
        assert_eq!(next_option(&[], None, "down"), None);
        assert_eq!(next_option(&enabled, Some(4), "home"), Some(1));
        assert_eq!(next_option(&enabled, None, "end"), Some(8));
    }
    #[test]
    fn cascade_lookup_finds_nested_values_and_ancestor_paths() {
        let options = vec![
            SelectOption::new("0", "不使用环境"),
            SelectOption::new("1", "Base").children([
                SelectOption::new("2", "Staging").children([SelectOption::new("3", "Feature")]),
                SelectOption::new("4", "QA"),
            ]),
        ];
        assert_eq!(
            find_option_by_value(&options, "3").map(|o| o.label.as_ref()),
            Some("Feature")
        );
        assert_eq!(option_ancestor_path(&options, "1"), Some(vec![]));
        assert_eq!(option_ancestor_path(&options, "2"), Some(vec![1]));
        assert_eq!(option_ancestor_path(&options, "3"), Some(vec![1, 0]));
        assert_eq!(option_ancestor_path(&options, "4"), Some(vec![1]));
        assert_eq!(option_ancestor_path(&options, "99"), None);
        assert!(option_contains_value(&options[1], "3"));
        assert!(!option_contains_value(&options[0], "3"));
    }
}
