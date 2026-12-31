//! Master-Detail findings triage view (`RenderOnce` component) for `ReviewWorkspace`.

use super::render_progress::ReviewProgressView;
use super::*;
use gpui::prelude::*;
use gpui::{App, Entity, FontWeight, IntoElement, RenderOnce, Window, div, px, rgb};
use gpui_glint::components::{
    BannerTone, Button, ButtonKind, ButtonSize, EmptyState, Icon, InlineBanner, SegmentOption,
    SegmentedControl, ToneBadge,
};

#[derive(IntoElement)]
pub(super) struct ReviewFindingsView {
    workspace: Entity<ReviewWorkspace>,
}

impl ReviewFindingsView {
    pub(super) fn new(workspace: Entity<ReviewWorkspace>) -> Self {
        Self { workspace }
    }
}

impl RenderOnce for ReviewFindingsView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let workspace = self.workspace;
        let ws = workspace.read(cx);

        if ws.running
            && let Some(progress) = &ws.progress
        {
            let ws_cancel = workspace.clone();
            return ReviewProgressView::new(
                progress.clone(),
                ws.theme(cx),
                Rc::new(move |_, cx| {
                    ws_cancel.update(cx, |this, cx| this.cancel_review(cx));
                }),
            )
            .into_any_element();
        }

        let theme = ws.theme(cx);
        let p = theme.palette();

        let Some(report) = &ws.report else {
            let ws_start = workspace.clone();
            return div()
                .flex_1()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    EmptyState::new("尚未运行代码审查")
                        .icon(Icon::Shield)
                        .description(
                            "基于当前仓库 Git Diff 执行 Pattern、ast-grep 与 AI 语义审查。新增规则保存在 ~/.glint/review/（不主动修改业务仓库），同时自动识别外部放入项目 .glint/review/ 或 .agents/review/ 的规则。",
                        )
                        .theme(theme)
                        .action(
                            Button::new("开始审查")
                                .kind(ButtonKind::Primary)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .render()
                                .on_click(move |_, _, cx| {
                                    ws_start.update(cx, |this, cx| this.start_review(cx));
                                }),
                        )
                        .render(),
                )
                .into_any_element();
        };

        let total = report.findings.len();
        let err_count = report.count_by_severity(Severity::Error);
        let warn_count = report.count_by_severity(Severity::Warning);
        let info_count = report.count_by_severity(Severity::Info);

        let sev_idx = match ws.severity_filter {
            None => 0,
            Some(Severity::Error) => 1,
            Some(Severity::Warning) => 2,
            Some(Severity::Info) => 3,
        };
        let ws_sev = workspace.clone();
        let sev_filter = SegmentedControl::new([
            SegmentOption::new(format!("全部 ({total})")),
            SegmentOption::new(format!("Error ({err_count})")),
            SegmentOption::new(format!("Warning ({warn_count})")),
            SegmentOption::new(format!("Info ({info_count})")),
        ])
        .id("review-findings-sev")
        .selected(sev_idx)
        .theme(theme)
        .on_change(move |index, _, cx| {
            ws_sev.update(cx, |this, cx| {
                this.severity_filter = match index {
                    1 => Some(Severity::Error),
                    2 => Some(Severity::Warning),
                    3 => Some(Severity::Info),
                    _ => None,
                };
                cx.notify();
            });
        })
        .render();

        let filtered: Vec<&ReviewFinding> = report
            .findings
            .iter()
            .filter(|f| ws.severity_filter.is_none_or(|s| f.severity == s))
            .collect();

        let copy_count = filtered.len();
        let copy_label = if ws.severity_filter.is_some() {
            format!("复制当前 ({copy_count})")
        } else {
            format!("复制全部 ({copy_count})")
        };

        let ws_copy = workspace.clone();
        let toolbar = div()
            .px_4()
            .py_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(sev_filter)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child(format!(
                                "{} · {} 个文件 · Pattern {} / AST {} / AI {}",
                                report.target_label,
                                report.scanned_files,
                                report.applied_pattern_rules,
                                report.applied_ast_rules,
                                report.applied_ai_rules
                            )),
                    )
                    .when(copy_count > 0, |row| {
                        row.child(
                            Button::new(copy_label)
                                .icon(Icon::Copy)
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("review-findings-copy-all")
                                .on_click(move |_, _, cx| {
                                    ws_copy.update(cx, |this, cx| {
                                        this.copy_filtered_findings(cx);
                                    });
                                }),
                        )
                    }),
            );

        let mut root = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar);

        if let Some(err) = &report.ai_error {
            root = root.child(
                div().px_4().pt_2p5().child(
                    InlineBanner::new(format!("AI 语义审查未完成：{err}"))
                        .tone(BannerTone::Danger)
                        .theme(theme)
                        .render(),
                ),
            );
        }
        if let Some(notice) = &report.ast_notice {
            let ws_tool = workspace.clone();
            root = root.child(
                div().px_4().pt_2p5().child(
                    InlineBanner::new(notice.clone())
                        .tone(BannerTone::Warning)
                        .theme(theme)
                        .trailing(
                            Button::new("前往应用管理")
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .render()
                                .on_click(move |_, _, cx| {
                                    ws_tool.update(cx, |this, cx| {
                                        this.open_tool_manager("ast-grep", cx);
                                    });
                                }),
                        )
                        .render(),
                ),
            );
        }

        if filtered.is_empty() {
            return root
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            EmptyState::new(if total == 0 {
                                "本次审查未发现问题"
                            } else {
                                "当前筛选条件下无匹配项"
                            })
                            .icon(Icon::CheckCircle)
                            .description(if total == 0 {
                                "所有变更行均通过已启用的审查规则。"
                            } else {
                                "切换上方严重度筛选即可查看其他审查发现。"
                            })
                            .theme(theme)
                            .render(),
                        ),
                )
                .into_any_element();
        }

        // Master-Detail split for findings
        let selected = ws
            .selected_finding_id
            .as_deref()
            .and_then(|id| filtered.iter().copied().find(|f| f.id == id))
            .or_else(|| filtered.first().copied());

        let mut master = div()
            .id("review-findings-master")
            .track_scroll(&ws.main_scroll)
            .w(px(380.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border))
            .overflow_y_scroll()
            .flex()
            .flex_col();

        for finding in &filtered {
            let is_selected = selected.is_some_and(|s| s.id == finding.id);
            let finding_id = finding.id.clone();
            let dot = ws.severity_dot_color(finding.severity, cx);
            let ws_sel = workspace.clone();
            master = master.child(
                div()
                    .id(SharedString::from(format!("review-finding-row-{}", finding.id)))
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .when(is_selected, |d| d.bg(rgb(p.accent_tint)))
                    .when(!is_selected, |d| d.hover(|s| s.bg(rgb(p.surface_subtle))))
                    .on_click(move |_, _, cx| {
                        ws_sel.update(cx, |this, cx| {
                            this.selected_finding_id = Some(finding_id.clone());
                            cx.notify();
                        });
                    })
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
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
                                            .bg(rgb(dot))
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .truncate()
                                            .child(finding.rule_title.clone()),
                                    ),
                            )
                            .child(
                                ToneBadge::new(finding.engine.label())
                                    .tone(ReviewWorkspace::engine_tone(finding.engine))
                                    .theme(theme)
                                    .render(),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(15.))
                            .text_size(px(11.))
                            .font_family("Menlo")
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(format!("{}:{}", finding.file_path, finding.line)),
                    ),
            );
        }

        let detail = if let Some(finding) = selected {
            let f_open = finding.clone();
            let f_ai = finding.clone();
            let f_dismiss = finding.clone();
            let f_learn = finding.clone();
            let is_ai_finding = finding.engine == RuleEngine::Ai;
            let ws_open = workspace.clone();
            let ws_ai = workspace.clone();
            let ws_dismiss = workspace.clone();
            let ws_learn = workspace.clone();

            div()
                .flex_1()
                .h_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .p_4()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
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
                                            ToneBadge::new(finding.severity.label())
                                                .tone(ReviewWorkspace::severity_tone(
                                                    finding.severity,
                                                ))
                                                .bold(true)
                                                .theme(theme)
                                                .render(),
                                        )
                                        .child(
                                            ToneBadge::new(finding.engine.label())
                                                .tone(ReviewWorkspace::engine_tone(finding.engine))
                                                .theme(theme)
                                                .render(),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(15.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(p.text))
                                                .truncate()
                                                .child(finding.rule_title.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_shrink_0()
                                        .child(
                                            Button::new("打开文件")
                                                .kind(ButtonKind::Glass)
                                                .size(ButtonSize::Small)
                                                .theme(theme)
                                                .render()
                                                .on_click(move |_, _, cx| {
                                                    ws_open.update(cx, |this, cx| {
                                                        this.open_finding_in_editor(&f_open, cx);
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("交给 AI 修复")
                                                .kind(ButtonKind::Ghost)
                                                .size(ButtonSize::Small)
                                                .theme(theme)
                                                .render()
                                                .on_click(move |_, window, cx| {
                                                    ws_ai.update(cx, |this, cx| {
                                                        this.send_finding_to_agent(
                                                            &f_ai, window, cx,
                                                        );
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("标记误报")
                                                .kind(ButtonKind::Ghost)
                                                .size(ButtonSize::Small)
                                                .theme(theme)
                                                .render()
                                                .on_click(move |_, _, cx| {
                                                    ws_dismiss.update(cx, |this, cx| {
                                                        this.dismiss_finding(&f_dismiss, cx);
                                                    });
                                                }),
                                        )
                                        .when(is_ai_finding, |d| {
                                            d.child(
                                                Button::new("误报并沉淀排除")
                                                    .kind(ButtonKind::Ghost)
                                                    .size(ButtonSize::Small)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(move |_, _, cx| {
                                                        ws_learn.update(cx, |this, cx| {
                                                            this.dismiss_finding_and_learn(
                                                                &f_learn, cx,
                                                            );
                                                        });
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_family("Menlo")
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "{}:{} · 规则 {}",
                                    finding.file_path, finding.line, finding.rule_id
                                )),
                        ),
                )
                .child(
                    div()
                        .id("review-finding-detail-scroll")
                        .track_scroll(&ws.detail_scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(20.))
                                .text_color(rgb(p.text))
                                .child(finding.message.clone()),
                        )
                        .when_some(finding.code_snippet.as_ref(), |el, snippet| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text_muted))
                                            .child("命中代码片段"),
                                    )
                                    .child(
                                        div()
                                            .p_3()
                                            .rounded(px(8.))
                                            .bg(rgb(p.surface_subtle))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .font_family("Menlo")
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text))
                                            .child(snippet.clone()),
                                    ),
                            )
                        })
                        .when_some(finding.suggestion.as_ref(), |el, suggestion| {
                            el.child(
                                InlineBanner::new(format!("修复建议：{suggestion}"))
                                    .tone(BannerTone::Accent)
                                    .icon(Icon::Sparkles)
                                    .theme(theme)
                                    .render(),
                            )
                        }),
                )
        } else {
            div().flex_1().h_full()
        };

        root.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(master)
                .child(detail),
        )
        .into_any_element()
    }
}
