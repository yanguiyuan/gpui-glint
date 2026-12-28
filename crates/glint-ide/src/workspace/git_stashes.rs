//! Git stash list, preview, and context-menu actions for ProjectFiles.

use super::*;

impl ProjectFiles {
    pub(super) fn refresh_stashes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            self.stashes.clear();
            self.stashes_task = None;
            return;
        };
        if ssh_project::is_remote(&root) {
            self.stashes.clear();
            self.stashes_task = None;
            return;
        }
        let work_root = root.clone();
        let job = match crate::async_job::Job::start(async move {
            git_project::list_stashes(&work_root).await
        }) {
            Ok(job) => job,
            Err(_) => return,
        };
        self.stashes_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stashes_task = None;
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(entries) = result {
                    let changed = this.stashes != entries;
                    this.stashes = entries;
                    let valid_refs: std::collections::HashSet<String> = this
                        .stashes
                        .iter()
                        .map(|s| s.reference.clone())
                        .collect();
                    this.expanded_stashes.retain(|r| valid_refs.contains(r));
                    if changed {
                        this.stash_files_cache.clear();
                        this.stash_files_loading.clear();
                        this.stash_files_errors.clear();
                        this.stash_files_tasks.clear();
                        let to_reload: Vec<String> =
                            this.expanded_stashes.iter().cloned().collect();
                        for reference in to_reload {
                            this.load_stash_files(reference, cx);
                        }
                    }
                    if let Some((ref_name, _)) = &this.stash_menu
                        && !valid_refs.contains(ref_name)
                    {
                        this.stash_menu = None;
                    }
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn run_stash_action(
        &mut self,
        action: &'static str,
        reference: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.stash_action_task.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        self.stash_menu = None;
        self.stash_error = None;
        let action_ref = reference.clone();
        let work_root = root.clone();
        let job = match crate::async_job::Job::start(async move {
            match action {
                "push" => git_project::stash_push(&work_root, None, true).await,
                "apply" => {
                    git_project::stash_apply(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                "pop" => {
                    git_project::stash_pop(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                "drop" => {
                    git_project::stash_drop(&work_root, reference.as_deref().unwrap_or("stash@{0}"))
                        .await
                }
                _ => Ok(String::new()),
            }
        }) {
            Ok(job) => job,
            Err(error) => {
                self.stash_error = Some(error);
                cx.notify();
                return;
            }
        };
        self.stash_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stash_action_task = None;
                match result {
                    Ok(_) => {
                        this.stash_error = None;
                        if matches!(action, "pop" | "drop")
                            && let Some(target_ref) = action_ref.as_deref()
                        {
                            let indices: Vec<usize> = this
                                .documents
                                .iter()
                                .enumerate()
                                .filter_map(|(i, doc)| {
                                    matches!(
                                        &doc.view,
                                        DocumentView::Diff(diff)
                                            if diff.stash_untracked.is_some()
                                                && diff.commit == target_ref
                                    )
                                    .then_some(i)
                                })
                                .collect();
                            for index in indices.into_iter().rev() {
                                this.close(index, cx);
                            }
                        }
                        this.refresh_changes(cx);
                    }
                    Err(error) => {
                        this.stash_error = Some(error);
                        this.refresh_stashes(cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn toggle_stash_expanded(&mut self, reference: String, cx: &mut Context<Self>) {
        if !self.expanded_stashes.remove(&reference) {
            self.expanded_stashes.insert(reference.clone());
            if !self.stash_files_cache.contains_key(&reference)
                && !self.stash_files_loading.contains(&reference)
            {
                self.load_stash_files(reference, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn load_stash_files(&mut self, reference: String, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        self.stash_files_loading.insert(reference.clone());
        self.stash_files_errors.remove(&reference);
        let ref_for_job = reference.clone();
        let job = match crate::async_job::Job::start(async move {
            git_project::stash_files(&root, &ref_for_job).await
        }) {
            Ok(job) => job,
            Err(err) => {
                self.stash_files_loading.remove(&reference);
                self.stash_files_errors.insert(reference, err);
                cx.notify();
                return;
            }
        };
        let ref_for_task = reference.clone();
        let task = cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.stash_files_loading.remove(&ref_for_task);
                this.stash_files_tasks.remove(&ref_for_task);
                match result {
                    Ok(files) => {
                        this.stash_files_cache.insert(ref_for_task.clone(), files);
                        this.stash_files_errors.remove(&ref_for_task);
                    }
                    Err(err) => {
                        this.stash_files_errors.insert(ref_for_task, err);
                    }
                }
                cx.notify();
            });
        });
        self.stash_files_tasks.insert(reference, task);
        cx.notify();
    }

    pub(super) fn stash_section(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let root = self.root.as_ref()?;
        if ssh_project::is_remote(root) {
            return None;
        }
        let has_changes = self
            .changes_by_root
            .get(root)
            .and_then(|state| state.snapshot.as_ref())
            .is_some_and(|snapshot| snapshot.has_changes());
        if self.stashes.is_empty() && !has_changes && self.stash_error.is_none() {
            return None;
        }
        let p = self.theme(cx).palette();
        let expanded = self.stashes_expanded;
        let busy = self.stash_action_task.is_some();
        let mut section = div()
            .debug_selector(|| "project-stash-section".into())
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.border))
            .px_2()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id("project-stash-header")
                    .h(px(26.))
                    .px_1p5()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stashes_expanded = !this.stashes_expanded;
                        cx.notify();
                    }))
                    .child(
                        Icon::disclosure(11., expanded)
                            .text_color(rgb(p.text_muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_muted))
                            .child("储藏"),
                    )
                    .when(has_changes, |row| {
                        row.child(
                            IconButton::new(Icon::Plus, "储藏当前更改")
                                .plain()
                                .theme(self.theme(cx))
                                .render()
                                .size(px(20.))
                                .debug_selector(|| "project-stash-push".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.run_stash_action("push", None, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(self.stashes.len().to_string()),
                    ),
            );

        if let Some(error) = &self.stash_error {
            section = section.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(rgb(self.theme(cx).tokens().danger))
                    .child(error.clone()),
            );
        }

        if expanded && !self.stashes.is_empty() {
            let list_max_h = if self.expanded_stashes.is_empty() {
                150.
            } else {
                280.
            };
            let diff_colors = self.theme(cx).diff_colors();
            let mut list = div()
                .id("project-stash-list")
                .max_h(px(list_max_h))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_0p5();
            for (idx, entry) in self.stashes.iter().enumerate() {
                let ref_click = entry.reference.clone();
                let ref_hover = entry.reference.clone();
                let ref_apply = entry.reference.clone();
                let ref_more = entry.reference.clone();
                let ref_right = entry.reference.clone();
                let is_expanded = self.expanded_stashes.contains(&entry.reference);
                let hovered = self.hovered_stash.as_deref() == Some(entry.reference.as_str())
                    || self
                        .stash_menu
                        .as_ref()
                        .is_some_and(|(r, _)| r == &entry.reference);
                let meta = match (entry.branch.is_empty(), entry.date_label.is_empty()) {
                    (false, false) => format!("{} · {}", entry.branch, entry.date_label),
                    (false, true) => entry.branch.clone(),
                    (true, false) => entry.date_label.clone(),
                    (true, true) => entry.reference.clone(),
                };
                list = list.child(
                    div()
                        .id(("project-stash-row", idx))
                        .debug_selector(move || format!("project-stash-row:{idx}"))
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .when(hovered, |row| row.bg(rgb(p.accent_tint)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_stash_expanded(ref_click.clone(), cx);
                        }))
                        .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                            if *is_hovered {
                                this.hovered_stash = Some(ref_hover.clone());
                            } else if this.hovered_stash.as_deref() == Some(ref_hover.as_str()) {
                                this.hovered_stash = None;
                            }
                            cx.notify();
                        }))
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.stash_menu = Some((ref_right.clone(), event.position));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            Icon::disclosure(10., is_expanded)
                                .flex_shrink_0()
                                .text_color(rgb(p.text_muted)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(entry.message.clone()),
                        )
                        .when(!hovered, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(120.))
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(meta),
                            )
                        })
                        .when(hovered, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("project-stash-apply", idx))
                                            .px_1p5()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.accent))
                                            .when(!busy, |btn| {
                                                btn.cursor_pointer()
                                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_stash_action(
                                                    "apply",
                                                    Some(ref_apply.clone()),
                                                    cx,
                                                );
                                            }))
                                            .child("应用"),
                                    )
                                    .child(
                                        IconButton::new(Icon::More, "储藏操作")
                                            .plain()
                                            .theme(self.theme(cx))
                                            .render()
                                            .size(px(20.))
                                            .on_click(|_, _, cx| cx.stop_propagation())
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(
                                                    move |this,
                                                          event: &gpui::MouseDownEvent,
                                                          _,
                                                          cx| {
                                                        cx.stop_propagation();
                                                        this.stash_menu = Some((
                                                            ref_more.clone(),
                                                            event.position,
                                                        ));
                                                        cx.notify();
                                                    },
                                                ),
                                            ),
                                    ),
                            )
                        }),
                );

                if is_expanded {
                    if self.stash_files_loading.contains(&entry.reference) {
                        list = list.child(
                            div()
                                .pl_5()
                                .py_1()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("加载改动文件…"),
                        );
                    } else if let Some(err) = self.stash_files_errors.get(&entry.reference) {
                        list = list.child(
                            div()
                                .pl_5()
                                .py_1()
                                .text_size(px(11.))
                                .text_color(rgb(self.theme(cx).tokens().danger))
                                .child(err.clone()),
                        );
                    } else if let Some(files) = self.stash_files_cache.get(&entry.reference) {
                        if files.is_empty() {
                            list = list.child(
                                div()
                                    .pl_5()
                                    .py_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("无文件改动"),
                            );
                        } else {
                            for (file_idx, file) in files.iter().enumerate() {
                                let normalized = file.path.replace('\\', "/");
                                let (dir_part, file_name) = match normalized.rsplit_once('/') {
                                    Some((dir, name)) => (Some(dir.to_owned()), name.to_owned()),
                                    None => (None, normalized),
                                };
                                let icon = Icon::for_file_name(&file_name);
                                let icon_color = Icon::color_for_file_name(&file_name);
                                let is_selected = self
                                    .active
                                    .and_then(|i| self.documents.get(i))
                                    .is_some_and(|doc| {
                                        matches!(
                                            &doc.view,
                                            DocumentView::Diff(diff)
                                                if diff.stash_untracked.is_some()
                                                    && diff.commit == entry.reference
                                                    && diff.path == file.path
                                        )
                                    });
                                let ref_for_file = entry.reference.clone();
                                let path_for_file = file.path.clone();
                                let untracked = file.untracked;
                                let row_key = idx * 100_000 + file_idx;
                                list = list.child(
                                    div()
                                        .id(("project-stash-file-row", row_key))
                                        .debug_selector(move || {
                                            format!("project-stash-file-row:{idx}:{file_idx}")
                                        })
                                        .h(px(24.))
                                        .flex_shrink_0()
                                        .pl_5()
                                        .pr_2()
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .when(is_selected, |row| row.bg(rgb(p.accent_tint)))
                                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                                        .child(
                                            icon.render(12.)
                                                .flex_shrink_0()
                                                .text_color(rgb(icon_color.unwrap_or(p.text_muted))),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .max_w(px(140.))
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(p.text))
                                                .child(file_name),
                                        )
                                        .child(match dir_part {
                                            Some(dir) => div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(10.5))
                                                .text_color(rgb(p.text_muted))
                                                .child(dir),
                                            None => div().flex_1(),
                                        })
                                        .when(untracked, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(diff_colors.added_marker))
                                                    .child("U"),
                                            )
                                        })
                                        .when(!untracked, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .text_size(px(10.5))
                                                    .when_some(file.additions, |s, add| {
                                                        s.child(
                                                            div()
                                                                .text_color(rgb(
                                                                    diff_colors.added_marker,
                                                                ))
                                                                .child(format!("+{add}")),
                                                        )
                                                    })
                                                    .when_some(file.deletions, |s, del| {
                                                        s.child(
                                                            div()
                                                                .text_color(rgb(
                                                                    diff_colors.deleted_marker,
                                                                ))
                                                                .child(format!("-{del}")),
                                                        )
                                                    }),
                                            )
                                        })
                                        .on_click(cx.listener(
                                            move |this, event: &gpui::ClickEvent, _, cx| {
                                                if event.click_count() >= 2 {
                                                    this.open_from_diff(&path_for_file, cx);
                                                } else {
                                                    this.open_diff(
                                                        CommitDiff::for_stash(
                                                            ref_for_file.clone(),
                                                            path_for_file.clone(),
                                                            untracked,
                                                        ),
                                                        cx,
                                                    );
                                                }
                                            },
                                        )),
                                );
                            }
                        }
                    }
                }
            }
            section = section.child(list);
        }
        Some(section.into_any_element())
    }

    pub(super) fn stash_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (reference, position) = self.stash_menu.clone()?;
        let ref_apply = reference.clone();
        let ref_pop = reference.clone();
        let ref_drop = reference;
        let weak_dismiss = cx.entity().downgrade();
        Some(
            gpui_glint::components::ContextMenu::new("project-stash-context-menu", position)
                .width(168.)
                .theme(self.theme(cx))
                .priority(60)
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        if this.stash_menu.take().is_some() {
                            cx.notify();
                        }
                    });
                })
                .child(
                    gpui_glint::components::MenuItem::new("stash-apply", "应用（保留储藏）")
                        .theme(self.theme(cx))
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_stash_action("apply", Some(ref_apply.clone()), cx);
                        })),
                )
                .child(
                    gpui_glint::components::MenuItem::new("stash-pop", "弹出（应用并删除）")
                        .theme(self.theme(cx))
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_stash_action("pop", Some(ref_pop.clone()), cx);
                        })),
                )
                .child(gpui_glint::components::menu_separator(self.theme(cx)))
                .child(
                    gpui_glint::components::MenuItem::new("stash-drop", "删除储藏")
                        .icon(Icon::Trash)
                        .theme(self.theme(cx))
                        .render()
                        .text_color(rgb(self.theme(cx).tokens().danger))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_stash_action("drop", Some(ref_drop.clone()), cx);
                        })),
                )
                .render(cx),
        )
    }

}
