//! Standalone L2 dialog entity for cross-file LSP symbol rename (F2).

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, Focusable, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, TextEntry};

use super::LspSymbol;
use super::popups::extract_identifier_at;

/// Events emitted upward by [`LspRenameDialog`].
pub enum LspRenameDialogEvent {
    Submit {
        path: String,
        source: SharedString,
        offset: usize,
        new_name: String,
    },
    Cancel,
}

/// Independent GPUI entity owning the cross-file rename input, validation error, and modal UI.
pub struct LspRenameDialog {
    path: String,
    source: SharedString,
    offset: usize,
    input: Entity<TextEntry>,
    error: Option<String>,
}

impl EventEmitter<LspRenameDialogEvent> for LspRenameDialog {}

impl LspRenameDialog {
    pub fn new(
        symbol: LspSymbol,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = extract_identifier_at(&symbol.source, symbol.range.start).unwrap_or_default();
        let input = cx.new(|cx| TextEntry::new(cx, "输入新的符号名称…", initial));
        if let Some(window) = window {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        Self {
            path: symbol.path,
            source: symbol.source,
            offset: symbol.range.start,
            input,
            error: None,
        }
    }

    pub fn set_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error);
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let new_name = self.input.read(cx).value().trim().to_owned();
        if new_name.is_empty() {
            self.error = Some("请输入有效的符号名称".to_owned());
            cx.notify();
            return;
        }
        cx.emit(LspRenameDialogEvent::Submit {
            path: self.path.clone(),
            source: self.source.clone(),
            offset: self.offset,
            new_name,
        });
    }
}

impl Render for LspRenameDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.tokens();
        div()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000055))
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.emit(LspRenameDialogEvent::Cancel);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        this.submit(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .w(px(380.))
                    .p_4()
                    .rounded(px(12.))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("跨文件重命名符号 (F2)"),
                    )
                    .child(self.input.clone())
                    .when_some(self.error.clone(), |col, err| {
                        col.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.danger))
                                .child(err),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("取消")
                                    .size(ButtonSize::Small)
                                    .kind(ButtonKind::Ghost)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(LspRenameDialogEvent::Cancel);
                                    })),
                            )
                            .child(
                                Button::new("应用重命名")
                                    .size(ButtonSize::Small)
                                    .kind(ButtonKind::Tinted)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.submit(cx);
                                    })),
                            ),
                    ),
            )
    }
}
