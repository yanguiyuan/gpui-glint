use super::{Button, ButtonKind, ButtonSize, Icon};
use crate::theme::ThemePreset;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Two-step inline destructive confirmation control.
///
/// Supports two presentations:
/// - Default button mode (e.g. footer "删除代理" → "确认删除" + optional "取消").
/// - Compact row mode (`.compact()`), rendering an icon trigger when idle and
///   inline "确认删除" / "取消" chips when confirming, with isolated element IDs.
pub struct InlineConfirm {
    id_prefix: SharedString,
    confirming: bool,
    idle_label: SharedString,
    confirm_label: SharedString,
    cancel_label: SharedString,
    theme: ThemePreset,
    compact: bool,
    icon: Icon,
    on_request: Option<ClickHandler>,
    on_confirm: Option<ClickHandler>,
    on_cancel: Option<ClickHandler>,
}

impl InlineConfirm {
    pub fn new(id_prefix: impl Into<SharedString>, confirming: bool) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            confirming,
            idle_label: "删除".into(),
            confirm_label: "确认删除".into(),
            cancel_label: "取消".into(),
            theme: ThemePreset::default(),
            compact: false,
            icon: Icon::Trash,
            on_request: None,
            on_confirm: None,
            on_cancel: None,
        }
    }

    pub fn idle_label(mut self, label: impl Into<SharedString>) -> Self {
        self.idle_label = label.into();
        self
    }

    pub fn confirm_label(mut self, label: impl Into<SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    /// Render a compact icon trigger when idle and compact inline chips when
    /// confirming (suitable for dense list rows and menus).
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    pub fn on_request(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_request = Some(Box::new(handler));
        self
    }

    pub fn on_confirm(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_confirm = Some(Box::new(handler));
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(Box::new(handler));
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let p = theme.palette();
        let danger = theme.tokens().danger;
        let dark = theme.is_dark();
        let icon_hover_bg = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0000000a)
        };
        let danger_bg = if dark {
            rgba(0xef444428)
        } else {
            rgba(0xdc262614)
        };
        let danger_hover_bg = if dark {
            rgba(0xef44443d)
        } else {
            rgba(0xdc262624)
        };

        if self.compact {
            if self.confirming {
                let confirm_id = ElementId::from(SharedString::from(format!(
                    "{}-confirm",
                    self.id_prefix
                )));
                let cancel_id = ElementId::from(SharedString::from(format!(
                    "{}-cancel",
                    self.id_prefix
                )));
                let mut confirm_btn = div()
                    .id(confirm_id)
                    .h(px(22.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .bg(danger_bg)
                    .text_color(rgb(danger))
                    .text_size(px(11.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(danger_hover_bg))
                    .child(self.confirm_label);
                if let Some(on_confirm) = self.on_confirm {
                    confirm_btn = confirm_btn
                        .on_click(move |event, window, cx| on_confirm(event, window, cx));
                }

                let mut row = div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .child(confirm_btn);

                if let Some(on_cancel) = self.on_cancel {
                    row = row.child(
                        div()
                            .id(cancel_id)
                            .h(px(22.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .text_color(rgb(p.text_muted))
                            .text_size(px(11.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(icon_hover_bg).text_color(rgb(p.text)))
                            .child(self.cancel_label)
                            .on_click(move |event, window, cx| on_cancel(event, window, cx)),
                    );
                }

                return row;
            }

            let trigger_selector = self.id_prefix.clone();
            let trigger_id = ElementId::from(SharedString::from(format!(
                "{}-trigger",
                self.id_prefix
            )));
            let mut trigger = div()
                .id(trigger_id)
                .debug_selector(move || trigger_selector.to_string())
                .size(px(24.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.text_muted))
                .cursor_pointer()
                .hover(move |s| s.bg(icon_hover_bg).text_color(rgb(danger)))
                .child(self.icon.render(14.));
            if let Some(on_request) = self.on_request {
                trigger =
                    trigger.on_click(move |event, window, cx| on_request(event, window, cx));
            }
            return div().flex().items_center().child(trigger);
        }

        let mut row = div().flex().items_center().gap_2();
        let primary = Button::new(if self.confirming {
            self.confirm_label
        } else {
            self.idle_label
        })
        .kind(ButtonKind::DangerTinted)
        .size(ButtonSize::Small)
        .theme(theme)
        .render();

        let primary = if self.confirming {
            if let Some(on_confirm) = self.on_confirm {
                primary.on_click(move |event, window, cx| on_confirm(event, window, cx))
            } else {
                primary
            }
        } else if let Some(on_request) = self.on_request {
            primary.on_click(move |event, window, cx| on_request(event, window, cx))
        } else {
            primary
        };
        row = row.child(primary);

        if self.confirming
            && let Some(on_cancel) = self.on_cancel
        {
            row = row.child(
                Button::new(self.cancel_label)
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .theme(theme)
                    .render()
                    .on_click(move |event, window, cx| on_cancel(event, window, cx)),
            );
        }

        row
    }
}

impl IntoElement for InlineConfirm {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}
