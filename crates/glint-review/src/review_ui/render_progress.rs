//! Live 4-stage review progress view (`RenderOnce` stateless component).

use super::{ReviewProgress, ReviewStage};
use gpui::prelude::*;
use gpui::{App, FontWeight, IntoElement, RenderOnce, SharedString, Window, div, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Icon, IndeterminateProgressBar, Separator, ShimmerText,
};
use gpui_glint::theme::ThemePreset;
use std::rc::Rc;

/// Stateless progress view rendered while a code review run is in flight.
#[derive(IntoElement)]
pub(super) struct ReviewProgressView {
    progress: ReviewProgress,
    theme: ThemePreset,
    on_cancel: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl ReviewProgressView {
    pub(super) fn new(
        progress: ReviewProgress,
        theme: ThemePreset,
        on_cancel: Rc<dyn Fn(&mut Window, &mut App)>,
    ) -> Self {
        Self {
            progress,
            theme,
            on_cancel,
        }
    }
}

impl RenderOnce for ReviewProgressView {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let progress = self.progress;
        let theme = self.theme;
        let on_cancel = self.on_cancel;
        let p = theme.palette();
        let t = theme.tokens();

        let step_state = |target_stage: ReviewStage| -> (bool, bool) {
            let rank = |s: ReviewStage| match s {
                ReviewStage::CollectingDiff => 0,
                ReviewStage::PatternAndAst => 1,
                ReviewStage::AiSemantic => 2,
                ReviewStage::SavingReport => 3,
            };
            let cur = rank(progress.stage);
            let tgt = rank(target_stage);
            (cur > tgt, cur == tgt)
        };

        let render_step = |id: &str,
                           title: &str,
                           detail: String,
                           done: bool,
                           active: bool| {
            let indicator = if done {
                div()
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::CheckCircle.render(14.).text_color(rgb(t.success)))
            } else if active {
                div()
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(rgb(p.accent)),
                    )
            } else {
                div()
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(p.border)),
                    )
            };

            div()
                .flex()
                .items_start()
                .gap_2p5()
                .child(div().pt(px(2.)).flex_shrink_0().child(indicator))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if done || active {
                                    rgb(p.text)
                                } else {
                                    rgb(p.text_muted)
                                })
                                .child(if active {
                                    ShimmerText::new(
                                        SharedString::from(format!("review-step-{id}")),
                                        title.to_owned(),
                                    )
                                    .theme(theme)
                                    .into_any_element()
                                } else {
                                    div().child(title.to_owned()).into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(detail),
                        ),
                )
        };

        let (diff_done, diff_active) = step_state(ReviewStage::CollectingDiff);
        let diff_detail = if diff_done {
            format!(
                "已收集 {} · {} 个变更文件",
                progress.target_label, progress.scanned_files
            )
        } else {
            format!("正在收集 {} 变更…", progress.target_label)
        };

        let (det_done, det_active) = step_state(ReviewStage::PatternAndAst);
        let det_detail = if det_done {
            format!(
                "已完成 · Pattern 命中 {} 项 · AST 命中 {} 项",
                progress.pattern_findings, progress.ast_findings
            )
        } else if det_active {
            "正在执行 Pattern 与 ast-grep 确定性规则…".to_owned()
        } else {
            "等待 Diff 收集完成".to_owned()
        };

        let (ai_done, ai_active) = step_state(ReviewStage::AiSemantic);
        let cache_hint = if progress.ai_cached > 0 {
            format!(" · 缓存命中 {} 个", progress.ai_cached)
        } else {
            String::new()
        };
        let ai_detail = if !progress.include_ai {
            "已关闭 AI 语义审查".to_owned()
        } else if ai_done {
            format!(
                "已完成 {}/{} 个文件{} · AI 命中 {} 项（{}）",
                progress.ai_completed,
                progress.ai_total,
                cache_hint,
                progress.ai_findings,
                progress.ai_model_label
            )
        } else if ai_active {
            let concurrency_hint = if progress.ai_in_flight > 1 {
                format!("{} 路并行 · ", progress.ai_in_flight)
            } else {
                String::new()
            };
            match &progress.ai_current_file {
                Some(path) => format!(
                    "{concurrency_hint}已完成 {}/{}{cache_hint} · {path}（已发现 {} 项）",
                    progress.ai_completed, progress.ai_total, progress.ai_findings
                ),
                None => format!(
                    "准备执行 {} 个文件的 AI 语义审查{cache_hint}（{}）…",
                    progress.ai_total, progress.ai_model_label
                ),
            }
        } else {
            format!(
                "等待确定性扫描完成{cache_hint} · {}",
                progress.ai_model_label
            )
        };

        let (save_done, save_active) = step_state(ReviewStage::SavingReport);
        let save_detail = if save_active {
            "正在汇总结果并写入本地审查历史…".to_owned()
        } else {
            "完成后自动展示问题详情与修复建议".to_owned()
        };

        let headline = match progress.stage {
            ReviewStage::CollectingDiff => "正在收集 Git Diff…",
            ReviewStage::PatternAndAst => "正在执行确定性规则扫描…",
            ReviewStage::AiSemantic => "正在执行 AI 语义审查…",
            ReviewStage::SavingReport => "正在汇总审查报告…",
        };

        let ai_ratio = if progress.ai_total > 0 {
            (progress.ai_completed as f32 / progress.ai_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        div()
            .flex_1()
            .size_full()
            .flex()
            .flex_col()
            .child(IndeterminateProgressBar::new("review-top-progress").theme(theme))
            .child(
                div()
                    .flex_1()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        div()
                            .w(px(520.))
                            .max_w_full()
                            .p_5()
                            .rounded(px(12.))
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .flex_col()
                            .gap_4()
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
                                                Icon::Shield
                                                    .render(16.)
                                                    .text_color(rgb(p.accent)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(15.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.text))
                                                    .child(
                                                        ShimmerText::new(
                                                            "review-progress-headline",
                                                            headline,
                                                        )
                                                        .theme(theme),
                                                    ),
                                            )
                                            .when(
                                                progress.include_ai
                                                    && !progress.ai_model_label.is_empty(),
                                                |row| {
                                                    row.child(
                                                        div()
                                                            .px_1p5()
                                                            .py(px(2.))
                                                            .rounded(px(4.))
                                                            .bg(rgb(t.surface_subtle))
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.text_muted))
                                                            .child(progress.ai_model_label.clone()),
                                                    )
                                                },
                                            ),
                                    )
                                    .child(
                                        Button::new("取消审查")
                                            .kind(ButtonKind::Ghost)
                                            .size(ButtonSize::Small)
                                            .theme(theme)
                                            .render()
                                            .on_click(move |_, window, cx| {
                                                on_cancel(window, cx);
                                            }),
                                    ),
                            )
                            .child(Separator::horizontal().theme(theme).render())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(render_step(
                                        "diff",
                                        "1. 收集 Git Diff 变更",
                                        diff_detail,
                                        diff_done,
                                        diff_active,
                                    ))
                                    .child(render_step(
                                        "det",
                                        "2. Pattern / ast-grep 确定性扫描",
                                        det_detail,
                                        det_done,
                                        det_active,
                                    ))
                                    .when(progress.include_ai, |el| {
                                        el.child(render_step(
                                            "ai",
                                            "3. AI 语义规则审查",
                                            ai_detail,
                                            ai_done,
                                            ai_active,
                                        ))
                                    })
                                    .when(
                                        progress.include_ai && progress.ai_total > 0 && ai_active,
                                        |el| {
                                            el.child(
                                                div()
                                                    .pl(px(26.))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(4.))
                                                            .rounded_full()
                                                            .bg(rgb(t.accent_tint))
                                                            .child(
                                                                div()
                                                                    .h_full()
                                                                    .rounded_full()
                                                                    .bg(rgb(p.accent))
                                                                    .w(gpui::relative(
                                                                        ai_ratio.max(0.06),
                                                                    )),
                                                            ),
                                                    ),
                                            )
                                        },
                                    )
                                    .child(render_step(
                                        "save",
                                        if progress.include_ai {
                                            "4. 汇总与保存报告"
                                        } else {
                                            "3. 汇总与保存报告"
                                        },
                                        save_detail,
                                        save_done,
                                        save_active,
                                    )),
                            ),
                    ),
            )
    }
}
