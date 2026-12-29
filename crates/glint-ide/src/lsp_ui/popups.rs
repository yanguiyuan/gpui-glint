//! Semantic completion picker and Quick Fix code-action picker.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, rgb,
};

use super::{LspEvent, LspView};

pub(super) fn extract_identifier_at(source: &str, offset: usize) -> Option<String> {
    if source.is_empty() {
        return None;
    }
    let idx = offset.min(source.len());
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = source.as_bytes();
    let probe = if idx < bytes.len() && is_ident(bytes[idx]) {
        idx
    } else if idx > 0 && is_ident(bytes[idx - 1]) {
        idx - 1
    } else {
        return None;
    };
    let mut start = probe;
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = probe + 1;
    while end < bytes.len() && is_ident(bytes[end]) {
        end += 1;
    }
    source.get(start..end).map(ToOwned::to_owned)
}

impl LspView {
    pub(super) fn render_completion_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(comp) = &self.completion_popup else {
            return div().into_any_element();
        };
        let p = gpui_glint::theme::active_theme(cx).tokens();
        let preview = comp.preview.clone();
        let mut rows = div()
            .id("lsp-completion-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_1p5()
            .flex()
            .flex_col()
            .gap(px(2.));
        for (idx, item) in comp.items.iter().enumerate() {
            let insert_text = item.insert_text.clone();
            let preview = preview.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("lsp-comp-{idx}")))
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        preview.update(cx, |view, cx| {
                            view.insert_completion(&insert_text, cx);
                        });
                        this.completion_popup = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .px_1()
                            .rounded(px(4.))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(10.))
                            .text_color(rgb(p.accent))
                            .child(item.kind),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(item.label.clone()),
                    )
                    .when_some(item.detail.clone(), |row, detail| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(detail),
                        )
                    }),
            );
        }
        div()
            .absolute()
            .top(px(46.))
            .right(px(18.))
            .w(px(380.))
            .max_h(px(280.))
            .rounded(px(10.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .shadow_lg()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(format!("语义补全 ({})", comp.items.len())),
                    )
                    .child(
                        div()
                            .id("lsp-comp-close")
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.completion_popup = None;
                                cx.notify();
                            }))
                            .child("关闭"),
                    ),
            )
            .child(rows)
            .into_any_element()
    }

    pub(super) fn render_code_action_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(actions) = &self.code_action_popup else {
            return div().into_any_element();
        };
        let p = gpui_glint::theme::active_theme(cx).tokens();
        let mut rows = div()
            .id("lsp-code-action-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_1p5()
            .flex()
            .flex_col()
            .gap(px(2.));
        for (idx, action) in actions.items.iter().enumerate() {
            let edit = action.edit.clone();
            let title = action.title.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("lsp-action-{idx}")))
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.code_action_popup = None;
                        cx.emit(LspEvent::ApplyCodeAction {
                            title: title.clone(),
                            edit: edit.clone(),
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(action.title.clone()),
                    )
                    .when_some(action.kind.clone(), |row, kind| {
                        row.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(p.text_muted))
                                .child(kind),
                        )
                    }),
            );
        }
        div()
            .absolute()
            .top(px(46.))
            .right(px(18.))
            .w(px(400.))
            .max_h(px(260.))
            .rounded(px(10.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .shadow_lg()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("快速修复 (Quick Fix)"),
                    )
                    .child(
                        div()
                            .id("lsp-action-close")
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.code_action_popup = None;
                                cx.notify();
                            }))
                            .child("关闭"),
                    ),
            )
            .child(rows)
            .into_any_element()
    }
}
