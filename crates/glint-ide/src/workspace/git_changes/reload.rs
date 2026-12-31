use super::{inventory_has_conflict, same_git_path};
use super::super::*;

impl ProjectFiles {
    pub fn reload_open_documents(&mut self, cx: &mut Context<Self>) {
        self.reload_open_clean_files(cx);
        self.reload_open_live_diffs(cx);
    }

    pub(super) fn reload_open_live_diffs(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.diff_reload_task.is_some() {
            self.diff_reload_pending = true;
            return;
        }
        enum LiveDiffTarget {
            Worktree { id: u64, path: String, staged: bool },
            Branch { id: u64, base: String, path: String },
            Conflict { id: u64, path: String },
        }
        enum LiveReloadOutcome {
            Diff {
                id: u64,
                next_commit: Option<&'static str>,
                result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
            },
            DowngradeConflict {
                id: u64,
                commit: &'static str,
                result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
            },
        }
        let targets: Vec<LiveDiffTarget> = self
            .documents
            .iter()
            .filter_map(|doc| match &doc.view {
                DocumentView::Diff(diff) => {
                    if !diff.is_live_worktree() {
                        return None;
                    }
                    if let Some(base) = &diff.base {
                        Some(LiveDiffTarget::Branch {
                            id: doc.id,
                            base: base.clone(),
                            path: diff.path.clone(),
                        })
                    } else {
                        Some(LiveDiffTarget::Worktree {
                            id: doc.id,
                            path: diff.path.clone(),
                            staged: diff.commit == "已暂存",
                        })
                    }
                }
                DocumentView::Conflict { .. } => Some(LiveDiffTarget::Conflict {
                    id: doc.id,
                    path: doc.path.clone(),
                }),
                DocumentView::File(_) | DocumentView::Commit(_) => None,
            })
            .collect();
        if targets.is_empty() {
            self.diff_reload_pending = false;
            return;
        }
        self.diff_reload_pending = false;
        let work_root = root.clone();
        let Ok(job) = crate::async_job::Job::start(async move {
            let need_inventory = targets.iter().any(|target| {
                matches!(
                    target,
                    LiveDiffTarget::Worktree { .. } | LiveDiffTarget::Conflict { .. }
                )
            });
            let inventory = if need_inventory {
                Some(workspace_diff::inventory(&work_root))
            } else {
                None
            };
            let mut results = Vec::with_capacity(targets.len());
            for target in targets {
                match target {
                    LiveDiffTarget::Worktree { id, path, staged } => {
                        let (next_commit, result) = match inventory.as_ref() {
                            Some(Ok(inv)) => match inv
                                .sources
                                .values()
                                .find(|source| same_git_path(&source.path, Path::new(&path)))
                            {
                                Some(source) => {
                                    let (effective_staged, next_commit) =
                                        if !staged && !source.unstaged && source.staged {
                                            (true, Some("已暂存"))
                                        } else if staged && !source.staged && source.unstaged {
                                            (false, Some("工作区"))
                                        } else {
                                            (staged, None)
                                        };
                                    let loaded = workspace_diff::load_with_options(
                                        &source.for_layer(effective_staged),
                                        false,
                                    )
                                    .map(|mut change| change.take_lines());
                                    (next_commit, loaded)
                                }
                                None => (None, Ok(Vec::new())),
                            },
                            Some(Err(error)) => {
                                (None, Err(workspace_diff::LoadError::Other(error.clone())))
                            }
                            None => (None, Ok(Vec::new())),
                        };
                        results.push(LiveReloadOutcome::Diff {
                            id,
                            next_commit,
                            result,
                        });
                    }
                    LiveDiffTarget::Branch { id, base, path } => {
                        let result = git_project::branch_file_diff(&work_root, &base, &path).await;
                        results.push(LiveReloadOutcome::Diff {
                            id,
                            next_commit: None,
                            result,
                        });
                    }
                    LiveDiffTarget::Conflict { id, path } => {
                        let Some(Ok(inv)) = inventory.as_ref() else {
                            continue;
                        };
                        if inventory_has_conflict(inv, &path) {
                            continue;
                        }
                        let source = inv
                            .sources
                            .values()
                            .find(|source| same_git_path(&source.path, Path::new(&path)));
                        let (effective_staged, commit) = match source {
                            Some(src) if src.staged && !src.unstaged => (true, "已暂存"),
                            _ => (false, "工作区"),
                        };
                        let result = match source {
                            Some(src) => workspace_diff::load_with_options(
                                &src.for_layer(effective_staged),
                                false,
                            )
                            .map(|mut change| change.take_lines()),
                            None => Ok(Vec::new()),
                        };
                        results.push(LiveReloadOutcome::DowngradeConflict { id, commit, result });
                    }
                }
            }
            Ok(results)
        }) else {
            return;
        };
        self.diff_reload_task = Some(cx.spawn(async move |weak, cx| {
            let results = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.diff_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok(results) = results {
                    for outcome in results {
                        match outcome {
                            LiveReloadOutcome::Diff {
                                id,
                                next_commit,
                                result,
                            } => {
                                let duplicate = next_commit.is_some_and(|commit| {
                                    this.documents
                                        .iter()
                                        .find(|doc| doc.id == id)
                                        .and_then(|doc| match &doc.view {
                                            DocumentView::Diff(diff) => Some(diff.path.as_str()),
                                            _ => None,
                                        })
                                        .is_some_and(|path| {
                                            this.documents.iter().any(|other| {
                                                other.id != id
                                                    && matches!(
                                                        &other.view,
                                                        DocumentView::Diff(d)
                                                            if d.commit == commit && d.path == path
                                                    )
                                            })
                                        })
                                });
                                if let Some(document) =
                                    this.documents.iter_mut().find(|document| document.id == id)
                                    && let DocumentView::Diff(diff) = &mut document.view
                                {
                                    if let Some(commit) = next_commit
                                        && !duplicate
                                        && diff.commit != commit
                                    {
                                        diff.commit = commit.to_owned();
                                        // Recreate the DiffCard so its right-column header ("工作区" / "已暂存") updates too.
                                        diff.card = None;
                                    }
                                    diff.set_result(
                                        result,
                                        this.diff_style,
                                        this.diff_soft_wrap,
                                        true,
                                        cx,
                                    );
                                }
                            }
                            LiveReloadOutcome::DowngradeConflict { id, commit, result } => {
                                this.downgrade_conflict_tab_to_diff(id, commit, result, cx);
                            }
                        }
                    }
                    cx.notify();
                }
                if this.diff_reload_pending {
                    this.diff_reload_pending = false;
                    this.reload_open_live_diffs(cx);
                }
            });
        }));
    }

    fn downgrade_conflict_tab_to_diff(
        &mut self,
        id: u64,
        commit: &'static str,
        result: Result<Vec<gpui_glint::components::DiffLine>, workspace_diff::LoadError>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.documents.iter().position(|document| {
            document.id == id && matches!(document.view, DocumentView::Conflict { .. })
        }) else {
            return;
        };
        let path = self.documents[index].path.clone();
        let existing_diff_id = self.documents.iter().find_map(|other| {
            if other.id == id {
                return None;
            }
            match &other.view {
                DocumentView::Diff(diff)
                    if diff.commit == commit
                        && same_git_path(Path::new(&diff.path), Path::new(&path)) =>
                {
                    Some(other.id)
                }
                _ => None,
            }
        });
        if let Some(existing_id) = existing_diff_id {
            let was_active = self.active == Some(index);
            if let Some(existing) = self.documents.iter_mut().find(|doc| doc.id == existing_id)
                && let DocumentView::Diff(diff) = &mut existing.view
            {
                diff.set_result(
                    result,
                    self.diff_style,
                    self.diff_soft_wrap,
                    true,
                    cx,
                );
            }
            self.close(index, cx);
            if was_active
                && let Some(new_idx) = self.documents.iter().position(|doc| doc.id == existing_id)
            {
                self.activate(new_idx, cx);
            }
            return;
        }

        let mut diff = CommitDiff::new(commit.to_owned(), path);
        diff.set_result(
            result,
            self.diff_style,
            self.diff_soft_wrap,
            true,
            cx,
        );
        self.documents[index].view = DocumentView::Diff(diff);
        self.documents[index]._task = None;
    }

    pub fn reload_open_clean_files(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.file_reload_task.is_some() {
            self.file_reload_pending = true;
            return;
        }
        let targets: Vec<(u64, String, String, gpui::WeakEntity<FilePreview>)> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let DocumentView::File(view) = &doc.view else {
                    return None;
                };
                let preview = view.read(cx);
                if preview.is_dirty(cx) {
                    return None;
                }
                let current = preview.saved_content().map(str::to_owned)?;
                Some((doc.id, doc.path.clone(), current, view.downgrade()))
            })
            .collect();
        if targets.is_empty() {
            self.file_reload_pending = false;
            return;
        }
        self.file_reload_pending = false;
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            let mut updates = Vec::new();
            for (id, path, previous, view) in targets {
                let result = read(Target {
                    root: Some(work_root.clone()),
                    path: path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                if let Ok((_, _, Loaded::File(content))) = result
                    && content != previous
                {
                    updates.push((id, path, content, view));
                }
            }
            updates
        });
        let blame_root = (!ssh_project::is_remote(&root)).then(|| root.clone());
        self.file_reload_task = Some(cx.spawn(async move |weak, cx| {
            let updates = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.file_reload_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                for (id, path, content, doc_view) in updates {
                    if !this.documents.iter().any(|doc| doc.id == id) {
                        continue;
                    }
                    let reloaded = doc_view
                        .update(cx, |view, cx| {
                            view.reload_file_if_clean(content.clone(), cx)
                        })
                        .unwrap_or(false);
                    if reloaded
                        && !path.is_empty()
                        && let Some(blame_root) = blame_root.clone()
                        && let Ok(job) = crate::async_job::Job::start(async move {
                            git_project::blame(&blame_root, &path).await
                        })
                    {
                        cx.spawn(async move |_, cx| {
                            if let Ok(entries) = job.result().await {
                                let notes: Vec<SharedString> =
                                    entries.iter().map(|e| e.text.clone().into()).collect();
                                let targets: Vec<Option<SharedString>> = entries
                                    .into_iter()
                                    .map(|e| e.commit.map(Into::into))
                                    .collect();
                                let _ = doc_view.update(cx, |view, cx| {
                                    view.set_line_annotations(&content, notes, cx);
                                    view.set_line_annotation_targets(&content, targets, cx);
                                });
                            }
                        })
                        .detach();
                    }
                }
                if this.file_reload_pending {
                    this.file_reload_pending = false;
                    this.reload_open_clean_files(cx);
                }
            });
        }));
    }

    pub(in crate::workspace) fn refresh_tree_silent(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self
            .root
            .clone()
            .filter(|root| !ssh_project::is_remote(root))
        else {
            return;
        };
        if self.task.is_some() || self.tree_refresh_task.is_some() {
            self.tree_refresh_pending = true;
            return;
        }
        self.tree_refresh_pending = false;
        let root_path = root.to_string_lossy().into_owned();
        let expanded_dirs = self.tree.read(cx).expanded_directory_paths();
        let work_root = root.clone();
        let work_root_path = root_path.clone();
        let started = std::time::Instant::now();
        let work = cx.background_executor().spawn(async move {
            let root_result = read(Target {
                root: Some(work_root.clone()),
                path: work_root_path,
                line: None,
                end_line: None,
            })
            .await;
            let Ok((_, _, Loaded::Directory(root_entries, root_truncated))) = root_result else {
                return None;
            };
            let mut refreshed_folders = Vec::with_capacity(expanded_dirs.len());
            for dir_path in expanded_dirs {
                let res = read(Target {
                    root: Some(work_root.clone()),
                    path: dir_path.clone(),
                    line: None,
                    end_line: None,
                })
                .await;
                let value = match res {
                    Ok((_, _, Loaded::Directory(entries, truncated))) => Some((entries, truncated)),
                    _ => None,
                };
                refreshed_folders.push((dir_path, value));
            }
            Some((root_entries, root_truncated, refreshed_folders))
        });
        self.tree_refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.tree_refresh_task.take() {
                    task.detach();
                }
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                let cooldown = crate::changes_watcher::cooldown_for_refresh(started.elapsed());
                let next_until = std::time::Instant::now() + cooldown;
                this.changes_watch_cooldown_until = Some(
                    this.changes_watch_cooldown_until
                        .map_or(next_until, |existing| existing.max(next_until)),
                );
                if let Some((root_entries, root_truncated, refreshed_folders)) = result {
                    this.tree.update(cx, |view, cx| {
                        view.apply_directory_refresh(
                            &root_path,
                            root_entries,
                            root_truncated,
                            refreshed_folders,
                            cx,
                        );
                    });
                }
                if this.tree_refresh_pending {
                    this.tree_refresh_pending = false;
                    if let Some(watcher) = &this.changes_watcher {
                        watcher.wake_tree();
                    }
                }
            });
        }));
    }

}
