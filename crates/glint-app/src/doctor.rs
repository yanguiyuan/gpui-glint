use crate::{
    Applications,
    backend::{Action, MaintenanceOp, Manager, Operation, Row},
    workspace,
};
use gpui::{ClipboardItem, Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Dialog, Icon};

impl Applications {
    pub(crate) fn render_doctor_view(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let conflicts = &self.cache.path_conflicts;
        let brew_old_count: usize = self
            .inventory
            .formulas
            .iter()
            .filter(|(_, v)| v.split_whitespace().count() > 1)
            .count();

        let card = |title: &str, body: gpui::Div| {
            div()
                .w_full()
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(t.border_subtle))
                .bg(rgb(t.surface))
                .p_3p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .child(body)
        };

        let mgr_row = |name: &str, present: bool, version: Option<String>, path: Option<String>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .py_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .bg(rgb(if present { t.success } else { t.warning })),
                        )
                        .child(div().font_weight(gpui::FontWeight::MEDIUM).child(name.to_string()))
                        .when_some(path, |d, p| {
                            d.child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_muted))
                                    .child(p),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(if present { t.success } else { t.text_muted }))
                        .child(if present {
                            version.unwrap_or_else(|| "已安装".into())
                        } else {
                            "未检测到".into()
                        }),
                )
        };

        let mut managers_body = div().flex().flex_col().gap_1().child(mgr_row(
            "mise",
            self.inventory.has_mise(),
            self.inventory.mise_version.clone(),
            self.inventory.mise_path().map(|p| p.display().to_string()),
        ));
        if !cfg!(windows) {
            managers_body = managers_body.child(mgr_row(
                "Homebrew",
                self.inventory.has_brew(),
                self.inventory.brew_version.clone(),
                self.inventory.brew_path().map(|p| p.display().to_string()),
            ));
        } else {
            managers_body = managers_body.child(mgr_row(
                "WinGet",
                self.inventory.has_winget(),
                self.inventory.winget_version.clone(),
                self.inventory.winget_path().map(|p| p.display().to_string()),
            ));
        }
        if self.inventory.has_mise() {
            let activate_cmd = "eval \"$(mise activate zsh)\"";
            managers_body = managers_body.child(
                div()
                    .mt_1()
                    .rounded(px(7.))
                    .p_2()
                    .bg(rgb(if self.inventory.mise_shims_in_path {
                        t.success_tint
                    } else {
                        t.warning_tint
                    }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(if self.inventory.mise_shims_in_path {
                                t.success
                            } else {
                                t.warning
                            }))
                            .child(if self.inventory.mise_shims_in_path {
                                "mise shims 已在当前 PATH 中生效"
                            } else {
                                "当前进程 PATH 未包含 mise shims（请确认 shell 已执行 activate）"
                            }),
                    )
                    .child(
                        Button::new("复制激活命令")
                            .icon(Icon::Copy)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-doctor-copy-activate")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    activate_cmd.into(),
                                ));
                            }),
                    ),
            );
        }

        // PATH conflicts card
        let conflicts_body = if conflicts.is_empty() {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(12.))
                .text_color(rgb(t.success))
                .child(Icon::CheckCircle.render(15.))
                .child("未检测到 mise 工具被其他来源路径覆盖")
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(conflicts.iter().map(|c| {
                    div()
                        .rounded(px(6.))
                        .px_2p5()
                        .py_1p5()
                        .bg(rgb(t.warning_tint))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(t.warning))
                                        .child(format!(
                                            "{} · 实际命中 {} 来源",
                                            c.tool_name,
                                            c.origin.label()
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(t.text_muted))
                                        .child(c.resolved.display().to_string()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(t.warning))
                                .child("PATH 优先级较低"),
                        )
                }))
        };

        // Proxy status card
        let proxy_body = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(12.))
            .child(
                div()
                    .text_color(rgb(t.text_secondary))
                    .child(
                        self.last_proxy_status
                            .clone()
                            .unwrap_or_else(|| "执行操作或检查更新时将自动读取系统代理配置".into()),
                    ),
            )
            .child(
                Button::new("检测代理")
                    .icon(Icon::Refresh)
                    .kind(ButtonKind::Tinted)
                    .size(ButtonSize::Mini)
                    .theme(self.theme(cx))
                    .render()
                    .id("apps-doctor-detect-proxy")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.detect_proxy_now(cx);
                    })),
            );

        // Cleanup & cache maintenance card
        let mut maint_btns = div().flex().flex_wrap().gap_2();
        if self.inventory.has_brew() {
            maint_btns = maint_btns.child(
                Button::new(if brew_old_count > 0 {
                    format!("清理 Homebrew ({brew_old_count} 个含旧版)")
                } else {
                    "清理 Homebrew 缓存".into()
                })
                .icon(Icon::Trash)
                .kind(if brew_old_count > 0 {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Tinted
                })
                .size(ButtonSize::Small)
                .theme(self.theme(cx))
                .render()
                .id("apps-maint-brew-cleanup")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pending_maintenance = Some(MaintenanceOp::BrewCleanup);
                    cx.notify();
                })),
            );
        }
        if self.inventory.has_mise() {
            maint_btns = maint_btns
                .child(
                    Button::new("清理未引用 mise 版本")
                        .icon(Icon::Trash)
                        .kind(ButtonKind::Tinted)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .id("apps-maint-mise-prune")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending_maintenance = Some(MaintenanceOp::MisePrune);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("清空 mise 下载缓存")
                        .icon(Icon::Trash)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .id("apps-maint-mise-cache")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending_maintenance = Some(MaintenanceOp::MiseCacheClear);
                            cx.notify();
                        })),
                );
        }

        let maint_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child("释放磁盘空间并清理过期的安装包残留与下载缓存。每项操作前均可核对将执行的命令。"),
            )
            .child(maint_btns);

        let mut eco_body = div().flex().flex_col().gap_1();
        let mut any_eco = false;
        for &mgr in Manager::ECOSYSTEM_ALL {
            let path = self.inventory.manager_path(mgr);
            let count = self.inventory.ecosystem_count(mgr);
            if path.is_some() || count > 0 {
                any_eco = true;
                eco_body = eco_body.child(mgr_row(
                    mgr.name(),
                    path.is_some(),
                    Some(format!("{count} 个包")),
                    path.map(|p| p.display().to_string()),
                ));
            }
        }
        if !any_eco {
            eco_body = eco_body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child("未检测到 npm、pnpm、Bun、Cargo、uv、pipx 或 Go 全局工具"),
            );
        }

        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut scroll = div()
            .id("apps-doctor-view")
            .debug_selector(|| "apps-doctor-view".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(card("软件包管理器状态", managers_body))
            .child(card("语言生态工具源 (npm / pnpm / Bun / Cargo / uv / pipx / Go)", eco_body))
            .child(card("PATH 与冲突诊断", conflicts_body))
            .child(card("代理与网络环境", proxy_body))
            .child(card("缓存与磁盘清理", maint_body));

        #[cfg(target_os = "macos")]
        {
            let [xcode, clt] = &self.inventory.apple_versions;
            let apple_body = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_size(px(12.))
                        .child(format!("Xcode  {}", xcode.as_deref().unwrap_or("未检测到")))
                        .child(
                            div()
                                .text_color(rgb(t.text_muted))
                                .child(format!(
                                    "Command Line Tools  {}",
                                    clt.as_deref().unwrap_or("未检测到")
                                )),
                        ),
                )
                .child(self.apple_buttons(theme));
            scroll = scroll.child(card("Apple 开发工具 (Xcode & CLT)", apple_body));
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("环境诊断"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(t.text_muted))
                                    .child("检查管理器状态、PATH 冲突、代理设置与缓存清理"),
                            ),
                    )
                    .child(
                        Button::new("导出/导入环境快照")
                            .icon(Icon::Download)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-doctor-snapshot")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.snapshot_open = true;
                                this.snapshot_import_feedback = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(scroll)
    }

    pub(crate) fn render_workspace_view(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let report = &self.workspace_report;
        let scanning = self.scanning;
        let missing = if scanning {
            0
        } else {
            report.requirements.iter().filter(|r| !r.satisfied).count()
        };

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("项目工具链"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(t.text_muted))
                            .child(
                                report
                                    .root
                                    .as_ref()
                                    .map(gpui_glint::paths::display_path)
                                    .unwrap_or_else(|| "尚未关联活跃项目目录".into()),
                            ),
                    ),
            );
        if report.has_mise_config
            && self.inventory.has_mise()
            && let Some(root) = report.root.clone()
        {
            header = header.child(
                Button::new("执行 mise install 同步")
                    .icon(Icon::Download)
                    .kind(if missing > 0 {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Tinted
                    })
                    .size(ButtonSize::Small)
                    .theme(self.theme(cx))
                    .render()
                    .id("apps-ws-sync")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pending_maintenance =
                            Some(MaintenanceOp::WorkspaceMiseInstall(root.clone()));
                        cx.notify();
                    })),
            );
        }

        let mut body = div()
            .id("apps-workspace-view")
            .debug_selector(|| "apps-workspace-view".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();

        if report.root.is_none() {
            body = body.child(
                div()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("未检测到活跃工作区"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.text_muted))
                            .child("在工作台打开项目后，此处会自动识别 mise.toml、.tool-versions、rust-toolchain.toml、.nvmrc、.python-version 与 package.json。"),
                    ),
            );
        } else if report.requirements.is_empty() {
            body = body.child(
                div()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .p_5()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child("当前项目目录下未发现工具链版本配置文件。"),
            );
        } else {
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(report.config_files.iter().map(|f| {
                        div()
                            .px_2()
                            .py(px(2.))
                            .rounded(px(999.))
                            .bg(rgb(t.surface_subtle))
                            .text_size(px(11.))
                            .text_color(rgb(t.text_secondary))
                            .child(f.clone())
                    })),
            );
            for (idx, req) in report.requirements.iter().enumerate() {
                let tool_id = req.tool_id.clone();
                let requested = req.requested.clone();
                let can_install = !scanning
                    && !req.satisfied
                    && self.inventory.has_mise()
                    && self.inventory.registry.contains(&req.tool_id);
                let tool = self
                    .tools
                    .iter()
                    .find(|t| t.id == req.tool_id)
                    .cloned();
                let mut item = div()
                    .id(gpui::ElementId::Name(
                        format!("apps-ws-row-{idx}").into(),
                    ))
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(t.surface))
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(
                                                tool.as_ref()
                                                    .map(|t| t.name.clone())
                                                    .unwrap_or_else(|| req.tool_id.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .px_1p5()
                                            .rounded(px(4.))
                                            .bg(rgb(t.surface_subtle))
                                            .text_color(rgb(t.text_secondary))
                                            .child(format!("要求 {}", req.requested)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(t.text_muted))
                                            .child(req.source_file.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(if scanning {
                                        t.text_muted
                                    } else if req.satisfied {
                                        t.success
                                    } else {
                                        t.warning
                                    }))
                                    .child(if scanning {
                                        "检测中…".into()
                                    } else if req.satisfied {
                                        format!(
                                            "已满足 · {}",
                                            req.installed_version.as_deref().unwrap_or("")
                                        )
                                    } else if let Some(v) = &req.installed_version {
                                        format!("版本不匹配 · 当前 {v}")
                                    } else {
                                        "未安装".into()
                                    }),
                            ),
                    );
                if can_install {
                    let row = Row {
                        tool: tool.unwrap_or_else(|| crate::catalog::Tool {
                            id: tool_id.clone(),
                            name: tool_id.clone(),
                            description: "项目依赖工具".into(),
                            category: crate::catalog::Category::OtherInstalled,
                            homepage: None,
                            executable: Some(tool_id.clone()),
                            plugin: None,
                            winget: None,
                            brew: None,
                            is_cask: false,
                            is_extra: true,
                        }),
                        manager: Manager::Mise,
                        package: tool_id,
                        version: None,
                        active_ver: None,
                        outdated: None,
                        old_versions: Vec::new(),
                        local_versions: Vec::new(),
                        available: true,
                        mise_slots: Vec::new(),
                        bin_path: None,
                    };
                    let ver = if requested == "latest" || requested == "lts" {
                        Action::Install
                    } else {
                        Action::InstallVersion(requested)
                    };
                    let op = Operation(row, ver);
                    item = item.child(
                        Button::new("安装")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(format!("apps-ws-inst-{idx}").into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(op.clone());
                                cx.notify();
                            })),
                    );
                }
                body = body.child(item);
            }
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(body)
    }

    pub(crate) fn render_snapshot_dialog(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let mise_toml = workspace::export_mise_toml(&self.inventory);
        let brewfile = workspace::export_brewfile(&self.inventory);
        let mise_copy = mise_toml.clone();
        let brew_copy = brewfile.clone();

        let body = div()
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
                            .text_size(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("环境快照导出与导入"),
                    )
                    .child(
                        Button::new("")
                            .icon(Icon::Close)
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-snap-close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.snapshot_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child("mise.toml (全局工具)"),
                            )
                            .child(
                                Button::new("复制 mise.toml")
                                    .icon(Icon::Copy)
                                    .kind(ButtonKind::Tinted)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id("apps-snap-copy-mise")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            mise_copy.clone(),
                                        ));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("apps-snap-mise-preview")
                            .max_h(px(110.))
                            .overflow_y_scroll()
                            .rounded(px(6.))
                            .bg(rgb(t.surface_subtle))
                            .p_2()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_secondary))
                            .child(mise_toml),
                    ),
            )
            .when(!cfg!(windows), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child("Brewfile (Formula & Cask)"),
                                )
                                .child(
                                    Button::new("复制 Brewfile")
                                        .icon(Icon::Copy)
                                        .kind(ButtonKind::Tinted)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id("apps-snap-copy-brew")
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                brew_copy.clone(),
                                            ));
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("apps-snap-brew-preview")
                                .max_h(px(110.))
                                .overflow_y_scroll()
                                .rounded(px(6.))
                                .bg(rgb(t.surface_subtle))
                                .p_2()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_secondary))
                                .child(if brewfile.is_empty() {
                                    "# 暂无已安装的 Homebrew 包".into()
                                } else {
                                    brewfile
                                }),
                        ),
                )
            })
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child("导入快照（支持粘贴 mise.toml / .tool-versions / Brewfile）"),
                    )
                    .child(self.snapshot_input.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                Button::new("从剪贴板导入并安装")
                                    .icon(Icon::Upload)
                                    .kind(ButtonKind::Tinted)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id("apps-snap-import-clip")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let text = cx
                                            .read_from_clipboard()
                                            .and_then(|item| item.text())
                                            .unwrap_or_default();
                                        this.import_snapshot_text(&text, cx);
                                    })),
                            )
                            .child(
                                Button::new("解析输入框")
                                    .kind(ButtonKind::Primary)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme(cx))
                                    .render()
                                    .id("apps-snap-import-input")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let text = this.snapshot_input.read(cx).value().to_string();
                                        this.import_snapshot_text(&text, cx);
                                    })),
                            ),
                    )
                    .when_some(self.snapshot_import_feedback.clone(), |d, msg| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text_muted))
                                .child(msg),
                        )
                    }),
            );

        let weak = cx.entity().downgrade();
        Dialog::new("apps-snapshot-dialog", body)
            .width(560.)
            .theme(self.theme(cx))
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.snapshot_open = false;
                    cx.notify();
                });
            })
            .render()
    }
}
