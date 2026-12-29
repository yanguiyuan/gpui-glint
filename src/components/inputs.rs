use crate::theme::ThemePreset;
use std::rc::Rc;

use super::{Icon, Tooltip};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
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

const SEGMENT_ANIM_MS: u64 = 160;
const SEGMENT_CACHE_LIMIT: usize = 256;

#[derive(Clone, Copy)]
struct SegmentTransition {
    from_left: f32,
    from_width: f32,
    to_left: f32,
    to_width: f32,
    started_at: std::time::Instant,
    generation: u64,
}

impl SegmentTransition {
    fn current_rect(&self, now: std::time::Instant) -> Option<(f32, f32)> {
        let elapsed = now.saturating_duration_since(self.started_at).as_secs_f32();
        let duration = SEGMENT_ANIM_MS as f32 / 1000.0;
        if elapsed >= duration {
            return None;
        }
        let raw = (elapsed / duration).clamp(0.0, 1.0);
        // Matches gpui::ease_out_quint().
        let eased = 1.0 - (1.0 - raw).powi(5);
        Some((
            self.from_left + (self.to_left - self.from_left) * eased,
            self.from_width + (self.to_width - self.from_width) * eased,
        ))
    }
}

#[derive(Default)]
struct SegmentAnimState {
    last_selected: Option<usize>,
    rects: Vec<(f32, f32)>,
    transition: Option<SegmentTransition>,
    generation: u64,
}

thread_local! {
    static SEGMENT_ANIM_CACHE: std::cell::RefCell<std::collections::HashMap<ElementId, SegmentAnimState>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn prepare_segment_transition(
    id: &ElementId,
    selected: usize,
    option_count: usize,
) -> Option<SegmentTransition> {
    let now = std::time::Instant::now();
    SEGMENT_ANIM_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > SEGMENT_CACHE_LIMIT && !cache.contains_key(id) {
            cache.clear();
        }
        let state = cache.entry(id.clone()).or_default();
        if state.rects.len() != option_count {
            state.rects.clear();
            state.transition = None;
            state.last_selected = Some(selected);
            return None;
        }
        if let Some(prev) = state.last_selected {
            if prev != selected {
                let from = state
                    .transition
                    .and_then(|tr| tr.current_rect(now))
                    .or_else(|| state.rects.get(prev).copied());
                let to = state.rects.get(selected).copied();
                state.last_selected = Some(selected);
                if let (Some((from_left, from_width)), Some((to_left, to_width))) = (from, to) {
                    state.generation = state.generation.wrapping_add(1);
                    let tr = SegmentTransition {
                        from_left,
                        from_width,
                        to_left,
                        to_width,
                        started_at: now,
                        generation: state.generation,
                    };
                    state.transition = Some(tr);
                    return Some(tr);
                }
                state.transition = None;
                return None;
            }
        } else {
            state.last_selected = Some(selected);
            return None;
        }

        if let Some(tr) = state.transition {
            if tr.current_rect(now).is_some() {
                return Some(tr);
            }
            state.transition = None;
        }
        None
    })
}

fn record_segment_rects(id: &ElementId, rects: Vec<(f32, f32)>) {
    SEGMENT_ANIM_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(state) = cache.get_mut(id) {
            state.rects = rects;
        }
    });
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
        use gpui::AnimationExt as _;
        let theme = self.theme;
        let t = theme.tokens();
        let option_count = self.options.len();
        let selected_disabled = self
            .options
            .get(self.selected)
            .is_some_and(|option| option.disabled);
        let active_transition = if selected_disabled {
            None
        } else {
            prepare_segment_transition(&self.id, self.selected, option_count)
        };
        let has_thumb = active_transition.is_some();

        let liquid = theme.is_liquid_glass();
        let track_bg = if liquid {
            rgba(if theme.is_dark() {
                0xffffff12
            } else {
                0x0f1a2e10
            })
        } else if theme.is_dark() {
            rgb(t.panel).into()
        } else {
            rgb(t.surface_muted).into()
        };
        let thumb_bg = if self.tinted {
            rgb(t.accent).into()
        } else if liquid {
            rgba(if theme.is_dark() {
                0xffffff24
            } else {
                0xffffffe8
            })
        } else if theme.is_dark() {
            rgb(t.surface_subtle).into()
        } else {
            rgb(t.surface).into()
        };

        let mut inner = div().relative().flex().items_center().gap(px(2.));
        if self.full_width {
            inner = inner.w_full().min_w_0();
        }

        if let Some(tr) = active_transition {
            let thumb_id = ElementId::NamedChild(
                std::sync::Arc::new(self.id.clone()),
                SharedString::from(format!("glass-segment-thumb-{}", tr.generation)),
            );
            let mut thumb = div()
                .absolute()
                .top_0()
                .h(px(24.))
                .rounded(px(if liquid { 999. } else { 6. }))
                .bg(thumb_bg)
                .shadow_sm();
            if !self.tinted && liquid {
                thumb = thumb.border_1().border_color(rgba(theme.glass_line()));
            } else if !self.tinted && theme.is_dark() {
                thumb = thumb.border_1().border_color(rgb(t.border));
            }
            inner = inner.child(thumb.with_animation(
                thumb_id,
                gpui::Animation::new(std::time::Duration::from_millis(SEGMENT_ANIM_MS))
                    .with_easing(gpui::ease_out_quint()),
                move |el, delta| {
                    let left = tr.from_left + (tr.to_left - tr.from_left) * delta;
                    let width = tr.from_width + (tr.to_width - tr.from_width) * delta;
                    el.left(px(left)).w(px(width))
                },
            ));
        }

        for (index, option) in self.options.into_iter().enumerate() {
            let selected = index == self.selected;
            let disabled = option.disabled;
            let color = if disabled {
                t.text_muted
            } else if selected && self.tinted {
                t.text_on_accent
            } else if selected {
                t.text
            } else {
                t.text_secondary
            };

            let has_tooltip = option.tooltip.is_some() && cx.is_some();
            let mut button = div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    format!("glass-segment-{index}").into(),
                ))
                .h(px(24.))
                .px(px(if self.compact {
                    if self.full_width { 4. } else { 8. }
                } else {
                    11.
                }))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(if liquid { 999. } else { 6. }))
                .text_size(px(if self.compact { 11.5 } else { 12.5 }))
                .text_color(rgb(color));
            if selected && !disabled && !has_thumb {
                button = button.bg(thumb_bg).shadow_sm();
                if !self.tinted && liquid {
                    button = button.border_1().border_color(rgba(theme.glass_line()));
                } else if !self.tinted && theme.is_dark() {
                    button = button.border_1().border_color(rgb(t.border));
                }
            } else if !selected && !disabled {
                button = button.hover(move |style| style.text_color(rgb(t.text)));
            }
            if let Some(icon) = option.icon {
                button = button.child(icon.render(15.).flex_shrink_0());
            }
            if !option.label.is_empty() {
                if self.full_width {
                    button = button.child(div().min_w_0().truncate().child(option.label));
                } else {
                    button = button.child(option.label);
                }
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
                    button.w_full().overflow_hidden().justify_center()
                } else {
                    button.flex_1().min_w_0().overflow_hidden().justify_center()
                };
            }

            if let Some(count) = option.count {
                button = button.child(
                    div()
                        .text_size(px(10.5))
                        .font_family(crate::code_font::family())
                        .text_color(rgb(if selected && self.tinted {
                            t.text_on_accent
                        } else {
                            t.text_muted
                        }))
                        .child(count),
                );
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
                inner = inner.child(wrapped);
            } else {
                inner = inner.child(button);
            }
        }

        let id_for_bounds = self.id.clone();
        let inner = inner.on_children_prepainted(move |children, _, _| {
            let start = usize::from(has_thumb);
            if option_count == 0 || children.len() < start + option_count {
                return;
            }
            let base_x = f32::from(children[start].origin.x);
            let rects = children[start..start + option_count]
                .iter()
                .map(|bounds| (f32::from(bounds.origin.x) - base_x, f32::from(bounds.size.width)))
                .collect();
            record_segment_rects(&id_for_bounds, rects);
        });

        let mut track = div()
            .flex()
            .items_center()
            .p(px(2.))
            .rounded(px(if liquid { 999. } else { 8. }))
            .border_1()
            .border_color(if liquid {
                rgba(theme.glass_line())
            } else {
                rgb(t.border_subtle).into()
            })
            .bg(track_bg)
            .child(inner);
        if self.full_width {
            track = track.w_full().min_w_0();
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
    use gpui::AnimationExt as _;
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
            theme.tokens().text_on_accent
        } else {
            theme.tokens().text_secondary
        }));
    if active {
        control = control.child(
            div().child(mark).with_animation(
                if indeterminate {
                    "glass-checkbox-indeterminate"
                } else {
                    "glass-checkbox-checked"
                },
                gpui::Animation::new(std::time::Duration::from_millis(100))
                    .with_easing(gpui::ease_out_quint()),
                |view, t| view.opacity(0.4 + 0.6 * t),
            ),
        );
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
        use gpui::AnimationExt as _;
        let theme = self.theme;
        let checked = self.checked;
        let thumb_anim_id = SharedString::from(format!(
            "glass-switch-thumb-{}-{}",
            self.label, checked
        ));
        let track = div()
            .w(px(40.))
            .h(px(24.))
            .p(px(2.))
            .flex()
            .items_center()
            .justify_start()
            .rounded(px(999.))
            .bg(rgb(if checked {
                theme.tokens().success
            } else {
                theme.tokens().surface_muted
            }))
            .child(
                div()
                    .w(px(20.))
                    .h(px(20.))
                    .rounded(px(999.))
                    .bg(rgb(0xffffff))
                    .shadow_md()
                    .with_animation(
                        thumb_anim_id,
                        gpui::Animation::new(std::time::Duration::from_millis(120))
                            .with_easing(gpui::ease_out_quint()),
                        move |knob, t| {
                            let offset = if checked { 16. * t } else { 16. * (1. - t) };
                            knob.ml(px(offset))
                        },
                    ),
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
    theme: Option<ThemePreset>,
    value: f32,
    width: f32,
    on_change: Option<ChangeHandler<f32>>,
    drag_start: Option<(gpui::Pixels, f32)>,
}

impl Slider {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    pub fn new(value: f32) -> Self {
        Self {
            theme: None,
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
        let theme = crate::theme::resolve_theme(self.theme, cx);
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
                .font_family(crate::code_font::family())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_transition_interpolates_measured_bounds_and_resets_on_count_change() {
        let id = ElementId::Name("test-segmented-anim".into());

        // First render has no measured bounds yet, so no transition is started.
        assert!(prepare_segment_transition(&id, 0, 3).is_none());

        // Simulate on_children_prepainted recording unequal segment widths.
        record_segment_rects(&id, vec![(0.0, 64.0), (66.0, 82.0), (150.0, 70.0)]);

        // Staying on the same segment does not start a transition.
        assert!(prepare_segment_transition(&id, 0, 3).is_none());

        // Switching from 0 -> 2 starts a transition from segment 0 to segment 2.
        let tr = prepare_segment_transition(&id, 2, 3).expect("transition should start");
        assert_eq!((tr.from_left, tr.from_width), (0.0, 64.0));
        assert_eq!((tr.to_left, tr.to_width), (150.0, 70.0));
        assert_eq!(tr.generation, 1);

        // Interrupting mid-flight to segment 1 starts from the current interpolated rect.
        let tr2 = prepare_segment_transition(&id, 1, 3).expect("retarget should start");
        assert_eq!((tr2.to_left, tr2.to_width), (66.0, 82.0));
        assert_eq!(tr2.generation, 2);

        // Changing option count clears stale bounds and skips animating.
        assert!(prepare_segment_transition(&id, 0, 2).is_none());
    }
}

