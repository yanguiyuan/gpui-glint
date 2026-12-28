//! Shared visual primitives for tool-call preview cards (`api_tool_ui`, `db_tool_ui`,
//! `schedule_memory_tool_ui`, `session_tool_ui`, `skill_tool_ui`).
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use gpui_glint::components::{BadgeTone, Icon, Scrollbar, ScrollbarState, ToneBadge};
use gpui_glint::theme::ThemePreset;

pub(crate) fn badge(
    label: impl Into<SharedString>,
    bg_color: u32,
    text_color: u32,
) -> gpui::Div {
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(bg_color))
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(text_color))
        .flex_shrink_0()
        .child(label.into())
}

pub(crate) fn subtle_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    ToneBadge::new(label)
        .tone(BadgeTone::Neutral)
        .theme(theme)
        .render()
}

pub(crate) fn accent_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    ToneBadge::new(label)
        .tone(BadgeTone::Accent)
        .theme(theme)
        .render()
}

pub(crate) fn success_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    ToneBadge::new(label)
        .tone(BadgeTone::Success)
        .theme(theme)
        .render()
}

pub(crate) fn warning_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    ToneBadge::new(label)
        .tone(BadgeTone::Warning)
        .theme(theme)
        .render()
}

pub(crate) fn danger_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
    ToneBadge::new(label)
        .tone(BadgeTone::Danger)
        .theme(theme)
        .render()
}

pub(crate) fn meta_header(
    icon: Icon,
    title: impl Into<SharedString>,
    badges: Vec<gpui::Div>,
    theme: ThemePreset,
) -> gpui::Div {
    let p = theme.palette();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(icon.render(13.).text_color(rgb(p.text_muted)))
                .child(title.into()),
        )
        .children(badges)
}

pub(crate) fn accent_meta_header(
    icon: Icon,
    title: impl Into<SharedString>,
    badges: Vec<gpui::Div>,
    theme: ThemePreset,
) -> gpui::Div {
    let p = theme.palette();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(icon.render(13.).text_color(rgb(p.accent)))
                .child(title.into()),
        )
        .children(badges)
}

pub(crate) fn scrollable_container(
    id: &'static str,
    scrollbar_selector: &'static str,
    max_height: f32,
    scroll: &ScrollHandle,
    scrollbar: &ScrollbarState,
    theme: ThemePreset,
    inner: gpui::Div,
) -> AnyElement {
    div()
        .relative()
        .w_full()
        .min_w_0()
        .child(
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .max_h(px(max_height))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .pr(px(14.))
                .child(inner)
                .child(crate::command_output::scroll_guard(scroll, 20.)),
        )
        .child(
            div()
                .debug_selector(move || scrollbar_selector.into())
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .bottom(px(4.))
                .child(Scrollbar::vertical(scroll, scrollbar).theme(theme).render()),
        )
        .into_any_element()
}

pub(crate) fn empty_state(text: &'static str, theme: ThemePreset) -> AnyElement {
    let p = theme.palette();
    div()
        .w_full()
        .py_2()
        .px_3()
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .text_size(px(12.))
        .text_color(rgb(p.text_muted))
        .child(text)
        .into_any_element()
}
