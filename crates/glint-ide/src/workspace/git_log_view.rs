//! Diff context header bar and bottom Git log drawer for ProjectFiles.

use super::*;

impl ProjectFiles {
    pub(super) fn diff_context_bar(&self, diff: &CommitDiff, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme.tokens();
        let is_stash = diff.stash_untracked.is_some();
        let is_staged = diff.commit == "已暂存";
        let is_worktree = diff.commit == "工作区" || is_staged;
        let badge = if is_stash {
            diff.commit.clone()
        } else if is_staged {
            "已暂存".to_owned()
        } else if diff.commit == "工作区" {
            "工作区".to_owned()
        } else {
            diff.commit.chars().take(7).collect()
        };
        let display_path =
            gpui_glint::paths::display_relative_path(&diff.path, self.root.as_deref());
        let peers: Vec<(String, bool)> = if is_stash {
            self.stash_files_cache
                .get(&diff.commit)
                .map(|files| {
                    files
                        .iter()
                        .map(|file| (file.path.clone(), file.untracked))
                        .collect()
                })
                .unwrap_or_default()
        } else if is_worktree {
            self.root
                .as_ref()
                .and_then(|root| self.changes_by_root.get(root))
                .and_then(|state| state.snapshot.as_ref())
                .map(|snapshot| {
                    snapshot
                        .layer_file_paths(is_staged)
                        .into_iter()
                        .map(|path| (path, false))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let current_index = peers.iter().position(|(p, _)| p == &diff.path);
        let stash_ref = diff.commit.clone();
        let nav = current_index.filter(|_| peers.len() > 1).map(|idx| {
            let total = peers.len();
            let (prev_path, prev_untracked) = peers[(idx + total - 1) % total].clone();
            let (next_path, next_untracked) = peers[(idx + 1) % total].clone();
            let prev_ref = stash_ref.clone();
            let next_ref = stash_ref;
            div()
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(format!("{} / {}", idx + 1, total)),
                )
                .child(
                    IconButton::new(Icon::ChevronUp, "上一个变更文件")
                        .plain()
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "project-diff-prev-file".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_stash {
                                this.open_diff(
                                    CommitDiff::for_stash(
                                        prev_ref.clone(),
                                        prev_path.clone(),
                                        prev_untracked,
                                    ),
                                    cx,
                                );
                            } else {
                                this.open_worktree_diff(prev_path.clone(), is_staged, cx);
                            }
                        })),
                )
                .child(
                    IconButton::new(Icon::ChevronDown, "下一个变更文件")
                        .plain()
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "project-diff-next-file".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_stash {
                                this.open_diff(
                                    CommitDiff::for_stash(
                                        next_ref.clone(),
                                        next_path.clone(),
                                        next_untracked,
                                    ),
                                    cx,
                                );
                            } else {
                                this.open_worktree_diff(next_path.clone(), is_staged, cx);
                            }
                        })),
                )
        });
        div()
            .debug_selector(|| "project-diff-context-bar".into())
            .h(px(30.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.border))
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.))
                    .bg(rgb(t.accent_tint))
                    .text_color(rgb(t.accent))
                    .font_family("monospace")
                    .text_size(px(10.))
                    .flex_shrink_0()
                    .child(badge),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(display_path),
            )
            .when(is_worktree && !is_stash, |bar| {
                let edit_path = diff.path.clone();
                let split_enabled =
                    crate::settings::active_feature_toggles(cx).split_editor;
                bar.child(
                    div()
                        .id("diff-edit-source-btn")
                        .px_2()
                        .py(px(2.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .text_size(px(11.))
                        .text_color(rgb(t.accent))
                        .hover(|s| s.bg(rgb(t.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if split_enabled {
                                this.split_file_right(edit_path.clone(), cx);
                            } else {
                                this.open(edit_path.clone(), cx);
                            }
                        }))
                        .child(if split_enabled {
                            "右侧编辑源码"
                        } else {
                            "打开编辑源码"
                        }),
                )
            })
            .children(nav)
    }

    pub(super) fn bottom_git_log_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        use gpui::AnimationExt as _;
        let graph = self.graph.clone()?;
        let t = self.theme.tokens();
        let open = self.git_log_bottom;
        let islands = self.theme.is_jetbrains_islands();
        let dragging = self.git_log_resize.is_some();
        let panel_height = self
            .git_log_height
            .clamp(GIT_LOG_MIN_HEIGHT, GIT_LOG_MAX_HEIGHT);
        let kbd = |key: &'static str, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .px_1()
                        .rounded(px(3.))
                        .bg(rgb(t.surface_subtle))
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(key),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(t.text_muted))
                        .child(label),
                )
        };
        let resize_handle = div()
            .id("project-bottom-git-log-resize")
            .debug_selector(|| "project-bottom-git-log-resize".into())
            .group("project-bottom-git-log-resize-group")
            .w_full()
            .h(px(if islands { 6. } else { GIT_LOG_DIVIDER_HEIGHT }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .child(
                div()
                    .w_full()
                    .h(px(if dragging { 2. } else { 1. }))
                    .when(dragging, |el| el.bg(rgb(t.accent)))
                    .when(!dragging && !islands, |el| el.bg(rgb(t.border)))
                    .group_hover("project-bottom-git-log-resize-group", move |style| {
                        style.h(px(2.)).bg(rgb(t.accent))
                    }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.git_log_resize = Some((event.position.y, panel_height));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        // Islands use the gap above the card as their resize target.
        let (outer_resize, inner_resize) = if islands {
            (Some(resize_handle), None)
        } else {
            (None, Some(resize_handle))
        };
        let panel = div()
            .debug_selector(|| "project-bottom-git-log".into())
            .w_full()
            .h(px(panel_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(t.panel))
            .children(inner_resize)
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .h(px(22.))
                            .px_2()
                            .rounded(px(5.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::Workflow.render(12.).text_color(rgb(t.accent)))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.text))
                                    .child("Git 日志"),
                            ),
                    )
                    .when_some(self.bridge.clone(), |bar, bridge| {
                        bar.child(
                            div()
                                .id("project-bottom-switch-terminal")
                                .debug_selector(|| "project-bottom-switch-terminal".into())
                                .h(px(22.))
                                .px_2()
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .cursor_pointer()
                                .text_color(rgb(t.text_muted))
                                .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                                // Opening the terminal reads ProjectFiles for background tasks
                                // and closes the log on success. Don't lease it via cx.listener.
                                .on_click(move |_, window, cx| {
                                    bridge.open_bottom_terminal(window, cx);
                                })
                                .child(Icon::Shell.render(12.))
                                .child(div().text_size(px(11.5)).child("终端")),
                        )
                    })
                    .child(div().flex_1())
                    .child(kbd("单击", "查看提交"))
                    .child(kbd("点击文件", "打开差异"))
                    .child(
                        IconButton::new(Icon::Refresh, "刷新 Git 日志")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_graph(cx))),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭底部 Git 日志")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "project-bottom-git-log-close".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_git_log_bottom(cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(graph));
        let animated = div()
            .w_full()
            .overflow_hidden()
            .flex_shrink_0()
            .child(panel)
            .with_animation(
                if open {
                    "project-bottom-git-log-enter"
                } else {
                    "project-bottom-git-log-exit"
                },
                gpui::Animation::new(Duration::from_millis(200))
                    .with_easing(gpui::ease_out_quint()),
                move |view, t| {
                    let factor = if open { t } else { 1. - t };
                    view.h(px(panel_height * factor))
                },
            );
        let card = div()
            .w_full()
            .when(islands, |el| {
                el.rounded(px(10.))
                    .border_1()
                    .border_color(gpui::rgba(self.theme.glass_line()))
                    .bg(rgb(t.panel))
                    .overflow_hidden()
            })
            .child(animated)
            .when(islands, |el| el.child(island_corners(self.theme)));
        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .children(outer_resize)
                .child(card),
        )
    }
}
