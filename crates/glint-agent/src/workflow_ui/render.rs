use super::*;

impl AgentWorkspace {
    pub fn workflows_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let p = theme.palette();
        let dark = theme.is_dark();
        let state = &self.workflow_ui;

        let status_tone = |status: RunStatus| match status {
            RunStatus::Running => StatusTone::Accent,
            RunStatus::WaitingApproval | RunStatus::Interrupted => StatusTone::Warning,
            RunStatus::Completed => StatusTone::Success,
            RunStatus::Failed => StatusTone::Danger,
            RunStatus::Pending | RunStatus::Cancelled => StatusTone::Neutral,
        };
        let stage_tone = |status: StageStatus| match status {
            StageStatus::Running => StatusTone::Accent,
            StageStatus::WaitingApproval | StageStatus::Interrupted => StatusTone::Warning,
            StageStatus::Completed => StatusTone::Success,
            StageStatus::Failed | StageStatus::Rejected => StatusTone::Danger,
            StageStatus::Pending => StatusTone::Neutral,
        };
        let stage_type_color = |kind: StageType| match kind {
            StageType::Agent => p.accent,
            StageType::Approval => theme.tokens().warning,
            StageType::Command => p.text,
            StageType::Script => theme.tokens().success,
        };
        let status_pill = |label: &'static str, tone: StatusTone| {
            let color = match tone {
                StatusTone::Accent => p.accent,
                StatusTone::Success => theme.tokens().success,
                StatusTone::Warning => theme.tokens().warning,
                StatusTone::Danger => theme.tokens().danger,
                StatusTone::Neutral => p.text_muted,
            };
            div()
                .flex_shrink_0()
                .px(px(7.))
                .py(px(2.))
                .rounded(px(999.))
                .bg(rgb(p.surface_subtle))
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(color))
                .child(label)
        };

        let waiting_approvals = state
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::WaitingApproval)
            .count();

        // Left sidebar with clean segmented tab toggle: Workflows | Runs
        let sidebar_tab_btn = |id: &'static str, label: String, active: bool, target: SidebarTab| {
            div()
                .id(id)
                .flex_1()
                .h(px(28.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.))
                .when(active, |el| {
                    el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .shadow_xs()
                })
                .when(!active, |el| {
                    el.text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workflow_ui.sidebar_tab = target;
                    if target == SidebarTab::Runs {
                        if this.workflow_ui.selected_run.is_none() {
                            this.workflow_ui.selected_run =
                                this.workflow_ui.runs.first().map(|r| r.id);
                        }
                        if this.workflow_ui.selected_run.is_some() {
                            this.workflow_ui.view = ViewMode::Run;
                        }
                    } else {
                        this.workflow_ui.view = ViewMode::Workflow;
                    }
                    cx.notify();
                }))
        };

        let runs_tab_label = if waiting_approvals > 0 {
            format!("运行记录 · 待批 {waiting_approvals}")
        } else {
            format!("运行记录 ({})", state.runs.len())
        };

        let mut left = div()
            .id("workflow-left-list")
            .w(px(268.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
            .overflow_y_scroll()
            .track_scroll(&state.list_scroll)
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .p(px(3.))
                    .rounded(px(9.))
                    .bg(rgb(p.surface_subtle))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(sidebar_tab_btn(
                        "wf-tab-defs",
                        format!("工作流 ({})", state.workflows.len()),
                        state.sidebar_tab == SidebarTab::Workflows,
                        SidebarTab::Workflows,
                    ))
                    .child(sidebar_tab_btn(
                        "wf-tab-runs",
                        runs_tab_label,
                        state.sidebar_tab == SidebarTab::Runs,
                        SidebarTab::Runs,
                    )),
            );

        match state.sidebar_tab {
            SidebarTab::Workflows => {
                left = left.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child("已保存流水线"),
                        )
                        .child(
                            Button::new("＋ 新建")
                                .size(ButtonSize::Mini)
                                .kind(ButtonKind::Tinted)
                                .theme(theme)
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.select_workflow(None, cx)),
                                ),
                        ),
                );
                let mut wf_list = div().flex().flex_col().gap_1();
                for (idx, wf) in state.workflows.iter().enumerate() {
                    let wf_id = wf.id;
                    let active =
                        state.view == ViewMode::Workflow && state.selected_workflow == Some(wf_id);
                    wf_list = wf_list.child(
                        div()
                            .id(("wf-item", idx))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .when(active, |s| {
                                s.bg(rgb(p.accent_tint))
                                    .border_1()
                                    .border_color(rgb(p.border))
                            })
                            .when(!active, |s| s.hover(|h| h.bg(rgb(p.surface_subtle))))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(wf.name.clone()),
                            )
                            .when(!wf.description.trim().is_empty(), |card| {
                                card.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(wf.description.clone()),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!(
                                        "{} 个阶段 · {}",
                                        wf.stages.len(),
                                        wf.updated_at.format("%m-%d %H:%M")
                                    )),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_workflow(Some(wf_id), cx);
                            })),
                    );
                }
                if state.workflows.is_empty() {
                    wf_list = wf_list.child(
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("还没有保存的工作流"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("从预设模板起步，或直接在右侧添加阶段卡片。"),
                            )
                            .child(
                                Button::new("套用：排查→审批→修复→验证")
                                    .size(ButtonSize::Mini)
                                    .kind(ButtonKind::Tinted)
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_workflow_preset("triage", cx)
                                    })),
                            ),
                    );
                }
                left = left.child(wf_list);
            }
            SidebarTab::Runs => {
                left = left.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_muted))
                                .child("检查点历史"),
                        )
                        .child(
                            div()
                                .id("wf-refresh")
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.text_color(rgb(p.text)))
                                .child("刷新")
                                .on_click(cx.listener(|this, _, _, cx| this.reload_workflows(cx))),
                        ),
                );
                let mut run_list = div().flex().flex_col().gap_1();
                for (idx, run) in state.runs.iter().enumerate() {
                    let run_id = run.id;
                    let active = state.view == ViewMode::Run && state.selected_run == Some(run_id);
                    let done_count = run
                        .stage_results
                        .iter()
                        .filter(|s| s.status == StageStatus::Completed)
                        .count();
                    run_list = run_list.child(
                        div()
                            .id(("wf-run-item", idx))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .when(active, |s| {
                                s.bg(rgb(p.accent_tint))
                                    .border_1()
                                    .border_color(rgb(p.border))
                            })
                            .when(!active, |s| s.hover(|h| h.bg(rgb(p.surface_subtle))))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(run.workflow_name.clone()),
                                    )
                                    .child(status_pill(
                                        run.status.label(),
                                        status_tone(run.status),
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!(
                                        "进度 {done_count}/{} · {}",
                                        run.stage_results.len(),
                                        run.updated_at.format("%m-%d %H:%M")
                                    )),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_workflow_run(run_id, cx);
                            })),
                    );
                }
                if state.runs.is_empty() {
                    run_list = run_list.child(
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("暂无运行记录。启动一个工作流后，每个阶段的检查点都会实时持久化在这里。"),
                    );
                }
                left = left.child(run_list);
            }
        }

        // Right detail panel
        let mut right = div()
            .id("workflow-detail")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .p_6()
            .flex()
            .flex_col()
            .gap_4();

        let notice_toast = state.notice.as_ref().map(|notice| {
            gpui_glint::components::NoticeToast::new("wf-notice-close", notice.clone())
                .error(state.notice_is_error)
                .theme(theme)
                .on_dismiss(cx.listener(|this, _, _, cx| {
                    this.clear_workflow_notice();
                    cx.notify();
                }))
        });

        match state.view {
            ViewMode::Workflow => {
                let has_selected = state.selected_workflow.is_some();
                let project_label = self
                    .history
                    .active()
                    .project
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "未选择项目（请先在会话页打开项目）".into());

                let mode_pill = |id: &'static str, label: &'static str, target: EditorMode| {
                    let active = state.editor_mode == target;
                    div()
                        .id(id)
                        .px(px(10.))
                        .h(px(26.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .when(active, |el| {
                            el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                        })
                        .when(!active, |el| {
                            el.text_color(rgb(p.text_muted))
                                .hover(|s| s.text_color(rgb(p.text)))
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_workflow_editor_mode(target, cx)
                        }))
                };

                // Sticky top header with Save / Templates / Visual-JSON switcher
                right = right.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(if has_selected {
                                            "编辑工作流"
                                        } else {
                                            "新建持久化工作流"
                                        }),
                                )
                                .child(
                                    div()
                                        .p(px(2.))
                                        .rounded(px(8.))
                                        .bg(rgb(p.surface_subtle))
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(mode_pill(
                                            "wf-mode-visual",
                                            "可视化编排",
                                            EditorMode::Visual,
                                        ))
                                        .child(mode_pill(
                                            "wf-mode-json",
                                            "JSON 源码",
                                            EditorMode::Json,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("模板：排查→审批→修复→验证")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_workflow_preset("triage", cx)
                                        })),
                                )
                                .child(
                                    Button::new("模板：变更审查")
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_workflow_preset("review", cx)
                                        })),
                                )
                                .when(has_selected, |row| {
                                    row.child(
                                        Button::new("删除")
                                            .size(ButtonSize::Small)
                                            .kind(ButtonKind::Plain)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.delete_selected_workflow(cx)
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("保存工作流")
                                        .size(ButtonSize::Small)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_workflow_form(cx);
                                        })),
                                ),
                        ),
                );

                // Metadata card (Name + Description)
                right = right.child(
                    div()
                        .p_4()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(260.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("工作流名称"),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.workspace))
                                        .child(state.name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("用途描述"),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.workspace))
                                        .child(state.description.clone()),
                                ),
                        ),
                );

                // Horizontal pipeline topology strip
                if !state.stage_drafts.is_empty() && state.editor_mode == EditorMode::Visual {
                    let mut strip = div()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface_subtle))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2();
                    for (idx, draft) in state.stage_drafts.iter().enumerate() {
                        if idx > 0 {
                            strip = strip.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("→"),
                            );
                        }
                        let title = {
                            let val = draft.name.read(cx).value().trim().to_owned();
                            if val.is_empty() {
                                format!("阶段 {}", idx + 1)
                            } else {
                                val
                            }
                        };
                        let badge_color = stage_type_color(draft.stage_type);
                        strip = strip.child(
                            div()
                                .px_2()
                                .py(px(4.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(badge_color))
                                        .child(format!("{}", idx + 1)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(badge_color))
                                        .child(draft.stage_type.label()),
                                ),
                        );
                    }
                    right = right.child(strip);
                }

                // Stage editor body: Visual Cards OR JSON Source
                match state.editor_mode {
                    EditorMode::Visual => {
                        let stage_ids: Vec<String> = state
                            .stage_drafts
                            .iter()
                            .map(|d| d.id.read(cx).value().trim().to_owned())
                            .collect();
                        let total_stages = state.stage_drafts.len();
                        let mut cards = div().flex().flex_col().gap_3();

                        for (idx, draft) in state.stage_drafts.iter().enumerate() {
                            let st = draft.stage_type;
                            let type_color = stage_type_color(st);
                            let mut type_bar = div()
                                .p(px(2.))
                                .rounded(px(7.))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .items_center()
                                .gap(px(2.));
                            for candidate in StageType::all() {
                                let selected = candidate == st;
                                type_bar = type_bar.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "wf-stage-{idx}-type-{}",
                                            candidate.label()
                                        )))
                                        .px(px(8.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .when(selected, |el| {
                                            el.bg(if dark {
                                                rgb(p.panel)
                                            } else {
                                                rgb(p.surface)
                                            })
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(stage_type_color(candidate)))
                                        })
                                        .when(!selected, |el| {
                                            el.text_color(rgb(p.text_muted))
                                                .hover(|s| s.text_color(rgb(p.text)))
                                        })
                                        .child(candidate.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_stage_draft_type(idx, candidate, cx);
                                        })),
                                );
                            }

                            let mut token_chips = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.text_muted))
                                        .child("点击插入变量："),
                                );
                            let mut tokens = vec![
                                "{{input}}".to_owned(),
                                "{{prev}}".to_owned(),
                                "{{approval_comment}}".to_owned(),
                            ];
                            for prev_id in stage_ids.iter().take(idx) {
                                if !prev_id.is_empty() {
                                    tokens.push(format!("{{{{stages.{prev_id}}}}}"));
                                }
                            }
                            for (t_idx, token) in tokens.into_iter().enumerate() {
                                let token_click = token.clone();
                                token_chips = token_chips.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "wf-stage-{idx}-tok-{t_idx}"
                                        )))
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface_subtle))
                                        .cursor_pointer()
                                        .font_family("monospace")
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.accent))
                                        .hover(|s| s.bg(rgb(p.accent_tint)))
                                        .child(token)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.insert_stage_token(idx, &token_click, cx);
                                        })),
                                );
                            }

                            let mut card = div()
                                .p_4()
                                .rounded(px(12.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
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
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .px(px(7.))
                                                        .py(px(2.))
                                                        .rounded(px(6.))
                                                        .bg(rgb(p.surface_subtle))
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(type_color))
                                                        .child(format!("阶段 {:02}", idx + 1)),
                                                )
                                                .child(type_bar),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .when(idx > 0, |row| {
                                                    row.child(
                                                        Button::new("↑")
                                                            .size(ButtonSize::Mini)
                                                            .kind(ButtonKind::Plain)
                                                            .theme(theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.move_workflow_stage(
                                                                        idx, -1, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                })
                                                .when(idx + 1 < total_stages, |row| {
                                                    row.child(
                                                        Button::new("↓")
                                                            .size(ButtonSize::Mini)
                                                            .kind(ButtonKind::Plain)
                                                            .theme(theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.move_workflow_stage(
                                                                        idx, 1, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                })
                                                .child(
                                                    Button::new("移除")
                                                        .size(ButtonSize::Mini)
                                                        .kind(ButtonKind::Plain)
                                                        .theme(theme)
                                                        .render()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.remove_workflow_stage(idx, cx);
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(180.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("阶段名称"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .child(draft.name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(140.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("阶段 ID"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.id.clone()),
                                                ),
                                        )
                                        .when(st != StageType::Approval, |row| {
                                            row.child(
                                                div()
                                                    .w(px(90.))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.text_muted))
                                                            .child("超时(秒)"),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded(px(7.))
                                                            .border_1()
                                                            .border_color(rgb(p.border))
                                                            .bg(rgb(p.workspace))
                                                            .child(draft.timeout.clone()),
                                                    ),
                                            )
                                        }),
                                );

                            if st == StageType::Agent {
                                card = card.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(180.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("外部代理 ID（可选，留空用内置模型）"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.external_agent.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(200.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child("指定模型（可选）"),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(7.))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .bg(rgb(p.workspace))
                                                        .font_family("monospace")
                                                        .child(draft.model.clone()),
                                                ),
                                        ),
                                );
                            } else if st == StageType::Command {
                                card = card.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .child("工作目录（可选，留空为项目根目录）"),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .py_1()
                                                .rounded(px(7.))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .bg(rgb(p.workspace))
                                                .font_family("monospace")
                                                .child(draft.cwd.clone()),
                                        ),
                                );
                            }

                            card = card.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text_muted))
                                                    .child(st.body_label()),
                                            )
                                            .child(token_chips),
                                    )
                                    .child(
                                        div()
                                            .p_2()
                                            .rounded(px(8.))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .bg(rgb(p.workspace))
                                            .when(
                                                matches!(
                                                    st,
                                                    StageType::Command | StageType::Script
                                                ),
                                                |el| el.font_family("monospace"),
                                            )
                                            .child(draft.body.clone()),
                                    ),
                            );
                            cards = cards.child(card);
                        }

                        // Add-stage bar
                        cards = cards.child(
                            div()
                                .p_3()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .child("添加阶段："),
                                )
                                .children(StageType::all().into_iter().map(|st| {
                                    Button::new(format!("＋ {}", st.label()))
                                        .size(ButtonSize::Small)
                                        .kind(ButtonKind::Glass)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.add_workflow_stage(st, cx);
                                        }))
                                })),
                        );
                        right = right.child(cards);
                    }
                    EditorMode::Json => {
                        right = right.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_muted))
                                        .child("阶段 JSON 源码（切换回「可视化编排」自动同步）"),
                                )
                                .child(
                                    div()
                                        .p_2()
                                        .rounded(px(10.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                        .overflow_hidden()
                                        .font_family("monospace")
                                        .child(state.stages_json.clone()),
                                ),
                        );
                    }
                }

                // Launch card (also allows save-and-run if unsaved!)
                right = right.child(
                    div()
                        .mt_1()
                        .p_4()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("启动运行"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("目标项目：{project_label}")),
                                ),
                        )
                        .child(
                            div()
                                .p_2()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.workspace))
                                .child(state.run_input.clone()),
                        )
                        .child(
                            div().flex().items_center().gap_2().child(
                                Button::new(if has_selected {
                                    "立即运行工作流"
                                } else {
                                    "保存并运行工作流"
                                })
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_selected_workflow(cx)
                                })),
                            ),
                        ),
                );
            }
            ViewMode::Run => {
                if let Some(run) = state
                    .selected_run
                    .and_then(|id| state.runs.iter().find(|r| r.id == id))
                    .cloned()
                {
                    let run_id = run.id;
                    let is_running = run.status == RunStatus::Running;
                    let waiting_approval = run.status == RunStatus::WaitingApproval;
                    let can_resume = run.status.can_resume();
                    right = right
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(16.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(run.workflow_name.clone()),
                                        )
                                        .child(status_pill(
                                            run.status.label(),
                                            status_tone(run.status),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(is_running, |row| {
                                            row.child(
                                                Button::new("暂停并保存断点")
                                                    .size(ButtonSize::Small)
                                                    .kind(ButtonKind::Glass)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.stop_workflow_run(run_id, cx)
                                                    })),
                                            )
                                        })
                                        .when(can_resume, |row| {
                                            row.child(
                                                Button::new("从断点继续执行")
                                                    .size(ButtonSize::Small)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.resume_workflow_run(
                                                            run_id, true, None, cx,
                                                        )
                                                    })),
                                            )
                                        })
                                        .when(!is_running, |row| {
                                            row.child(
                                                Button::new("删除记录")
                                                    .size(ButtonSize::Small)
                                                    .kind(ButtonKind::Plain)
                                                    .theme(theme)
                                                    .render()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.delete_workflow_run_ui(run_id, cx)
                                                    })),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "项目：{} · 运行 ID：{}",
                                    run.project.display(),
                                    run.id
                                )),
                        );

                    if !run.input.trim().is_empty() {
                        right = right.child(
                            div()
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_muted))
                                        .child("输入参数 ({{input}})"),
                                )
                                .child(div().text_size(px(12.5)).child(run.input.clone())),
                        );
                    }

                    if waiting_approval
                        && let Some(gate) = run.stage_results.get(run.current_stage)
                    {
                        right = right.child(
                            div()
                                .debug_selector(|| "workflow-approval-card".into())
                                .p_4()
                                .rounded(px(12.))
                                .border_1()
                                .border_color(rgb(p.accent))
                                .bg(rgb(p.accent_tint))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("人工审批暂停点：{}", gate.stage_name)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .whitespace_normal()
                                        .child(gate.output.clone()),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                        .child(state.approval_comment.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            Button::new("批准并继续")
                                                .theme(theme)
                                                .render()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let comment = this
                                                        .workflow_ui
                                                        .approval_comment
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_owned();
                                                    this.resume_workflow_run(
                                                        run_id,
                                                        true,
                                                        (!comment.is_empty()).then_some(comment),
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new("拒绝并终止")
                                                .kind(ButtonKind::Glass)
                                                .theme(theme)
                                                .render()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let comment = this
                                                        .workflow_ui
                                                        .approval_comment
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_owned();
                                                    this.resume_workflow_run(
                                                        run_id,
                                                        false,
                                                        (!comment.is_empty()).then_some(comment),
                                                        cx,
                                                    );
                                                })),
                                        ),
                                ),
                        );
                    }

                    let mut stages_col = div().flex().flex_col().gap_3();
                    for (idx, stage) in run.stage_results.iter().enumerate() {
                        let elapsed = if stage.elapsed_ms > 0 {
                            format!(" · {:.1}s", stage.elapsed_ms as f64 / 1000.)
                        } else {
                            String::new()
                        };
                        let mut card = div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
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
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!(
                                                        "{}. {} ({})",
                                                        idx + 1,
                                                        stage.stage_name,
                                                        stage.stage_id
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(p.text_muted))
                                                    .child(format!(
                                                        "{}{elapsed}",
                                                        stage.kind_label
                                                    )),
                                            ),
                                    )
                                    .child(status_pill(
                                        stage.status.label(),
                                        stage_tone(stage.status),
                                    )),
                            );
                        if let Some(comment) = &stage.approval_comment {
                            card = card.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.accent))
                                    .child(format!("审批意见：{comment}")),
                            );
                        }
                        if let Some(err) = &stage.error {
                            card = card.child(
                                div()
                                    .p_2()
                                    .rounded(px(6.))
                                    .bg(rgb(p.surface_subtle))
                                    .text_size(px(12.))
                                    .text_color(rgb(theme.tokens().danger))
                                    .child(err.clone()),
                            );
                        }
                        if !stage.output.trim().is_empty() {
                            let preview: String = stage.output.chars().take(4000).collect();
                            card = card.child(
                                div()
                                    .p_2()
                                    .rounded(px(6.))
                                    .bg(rgb(p.surface_subtle))
                                    .font_family("monospace")
                                    .text_size(px(11.5))
                                    .whitespace_normal()
                                    .child(preview),
                            );
                        }
                        stages_col = stages_col.child(card);
                    }
                    right = right.child(stages_col);
                } else {
                    right = right.child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(p.text_muted))
                            .child("请从左侧选择一个工作流运行记录查看检查点详情。"),
                    );
                }
            }
        }

        let right_pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(right)
            .when_some(notice_toast, |pane, toast| pane.child(toast));

        div().size_full().flex().child(left).child(right_pane)
    }
}

