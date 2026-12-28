use super::Icon;
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
    rgb,
};

type ToggleHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Lightweight stateless disclosure section for settings, forms, and inspector
/// panels.
///
/// Renders a clickable header with a rotating disclosure chevron, optional
/// right-aligned summary text, and child content when `expanded` is `true`.
/// For animated AI-chat streaming panels, see [`super::CollapsePanel`].
#[derive(IntoElement)]
pub struct CollapsibleSection {
    id: ElementId,
    debug_selector: Option<SharedString>,
    title: SharedString,
    summary: Option<SharedString>,
    expanded: bool,
    bordered: bool,
    theme: Option<ThemePreset>,
    icon_size: f32,
    on_toggle: Option<ToggleHandler>,
    children: Vec<AnyElement>,
}

impl CollapsibleSection {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        expanded: bool,
    ) -> Self {
        Self {
            id: id.into(),
            debug_selector: None,
            title: title.into(),
            summary: None,
            expanded,
            bordered: false,
            theme: None,
            icon_size: 11.,
            on_toggle: None,
            children: Vec::new(),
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

    /// Render the trigger header as a bordered card row instead of a minimal
    /// inline disclosure trigger.
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }

}

impl RenderOnce for CollapsibleSection {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = crate::theme::resolve_theme(self.theme, cx).palette();

        let mut header = div().id(self.id).cursor_pointer().flex().items_center();
        if let Some(selector) = self.debug_selector {
            header = header.debug_selector(move || selector.to_string());
        }

        if self.bordered {
            header = header
                .px_3()
                .py_2()
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .hover(move |s| s.bg(rgb(p.surface_subtle)))
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(Icon::disclosure(self.icon_size, self.expanded))
                        .child(self.title),
                );
        } else {
            header = header
                .justify_between()
                .gap_2()
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .hover(move |s| s.text_color(rgb(p.text)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::disclosure(self.icon_size, self.expanded))
                        .child(self.title),
                );
        }

        if let Some(summary) = self.summary {
            header = header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(summary),
            );
        }

        if let Some(on_toggle) = self.on_toggle {
            header = header.on_click(move |event, window, cx| on_toggle(event, window, cx));
        }

        let mut container = div().flex().flex_col().gap_3().child(header);
        if self.expanded && !self.children.is_empty() {
            container = container.children(self.children);
        }
        container
    }
}

impl ParentElement for CollapsibleSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
