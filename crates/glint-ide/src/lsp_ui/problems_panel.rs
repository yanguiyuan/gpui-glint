//! Bottom Problems drawer rendering for `LspView` / `LspProblemsPanel`.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgb,
};

use crate::lsp::DiagnosticSeverity;

use super::{LspEvent, LspView};

impl LspView {
    pub(super) fn render_problems_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.problems_open {
            return div().into_any_element();
        }
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.tokens();
        let (errors, warnings) = self.diagnostics.counts();
        let entries = self.diagnostics.all_entries();
        let root = self.root.clone();

        let mut list = div()
            .flex_1()
            .min_h_0()
            .id("project-problems-scroll")
            .overflow_y_scroll()
            .px_3()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1();

        if entries.is_empty() {
            list = list.child(
                div()
                    .py_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("当前工作区暂无 LSP 诊断问题。"),
            );
        } else {
            let mut row_idx = 0usize;
            for (path, items) in entries {
                let rel = gpui_glint::paths::display_relative_path(&path, root.as_deref());
                list = list.child(
                    div()
                        .pt_1()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(format!("{rel} ({})", items.len())),
                );
                for item in items {
                    let target_path = path.to_string_lossy().into_owned();
                    let target_line = item.line + 1;
                    let (badge, badge_color) = match item.severity {
                        DiagnosticSeverity::Error => ("ERR", p.danger),
                        DiagnosticSeverity::Warning => ("WARN", p.warning),
                        DiagnosticSeverity::Information => ("INFO", p.accent),
                        DiagnosticSeverity::Hint => ("HINT", p.text_muted),
                    };
                    let id = format!("problem-item-{row_idx}");
                    row_idx += 1;
                    list = list.child(
                        div()
                            .id(SharedString::from(id))
                            .px_2()
                            .py(px(3.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(LspEvent::OpenLocation {
                                    path: target_path.clone(),
                                    line: target_line,
                                });
                            }))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(badge_color))
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!("L{}:{}", item.line + 1, item.column + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text))
                                    .child(item.message.replace('\n', " ")),
                            ),
                    );
                }
            }
        }

        gpui_glint::components::SideDrawer::bottom("project-problems-drawer", "问题 (Problems)")
            .height(190.)
            .theme(theme)
            .header_extra(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(if errors > 0 { p.danger } else { p.text_muted }))
                    .child(format!("错误 {errors}")),
            )
            .header_extra(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(if warnings > 0 {
                        p.warning
                    } else {
                        p.text_muted
                    }))
                    .child(format!("警告 {warnings}")),
            )
            .header_action(
                div()
                    .id("project-problems-close")
                    .px_1p5()
                    .py(px(2.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.problems_open = false;
                        cx.notify();
                    }))
                    .child("关闭"),
            )
            .body(list)
            .render()
            .into_any_element()
    }
}
