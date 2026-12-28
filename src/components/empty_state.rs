use super::Icon;
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    div, px, rgb,
};

/// Centered empty / placeholder / status panel with optional icon, title,
/// muted description, card chrome, and action buttons.
pub struct EmptyState {
    icon: Option<Icon>,
    icon_size: f32,
    icon_color: Option<u32>,
    title: SharedString,
    description: Option<SharedString>,
    theme: ThemePreset,
    card: bool,
    bg: Option<u32>,
    debug_selector: Option<SharedString>,
    max_width: f32,
    actions: Vec<AnyElement>,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            icon: None,
            icon_size: 24.,
            icon_color: None,
            title: title.into(),
            description: None,
            theme: ThemePreset::default(),
            card: false,
            bg: None,
            debug_selector: None,
            max_width: 380.,
            actions: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn icon_color(mut self, color: u32) -> Self {
        self.icon_color = Some(color);
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    /// Wrap the centered content in a bordered surface card.
    pub fn card(mut self, card: bool) -> Self {
        self.card = card;
        self
    }

    pub fn bg(mut self, color: u32) -> Self {
        self.bg = Some(color);
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width.max(160.);
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn render_div(self) -> gpui::Div {
        let p = self.theme.palette();
        let icon_color = self.icon_color.unwrap_or(p.accent);
        let icon_size = self.icon_size;
        let has_actions = !self.actions.is_empty();

        let inner = div()
            .max_w(px(self.max_width))
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .when(self.card, |el| {
                el.p_5()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
            })
            .when_some(self.icon, |el, icon| {
                el.child(icon.render(icon_size).text_color(rgb(icon_color)))
            })
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.title),
            )
            .when_some(self.description, |el, desc| {
                el.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(desc),
                )
            })
            .when(has_actions, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pt_1()
                        .children(self.actions),
                )
            });

        let mut root = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .when_some(self.bg, |el, color| el.bg(rgb(color)))
            .child(inner);
        if let Some(selector) = self.debug_selector {
            root = root.debug_selector(move || selector.to_string());
        }
        root
    }

    pub fn render(self) -> AnyElement {
        self.render_div().into_any_element()
    }
}
