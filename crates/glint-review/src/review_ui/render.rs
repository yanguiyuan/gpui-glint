//! Studio-grade GPUI layout & visual presentation for `ReviewWorkspace` (L2).
//!
//! Organizes the workspace around:
//! - A native workbench Topbar (repo badge, segmented view tabs, diff target, primary CTA)
//! - A calm Context Sidebar (repo binding, external SARIF/linter triggers, recent SQLite runs)
//! - A bounded-width (`max_w = 1140px`) main canvas with KPI summary cards, semantic color
//!   accent stripes, filterable findings/rules, and a native `WorkspaceStatusBar`.

use super::{ActiveTab, ReviewEvent, ReviewWorkspace, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};
use crate::model::{ReviewFinding, ReviewRule, ReviewTarget, RuleEngine, RuleScope, Severity};
use crate::sarif::ExternalScannerPreset;
use gpui::{Context, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Checkbox, Icon, IconButton, ResizableDivider, RoundedCard,
    WorkspaceSlots, WorkspaceStatusBar,
};
use gpui_glint::theme::ThemePreset;

fn tinted_badge(
    label: impl Into<SharedString>,
    bg: u32,
    fg: u32,
    border: Option<u32>,
) -> gpui::Div {
    let mut el = div()
        .px(px(7.))
        .py(px(1.5))
        .rounded(px(5.))
        .bg(rgb(bg))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .whitespace_nowrap();
    if let Some(b) = border {
        el = el.border_1().border_color(rgb(b));
    }
    el.child(label.into())
}

fn severity_colors(sev: Severity, theme: ThemePreset) -> (u32, u32) {
    let t = theme.tokens();
    match sev {
        Severity::Error => (t.danger_tint, t.danger),
        Severity::Warning => (t.warning_tint, t.warning),
        Severity::Info => (t.accent_tint, t.accent),
    }
}

fn engine_badge(engine: RuleEngine, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    match engine {
        RuleEngine::Ast => tinted_badge("AST", t.accent_tint, t.accent, None),
        RuleEngine::Ai => tinted_badge("AI 语义", t.success_tint, t.success, None),
        RuleEngine::External => tinted_badge("SARIF", t.warning_tint, t.warning, None),
        RuleEngine::Pattern => tinted_badge("Pattern", t.surface_subtle, t.text_secondary, Some(t.border_subtle)),
    }
}

fn scope_badge(scope: &RuleScope, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    match scope {
        RuleScope::Project => tinted_badge("项目级", t.accent_tint, t.accent, None),
        RuleScope::Profile(name) => {
            tinted_badge(format!("订阅:{name}"), t.warning_tint, t.warning, None)
        }
        RuleScope::Global => tinted_badge("全局", t.surface_subtle, t.text_secondary, Some(t.border_subtle)),
        RuleScope::Builtin => tinted_badge("内置", t.surface_subtle, t.text_muted, Some(t.border_subtle)),
        RuleScope::Adhoc => tinted_badge("临时", t.surface_subtle, t.text_muted, None),
    }
}

fn severity_badge(sev: Severity, theme: ThemePreset) -> gpui::Div {
    let (bg, fg) = severity_colors(sev, theme);
    tinted_badge(sev.label(), bg, fg, None)
}

fn section_label(label: &'static str, theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(t.text_muted))
        .child(label)
}

impl ReviewWorkspace {
    fn repo_display_name(&self) -> String {
        self.repo_root
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未选择仓库".to_owned())
    }

    fn render_topbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let finding_count = self.report.as_ref().map_or(0, |r| r.findings.len());
        let enabled_rules = self.rules.iter().filter(|r| r.enabled).count();
        let total_rules = self.rules.len();
        let repo_name = self.repo_display_name();
        let has_repo = self.repo_root.is_some();

        let tab_pill = |id: &'static str,
                        label: &'static str,
                        badge: String,
                        active: bool,
                        target: ActiveTab| {
            div()
                .id(id)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1p5()
                .bg(if active { rgb(t.surface) } else { rgb(t.surface_subtle) })
                .when(active, |el| el.border_1().border_color(rgb(t.border)))
                .hover(|s| s.bg(rgb(t.surface_hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_tab = target;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(rgb(if active { t.text } else { t.text_secondary }))
                        .child(label),
                )
                .child(
                    div()
                        .px(px(5.))
                        .py(px(0.5))
                        .rounded(px(4.))
                        .bg(rgb(if active { t.accent_tint } else { t.surface_muted }))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(if active { t.accent } else { t.text_muted }))
                        .child(badge),
                )
        };

        let target_pill = |id: &'static str, label: &'static str, active: bool, target: ReviewTarget| {
            div()
                .id(id)
                .px(px(8.))
                .py(px(3.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_xs()
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .bg(if active { rgb(t.surface) } else { rgb(t.surface_subtle) })
                .when(active, |el| el.border_1().border_color(rgb(t.border)))
                .text_color(rgb(if active { t.text } else { t.text_muted }))
                .hover(|s| s.text_color(rgb(t.text)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.target = target.clone();
                    cx.notify();
                }))
                .child(label)
        };

        let mut run_btn = Button::new(if self.running {
            "审查中..."
        } else {
            "开始审查"
        })
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Small)
        .theme(self.theme);
        if self.running {
            run_btn = run_btn.disabled();
        }

        let ai_active = self.include_ai;

        div()
            .w_full()
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            // Left: Brand + active repo context
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded(px(6.))
                            .bg(rgb(t.accent_tint))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::Shield.render(14.).text_color(rgb(t.accent))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text))
                            .whitespace_nowrap()
                            .child("代码审查"),
                    )
                    .child(div().text_xs().text_color(rgb(t.border_strong)).child("/"))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if has_repo { t.text_secondary } else { t.text_muted }))
                            .truncate()
                            .child(repo_name),
                    )
                    .when(has_repo, |el| {
                        el.child(tinted_badge("零侵入", t.success_tint, t.success, None))
                    }),
            )
            // Center: Segmented Tab Switcher
            .child(
                div()
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(t.surface_subtle))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(tab_pill(
                        "topbar-tab-findings",
                        "审查结果",
                        finding_count.to_string(),
                        self.active_tab == ActiveTab::Findings,
                        ActiveTab::Findings,
                    ))
                    .child(tab_pill(
                        "topbar-tab-rules",
                        "规则库",
                        format!("{enabled_rules}/{total_rules}"),
                        self.active_tab == ActiveTab::Rules,
                        ActiveTab::Rules,
                    )),
            )
            // Right: Scope segmented control + AI toggle + Run CTA
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .p(px(2.))
                            .rounded(px(7.))
                            .bg(rgb(t.surface_subtle))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(target_pill(
                                "topbar-target-wt",
                                "工作区",
                                self.target == ReviewTarget::WorkingTree,
                                ReviewTarget::WorkingTree,
                            ))
                            .child(target_pill(
                                "topbar-target-staged",
                                "已暂存",
                                self.target == ReviewTarget::Staged,
                                ReviewTarget::Staged,
                            ))
                            .child(target_pill(
                                "topbar-target-main",
                                "对比 main",
                                matches!(&self.target, ReviewTarget::BranchDiff { base } if base == "main"),
                                ReviewTarget::BranchDiff {
                                    base: "main".into(),
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("topbar-toggle-ai")
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .bg(if ai_active {
                                rgb(t.accent_tint)
                            } else {
                                rgb(t.surface_subtle)
                            })
                            .border_1()
                            .border_color(if ai_active {
                                rgb(t.accent_border)
                            } else {
                                rgb(t.border_subtle)
                            })
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if ai_active { t.accent } else { t.text_muted }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.include_ai = !this.include_ai;
                                cx.notify();
                            }))
                            .child(Icon::Sparkles.render(12.).text_color(rgb(if ai_active {
                                t.accent
                            } else {
                                t.text_muted
                            })))
                            .child("AI 语义"),
                    )
                    .child(
                        run_btn
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_review(cx);
                            })),
                    ),
            )
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let fp_key = self
            .fingerprint
            .as_ref()
            .map(|fp| fp.key.clone())
            .unwrap_or_else(|| "未绑定".to_owned());

        let preset_chip = |id: &'static str, label: &'static str, preset: ExternalScannerPreset| {
            div()
                .id(id)
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.border_subtle))
                .hover(|s| s.bg(rgb(t.surface_hover)).border_color(rgb(t.border)))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.text_secondary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_external_preset(preset, cx);
                }))
                .child(label)
        };

        div()
            .id("review-sidebar-scroll")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(t.panel))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .p_3()
            .gap_3()
            // Card 1: Target Repository (Zero-intrusion)
            .child(
                div()
                    .p_3()
                    .rounded(px(10.))
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_label("目标仓库", self.theme))
                            .child(tinted_badge("零侵入外置", t.success_tint, t.success, None)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(self.repo_input.clone()))
                            .child(
                                IconButton::new(Icon::Refresh, "加载仓库")
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_repo_input(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(3.))
                            .rounded(px(5.))
                            .bg(rgb(t.surface_subtle))
                            .text_size(px(10.5))
                            .text_color(rgb(t.text_muted))
                            .truncate()
                            .child(format!("指纹键：{fp_key}")),
                    ),
            )
            // Card 2: External Scanners & SARIF 2.1.0 Import
            .child(
                div()
                    .p_3()
                    .rounded(px(10.))
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_label("外部扫描 / SARIF", self.theme))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(t.text_muted))
                                    .child("按 Diff 过滤"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .child(preset_chip(
                                "preset-clippy",
                                "clippy",
                                ExternalScannerPreset::CargoClippy,
                            ))
                            .child(preset_chip(
                                "preset-golangci",
                                "golangci-lint",
                                ExternalScannerPreset::GolangciLint,
                            ))
                            .child(preset_chip(
                                "preset-semgrep",
                                "semgrep",
                                ExternalScannerPreset::Semgrep,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(self.sarif_input.clone()))
                            .child(
                                Button::new("导入")
                                    .kind(ButtonKind::Gray)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.import_sarif_from_input(cx);
                                    })),
                            ),
                    ),
            )
            // Section 3: Recent SQLite Runs
            .child(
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
                            .child(section_label("最近审查记录", self.theme))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(t.text_muted))
                                    .child(format!("{} 条", self.recent_runs.len())),
                            ),
                    )
                    .when(self.recent_runs.is_empty(), |el| {
                        el.child(
                            div()
                                .px_2()
                                .py_3()
                                .rounded(px(8.))
                                .bg(rgb(t.surface_subtle))
                                .text_xs()
                                .text_color(rgb(t.text_muted))
                                .child("暂无历史记录，点击右上角「开始审查」生成首份报告。"),
                        )
                    })
                    .when(!self.recent_runs.is_empty(), |mut el| {
                        for (idx, run) in self.recent_runs.clone().into_iter().enumerate() {
                            let active_run = self
                                .report
                                .as_ref()
                                .is_some_and(|r| r.run_id == run.run_id);
                            let run_clone = run.clone();
                            let short_time = run
                                .created_at
                                .get(5..16)
                                .unwrap_or(run.created_at.as_str())
                                .replace('T', " ");
                            let err_cnt = run.count_by_severity(Severity::Error);
                            let dot_color = if err_cnt > 0 {
                                t.danger
                            } else if !run.findings.is_empty() {
                                t.warning
                            } else {
                                t.success
                            };
                            el = el.child(
                                div()
                                    .id(("review-history-run", idx))
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .bg(if active_run {
                                        rgb(t.surface)
                                    } else {
                                        rgb(t.panel)
                                    })
                                    .when(active_run, |d| {
                                        d.border_1().border_color(rgb(t.border))
                                    })
                                    .hover(|s| s.bg(rgb(t.surface_hover)))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .on_click(cx.listener(move |this, _, _, cx| {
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
                                                    .w(px(7.))
                                                    .h(px(7.))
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
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(t.text))
                                                            .truncate()
                                                            .child(run.target_label.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(rgb(t.text_muted))
                                                            .child(short_time),
                                                    ),
                                            ),
                                    )
                                    .child(tinted_badge(
                                        run.findings.len().to_string(),
                                        t.surface_subtle,
                                        t.text_secondary,
                                        None,
                                    )),
                            );
                        }
                        el
                    }),
            )
    }

    fn render_kpi_card(
        &self,
        label: &'static str,
        value: String,
        sub: String,
        accent_bg: u32,
        accent_fg: u32,
    ) -> gpui::Div {
        let t = self.theme.tokens();
        div()
            .flex_1()
            .min_w(px(140.))
            .p_3()
            .rounded(px(10.))
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child(label),
                    )
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(rgb(accent_fg)),
                    ),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(accent_fg))
                    .child(value),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(accent_bg))
                    .truncate()
                    .child(sub),
            )
    }

    fn render_findings_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let mut container = div()
            .w_full()
            .max_w(px(1140.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_4();

        let Some(report) = self.report.clone() else {
            let mut cta = Button::new(if self.running {
                "正在审查..."
            } else {
                "开始代码审查"
            })
            .kind(ButtonKind::Primary)
            .theme(self.theme);
            if self.running {
                cta = cta.disabled();
            }

            return container.child(
                div()
                    .mt_8()
                    .p_8()
                    .rounded(px(14.))
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .w(px(48.))
                            .h(px(48.))
                            .rounded(px(12.))
                            .bg(rgb(t.accent_tint))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::Shield.render(24.).text_color(rgb(t.accent))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(t.text))
                                    .child("本地优先 · 零侵入混合代码审查"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.text_muted))
                                    .child("结合确定性 Pattern / ast-grep AST / AI 语义规则与 SARIF 2.1.0 导入，仅聚焦当前 Git Diff 变更行。"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_2()
                            .child(tinted_badge(
                                "零侵入外置 ~/.glint/review/",
                                t.success_tint,
                                t.success,
                                None,
                            ))
                            .child(tinted_badge(
                                "Pattern · AST · AI 三引擎",
                                t.accent_tint,
                                t.accent,
                                None,
                            ))
                            .child(tinted_badge(
                                "Clippy / golangci-lint / Semgrep",
                                t.warning_tint,
                                t.warning,
                                None,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(cta.render().on_click(cx.listener(|this, _, _, cx| {
                                this.start_review(cx);
                            })))
                            .child(
                                Button::new("管理规则库")
                                    .kind(ButtonKind::Gray)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = ActiveTab::Rules;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        };

        let err_count = report.count_by_severity(Severity::Error);
        let warn_count = report.count_by_severity(Severity::Warning);
        let info_count = report.count_by_severity(Severity::Info);

        // KPI Summary Row
        let coverage_sub = format!(
            "Pattern {} · AST {} · AI {}{}",
            report.applied_pattern_rules,
            report.applied_ast_rules,
            report.applied_ai_rules,
            report
                .ai_model_used
                .as_deref()
                .map(|m| format!(" · {m}"))
                .unwrap_or_default()
        );
        container = container.child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(self.render_kpi_card(
                    "阻断错误 (Error)",
                    err_count.to_string(),
                    if err_count > 0 {
                        "建议合并前修复".into()
                    } else {
                        "无阻断问题".into()
                    },
                    if err_count > 0 {
                        t.danger_tint
                    } else {
                        t.surface_subtle
                    },
                    if err_count > 0 {
                        t.danger
                    } else {
                        t.text_secondary
                    },
                ))
                .child(self.render_kpi_card(
                    "警告建议 (Warning)",
                    warn_count.to_string(),
                    if warn_count > 0 {
                        "潜在可靠性或边界风险".into()
                    } else {
                        "无警告项".into()
                    },
                    if warn_count > 0 {
                        t.warning_tint
                    } else {
                        t.surface_subtle
                    },
                    if warn_count > 0 {
                        t.warning
                    } else {
                        t.text_secondary
                    },
                ))
                .child(self.render_kpi_card(
                    "优化提示 (Info)",
                    info_count.to_string(),
                    "可维护性与代码整洁".into(),
                    t.accent_tint,
                    t.accent,
                ))
                .child(self.render_kpi_card(
                    "扫描覆盖",
                    format!("{} 文件", report.scanned_files),
                    coverage_sub,
                    t.surface_subtle,
                    t.text,
                )),
        );

        // Notices (AST / AI)
        if let Some(ast_notice) = &report.ast_notice {
            container = container.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgb(t.warning_tint))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_xs()
                    .text_color(rgb(t.warning))
                    .child(format!("AST 通道提示：{ast_notice}")),
            );
        }
        if let Some(ai_err) = &report.ai_error {
            container = container.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgb(t.danger_tint))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_xs()
                    .text_color(rgb(t.danger))
                    .child(format!("AI 通道提示：{ai_err}")),
            );
        }

        // Filter Toolbar
        let sev_chip = |id: &'static str, label: String, target_sev: Option<Severity>| {
            let active = self.severity_filter == target_sev;
            div()
                .id(id)
                .px(px(9.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_xs()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(if active {
                    rgb(t.accent)
                } else {
                    rgb(t.surface)
                })
                .when(!active, |el| el.border_1().border_color(rgb(t.border_subtle)))
                .text_color(rgb(if active {
                    t.text_on_accent
                } else {
                    t.text_secondary
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.severity_filter = target_sev;
                    cx.notify();
                }))
                .child(label)
        };

        let eng_chip = |id: &'static str, label: &'static str, target_eng: Option<RuleEngine>| {
            let active = self.finding_engine_filter == target_eng;
            div()
                .id(id)
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_xs()
                .bg(if active {
                    rgb(t.accent_tint)
                } else {
                    rgb(t.surface_subtle)
                })
                .when(active, |el| el.border_1().border_color(rgb(t.accent_border)))
                .text_color(rgb(if active {
                    t.accent
                } else {
                    t.text_muted
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.finding_engine_filter = target_eng;
                    cx.notify();
                }))
                .child(label)
        };

        container = container.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(sev_chip(
                            "sev-all",
                            format!("全部 ({})", report.findings.len()),
                            None,
                        ))
                        .child(sev_chip(
                            "sev-err",
                            format!("Error ({err_count})"),
                            Some(Severity::Error),
                        ))
                        .child(sev_chip(
                            "sev-warn",
                            format!("Warning ({warn_count})"),
                            Some(Severity::Warning),
                        ))
                        .child(sev_chip(
                            "sev-info",
                            format!("Info ({info_count})"),
                            Some(Severity::Info),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(eng_chip("feng-all", "全部引擎", None))
                        .child(eng_chip("feng-pat", "Pattern", Some(RuleEngine::Pattern)))
                        .child(eng_chip("feng-ast", "AST", Some(RuleEngine::Ast)))
                        .child(eng_chip("feng-ai", "AI", Some(RuleEngine::Ai)))
                        .child(eng_chip("feng-ext", "SARIF", Some(RuleEngine::External))),
                ),
        );

        let visible: Vec<ReviewFinding> = report
            .findings
            .into_iter()
            .filter(|f| self.severity_filter.is_none_or(|s| f.severity == s))
            .filter(|f| self.finding_engine_filter.is_none_or(|e| f.engine == e))
            .collect();

        if visible.is_empty() {
            return container.child(
                div()
                    .p_8()
                    .rounded(px(12.))
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child("当前筛选条件下未发现代码问题"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child("所有已启用的规则均已检查通过，可放心继续开发或提交。"),
                    ),
            );
        }

        for (idx, finding) in visible.into_iter().enumerate() {
            let f_open = finding.clone();
            let f_open_btn = finding.clone();
            let f_agent = finding.clone();
            let f_dismiss = finding.clone();
            let f_learn = finding.clone();
            let is_ai_finding = finding.engine == RuleEngine::Ai;
            let (_, stripe_color) = severity_colors(finding.severity, self.theme);

            let mut body = div()
                .flex_1()
                .min_w_0()
                .p_3p5()
                .flex()
                .flex_col()
                .gap_2()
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
                                .child(severity_badge(finding.severity, self.theme))
                                .child(engine_badge(finding.engine, self.theme))
                                .child(
                                    div()
                                        .id(("review-finding-loc", idx))
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.text))
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(rgb(t.accent)))
                                        .truncate()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(root) = this.repo_root.clone() {
                                                cx.emit(ReviewEvent::OpenFileAtLine {
                                                    repo_root: root,
                                                    rel_path: f_open.file_path.clone(),
                                                    line: f_open.line,
                                                });
                                            }
                                        }))
                                        .child(format!("{}:{}", finding.file_path, finding.line)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(t.text_muted))
                                        .truncate()
                                        .child(finding.rule_id.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("定位代码")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(root) = this.repo_root.clone() {
                                                cx.emit(ReviewEvent::OpenFileAtLine {
                                                    repo_root: root,
                                                    rel_path: f_open_btn.file_path.clone(),
                                                    line: f_open_btn.line,
                                                });
                                            }
                                        })),
                                )
                                .child(
                                    Button::new("交给 Agent 修复")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.send_finding_to_agent(&f_agent, window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("标记误报")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.dismiss_finding(&f_dismiss, cx);
                                        })),
                                )
                                .when(is_ai_finding, |el| {
                                    el.child(
                                        Button::new("误报并回写规则")
                                            .kind(ButtonKind::Ghost)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.dismiss_finding_and_learn(&f_learn, cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(t.text))
                        .child(finding.message.clone()),
                );

            if let Some(snippet) = &finding.code_snippet {
                body = body.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(rgb(t.surface_subtle))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .flex_shrink_0()
                                .child(format!("L{}", finding.line)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text))
                                .truncate()
                                .child(snippet.clone()),
                        ),
                );
            }
            if let Some(sug) = &finding.suggestion {
                body = body.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(rgb(t.accent_tint))
                        .text_xs()
                        .text_color(rgb(t.accent))
                        .child(format!("修复建议：{sug}")),
                );
            }

            container = container.child(
                div()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .child(div().w(px(3.5)).bg(rgb(stripe_color)).flex_shrink_0())
                    .child(body),
            );
        }

        container
    }

    fn render_rules_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let mut container = div()
            .w_full()
            .max_w(px(1140.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_4();

        // Page Header
        container = container.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child("规则库管理"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_muted))
                                .child(format!(
                                    "四层零侵入优先级：项目级 > 团队订阅 > 用户全局 > 内置  ·  存储目录：{}",
                                    gpui_glint::paths::display_path(self.store.root())
                                )),
                        ),
                )
                .child(
                    Button::new("+ 新增规则")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_rule_form(cx);
                        })),
                ),
        );

        // Team Rule Pack Subscription Bar
        let subscribed_packs = self
            .binding
            .as_ref()
            .map(|b| b.rules.subscribed_packs.clone())
            .unwrap_or_default();
        let mut pack_card = div()
            .p_3()
            .rounded(px(10.))
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text))
                            .whitespace_nowrap()
                            .child("团队规则包（Git）"),
                    )
                    .child(div().flex_1().min_w_0().child(self.pack_url_input.clone()))
                    .child(
                        Button::new(if self.pack_syncing {
                            "同步中..."
                        } else {
                            "订阅规则包"
                        })
                        .kind(ButtonKind::Gray)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.subscribe_pack_from_input(cx);
                        })),
                    ),
            );
        if !subscribed_packs.is_empty() {
            let mut list = div().flex().flex_wrap().gap_2();
            for pack_name in subscribed_packs {
                let sync_name = pack_name.clone();
                let unsub_name = pack_name.clone();
                list = list.child(
                    div()
                        .px_2p5()
                        .py_1()
                        .rounded(px(6.))
                        .bg(rgb(t.surface_subtle))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(t.text))
                                .child(pack_name),
                        )
                        .child(
                            Button::new("同步")
                                .kind(ButtonKind::Ghost)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.sync_subscribed_pack(sync_name.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new("取消")
                                .kind(ButtonKind::Ghost)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.unsubscribe_pack(&unsub_name, cx);
                                })),
                        ),
                );
            }
            pack_card = pack_card.child(list);
        }
        container = container.child(pack_card);

        // Rule Editor / AI Wizard Card
        if let Some(draft) = &self.new_rule_draft {
            let ai_prompt_entry = draft.ai_prompt.clone();
            let ai_generating = draft.ai_generating;
            let id_entry = draft.id.clone();
            let title_entry = draft.title.clone();
            let paths_entry = draft.paths.clone();
            let content_entry = draft.content.clone();
            let cur_engine = draft.engine;
            let cur_sev = draft.severity;
            let cur_proj = draft.scope_project;
            let err_msg = draft.error.clone();

            let mut form = div()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text))
                                .child("新增 / 编辑规则"),
                        )
                        .child(tinted_badge("实时落盘 ~/.glint/review/", t.success_tint, t.success, None)),
                )
                // AI Rule Wizard highlight strip
                .child(
                    div()
                        .p_2p5()
                        .rounded(px(8.))
                        .bg(rgb(t.accent_tint))
                        .border_1()
                        .border_color(rgb(t.accent_border))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::Sparkles.render(14.).text_color(rgb(t.accent)))
                        .child(div().flex_1().min_w_0().child(ai_prompt_entry))
                        .child(
                            Button::new(if ai_generating {
                                "AI 生成中..."
                            } else {
                                "AI 生成规则"
                            })
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.generate_rule_with_ai(cx);
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(id_entry))
                        .child(div().flex_1().child(title_entry)),
                )
                .child(paths_entry)
                .child(content_entry)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new(match cur_engine {
                                RuleEngine::Pattern => "引擎：Pattern（正则）",
                                RuleEngine::Ast => "引擎：AST（ast-grep YAML）",
                                RuleEngine::Ai | RuleEngine::External => "引擎：AI（语义审查）",
                            })
                            .kind(ButtonKind::Gray)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.new_rule_draft {
                                    d.engine = match d.engine {
                                        RuleEngine::Pattern => RuleEngine::Ast,
                                        RuleEngine::Ast => RuleEngine::Ai,
                                        RuleEngine::Ai | RuleEngine::External => {
                                            RuleEngine::Pattern
                                        }
                                    };
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            Button::new(format!("严重度：{}", cur_sev.label()))
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(d) = &mut this.new_rule_draft {
                                        d.severity = match d.severity {
                                            Severity::Error => Severity::Warning,
                                            Severity::Warning => Severity::Info,
                                            Severity::Info => Severity::Error,
                                        };
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(if cur_proj {
                                "作用域：当前项目（零侵入）"
                            } else {
                                "作用域：用户全局"
                            })
                            .kind(ButtonKind::Gray)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.new_rule_draft {
                                    d.scope_project = !d.scope_project;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .gap_2()
                                .child(
                                    Button::new("取消")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.new_rule_draft = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("保存规则")
                                        .kind(ButtonKind::Primary)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_new_rule(cx);
                                        })),
                                ),
                        ),
                );
            if let Some(err) = err_msg {
                form = form.child(div().text_xs().text_color(rgb(t.danger)).child(err));
            }
            container = container.child(RoundedCard::new().theme(self.theme).child(form));
        }

        // Rule Search & Engine Filter Toolbar
        let rule_eng_chip = |id: &'static str, label: &'static str, eng: Option<RuleEngine>| {
            let active = self.rule_engine_filter == eng;
            div()
                .id(id)
                .px(px(9.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_xs()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(if active {
                    rgb(t.accent_tint)
                } else {
                    rgb(t.surface)
                })
                .border_1()
                .border_color(if active {
                    rgb(t.accent_border)
                } else {
                    rgb(t.border_subtle)
                })
                .text_color(rgb(if active {
                    t.accent
                } else {
                    t.text_secondary
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rule_engine_filter = eng;
                    cx.notify();
                }))
                .child(label)
        };

        container = container.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w(px(220.)).child(self.rule_search_input.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(rule_eng_chip("reng-all", "全部", None))
                        .child(rule_eng_chip("reng-pat", "Pattern", Some(RuleEngine::Pattern)))
                        .child(rule_eng_chip("reng-ast", "AST", Some(RuleEngine::Ast)))
                        .child(rule_eng_chip("reng-ai", "AI 语义", Some(RuleEngine::Ai))),
                ),
        );

        let search_q = self
            .rule_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let filtered_rules: Vec<ReviewRule> = self
            .rules
            .iter()
            .filter(|r| self.rule_engine_filter.is_none_or(|e| r.engine == e))
            .filter(|r| {
                if search_q.is_empty() {
                    return true;
                }
                r.id.to_ascii_lowercase().contains(&search_q)
                    || r.title.to_ascii_lowercase().contains(&search_q)
                    || r.message.to_ascii_lowercase().contains(&search_q)
                    || r.paths
                        .iter()
                        .any(|p| p.to_ascii_lowercase().contains(&search_q))
            })
            .cloned()
            .collect();

        if filtered_rules.is_empty() {
            return container.child(
                div()
                    .p_6()
                    .rounded(px(10.))
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_xs()
                    .text_color(rgb(t.text_muted))
                    .child("没有匹配当前搜索或引擎筛选条件的规则。"),
            );
        }

        for rule in filtered_rules {
            let rule_id = rule.id.clone();
            let rule_for_edit = rule.clone();
            let rule_for_delete = rule.clone();
            let can_delete = !matches!(rule.scope, RuleScope::Builtin | RuleScope::Adhoc)
                && rule.source_path.is_some();
            let weak_rule = cx.entity().downgrade();
            let metrics = self.metrics.get(&rule.id).cloned().unwrap_or_default();
            let (_, stripe_color) = severity_colors(rule.severity, self.theme);
            let stripe = if rule.enabled {
                stripe_color
            } else {
                t.border
            };

            let mut path_pills = div().flex().flex_wrap().items_center().gap_1();
            if rule.paths.is_empty() {
                path_pills = path_pills.child(tinted_badge(
                    "**/*",
                    t.surface_subtle,
                    t.text_muted,
                    None,
                ));
            } else {
                for p in rule.paths.iter().take(4) {
                    path_pills = path_pills.child(tinted_badge(
                        p.clone(),
                        t.surface_subtle,
                        t.text_muted,
                        None,
                    ));
                }
                if rule.paths.len() > 4 {
                    path_pills = path_pills.child(tinted_badge(
                        format!("+{}", rule.paths.len() - 4),
                        t.surface_subtle,
                        t.text_muted,
                        None,
                    ));
                }
            }

            let mut card_content = div()
                .flex_1()
                .min_w_0()
                .p_3()
                .flex()
                .flex_col()
                .gap_1p5()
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
                                    Checkbox::new(rule.title.clone())
                                        .checked(rule.enabled)
                                        .theme(self.theme)
                                        .on_change(move |checked, _, cx| {
                                            let _ = weak_rule.update(cx, |this, cx| {
                                                this.toggle_rule(&rule_id, checked, cx);
                                            });
                                        })
                                        .render(),
                                )
                                .child(severity_badge(rule.severity, self.theme))
                                .child(engine_badge(rule.engine, self.theme))
                                .child(scope_badge(&rule.scope, self.theme)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(t.text_muted))
                                        .child(format!(
                                            "命中 {} · 采纳 {} · 误报 {}",
                                            metrics.hits, metrics.accepted, metrics.dismissed
                                        )),
                                )
                                .child(
                                    Button::new("编辑")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_edit_rule_form(&rule_for_edit, cx);
                                        })),
                                )
                                .when(can_delete, |el| {
                                    el.child(
                                        Button::new("删除")
                                            .kind(ButtonKind::Ghost)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.delete_rule(&rule_for_delete, cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .pl(px(22.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(rule.id.clone()),
                        )
                        .child(path_pills),
                );

            if !rule.message.trim().is_empty() && rule.message.trim() != rule.title.trim() {
                card_content = card_content.child(
                    div()
                        .pl(px(22.))
                        .text_xs()
                        .text_color(rgb(t.text_secondary))
                        .truncate()
                        .child(rule.message.clone()),
                );
            }

            container = container.child(
                div()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .when(!rule.enabled, |el| el.opacity(0.62))
                    .flex()
                    .child(div().w(px(3.5)).bg(rgb(stripe)).flex_shrink_0())
                    .child(card_content),
            );
        }

        container
    }

    fn render_status_bar(&self) -> WorkspaceStatusBar {
        let enabled = self.rules.iter().filter(|r| r.enabled).count();
        let left = match &self.status_message {
            Some(msg) => format!("{}  ·  {msg}", self.repo_display_name()),
            None => format!("{}  ·  零侵入模式就绪", self.repo_display_name()),
        };
        let right = format!(
            "已启用 {enabled}/{} 条规则  ·  范围：{}",
            self.rules.len(),
            self.target.label()
        );
        WorkspaceStatusBar::text(left, right)
    }
}

impl Render for ReviewWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let topbar = self.render_topbar(cx).into_any_element();
        let sidebar = self.render_sidebar(cx).into_any_element();
        let status_bar = self.render_status_bar();

        let resize_handle = ResizableDivider::horizontal("review-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }))
            .into_any_element();

        let main_body = match self.active_tab {
            ActiveTab::Findings => self.render_findings_view(cx).into_any_element(),
            ActiveTab::Rules => self.render_rules_view(cx).into_any_element(),
        };

        let content = div()
            .id("review-main-scroll")
            .relative()
            .flex_1()
            .size_full()
            .min_w_0()
            .bg(rgb(t.canvas))
            .overflow_y_scroll()
            .track_scroll(&self.main_scroll)
            .px_6()
            .py_5()
            .child(main_body)
            .child(self.toasts.clone())
            .into_any_element();

        let root = if let Some(shell) = self.shell.clone() {
            shell(WorkspaceSlots {
                topbar,
                sidebar,
                content,
                status_bar: Some(status_bar),
                sidebar_width: self.sidebar_width,
                sidebar_visible: true,
                sidebar_resize_handle: Some(resize_handle),
                content_manages_islands: false,
                theme: self.theme,
            })
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(topbar)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(sidebar)
                        .child(resize_handle)
                        .child(content),
                )
                .child(status_bar.render(self.theme))
                .into_any_element()
        };

        div()
            .size_full()
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta: f32 = (event.position.x - start_x).into();
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.sidebar_resize = None;
                }),
            )
            .child(root)
    }
}
