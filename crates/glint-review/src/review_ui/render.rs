//! Presentation layer for `ReviewWorkspace` (L2).
//!
//! Built natively on `gpui_glint::components`:
//! `WorkspaceSlots`, `SegmentedControl`, `Switch`, `ToneBadge`, `CountBadge`,
//! `EmptyState`, `InlineBanner`, `Separator`, `Dialog`, `Button`, `IconButton`,
//! `ResizableDivider`, and `WorkspaceStatusBar`.

use super::render_findings::ReviewFindingsView;
use super::render_rules::ReviewRulesView;
use super::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, FontWeight, MouseButton, MouseMoveEvent, MouseUpEvent, Render, div, px, rgb,
};
use gpui_glint::components::{
    BadgeTone, Button, ButtonKind, ButtonSize, CountBadge, Icon, IconButton, ResizableDivider,
    SegmentOption, SegmentedControl, Separator, Switch, WorkspaceSlots, WorkspaceStatusBar,
};

impl ReviewWorkspace {
    pub(super) fn severity_tone(severity: Severity) -> BadgeTone {
        match severity {
            Severity::Error => BadgeTone::Danger,
            Severity::Warning => BadgeTone::Warning,
            Severity::Info => BadgeTone::Accent,
        }
    }

    pub(super) fn severity_dot_color(&self, severity: Severity, cx: &gpui::App) -> u32 {
        let t = self.theme(cx).tokens();
        match severity {
            Severity::Error => t.danger,
            Severity::Warning => t.warning,
            Severity::Info => t.accent,
        }
    }

    pub(super) fn engine_tone(engine: RuleEngine) -> BadgeTone {
        match engine {
            RuleEngine::Ai => BadgeTone::Accent,
            RuleEngine::Ast => BadgeTone::Success,
            RuleEngine::Pattern | RuleEngine::External => BadgeTone::Neutral,
        }
    }

    pub(super) fn scope_tone(scope: &RuleScope) -> BadgeTone {
        match scope {
            RuleScope::Project => BadgeTone::Success,
            RuleScope::Profile(_) => BadgeTone::Accent,
            RuleScope::Global | RuleScope::Builtin | RuleScope::Adhoc => BadgeTone::Neutral,
        }
    }

    fn workspace_status(&self, cx: &gpui::App) -> WorkspaceStatusBar {
        let p = self.theme(cx).palette();
        let repo_label = self
            .fingerprint
            .as_ref()
            .map(|fp| fp.display_name.clone())
            .unwrap_or_else(|| "未选择仓库".to_owned());
        let enabled_rules = self.rules.iter().filter(|r| r.enabled).count();
        let status_text = self
            .status_message
            .clone()
            .unwrap_or_else(|| "零侵入 · ~/.glint/review/".to_owned());

        let left = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::Shield.render(12.).text_color(rgb(p.accent)))
                    .child(repo_label),
            )
            .child(format!("规则 {enabled_rules}/{}", self.rules.len()))
            .child(status_text);

        let right = if let Some(report) = &self.report {
            let errs = report.count_by_severity(Severity::Error);
            let warns = report.count_by_severity(Severity::Warning);
            div().child(format!(
                "{} 个文件 · {} 错误 · {} 警告",
                report.scanned_files, errs, warns
            ))
        } else {
            div()
        };

        WorkspaceStatusBar::new(left, right)
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.theme(cx).palette();
        let weak = cx.entity().downgrade();
        let repo_name = self
            .fingerprint
            .as_ref()
            .map(|fp| fp.display_name.clone())
            .unwrap_or_else(|| "未选择仓库".to_owned());

        let tab_idx = match self.active_tab {
            ActiveTab::Findings => 0,
            ActiveTab::Rules => 1,
        };
        let target_idx = match self.target {
            ReviewTarget::WorkingTree => 0,
            ReviewTarget::Staged => 1,
            ReviewTarget::BranchDiff { .. } => 2,
        };

        let weak_tab = weak.clone();
        let tab_switch = SegmentedControl::new([
            SegmentOption::new("审查结果"),
            SegmentOption::new("规则库"),
        ])
        .id("review-top-tabs")
        .selected(tab_idx)
        .theme(self.theme(cx))
        .on_change(move |index, _, cx| {
            let _ = weak_tab.update(cx, |this, cx| {
                this.active_tab = if index == 0 {
                    ActiveTab::Findings
                } else {
                    ActiveTab::Rules
                };
                cx.notify();
            });
        })
        .render();

        let weak_target = weak.clone();
        let target_switch = SegmentedControl::new([
            SegmentOption::new("工作区"),
            SegmentOption::new("已暂存"),
            SegmentOption::new("对比 main"),
        ])
        .id("review-target-seg")
        .selected(target_idx)
        .theme(self.theme(cx))
        .on_change(move |index, _, cx| {
            let _ = weak_target.update(cx, |this, cx| {
                this.target = match index {
                    1 => ReviewTarget::Staged,
                    2 => ReviewTarget::BranchDiff {
                        base: "main".to_owned(),
                    },
                    _ => ReviewTarget::WorkingTree,
                };
                cx.notify();
            });
        })
        .render();

        let weak_ai = weak.clone();
        let ai_switch = Switch::new("AI")
            .checked(self.include_ai)
            .theme(self.theme(cx))
            .on_change(move |checked, _, cx| {
                let _ = weak_ai.update(cx, |this, cx| {
                    this.include_ai = checked;
                    cx.notify();
                });
            })
            .render();

        let run_label = if self.running {
            "审查中…"
        } else {
            "开始审查"
        };

        div()
            .w_full()
            .h_full()
            .px_3()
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
                    .child(Icon::Shield.render(14.).text_color(rgb(p.accent)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("代码审查"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(repo_name),
                    ),
            )
            .child(tab_switch)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .flex_shrink_0()
                    .child(target_switch)
                    .child(ai_switch)
                    .when(self.include_ai, |bar| {
                        let t = self.theme(cx).tokens();
                        let thinking_label = self.ai_config.thinking_label();
                        bar.child(self.ai_model_select.clone()).child(
                            div()
                                .id("review-top-thinking-pill")
                                .h(px(26.))
                                .px_2()
                                .rounded(px(6.))
                                .bg(rgb(t.surface_subtle))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| {
                                    s.bg(rgb(t.surface_hover)).text_color(rgb(p.text))
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cycle_ai_thinking(cx);
                                }))
                                .child(format!("思考: {thinking_label}")),
                        )
                    })
                    .child(
                        Button::new(run_label)
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .when(self.running, |b| b.disabled())
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_review(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let packs_count = self
            .binding
            .as_ref()
            .map(|b| b.rules.subscribed_packs.len())
            .unwrap_or(0);

        let mut list = div()
            .id("review-sidebar-scroll")
            .track_scroll(&self.sidebar_scroll)
            .size_full()
            .overflow_y_scroll()
            .px_2p5()
            .py_3()
            .flex()
            .flex_col()
            .gap_3();

        // Section 1: Target repository (flat, no nested card box)
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .px_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child("目标仓库"),
                        )
                        .child(
                            IconButton::new(Icon::Refresh, "切换或重新加载仓库")
                                .theme(self.theme(cx))
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_repo_input(cx);
                                })),
                        ),
                )
                .child(self.repo_input.clone())
                .when_some(self.fingerprint.as_ref(), |el, fp| {
                    el.child(
                        div()
                            .px_1()
                            .text_size(px(10.5))
                            .font_family("Menlo")
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(fp.key.clone()),
                    )
                }),
        );

        list = list.child(Separator::horizontal().theme(self.theme(cx)).render());

        // Section 2: Recent runs (flat selectable rows matching DbWorkspace / Skills)
        let mut runs_section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_muted))
                            .child("最近审查"),
                    )
                    .when(!self.recent_runs.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(p.text_muted))
                                .child(format!("{}", self.recent_runs.len())),
                        )
                    }),
            );

        if self.recent_runs.is_empty() {
            runs_section = runs_section.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child("暂无审查记录"),
            );
        } else {
            let active_run_id = self.report.as_ref().map(|r| r.run_id.as_str());
            for run in &self.recent_runs {
                let is_active = active_run_id == Some(run.run_id.as_str());
                let run_clone = run.clone();
                let err_count = run.count_by_severity(Severity::Error);
                let warn_count = run.count_by_severity(Severity::Warning);
                let dot_color = if err_count > 0 {
                    self.theme(cx).tokens().danger
                } else if warn_count > 0 {
                    self.theme(cx).tokens().warning
                } else {
                    self.theme(cx).tokens().success
                };
                let short_time = run
                    .created_at
                    .get(5..16)
                    .unwrap_or(&run.created_at)
                    .replace('T', " ");
                runs_section = runs_section.child(
                    div()
                        .id(SharedString::from(format!("review-run-{}", run.run_id)))
                        .px_2()
                        .py_1p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_pointer()
                        .when(is_active, |d| {
                            d.bg(rgb(p.accent_tint))
                                .text_color(rgb(p.accent))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(!is_active, |d| {
                            d.text_color(rgb(p.text))
                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_finding_id =
                                run_clone.findings.first().map(|f| f.id.clone());
                            this.report = Some(run_clone.clone());
                            this.active_tab = ActiveTab::Findings;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(6.))
                                        .h(px(6.))
                                        .rounded_full()
                                        .bg(rgb(dot_color))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .truncate()
                                                .child(run.target_label.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(rgb(p.text_muted))
                                                .child(short_time),
                                        ),
                                ),
                        )
                        .child(
                            CountBadge::new(run.findings.len().to_string())
                                .theme(self.theme(cx))
                                .render(),
                        ),
                );
            }
        }
        list = list.child(runs_section);

        list = list.child(Separator::horizontal().theme(self.theme(cx)).render());

        // Section 3: Secondary tools (clean flat action items opening proper Dialogs)
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .px_1()
                        .pb_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .child("扩展与同步"),
                )
                .child(
                    div()
                        .id("review-open-sarif-dialog")
                        .px_2()
                        .py_1p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_sarif_dialog(cx);
                        }))
                        .child(Icon::Shell.render(13.).text_color(rgb(p.text_muted)))
                        .child("外部扫描 / 导入 SARIF…"),
                )
                .child(
                    div()
                        .id("review-open-pack-dialog")
                        .px_2()
                        .py_1p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_pack_dialog(cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::GitBranch.render(13.).text_color(rgb(p.text_muted)))
                                .child("团队规则包订阅…"),
                        )
                        .when(packs_count > 0, |d| {
                            d.child(CountBadge::new(packs_count.to_string()).theme(self.theme(cx)).render())
                        }),
                ),
        );

        let islands = self.theme(cx).uses_floating_islands();
        div()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(p.surface)))
            .child(list)
    }

    fn render_main(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let islands = self.theme(cx).uses_floating_islands();
        let body = match self.active_tab {
            ActiveTab::Findings => ReviewFindingsView::new(cx.entity()).into_any_element(),
            ActiveTab::Rules => ReviewRulesView::new(cx.entity()).into_any_element(),
        };
        div()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(p.surface)))
            .child(body)
    }

}

impl Render for ReviewWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme(cx).palette();
        let sidebar = self.render_sidebar(cx);
        let resize_handle = ResizableDivider::horizontal("review-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(self.theme(cx))
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }));
        let content = self.render_main(cx);
        let status_bar = self.workspace_status(cx);

        let shell_view = if let Some(shell) = &self.shell {
            shell(WorkspaceSlots {
                topbar: self.render_topbar(cx),
                sidebar: sidebar.into_any_element(),
                content: content.into_any_element(),
                status_bar: Some(status_bar),
                sidebar_width: self.sidebar_width,
                sidebar_visible: true,
                sidebar_resize_handle: Some(resize_handle.into_any_element()),
                content_manages_islands: false,
                theme: self.theme(cx),
            })
        } else {
            let row = div()
                .flex_1()
                .w_full()
                .flex()
                .min_h_0()
                .min_w_0()
                .child(sidebar)
                .child(resize_handle)
                .child(content);
            let frame = div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .child(
                    div()
                        .w_full()
                        .h(px(42.))
                        .flex_shrink_0()
                        .bg(rgb(p.canvas))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(self.render_topbar(cx)),
                )
                .child(row);
            status_bar.below(frame, self.theme(cx)).into_any_element()
        };

        div()
            .relative()
            .size_full()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta = f32::from(event.position.x - start_x);
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.sidebar_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(shell_view)
            .children(self.rule_dialog.as_ref().map(|(d, _)| d.clone()))
            .children(self.sarif_dialog.as_ref().map(|(d, _)| d.clone()))
            .children(self.pack_dialog.as_ref().map(|(d, _)| d.clone()))
            .child(self.toasts.clone())
    }
}
