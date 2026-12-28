use super::Icon;
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use std::rc::Rc;

/// Semantic tone for an inline notice / feedback banner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BannerTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

type DismissHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Compact horizontal inline banner for status notices, warnings, or dismissible feedback.
pub struct InlineBanner {
    message: SharedString,
    tone: BannerTone,
    icon: Option<Icon>,
    theme: ThemePreset,
    trailing: Vec<AnyElement>,
    dismiss_id: Option<ElementId>,
    on_dismiss: Option<DismissHandler>,
}

impl InlineBanner {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            tone: BannerTone::Neutral,
            icon: None,
            theme: ThemePreset::default(),
            trailing: Vec::new(),
            dismiss_id: None,
            on_dismiss: None,
        }
    }

    pub fn tone(mut self, tone: BannerTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing.push(element.into_any_element());
        self
    }

    pub fn on_dismiss(
        mut self,
        id: impl Into<ElementId>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.dismiss_id = Some(id.into());
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> gpui::Div {
        let p = self.theme.palette();
        let t = self.theme.tokens();
        let (bg, border, fg, icon_fg) = match self.tone {
            BannerTone::Neutral => (p.surface_subtle, p.border, p.text_muted, p.text_muted),
            BannerTone::Accent => (t.accent_tint, t.border_subtle, t.text, t.accent),
            BannerTone::Success => (t.success_tint, t.border_subtle, t.text, t.success),
            BannerTone::Warning => (t.warning_tint, t.border_subtle, t.text, t.warning),
            BannerTone::Danger => (t.danger_tint, t.border_subtle, t.danger, t.danger),
        };

        let mut bar = div()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(self.icon, |row, icon| {
                        row.child(icon.render(14.).text_color(rgb(icon_fg)).flex_shrink_0())
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(fg))
                            .child(self.message),
                    ),
            );

        let has_trailing = !self.trailing.is_empty() || self.on_dismiss.is_some();
        if has_trailing {
            let mut right = div().flex_shrink_0().flex().items_center().gap_1p5();
            right = right.children(self.trailing);
            if let (Some(id), Some(on_dismiss)) = (self.dismiss_id, self.on_dismiss) {
                right = right.child(
                    div()
                        .id(id)
                        .w(px(20.))
                        .h(px(20.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(rgb(p.text_muted))
                        .hover(move |s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .child(Icon::Close.render(12.))
                        .on_click(move |_, window, cx| on_dismiss(window, cx)),
                );
            }
            bar = bar.child(right);
        }
        bar
    }
}

impl IntoElement for InlineBanner {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}
