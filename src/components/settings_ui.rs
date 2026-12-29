//! Generic, business-agnostic Settings UI component kit (L4).
//!
//! Provides cohesive layout, section, card, row, choice card, disclosure,
//! notice, footer, and empty-state primitives shared across all Settings pages.

use super::{BadgeTone, BannerTone, CountBadge, Icon, InputField, TextEntry, ToneBadge};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, App, ClickEvent, ColorExt as _, Div, ElementId, Entity, FontWeight, IntoElement,
    ParentElement, SharedString, Styled, Window, div, prelude::*, px, rgb,
};
use std::rc::Rc;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Outer scrollable Settings page layout wrapping `settings_page_container`.
pub struct SettingsPage {
    header: AnyElement,
    children: Vec<AnyElement>,
    debug_selector: Option<SharedString>,
}

impl SettingsPage {
    pub fn new(header: impl IntoElement) -> Self {
        Self {
            header: header.into_any_element(),
            children: Vec::new(),
            debug_selector: None,
        }
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children
            .extend(children.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }

    pub fn when_some<T>(self, option: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        if let Some(value) = option {
            f(self, value)
        } else {
            self
        }
    }

    pub fn render(self) -> Div {
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .child(self.header)
            .children(self.children);
        if let Some(selector) = self.debug_selector {
            body = body.debug_selector(move || selector.to_string());
        }
        super::settings_page_container(body)
    }
}

impl IntoElement for SettingsPage {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Unified header for both standard scrollable Settings pages (28px title)
/// and compact full-height master-detail Settings views (20px title + bottom hairline).
pub struct SettingsPageHeader {
    title: SharedString,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
    notice: Option<AnyElement>,
    compact: bool,
    theme: ThemePreset,
}

impl SettingsPageHeader {
    pub fn new(title: impl Into<SharedString>, theme: ThemePreset) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            actions: Vec::new(),
            notice: None,
            compact: false,
            theme,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn actions(mut self, actions: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.actions
            .extend(actions.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn notice(mut self, notice: impl IntoElement) -> Self {
        self.notice = Some(notice.into_any_element());
        self
    }

    pub fn when_some_notice<T>(
        mut self,
        option: Option<T>,
        f: impl FnOnce(T) -> AnyElement,
    ) -> Self {
        if let Some(value) = option {
            self.notice = Some(f(value));
        }
        self
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let top_row = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(if self.compact { 3. } else { 6. }))
                    .child(
                        div()
                            .text_size(px(if self.compact { 20. } else { 28. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(self.title),
                    )
                    .when_some(self.subtitle, |col, sub| {
                        col.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(sub),
                        )
                    }),
            )
            .when(!self.actions.is_empty(), |row| {
                row.child(
                    div()
                        .when(!self.compact, |el| el.pt_1())
                        .when(self.compact, |el| el.pt_0p5())
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .children(self.actions),
                )
            });

        if self.compact {
            div()
                .flex_shrink_0()
                .px_6()
                .py_4()
                .border_b_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap_2p5()
                .child(top_row)
                .when_some(self.notice, |el, notice| el.child(notice))
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(top_row)
                .when_some(self.notice, |el, notice| el.child(notice))
        }
    }
}

impl IntoElement for SettingsPageHeader {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Groups a section title row (optional count badge, caption, trailing action) with its body.
pub struct SettingsSection {
    title: SharedString,
    count: Option<usize>,
    caption: Option<SharedString>,
    trailing: Option<AnyElement>,
    children: Vec<AnyElement>,
    theme: ThemePreset,
}

impl SettingsSection {
    pub fn new(title: impl Into<SharedString>, theme: ThemePreset) -> Self {
        Self {
            title: title.into(),
            count: None,
            caption: None,
            trailing: None,
            children: Vec::new(),
            theme,
        }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn caption(mut self, caption: impl Into<SharedString>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children
            .extend(children.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn when_some<T>(self, option: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        if let Some(value) = option {
            f(self, value)
        } else {
            self
        }
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title),
                    )
                    .when_some(self.count, |row, count| {
                        row.child(CountBadge::new(count.to_string()).theme(self.theme).render())
                    })
                    .when_some(self.caption, |row, caption| {
                        row.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child(caption),
                        )
                    }),
            )
            .when_some(self.trailing, |row, trailing| row.child(trailing));

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(header)
            .children(self.children)
    }
}

impl IntoElement for SettingsSection {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Bordered Settings card that automatically inserts hairline dividers between `.row(...)` items.
/// Headers stay transparent to avoid rounded-corner background bleed (`overflow_hidden` is rectangular).
pub struct SettingsCard {
    theme: ThemePreset,
    items: Vec<(bool, AnyElement)>,
    has_items: bool,
}

impl SettingsCard {
    pub fn new(theme: ThemePreset) -> Self {
        Self {
            theme,
            items: Vec::new(),
            has_items: false,
        }
    }

    /// Adds a transparent header element at the top of the card without a preceding divider.
    pub fn header(mut self, el: impl IntoElement) -> Self {
        self.items.push((false, el.into_any_element()));
        self.has_items = true;
        self
    }

    /// Adds a row, automatically inserting a hairline top divider if an item precedes it.
    pub fn row(mut self, el: impl IntoElement) -> Self {
        self.items.push((self.has_items, el.into_any_element()));
        self.has_items = true;
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = impl IntoElement>) -> Self {
        for row in rows {
            self = self.row(row);
        }
        self
    }

    pub fn when_row<E: IntoElement>(self, condition: bool, f: impl FnOnce() -> E) -> Self {
        if condition { self.row(f()) } else { self }
    }

    pub fn when_some_row<T, E: IntoElement>(
        self,
        option: Option<T>,
        f: impl FnOnce(T) -> E,
    ) -> Self {
        if let Some(value) = option {
            self.row(f(value))
        } else {
            self
        }
    }

    /// Appends an element without adding a preceding divider (e.g. expanded body, hint, feedback).
    pub fn raw_child(mut self, el: impl IntoElement) -> Self {
        self.items.push((false, el.into_any_element()));
        self
    }

    pub fn when_raw<E: IntoElement>(self, condition: bool, f: impl FnOnce() -> E) -> Self {
        if condition {
            self.raw_child(f())
        } else {
            self
        }
    }

    pub fn when_some_raw<T, E: IntoElement>(
        self,
        option: Option<T>,
        f: impl FnOnce(T) -> E,
    ) -> Self {
        if let Some(value) = option {
            self.raw_child(f(value))
        } else {
            self
        }
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let mut card = super::settings_card(self.theme).flex().flex_col();
        for (divider, element) in self.items {
            if divider {
                card = card.child(div().border_t_1().border_color(rgb(p.border)));
            }
            card = card.child(element);
        }
        card
    }
}

impl IntoElement for SettingsCard {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Standard preference row: title + optional description on the left, value or controls on the right.
pub struct SettingsRow {
    id: Option<ElementId>,
    debug_selector: Option<SharedString>,
    title: SharedString,
    mono_title: Option<SharedString>,
    description: Option<SharedString>,
    truncate_description: bool,
    value: Option<SharedString>,
    trailing: Vec<AnyElement>,
    wrap: bool,
    theme: ThemePreset,
}

impl SettingsRow {
    pub fn new(title: impl Into<SharedString>, theme: ThemePreset) -> Self {
        Self {
            id: None,
            debug_selector: None,
            title: title.into(),
            mono_title: None,
            description: None,
            truncate_description: false,
            value: None,
            trailing: Vec::new(),
            wrap: false,
            theme,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn mono_title(mut self, family: impl Into<SharedString>) -> Self {
        self.mono_title = Some(family.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn truncate_description(mut self) -> Self {
        self.truncate_description = true;
        self
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn trailing(mut self, control: impl IntoElement) -> Self {
        self.trailing.push(control.into_any_element());
        self
    }

    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    pub fn render(self) -> AnyElement {
        let p = self.theme.palette();
        let mut title_el = div()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.text))
            .child(self.title);
        if let Some(family) = self.mono_title {
            title_el = title_el.font_family(family).text_size(px(12.));
        }

        let left = div()
            .flex_1()
            .when(self.wrap, |el| el.min_w(px(180.)))
            .when(!self.wrap, |el| el.min_w_0())
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(title_el)
            .when_some(self.description, |col, desc| {
                col.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .when(self.truncate_description, |el| el.truncate())
                        .child(desc),
                )
            });

        let has_right = self.value.is_some() || !self.trailing.is_empty();
        let right = has_right.then(|| {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .when_some(self.value, |row, val| {
                    row.child(
                        div()
                            .max_w(px(280.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child(val),
                    )
                })
                .children(self.trailing)
        });

        let mut base = div()
            .w_full()
            .py_3p5()
            .flex()
            .when(self.wrap, |el| el.flex_wrap())
            .items_center()
            .justify_between()
            .gap_4()
            .child(left)
            .when_some(right, |row, right| row.child(right));

        if let Some(selector) = self.debug_selector {
            base = base.debug_selector(move || selector.to_string());
        }

        if let Some(id) = self.id {
            base.id(id).into_any_element()
        } else {
            base.into_any_element()
        }
    }
}

impl IntoElement for SettingsRow {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Aligned key-value form row with a fixed 136px label column on the left and a control on the right.
pub struct SettingsFormRow {
    label: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
    align_end: bool,
    theme: ThemePreset,
}

impl SettingsFormRow {
    pub fn new(
        label: impl Into<SharedString>,
        control: impl IntoElement,
        theme: ThemePreset,
    ) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control: control.into_any_element(),
            align_end: false,
            theme,
        }
    }

    pub fn input(
        label: impl Into<SharedString>,
        entry: &Entity<TextEntry>,
        mono: bool,
        theme: ThemePreset,
    ) -> Self {
        let control = div()
            .w_full()
            .min_w_0()
            .when(mono, |el| el.font_family(crate::code_font::family()))
            .child(
                InputField::new("")
                    .control(entry.clone())
                    .theme(theme)
                    .render()
                    .w_full(),
            );
        Self::new(label, control, theme)
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn align_end(mut self) -> Self {
        self.align_end = true;
        self
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let label_col = div()
            .w(px(136.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .child(self.label),
            )
            .when_some(self.hint, |col, hint| {
                col.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(hint),
                )
            });

        let control_col = div()
            .flex_1()
            .min_w_0()
            .when(self.align_end, |el| {
                el.flex().items_center().justify_end()
            })
            .child(self.control);

        div()
            .w_full()
            .py_3p5()
            .flex()
            .items_center()
            .gap_4()
            .child(label_col)
            .child(control_col)
    }
}

impl IntoElement for SettingsFormRow {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Selectable 10px-rounded card used for profile strips, quick presets, and font choices.
pub struct SettingsChoiceCard {
    id: ElementId,
    debug_selector: Option<SharedString>,
    title: SharedString,
    subtitle: Option<SharedString>,
    mono_subtitle: Option<SharedString>,
    status_dot: Option<u32>,
    leading: Option<AnyElement>,
    badge: Option<(SharedString, BadgeTone)>,
    selected: bool,
    disabled: bool,
    inline_layout: bool,
    min_w: Option<f32>,
    max_w: Option<f32>,
    flex_1: bool,
    theme: ThemePreset,
    on_click: Option<ClickHandler>,
}

impl SettingsChoiceCard {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        theme: ThemePreset,
    ) -> Self {
        Self {
            id: id.into(),
            debug_selector: None,
            title: title.into(),
            subtitle: None,
            mono_subtitle: None,
            status_dot: None,
            leading: None,
            badge: None,
            selected: false,
            disabled: false,
            inline_layout: false,
            min_w: None,
            max_w: None,
            flex_1: false,
            theme,
            on_click: None,
        }
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn mono_subtitle(mut self, family: impl Into<SharedString>) -> Self {
        self.mono_subtitle = Some(family.into());
        self
    }

    pub fn status_dot(mut self, color: u32) -> Self {
        self.status_dot = Some(color);
        self
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn badge(mut self, label: impl Into<SharedString>, tone: BadgeTone) -> Self {
        self.badge = Some((label.into(), tone));
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn inline_layout(mut self) -> Self {
        self.inline_layout = true;
        self
    }

    pub fn min_w(mut self, width: f32) -> Self {
        self.min_w = Some(width);
        self
    }

    pub fn max_w(mut self, width: f32) -> Self {
        self.max_w = Some(width);
        self
    }

    pub fn flex_1(mut self) -> Self {
        self.flex_1 = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> AnyElement {
        let p = self.theme.palette();
        let dark = self.theme.is_dark();

        let mut card = div()
            .id(self.id)
            .when_some(self.min_w, |el, w| el.min_w(px(w)))
            .when_some(self.max_w, |el, w| el.max_w(px(w)))
            .when(self.flex_1, |el| el.flex_1())
            .when(self.inline_layout, |el| el.w_full().px_3().py_2p5())
            .when(!self.inline_layout, |el| el.px_3p5().py_2p5())
            .rounded(px(10.))
            .border_1()
            .border_color(if self.selected {
                rgb(p.accent).opacity(0.65)
            } else {
                rgb(p.border)
            })
            .when(self.selected, |el| el.bg(rgb(p.accent_tint)))
            .when(!self.selected, |el| {
                el.bg(if dark {
                    rgb(p.surface_subtle).opacity(0.28)
                } else {
                    rgb(p.panel)
                })
                .when(!self.disabled, |el| {
                    el.hover(|h| h.bg(rgb(p.surface_subtle)))
                })
            })
            .when(!self.disabled, |el| el.cursor_pointer())
            .when(self.disabled, |el| el.opacity(0.6));

        if let Some(selector) = self.debug_selector {
            card = card.debug_selector(move || selector.to_string());
        }

        let badge_el = self
            .badge
            .map(|(label, tone)| ToneBadge::new(label).tone(tone).theme(self.theme).render());

        if self.inline_layout {
            card = card
                .flex()
                .items_center()
                .gap_2p5()
                .when_some(self.leading, |row, leading| row.child(leading))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .truncate()
                                .child(self.title),
                        )
                        .when_some(self.subtitle, |col, sub| {
                            col.child(
                                div()
                                    .when_some(self.mono_subtitle, |el, fam| el.font_family(fam))
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(sub),
                            )
                        }),
                )
                .when_some(badge_el, |row, badge| row.child(badge));
        } else {
            let has_dot = self.status_dot.is_some();
            card = card
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .when_some(self.status_dot, |row, color| {
                            row.child(
                                div()
                                    .w(px(6.))
                                    .h(px(6.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(color)),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.title),
                        )
                        .when_some(badge_el, |row, badge| row.child(badge)),
                )
                .when_some(self.subtitle, |col, sub| {
                    col.child(
                        div()
                            .when(has_dot, |el| el.pl(px(14.)))
                            .when_some(self.mono_subtitle, |el, fam| el.font_family(fam))
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(sub),
                    )
                });
        }

        if let Some(handler) = self.on_click {
            let disabled = self.disabled;
            card = card.on_click(move |event, window, cx| {
                if !disabled {
                    handler(event, window, cx);
                }
            });
        }

        card.into_any_element()
    }
}

impl IntoElement for SettingsChoiceCard {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Inline hairline-aligned collapsible toggle row intended for use inside [`SettingsCard`].
pub struct SettingsDisclosureRow {
    id: ElementId,
    debug_selector: Option<SharedString>,
    title: SharedString,
    summary: Option<SharedString>,
    expanded: bool,
    theme: ThemePreset,
    on_toggle: Option<ClickHandler>,
}

impl SettingsDisclosureRow {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        expanded: bool,
        theme: ThemePreset,
    ) -> Self {
        Self {
            id: id.into(),
            debug_selector: None,
            title: title.into(),
            summary: None,
            expanded,
            theme,
            on_toggle: None,
        }
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn summary(mut self, summary: impl Into<SharedString>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> AnyElement {
        let p = self.theme.palette();
        let mut row = div()
            .id(self.id)
            .w_full()
            .py_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::disclosure(11.5, self.expanded))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title),
                    ),
            )
            .when_some(self.summary, |el, summary| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .truncate()
                        .child(summary),
                )
            });

        if let Some(selector) = self.debug_selector {
            row = row.debug_selector(move || selector.to_string());
        }
        if let Some(handler) = self.on_toggle {
            row = row.on_click(move |event, window, cx| handler(event, window, cx));
        }
        row.into_any_element()
    }
}

impl IntoElement for SettingsDisclosureRow {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Unified 10px-rounded inline status / notice bar for Settings pages.
pub struct SettingsNotice {
    message: SharedString,
    tone: BannerTone,
    theme: ThemePreset,
}

impl SettingsNotice {
    pub fn new(message: impl Into<SharedString>, theme: ThemePreset) -> Self {
        Self {
            message: message.into(),
            tone: BannerTone::Neutral,
            theme,
        }
    }

    pub fn tone(mut self, tone: BannerTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let t = self.theme.tokens();
        let (bg, border, fg) = match self.tone {
            BannerTone::Neutral => (p.surface_subtle, p.border, p.text),
            BannerTone::Accent => (t.accent_tint, t.border_subtle, t.text),
            BannerTone::Success => (t.success_tint, t.border_subtle, t.text),
            BannerTone::Warning => (t.warning_tint, t.border_subtle, t.text),
            BannerTone::Danger => (t.danger_tint, t.border_subtle, t.danger),
        };
        div()
            .w_full()
            .px_4()
            .py_2p5()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .text_size(px(12.))
            .text_color(rgb(fg))
            .child(self.message)
    }
}

impl IntoElement for SettingsNotice {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

struct FooterDisclosure {
    id: ElementId,
    debug_selector: Option<SharedString>,
    label: SharedString,
    expanded: bool,
    on_toggle: ClickHandler,
}

/// Quiet top-bordered footer supporting an optional disclosure toggle, note, trailing action,
/// and expanded content block underneath.
pub struct SettingsFooter {
    theme: ThemePreset,
    disclosure: Option<FooterDisclosure>,
    note: Option<SharedString>,
    trailing: Option<AnyElement>,
    expanded_content: Option<AnyElement>,
}

impl SettingsFooter {
    pub fn new(theme: ThemePreset) -> Self {
        Self {
            theme,
            disclosure: None,
            note: None,
            trailing: None,
            expanded_content: None,
        }
    }

    pub fn disclosure(
        mut self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        expanded: bool,
        on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.disclosure = Some(FooterDisclosure {
            id: id.into(),
            debug_selector: None,
            label: label.into(),
            expanded,
            on_toggle: Rc::new(on_toggle),
        });
        self
    }

    pub fn disclosure_debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let Some(d) = &mut self.disclosure {
            d.debug_selector = Some(selector.into());
        }
        self
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    pub fn expanded_content(mut self, content: impl IntoElement) -> Self {
        self.expanded_content = Some(content.into_any_element());
        self
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        let disclosure_el = self.disclosure.map(|d| {
            let mut el = div()
                .id(d.id)
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1p5()
                .hover(|s| s.text_color(rgb(p.text)))
                .child(Icon::disclosure(11., d.expanded))
                .child(d.label)
                .on_click(move |event, window, cx| (d.on_toggle)(event, window, cx));
            if let Some(selector) = d.debug_selector {
                el = el.debug_selector(move || selector.to_string());
            }
            el
        });

        div()
            .w_full()
            .pt_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .when_some(disclosure_el, |row, el| row.child(el))
                            .when_some(self.note, |row, note| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(note),
                                )
                            }),
                    )
                    .when_some(self.trailing, |row, trailing| row.child(trailing)),
            )
            .when_some(self.expanded_content, |col, content| col.child(content))
    }
}

impl IntoElement for SettingsFooter {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Clean bordered empty-state card used in Settings pages when no items are configured/selected.
pub struct SettingsEmptyCard {
    title: SharedString,
    description: Option<SharedString>,
    trailing: Option<AnyElement>,
    theme: ThemePreset,
}

impl SettingsEmptyCard {
    pub fn new(title: impl Into<SharedString>, theme: ThemePreset) -> Self {
        Self {
            title: title.into(),
            description: None,
            trailing: None,
            theme,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    pub fn render(self) -> Div {
        let p = self.theme.palette();
        div()
            .w_full()
            .px_4()
            .py_3p5()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title),
                    )
                    .when_some(self.description, |col, desc| {
                        col.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child(desc),
                        )
                    }),
            )
            .when_some(self.trailing, |row, trailing| row.child(trailing))
    }
}

impl IntoElement for SettingsEmptyCard {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, size};

    struct KitHarness {
        selected_card: bool,
        disclosure_open: bool,
        footer_open: bool,
        clicks: usize,
    }

    impl Render for KitHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = ThemePreset::default();
            SettingsPage::new(
                SettingsPageHeader::new("演示设置", theme).subtitle("组件套件回归测试"),
            )
            .debug_selector("settings-kit-page")
            .child(
                SettingsSection::new("基础", theme)
                    .count(2)
                    .caption("自动分割")
                    .child(
                        SettingsCard::new(theme)
                            .row(
                                SettingsRow::new("状态", theme)
                                    .description("第一行描述")
                                    .value("正常"),
                            )
                            .row(
                                SettingsDisclosureRow::new(
                                    "kit-disclosure",
                                    "高级选项",
                                    self.disclosure_open,
                                    theme,
                                )
                                .debug_selector("kit-disclosure")
                                .summary("展开查看")
                                .on_toggle(cx.listener(|this, _, _, cx| {
                                    this.disclosure_open = !this.disclosure_open;
                                    cx.notify();
                                })),
                            )
                            .when_raw(self.disclosure_open, || {
                                div()
                                    .pb_3()
                                    .debug_selector(|| "kit-disclosure-body".into())
                                    .child("已展开内容")
                            }),
                    ),
            )
            .child(
                SettingsChoiceCard::new("kit-choice", "选项 A", theme)
                    .debug_selector("kit-choice")
                    .subtitle("点击选择")
                    .selected(self.selected_card)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected_card = !this.selected_card;
                        this.clicks += 1;
                        cx.notify();
                    })),
            )
            .child(
                SettingsFooter::new(theme)
                    .disclosure(
                        "kit-footer-toggle",
                        "文件位置",
                        self.footer_open,
                        cx.listener(|this, _, _, cx| {
                            this.footer_open = !this.footer_open;
                            cx.notify();
                        }),
                    )
                    .disclosure_debug_selector("kit-footer-toggle")
                    .note("仅保存在本机")
                    .expanded_content(
                        div().when(self.footer_open, |el| {
                            el.debug_selector(|| "kit-footer-body".into())
                                .child("/tmp/demo.json")
                        }),
                    ),
            )
        }
    }

    #[gpui::test]
    fn settings_ui_kit_renders_and_toggles_interactions(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, _| KitHarness {
            selected_card: false,
            disclosure_open: false,
            footer_open: false,
            clicks: 0,
        });
        window.simulate_resize(size(px(1200.), px(900.)));
        window.run_until_parked();

        assert!(window.debug_bounds("settings-kit-page").is_some());
        assert!(window.debug_bounds("kit-disclosure-body").is_none());
        assert!(window.debug_bounds("kit-footer-body").is_none());

        let choice = window.debug_bounds("kit-choice").unwrap();
        window.simulate_click(choice.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let disc = window.debug_bounds("kit-disclosure").unwrap();
        window.simulate_click(disc.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let footer = window.debug_bounds("kit-footer-toggle").unwrap();
        window.simulate_click(footer.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |h, _| {
            assert!(h.selected_card);
            assert_eq!(h.clicks, 1);
            assert!(h.disclosure_open);
            assert!(h.footer_open);
        });
        assert!(window.debug_bounds("kit-disclosure-body").is_some());
        assert!(window.debug_bounds("kit-footer-body").is_some());
    }
}
