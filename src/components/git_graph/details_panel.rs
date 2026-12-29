//! Commit details inspector panel for [`GitGraph`].

use super::*;

impl GitGraph {
    pub(super) fn details_panel(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let mut panel = div()
            .id("git-commit-details")
            .debug_selector(|| "git-commit-details".into())
            .when(!self.horizontal, |panel| {
                panel
                    .max_h(px(320.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(p.border))
            })
            .when(self.horizontal, |panel| panel.size_full().min_h_0())
            .overflow_y_scroll()
            .p_3()
            .text_size(px(12.));
        let Some(details) = &self.commit_details else {
            return panel.child(
                self.details
                    .clone()
                    .unwrap_or_else(|| "正在读取提交详情…".into()),
            );
        };
        let id = details.id.clone();
        let message = details.message.clone();
        let has_body = details
            .message
            .split_once('\n')
            .map(|(_, body)| body.trim())
            .is_some_and(|body| !body.is_empty());
        panel = panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(crate::code_font::family())
                            .text_color(rgb(p.text_muted))
                            .debug_selector(|| "git-commit-hash-text".into())
                            .child(self.detail_hash.clone()),
                    )
                    .child(
                        IconButton::new(
                            if self.copied_hash {
                                Icon::CheckCircle
                            } else {
                                Icon::Copy
                            },
                            if self.copied_hash {
                                "已复制完整 Hash"
                            } else {
                                "复制提交 Hash"
                            },
                        )
                        .theme(theme)
                        .render()
                        .id("copy-commit-hash")
                        .debug_selector(|| "copy-commit-hash".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.clone()));
                            this.copied_hash = true;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                // 复制信息的按钮跟随标题，避免和 Hash 复制按钮在两个图标并排时难以区分。
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .debug_selector(|| "git-commit-subject-text".into())
                            .child(self.detail_subject.clone()),
                    )
                    .child(
                        IconButton::new(
                            if self.copied_message {
                                Icon::CheckCircle
                            } else {
                                Icon::Copy
                            },
                            if self.copied_message {
                                "已复制提交信息"
                            } else {
                                "复制提交信息"
                            },
                        )
                        .theme(theme)
                        .render()
                        .id("copy-commit-message")
                        .debug_selector(|| "copy-commit-message".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(message.clone()));
                            this.copied_message = true;
                            cx.notify();
                        })),
                    ),
            )
            .when(has_body, |panel| {
                panel.child(
                    div()
                        .mb_2()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .debug_selector(|| "git-commit-body-text".into())
                        .child(self.detail_body.clone()),
                )
            })
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(self.detail_author.clone()),
            );
        if details.committer != details.author || details.committed_at != details.authored_at {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(self.detail_committer.clone()),
            );
        }
        let additions: usize = details.files.iter().filter_map(|f| f.additions).sum();
        let deletions: usize = details.files.iter().filter_map(|f| f.deletions).sum();
        let (tree_rows, all_dir_paths) =
            build_commit_file_tree_rows(&details.files, &self.commit_file_tree_collapsed);
        let all_collapsed = !all_dir_paths.is_empty()
            && all_dir_paths
                .iter()
                .all(|dir| self.commit_file_tree_collapsed.contains(dir));
        let toggle_dirs = all_dir_paths.clone();
        panel = panel.child(
            div()
                .mt_3()
                .mb_1()
                .flex()
                .items_center()
                .gap_2()
                .child(format!("{} 个改动文件", details.files.len()))
                .child(
                    div()
                        .text_color(rgb(theme.tokens().success))
                        .child(format!("+{additions}")),
                )
                .child(
                    div()
                        .text_color(rgb(theme.tokens().danger))
                        .child(format!("−{deletions}")),
                )
                .when(!all_dir_paths.is_empty(), |row| {
                    row.child(div().flex_1()).child(
                        div()
                            .id("git-commit-files-toggle-all")
                            .debug_selector(|| "git-commit-files-toggle-all".into())
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                            .child(if all_collapsed {
                                "展开全部"
                            } else {
                                "折叠全部"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if all_collapsed {
                                    this.commit_file_tree_collapsed.clear();
                                } else {
                                    this.commit_file_tree_collapsed =
                                        toggle_dirs.iter().cloned().collect();
                                }
                                cx.notify();
                            })),
                    )
                }),
        );
        if details.parents.len() > 1 {
            panel = panel.child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("合并提交：以下改动相对第一父提交"),
            );
        }
        let mut tree_container = div().flex().flex_col().gap(px(1.));
        for row in tree_rows {
            match row {
                CommitFileTreeRow::Directory {
                    path,
                    label,
                    depth,
                    count,
                    collapsed,
                } => {
                    let toggle_path = path.clone();
                    tree_container = tree_container.child(
                        ChangeNavigation::directory_element(
                            format!("git-file-dir:{path}"),
                            label,
                            depth,
                            count,
                            collapsed,
                            theme,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.commit_file_tree_collapsed.remove(&toggle_path) {
                                this.commit_file_tree_collapsed.insert(toggle_path.clone());
                            }
                            cx.notify();
                        })),
                    );
                }
                CommitFileTreeRow::File {
                    index,
                    label,
                    depth,
                } => {
                    let file = &details.files[index];
                    let path = file.path.clone();
                    let commit = details.id.clone();
                    let status_color = file.status.map(|s| s.color(theme));
                    let file_icon = Icon::for_file_name(&label).render(14.);
                    let file_icon = if let Some(color) = status_color {
                        file_icon.text_color(rgb(color))
                    } else if let Some(color) = Icon::color_for_file_name(&label) {
                        file_icon.text_color(rgb(color))
                    } else {
                        file_icon.text_color(rgb(p.text_muted))
                    };
                    tree_container = tree_container.child(
                        div()
                            .id(SharedString::from(format!("git-file:{}", file.path)))
                            .debug_selector({
                                let path = path.clone();
                                move || format!("git-file:{path}")
                            })
                            .h(px(28.))
                            .flex_shrink_0()
                            .w_full()
                            .pr_2()
                            .pl(px(if depth == 0 {
                                8.
                            } else {
                                20. + depth as f32 * 16.
                            }))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(file_icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(status_color.unwrap_or(p.text)))
                                    .child(label),
                            )
                            .when_some(file.status, |d, status| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .w(px(12.))
                                        .text_align(gpui::TextAlign::Center)
                                        .font_family(crate::code_font::family())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_size(px(10.5))
                                        .text_color(rgb(status.color(theme)))
                                        .child(status.short_label()),
                                )
                            })
                            .when(file.additions.is_none(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child("二进制"),
                                )
                            })
                            .when_some(file.additions, |d, count| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(crate::code_font::family())
                                        .text_size(px(10.))
                                        .text_color(rgb(theme.tokens().success))
                                        .child(format!("+{count}")),
                                )
                            })
                            .when_some(file.deletions, |d, count| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(crate::code_font::family())
                                        .text_size(px(10.))
                                        .text_color(rgb(theme.tokens().danger))
                                        .child(format!("−{count}")),
                                )
                            })
                            .child(Icon::ChevronRight.render(12.).text_color(rgb(p.text_muted)))
                            .on_click(cx.listener(move |_, event: &gpui::ClickEvent, _, cx| {
                                if event.click_count() >= 2 {
                                    cx.emit(GitGraphEvent::OpenFilePreview { path: path.clone() });
                                } else {
                                    cx.emit(GitGraphEvent::OpenFile {
                                        commit: commit.clone(),
                                        path: path.clone(),
                                    });
                                }
                            })),
                    );
                }
            }
        }
        panel = panel.child(tree_container);
        panel
    }
}
