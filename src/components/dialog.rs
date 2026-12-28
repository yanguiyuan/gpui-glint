use crate::theme::ThemePreset;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, FocusHandle, Window, div, prelude::*,
    px, rgb,
};
use std::rc::Rc;

pub struct DialogDismiss;

type CloseHandler = Rc<dyn Fn(&DialogDismiss, &mut Window, &mut App)>;

/// Controlled modal frame. Render only while open, inside a full-window relative root.
/// The host owns form state and initial/return focus; dismissal never submits the form.
pub struct Dialog {
    id: ElementId,
    content: AnyElement,
    width: f32,
    theme: ThemePreset,
    dismissible: bool,
    closing: bool,
    priority: usize,
    on_close: Option<CloseHandler>,
    focus_handles: Vec<FocusHandle>,
}
impl Dialog {
    pub fn new(id: impl Into<ElementId>, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            content: content.into_any_element(),
            width: 420.,
            theme: ThemePreset::default(),
            dismissible: true,
            closing: false,
            priority: 110,
            on_close: None,
            focus_handles: vec![],
        }
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(120.);
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }
    /// Disable Escape and scrim dismissal while a form submission is pending.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }
    /// Play the exit fade (about 140ms). The host keeps rendering the dialog
    /// with `closing(true)` for that long, then stops rendering it. While closing,
    /// the dialog ignores input and never calls `on_close` again.
    pub fn closing(mut self, closing: bool) -> Self {
        self.closing = closing;
        self
    }
    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }
    pub fn on_close(
        mut self,
        handler: impl Fn(&DialogDismiss, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
    /// Ordered form controls for modal Tab/Shift-Tab navigation.
    pub fn focus_handles(mut self, handles: impl IntoIterator<Item = FocusHandle>) -> Self {
        self.focus_handles = handles.into_iter().collect();
        self
    }
    pub fn render(self) -> AnyElement {
        let p = self.theme.palette();
        let close = self.on_close.clone();
        let keyboard = self.on_close;
        let closing = self.closing;
        let dismissible = self.dismissible && !closing;
        let focus_handles = self.focus_handles;
        let enter_id = ElementId::from((self.id.clone(), "enter"));
        let panel = super::ThemeSurfaceExt::glass_overlay(
            div()
                .id(self.id)
                .relative()
                .w(px(self.width))
                .max_w_full()
                .max_h_full()
                .overflow_x_hidden()
                .overflow_y_scroll()
                .p_5(),
            self.theme,
            super::OverlaySurface::Dialog,
            false,
        )
        .text_color(rgb(p.text))
            .shadow_lg()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" && !focus_handles.is_empty() {
                    let current = focus_handles
                        .iter()
                        .position(|handle| handle.is_focused(window));
                    let next = match current {
                        Some(current) if event.keystroke.modifiers.shift => {
                            (current + focus_handles.len() - 1) % focus_handles.len()
                        }
                        Some(current) => (current + 1) % focus_handles.len(),
                        None if event.keystroke.modifiers.shift => focus_handles.len() - 1,
                        None => 0,
                    };
                    window.focus(&focus_handles[next], cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.prevent_default();
                    if dismissible {
                        if let Some(close) = &keyboard {
                            close(&DialogDismiss, window, cx);
                        }
                    }
                }
            })
            .child(div().w_full().min_w_0().child(self.content));
        gpui::deferred(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .bg(gpui::rgba(0x0c121c48))
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p_5()
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if dismissible {
                        if let Some(close) = &close {
                            close(&DialogDismiss, window, cx);
                        }
                    }
                })
                .child(panel)
                .with_animation(
                    if closing {
                        ElementId::from((enter_id, "out"))
                    } else {
                        enter_id
                    },
                    Animation::new(std::time::Duration::from_millis(if closing {
                        140
                    } else {
                        180
                    }))
                    .with_easing(gpui::ease_out_quint()),
                    move |overlay, t| overlay.opacity(if closing { 1. - t } else { t }),
                ),
        )
        .with_priority(self.priority)
        .into_any_element()
    }
}

type ConfirmActionHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Standardized confirmation dialog built on [`Dialog`]: title, optional detail block,
/// muted description, and right-aligned Cancel / Confirm action buttons.
pub struct ConfirmDialog {
    id: ElementId,
    title: gpui::SharedString,
    description: Option<gpui::SharedString>,
    detail: Option<AnyElement>,
    confirm_label: gpui::SharedString,
    cancel_label: gpui::SharedString,
    confirm_kind: super::ButtonKind,
    cancel_kind: super::ButtonKind,
    button_size: super::ButtonSize,
    confirm_debug_selector: gpui::SharedString,
    cancel_debug_selector: gpui::SharedString,
    focus_handles: Option<[FocusHandle; 2]>,
    width: f32,
    theme: ThemePreset,
    dismissible: bool,
    priority: usize,
    on_confirm: Option<ConfirmActionHandler>,
    on_cancel: Option<ConfirmActionHandler>,
}

impl ConfirmDialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<gpui::SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            detail: None,
            confirm_label: "确认".into(),
            cancel_label: "取消".into(),
            confirm_kind: super::ButtonKind::Primary,
            cancel_kind: super::ButtonKind::Plain,
            button_size: super::ButtonSize::Regular,
            confirm_debug_selector: "confirm-dialog-confirm".into(),
            cancel_debug_selector: "confirm-dialog-cancel".into(),
            focus_handles: None,
            width: 420.,
            theme: ThemePreset::default(),
            dismissible: true,
            priority: 110,
            on_confirm: None,
            on_cancel: None,
        }
    }

    pub fn description(mut self, description: impl Into<gpui::SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }

    pub fn confirm_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.confirm_kind = if danger {
            super::ButtonKind::Danger
        } else {
            super::ButtonKind::Primary
        };
        self
    }

    pub fn confirm_kind(mut self, kind: super::ButtonKind) -> Self {
        self.confirm_kind = kind;
        self
    }

    pub fn cancel_kind(mut self, kind: super::ButtonKind) -> Self {
        self.cancel_kind = kind;
        self
    }

    pub fn focus_handles(mut self, cancel: FocusHandle, confirm: FocusHandle) -> Self {
        self.focus_handles = Some([cancel, confirm]);
        self
    }

    pub fn button_size(mut self, size: super::ButtonSize) -> Self {
        self.button_size = size;
        self
    }

    pub fn confirm_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.confirm_debug_selector = selector.into();
        self
    }

    pub fn cancel_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.cancel_debug_selector = selector.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> AnyElement {
        let tokens = self.theme.tokens();
        let on_cancel_btn = self.on_cancel.clone();
        let on_cancel_enter = self.on_cancel.clone();
        let on_cancel_close = self.on_cancel;
        let on_confirm_btn = self.on_confirm.clone();
        let on_confirm_enter = self.on_confirm;

        let cancel_sel = self.cancel_debug_selector;
        let confirm_sel = self.confirm_debug_selector;
        let mut cancel_btn = super::Button::new(self.cancel_label)
            .kind(self.cancel_kind)
            .size(self.button_size)
            .theme(self.theme)
            .render()
            .debug_selector(move || cancel_sel.to_string());
        if let Some(handler) = on_cancel_btn {
            cancel_btn = cancel_btn.on_click(move |_, window, cx| handler(window, cx));
        }

        let mut confirm_btn = super::Button::new(self.confirm_label)
            .kind(self.confirm_kind)
            .size(self.button_size)
            .theme(self.theme)
            .render()
            .debug_selector(move || confirm_sel.to_string());
        if let Some(handler) = on_confirm_btn {
            confirm_btn = confirm_btn.on_click(move |_, window, cx| handler(window, cx));
        }

        if let Some([cancel_focus, confirm_focus]) = &self.focus_handles {
            cancel_btn = cancel_btn.track_focus(cancel_focus);
            if let Some(handler) = on_cancel_enter {
                cancel_btn =
                    cancel_btn.on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" {
                            handler(window, cx);
                            cx.stop_propagation();
                        }
                    });
            }
            confirm_btn = confirm_btn.track_focus(confirm_focus);
            if let Some(handler) = on_confirm_enter {
                confirm_btn =
                    confirm_btn.on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" {
                            handler(window, cx);
                            cx.stop_propagation();
                        }
                    });
            }
        }

        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(12.5))
            .text_color(rgb(tokens.text_muted))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child(self.title),
            )
            .children(self.detail)
            .when_some(self.description, |col, desc| col.child(desc))
            .child(
                div()
                    .pt_1()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel_btn)
                    .child(confirm_btn),
            );

        let mut dialog = Dialog::new(self.id, body)
            .width(self.width)
            .theme(self.theme)
            .dismissible(self.dismissible)
            .priority(self.priority);
        if let Some(handles) = self.focus_handles {
            dialog = dialog.focus_handles(handles);
        }
        if let Some(handler) = on_cancel_close {
            dialog = dialog.on_close(move |_, window, cx| handler(window, cx));
        }
        dialog.render()
    }
}

/// Standardized form modal built on [`Dialog`]: title, optional subtitle, form field children,
/// optional inline error banner, and right-aligned Cancel / Submit action buttons.
pub struct FormDialog {
    id: ElementId,
    title: gpui::SharedString,
    subtitle: Option<gpui::SharedString>,
    content_debug_selector: Option<gpui::SharedString>,
    children: Vec<AnyElement>,
    error: Option<gpui::SharedString>,
    submit_label: gpui::SharedString,
    cancel_label: gpui::SharedString,
    submit_kind: super::ButtonKind,
    cancel_kind: super::ButtonKind,
    submit_disabled: bool,
    cancel_disabled: bool,
    button_size: super::ButtonSize,
    submit_debug_selector: Option<gpui::SharedString>,
    cancel_debug_selector: Option<gpui::SharedString>,
    footer_leading: Option<AnyElement>,
    footer_divider: bool,
    width: f32,
    theme: ThemePreset,
    dismissible: bool,
    priority: usize,
    focus_handles: Vec<FocusHandle>,
    on_submit: Option<ConfirmActionHandler>,
    on_cancel: Option<ConfirmActionHandler>,
}

impl FormDialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<gpui::SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            content_debug_selector: None,
            children: Vec::new(),
            error: None,
            submit_label: "保存".into(),
            cancel_label: "取消".into(),
            submit_kind: super::ButtonKind::Primary,
            cancel_kind: super::ButtonKind::Plain,
            submit_disabled: false,
            cancel_disabled: false,
            button_size: super::ButtonSize::Regular,
            submit_debug_selector: None,
            cancel_debug_selector: None,
            footer_leading: None,
            footer_divider: false,
            width: 480.,
            theme: ThemePreset::default(),
            dismissible: true,
            priority: 110,
            focus_handles: Vec::new(),
            on_submit: None,
            on_cancel: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<gpui::SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn content_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.content_debug_selector = Some(selector.into());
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

    pub fn error(mut self, error: Option<impl Into<gpui::SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn submit_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.submit_label = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    pub fn submit_kind(mut self, kind: super::ButtonKind) -> Self {
        self.submit_kind = kind;
        self
    }

    pub fn cancel_kind(mut self, kind: super::ButtonKind) -> Self {
        self.cancel_kind = kind;
        self
    }

    pub fn footer_leading(mut self, leading: impl IntoElement) -> Self {
        self.footer_leading = Some(leading.into_any_element());
        self
    }

    pub fn submit_disabled(mut self, disabled: bool) -> Self {
        self.submit_disabled = disabled;
        self
    }

    pub fn cancel_disabled(mut self, disabled: bool) -> Self {
        self.cancel_disabled = disabled;
        self
    }

    pub fn button_size(mut self, size: super::ButtonSize) -> Self {
        self.button_size = size;
        self
    }

    pub fn submit_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.submit_debug_selector = Some(selector.into());
        self
    }

    pub fn cancel_debug_selector(mut self, selector: impl Into<gpui::SharedString>) -> Self {
        self.cancel_debug_selector = Some(selector.into());
        self
    }

    pub fn footer_divider(mut self, divider: bool) -> Self {
        self.footer_divider = divider;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    pub fn focus_handles(mut self, handles: impl IntoIterator<Item = FocusHandle>) -> Self {
        self.focus_handles = handles.into_iter().collect();
        self
    }

    pub fn on_submit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn render(self) -> AnyElement {
        let tokens = self.theme.tokens();
        let on_cancel_btn = self.on_cancel.clone();
        let on_cancel_close = self.on_cancel;
        let on_submit_btn = self.on_submit;

        let mut cancel_btn = super::Button::new(self.cancel_label)
            .kind(self.cancel_kind)
            .size(self.button_size)
            .when(self.cancel_disabled, |b| b.disabled())
            .theme(self.theme)
            .render();
        if let Some(sel) = self.cancel_debug_selector {
            cancel_btn = cancel_btn.debug_selector(move || sel.to_string());
        }
        if let Some(handler) = on_cancel_btn
            && !self.cancel_disabled
        {
            cancel_btn = cancel_btn.on_click(move |_, window, cx| handler(window, cx));
        }

        let mut submit_btn = super::Button::new(self.submit_label)
            .kind(self.submit_kind)
            .size(self.button_size)
            .when(self.submit_disabled, |b| b.disabled())
            .theme(self.theme)
            .render();
        if let Some(sel) = self.submit_debug_selector {
            submit_btn = submit_btn.debug_selector(move || sel.to_string());
        }
        if let Some(handler) = on_submit_btn
            && !self.submit_disabled
        {
            submit_btn = submit_btn.on_click(move |_, window, cx| handler(window, cx));
        }

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child(self.title),
            )
            .when_some(self.subtitle, |col, sub| {
                col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(tokens.text_muted))
                        .child(sub),
                )
            })
            .children(self.children)
            .when_some(self.error, |col, err| {
                col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(tokens.danger))
                        .child(err),
                )
            })
            .child({
                let actions = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cancel_btn)
                    .child(submit_btn);
                let footer = div()
                    .pt_2()
                    .when(self.footer_divider, |row| {
                        row.pt_3().border_t_1().border_color(rgb(tokens.border))
                    })
                    .flex()
                    .items_center();
                if let Some(leading) = self.footer_leading {
                    footer.justify_between().child(leading).child(actions)
                } else {
                    footer.justify_end().child(actions)
                }
            });

        if let Some(sel) = self.content_debug_selector {
            body = body.debug_selector(move || sel.to_string());
        }

        let mut dialog = Dialog::new(self.id, body)
            .width(self.width)
            .theme(self.theme)
            .dismissible(self.dismissible)
            .priority(self.priority);
        if !self.focus_handles.is_empty() {
            dialog = dialog.focus_handles(self.focus_handles);
        }
        if let Some(handler) = on_cancel_close {
            dialog = dialog.on_close(move |_, window, cx| handler(window, cx));
        }
        dialog.render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, FocusHandle, Render, point};

    struct DialogView {
        open: bool,
        dismissible: bool,
        focus: [FocusHandle; 2],
        background_clicks: usize,
        background_scrolls: usize,
    }
    impl Render for DialogView {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("dialog-test-root")
                .relative()
                .size_full()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, _| this.background_clicks += 1),
                )
                .on_scroll_wheel(cx.listener(|this, _, _, _| this.background_scrolls += 1))
                .when(self.open, |root| {
                    root.child(
                        Dialog::new(
                            "test-dialog",
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("first")
                                        .debug_selector(|| "dialog-first".into())
                                        .track_focus(&self.focus[0])
                                        .h(px(50.))
                                        .child("first"),
                                )
                                .child(
                                    div()
                                        .id("second")
                                        .track_focus(&self.focus[1])
                                        .h(px(50.))
                                        .child("second"),
                                ),
                        )
                        .focus_handles(self.focus.clone())
                        .dismissible(self.dismissible)
                        .on_close(cx.listener(|this, _, _, cx| {
                            this.open = false;
                            cx.notify();
                        }))
                        .render(),
                    )
                })
        }
    }
    fn view(cx: &mut Context<DialogView>) -> DialogView {
        DialogView {
            open: true,
            dismissible: true,
            focus: [cx.focus_handle(), cx.focus_handle()],
            background_clicks: 0,
            background_scrolls: 0,
        }
    }
    #[gpui::test]
    fn dialog_blocks_background_cycles_focus_and_dismisses(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, cx| view(cx));
        window.update(|window, cx| {
            let focus = host.read(cx).focus[0].clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("tab");
        assert!(window.update(|window, cx| host.read(cx).focus[1].is_focused(window)));
        window.simulate_keystrokes("tab");
        assert!(window.update(|window, cx| host.read(cx).focus[0].is_focused(window)));
        window.simulate_keystrokes("shift-tab");
        assert!(window.update(|window, cx| host.read(cx).focus[1].is_focused(window)));
        let content = window.debug_bounds("dialog-first").unwrap();
        window.simulate_click(content.center(), gpui::Modifiers::default());
        window.simulate_event(gpui::ScrollWheelEvent {
            position: content.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-50.))),
            ..Default::default()
        });
        host.update(window, |host, _| {
            assert!(host.open);
            assert_eq!(host.background_clicks, 0);
            assert_eq!(host.background_scrolls, 0);
        });
        window.simulate_keystrokes("escape");
        host.update(window, |host, cx| {
            assert!(!host.open);
            host.open = true;
            cx.notify();
        });
        window.simulate_click(point(px(2.), px(2.)), gpui::Modifiers::default());
        host.update(window, |host, _| {
            assert!(!host.open);
            assert_eq!(host.background_clicks, 0);
        });
    }
    #[gpui::test]
    fn pending_dialog_rejects_escape_and_scrim_dismissal(cx: &mut gpui::TestAppContext) {
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = view(cx);
            host.dismissible = false;
            host
        });
        window.update(|window, cx| {
            let focus = host.read(cx).focus[0].clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("escape");
        window.simulate_click(point(px(2.), px(2.)), gpui::Modifiers::default());
        host.update(window, |host, _| {
            assert!(host.open);
            assert_eq!(host.background_clicks, 0);
        });
    }

    #[gpui::test]
    fn confirm_dialog_dispatches_confirm_and_cancel_callbacks(cx: &mut gpui::TestAppContext) {
        struct ConfirmHost {
            open: bool,
            confirmed: usize,
            cancelled: usize,
        }
        impl Render for ConfirmHost {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let weak_confirm = cx.entity().downgrade();
                let weak_cancel = cx.entity().downgrade();
                div().relative().size_full().when(self.open, |root| {
                    root.child(
                        ConfirmDialog::new("test-confirm", "确认删除")
                            .description("删除后无法撤销。")
                            .confirm_label("删除")
                            .danger(true)
                            .on_confirm(move |_, cx| {
                                let _ = weak_confirm.update(cx, |this, cx| {
                                    this.confirmed += 1;
                                    this.open = false;
                                    cx.notify();
                                });
                            })
                            .on_cancel(move |_, cx| {
                                let _ = weak_cancel.update(cx, |this, cx| {
                                    this.cancelled += 1;
                                    this.open = false;
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                })
            }
        }

        let (host, window) = cx.add_window_view(|_, _| ConfirmHost {
            open: true,
            confirmed: 0,
            cancelled: 0,
        });
        window.run_until_parked();

        let confirm_btn = window
            .debug_bounds("confirm-dialog-confirm")
            .expect("confirm button should render");
        window.simulate_click(confirm_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(!host.open);
            assert_eq!(host.confirmed, 1);
            assert_eq!(host.cancelled, 0);
        });

        host.update(window, |host, cx| {
            host.open = true;
            cx.notify();
        });
        window.run_until_parked();

        let cancel_btn = window
            .debug_bounds("confirm-dialog-cancel")
            .expect("cancel button should render");
        window.simulate_click(cancel_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(!host.open);
            assert_eq!(host.confirmed, 1);
            assert_eq!(host.cancelled, 1);
        });
    }

    #[gpui::test]
    fn form_dialog_dispatches_submit_cancel_and_respects_disabled(cx: &mut gpui::TestAppContext) {
        struct FormHost {
            open: bool,
            saving: bool,
            submitted: usize,
            cancelled: usize,
        }
        impl Render for FormHost {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let weak_submit = cx.entity().downgrade();
                let weak_cancel = cx.entity().downgrade();
                div().relative().size_full().when(self.open, |root| {
                    root.child(
                        FormDialog::new("test-form", "编辑配置")
                            .subtitle("修改后点击保存")
                            .submit_label("保存")
                            .submit_disabled(self.saving)
                            .cancel_disabled(self.saving)
                            .submit_debug_selector("test-form-submit")
                            .cancel_debug_selector("test-form-cancel")
                            .child(div().child("字段内容"))
                            .on_submit(move |_, cx| {
                                let _ = weak_submit.update(cx, |this, cx| {
                                    this.submitted += 1;
                                    this.open = false;
                                    cx.notify();
                                });
                            })
                            .on_cancel(move |_, cx| {
                                let _ = weak_cancel.update(cx, |this, cx| {
                                    this.cancelled += 1;
                                    this.open = false;
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                })
            }
        }

        let (host, window) = cx.add_window_view(|_, _| FormHost {
            open: true,
            saving: true,
            submitted: 0,
            cancelled: 0,
        });
        window.run_until_parked();

        // While disabled, clicks do not dispatch submit or cancel.
        let submit_btn = window
            .debug_bounds("test-form-submit")
            .expect("submit button should render");
        window.simulate_click(submit_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(host.open);
            assert_eq!(host.submitted, 0);
        });

        // Re-enable and verify submit + cancel dispatch.
        host.update(window, |host, cx| {
            host.saving = false;
            cx.notify();
        });
        window.run_until_parked();

        let submit_btn = window.debug_bounds("test-form-submit").unwrap();
        window.simulate_click(submit_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(!host.open);
            assert_eq!(host.submitted, 1);
            assert_eq!(host.cancelled, 0);
        });

        host.update(window, |host, cx| {
            host.open = true;
            cx.notify();
        });
        window.run_until_parked();

        let cancel_btn = window.debug_bounds("test-form-cancel").unwrap();
        window.simulate_click(cancel_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(!host.open);
            assert_eq!(host.submitted, 1);
            assert_eq!(host.cancelled, 1);
        });
    }
}
