use crate::theme::ThemePreset;
use std::rc::Rc;

use super::{Icon, Tooltip};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

type ChangeHandler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// A styled text field. Text editing can be connected by composing it with a GPUI input handler.
pub struct InputField {
    theme: ThemePreset,
    label: Option<SharedString>,
    value: Option<SharedString>,
    placeholder: SharedString,
    control: Option<AnyElement>,
    error: Option<SharedString>,
    width: f32,
    focused: bool,
}

impl InputField {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(placeholder: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: None,
            value: None,
            placeholder: placeholder.into(),
            control: None,
            error: None,
            width: 260.,
            focused: false,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Replaces the sample text with a custom GPUI input element.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    pub fn error(mut self, message: impl Into<SharedString>) -> Self {
        self.error = Some(message.into());
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(0.);
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let invalid = self.error.is_some();
        let focused = self.focused && !invalid;
        let mut field = div()
            .w(px(self.width))
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(13.));

        if let Some(label) = self.label {
            field = field.child(
                div()
                    .pl(px(2.))
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.tokens().text_secondary))
                    .child(label),
            );
        }

        let control = if let Some(control) = self.control {
            div()
                .h(px(32.))
                .w_full()
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(if invalid {
                    theme.tokens().danger_hover
                } else if focused {
                    theme.tokens().accent
                } else {
                    theme.tokens().border_subtle
                }))
                .bg(rgb(theme.tokens().surface))
                .shadow_sm()
                .child(control)
        } else {
            div()
                .h(px(32.))
                .w_full()
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(if invalid {
                    theme.tokens().danger_hover
                } else if focused {
                    theme.tokens().accent
                } else {
                    theme.tokens().border_subtle
                }))
                .bg(rgb(theme.tokens().surface))
                .shadow_sm()
                .text_color(rgb(if self.value.is_some() {
                    theme.tokens().text
                } else {
                    theme.tokens().text_muted
                }))
                .child(self.value.unwrap_or(self.placeholder))
        };
        let control = if invalid || focused {
            div()
                .w_full()
                .p(px(3.5))
                .rounded(px(11.))
                .bg(rgb(if invalid {
                    theme.tokens().danger_tint_hover
                } else {
                    theme.tokens().accent_tint
                }))
                .child(control)
        } else {
            control
        };
        field = field.child(control);

        if let Some(error) = self.error {
            field = field.child(
                div()
                    .pl(px(2.))
                    .text_size(px(11.5))
                    .text_color(rgb(theme.tokens().danger_hover))
                    .child(error),
            );
        }

        field
    }
}

/// Search field with the compact key-hint treatment used by the Glass UI reference.
pub struct SearchInput {
    theme: ThemePreset,
    placeholder: SharedString,
    control: Option<AnyElement>,
    shortcut: Option<SharedString>,
    width: f32,
    full_width: bool,
    focused: bool,
    pill: bool,
}

impl SearchInput {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(placeholder: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            placeholder: placeholder.into(),
            control: None,
            shortcut: None,
            width: 250.,
            full_width: false,
            focused: false,
            pill: false,
        }
    }

    /// Compact, filled pill-shaped search field for toolbars and filter bars.
    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Replaces the placeholder with a custom GPUI input element.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(0.);
        self.full_width = false;
        self
    }

    /// Stretch to the available width instead of the fixed width.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn render(self) -> gpui::Div {
        let t = self.theme.tokens();
        let field = div();
        let mut field = (if self.full_width {
            field.w_full()
        } else {
            field.w(px(self.width))
        })
        .min_w_0()
        .h(px(if self.pill { 26. } else { 30. }))
        .px(px(10.))
        .flex()
        .items_center()
        .gap_2();
        field = if self.pill {
            field
                .rounded_full()
                .border_1()
                .border_color(rgb(if self.focused {
                    t.accent
                } else {
                    t.surface_subtle
                }))
                .bg(rgb(t.surface_subtle))
                .text_size(px(12.))
        } else {
            field
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(if self.focused {
                    t.accent
                } else {
                    t.border_subtle
                }))
                .bg(rgb(t.surface))
                .shadow_sm()
                .text_size(px(13.))
        };
        let mut field = field
            .text_color(rgb(t.text_muted))
            .child(Icon::Search.render(if self.pill { 12. } else { 13. }).flex_shrink_0());

        field = field.child(if let Some(control) = self.control {
            div().flex_1().min_w_0().child(control)
        } else {
            div().flex_1().min_w_0().truncate().child(self.placeholder)
        });

        if let Some(shortcut) = self.shortcut {
            field = field.child(
                div()
                    .px(px(4.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_size(px(10.))
                    .child(shortcut),
            );
        }
        field
    }
}

#[derive(Clone)]
pub struct SegmentOption {
    pub label: SharedString,
    pub count: Option<SharedString>,
    icon: Option<Icon>,
    tooltip: Option<SharedString>,
    status_dot: Option<u32>,
    selector: Option<SharedString>,
    disabled: bool,
}

impl SegmentOption {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            count: None,
            icon: None,
            tooltip: None,
            status_dot: None,
            selector: None,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn status_dot(mut self, color: Option<u32>) -> Self {
        self.status_dot = color;
        self
    }

    /// Render the segment muted and ignore clicks, for options that are temporarily unavailable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    /// Expose this segment's bounds to tests through `Window::debug_bounds`.
    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.selector = Some(selector.into());
        self
    }
}

/// macOS-style segmented control with a recessed track and raised selected thumb.
pub struct SegmentedControl {
    id: ElementId,
    theme: ThemePreset,
    options: Vec<SegmentOption>,
    selected: usize,
    tinted: bool,
    compact: bool,
    full_width: bool,
    on_change: Option<ChangeHandler<usize>>,
}

impl SegmentedControl {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    #[track_caller]
    pub fn new(options: impl IntoIterator<Item = SegmentOption>) -> Self {
        Self {
            id: ElementId::CodeLocation(*std::panic::Location::caller()),
            theme: ThemePreset::default(),
            options: options.into_iter().collect(),
            selected: 0,
            tinted: false,
            compact: false,
            full_width: false,
            on_change: None,
        }
    }

    /// Stable identity for controls created in a loop or by the same helper.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    pub fn tinted(mut self) -> Self {
        self.tinted = true;
        self
    }

    /// Narrower segments for sidebars where three labels must share a small header.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Stretch evenly across the parent container width.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Div {
        self.render_inner(None::<&mut Context<crate::components::TextEntry>>)
    }

    pub fn render_with_tooltips<T: Render>(self, cx: &mut Context<T>) -> gpui::Div {
        self.render_inner(Some(cx))
    }

    fn render_inner<T: Render>(self, mut cx: Option<&mut Context<T>>) -> gpui::Div {
        let theme = self.theme;
        let mut track = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(theme.tokens().border_subtle))
            .bg(rgb(theme.tokens().surface_muted));
        if self.full_width {
            track = track.w_full();
        }

        for (index, option) in self.options.into_iter().enumerate() {
            let selected = index == self.selected;
            let disabled = option.disabled;
            let color = if disabled {
                theme.tokens().text_muted
            } else if selected && self.tinted {
                0xffffff
            } else if selected {
                theme.tokens().text
            } else {
                theme.tokens().text_secondary
            };
            let background = if disabled {
                theme.tokens().surface_muted
            } else if selected && self.tinted {
                theme.tokens().accent
            } else if selected {
                if theme.is_dark() {
                    0x5a5a5e
                } else {
                    theme.tokens().surface
                }
            } else {
                theme.tokens().surface_muted
            };

            let has_tooltip = option.tooltip.is_some() && cx.is_some();
            let mut button = div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    format!("glass-segment-{index}").into(),
                ))
                .h(px(24.))
                .px(px(if self.compact { 8. } else { 11. }))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(6.))
                .bg(rgb(background))
                .text_size(px(12.5))
                .text_color(rgb(color));
            if let Some(icon) = option.icon {
                button = button.child(icon.render(15.).flex_shrink_0());
            }
            if !option.label.is_empty() {
                button = button.child(option.label);
            }
            if let Some(dot_color) = option.status_dot {
                button = button.relative().child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .right(px(4.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(rgb(dot_color)),
                );
            }
            if self.full_width {
                button = if has_tooltip {
                    button.w_full().justify_center()
                } else {
                    button.flex_1().min_w_0().justify_center()
                };
            }

            if let Some(count) = option.count {
                button = button.child(
                    div()
                        .text_size(px(10.5))
                        .font_family("monospace")
                        .text_color(rgb(if selected && self.tinted {
                            theme.tokens().accent_tint_hover
                        } else {
                            theme.tokens().text_muted
                        }))
                        .child(count),
                );
            }

            if selected && !disabled {
                button = button.shadow_sm();
            }
            if let Some(selector) = option.selector {
                button = button.debug_selector(move || selector.to_string());
            }
            if let Some(on_change) = self.on_change.clone() {
                if disabled {
                    button = button.opacity(0.55);
                } else {
                    button = button
                        .cursor_pointer()
                        .on_click(move |_: &ClickEvent, window, cx| {
                            on_change(index, window, cx);
                        });
                }
            }
            if let (Some(tip), Some(cx)) = (option.tooltip, cx.as_deref_mut()) {
                let mut wrapped = Tooltip::new(button, tip).theme(theme).render(cx);
                if self.full_width {
                    wrapped = wrapped.flex_1().min_w_0();
                }
                track = track.child(wrapped);
            } else {
                track = track.child(button);
            }
        }
        track
    }
}

impl IntoElement for SegmentedControl {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// The square check control on its own, for reuse outside a labeled row.
pub fn checkbox_control(checked: bool, indeterminate: bool) -> gpui::Div {
    checkbox_control_themed(checked, indeterminate, ThemePreset::default())
}

pub fn checkbox_control_themed(
    checked: bool,
    indeterminate: bool,
    theme: ThemePreset,
) -> gpui::Div {
    let active = checked || indeterminate;
    let mark = if indeterminate { "−" } else { "✓" };
    let mut control = div()
        .w(px(16.))
        .h(px(16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if active {
            theme.tokens().accent
        } else {
            theme.tokens().border_subtle
        }))
        .bg(rgb(if checked {
            theme.tokens().accent
        } else {
            theme.tokens().surface
        }))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(rgb(if checked {
            0xffffff
        } else {
            theme.tokens().text_secondary
        }));
    if active {
        control = control.child(mark);
    }
    control
}

pub struct Checkbox {
    theme: ThemePreset,
    label: SharedString,
    checked: bool,
    indeterminate: bool,
    on_change: Option<ChangeHandler<bool>>,
}

impl Checkbox {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            checked: false,
            indeterminate: false,
            on_change: None,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let mut row = div()
            .id(SharedString::from(format!("glass-checkbox-{}", self.label)))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.5))
            .text_color(rgb(theme.tokens().text_secondary))
            .child(checkbox_control_themed(
                self.checked,
                self.indeterminate,
                self.theme,
            ));
        if !self.label.is_empty() {
            row = row.child(self.label);
        }

        if let Some(on_change) = self.on_change {
            row = row
                .cursor_pointer()
                .on_click(move |_: &ClickEvent, window, cx| {
                    on_change(!self.checked, window, cx);
                });
        }
        row
    }
}

pub struct RadioOption {
    theme: ThemePreset,
    label: SharedString,
    selected: bool,
    on_select: Option<ChangeHandler<()>>,
}

impl RadioOption {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            selected: false,
            on_select: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_select(mut self, handler: impl Fn((), &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let mut control = div()
            .w(px(16.))
            .h(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(999.))
            .border_1()
            .border_color(rgb(if self.selected {
                if theme.is_dark() {
                    0xffffff
                } else {
                    theme.tokens().accent
                }
            } else {
                theme.tokens().border_subtle
            }))
            .bg(rgb(if self.selected {
                if theme.is_dark() {
                    0xffffff
                } else {
                    theme.tokens().accent
                }
            } else {
                theme.tokens().surface
            }));
        if self.selected {
            control = control.child(
                div()
                    .w(px(5.))
                    .h(px(5.))
                    .rounded(px(999.))
                    .bg(rgb(0xffffff)),
            );
        }
        let mut row = div()
            .id(SharedString::from(format!("glass-radio-{}", self.label)))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.5))
            .text_color(rgb(theme.tokens().text_secondary))
            .child(control)
            .child(self.label);
        if let Some(on_select) = self.on_select {
            row = row
                .cursor_pointer()
                .on_click(move |_: &ClickEvent, window, cx| {
                    on_select((), window, cx);
                });
        }
        row
    }
}

pub struct Switch {
    theme: ThemePreset,
    label: SharedString,
    checked: bool,
    on_change: Option<ChangeHandler<bool>>,
}

impl Switch {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            checked: false,
            on_change: None,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let mut track = div()
            .w(px(40.))
            .h(px(24.))
            .p(px(2.))
            .flex()
            .items_center()
            .justify_start()
            .rounded(px(999.))
            .bg(rgb(if self.checked {
                0x34c759
            } else {
                theme.tokens().surface_muted
            }));
        if self.checked {
            track = track.child(div().flex_1());
        }
        track = track.child(
            div()
                .w(px(20.))
                .h(px(20.))
                .rounded(px(999.))
                .bg(rgb(0xffffff))
                .shadow_md(),
        );
        let mut row = div()
            .id(SharedString::from(format!("glass-switch-{}", self.label)))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.5))
            .text_color(rgb(theme.tokens().text_secondary))
            .child(track)
            .child(self.label);
        if let Some(on_change) = self.on_change {
            row = row
                .cursor_pointer()
                .on_click(move |_: &ClickEvent, window, cx| {
                    on_change(!self.checked, window, cx);
                });
        }
        row
    }
}

pub struct Slider {
    theme: ThemePreset,
    value: f32,
    width: f32,
    on_change: Option<ChangeHandler<f32>>,
    drag_start: Option<(gpui::Pixels, f32)>,
}

impl Slider {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            cx.notify();
        }
    }

    pub fn new(value: f32) -> Self {
        Self {
            theme: ThemePreset::default(),
            value: value.clamp(0., 100.),
            width: 190.,
            on_change: None,
            drag_start: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(24.);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    fn begin_drag(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.drag_start = Some((event.position.x, self.value));
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !event.dragging() {
            return;
        }
        let Some((start_x, start_value)) = self.drag_start else {
            return;
        };

        let travel = (self.width - 18.).max(1.);
        let delta = (event.position.x - start_x) / px(travel) * 100.;
        let value = (start_value + delta).clamp(0., 100.);
        if (value - self.value).abs() > 0.01 {
            self.value = value;
            if let Some(on_change) = &self.on_change {
                on_change(value, window, cx);
            }
            cx.notify();
        }
    }

    fn end_drag(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag_start.take().is_some() {
            cx.notify();
        }
    }
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let thumb_left = (self.width - 18.) * self.value / 100.;
        div()
            .id("glass-slider")
            .w(px(self.width))
            .h(px(20.))
            .relative()
            .flex()
            .items_center()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_drag))
            .child(
                div()
                    .w_full()
                    .h(px(4.))
                    .rounded(px(999.))
                    .bg(rgb(theme.tokens().border_subtle)),
            )
            .child(
                div()
                    .id("glass-slider-thumb")
                    .absolute()
                    .left(px(thumb_left))
                    .top(px(1.))
                    .w(px(18.))
                    .h(px(18.))
                    .rounded(px(999.))
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(theme.tokens().surface_muted))
                    .shadow_md()
                    .cursor(gpui::CursorStyle::OpenHand)
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::begin_drag)),
            )
    }
}

pub struct Stepper {
    theme: ThemePreset,
    value: i32,
    min: i32,
    max: i32,
    on_change: Option<ChangeHandler<i32>>,
}

impl Stepper {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(value: i32) -> Self {
        Self {
            theme: ThemePreset::default(),
            value,
            min: i32::MIN,
            max: i32::MAX,
            on_change: None,
        }
    }

    pub fn range(mut self, min: i32, max: i32) -> Self {
        self.min = min.min(max);
        self.max = max.max(min);
        self.value = self.value.clamp(self.min, self.max);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(i32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let mut root = div()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(theme.tokens().border_subtle))
            .bg(rgb(theme.tokens().surface))
            .shadow_sm();

        if let Some(on_change) = self.on_change.clone() {
            let next = (self.value - 1).max(self.min);
            root = root.child(
                div()
                    .id("glass-stepper-decrement")
                    .w(px(26.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.tokens().surface_hover)))
                    .on_click(move |_: &ClickEvent, window, cx| on_change(next, window, cx))
                    .child("−"),
            );
        } else {
            root = root.child(div().w(px(26.)).flex().justify_center().child("−"));
        }

        root = root.child(
            div()
                .h_full()
                .min_w(px(44.))
                .px(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .border_x_1()
                .border_color(rgb(theme.tokens().surface_muted))
                .text_size(px(12.5))
                .font_family("monospace")
                .child(self.value.to_string()),
        );

        if let Some(on_change) = self.on_change {
            let next = (self.value + 1).min(self.max);
            root.child(
                div()
                    .id("glass-stepper-increment")
                    .w(px(26.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.tokens().surface_hover)))
                    .on_click(move |_: &ClickEvent, window, cx| on_change(next, window, cx))
                    .child("+"),
            )
        } else {
            root.child(div().w(px(26.)).flex().justify_center().child("+"))
        }
    }
}

/// Inline tag chips with optional remove handlers.
pub struct TokenInput {
    theme: ThemePreset,
    tags: Vec<SharedString>,
    placeholder: SharedString,
    on_remove: Option<ChangeHandler<usize>>,
    width: f32,
}

impl TokenInput {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(
        tags: impl IntoIterator<Item = impl Into<SharedString>>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self {
            theme: ThemePreset::default(),
            tags: tags.into_iter().map(Into::into).collect(),
            placeholder: placeholder.into(),
            on_remove: None,
            width: 300.,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(0.);
        self
    }

    pub fn on_remove(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let mut root = div()
            .w(px(self.width))
            .min_h(px(32.))
            .px(px(6.))
            .py(px(4.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(theme.tokens().border_subtle))
            .bg(rgb(theme.tokens().surface))
            .shadow_sm();

        for (index, tag) in self.tags.into_iter().enumerate() {
            let mut chip = div()
                .id(SharedString::from(format!("glass-token-{index}")))
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(6.))
                .bg(rgb(theme.tokens().accent_tint))
                .text_size(px(12.5))
                .text_color(rgb(theme.tokens().accent_hover))
                .child(tag);
            if let Some(on_remove) = self.on_remove.clone() {
                chip = chip
                    .cursor_pointer()
                    .on_click(move |_: &ClickEvent, window, cx| {
                        on_remove(index, window, cx);
                    });
            }
            chip = chip.child(
                div()
                    .text_color(rgb(theme.tokens().accent_border))
                    .child("×"),
            );
            root = root.child(chip);
        }
        root.child(
            div()
                .flex_1()
                .text_size(px(13.))
                .text_color(rgb(theme.tokens().text_muted))
                .child(self.placeholder),
        )
    }
}
