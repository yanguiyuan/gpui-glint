//! Hover documentation, IDEA-style diagnostics card, and signature-help popup rendering.

use std::path::Path;

use gpui::{
    AnyElement, ColorExt as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, rgb,
};
use gpui_glint::components::highlight_code_snippet;
use gpui_glint::theme::ThemePreset;

use crate::lsp::{DiagnosticSeverity, HoverDocBlock};

use super::{LspEvent, LspView};

pub fn infer_language_from_path(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("go") => "go",
        Some("rs") => "rust",
        Some("ts") | Some("tsx") => "typescript",
        Some("js") | Some("jsx") | Some("mjs") => "javascript",
        Some("py") => "python",
        Some("c") | Some("h") => "c",
        Some("cc") | Some("cpp") | Some("cxx") | Some("hpp") => "cpp",
        Some("java") => "java",
        Some("kt") => "kotlin",
        Some("json") => "json",
        Some("toml") => "toml",
        Some("yaml") | Some("yml") => "yaml",
        Some("sql") => "sql",
        _ => "text",
    }
}

/// Parse inline `` `code` `` and `[label](url)` markdown spans into a clean `gpui::StyledText`
/// without raw markdown delimiters.
pub(super) fn render_inline_doc_text(raw: &str, theme: ThemePreset) -> gpui::StyledText {
    let p = theme.tokens();
    let mut plain = String::with_capacity(raw.len());
    let mut highlights: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        // Inline code: `...`
        if bytes[i] == b'`'
            && let Some(rel_end) = raw[i + 1..].find('`')
            && rel_end > 0
        {
            let inner = &raw[i + 1..i + 1 + rel_end];
            let start = plain.len();
            plain.push_str(inner);
            let end = plain.len();
            highlights.push((
                start..end,
                gpui::HighlightStyle {
                    color: Some(gpui::rgb_to_hsla(rgb(p.accent))),
                    ..Default::default()
                },
            ));
            i = i + 1 + rel_end + 1;
            continue;
        }
        // Inline link: [label](url)
        if bytes[i] == b'['
            && let Some(sep) = raw[i + 1..].find("](")
            && let Some(close) = raw[i + 1 + sep + 2..].find(')')
        {
            let label_raw = &raw[i + 1..i + 1 + sep];
            let label = label_raw.trim_matches('`');
            if !label.is_empty() {
                let start = plain.len();
                plain.push_str(label);
                let end = plain.len();
                highlights.push((
                    start..end,
                    gpui::HighlightStyle {
                        color: Some(gpui::rgb_to_hsla(rgb(p.accent))),
                        underline: Some(gpui::UnderlineStyle {
                            thickness: px(1.),
                            color: Some(gpui::rgb_to_hsla(rgb(p.accent))),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ));
                i = i + 1 + sep + 2 + close + 1;
                continue;
            }
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        plain.push(ch);
        i += ch.len_utf8();
    }

    gpui::StyledText::new(plain).with_highlights(highlights)
}

pub(super) fn format_link_display_label(label: &str, url: &str) -> String {
    let cleaned = label.replace('`', "");
    if let Some((sym, host)) = cleaned.split_once(" on ") {
        return format!("{} 的 `{}`", host.trim(), sym.trim());
    }
    if !cleaned.trim().is_empty() {
        return cleaned;
    }
    url.to_owned()
}

impl LspView {
    pub(super) fn render_info_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(info) = &self.info_popup else {
            return div().into_any_element();
        };
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.tokens();
        let mono_font = gpui_glint::code_font::family();
        let mut body_col = div()
            .id("lsp-info-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3p5()
            .py_2p5()
            .flex()
            .flex_col()
            .gap_2();

        for block in &info.doc_blocks {
            match block {
                HoverDocBlock::Paragraph(text) => {
                    body_col = body_col.child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(p.text))
                            .child(render_inline_doc_text(text, theme)),
                    );
                }
                HoverDocBlock::BulletList(items) => {
                    let mut list = div().flex().flex_col().gap_1().pl_0p5();
                    for item in items {
                        list = list.child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .text_size(px(12.5))
                                .line_height(px(19.))
                                .text_color(rgb(p.text))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(p.text_muted))
                                        .child("•"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(render_inline_doc_text(item, theme)),
                                ),
                        );
                    }
                    body_col = body_col.child(list);
                }
                HoverDocBlock::CodeBlock { language, code } => {
                    let lang = language
                        .as_deref()
                        .or(info.signature_lang.as_deref())
                        .unwrap_or("text");
                    body_col = body_col.child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(rgb(p.surface_subtle))
                            .border_1()
                            .border_color(rgb(p.border_subtle))
                            .font_family(mono_font.clone())
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(p.text))
                            .child(highlight_code_snippet(code.clone(), lang, theme)),
                    );
                }
            }
        }

        if let Some(fallback) = &info.fallback_body {
            body_col = body_col.child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(rgb(p.text))
                    .child(render_inline_doc_text(fallback, theme)),
            );
        }

        if !info.links.is_empty() {
            let mut links_row = div().pt_1().flex().flex_wrap().items_center().gap_3();
            for (idx, link) in info.links.iter().enumerate() {
                let url = link.url.clone();
                let display = format_link_display_label(&link.label, &link.url);
                links_row = links_row.child(
                    div()
                        .id(SharedString::from(format!("lsp-info-link-{idx}")))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(rgb(p.accent))
                        .hover(|s| s.underline())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.open_url(&url);
                        }))
                        .child(format!("{display} ↗")),
                );
            }
            body_col = body_col.child(links_row);
        }

        let has_body = !info.doc_blocks.is_empty()
            || info.fallback_body.is_some()
            || !info.links.is_empty();

        let header = div()
            .px_3p5()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(if let Some(pkg) = &info.package {
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .text_size(px(12.))
                    .child(div().text_color(rgb(p.text_muted)).child("软件包:"))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.accent))
                            .child(pkg.clone()),
                    )
            } else {
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(info.title.clone())
            })
            .child(
                div()
                    .id("lsp-info-close")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.info_popup = None;
                        this.info_popup_hovered = false;
                        cx.notify();
                    }))
                    .child("×"),
            );

        let mut card = div()
            .id("lsp-info-card")
            .min_w(px(340.))
            .max_w(px(560.))
            .max_h(px(400.))
            .rounded(px(10.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.border))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.info_popup_hovered = *hovered;
                if !hovered && this.info_popup.as_ref().is_some_and(|p| p.auto_triggered) {
                    this.info_popup = None;
                    this.hovered_symbol_key = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(header);

        if !info.diagnostics.is_empty() {
            let mut diag_col = div()
                .px_3p5()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .when(info.signature_code.is_some() || has_body, |el| {
                    el.border_b_1().border_color(rgb(p.border_subtle))
                });
            for diag in &info.diagnostics {
                let (sev_label, sev_color) = match diag.severity {
                    DiagnosticSeverity::Error => ("错误", p.danger),
                    DiagnosticSeverity::Warning => ("警告", p.warning),
                    DiagnosticSeverity::Information => ("信息", p.accent),
                    DiagnosticSeverity::Hint => ("提示", p.text_muted),
                };
                let mut meta_row = div().flex().items_center().gap_1p5().child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(sev_color).opacity(0.14))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(sev_color))
                        .child(sev_label),
                );
                if let Some(src) = &diag.source {
                    meta_row = meta_row.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_muted))
                            .child(src.clone()),
                    );
                }
                meta_row = meta_row.child(
                    div()
                        .font_family(mono_font.clone())
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_muted))
                        .child(format!("L{}:{}", diag.line + 1, diag.column + 1)),
                );
                diag_col = diag_col.child(
                    div()
                        .pl_2()
                        .border_l_2()
                        .border_color(rgb(sev_color))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(meta_row)
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(18.5))
                                .text_color(rgb(p.text))
                                .child(diag.message.clone()),
                        ),
                );
            }
            card = card.child(diag_col);
        }

        if let Some(sig_code) = &info.signature_code {
            let lang = info.signature_lang.as_deref().unwrap_or("text");
            card = card.child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .bg(rgb(p.surface_subtle))
                    .when(has_body || info.symbol.is_some(), |el| {
                        el.border_b_1().border_color(rgb(p.border_subtle))
                    })
                    .font_family(mono_font)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(rgb(p.text))
                    .child(highlight_code_snippet(sig_code.clone(), lang, theme)),
            );
        }

        if has_body {
            card = card.child(body_col);
        }

        let has_diags = !info.diagnostics.is_empty();
        if info.symbol.is_some() || has_diags {
            let copy_text = info
                .diagnostics
                .iter()
                .map(|d| d.message.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let mut left_actions = div().flex().items_center().gap_1p5();
            if let Some(sym) = info.symbol.clone() {
                if has_diags {
                    let sym_fix = sym.clone();
                    left_actions = left_actions.child(
                        div()
                            .id("lsp-info-quick-fix")
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .hover(|s| s.bg(rgb(p.surface)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.info_popup = None;
                                this.info_popup_hovered = false;
                                cx.emit(LspEvent::RequestCodeActions(sym_fix.clone()));
                                cx.notify();
                            }))
                            .child("快速修复"),
                    );
                }
                let sym_def = sym.clone();
                let sym_refs = sym;
                left_actions = left_actions
                    .child(
                        div()
                            .id("lsp-info-goto-def")
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(if has_diags { p.text_muted } else { p.accent }))
                            .hover(|s| s.bg(rgb(p.surface)).text_color(rgb(p.text)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.info_popup = None;
                                this.info_popup_hovered = false;
                                cx.emit(LspEvent::JumpToDefinition(sym_def.clone()));
                                cx.notify();
                            }))
                            .child("转到定义"),
                    )
                    .child(
                        div()
                            .id("lsp-info-find-refs")
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface)).text_color(rgb(p.text)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.info_popup = None;
                                this.info_popup_hovered = false;
                                cx.emit(LspEvent::FindReferences(sym_refs.clone()));
                                cx.notify();
                            }))
                            .child("查看引用"),
                    );
            }
            if has_diags {
                left_actions = left_actions
                    .child(
                        div()
                            .id("lsp-info-copy-diag")
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface)).text_color(rgb(p.text)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    copy_text.clone(),
                                ));
                            }))
                            .child("复制"),
                    )
                    .child(
                        div()
                            .id("lsp-info-open-problems")
                            .px_2()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface)).text_color(rgb(p.text)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.info_popup = None;
                                this.info_popup_hovered = false;
                                this.problems_open = true;
                                cx.notify();
                            }))
                            .child("Problems"),
                    );
            }
            card = card.child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(rgb(p.border_subtle))
                    .bg(rgb(p.surface_subtle))
                    .rounded_b(px(9.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(left_actions)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_muted))
                            .child("Esc 关闭"),
                    ),
            );
        }

        if let Some(anchor) = info.anchor {
            gpui::deferred(
                gpui::anchored()
                    .position(anchor)
                    .snap_to_window_with_margin(px(12.))
                    .child(card),
            )
            .with_priority(70)
            .into_any_element()
        } else {
            div()
                .absolute()
                .top(px(46.))
                .right(px(18.))
                .child(card)
                .into_any_element()
        }
    }
}
