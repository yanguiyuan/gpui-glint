//! Branch management (Create, Merge, Rebase, Cherry-pick, Push/Pull with progress feedback)
//! and Git-independent Local History timeline (snapshot diff & rollback).

use super::*;
use glint_ide::local_history::{LocalHistoryStore, line_delta, restore_snapshot};
use gpui_glint::components::{DiffCard, TextEntry};

#[derive(Default)]
pub(super) struct BranchAndHistoryState {
    // Branch management drawer
    pub branch_panel_open: bool,
    pub current_branch: String,
    pub local_branches: Vec<String>,
    pub branch_busy: Option<String>,
    pub branch_status: Option<Result<String, String>>,
    pub new_branch_input: Option<Entity<TextEntry>>,
    pub cherry_pick_input: Option<Entity<TextEntry>>,
    pub branch_task: Option<Task<()>>,

    // Local History drawer
    pub history_panel_open: bool,
    pub local_history: LocalHistoryStore,
    pub selected_snapshot_id: Option<u64>,
    pub snapshot_diff_card: Option<Entity<DiffCard>>,
}

impl BranchAndHistoryState {
    pub fn reset_project(&mut self) {
        self.current_branch.clear();
        self.local_branches.clear();
        self.branch_busy = None;
        self.branch_status = None;
        self.branch_task = None;
        self.selected_snapshot_id = None;
        self.snapshot_diff_card = None;
    }
}

fn format_timestamp(secs: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs as i64, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| format!("{secs}s"))
}

impl ProjectFiles {
    /// Record a Local History snapshot for `path` (capturing previous disk content once if needed).
    pub(super) fn record_local_history_save(&mut self, path: &Path, new_content: &str) {
        if self.branch_history.local_history.count_for(path) == 0
            && let Ok(previous) = std::fs::read_to_string(path)
        {
            self.branch_history
                .local_history
                .record(path, "保存前快照", previous);
        }
        self.branch_history
            .local_history
            .record(path, "本地保存", new_content.to_owned());
    }

    pub(super) fn toggle_local_history_panel(&mut self, cx: &mut Context<Self>) {
        self.branch_history.history_panel_open = !self.branch_history.history_panel_open;
        if self.branch_history.history_panel_open {
            self.branch_history.selected_snapshot_id = None;
            self.branch_history.snapshot_diff_card = None;
            if let Some(index) = self.active
                && let Some(doc) = self.documents.get(index)
                && let DocumentView::File(view) = &doc.view
            {
                let content = view.read(cx).current_content(cx).to_string();
                let path = PathBuf::from(&doc.path);
                if self.branch_history.local_history.count_for(&path) == 0 {
                    self.branch_history
                        .local_history
                        .record(&path, "当前快照", content);
                }
            }
        }
        cx.notify();
    }

    fn preview_snapshot_diff(&mut self, snapshot_id: u64, snap_content: String, cx: &mut Context<Self>) {
        let Some(index) = self.active else { return };
        let Some(doc) = self.documents.get(index) else {
            return;
        };
        let DocumentView::File(view) = &doc.view else {
            return;
        };
        let current = view.read(cx).current_content(cx).to_string();
        let theme = self.theme;
        let diff_style = self.diff_style;
        let lang = gpui_glint::syntax::global()
            .language_for_path(&doc.path)
            .unwrap_or_else(|| "text".to_owned());
        let card = cx.new(|cx| {
            DiffCard::new(cx, lang, snap_content, current)
                .theme(theme)
                .diff_style(diff_style)
        });
        self.branch_history.selected_snapshot_id = Some(snapshot_id);
        self.branch_history.snapshot_diff_card = Some(card);
        cx.notify();
    }

    fn rollback_to_snapshot(&mut self, path: PathBuf, content: String, cx: &mut Context<Self>) {
        if let Ok(current_disk) = std::fs::read_to_string(&path) {
            self.branch_history
                .local_history
                .record(&path, "回滚前备份", current_disk);
        }
        match restore_snapshot(&path, &content) {
            Ok(()) => {
                self.branch_history
                    .local_history
                    .record(&path, "已回滚快照", content);
                self.branch_history.selected_snapshot_id = None;
                self.branch_history.snapshot_diff_card = None;
                self.reload_open_clean_files(cx);
                self.refresh_changes(cx);
                self.definition_error = Some("已回滚到所选 Local History 快照".to_owned());
            }
            Err(err) => {
                self.definition_error = Some(err);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_branch_panel(&mut self, cx: &mut Context<Self>) {
        self.branch_history.branch_panel_open = !self.branch_history.branch_panel_open;
        if self.branch_history.branch_panel_open {
            let theme = self.theme;
            if self.branch_history.new_branch_input.is_none() {
                self.branch_history.new_branch_input =
                    Some(cx.new(|cx| TextEntry::new(cx, "新分支名称…", "").theme(theme)));
            }
            if self.branch_history.cherry_pick_input.is_none() {
                self.branch_history.cherry_pick_input =
                    Some(cx.new(|cx| TextEntry::new(cx, "Commit 哈希…", "").theme(theme)));
            }
            self.refresh_branch_list(cx);
        }
        cx.notify();
    }

    pub(super) fn refresh_branch_list(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            if self.branch_history.branch_panel_open {
                self.branch_history.branch_status =
                    Some(Err("远程 SSH 项目暂不支持此分支管理面板".to_owned()));
                cx.notify();
            }
            return;
        }
        self.branch_history.branch_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { workspace_diff::list_branches(&root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.branch_history.branch_task = None;
                match result {
                    Ok((current, branches)) => {
                        this.branch_history.current_branch = current;
                        this.branch_history.local_branches = branches;
                    }
                    Err(err) => {
                        if this.branch_history.branch_panel_open {
                            this.branch_history.branch_status = Some(Err(err));
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn run_branch_operation(
        &mut self,
        label: &'static str,
        op: impl FnOnce(PathBuf) -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.branch_history.branch_busy = Some(label.to_owned());
        self.branch_history.branch_status = None;
        cx.notify();
        self.branch_history.branch_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { op(root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.branch_history.branch_busy = None;
                this.branch_history.branch_task = None;
                this.branch_history.branch_status = Some(result);
                this.refresh_branch_list(cx);
                this.refresh_changes(cx);
                this.refresh_graph(cx);
                this.reload_open_clean_files(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn render_branch_manager_drawer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.branch_history.branch_panel_open {
            return None;
        }
        let p = self.theme.tokens();
        let current = if self.branch_history.current_branch.is_empty() {
            "HEAD".to_owned()
        } else {
            self.branch_history.current_branch.clone()
        };

        let mut list = div()
            .id("branch-manager-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1p5();

        // Row 1: Create Branch + Cherry-pick inputs
        let mut actions_row = div().flex().items_center().flex_wrap().gap_2();
        if let Some(input) = &self.branch_history.new_branch_input {
            let input_ref = input.clone();
            actions_row = actions_row
                .child(div().w(px(170.)).child(input.clone()))
                .child(
                    Button::new("创建分支")
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Tinted)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let name = input_ref.read(cx).value().trim().to_owned();
                            this.run_branch_operation(
                                "正在创建分支…",
                                move |root| workspace_diff::create_branch(&root, &name),
                                cx,
                            );
                        })),
                );
        }
        if let Some(input) = &self.branch_history.cherry_pick_input {
            let input_ref = input.clone();
            actions_row = actions_row
                .child(div().w(px(160.)).child(input.clone()))
                .child(
                    Button::new("Cherry-pick")
                        .size(ButtonSize::Small)
                        .kind(ButtonKind::Ghost)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let hash = input_ref.read(cx).value().trim().to_owned();
                            this.run_branch_operation(
                                "正在执行 Cherry-pick…",
                                move |root| workspace_diff::cherry_pick_commit(&root, &hash),
                                cx,
                            );
                        })),
                );
        }
        list = list.child(actions_row);

        // Status / progress banner
        if let Some(busy) = &self.branch_history.branch_busy {
            list = list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.accent))
                    .child(busy.clone()),
            );
        } else if let Some(status) = &self.branch_history.branch_status {
            let (msg, color) = match status {
                Ok(ok) => (ok.clone(), 0x16a34au32),
                Err(err) => (err.clone(), 0xef4444u32),
            };
            list = list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(color))
                    .child(msg.lines().next().unwrap_or(&msg).to_owned()),
            );
        }

        // Branch rows for Merge / Rebase
        let others: Vec<String> = self
            .branch_history
            .local_branches
            .iter()
            .filter(|b| b.as_str() != current.as_str())
            .cloned()
            .collect();
        if others.is_empty() {
            list = list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child("暂无其他本地分支可供合并或变基。"),
            );
        } else {
            for (idx, branch) in others.into_iter().enumerate() {
                let merge_b = branch.clone();
                let rebase_b = branch.clone();
                list = list.child(
                    div()
                        .px_2()
                        .py(px(3.))
                        .rounded(px(5.))
                        .bg(rgb(p.surface_subtle))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(branch),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id(gpui::SharedString::from(format!("branch-merge-{idx}")))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.accent))
                                        .hover(|s| s.bg(rgb(p.surface_muted)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let target = merge_b.clone();
                                            this.run_branch_operation(
                                                "正在合并分支…",
                                                move |root| {
                                                    workspace_diff::merge_branch(&root, &target)
                                                },
                                                cx,
                                            );
                                        }))
                                        .child("Merge"),
                                )
                                .child(
                                    div()
                                        .id(gpui::SharedString::from(format!(
                                            "branch-rebase-{idx}"
                                        )))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .hover(|s| {
                                            s.bg(rgb(p.surface_muted)).text_color(rgb(p.text))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let target = rebase_b.clone();
                                            this.run_branch_operation(
                                                "正在执行 Rebase…",
                                                move |root| {
                                                    workspace_diff::rebase_branch(&root, &target)
                                                },
                                                cx,
                                            );
                                        }))
                                        .child("Rebase"),
                                ),
                        ),
                );
            }
        }

        let islands = self.theme.is_jetbrains_islands();
        Some(
            div()
                .w_full()
                .h(px(210.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .when(islands, |el| {
                    el.mt(px(6.))
                        .rounded(px(10.))
                        .bg(rgb(p.panel))
                        .border_1()
                        .border_color(gpui::rgba(self.theme.glass_line()))
                        .overflow_hidden()
                })
                .when(!islands, |el| {
                    el.bg(rgb(p.surface))
                        .border_t_1()
                        .border_color(rgb(p.border))
                })
                .child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(p.border_subtle))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text))
                                        .child("分支管理"),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.accent))
                                        .child(current),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id("branch-pull-btn")
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.accent))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_branch_operation(
                                                "正在 Pull 远端更新…",
                                                |root| workspace_diff::git_pull(&root),
                                                cx,
                                            );
                                        }))
                                        .child("Pull"),
                                )
                                .child(
                                    div()
                                        .id("branch-push-btn")
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.accent))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_branch_operation(
                                                "正在 Push 到远端…",
                                                |root| workspace_diff::git_push(&root),
                                                cx,
                                            );
                                        }))
                                        .child("Push"),
                                )
                                .child(
                                    div()
                                        .id("branch-panel-close")
                                        .px_1p5()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .hover(|s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.branch_history.branch_panel_open = false;
                                            cx.notify();
                                        }))
                                        .child("关闭"),
                                ),
                        ),
                )
                .child(list)
                .when(islands, |el| el.child(gpui_glint::components::island_corners(self.theme))),
        )
    }

    pub(super) fn render_local_history_drawer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.branch_history.history_panel_open {
            return None;
        }
        let p = self.theme.tokens();
        let active_file = self.active.and_then(|idx| self.documents.get(idx)).and_then(|doc| {
            if let DocumentView::File(view) = &doc.view {
                Some((
                    PathBuf::from(&doc.path),
                    view.read(cx).current_content(cx).to_string(),
                ))
            } else {
                None
            }
        });

        let mut list = div()
            .id("local-history-scroll")
            .w(px(340.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .px_3()
            .py_1p5()
            .border_r_1()
            .border_color(rgb(p.border_subtle))
            .flex()
            .flex_col()
            .gap_1();

        if let Some((path, current_content)) = active_file {
            let snaps = self.branch_history.local_history.snapshots_for(&path);
            if snaps.is_empty() {
                list = list.child(
                    div()
                        .py_2()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("暂无本地历史快照，保存文件后将自动记录。"),
                );
            } else {
                for (idx, snap) in snaps.into_iter().enumerate() {
                    let (added, removed) = line_delta(&snap.content, &current_content);
                    let is_selected = self.branch_history.selected_snapshot_id == Some(snap.id);
                    let diff_content = snap.content.clone();
                    let rollback_content = snap.content.clone();
                    let rollback_path = path.clone();
                    let snap_id = snap.id;
                    list = list.child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .bg(rgb(if is_selected {
                                p.surface_muted
                            } else {
                                p.surface_subtle
                            }))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(format!(
                                                "{} · {}",
                                                format_timestamp(snap.timestamp_secs),
                                                snap.label
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!("相对当前 +{added}/-{removed} 行")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(gpui::SharedString::from(format!(
                                                "lh-diff-{idx}"
                                            )))
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.accent))
                                            .hover(|s| s.bg(rgb(p.surface)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.preview_snapshot_diff(
                                                    snap_id,
                                                    diff_content.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("对比"),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::SharedString::from(format!(
                                                "lh-restore-{idx}"
                                            )))
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(rgb(0xef4444))
                                            .hover(|s| s.bg(rgb(p.surface)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.rollback_to_snapshot(
                                                    rollback_path.clone(),
                                                    rollback_content.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("回滚"),
                                    ),
                            ),
                    );
                }
            }
        } else {
            list = list.child(
                div()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("请先打开一个源码文件查看 Local History。"),
            );
        }

        let diff_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .children(self.branch_history.snapshot_diff_card.clone())
            .when(self.branch_history.snapshot_diff_card.is_none(), |d| {
                d.p_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("点击左侧快照的「对比」查看与当前内容的差异，或点击「回滚」恢复。")
            });

        let islands = self.theme.is_jetbrains_islands();
        Some(
            div()
                .w_full()
                .h(px(230.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .when(islands, |el| {
                    el.mt(px(6.))
                        .rounded(px(10.))
                        .bg(rgb(p.panel))
                        .border_1()
                        .border_color(gpui::rgba(self.theme.glass_line()))
                        .overflow_hidden()
                })
                .when(!islands, |el| {
                    el.bg(rgb(p.surface))
                        .border_t_1()
                        .border_color(rgb(p.border))
                })
                .child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(p.border_subtle))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("本地历史 (Local History)"),
                        )
                        .child(
                            div()
                                .id("local-history-close")
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.branch_history.history_panel_open = false;
                                    cx.notify();
                                }))
                                .child("关闭"),
                        ),
                )
                .child(div().flex_1().min_h_0().flex().child(list).child(diff_pane))
                .when(islands, |el| el.child(gpui_glint::components::island_corners(self.theme))),
        )
    }
}
