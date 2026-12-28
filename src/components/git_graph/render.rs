use super::*;

impl GitGraph {
    pub(super) fn ref_chip(&self, label: &str, kind: RefKind, theme: ThemePreset) -> gpui::Div {
        let p = theme.palette();
        let (background, foreground, border) = match kind {
            RefKind::Head => (
                theme.tokens().accent_tint,
                theme.tokens().accent,
                theme.tokens().accent_tint,
            ),
            RefKind::Local => (
                theme.tokens().surface_hover,
                theme.tokens().text_secondary,
                theme.tokens().border_subtle,
            ),
            RefKind::Remote => (p.surface, p.text_muted, p.border),
            RefKind::Tag => (
                theme.tokens().surface_hover,
                theme.tokens().warning,
                p.border,
            ),
        };
        div()
            .h(px(16.))
            .max_w(px(132.))
            .px(px(5.))
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(background))
            .text_color(rgb(foreground))
            .text_size(px(9.5))
            .child(div().min_w_0().truncate().child(label.to_owned()))
    }
    pub(super) fn reference_row(&self, chips: &[(String, RefKind)], theme: ThemePreset) -> gpui::Div {
        let mut row = div().flex().items_center().gap_1().overflow_hidden();
        for (label, kind) in chips.iter().take(VISIBLE_REFERENCE_CHIPS) {
            row = row.child(self.ref_chip(label, *kind, theme));
        }
        if chips.len() > VISIBLE_REFERENCE_CHIPS {
            row = row.child(self.ref_chip(
                &format!("+{}", chips.len() - VISIBLE_REFERENCE_CHIPS),
                RefKind::Remote,
                theme,
            ));
        }
        row
    }
    pub(super) fn filter_chip(
        &self,
        label: &'static str,
        active: bool,
        selector: &'static str,
        toggle: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        div()
            .id(SharedString::from(format!("git-filter:{selector}")))
            .debug_selector(move || selector.to_string())
            .h(px(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .flex_shrink_0()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(if active {
                theme.tokens().accent
            } else {
                p.border
            }))
            .bg(rgb(if active {
                theme.tokens().accent_tint
            } else {
                p.surface
            }))
            .text_color(rgb(if active {
                theme.tokens().accent
            } else {
                p.text_muted
            }))
            .text_size(px(11.))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle(this);
                cx.notify();
            }))
    }
    pub(super) fn load_more_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        Button::new("加载更多")
            .kind(ButtonKind::Glass)
            .size(ButtonSize::Small)
            .theme(theme)
            .render()
            .debug_selector(|| "git-load-more".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(GitGraphEvent::LoadMore)))
    }
    pub(super) fn refresh_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let button = IconButton::new(Icon::Refresh, "刷新 Git")
            .theme(theme)
            .render()
            .debug_selector(|| "git-refresh".into());
        if self.loading {
            button.opacity(0.45)
        } else {
            button.on_click(cx.listener(|_, _, _, cx| cx.emit(GitGraphEvent::Refresh)))
        }
    }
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
                    let file_icon = Icon::for_file_name(&label).render(14.);
                    let file_icon = if let Some(color) = Icon::color_for_file_name(&label) {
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
                            .child(div().flex_1().min_w_0().truncate().child(label))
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
    pub(super) fn commit_row(
        &self,
        commit: &GitCommit,
        lane: Option<LaneRow>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if self.horizontal {
            return self.horizontal_commit_row(commit, lane, cx);
        }
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let id = commit.id.clone();
        let selected = self.selected.as_ref() == Some(&id);
        let chips = reference_chips(&commit.references);
        let height = if chips.is_empty() {
            ROW_HEIGHT_COMPACT
        } else {
            ROW_HEIGHT
        };
        let mut text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .child(highlighted(&commit.summary, &self.query, theme)),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .truncate()
                    .child(format!(
                        "{} · {} · {}",
                        short_id(&commit.id),
                        commit.author,
                        commit.date
                    )),
            );
        if !chips.is_empty() {
            text = text.child(self.reference_row(&chips, theme));
        }
        let copy_hash = commit.id.clone();
        let copied = self.copied_commit.as_deref() == Some(commit.id.as_str());
        div()
            .id(SharedString::from(format!("git-commit:{id}")))
            .debug_selector(move || format!("git-commit:{id}"))
            .h(px(height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded(px(6.))
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(p.surface_subtle)))
            .hover(|d| d.bg(rgb(p.surface_subtle)))
            .when_some(lane, |d, lane| {
                let width = (lane.width as f32 * 12. + 12.).max(28.);
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let x = |lane: usize| bounds.left() + px(12. + lane as f32 * 12.);
                            let middle = bounds.center().y;
                            let colors = [p.accent, 0x9b6ed3, 0x38a080, 0xd09a38];
                            for &(from, to, from_node) in &lane.edges {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(
                                    x(from),
                                    if from_node { middle } else { bounds.top() },
                                ));
                                path.line_to(point(x(from), middle));
                                path.line_to(point(x(to), bounds.bottom()));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[from % colors.len()]));
                                }
                            }
                            if lane.incoming {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(x(lane.node), bounds.top()));
                                path.line_to(point(x(lane.node), middle));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                                }
                            }
                            let mut circle = gpui::PathBuilder::fill();
                            for i in 0..=20 {
                                let angle = i as f32 * std::f32::consts::TAU / 20.;
                                let pt = point(
                                    x(lane.node) + px(3.5 * angle.cos()),
                                    middle + px(3.5 * angle.sin()),
                                );
                                if i == 0 {
                                    circle.move_to(pt);
                                } else {
                                    circle.line_to(pt);
                                }
                            }
                            if let Ok(path) = circle.build() {
                                window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                            }
                        },
                    )
                    .w(px(width))
                    .h_full()
                    .flex_shrink_0(),
                )
            })
            .child(text)
            .child(
                div()
                    .id(SharedString::from(format!("git-copy:{}", commit.id)))
                    .debug_selector({
                        let copy = commit.id.clone();
                        move || format!("git-copy:{copy}")
                    })
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_color(rgb(if copied {
                        theme.tokens().accent
                    } else {
                        p.text_muted
                    }))
                    .hover(|s| s.bg(rgb(p.border)))
                    .child(Icon::Copy.render(12.).text_color(rgb(if copied {
                        theme.tokens().accent
                    } else {
                        p.text_muted
                    })))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_hash.clone()));
                        this.copied_commit = Some(copy_hash.clone());
                        cx.stop_propagation();
                        cx.notify();
                    })),
            )
            .on_click({
                let id = commit.id.clone();
                cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_commit(&id, cx);
                })
            })
    }
}

impl Render for GitGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let tab = if self.comparison_available() {
            self.tab
        } else {
            GraphTab::History
        };
        let comparison_tab = tab != GraphTab::History;
        let show_files = tab == GraphTab::Files;
        let file_changes = self
            .data
            .comparison
            .as_ref()
            .and_then(|comparison| comparison.file_changes.as_ref());
        let file_list_ready = show_files
            && !self.loading
            && self.error.is_none()
            && file_changes.is_some_and(Result::is_ok);
        let use_uniform_list = self.horizontal
            && !comparison_tab
            && !show_files
            && !self.cached_visible_history().0.is_empty();
        let mut body = div()
            .id("git-graph-scroll")
            .debug_selector(|| "git-graph-scroll".into())
            .flex_1()
            .min_h_0()
            .when(use_uniform_list, |d| d.h_full().overflow_hidden())
            .when(!use_uniform_list, |d| {
                d.overflow_y_scroll().track_scroll(&self.scroll)
            })
            .track_focus(&self.focus)
            .tab_index(0)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.search.focus_handle(cx).is_focused(window) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.step_selection(false, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.step_selection(true, cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.selected.is_some() => {
                        this.clear_selection(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .p_3()
            .flex()
            .flex_col()
            .gap_2();
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .debug_selector(|| "git-error".into())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(theme.tokens().danger_tint_hover))
                    .bg(rgb(theme.tokens().danger_tint))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme.tokens().danger))
                            .child(error.clone()),
                    )
                    .child(self.refresh_button(cx)),
            );
        }
        let content_empty = if comparison_tab {
            self.data.comparison.is_none() && self.data.comparison_error.is_none()
        } else {
            self.data.commits.is_empty()
        };
        if self.loading && content_empty {
            body = body.child(
                div()
                    .debug_selector(|| "git-history-loading-skeleton".into())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children((0..6usize).map(|index| {
                        div()
                            .flex()
                            .gap_3()
                            .items_start()
                            .child(
                                Skeleton::new(("git-node-loading", index))
                                    .width(12.)
                                    .height(12.)
                                    .rounded(6.)
                                    .theme(theme),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Skeleton::new(("git-title-loading", index))
                                            .height(12.)
                                            .theme(theme),
                                    )
                                    .child(
                                        Skeleton::new(("git-meta-loading", index))
                                            .width(140.)
                                            .height(10.)
                                            .theme(theme),
                                    ),
                            )
                    })),
            );
        } else if self.loading {
            body = body.child(div().text_color(rgb(p.text_muted)).child("正在读取 Git…"));
        }
        if show_files {
            if !self.loading && self.error.is_none() {
                let error = file_changes
                    .and_then(|result| result.as_ref().err())
                    .or(self.data.comparison_error.as_ref());
                body = body.child(
                    div().text_color(rgb(p.text_muted)).child(
                        error
                            .cloned()
                            .unwrap_or_else(|| "没有可比较的提交".to_owned()),
                    ),
                );
            }
        } else if comparison_tab {
            if let Some(comparison) = &self.data.comparison {
                for (title, count, commits) in [
                    (
                        "当前分支独有".to_owned(),
                        comparison.current_count,
                        &comparison.current_only,
                    ),
                    (
                        format!("{} 独有", self.data.compare_branch),
                        comparison.target_count,
                        &comparison.target_only,
                    ),
                ] {
                    body = body.child(
                        div()
                            .mt_2()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("{title} · {count}")),
                    );
                    if count == 0 {
                        body = body.child(div().text_color(rgb(p.text_muted)).child("无独有提交"));
                    }
                    for commit in commits {
                        body = body.child(self.commit_row(commit, None, cx));
                    }
                    if count > commits.len() {
                        body = body.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("仅显示前 {} 条", commits.len())),
                        );
                    }
                }
            } else if let Some(error) = &self.data.comparison_error {
                body = body.child(error.clone());
            } else if !self.loading {
                body = body.child(
                    div()
                        .text_color(rgb(p.text_muted))
                        .child("选一个对比分支查看差异"),
                );
            }
        } else {
            // Each canvas ends at its row boundary. Keep graph rows contiguous;
            // the outer body's gap is only for notices and the history footer.
            let (visible_indices, visible_lanes) = self.cached_visible_history();
            let visible_count = visible_indices.len();
            if self.horizontal && visible_count > 0 {
                let has_more = self.data.has_more;
                let item_count = visible_count + usize::from(has_more);
                let indices = visible_indices.clone();
                let lanes = visible_lanes.clone();
                let list = gpui::uniform_list(
                    "git-graph-uniform-list",
                    item_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|row_idx| {
                                if row_idx < indices.len() {
                                    let commit = &this.data.commits[indices[row_idx]];
                                    let lane = lanes[row_idx].clone();
                                    this.commit_row(commit, Some(lane), cx).into_any_element()
                                } else {
                                    div()
                                        .h(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(this.load_more_button(cx))
                                        .into_any_element()
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .w_full()
                .h_full()
                .track_scroll(&self.uniform_scroll);
                body = body.child(list);
            } else {
                let mut history = div().flex().flex_col().flex_shrink_0();
                for (&commit_idx, lane) in visible_indices.iter().zip(visible_lanes.iter()) {
                    let commit = &self.data.commits[commit_idx];
                    history = history.child(self.commit_row(commit, Some(lane.clone()), cx));
                }
                body = body.child(history);
                if visible_count == 0 && !self.loading && self.error.is_none() {
                    body = body.child(div().text_color(rgb(p.text_muted)).child(
                        if self.data.commits.is_empty() {
                            if self.data.file_filter.is_some() {
                                "该文件尚无提交记录"
                            } else {
                                "尚无提交"
                            }
                        } else {
                            "没有匹配的提交"
                        },
                    ));
                }
                if self.data.has_more {
                    body = body.child(
                        div()
                            .flex()
                            .justify_center()
                            .pt_1()
                            .child(self.load_more_button(cx)),
                    );
                }
            }
        }
        if self.horizontal {
            use gpui::AnimationExt as _;
            let visible_count = if comparison_tab {
                self.data
                    .comparison
                    .as_ref()
                    .map_or(0, |c| c.current_count + c.target_count)
            } else {
                self.cached_visible_history().0.len()
            };
            let center = if file_list_ready {
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.branch_files.clone())
                    .into_any_element()
            } else {
                body.p_1().gap_0().into_any_element()
            };
            let right = div()
                .w(px(340.))
                .h_full()
                .min_h_0()
                .flex_shrink_0()
                .border_l_1()
                .border_color(rgb(p.border))
                .child(if self.selected.is_some() {
                    self.details_panel(cx)
                        .with_animation(
                            "git-horizontal-details-enter",
                            gpui::Animation::new(std::time::Duration::from_millis(160))
                                .with_easing(gpui::ease_out_quint()),
                            |view, t| view.opacity(0.65 + 0.35 * t),
                        )
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child("选择一条提交查看详情与变更文件")
                        .into_any_element()
                });
            return div()
                .id("git-graph")
                .debug_selector(|| "git-graph".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .when(self.background_visible, |graph| graph.bg(rgb(p.surface)))
                .child(self.horizontal_filter_bar(tab, visible_count, window, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .when(self.branch_sidebar_open, |row| {
                            row.child(
                                div()
                                    .h_full()
                                    .overflow_hidden()
                                    .flex_shrink_0()
                                    .child(self.horizontal_branch_sidebar(cx))
                                    .with_animation(
                                        "git-horizontal-branches-enter",
                                        gpui::Animation::new(std::time::Duration::from_millis(160))
                                            .with_easing(gpui::ease_out_quint()),
                                        |view, t| view.w(px(184. * t)),
                                    ),
                            )
                        })
                        .child(center)
                        .when(!show_files, |row| row.child(right)),
                );
        }
        div()
            .id("git-graph")
            .debug_selector(|| "git-graph".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .when(self.background_visible, |graph| graph.bg(rgb(p.surface)))
            .when(self.header_visible, |graph| {
                graph.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(Icon::GitBranch.render(16.))
                        .child(div().flex_1().child("GitGraph"))
                        .child(self.refresh_button(cx))
                        .child(
                            IconButton::new(Icon::Close, "关闭 GitGraph")
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(GitGraphEvent::CloseRequested)
                                })),
                        ),
                )
            })
            .child(self.filter_bar(tab, cx))
            .child(if file_list_ready {
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.branch_files.clone())
                    .into_any_element()
            } else {
                body.into_any_element()
            })
            .when(!show_files && self.selected.is_some(), |root| {
                root.child(self.details_panel(cx))
            })
    }
}
