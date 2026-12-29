//! Compact docked bottom panel for `ReviewWorkspace`, styled to match
//! `glint-ide`'s bottom Git log panel (`project-bottom-git-log`) so code review
//! lives directly beneath the project editor.

use super::{ActiveTab, ReviewProgress, ReviewStage, ReviewWorkspace};
use crate::model::{ReviewTarget, RuleEngine, Severity};
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, CursorStyle, Entity, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, ScrollHandle,
    Subscription, Window, div, ease_out_quint, px, rgb,
};
use gpui_glint::components::{
    BadgeTone, Button, ButtonKind, ButtonSize, Icon, IconButton, IndeterminateProgressBar,
    IslandSurface, ShimmerText, ThemeSurfaceExt, island_corners,
};
use std::rc::Rc;
use std::time::Duration;

const PANEL_DEFAULT_HEIGHT: f32 = 300.;
const PANEL_MIN_HEIGHT: f32 = 200.;
const PANEL_MAX_HEIGHT: f32 = 600.;
const PANEL_DIVIDER_HEIGHT: f32 = 4.;

/// Host callbacks connecting the docked bottom review panel to the enclosing
/// Projects page and Workbench navigation.
#[derive(Clone)]
pub struct ReviewBottomPanelCallbacks {
    pub on_close: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_expand_full_page: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_switch_git_log: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_switch_terminal: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

/// Docked bottom Code Review panel backed by a shared `Entity<ReviewWorkspace>`.
pub struct ReviewBottomPanel {
    pub(super) workspace: Entity<ReviewWorkspace>,
    pub(super) callbacks: ReviewBottomPanelCallbacks,
    height: f32,
    resizing: Option<(Pixels, f32)>,
    sub_tab: ActiveTab,
    pub(super) list_scroll: ScrollHandle,
    pub(super) detail_scroll: ScrollHandle,
    pub(super) rules_scroll: ScrollHandle,
    pub(super) copied_count: Option<usize>,
    copied_reset_task: Option<gpui::Task<()>>,
    _sub: Subscription,
}

impl ReviewBottomPanel {
    pub fn new(
        workspace: Entity<ReviewWorkspace>,
        callbacks: ReviewBottomPanelCallbacks,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            callbacks,
            height: PANEL_DEFAULT_HEIGHT,
            resizing: None,
            sub_tab: ActiveTab::Findings,
            list_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            rules_scroll: ScrollHandle::new(),
            copied_count: None,
            copied_reset_task: None,
            _sub: sub,
        }
    }

    pub(super) fn copy_all_findings(&mut self, cx: &mut Context<Self>) {
        let count = self
            .workspace
            .update(cx, |w, cx| w.copy_filtered_findings(cx));
        if count > 0 {
            self.copied_count = Some(count);
            cx.notify();
            self.copied_reset_task = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = weak.update(cx, |this, cx| {
                    this.copied_count = None;
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn severity_dot_color(theme: gpui_glint::theme::ThemePreset, severity: Severity) -> u32 {
        let t = theme.tokens();
        match severity {
            Severity::Error => t.danger,
            Severity::Warning => t.warning,
            Severity::Info => t.accent,
        }
    }

    pub(super) fn severity_tone(severity: Severity) -> BadgeTone {
        match severity {
            Severity::Error => BadgeTone::Danger,
            Severity::Warning => BadgeTone::Warning,
            Severity::Info => BadgeTone::Accent,
        }
    }

    pub(super) fn engine_tone(engine: RuleEngine) -> BadgeTone {
        match engine {
            RuleEngine::Ai => BadgeTone::Accent,
            RuleEngine::Ast => BadgeTone::Success,
            RuleEngine::Pattern | RuleEngine::External => BadgeTone::Neutral,
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let ws = self.workspace.read(cx);
        let theme = ws.theme(cx);
        let t = theme.tokens();
        let (running, findings_count) = ws.status_summary();
        let include_ai = ws.include_ai;
        let ai_model_short = ws.active_ai_model_short_label();
        let ai_thinking_label = ws.ai_config.thinking_label();
        let target = ws.target.clone();
        let enabled_rules = ws.rules.iter().filter(|r| r.enabled).count();
        let total_rules = ws.rules.len();
        let sub_tab = self.sub_tab;
        let workspace = self.workspace.clone();

        let on_close = self.callbacks.on_close.clone();
        let on_expand = self.callbacks.on_expand_full_page.clone();
        let on_switch_git_log = self.callbacks.on_switch_git_log.clone();
        let on_switch_terminal = self.callbacks.on_switch_terminal.clone();

        let sep = || {
            div()
                .w(px(1.))
                .h(px(14.))
                .flex_shrink_0()
                .bg(rgb(t.border))
        };

        let target_pill = |id: &'static str, label: &'static str, candidate: ReviewTarget| {
            let active = target == candidate;
            let ws_ref = workspace.clone();
            div()
                .id(id)
                .h(px(20.))
                .px_1p5()
                .rounded(px(4.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(11.))
                .when(active, |el| {
                    el.bg(rgb(t.surface_subtle))
                        .text_color(rgb(t.text))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |el| {
                    el.text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                })
                .on_click(move |_, _, cx| {
                    ws_ref.update(cx, |w, cx| {
                        w.target = candidate.clone();
                        cx.notify();
                    });
                })
                .child(label)
        };

        div()
            .h(px(32.))
            .flex_shrink_0()
            .px_2p5()
            .flex()
            .items_center()
            .gap_1p5()
            .border_b_1()
            .border_color(rgb(t.border))
            // Active panel pill: 代码审查
            .child(
                div()
                    .h(px(22.))
                    .px_2()
                    .rounded(px(5.))
                    .bg(rgb(t.surface_subtle))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::Shield.render(12.).text_color(rgb(t.accent)))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child("代码审查"),
                    )
                    .when(running, |el| {
                        el.child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(t.accent)))
                    })
                    .when(!running && findings_count > 0, |el| {
                        el.child(
                            div()
                                .px_1()
                                .rounded(px(4.))
                                .bg(rgb(t.surface_hover))
                                .text_size(px(10.5))
                                .text_color(rgb(t.text_secondary))
                                .child(findings_count.to_string()),
                        )
                    }),
            )
            // Switch to Git log
            .when_some(on_switch_git_log, |bar, handler| {
                bar.child(
                    div()
                        .id("project-bottom-review-switch-git")
                        .h(px(22.))
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                        .on_click(move |_, window, cx| {
                            let h = handler.clone();
                            window.defer(cx, move |window, cx| h(window, cx));
                        })
                        .child(Icon::Workflow.render(12.))
                        .child(div().text_size(px(11.5)).child("Git 日志")),
                )
            })
            // Switch to Terminal
            .when_some(on_switch_terminal, |bar, handler| {
                bar.child(
                    div()
                        .id("project-bottom-review-switch-terminal")
                        .h(px(22.))
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                        .on_click(move |_, window, cx| {
                            let h = handler.clone();
                            window.defer(cx, move |window, cx| h(window, cx));
                        })
                        .child(Icon::Shell.render(12.))
                        .child(div().text_size(px(11.5)).child("终端")),
                )
            })
            .child(sep())
            // Compact sub-tabs: 结果 / 规则
            .child(
                div()
                    .id("bottom-review-subtab-findings")
                    .h(px(20.))
                    .px_1p5()
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(11.))
                    .when(sub_tab == ActiveTab::Findings, |el| {
                        el.bg(rgb(t.surface_hover))
                            .text_color(rgb(t.accent))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(sub_tab != ActiveTab::Findings, |el| {
                        el.text_color(rgb(t.text_muted))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sub_tab = ActiveTab::Findings;
                        cx.notify();
                    }))
                    .child("结果"),
            )
            .child(
                div()
                    .id("bottom-review-subtab-rules")
                    .h(px(20.))
                    .px_1p5()
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(11.))
                    .when(sub_tab == ActiveTab::Rules, |el| {
                        el.bg(rgb(t.surface_hover))
                            .text_color(rgb(t.accent))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(sub_tab != ActiveTab::Rules, |el| {
                        el.text_color(rgb(t.text_muted))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sub_tab = ActiveTab::Rules;
                        cx.notify();
                    }))
                    .child(format!("规则 ({enabled_rules}/{total_rules})")),
            )
            .child(div().flex_1())
            // Compact target selector
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(target_pill(
                        "bottom-review-target-worktree",
                        "工作区",
                        ReviewTarget::WorkingTree,
                    ))
                    .child(target_pill(
                        "bottom-review-target-staged",
                        "已暂存",
                        ReviewTarget::Staged,
                    ))
                    .child(target_pill(
                        "bottom-review-target-branch",
                        "对比 main",
                        ReviewTarget::BranchDiff {
                            base: "main".to_owned(),
                        },
                    )),
            )
            .child(sep())
            // Compact AI toggle pill
            .child({
                let ws_ref = workspace.clone();
                div()
                    .id("bottom-review-ai-toggle")
                    .h(px(20.))
                    .px_1p5()
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .text_size(px(11.))
                    .when(include_ai, |el| {
                        el.bg(rgb(t.surface_subtle))
                            .text_color(rgb(t.text))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!include_ai, |el| {
                        el.text_color(rgb(t.text_muted))
                            .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                    })
                    .on_click(move |_, _, cx| {
                        ws_ref.update(cx, |w, cx| {
                            w.include_ai = !w.include_ai;
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .w(px(6.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(rgb(if include_ai { t.success } else { t.border })),
                    )
                    .child("AI")
            })
            // Compact AI model & thinking pills (click to cycle)
            .when(include_ai, |bar| {
                let ws_model = workspace.clone();
                let ws_think = workspace.clone();
                bar.child(
                    div()
                        .id("bottom-review-ai-model")
                        .h(px(20.))
                        .px_1p5()
                        .max_w(px(132.))
                        .rounded(px(4.))
                        .bg(rgb(t.surface_subtle))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_secondary))
                        .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                        .on_click(move |_, _, cx| {
                            ws_model.update(cx, |w, cx| w.cycle_ai_model(cx));
                        })
                        .child(div().truncate().child(ai_model_short)),
                )
                .child(
                    div()
                        .id("bottom-review-ai-thinking")
                        .h(px(20.))
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(rgb(t.surface_subtle))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                        .on_click(move |_, _, cx| {
                            ws_think.update(cx, |w, cx| w.cycle_ai_thinking(cx));
                        })
                        .child(format!("思考:{ai_thinking_label}")),
                )
            })
            // Primary action: 开始审查 / 取消
            .child({
                let ws_ref = workspace.clone();
                if running {
                    Button::new("取消")
                        .kind(ButtonKind::Gray)
                        .size(ButtonSize::Compact)
                        .theme(theme)
                        .render()
                        .id("bottom-review-cancel")
                        .on_click(move |_, _, cx| {
                            ws_ref.update(cx, |w, cx| w.cancel_review(cx));
                        })
                } else {
                    Button::new("开始审查")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Compact)
                        .theme(theme)
                        .render()
                        .id("bottom-review-start")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sub_tab = ActiveTab::Findings;
                            ws_ref.update(cx, |w, cx| {
                                w.sync_active_project(cx);
                                w.start_review(cx);
                            });
                            cx.notify();
                        }))
                }
            })
            .child(
                IconButton::new(Icon::Expand, "在完整代码审查页打开")
                    .plain()
                    .theme(theme)
                    .render()
                    .on_click(move |_, window, cx| {
                        let h = on_expand.clone();
                        window.defer(cx, move |window, cx| h(window, cx));
                    }),
            )
            .child(
                IconButton::new(Icon::Close, "关闭底部代码审查")
                    .plain()
                    .theme(theme)
                    .render()
                    .debug_selector(|| "project-bottom-review-close".into())
                    .on_click(move |_, window, cx| {
                        let h = on_close.clone();
                        window.defer(cx, move |window, cx| h(window, cx));
                    }),
            )
    }

    pub(super) fn render_compact_progress(
        &self,
        progress: &ReviewProgress,
        theme: gpui_glint::theme::ThemePreset,
    ) -> AnyElement {
        let t = theme.tokens();
        let rank = |s: ReviewStage| match s {
            ReviewStage::CollectingDiff => 0u8,
            ReviewStage::PatternAndAst => 1,
            ReviewStage::AiSemantic => 2,
            ReviewStage::SavingReport => 3,
        };
        let cur = rank(progress.stage);

        let stage_headline = match progress.stage {
            ReviewStage::CollectingDiff => format!("正在收集 {} 变更…", progress.target_label),
            ReviewStage::PatternAndAst => {
                format!("Pattern & AST 静态扫描中（{} 个文件）…", progress.scanned_files)
            }
            ReviewStage::AiSemantic => {
                if progress.ai_in_flight > 1 {
                    format!(
                        "AI 并行审查中（{}/{} · {} 路并发）…",
                        progress.ai_completed, progress.ai_total, progress.ai_in_flight
                    )
                } else {
                    let current_idx = (progress.ai_completed + 1).min(progress.ai_total.max(1));
                    format!("AI 语义审查中（{}/{}）…", current_idx, progress.ai_total)
                }
            }
            ReviewStage::SavingReport => "正在汇总审查结果并写入本地记录…".to_owned(),
        };

        let render_step = |idx: u8, title: &'static str, detail: String| {
            let done = cur > idx;
            let active = cur == idx;
            let indicator = if done {
                Icon::CheckCircle
                    .render(13.)
                    .text_color(rgb(t.success))
                    .into_any_element()
            } else if active {
                div()
                    .w(px(7.))
                    .h(px(7.))
                    .rounded_full()
                    .bg(rgb(t.accent))
                    .into_any_element()
            } else {
                div()
                    .w(px(6.))
                    .h(px(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(t.border))
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(14.))
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(indicator),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(if active || done {
                            t.text
                        } else {
                            t.text_muted
                        }))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .truncate()
                        .child(detail),
                )
        };

        let s1_detail = if cur > 0 {
            format!("{} 个文件", progress.scanned_files)
        } else {
            progress.target_label.clone()
        };
        let s2_detail = if cur > 1 {
            format!(
                "Pattern {} · AST {}",
                progress.pattern_findings, progress.ast_findings
            )
        } else if cur == 1 {
            "匹配规则中…".to_owned()
        } else {
            "等待中".to_owned()
        };
        let s3_detail = if !progress.include_ai {
            "已关闭".to_owned()
        } else if cur > 2 {
            if progress.ai_cached > 0 {
                format!("{} 处发现 · 缓存 {}", progress.ai_findings, progress.ai_cached)
            } else {
                format!("{} 处发现", progress.ai_findings)
            }
        } else if cur == 2 {
            if progress.ai_cached > 0 {
                format!(
                    "{}/{} · 缓存 {} · {} 处发现",
                    progress.ai_completed,
                    progress.ai_total,
                    progress.ai_cached,
                    progress.ai_findings
                )
            } else {
                format!(
                    "{}/{} · {} 处发现",
                    progress.ai_completed, progress.ai_total, progress.ai_findings
                )
            }
        } else {
            "等待中".to_owned()
        };
        let s4_detail = if cur == 3 {
            "排序与入库中…".to_owned()
        } else {
            "等待中".to_owned()
        };

        let ai_pct = if progress.ai_total > 0 {
            (progress.ai_completed as f32 / progress.ai_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(IndeterminateProgressBar::new("bottom-review-top-progress").theme(theme))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(720.))
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Icon::Shield.render(14.).text_color(rgb(t.accent)))
                                    .child(
                                        ShimmerText::new("bottom-review-stage", stage_headline)
                                            .theme(theme),
                                    )
                                    .when(
                                        progress.include_ai && !progress.ai_model_label.is_empty(),
                                        |row| {
                                            row.child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded(px(4.))
                                                    .bg(rgb(t.surface_subtle))
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(t.text_muted))
                                                    .child(progress.ai_model_label.clone()),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_x_5()
                                    .gap_y_1p5()
                                    .child(render_step(0, "1. 收集变更", s1_detail))
                                    .child(render_step(1, "2. 静态扫描", s2_detail))
                                    .child(render_step(2, "3. AI 语义", s3_detail))
                                    .child(render_step(3, "4. 汇总入库", s4_detail)),
                            )
                            .when(
                                progress.stage == ReviewStage::AiSemantic && progress.ai_total > 0,
                                |col| {
                                    col.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(4.))
                                                    .rounded_full()
                                                    .overflow_hidden()
                                                    .bg(rgb(t.surface_subtle))
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(gpui::relative(ai_pct))
                                                            .rounded_full()
                                                            .bg(rgb(t.accent)),
                                                    ),
                                            )
                                            .when_some(
                                                progress.ai_current_file.clone(),
                                                |c, file| {
                                                    c.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(t.text_muted))
                                                            .truncate()
                                                            .child(format!("正在分析：{file}")),
                                                    )
                                                },
                                            ),
                                    )
                                },
                            ),
                    ),
            )
            .into_any_element()
    }

}

impl Render for ReviewBottomPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.workspace.read(cx).theme(cx);
        let t = theme.tokens();
        let islands = theme.uses_floating_islands();
        let panel_height = self.height;
        let dragging = self.resizing.is_some();

        let resize_handle = div()
            .id("project-bottom-review-resize")
            .debug_selector(|| "project-bottom-review-resize".into())
            .group("project-bottom-review-resize-group")
            .w_full()
            .h(px(if islands { 6. } else { PANEL_DIVIDER_HEIGHT }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::ResizeUpDown)
            .child(
                div()
                    .w_full()
                    .h(px(if dragging { 2. } else { 1. }))
                    .when(dragging, |el| el.bg(rgb(t.accent)))
                    .when(!dragging && !islands, |el| el.bg(rgb(t.border)))
                    .group_hover("project-bottom-review-resize-group", move |style| {
                        style.h(px(2.)).bg(rgb(t.accent))
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.resizing = Some((event.position.y, panel_height));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        let (outer_resize, inner_resize) = if islands {
            (Some(resize_handle), None)
        } else {
            (None, Some(resize_handle))
        };

        let body = match self.sub_tab {
            ActiveTab::Findings => self.render_findings_body(cx),
            ActiveTab::Rules => self.render_rules_body(cx),
        };

        let panel = div()
            .debug_selector(|| "project-bottom-review".into())
            .w_full()
            .h(px(panel_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(t.panel)))
            .children(inner_resize)
            .child(self.render_header(cx))
            .child(body);

        let animated = div()
            .w_full()
            .overflow_hidden()
            .flex_shrink_0()
            .child(panel)
            .with_animation(
                "project-bottom-review-enter",
                Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint()),
                move |view, progress| view.h(px(panel_height * progress)),
            );

        let card = div()
            .w_full()
            .when(islands, |el| {
                ThemeSurfaceExt::island_surface(el, theme, IslandSurface::Panel)
            })
            .child(animated)
            .when(islands, |el| el.child(island_corners(theme)));

        div()
            .w_full()
            .flex_shrink_0()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_h)) = this.resizing {
                    let delta = f32::from(start_y - event.position.y);
                    this.height = (start_h + delta).clamp(PANEL_MIN_HEIGHT, PANEL_MAX_HEIGHT);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.resizing.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .children(outer_resize)
            .child(card)
    }
}
