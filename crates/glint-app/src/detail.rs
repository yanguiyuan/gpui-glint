use crate::{
    Applications,
    backend::{Action, BinaryOrigin, Manager, Operation, Row},
    catalog::{Tool, tool_icon},
};
use gpui::{ClipboardItem, Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Icon, IndeterminateProgressBar};

impl Applications {
    pub(crate) fn render_detail_inspector(
        &self,
        tool: &Tool,
        rows: &[Row],
        in_dialog: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let tool_id = tool.id.clone();

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .min_w_0()
                    .child(
                        div()
                            .size(px(36.))
                            .flex_shrink_0()
                            .rounded(px(9.))
                            .bg(rgb(t.accent_tint))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(tool_icon(tool).render(19.).text_color(rgb(t.accent))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(px(14.5))
                                    .truncate()
                                    .child(tool.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_muted))
                                    .child(tool.category.label()),
                            ),
                    ),
            )
            .child(
                Button::new("")
                    .icon(Icon::Close)
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Mini)
                    .theme(self.theme(cx))
                    .render()
                    .id("apps-detail-close")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.inspected_tool = None;
                        cx.notify();
                    })),
            );

        let mut body = div()
            .id("apps-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_secondary))
                    .child(tool.description.clone()),
            );

        // Quick metadata / homepage
        if let Some(url) = &tool.homepage {
            let url_clone = url.clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("访问官网")
                            .icon(Icon::External)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-detail-homepage")
                            .on_click(move |_, _, cx| cx.open_url(&url_clone)),
                    )
                    .when(tool.plugin.is_some(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(format!("插件: {}", tool.plugin.as_deref().unwrap_or(""))),
                        )
                    }),
            );
        }

        // Resolved executable path & conflict diagnostic
        if let Some(bin) = self.inventory.resolved_bins.get(&tool.id) {
            let path_str = bin.path.display().to_string();
            let path_copy = path_str.clone();
            let mise_installed = rows.iter().any(|r| r.manager == Manager::Mise && r.version.is_some());
            let conflict = mise_installed && bin.origin != BinaryOrigin::Mise;
            body = body.child(
                div()
                    .rounded(px(8.))
                    .p_2p5()
                    .bg(rgb(if conflict {
                        t.warning_tint
                    } else {
                        t.surface_subtle
                    }))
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
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(if conflict {
                                        t.warning
                                    } else {
                                        t.text_secondary
                                    }))
                                    .child(if conflict {
                                        format!("PATH 冲突 · 当前命中 {}", bin.origin.label())
                                    } else {
                                        format!("当前生效路径 · {}", bin.origin.label())
                                    }),
                            )
                            .child(
                                Button::new("复制")
                                    .icon(Icon::Copy)
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id("apps-detail-copy-path")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            path_copy.clone(),
                                        ));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(path_str),
                    )
                    .when(conflict, |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(t.warning))
                                .child("已通过 mise 安装但未优先命中，请检查 shell 是否执行 mise activate。"),
                        )
                    }),
            );
        }

        // Source switcher for uninstalled tools with multiple available managers
        let all_uninstalled = !rows.is_empty() && rows.iter().all(|r| r.version.is_none());
        let managers = self.inventory.available_managers_for(tool);
        if all_uninstalled && managers.len() > 1 {
            let current_mgr = rows[0].manager;
            let mut pills = div().flex().flex_wrap().gap_1p5();
            for (mgr, pkg) in &managers {
                let mgr = *mgr;
                let selected = mgr == current_mgr;
                let tid = tool.id.clone();
                pills = pills.child(
                    Button::new(format!("{} ({})", mgr.short_name(), pkg))
                        .kind(if selected {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Tinted
                        })
                        .size(ButtonSize::Mini)
                        .theme(self.theme(cx))
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("apps-pref-{}-{:?}", tid, mgr).into(),
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.preferred_manager.insert(tid.clone(), mgr);
                            cx.notify();
                        })),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text_secondary))
                            .child("安装来源"),
                    )
                    .child(pills),
            );
        }

        // Installed / active rows & actions
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(t.text_secondary))
                        .child("当前状态与操作"),
                )
                .children(rows.iter().enumerate().map(|(idx, row)| {
                    let installed = row.version.is_some();
                    let active_job = self.active(row);
                    let mut card = div()
                        .rounded(px(8.))
                        .p_2p5()
                        .bg(rgb(t.surface_subtle))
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
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(format!("{} · {}", row.manager.name(), row.package)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .px_1p5()
                                        .rounded(px(4.))
                                        .bg(rgb(if row.outdated.is_some() {
                                            t.warning_tint
                                        } else if installed {
                                            t.success_tint
                                        } else {
                                            t.surface
                                        }))
                                        .text_color(rgb(if row.outdated.is_some() {
                                            t.warning
                                        } else if installed {
                                            t.success
                                        } else {
                                            t.text_muted
                                        }))
                                        .child(if let Some(latest) = &row.outdated {
                                            format!(
                                                "{} → {}",
                                                row.active_version().unwrap_or(""),
                                                latest
                                            )
                                        } else if let Some(v) = row.active_version() {
                                            v.to_string()
                                        } else {
                                            "未安装".into()
                                        }),
                                ),
                        );

                    if !row.old_versions.is_empty() {
                        let cleanup_op = Operation(row.clone(), Action::BrewCleanupFormula);
                        card = card.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(t.warning))
                                        .child(format!("残留旧版本: {}", row.old_versions.join(", "))),
                                )
                                .child(
                                    Button::new("清理旧版")
                                        .kind(ButtonKind::Tinted)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id(gpui::ElementId::Name(
                                            format!("apps-detail-cleanup-{idx}").into(),
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.pending = Some(cleanup_op.clone());
                                            cx.notify();
                                        })),
                                ),
                        );
                    }

                    // Action buttons & command preview
                    let preview_op = Operation(
                        row.clone(),
                        if installed {
                            Action::Update
                        } else {
                            Action::Install
                        },
                    );
                    let preview_text = preview_op.preview();
                    let preview_copy = preview_text.clone();
                    let mut btns = div().flex().flex_wrap().gap_1p5();
                    if let Some(job) = active_job {
                        let id = job.id;
                        btns = btns.child(
                            Button::new(format!("{}中 · 查看日志", job.label_action()))
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Mini)
                                .theme(self.theme(cx))
                                .render()
                                .id(gpui::ElementId::Name(format!("apps-detail-job-{id}").into()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.selected = Some(id);
                                    this.drawer_open = true;
                                    cx.notify();
                                })),
                        );
                    } else if row.available {
                        if installed {
                            let up_op = Operation(row.clone(), Action::Update);
                            let rm_op = Operation(row.clone(), Action::Remove);
                            btns = btns
                                .child(
                                    Button::new(if row.outdated.is_some() {
                                        "立即更新"
                                    } else {
                                        "更新到最新"
                                    })
                                    .kind(if row.outdated.is_some() {
                                        ButtonKind::Primary
                                    } else {
                                        ButtonKind::Tinted
                                    })
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id(gpui::ElementId::Name(
                                        format!("apps-detail-up-{idx}").into(),
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.pending = Some(up_op.clone());
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    Button::new("卸载")
                                        .kind(ButtonKind::DangerTinted)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id(gpui::ElementId::Name(
                                            format!("apps-detail-rm-{idx}").into(),
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.pending = Some(rm_op.clone());
                                            cx.notify();
                                        })),
                                );
                        } else {
                            let inst_op = Operation(row.clone(), Action::Install);
                            btns = btns.child(
                                Button::new("安装")
                                    .kind(ButtonKind::Primary)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id(gpui::ElementId::Name(
                                        format!("apps-detail-inst-{idx}").into(),
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.pending = Some(inst_op.clone());
                                        cx.notify();
                                    })),
                            );
                        }
                    }

                    card = card.child(btns).child(
                        div()
                            .mt_1()
                            .rounded(px(6.))
                            .px_2()
                            .py_1()
                            .bg(rgb(t.surface))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(10.5))
                                    .text_color(rgb(t.text_muted))
                                    .child(preview_text),
                            )
                            .child(
                                Button::new("")
                                    .icon(Icon::Copy)
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id(gpui::ElementId::Name(
                                        format!("apps-detail-copy-cmd-{idx}").into(),
                                    ))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            preview_copy.clone(),
                                        ));
                                    }),
                            ),
                    );
                    card
                })),
        );

        // Local non-global mise versions
        let mise_supported = self.inventory.has_mise() && self.inventory.registry.contains(&tool.id);
        let local_vers: Vec<String> = rows
            .iter()
            .find(|r| r.manager == Manager::Mise)
            .map(|r| r.local_versions.clone())
            .unwrap_or_default();
        if mise_supported && !local_vers.is_empty() {
            let base_row = rows
                .iter()
                .find(|r| r.manager == Manager::Mise)
                .cloned()
                .unwrap_or_else(|| rows[0].clone());
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text_secondary))
                            .child("本地其他已安装版本 (mise)"),
                    )
                    .children(local_vers.into_iter().map(|ver| {
                        let use_op = Operation(
                            base_row.clone(),
                            Action::UseGlobalVersion(ver.clone()),
                        );
                        let rm_op = Operation(
                            base_row.clone(),
                            Action::RemoveMiseVersion(ver.clone()),
                        );
                        div()
                            .id(gpui::ElementId::Name(
                                format!("apps-local-row-{ver}").into(),
                            ))
                            .rounded(px(6.))
                            .px_2()
                            .py_1p5()
                            .bg(rgb(t.surface_subtle))
                            .hover(|s| s.bg(rgb(t.surface_hover)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().text_size(px(11.5)).child(ver.clone()))
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        Button::new("设为全局")
                                            .kind(ButtonKind::Tinted)
                                            .size(ButtonSize::Mini)
                                            .theme(self.theme(cx))
                                            .render()
                                            .id(gpui::ElementId::Name(
                                                format!("apps-local-use-{ver}").into(),
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pending = Some(use_op.clone());
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("删除")
                                            .kind(ButtonKind::DangerTinted)
                                            .size(ButtonSize::Mini)
                                            .theme(self.theme(cx))
                                            .render()
                                            .id(gpui::ElementId::Name(
                                                format!("apps-local-rm-{ver}").into(),
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pending = Some(rm_op.clone());
                                                cx.notify();
                                            })),
                                    ),
                            )
                    })),
            );
        }

        // Remote version picker (mise ls-remote)
        if mise_supported {
            let loading = self.loading_versions.as_deref() == Some(tool.id.as_str());
            let cached = self.remote_versions.get(&tool.id);
            let base_row = rows
                .iter()
                .find(|r| r.manager == Manager::Mise)
                .cloned()
                .unwrap_or_else(|| Row {
                    tool: tool.clone(),
                    manager: Manager::Mise,
                    package: tool.id.clone(),
                    version: None,
                    active_ver: None,
                    outdated: None,
                    old_versions: Vec::new(),
                    local_versions: Vec::new(),
                    available: true,
                    mise_slots: Vec::new(),
                    bin_path: None,
                });
            let mut section = div()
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
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text_secondary))
                                .child("安装指定版本 (mise)"),
                        )
                        .child(
                            Button::new(if loading {
                                "加载中…"
                            } else if cached.is_some() {
                                "刷新版本"
                            } else {
                                "获取可用版本"
                            })
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-detail-fetch-versions")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.load_remote_versions(tool_id.clone(), cx);
                            })),
                        ),
                );
            if loading {
                section = section.child(
                    IndeterminateProgressBar::new("apps-versions-progress").theme(self.theme(cx)),
                );
            } else if let Some(result) = cached {
                match result {
                    Ok(versions) if !versions.is_empty() => {
                        let mut grid = div().flex().flex_wrap().gap_1();
                        for v in versions.iter().take(24) {
                            let op = Operation(
                                base_row.clone(),
                                Action::InstallVersion(v.clone()),
                            );
                            grid = grid.child(
                                Button::new(v.clone())
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id(gpui::ElementId::Name(
                                        format!("apps-remote-ver-{v}").into(),
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.pending = Some(op.clone());
                                        cx.notify();
                                    })),
                            );
                        }
                        section = section.child(grid);
                    }
                    Ok(_) => {
                        section = section.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child("未找到可选版本"),
                        );
                    }
                    Err(e) => {
                        section = section.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.danger))
                                .child(e.clone()),
                        );
                    }
                }
            }
            body = body.child(section);
        }

        let mut panel = div()
            .debug_selector(|| "apps-detail-panel".into())
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(body);
        if !in_dialog {
            panel = panel
                .w(px(310.))
                .flex_shrink_0()
                .h_full()
                .p_3()
                .border_l_1()
                .border_color(rgb(t.border_subtle))
                .bg(rgb(t.surface));
        } else {
            panel = panel.max_h(px(520.));
        }
        panel
    }
}
