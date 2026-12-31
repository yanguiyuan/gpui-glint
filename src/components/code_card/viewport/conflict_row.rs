use super::*;

pub(super) fn conflict_row_bg(
    index: usize,
    role: Option<(usize, usize, usize, usize, &str, &str)>,
    dark: bool,
) -> Option<gpui::Rgba> {
    let (_, s, m, e, _, _) = role?;
    if index == s {
        Some(if dark {
            rgba(0x2563eb45)
        } else {
            rgb(0xc7dcff)
        })
    } else if index > s && index < m {
        Some(if dark {
            rgba(0x2563eb1f)
        } else {
            rgb(0xeff5ff)
        })
    } else if index == m {
        Some(if dark {
            rgba(0x16a34a40)
        } else {
            rgb(0xccebd6)
        })
    } else if index > m && index < e {
        Some(if dark {
            rgba(0x16a34a1c)
        } else {
            rgb(0xedf9f0)
        })
    } else {
        Some(if dark {
            rgba(0x16a34a28)
        } else {
            rgb(0xdaf2e1)
        })
    }
}

pub(super) fn render_conflict_marker_bar(
    index: usize,
    role: (usize, usize, usize, usize, &str, &str),
    conflict_total: usize,
    dark: bool,
    colors: CodeColors,
    cx: &mut Context<CodeCard>,
) -> gpui::Div {
    let (h, s, m, _, ours_lbl, theirs_lbl) = role;
    let accent_text = if dark { 0x93c5fd } else { 0x1d4ed8 };
    let incoming_text = if dark { 0x86efac } else { 0x15803d };
    if index == s {
        let label = if ours_lbl.is_empty() {
            "当前".to_owned()
        } else {
            format!("当前 · {ours_lbl}")
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(11.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.text))
                            .child(label),
                    )
                    .children(
                        [("采用当前", 0usize), ("采用传入", 1usize), ("保留两者", 2usize)]
                            .into_iter()
                            .map(|(btn_label, side)| {
                                div()
                                    .id(SharedString::from(format!(
                                        "inline-merge-choice:{h}:{side}"
                                    )))
                                    .debug_selector(move || format!("merge-choice:{h}:{side}"))
                                    .cursor_pointer()
                                    .text_color(rgb(accent_text))
                                    .hover(|s| s.underline())
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.resolve_inline_conflict(h, side, cx);
                                    }))
                                    .child(btn_label)
                            }),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(colors.comment))
                    .child(format!("{}/{}", h + 1, conflict_total)),
            )
    } else if index == m {
        let label = if theirs_lbl.is_empty() {
            "传入".to_owned()
        } else {
            format!("传入 · {theirs_lbl}")
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(incoming_text))
            .child(label)
    } else {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .border_b_1()
            .border_color(rgb(incoming_text).opacity(0.4))
    }
}
