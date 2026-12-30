use super::*;
use gpui::AnyElement;

impl gpui::Render for WorkflowView {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        let p = theme.palette();
        let dark = theme.is_dark();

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
        let node_tone_color = |tone: crate::workflow::NodeColorTone| match tone {
            crate::workflow::NodeColorTone::Blue => p.accent,
            crate::workflow::NodeColorTone::Purple => 0x8B5CF6,
            crate::workflow::NodeColorTone::Amber => theme.tokens().warning,
            crate::workflow::NodeColorTone::Teal => p.text,
            crate::workflow::NodeColorTone::Green => theme.tokens().success,
            crate::workflow::NodeColorTone::Neutral => p.text_muted,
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

        let waiting_approvals = self
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::WaitingApproval)
            .count();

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
                    this.sidebar_tab = target;
                    if target == SidebarTab::Runs {
                        if this.selected_run.is_none() {
                            this.selected_run = this.runs.first().map(|r| r.id);
                        }
                        if this.selected_run.is_some() {
                            this.view = ViewMode::Run;
                            this.sync_run_blueprint(true, cx);
                        }
                    } else {
                        this.view = ViewMode::Workflow;
                    }
                    cx.notify();
                }))
        };

        let runs_tab_label = if waiting_approvals > 0 {
            format!("运行 · 待批 {waiting_approvals}")
        } else {
            format!("运行记录 ({})", self.runs.len())
        };

        let mut left = div()
            .id("workflow-left-list")
            .w(px(248.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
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
                        format!("蓝图 ({})", self.workflows.len()),
                        self.sidebar_tab == SidebarTab::Workflows,
                        SidebarTab::Workflows,
                    ))
                    .child(sidebar_tab_btn(
                        "wf-tab-runs",
                        runs_tab_label,
                        self.sidebar_tab == SidebarTab::Runs,
                        SidebarTab::Runs,
                    )),
            );

        match self.sidebar_tab {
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
                                .child("工作流蓝图"),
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
                for (idx, wf) in self.workflows.iter().enumerate() {
                    let wf_id = wf.id;
                    let active =
                        self.view == ViewMode::Workflow && self.selected_workflow == Some(wf_id);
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
                                        "{} 个节点 · {}",
                                        wf.stages.len(),
                                        wf.updated_at.format("%m-%d %H:%M")
                                    )),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_workflow(Some(wf_id), cx);
                            })),
                    );
                }
                if self.workflows.is_empty() {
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
                                    .child("还没有保存的蓝图"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("套用预设模板，或在画布右键添加节点。"),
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
                for (idx, run) in self.runs.iter().enumerate() {
                    let run_id = run.id;
                    let active = self.view == ViewMode::Run && self.selected_run == Some(run_id);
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
                if self.runs.is_empty() {
                    run_list = run_list.child(
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("暂无运行记录。运行蓝图后，每个节点的检查点都会持久化在这里。"),
                    );
                }
                left = left.child(run_list);
            }
        }

        let notice_toast = self.notice.as_ref().map(|notice| {
            gpui_glint::components::NoticeToast::new("wf-notice-close", notice.clone())
                .error(self.notice_is_error)
                .on_dismiss(cx.listener(|this, _, _, cx| {
                    this.clear_workflow_notice();
                    cx.notify();
                }))
        });

        let main_content = match self.view {
            ViewMode::Workflow => self.render_blueprint_editor(dark, p, theme, node_tone_color, cx),
            ViewMode::Run => self.render_run_inspector(dark, p, theme, status_tone, stage_tone, status_pill, cx),
        };

        let right_pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(main_content)
            .when_some(notice_toast, |pane, toast| pane.child(toast));

        div().size_full().flex().child(left).child(right_pane)
    }
}

impl WorkflowView {
    fn render_blueprint_editor(
        &mut self,
        dark: bool,
        p: gpui_glint::theme::ThemePalette,
        theme: ThemePreset,
        node_tone_color: impl Fn(crate::workflow::NodeColorTone) -> u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_selected = self.selected_workflow.is_some();

        let mode_pill = |id: &'static str, label: &'static str, target: EditorMode| {
            let active = self.editor_mode == target;
            div()
                .id(id)
                .px(px(10.))
                .h(px(24.))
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

        let toolbar = div()
            .flex_shrink_0()
            .px_4()
            .py(px(10.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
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
                    .min_w_0()
                    .child(
                        div()
                            .w(px(220.))
                            .h(px(28.))
                            .px_2()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.workspace))
                            .flex()
                            .items_center()
                            .child(div().w_full().min_w_0().child(self.name.clone())),
                    )
                    .child(
                        div()
                            .p(px(2.))
                            .rounded(px(8.))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(mode_pill("wf-mode-visual", "蓝图画布", EditorMode::Visual))
                            .child(mode_pill("wf-mode-json", "JSON 源码", EditorMode::Json)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("模板：排查修复")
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
                    .child(
                        Button::new("模板：审查循环")
                            .size(ButtonSize::Small)
                            .kind(ButtonKind::Glass)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.apply_workflow_preset("review_loop", cx)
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
                        Button::new("保存")
                            .size(ButtonSize::Small)
                            .kind(ButtonKind::Gray)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_workflow_form(window, cx);
                            })),
                    )
                    .child(
                        Button::new(if has_selected {
                            "▶ 运行"
                        } else {
                            "▶ 保存并运行"
                        })
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Primary)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_selected_workflow(window, cx)
                        })),
                    ),
            );

        let body = match self.editor_mode {
            EditorMode::Visual => {
                let inspector = self.render_details_inspector(dark, p, theme, node_tone_color, cx);
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.blueprint.clone()),
                    )
                    .child(inspector)
                    .into_any_element()
            }
            EditorMode::Json => div()
                .id("workflow-json-editor")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p_5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text_muted))
                        .child("阶段 JSON 源码（切换回「蓝图画布」自动同步节点与连线）"),
                )
                .child(
                    div()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                        .font_family(gpui_glint::code_font::family())
                        .child(self.stages_json.clone()),
                )
                .into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(body)
            .into_any_element()
    }

    fn render_details_inspector(
        &mut self,
        dark: bool,
        p: gpui_glint::theme::ThemePalette,
        theme: ThemePreset,
        node_tone_color: impl Fn(crate::workflow::NodeColorTone) -> u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field_box = |label: &'static str, content: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text_muted))
                        .child(label),
                )
                .child(content)
        };
        let input_shell = |child: AnyElement| {
            div()
                .px_2()
                .py_1()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.workspace))
                .child(child)
                .into_any_element()
        };

        let selected_stage_idx = self
            .selected_node_id
            .as_deref()
            .filter(|id| *id != blueprint_bridge::START_NODE_ID)
            .and_then(|id| self.stage_drafts.iter().position(|d| d.key == id));

        let mut panel = div()
            .id("workflow-blueprint-inspector")
            .w(px(336.))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(p.border))
            .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
            .overflow_y_scroll()
            .track_scroll(&self.inspector_scroll)
            .p_4()
            .flex()
            .flex_col()
            .gap_3();

        if let Some(idx) = selected_stage_idx {
            let total_stages = self.stage_drafts.len();
            let stage_ids: Vec<String> = self
                .stage_drafts
                .iter()
                .map(|d| d.id.read(cx).value().trim().to_owned())
                .collect();
            let draft = &self.stage_drafts[idx];
            let current_kind = draft.kind_id.clone();
            let descriptors = list_node_descriptors();
            let current_desc = descriptors
                .iter()
                .find(|d| d.kind_id == current_kind)
                .cloned();
            let type_color = current_desc
                .as_ref()
                .map(|d| node_tone_color(d.tone))
                .unwrap_or(p.accent);

            let mut type_bar = div()
                .p(px(2.))
                .rounded(px(7.))
                .bg(rgb(p.surface_subtle))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(2.));
            for desc in &descriptors {
                let selected = desc.kind_id == current_kind;
                let kind_for_click = desc.kind_id;
                let color = node_tone_color(desc.tone);
                type_bar = type_bar.child(
                    div()
                        .id(SharedString::from(format!("wf-insp-type-{}", desc.kind_id)))
                        .flex_1()
                        .min_w(px(54.))
                        .h(px(24.))
                        .px_1()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .when(selected, |el| {
                            el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(color))
                        })
                        .when(!selected, |el| {
                            el.text_color(rgb(p.text_muted))
                                .hover(|s| s.text_color(rgb(p.text)))
                        })
                        .child(desc.label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_stage_draft_kind(idx, kind_for_click, cx);
                        })),
                );
            }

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
            let token_chips = div()
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(tokens.into_iter().enumerate().map(|(t_idx, token)| {
                    let token_click = token.clone();
                    div()
                        .id(SharedString::from(format!("wf-insp-tok-{idx}-{t_idx}")))
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface_subtle))
                        .cursor_pointer()
                        .font_family(gpui_glint::code_font::family())
                        .text_size(px(10.))
                        .text_color(rgb(p.accent))
                        .hover(|s| s.bg(rgb(p.accent_tint)))
                        .child(token)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.insert_stage_token(idx, &token_click, cx);
                        }))
                }));

            panel = panel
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
                                        .size(px(8.))
                                        .rounded_full()
                                        .bg(rgb(type_color)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("节点属性 · {:02}", idx + 1)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("工作流属性")
                                        .size(ButtonSize::Mini)
                                        .kind(ButtonKind::Plain)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.selected_node_id = None;
                                            this.blueprint
                                                .update(cx, |bp, cx| bp.set_selected_node(None, cx));
                                            cx.notify();
                                        })),
                                )
                                .when(idx > 0, |row| {
                                    row.child(
                                        Button::new("↑")
                                            .size(ButtonSize::Mini)
                                            .kind(ButtonKind::Plain)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.move_workflow_stage(idx, -1, cx);
                                            })),
                                    )
                                })
                                .when(idx + 1 < total_stages, |row| {
                                    row.child(
                                        Button::new("↓")
                                            .size(ButtonSize::Mini)
                                            .kind(ButtonKind::Plain)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.move_workflow_stage(idx, 1, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("移除")
                                        .size(ButtonSize::Mini)
                                        .kind(ButtonKind::Plain)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_workflow_stage(idx, cx);
                                        })),
                                ),
                        ),
                )
                .child(type_bar)
                .child(field_box("阶段名称", input_shell(draft.name.clone().into_any_element())))
                .child(field_box(
                    "阶段 ID",
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.workspace))
                        .font_family(gpui_glint::code_font::family())
                        .child(draft.id.clone())
                        .into_any_element(),
                ));

            // Schema-driven dynamic fields rendered from NodeDescriptor::fields.
            let mut has_token_prompt = false;
            if let Some(desc) = &current_desc {
                for field in &desc.fields {
                    let Some((_, ctrl)) = draft.fields.iter().find(|(k, _)| k == field.key) else {
                        continue;
                    };
                    match (&field.widget, ctrl) {
                        (FieldWidget::Text { monospace, .. }, FieldControl::Text(entry)) => {
                            let shell = div()
                                .px_2()
                                .py_1()
                                .rounded(px(7.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.workspace))
                                .when(*monospace, |el| {
                                    el.font_family(gpui_glint::code_font::family())
                                })
                                .child(entry.clone())
                                .into_any_element();
                            panel = panel.child(field_box(field.label, shell));
                        }
                        (FieldWidget::Number { .. }, FieldControl::Text(entry)) => {
                            panel = panel.child(field_box(
                                field.label,
                                input_shell(entry.clone().into_any_element()),
                            ));
                        }
                        (FieldWidget::Segmented { options }, FieldControl::StringVal(current)) => {
                            let mut seg_bar = div()
                                .p(px(2.))
                                .rounded(px(7.))
                                .bg(rgb(p.surface_subtle))
                                .flex()
                                .items_center()
                                .gap(px(2.));
                            let field_key = field.key.to_owned();
                            for (val, label) in options {
                                let active = current == val;
                                let val_owned = (*val).to_owned();
                                let fk = field_key.clone();
                                seg_bar = seg_bar.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "wf-fld-{idx}-{}-{val}",
                                            field.key
                                        )))
                                        .flex_1()
                                        .h(px(24.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .when(active, |el| {
                                            el.bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(p.accent))
                                        })
                                        .when(!active, |el| {
                                            el.text_color(rgb(p.text_muted))
                                                .hover(|s| s.text_color(rgb(p.text)))
                                        })
                                        .child(*label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(d) = this.stage_drafts.get_mut(idx)
                                                && let Some((_, FieldControl::StringVal(s))) =
                                                    d.fields.iter_mut().find(|(k, _)| k == &fk)
                                            {
                                                *s = val_owned.clone();
                                                this.sync_editor_blueprint(false, cx);
                                                cx.notify();
                                            }
                                        })),
                                );
                            }
                            panel = panel.child(field_box(field.label, seg_bar.into_any_element()));
                        }
                        (
                            FieldWidget::Toggle {
                                active_label,
                                inactive_label,
                                danger_accent,
                            },
                            FieldControl::BoolVal(checked),
                        ) => {
                            let is_on = *checked;
                            let accent = if *danger_accent {
                                theme.tokens().danger
                            } else {
                                p.accent
                            };
                            let fk = field.key.to_owned();
                            let pill = div()
                                .id(SharedString::from(format!("wf-tgl-{idx}-{}", field.key)))
                                .h(px(28.))
                                .px_2()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(if is_on { accent } else { p.border }))
                                .bg(rgb(if is_on && !*danger_accent {
                                    p.accent_tint
                                } else {
                                    p.workspace
                                }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(if is_on { accent } else { p.text_muted }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = this.stage_drafts.get_mut(idx)
                                        && let Some((_, FieldControl::BoolVal(b))) =
                                            d.fields.iter_mut().find(|(k, _)| k == &fk)
                                    {
                                        *b = !*b;
                                        this.sync_editor_blueprint(false, cx);
                                        cx.notify();
                                    }
                                }))
                                .child(if is_on { *active_label } else { *inactive_label })
                                .into_any_element();
                            panel = panel.child(field_box(field.label, pill));
                        }
                        (
                            FieldWidget::Prompt {
                                monospace,
                                allow_tokens,
                                ..
                            },
                            FieldControl::Prompt(editor),
                        ) => {
                            if *allow_tokens {
                                has_token_prompt = true;
                            }
                            panel = panel.child(field_box(
                                field.label,
                                div()
                                    .p_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.workspace))
                                    .when(*monospace, |el| {
                                        el.font_family(gpui_glint::code_font::family())
                                    })
                                    .child(editor.clone())
                                    .into_any_element(),
                            ));
                        }
                        _ => {}
                    }
                }
            }

            if has_token_prompt {
                panel = panel.child(field_box(
                    "插入变量（自动连接数据线）",
                    token_chips.into_any_element(),
                ));
            }
        } else {
            let project_label = self
                .active_project
                .as_ref()
                .map(gpui_glint::paths::display_path)
                .unwrap_or_else(|| "未选择项目（请先在会话页打开项目）".into());
            panel = panel
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("工作流属性与启动"),
                )
                .child(field_box(
                    "用途描述",
                    input_shell(self.description.clone().into_any_element()),
                ))
                .child(field_box(
                    "目标项目",
                    div()
                        .px_2()
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(rgb(p.surface_subtle))
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .truncate()
                        .child(project_label)
                        .into_any_element(),
                ))
                .child(field_box(
                    "启动输入 ({{input}})",
                    div()
                        .p_2()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.workspace))
                        .child(self.run_input.clone())
                        .into_any_element(),
                ));
        }

        // Always offer quick-add node actions at the bottom of the inspector.
        panel = panel.child(
            div()
                .mt_2()
                .pt_3()
                .border_t_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text_muted))
                        .child("快速添加节点"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(list_node_descriptors().into_iter().map(|desc| {
                            let kind_id = desc.kind_id;
                            Button::new(format!("＋ {}", desc.label))
                                .size(ButtonSize::Mini)
                                .kind(ButtonKind::Glass)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_workflow_stage(kind_id, cx);
                                }))
                        })),
                ),
        );

        panel.into_any_element()
    }

    fn render_run_inspector(
        &mut self,
        dark: bool,
        p: gpui_glint::theme::ThemePalette,
        theme: ThemePreset,
        status_tone: impl Fn(RunStatus) -> StatusTone,
        stage_tone: impl Fn(StageStatus) -> StatusTone,
        status_pill: impl Fn(&'static str, StatusTone) -> gpui::Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut right = div()
            .id("workflow-detail")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_5()
            .flex()
            .flex_col()
            .gap_4();

        if let Some(run) = self
            .selected_run
            .and_then(|id| self.runs.iter().find(|r| r.id == id))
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
                                .child(status_pill(run.status.label(), status_tone(run.status))),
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
                                                this.resume_workflow_run(run_id, true, None, cx)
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
                            gpui_glint::paths::display_path(&run.project),
                            run.id
                        )),
                )
                .child(
                    div()
                        .h(px(260.))
                        .w_full()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .overflow_hidden()
                        .child(self.run_blueprint.clone()),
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
                                .child(self.approval_comment.clone()),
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
                let highlighted = self.selected_run_stage == Some(idx);
                let elapsed = if stage.elapsed_ms > 0 {
                    format!(" · {:.1}s", stage.elapsed_ms as f64 / 1000.)
                } else {
                    String::new()
                };
                let mut card = div()
                    .p_3()
                    .rounded(px(10.))
                    .border(px(if highlighted { 2. } else { 1. }))
                    .border_color(rgb(if highlighted { p.accent } else { p.border }))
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
                                                "{}. {} ({}){}",
                                                idx + 1,
                                                stage.stage_name,
                                                stage.stage_id,
                                                if stage.iteration > 1 {
                                                    format!(" · 第 {} 轮", stage.iteration)
                                                } else {
                                                    String::new()
                                                }
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!("{}{elapsed}", stage.kind_label)),
                                    ),
                            )
                            .child(status_pill(stage.status.label(), stage_tone(stage.status))),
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
                            .font_family(gpui_glint::code_font::family())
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
                    .child("请从左侧选择一个工作流运行记录查看蓝图执行详情。"),
            );
        }
        right.into_any_element()
    }
}
