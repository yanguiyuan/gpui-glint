use super::*;

impl GitGraph {
    pub(super) fn horizontal_commit_row(
        &self,
        commit: &GitCommit,
        lane: Option<LaneRow>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let id = commit.id.clone();
        let selector_id = id.clone();
        let selected = self.selected.as_ref() == Some(&id);
        let chips = reference_chips(&commit.references);
        div()
            .id(SharedString::from(format!("git-commit:{id}")))
            .debug_selector(move || format!("git-commit:{selector_id}"))
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded(px(4.))
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(p.accent_tint)))
            .hover(|d| d.bg(rgb(p.surface_subtle)))
            .when_some(lane, |d, lane| {
                let width = (lane.width as f32 * 12. + 12.).max(24.);
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let x = |lane: usize| bounds.left() + px(10. + lane as f32 * 12.);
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
                            for i in 0..=16 {
                                let angle = i as f32 * std::f32::consts::TAU / 16.;
                                let pt = point(
                                    x(lane.node) + px(3.0 * angle.cos()),
                                    middle + px(3.0 * angle.sin()),
                                );
                                if i == 0 {
                                    circle.move_to(pt);
                                } else {
                                    circle.line_to(pt);
                                }
                            }
                            circle.close();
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .child(highlighted(&commit.summary, &self.query, theme)),
            )
            .when(!chips.is_empty(), |row| {
                row.child(div().flex_shrink_0().child(self.reference_row(&chips, theme)))
            })
            .child(
                div()
                    .w(px(104.))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(commit.author.clone()),
            )
            .child(
                div()
                    .w(px(76.))
                    .flex_shrink_0()
                    .text_right()
                    .font_family(crate::code_font::family())
                    .text_size(px(10.5))
                    .text_color(rgb(p.text_muted))
                    .child(commit.date.clone()),
            )
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.select_commit(&id, cx);
                if event.click_count() >= 2 {
                    cx.emit(GitGraphEvent::OpenCommit(id.clone()));
                }
            }))
    }

    pub(super) fn horizontal_filter_bar(
        &self,
        tab: GraphTab,
        visible_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let history = tab == GraphTab::History;
        let weak = cx.entity().downgrade();
        let has_filters = self.filter_active();
        let branch_focused = self.branch_search.focus_handle(cx).is_focused(window);
        let search_focused = self.search.focus_handle(cx).is_focused(window);
        div()
            .h(px(38.))
            .flex_shrink_0()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起分支栏")
                    .plain()
                    .theme(theme)
                    .render()
                    .debug_selector(|| "git-horizontal-sidebar-toggle".into())
                    .when(self.branch_sidebar_open, |btn| btn.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.branch_sidebar_open = !this.branch_sidebar_open;
                        cx.notify();
                    })),
            )
            .when(self.branch_sidebar_open, |bar| {
                bar.child(
                    div()
                        .w(px(156.))
                        .flex_shrink_0()
                        .debug_selector(|| "git-branch-search".into())
                        .child(
                            SearchInput::new("")
                                .control(self.branch_search.clone())
                                .pill()
                                .theme(theme)
                                .focused(branch_focused)
                                .full_width()
                                .render(),
                        ),
                )
            })
            .when(self.comparison_available(), |bar| {
                bar.child(
                    div().flex_shrink_0().child(
                        SegmentedControl::new([
                            SegmentOption::new("提交历史").debug_selector("git-tab-history"),
                            SegmentOption::new("分支差异").debug_selector("git-tab-comparison"),
                            SegmentOption::new("分支改动")
                                .tooltip("仅显示当前分支自分叉点以来的文件改动，不包含对比分支的新增提交")
                                .debug_selector("git-tab-branch-files"),
                            SegmentOption::new("文件差异")
                                .tooltip("对比分支最新提交与当前工作区的全量文件差异")
                                .debug_selector("git-tab-files"),
                        ])
                        .id("git-graph-mode")
                        .selected(match tab {
                            GraphTab::History => 0,
                            GraphTab::Comparison => 1,
                            GraphTab::BranchFiles => 2,
                            GraphTab::Files => 3,
                        })
                        .theme(theme)
                        .on_change(move |index, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                let next = match index {
                                    1 => GraphTab::Comparison,
                                    2 => GraphTab::BranchFiles,
                                    3 => GraphTab::Files,
                                    _ => GraphTab::History,
                                };
                                if matches!(next, GraphTab::BranchFiles | GraphTab::Files)
                                    && this.tab != next
                                    && !this.loading
                                {
                                    cx.emit(GitGraphEvent::RefreshFiles);
                                }
                                this.tab = next;
                                this.sync_branch_file_rows(cx);
                                cx.notify();
                            });
                        })
                        .render_with_tooltips(cx),
                    ),
                )
            })
            .when(
                !self.data.branches.is_empty() || !self.data.remote_branches.is_empty(),
                |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("分支"),
                        )
                        .child(self.compare.clone()),
                )
            })
            .when(history, |bar| {
                bar.child(
                    div()
                        .w(px(196.))
                        .flex_shrink_0()
                        .debug_selector(|| "git-history-search".into())
                        .child(
                            SearchInput::new("")
                                .control(self.search.clone())
                                .pill()
                                .theme(theme)
                                .focused(search_focused)
                                .full_width()
                                .render(),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(|| "git-filter-author".into())
                        .child(self.author_select.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(|| "git-filter-date".into())
                        .child(self.date_select.clone()),
                )
                .when_some(self.data.file_filter.clone(), |bar, path| {
                    let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                    bar.child(
                        div()
                            .id("git-filter-path-chip")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(5.))
                            .bg(rgb(p.accent_tint))
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(GitGraphEvent::ClearFileFilter);
                            }))
                            .child(format!("路径：{name}"))
                            .child(Icon::Close.render(10.)),
                    )
                })
                .child(self.filter_chip(
                    "合并",
                    self.merge_only,
                    "git-filter-merges",
                    |this| this.merge_only = !this.merge_only,
                    cx,
                ))
                .child(self.filter_chip(
                    "有标记",
                    self.labeled_only,
                    "git-filter-labeled",
                    |this| this.labeled_only = !this.labeled_only,
                    cx,
                ))
                .when(has_filters, |bar| {
                    bar.child(
                        div()
                            .id("git-clear-filters")
                            .debug_selector(|| "git-clear-filters".into())
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .hover(|s| s.bg(rgb(p.accent_tint)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_all_filters(cx);
                            }))
                            .child("清除筛选"),
                    )
                })
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(format!("{visible_count} 个提交")),
            )
    }

    pub(super) fn horizontal_branch_sidebar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let current = self.data.current_branch.clone();
        let compare = self.data.compare_branch.clone();
        let filter = self.branch_query.trim().to_lowercase();
        let filtered_branches: Vec<&String> = self
            .data
            .branches
            .iter()
            .filter(|b| filter.is_empty() || b.to_lowercase().contains(&filter))
            .collect();
        let filtered_remotes: Vec<&String> = self
            .data
            .remote_branches
            .iter()
            .filter(|b| filter.is_empty() || b.to_lowercase().contains(&filter))
            .collect();
        let mut sidebar = div()
            .id("git-horizontal-branches")
            .w(px(184.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .p_2()
            .flex()
            .flex_col()
            .gap_0p5();
        if !current.is_empty() && (filter.is_empty() || current.to_lowercase().contains(&filter)) {
            sidebar = sidebar
                .child(
                    div()
                        .px_1p5()
                        .py_1()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child("当前分支"),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(rgb(p.accent_tint))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::GitBranch.render(12.).text_color(rgb(p.accent)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(current.clone()),
                        ),
                );
        }
        for (kind, heading, items) in [
            ("local", "本地分支", filtered_branches),
            ("remote", "远程分支", filtered_remotes),
        ] {
            if items.is_empty() {
                continue;
            }
            sidebar = sidebar.child(
                div()
                    .px_1p5()
                    .pt_2()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(format!("{heading} · {}", items.len())),
            );
            for branch in items {
                let name = branch.clone();
                let is_current = kind == "local" && *branch == current;
                let is_compare = *branch == compare && !is_current;
                sidebar = sidebar.child(
                    div()
                        .id(SharedString::from(format!("git-branch-item:{kind}:{name}")))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .when(is_compare, |d| d.bg(rgb(p.surface_subtle)))
                        .hover(|d| d.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_current {
                                this.tab = GraphTab::History;
                                cx.notify();
                            } else {
                                cx.emit(GitGraphEvent::CompareBranch(name.clone()));
                            }
                        }))
                        .child(Icon::GitBranch.render(11.).text_color(rgb(if is_current {
                            p.accent
                        } else {
                            p.text_muted
                        })))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(if is_current || is_compare {
                                    p.text
                                } else {
                                    p.text_muted
                                }))
                                .child(branch.clone()),
                        ),
                );
            }
        }
        sidebar
    }

    pub(super) fn filter_bar(&self, tab: GraphTab, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let history = tab == GraphTab::History;
        let weak = cx.entity().downgrade();
        div()
            .px_3()
            .py_2()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("当前：{}", self.data.current_branch)),
                    )
                    .when(history && self.filter_active(), |row| {
                        row.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("{} 条", self.cached_visible_history().0.len())),
                        )
                    })
                    .when(history, |row| {
                        row.child(self.filter_chip(
                            "合并",
                            self.merge_only,
                            "git-filter-merges",
                            |this| this.merge_only = !this.merge_only,
                            cx,
                        ))
                        .child(self.filter_chip(
                            "有标记",
                            self.labeled_only,
                            "git-filter-labeled",
                            |this| this.labeled_only = !this.labeled_only,
                            cx,
                        ))
                    }),
            )
            .when_some(self.data.file_filter.clone(), |bar, file_path| {
                bar.child(
                    div()
                        .debug_selector(|| "git-file-filter-banner".into())
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(p.text))
                                .child(format!("文件历史：{file_path}")),
                        )
                        .child(
                            IconButton::new(Icon::Close, "清除文件筛选")
                                .plain()
                                .theme(theme)
                                .render()
                                .debug_selector(|| "git-clear-file-filter".into())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(GitGraphEvent::ClearFileFilter);
                                })),
                        ),
                )
            })
            .when(self.data.file_filter.is_none(), |bar| {
                bar.child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_muted))
                                .child("对比"),
                        )
                        .child(div().flex_1().min_w_0().child(self.compare.clone())),
                )
                .child(
                    SegmentedControl::new([
                        SegmentOption::new("历史")
                            .tooltip("提交历史")
                            .debug_selector("git-tab-history"),
                        SegmentOption::new("差异")
                            .tooltip("当前分支与对比分支的独有提交")
                            .debug_selector("git-tab-comparison")
                            .disabled(!self.comparison_available()),
                        SegmentOption::new("改动")
                            .tooltip("仅显示当前分支自分叉点以来的文件改动，不包含对比分支的新增提交")
                            .debug_selector("git-tab-branch-files")
                            .disabled(!self.comparison_available()),
                        SegmentOption::new("文件")
                            .tooltip("对比分支最新提交与当前工作区的全量文件差异")
                            .debug_selector("git-tab-files")
                            .disabled(!self.comparison_available()),
                    ])
                    .id("git-graph-tabs")
                    .compact()
                    .full_width()
                    .theme(theme)
                    .selected(tab as usize)
                    .on_change(move |index, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let tab = match index {
                                1 => GraphTab::Comparison,
                                2 => GraphTab::BranchFiles,
                                3 => GraphTab::Files,
                                _ => GraphTab::History,
                            };
                            if matches!(tab, GraphTab::BranchFiles | GraphTab::Files)
                                && this.tab != tab
                                && !this.loading
                            {
                                cx.emit(GitGraphEvent::RefreshFiles);
                            }
                            this.tab = tab;
                            this.sync_branch_file_rows(cx);
                            this.scroll = ScrollHandle::new();
                            cx.notify();
                        });
                    })
                    .render_with_tooltips(cx),
                )
            })
            .when(history, |row| {
                row.child(
                    SearchInput::new("搜索提交、Hash、作者")
                        .theme(theme)
                        .full_width()
                        .control(self.search.clone())
                        .render(),
                )
            })
    }
}
