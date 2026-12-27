use crate::{
    Applications, Job, JobTarget,
    backend::{Action, Manager},
};
use gpui::{ClipboardItem, Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Dialog, Icon, IndeterminateProgressBar};

impl Applications {
    pub(crate) fn render_jobs_drawer(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme.tokens();
        let running = self.jobs.iter().filter(|j| j.result.is_none()).count();
        let has_done = self.jobs.iter().any(|j| j.result.is_some());

        let mut tabs = div()
            .id("apps-jobs")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1p5()
            .overflow_x_scroll();
        for job in self.jobs.iter().rev() {
            let id = job.id;
            let selected = self.selected == Some(id) && self.drawer_open;
            let (state, color) = match &job.result {
                None => ("进行中", t.accent),
                Some(Ok(())) => ("完成", t.success),
                Some(Err(e)) if e == "已取消" => ("已取消", t.text_muted),
                Some(Err(_)) => ("失败", t.danger),
            };
            tabs = tabs.child(
                div()
                    .id(("apps-job", id))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1()
                    .text_size(px(11.5))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(selected, |d| {
                        d.bg(rgb(t.surface)).border_1().border_color(rgb(t.border_subtle))
                    })
                    .when(!selected, |d| d.hover(|s| s.bg(rgb(t.surface_hover))))
                    .child(job.label())
                    .child(div().text_color(rgb(color)).child(state))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.selected == Some(id) && this.drawer_open {
                            this.drawer_open = false;
                        } else {
                            this.selected = Some(id);
                            this.drawer_open = true;
                        }
                        cx.notify();
                    })),
            );
        }

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(t.text_muted))
                    .child(if running > 0 {
                        format!("任务 ({running} 运行中)")
                    } else {
                        format!("任务 ({})", self.jobs.len())
                    }),
            )
            .child(tabs)
            .when(has_done, |d| {
                d.child(
                    Button::new("清理已完成")
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id("apps-jobs-clear-done")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.jobs.retain(|j| j.result.is_none());
                            if !this.jobs.iter().any(|j| Some(j.id) == this.selected) {
                                this.selected = this.jobs.last().map(|j| j.id);
                            }
                            if this.jobs.is_empty() {
                                this.drawer_open = false;
                            }
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("")
                    .icon(if self.drawer_open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronUp
                    })
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Mini)
                    .theme(self.theme)
                    .render()
                    .id("apps-jobs-toggle")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.drawer_open = !this.drawer_open;
                        if this.drawer_open && this.selected.is_none() {
                            this.selected = this.jobs.last().map(|j| j.id);
                        }
                        cx.notify();
                    })),
            );

        let mut area = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(rgb(t.border_subtle))
            .bg(rgb(t.surface_subtle))
            .px_3()
            .py_2()
            .text_size(px(12.))
            .child(header);

        if self.drawer_open
            && let Some(job) = self.jobs.iter().find(|j| Some(j.id) == self.selected)
        {
            let id = job.id;
            let is_running = job.result.is_none();
            let elapsed = job.elapsed_label();
            let logs_text = job.lines.iter().cloned().collect::<Vec<_>>().join("\n");
            let mut controls = div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(format!(
                            "{}  ·  {}",
                            elapsed,
                            job.proxy_status.as_deref().unwrap_or("正在检测代理…")
                        )),
                )
                .child(
                    Button::new("复制日志")
                        .icon(Icon::Copy)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id(("apps-job-copy", id))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(logs_text.clone()));
                        }),
                );
            if is_running {
                controls = controls.child(
                    Button::new("取消")
                        .kind(ButtonKind::DangerTinted)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id(("apps-job-cancel", id))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.cancel_job(id, cx);
                        })),
                );
            } else {
                if matches!(job.result, Some(Err(_))) {
                    let target = job.target.clone();
                    controls = controls.child(
                        Button::new("重试")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .id(("apps-job-retry", id))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.retry_target(target.clone(), cx);
                            })),
                    );
                }
                controls = controls.child(
                    Button::new("清除")
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id(("apps-job-rm", id))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.jobs.retain(|j| j.id != id);
                            this.selected = this.jobs.last().map(|j| j.id);
                            if this.jobs.is_empty() {
                                this.drawer_open = false;
                            }
                            cx.notify();
                        })),
                );
            }
            controls = controls.child(
                Button::new(if self.drawer_tall { "还原" } else { "展开" })
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Mini)
                    .theme(self.theme)
                    .render()
                    .id("apps-job-height")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.drawer_tall = !this.drawer_tall;
                        cx.notify();
                    })),
            );

            if is_running {
                area = area.child(IndeterminateProgressBar::new("apps-progress").theme(self.theme));
            }
            area = area.child(controls);
            if let Some(Err(err)) = &job.result {
                area = area.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(t.danger))
                        .child(err.clone()),
                );
                #[cfg(target_os = "macos")]
                if err.contains("Xcode") {
                    area = area.child(self.apple_buttons());
                }
            }
            area = area.child(
                div()
                    .id(("apps-output", job.id))
                    .w_full()
                    .max_h(px(if self.drawer_tall { 240. } else { 112. }))
                    .overflow_y_scroll()
                    .track_scroll(&job.scroll)
                    .rounded(px(6.))
                    .bg(rgb(t.surface))
                    .p_2()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_secondary))
                    .children(job.lines.iter().map(|line| div().child(line.clone()))),
            );
        }

        area
    }

    pub(crate) fn render_confirm_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = self.theme.tokens();
        let weak = cx.entity().downgrade();

        if let Some(op) = self.pending.clone() {
            let warning = match (op.0.manager, &op.1) {
                (Manager::Mise, _) if op.0.mise_slots.len() > 1 => {
                    "仅修改所选版本，保留其他全局版本配置。"
                }
                (Manager::Mise, Action::Remove) => {
                    "将移除全局配置和所选版本，依赖该版本的项目可能受到影响。"
                }
                (Manager::Mise, Action::RemoveMiseVersion(_)) => {
                    "将从本地删除该未激活版本，全局配置保持不变。"
                }
                (Manager::Mise, Action::UseGlobalVersion(_)) => {
                    "将所选本地版本设为 mise 全局默认值。"
                }
                (Manager::Mise, Action::InstallVersion(_)) => {
                    "将安装指定版本并设为 mise 全局默认值。"
                }
                (Manager::Mise, _) => "将最新版本设为 mise 全局默认值，项目级版本设置保持不变。",
                (Manager::Brew, Action::BrewCleanupFormula) => {
                    "将清理该 formula 的历史旧版本文件以释放磁盘空间。"
                }
                (Manager::Brew, Action::Remove) => {
                    "仅卸载所选 Homebrew 软件包，保留其他来源的安装。"
                }
                (Manager::BrewCask, Action::Remove) => {
                    "将卸载所选 Homebrew Cask 桌面应用。"
                }
                (Manager::BrewCask, _) => "通过 Homebrew Cask 安装或升级所选桌面应用。",
                (Manager::WinGet, Action::Remove) => {
                    "将卸载指定 WinGet 软件包，可能需要管理员权限。"
                }
                (Manager::WinGet, _) => {
                    "将通过 WinGet 操作指定软件包，可能需要管理员权限或在终端确认许可。"
                }
                (Manager::Scoop, Action::Remove) => "将卸载所选 Scoop 软件包。",
                (Manager::Scoop, _) => "将通过 Scoop 安装或更新所选开源软件包。",
                (Manager::Flatpak, Action::Remove) => "将卸载所选 Flatpak 应用。",
                (Manager::Flatpak, _) => "将通过 Flathub 安装或更新所选 Flatpak 应用。",
                (Manager::Mas, Action::Remove) => "将卸载所选 Mac App Store 应用。",
                (Manager::Mas, _) => "将通过 mas 安装或升级所选 Mac App Store 应用。",
                (Manager::Go, Action::Remove) => {
                    "将仅从 Go 二进制目录中删除该可执行文件。"
                }
                (mgr, Action::Remove) if mgr.is_ecosystem() => {
                    "将卸载所选语言生态全局工具，保留其他来源安装。"
                }
                (mgr, _) if mgr.is_ecosystem() => {
                    "将通过对应的语言生态管理器安装或升级全局工具。"
                }
                _ => "通过 Homebrew 修改所选软件包及其依赖。",
            };
            let title = match &op.1 {
                Action::InstallVersion(v) | Action::UseGlobalVersion(v) | Action::RemoveMiseVersion(v) => {
                    format!("{} {}@{v}", op.1.label(), op.0.tool.name)
                }
                _ => format!(
                    "{} {} · {}",
                    op.1.label(),
                    op.0.tool.name,
                    op.0.manager.name()
                ),
            };
            let preview = op.preview();
            let preview_copy = preview.clone();
            let kind = if op.1.is_destructive() {
                ButtonKind::Danger
            } else {
                ButtonKind::Primary
            };
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(px(12.5))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(rgb(t.text_muted)).child(warning))
                .child(
                    div()
                        .rounded(px(7.))
                        .bg(rgb(t.surface_subtle))
                        .p_2p5()
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text_secondary))
                                .child(preview),
                        )
                        .child(
                            Button::new("")
                                .icon(Icon::Copy)
                                .kind(ButtonKind::Ghost)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .id("apps-confirm-copy")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        preview_copy.clone(),
                                    ));
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("取消")
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .render()
                                .debug_selector(|| "apps-cancel".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(format!("确认{}", op.1.label()))
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(kind)
                                .render()
                                .debug_selector(|| "apps-confirm-ok".into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.pending.as_ref() == Some(&op) {
                                        this.run(op.clone(), cx);
                                    }
                                })),
                        ),
                );
            return Some(
                Dialog::new("apps-confirm-dialog", body)
                    .width(460.)
                    .theme(self.theme)
                    .on_close(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.pending = None;
                            cx.notify();
                        });
                    })
                    .render(),
            );
        }

        if let Some(op) = self.pending_maintenance.clone() {
            let preview = op.preview();
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(px(12.5))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(op.label()),
                )
                .child(
                    div()
                        .rounded(px(7.))
                        .bg(rgb(t.surface_subtle))
                        .p_2p5()
                        .text_size(px(11.5))
                        .text_color(rgb(t.text_secondary))
                        .child(preview),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("取消")
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .render()
                                .debug_selector(|| "apps-cancel".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_maintenance = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("确认执行")
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Primary)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.pending_maintenance.as_ref() == Some(&op) {
                                        this.run_maintenance(op.clone(), cx);
                                    }
                                })),
                        ),
                );
            return Some(
                Dialog::new("apps-maint-dialog", body)
                    .width(460.)
                    .theme(self.theme)
                    .on_close(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.pending_maintenance = None;
                            cx.notify();
                        });
                    })
                    .render(),
            );
        }

        if let Some(ops) = self.pending_batch.clone() {
            let preview = ops
                .iter()
                .map(|o| o.preview())
                .collect::<Vec<_>>()
                .join("\n");
            let count = ops.len();
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(px(12.5))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(format!("批量更新 {count} 个软件包")),
                )
                .child(
                    div()
                        .text_color(rgb(t.text_muted))
                        .child("每个软件包将作为独立任务执行，可在底部任务栏单独查看日志或取消。"),
                )
                .child(
                    div()
                        .id("apps-batch-preview")
                        .max_h(px(150.))
                        .overflow_y_scroll()
                        .rounded(px(7.))
                        .bg(rgb(t.surface_subtle))
                        .p_2p5()
                        .text_size(px(11.5))
                        .text_color(rgb(t.text_secondary))
                        .child(preview),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("取消")
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .render()
                                .debug_selector(|| "apps-cancel".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_batch = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(format!("确认全部更新 ({count})"))
                                .theme(self.theme)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Primary)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let ops = this.pending_batch.take().unwrap_or_default();
                                    for op in ops {
                                        this.run(op, cx);
                                    }
                                })),
                        ),
                );
            return Some(
                Dialog::new("apps-batch-dialog", body)
                    .width(500.)
                    .theme(self.theme)
                    .on_close(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.pending_batch = None;
                            cx.notify();
                        });
                    })
                    .render(),
            );
        }

        None
    }
}

impl Job {
    pub(crate) fn label_action(&self) -> &'static str {
        match &self.target {
            JobTarget::Op(op) => op.1.label(),
            JobTarget::Maintenance(_) => "维护",
        }
    }

    pub(crate) fn elapsed_label(&self) -> String {
        let end = self.finished_at.unwrap_or_else(std::time::Instant::now);
        let secs = end.saturating_duration_since(self.started_at).as_secs();
        if secs < 60 {
            format!("{secs}s")
        } else {
            format!("{}m{}s", secs / 60, secs % 60)
        }
    }
}
