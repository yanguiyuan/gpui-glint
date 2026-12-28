use crate::theme::ThemePreset;
use gpui::{
    App, ClickEvent, ColorExt as _, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

/// Visual tone for [`NoticeToast`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeTone {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

type DismissHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Zero-jitter floating overlay notice positioned at the bottom-right corner of
/// a `.relative()` container.
///
/// Unlike an in-flow top banner, mounting or dismissing `NoticeToast` never
/// shifts surrounding layout. For multi-message stacked notifications with
/// built-in timers, see [`super::ToastHost`].
#[derive(IntoElement)]
pub struct NoticeToast {
    id: ElementId,
    message: SharedString,
    tone: NoticeTone,
    theme: Option<ThemePreset>,
    max_width: Pixels,
    on_dismiss: Option<DismissHandler>,
}

impl NoticeToast {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            tone: NoticeTone::Info,
            theme: None,
            max_width: px(460.),
            on_dismiss: None,
        }
    }

    pub fn tone(mut self, tone: NoticeTone) -> Self {
        self.tone = tone;
        self
    }

    /// Convenience helper for toggling between [`NoticeTone::Error`] and
    /// [`NoticeTone::Info`].
    pub fn error(mut self, is_error: bool) -> Self {
        self.tone = if is_error {
            NoticeTone::Error
        } else {
            NoticeTone::Info
        };
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn max_width(mut self, max_width: Pixels) -> Self {
        self.max_width = max_width;
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }

}

impl RenderOnce for NoticeToast {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let tokens = theme.tokens();
        let accent = match self.tone {
            NoticeTone::Info => p.accent,
            NoticeTone::Success => tokens.success,
            NoticeTone::Warning => tokens.warning,
            NoticeTone::Error => tokens.danger,
        };

        let mut card = div()
            .absolute()
            .bottom_4()
            .right_6()
            .max_w(self.max_width)
            .px_3p5()
            .py_2p5()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(accent).opacity(0.45))
            .bg(rgb(p.panel))
            .shadow_lg()
            .occlude()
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
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(accent)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(self.message),
                    ),
            );

        if let Some(on_dismiss) = self.on_dismiss {
            card = card.child(
                div()
                    .id(self.id)
                    .flex_shrink_0()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .hover(move |s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .child("×")
                    .on_click(move |event, window, cx| on_dismiss(event, window, cx)),
            );
        }

        card
    }
}
