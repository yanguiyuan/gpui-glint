//! Findings and Rules body renderers for `ReviewBottomPanel`.

use super::{ReportValidity, ReviewWorkspace};
use super::bottom_panel::ReviewBottomPanel;
use crate::model::{ReviewFinding, RuleScope, Severity};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px, rgb};
use gpui_glint::components::{
    BadgeTone, Button, ButtonKind, ButtonSize, Icon, Switch, ToneBadge,
};

impl ReviewBottomPanel {
    pub(super) fn render_findings_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.workspace.read(cx);
        let theme = ws.theme(cx);
        let t = theme.tokens();

        if ws.is_running_for_active_repo()
            && let Some(progress) = ws.progress.clone()
        {
            return self.render_compact_progress(&progress, theme);
        }

        let Some(report) = ws.report.clone() else {
            let ws_ref = self.workspace.clone();
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::Shield.render(20.).text_color(rgb(t.text_muted)))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(t.text_secondary))
                        .child("尚未对当前项目运行代码审查"),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child("结合 Pattern、AST 与 AI 语义规则，零侵入本地扫描并直接定位源码行"),
                )
                .child(
                    Button::new("开始审查")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Compact)
                        .theme(theme)
                        .render()
                        .id("bottom-review-empty-start")
                        .on_click(move |_, _, cx| {
                            ws_ref.update(cx, |w, cx| {
                                w.sync_active_project(cx);
                                w.start_review(cx);
                            });
                        }),
                )
                .into_any_element();
        };

        if report.findings.is_empty() {
            let ws_ref = self.workspace.clone();
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1p5()
                .child(Icon::CheckCircle.render(18.).text_color(rgb(t.success)))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.text))
                        .child("本次审查未发现问题"),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(format!(
                            "已扫描 {} 个文件 · Pattern {} / AST {} / AI {}",
                            report.scanned_files,
                            report.applied_pattern_rules,
                            report.applied_ast_rules,
                            report.applied_ai_rules
                        )),
                )
                .child(
                    div().mt_1().child(
                        Button::new("重新审查")
                            .kind(ButtonKind::Gray)
                            .size(ButtonSize::Compact)
                            .theme(theme)
                            .render()
                            .id("bottom-review-rerun")
                            .on_click(move |_, _, cx| {
                                ws_ref.update(cx, |w, cx| w.start_review(cx));
                            }),
                    ),
                )
                .into_any_element();
        }

        let severity_filter = ws.severity_filter;
        let selected_id = ws.selected_finding_id.clone();
        let validity = ws.report_validity.clone();
        let stale_ids = ws.stale_finding_ids.clone();

        let total = report.findings.len();
        let err_cnt = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count();
        let warn_cnt = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .count();
        let info_cnt = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Info)
            .count();

        let filtered: Vec<ReviewFinding> = report
            .findings
            .iter()
            .filter(|f| severity_filter.is_none_or(|s| f.severity == s))
            .cloned()
            .collect();

        let selected_finding = selected_id
            .as_deref()
            .and_then(|id| filtered.iter().find(|f| f.id == id))
            .or_else(|| filtered.first())
            .cloned();

        let workspace = self.workspace.clone();
        let filter_pill = |id: &'static str, label: String, target_sev: Option<Severity>| {
            let active = severity_filter == target_sev;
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
                    el.bg(rgb(t.surface_hover))
                        .text_color(rgb(t.text))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |el| {
                    el.text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                })
                .on_click(move |_, _, cx| {
                    ws_ref.update(cx, |w, cx| {
                        w.severity_filter = target_sev;
                        cx.notify();
                    });
                })
                .child(label)
        };

        // Left pane: compact findings list
        let left_pane = div()
            .w(px(360.))
            .min_w(px(260.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(t.border))
            .child(
                div()
                    .h(px(28.))
                    .px_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(filter_pill("br-sev-all", format!("全部 {total}"), None))
                    .child(filter_pill(
                        "br-sev-err",
                        format!("Error {err_cnt}"),
                        Some(Severity::Error),
                    ))
                    .child(filter_pill(
                        "br-sev-warn",
                        format!("Warn {warn_cnt}"),
                        Some(Severity::Warning),
                    ))
                    .child(filter_pill(
                        "br-sev-info",
                        format!("Info {info_cnt}"),
                        Some(Severity::Info),
                    ))
                    .child(div().flex_1())
                    .child({
                        let copied = self.copied_count;
                        let copy_text = match copied {
                            Some(n) => format!("已复制 {n}"),
                            None => "复制全部".to_owned(),
                        };
                        div()
                            .id("br-copy-all-findings")
                            .h(px(20.))
                            .px_1p5()
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_size(px(10.5))
                            .when(copied.is_some(), |el| {
                                el.bg(rgb(t.surface_hover))
                                    .text_color(rgb(t.success))
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(copied.is_none(), |el| {
                                el.text_color(rgb(t.text_muted))
                                    .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_all_findings(cx);
                            }))
                            .child(
                                if copied.is_some() {
                                    Icon::CheckCircle.render(11.)
                                } else {
                                    Icon::Copy.render(11.)
                                },
                            )
                            .child(copy_text)
                    }),
            )
            .child(
                div()
                    .id("bottom-review-findings-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .py_1()
                    .px_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(filtered.into_iter().enumerate().map(|(idx, finding)| {
                        let is_selected = selected_finding
                            .as_ref()
                            .is_some_and(|s| s.id == finding.id);
                        let is_stale = stale_ids.contains(&finding.id);
                        let dot_color = Self::severity_dot_color(theme, finding.severity);
                        let ws_select = workspace.clone();
                        let finding_for_click = finding.clone();
                        let file_loc = format!("{}:{}", finding.file_path, finding.line);
                        let short_file = finding
                            .file_path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&finding.file_path);
                        let short_loc = format!("{short_file}:{}", finding.line);

                        div()
                            .id(("bottom-review-finding-row", idx))
                            .w_full()
                            .px_2()
                            .py_1p5()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(is_stale, |el| el.opacity(0.55))
                            .when(is_selected, |el| el.bg(rgb(t.surface_hover)))
                            .when(!is_selected, |el| {
                                el.hover(|s| s.bg(rgb(t.surface_subtle)))
                            })
                            .on_click(move |_, _, cx| {
                                let f = finding_for_click.clone();
                                ws_select.update(cx, |w, cx| {
                                    w.selected_finding_id = Some(f.id.clone());
                                    w.open_finding_in_diff(&f, cx);
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .w(px(6.))
                                    .h(px(6.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(dot_color)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(11.5))
                                                    .font_weight(if is_selected {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(rgb(t.text))
                                                    .child(finding.rule_title.clone()),
                                            )
                                            .when(is_stale, |el| {
                                                el.child(
                                                    ToneBadge::new("已过期")
                                                        .tone(BadgeTone::Neutral)
                                                        .theme(theme)
                                                        .render(),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(t.text_muted))
                                                    .child(short_loc),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(rgb(t.text_muted))
                                                    .child(format!("· {}", finding.engine.label())),
                                            ),
                                    ),
                            )
                            .when(is_selected, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.))
                                        .text_color(rgb(t.accent))
                                        .child(if file_loc.is_empty() { "" } else { "→" }),
                                )
                            })
                    })),
            );

        // Right pane: compact finding detail inspector
        let right_pane = if let Some(finding) = selected_finding {
            let ws_open = workspace.clone();
            let ws_diff = workspace.clone();
            let ws_agent = workspace.clone();
            let ws_dismiss = workspace.clone();
            let ws_learn = workspace.clone();
            let f_open = finding.clone();
            let f_diff = finding.clone();
            let f_agent = finding.clone();
            let f_dismiss = finding.clone();
            let f_learn = finding.clone();

            div()
                .id("bottom-review-finding-detail")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&self.detail_scroll)
                .px_3p5()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_2()
                // Header: badges + title + file location
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            ToneBadge::new(finding.severity.label())
                                .tone(Self::severity_tone(finding.severity))
                                .theme(theme)
                                .render(),
                        )
                        .child(
                            ToneBadge::new(finding.engine.label())
                                .tone(Self::engine_tone(finding.engine))
                                .theme(theme)
                                .render(),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(finding.rule_id.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("bottom-review-jump-link")
                                .px_1p5()
                                .py(px(1.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(t.accent))
                                .hover(|s| s.bg(rgb(t.surface_subtle)))
                                .on_click(move |_, _, cx| {
                                    ws_open.update(cx, |w, cx| {
                                        w.open_finding_in_editor(&f_open, cx);
                                    });
                                })
                                .child(format!("{}:{}", finding.file_path, finding.line)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.text))
                        .child(finding.rule_title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(t.text_secondary))
                        .child(finding.message.clone()),
                )
                .when_some(finding.suggestion.clone(), |col, suggestion| {
                    col.child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(rgb(t.surface_subtle))
                            .border_1()
                            .border_color(rgb(t.border))
                            .text_size(px(11.5))
                            .text_color(rgb(t.text))
                            .child(format!("建议：{suggestion}")),
                    )
                })
                .when_some(finding.code_snippet.clone(), |col, snippet| {
                    col.child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(rgb(t.surface_subtle))
                            .text_size(px(11.))
                            .font_family("Consolas")
                            .text_color(rgb(t.text))
                            .child(snippet),
                    )
                })
                // Compact action bar
                .child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            Button::new("在 Diff 中查看")
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-open-diff")
                                .on_click(move |_, _, cx| {
                                    ws_diff.update(cx, |w, cx| {
                                        w.open_finding_in_diff(&f_diff, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("发给 Agent 修复")
                                .kind(ButtonKind::Primary)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-send-agent")
                                .on_click(move |_, window, cx| {
                                    let f = f_agent.clone();
                                    let ws_ref = ws_agent.clone();
                                    window.defer(cx, move |window, cx| {
                                        ws_ref.update(cx, |w, cx| {
                                            w.send_finding_to_agent(&f, window, cx);
                                        });
                                    });
                                }),
                        )
                        .child(
                            Button::new("忽略误报")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-dismiss")
                                .on_click(move |_, _, cx| {
                                    ws_dismiss.update(cx, |w, cx| w.dismiss_finding(&f_dismiss, cx));
                                }),
                        )
                        .child(
                            Button::new("误报并沉淀例外")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-dismiss-learn")
                                .on_click(move |_, _, cx| {
                                    ws_learn.update(cx, |w, cx| {
                                        w.dismiss_finding_and_learn(&f_learn, cx);
                                    });
                                }),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .text_color(rgb(t.text_muted))
                .child("当前筛选条件下无匹配项")
                .into_any_element()
        };

        let validity_banner = match validity {
            ReportValidity::Stale { reason } => {
                let ws_rerun = self.workspace.clone();
                let ws_clear = self.workspace.clone();
                let mut bg = gpui::rgb_to_hsla(rgb(t.warning));
                bg.alpha = 0.10;
                Some(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px_3()
                        .bg(bg)
                        .border_b_1()
                        .border_color(rgb(t.border))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::Clock.render(12.5).text_color(rgb(t.warning)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text))
                                .child(reason),
                        )
                        .child(
                            Button::new("重新审查")
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-stale-rerun")
                                .on_click(move |_, _, cx| {
                                    ws_rerun.update(cx, |w, cx| w.start_review(cx));
                                }),
                        )
                        .child(
                            Button::new("清除记录")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-stale-clear")
                                .on_click(move |_, _, cx| {
                                    ws_clear.update(cx, |w, cx| w.clear_active_report(cx));
                                }),
                        ),
                )
            }
            ReportValidity::PartiallyStale { reason, .. } => {
                let ws_rerun = self.workspace.clone();
                let mut bg = gpui::rgb_to_hsla(rgb(t.warning));
                bg.alpha = 0.08;
                Some(
                    div()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_3()
                        .bg(bg)
                        .border_b_1()
                        .border_color(rgb(t.border))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::Clock.render(12.).text_color(rgb(t.warning)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_secondary))
                                .child(reason),
                        )
                        .child(
                            Button::new("重新审查")
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Compact)
                                .theme(theme)
                                .render()
                                .id("bottom-review-partial-rerun")
                                .on_click(move |_, _, cx| {
                                    ws_rerun.update(cx, |w, cx| w.start_review(cx));
                                }),
                        ),
                )
            }
            ReportValidity::Valid | ReportValidity::Checking => None,
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .when_some(validity_banner, |el, banner| el.child(banner))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(left_pane)
                    .child(right_pane),
            )
            .into_any_element()
    }

    pub(super) fn render_rules_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.workspace.read(cx);
        let theme = ws.theme(cx);
        let t = theme.tokens();
        let rules = ws.rules.clone();
        let workspace = self.workspace.clone();
        let on_expand = self.callbacks.on_expand_full_page.clone();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(28.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(format!(
                                "共 {} 条规则（已启用 {} 条）· 可直接开关或前往完整规则库编辑",
                                rules.len(),
                                rules.iter().filter(|r| r.enabled).count()
                            )),
                    )
                    .child(
                        div()
                            .id("bottom-review-open-full-rules")
                            .px_1p5()
                            .py(px(1.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(t.accent))
                            .hover(|s| s.bg(rgb(t.surface_subtle)))
                            .on_click(move |_, window, cx| {
                                let h = on_expand.clone();
                                let ws_ref = workspace.clone();
                                window.defer(cx, move |window, cx| {
                                    ws_ref.update(cx, |w, cx| w.open_rules_tab(cx));
                                    h(window, cx);
                                });
                            })
                            .child("打开完整规则库 →"),
                    ),
            )
            .child(
                div()
                    .id("bottom-review-rules-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.rules_scroll)
                    .px_2()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rules.into_iter().enumerate().map(|(idx, rule)| {
                        let ws_toggle = self.workspace.clone();
                        let rule_id = rule.id.clone();
                        let paths_summary = if rule.paths.is_empty() {
                            "**/*".to_owned()
                        } else {
                            rule.paths.join(", ")
                        };
                        div()
                            .id(("bottom-review-rule-row", idx))
                            .w_full()
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|s| s.bg(rgb(t.surface_subtle)))
                            .child(
                                Switch::new("")
                                    .checked(rule.enabled)
                                    .theme(theme)
                                    .on_change(move |enabled, _, cx| {
                                        ws_toggle.update(cx, |w, cx| {
                                            w.toggle_rule(&rule_id, enabled, cx);
                                        });
                                    })
                                    .render(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(rgb(if rule.enabled {
                                        t.text
                                    } else {
                                        t.text_muted
                                    }))
                                    .child(rule.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(t.text_muted))
                                    .child(paths_summary),
                            )
                            .child(
                                ToneBadge::new(rule.engine.label())
                                    .tone(Self::engine_tone(rule.engine))
                                    .theme(theme)
                                    .render(),
                            )
                            .when(rule.scope == RuleScope::Repository, |el| {
                                el.child(
                                    ToneBadge::new(rule.scope.label())
                                        .tone(ReviewWorkspace::scope_tone(&rule.scope))
                                        .theme(theme)
                                        .render(),
                                )
                            })
                            .child(
                                ToneBadge::new(rule.severity.label())
                                    .tone(Self::severity_tone(rule.severity))
                                    .theme(theme)
                                    .render(),
                            )
                    })),
            )
            .into_any_element()
    }
}
