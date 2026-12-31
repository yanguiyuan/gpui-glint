//! Master-Detail rules management view (`RenderOnce` component) for `ReviewWorkspace`.

use super::*;
use gpui::prelude::*;
use gpui::{App, Entity, FontWeight, IntoElement, RenderOnce, Window, div, px, rgb};
use gpui_glint::components::{
    BannerTone, Button, ButtonKind, ButtonSize, EmptyState, Icon, IconButton, InlineBanner,
    SegmentOption, SegmentedControl, Switch, ToneBadge,
};

#[derive(IntoElement)]
pub(super) struct ReviewRulesView {
    workspace: Entity<ReviewWorkspace>,
}

impl ReviewRulesView {
    pub(super) fn new(workspace: Entity<ReviewWorkspace>) -> Self {
        Self { workspace }
    }
}

impl RenderOnce for ReviewRulesView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let workspace = self.workspace;
        let ws = workspace.read(cx);
        let theme = ws.theme(cx);
        let p = theme.palette();

        let search_q = ws
            .rule_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let filtered_rules: Vec<&ReviewRule> = ws
            .rules
            .iter()
            .filter(|r| ws.rule_engine_filter.is_none_or(|engine| r.engine == engine))
            .filter(|r| {
                if search_q.is_empty() {
                    return true;
                }
                r.id.to_ascii_lowercase().contains(&search_q)
                    || r.title.to_ascii_lowercase().contains(&search_q)
                    || r.message.to_ascii_lowercase().contains(&search_q)
                    || r.paths
                        .iter()
                        .any(|g| g.to_ascii_lowercase().contains(&search_q))
            })
            .collect();

        let selected_rule = ws
            .selected_rule_id
            .as_deref()
            .and_then(|id| filtered_rules.iter().copied().find(|r| r.id == id))
            .or_else(|| filtered_rules.first().copied());

        let eng_idx = match ws.rule_engine_filter {
            None => 0,
            Some(RuleEngine::Pattern) => 1,
            Some(RuleEngine::Ast) => 2,
            Some(RuleEngine::Ai) => 3,
            Some(RuleEngine::External) => 0,
        };
        let ws_eng = workspace.clone();
        let engine_filter = SegmentedControl::new([
            SegmentOption::new("全部"),
            SegmentOption::new("Pattern"),
            SegmentOption::new("AST"),
            SegmentOption::new("AI"),
        ])
        .id("review-rules-engine-seg")
        .selected(eng_idx)
        .theme(theme)
        .on_change(move |index, _, cx| {
            ws_eng.update(cx, |this, cx| {
                this.rule_engine_filter = match index {
                    1 => Some(RuleEngine::Pattern),
                    2 => Some(RuleEngine::Ast),
                    3 => Some(RuleEngine::Ai),
                    _ => None,
                };
                cx.notify();
            });
        })
        .render();

        // Left master list (identical in structure to Skills page)
        let mut master_list = div()
            .id("review-rules-master-scroll")
            .track_scroll(&ws.main_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();

        if filtered_rules.is_empty() {
            master_list = master_list.child(
                div()
                    .p_4()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("未找到匹配的规则"),
            );
        } else {
            for rule in &filtered_rules {
                let is_selected = selected_rule.is_some_and(|s| s.id == rule.id);
                let rule_id_select = rule.id.clone();
                let rule_id_toggle = rule.id.clone();
                let ws_sel = workspace.clone();
                let ws_toggle = workspace.clone();

                master_list = master_list.child(
                    div()
                        .id(SharedString::from(format!("review-rule-row-{}", rule.id)))
                        .px_3()
                        .py_2p5()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .when(is_selected, |d| d.bg(rgb(p.accent_tint)))
                        .when(!is_selected, |d| d.hover(|s| s.bg(rgb(p.surface_subtle))))
                        .on_click(move |_, _, cx| {
                            ws_sel.update(cx, |this, cx| {
                                this.selected_rule_id = Some(rule_id_select.clone());
                                cx.notify();
                            });
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if rule.enabled {
                                            rgb(p.text)
                                        } else {
                                            rgb(p.text_muted)
                                        })
                                        .truncate()
                                        .child(rule.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(format!(
                                            "{} · {} · {}",
                                            rule.severity.label(),
                                            rule.engine.label(),
                                            rule.scope.label()
                                        )),
                                ),
                        )
                        .child(
                            Switch::new("")
                                .checked(rule.enabled)
                                .theme(theme)
                                .on_change(move |enabled, _, cx| {
                                    ws_toggle.update(cx, |this, cx| {
                                        this.toggle_rule(&rule_id_toggle, enabled, cx);
                                    });
                                })
                                .render(),
                        ),
                );
            }
        }

        let ws_new = workspace.clone();
        let ws_reload = workspace.clone();
        let master = div()
            .w(px(340.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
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
                            .gap_1p5()
                            .child(div().flex_1().min_w_0().child(ws.rule_search_input.clone()))
                            .child(
                                IconButton::new(Icon::Refresh, "重新扫描规则（含项目仓库规则）")
                                    .theme(theme)
                                    .render()
                                    .on_click(move |_, _, cx| {
                                        ws_reload.update(cx, |this, cx| {
                                            this.reload_rules(cx);
                                        });
                                    }),
                            )
                            .child(
                                IconButton::new(Icon::Plus, "手动新增规则")
                                    .theme(theme)
                                    .render()
                                    .on_click(move |_, _, cx| {
                                        ws_new.update(cx, |this, cx| {
                                            this.open_new_rule_form(cx);
                                        });
                                    }),
                            ),
                    )
                    .child(engine_filter),
            )
            .child(master_list);

        // Right detail inspector
        let detail = if let Some(rule) = selected_rule {
            let m = ws.metrics.get(&rule.id).cloned().unwrap_or_default();
            let rule_id_toggle = rule.id.clone();
            let rule_edit = rule.clone();
            let rule_delete = rule.clone();
            let can_delete = !matches!(
                rule.scope,
                RuleScope::Builtin | RuleScope::Repository | RuleScope::Adhoc
            ) && rule
                .source_path
                .as_ref()
                .is_some_and(|p| ws.store.owns_rule_path(p));
            let ws_detail_toggle = workspace.clone();
            let ws_edit = workspace.clone();
            let ws_delete = workspace.clone();

            let definition_label = match rule.engine {
                RuleEngine::Pattern => "正则匹配模式（Pattern）",
                RuleEngine::Ast => "ast-grep 结构化规则（YAML）",
                RuleEngine::Ai => "AI 语义审查提示词（Markdown）",
                RuleEngine::External => "外部规则",
            };
            let definition_body = match rule.engine {
                RuleEngine::Pattern => rule.pattern.clone().unwrap_or_default(),
                RuleEngine::Ast => rule.ast_yaml.clone().unwrap_or_default(),
                RuleEngine::Ai => {
                    if rule.body.trim().is_empty() {
                        rule.message.clone()
                    } else {
                        rule.body.clone()
                    }
                }
                RuleEngine::External => rule.message.clone(),
            };
            let source_hint = rule
                .source_path
                .as_ref()
                .map(|path| {
                    if rule.scope == RuleScope::Repository {
                        gpui_glint::paths::display_relative_path(path, ws.repo_root.as_deref())
                    } else {
                        gpui_glint::paths::display_path(path)
                    }
                })
                .unwrap_or_else(|| "内置默认规则".to_owned());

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
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(17.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text))
                                        .truncate()
                                        .child(rule.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .flex_shrink_0()
                                        .child(
                                            Switch::new("启用")
                                                .checked(rule.enabled)
                                                .theme(theme)
                                                .on_change(move |enabled, _, cx| {
                                                    ws_detail_toggle.update(cx, |this, cx| {
                                                        this.toggle_rule(
                                                            &rule_id_toggle,
                                                            enabled,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .render(),
                                        )
                                        .child(
                                            Button::new("编辑")
                                                .kind(ButtonKind::Glass)
                                                .size(ButtonSize::Small)
                                                .theme(theme)
                                                .render()
                                                .on_click(move |_, _, cx| {
                                                    ws_edit.update(cx, |this, cx| {
                                                        this.open_edit_rule_form(&rule_edit, cx);
                                                    });
                                                }),
                                        )
                                        .when(can_delete, |d| {
                                            d.child(
                                                Button::new("删除")
                                                    .kind(ButtonKind::Ghost)
                                                    .size(ButtonSize::Small)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(move |_, _, cx| {
                                                        ws_delete.update(cx, |this, cx| {
                                                            this.delete_rule(&rule_delete, cx);
                                                        });
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_family("Menlo")
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(format!("{} · {}", rule.id, source_hint)),
                        ),
                )
                .child(
                    div()
                        .id("review-rule-detail-scroll")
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
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            ToneBadge::new(rule.severity.label())
                                                .tone(ReviewWorkspace::severity_tone(rule.severity))
                                                .bold(true)
                                                .theme(theme)
                                                .render(),
                                        )
                                        .child(
                                            ToneBadge::new(rule.engine.label())
                                                .tone(ReviewWorkspace::engine_tone(rule.engine))
                                                .theme(theme)
                                                .render(),
                                        )
                                        .child(
                                            ToneBadge::new(rule.scope.label())
                                                .tone(ReviewWorkspace::scope_tone(&rule.scope))
                                                .theme(theme)
                                                .render(),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!(
                                            "命中 {} · 采纳 {} · 误报 {}",
                                            m.hits, m.accepted, m.dismissed
                                        )),
                                ),
                        )
                        .when(!rule.message.trim().is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .text_color(rgb(p.text))
                                    .child(rule.message.clone()),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_muted))
                                        .child("生效路径"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_family("Menlo")
                                        .text_color(rgb(p.text_muted))
                                        .child(if rule.paths.is_empty() {
                                            "**/*".to_owned()
                                        } else {
                                            rule.paths.join(", ")
                                        }),
                                ),
                        )
                        .when(!definition_body.trim().is_empty(), |el| {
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
                                            .child(definition_label),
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
                                            .child(definition_body),
                                    ),
                            )
                        })
                        .child(if rule.scope == RuleScope::Repository {
                            InlineBanner::new(
                                "该规则来自当前项目仓库（只读识别）。开关禁用或编辑覆写仅保存在 ~/.glint/review/，不会修改项目目录。",
                            )
                            .tone(BannerTone::Accent)
                            .icon(Icon::Shield)
                            .theme(theme)
                            .render()
                        } else {
                            InlineBanner::new(
                                "提示：新增规则默认保存在 ~/.glint/review/（不主动写入项目目录）；同时会自动只读识别外部放入项目 .glint/review/ 或 .agents/review/ 的规则。推荐在 Agent 对话中说「把这条沉淀为 review 规则」。",
                            )
                            .tone(BannerTone::Neutral)
                            .icon(Icon::Sparkles)
                            .theme(theme)
                            .render()
                        }),
                )
        } else {
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    EmptyState::new("选择一条规则")
                        .icon(Icon::Shield)
                        .description("从左侧列表选择规则查看详情，或通过 Agent 对话直接沉淀新规则。")
                        .theme(theme)
                        .render(),
                )
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(master)
            .child(detail)
            .into_any_element()
    }
}
