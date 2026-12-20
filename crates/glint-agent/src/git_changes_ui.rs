//! Shared Git workspace changes UI and commit state centered on the project Changes workflow.
//! Both the project explorer Changes tab and the Agent diff sidebar's Git workspace view
//! delegate commit/amend/sync/undo state, the commit footer, context menus, and discard
//! confirmation dialogs to this module so they stay in sync and share one implementation.
use crate::{AgentWorkspace, git_project, provider, ssh_project, workspace_diff};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle,
    FontWeight, KeyDownEvent, MouseButton, Pixels, Point, Task, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use gpui_glint::{
    components::{
        Button, ButtonKind, Checkbox, Dialog, Icon, PopupMenuAction, PopupMenuEntry, PromptEditor,
        Tooltip, context_menu_surface_with_preferences,
    },
    theme::ThemePreset,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangeOrigin {
    Project,
    DiffSidebar,
}

#[derive(Clone, Debug)]
pub(super) enum GitCommitEvent {
    /// Emitted after a commit, commit+push, branch sync, or undo-last-commit finishes.
    Mutated { root: PathBuf },
    /// Emitted after staging, conflict staging, or discarding changes in one sidebar
    /// so the other sidebar can stay in sync when viewing the same repository.
    WorkspaceChanged { root: PathBuf, origin: ChangeOrigin },
}

#[derive(Default)]
pub(super) struct GitCommitState {
    drafts: HashMap<PathBuf, (Entity<PromptEditor>, ThemePreset)>,
    amend_last_commit: bool,
    summary_root: Option<PathBuf>,
    last_commit: Option<git_project::LastCommitSummary>,
    branch_sync: Option<git_project::BranchSyncStatus>,
    commit_task: Option<Task<()>>,
    git_action_task: Option<Task<()>>,
    notice: Option<(PathBuf, String)>,
}

impl EventEmitter<GitCommitEvent> for GitCommitState {}

impl GitCommitState {
    pub fn draft_with_theme(&self, root: &Path, theme: ThemePreset) -> Option<Entity<PromptEditor>> {
        self.drafts
            .get(root)
            .and_then(|(entry, entry_theme)| (*entry_theme == theme).then(|| entry.clone()))
    }

    pub fn ensure_draft(
        &mut self,
        root: &Path,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Entity<PromptEditor> {
        if let Some((entry, entry_theme)) = self.drafts.get_mut(root) {
            if *entry_theme != theme {
                *entry_theme = theme;
                entry.update(cx, |entry, cx| entry.set_theme(theme, cx));
            }
            return entry.clone();
        }
        let entry = cx.new(|cx| {
            PromptEditor::new(cx, "输入提交信息…")
                .theme(theme)
                .min_rows(2)
        });
        cx.observe(&entry, |_, _, cx| cx.notify()).detach();
        self.drafts.insert(root.to_path_buf(), (entry.clone(), theme));
        entry
    }

    #[cfg(test)]
    pub fn draft(&self, root: &Path) -> Option<Entity<PromptEditor>> {
        self.drafts.get(root).map(|(entry, _)| entry.clone())
    }

    pub fn has_nonempty_draft(&self, root: &Path, cx: &App) -> bool {
        self.drafts
            .get(root)
            .is_some_and(|(entry, _)| !entry.read(cx).value().trim().is_empty())
    }

    pub fn draft_ready(&self, root: &Path, cx: &App) -> bool {
        self.drafts.get(root).is_some_and(|(entry, _)| {
            let entry = entry.read(cx);
            !entry.is_composing() && !entry.value().trim().is_empty()
        })
    }

    pub fn is_committing(&self) -> bool {
        self.commit_task.is_some()
    }

    pub fn is_acting(&self) -> bool {
        self.git_action_task.is_some()
    }

    pub fn amend_last_commit(&self) -> bool {
        self.amend_last_commit
    }

    pub fn last_commit_for(&self, root: &Path) -> Option<&git_project::LastCommitSummary> {
        (self.summary_root.as_deref() == Some(root))
            .then_some(self.last_commit.as_ref())
            .flatten()
    }

    pub fn branch_sync_for(&self, root: &Path) -> Option<&git_project::BranchSyncStatus> {
        (self.summary_root.as_deref() == Some(root))
            .then_some(self.branch_sync.as_ref())
            .flatten()
    }

    pub fn set_notice(&mut self, root: PathBuf, notice: String, cx: &mut Context<Self>) {
        self.notice = Some((root, notice));
        cx.notify();
    }

    pub fn clear_notice(&mut self, cx: &mut Context<Self>) {
        if self.notice.take().is_some() {
            cx.notify();
        }
    }

    pub fn notify_workspace_changed(
        &mut self,
        root: PathBuf,
        origin: ChangeOrigin,
        cx: &mut Context<Self>,
    ) {
        cx.emit(GitCommitEvent::WorkspaceChanged { root, origin });
    }

    pub fn reset_for_root(&mut self, root: Option<&Path>, cx: &mut Context<Self>) {
        if self.summary_root.as_deref() != root {
            self.amend_last_commit = false;
            self.last_commit = None;
            self.branch_sync = None;
            self.summary_root = root.map(Path::to_path_buf);
            cx.notify();
        }
    }

    pub fn refresh_summary(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root) {
            if self.summary_root.as_deref() == Some(root.as_path()) {
                self.last_commit = None;
                self.branch_sync = None;
            }
            cx.notify();
            return;
        }
        self.summary_root = Some(root.clone());
        let work_root = root.clone();
        let Ok(job) = provider::Job::start(async move {
            let last = git_project::last_commit_summary(&work_root).await?;
            let sync = git_project::branch_sync_status(&work_root).await?;
            Ok::<_, String>((last, sync))
        }) else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.summary_root.as_ref() != Some(&root) {
                    return;
                }
                if let Ok((last, sync)) = result {
                    this.last_commit = last;
                    this.branch_sync = Some(sync);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn toggle_amend(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.amend_last_commit = !self.amend_last_commit;
        if self.amend_last_commit
            && let Some((entry, _)) = self.drafts.get(root)
            && entry.read(cx).value().trim().is_empty()
            && let Some(last) = self.last_commit_for(root)
        {
            let entry = entry.clone();
            let message = last.message.clone();
            entry.update(cx, |entry, cx| {
                if !entry.is_composing() {
                    entry.set_value(message, cx);
                }
            });
        }
        cx.notify();
    }

    pub fn run_commit(&mut self, root: PathBuf, and_push: bool, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root)
            || self.commit_task.is_some()
            || self.git_action_task.is_some()
        {
            return;
        }
        let Some((entry, _)) = self.drafts.get(&root) else {
            return;
        };
        let entry = entry.clone();
        let message = {
            let reader = entry.read(cx);
            if reader.is_composing() || reader.value().trim().is_empty() {
                return;
            }
            reader.value().to_owned()
        };
        let submitted = message.clone();
        let amend = self.amend_last_commit;
        self.notice = None;
        let project = root.clone();
        if and_push {
            let work_root = root.clone();
            let Ok(job) = provider::Job::start(async move {
                git_project::commit_and_push_staged(&work_root, &message, amend).await
            }) else {
                self.notice = Some((project, "提交并推送失败：无法启动异步任务".to_owned()));
                cx.notify();
                return;
            };
            self.commit_task = Some(cx.spawn(async move |weak, cx| {
                let result = job.result().await;
                let _ = weak.update(cx, |this, cx| {
                    if let Some(task) = this.commit_task.take() {
                        task.detach();
                    }
                    let notice = match result {
                        Ok(msg) => {
                            entry.update(cx, |entry, cx| {
                                if !entry.is_composing() && entry.value() == submitted {
                                    entry.set_value("", cx);
                                }
                            });
                            this.amend_last_commit = false;
                            msg
                        }
                        Err(error) => format!("提交并推送失败：{error}"),
                    };
                    this.notice = Some((project.clone(), notice));
                    this.refresh_summary(project.clone(), cx);
                    cx.emit(GitCommitEvent::Mutated { root: project });
                    cx.notify();
                });
            }));
        } else {
            let work_root = root.clone();
            let work = cx.background_executor().spawn(async move {
                workspace_diff::commit_staged_with_options(&work_root, &message, amend).map(|()| {
                    if amend {
                        "已修改上次提交".to_owned()
                    } else {
                        "提交成功".to_owned()
                    }
                })
            });
            self.commit_task = Some(cx.spawn(async move |weak, cx| {
                let result = work.await;
                let _ = weak.update(cx, |this, cx| {
                    if let Some(task) = this.commit_task.take() {
                        task.detach();
                    }
                    let notice = match result {
                        Ok(msg) => {
                            entry.update(cx, |entry, cx| {
                                if !entry.is_composing() && entry.value() == submitted {
                                    entry.set_value("", cx);
                                }
                            });
                            this.amend_last_commit = false;
                            msg
                        }
                        Err(error) => {
                            if amend {
                                format!("修改上次提交失败：{error}")
                            } else {
                                format!("提交失败：{error}")
                            }
                        }
                    };
                    this.notice = Some((project.clone(), notice));
                    this.refresh_summary(project.clone(), cx);
                    cx.emit(GitCommitEvent::Mutated { root: project });
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    pub fn sync_branch(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root)
            || self.git_action_task.is_some()
            || self.commit_task.is_some()
        {
            return;
        }
        let project = root.clone();
        self.notice = None;
        let Ok(job) = provider::Job::start(async move { git_project::sync_branch(&root).await })
        else {
            self.notice = Some((project, "同步失败：无法启动异步任务".to_owned()));
            cx.notify();
            return;
        };
        self.git_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.git_action_task.take() {
                    task.detach();
                }
                let notice = match result {
                    Ok(msg) => msg,
                    Err(error) => format!("同步失败：{error}"),
                };
                this.notice = Some((project.clone(), notice));
                this.refresh_summary(project.clone(), cx);
                cx.emit(GitCommitEvent::Mutated { root: project });
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn undo_last_commit(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root)
            || self.git_action_task.is_some()
            || self.commit_task.is_some()
        {
            return;
        }
        let project = root.clone();
        self.notice = None;
        let work = cx
            .background_executor()
            .spawn(async move { workspace_diff::undo_last_commit_to_staged(&root) });
        self.git_action_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.git_action_task.take() {
                    task.detach();
                }
                let notice = match result {
                    Ok(()) => "已撤回上次提交到暂存区".to_owned(),
                    Err(error) => format!("撤回失败：{error}"),
                };
                this.notice = Some((project.clone(), notice));
                this.refresh_summary(project.clone(), cx);
                cx.emit(GitCommitEvent::Mutated { root: project });
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[derive(Clone, Copy)]
pub(super) struct CommitFooterIds {
    pub footer: &'static str,
    pub amend: &'static str,
    pub sync: &'static str,
    pub push_and_submit: &'static str,
    pub last_commit_bar: &'static str,
    pub undo_last_commit: &'static str,
    pub generate: &'static str,
    pub generate_spinner: &'static str,
    pub submit: &'static str,
    pub submit_spinner: &'static str,
    pub model_picker: &'static str,
    pub message: &'static str,
    pub message_scroll: &'static str,
}

impl CommitFooterIds {
    pub const PROJECT: Self = Self {
        footer: "project-commit-footer",
        amend: "project-commit-amend",
        sync: "project-commit-sync",
        push_and_submit: "project-commit-and-push",
        last_commit_bar: "project-last-commit-bar",
        undo_last_commit: "project-undo-last-commit",
        generate: "project-commit-generate",
        generate_spinner: "project-commit-generation-spinner",
        submit: "project-commit-submit",
        submit_spinner: "project-commit-spinner",
        model_picker: "project-commit-model",
        message: "project-commit-message",
        message_scroll: "project-commit-message-scroll",
    };

    pub const DIFF: Self = Self {
        footer: "diff-commit-footer",
        amend: "diff-commit-amend",
        sync: "diff-commit-sync",
        push_and_submit: "diff-commit-and-push",
        last_commit_bar: "diff-last-commit-bar",
        undo_last_commit: "diff-undo-last-commit",
        generate: "diff-commit-generate",
        generate_spinner: "diff-commit-generation-spinner",
        submit: "diff-commit-submit",
        submit_spinner: "diff-commit-spinner",
        model_picker: "diff-commit-model",
        message: "diff-commit-message",
        message_scroll: "diff-commit-message-scroll",
    };
}

pub(super) struct CommitFooterProps {
    pub ids: CommitFooterIds,
    pub root: PathBuf,
    pub theme: ThemePreset,
    pub can_commit: bool,
    pub has_changes: bool,
    pub generating: bool,
    pub model_picker: Option<AnyElement>,
    pub owner: Option<WeakEntity<AgentWorkspace>>,
    pub outer_padding: Pixels,
    pub card_radius: Pixels,
    pub card_bg: u32,
    pub max_editor_height: Pixels,
}

/// Renders the shared Git commit footer (amend, branch sync, commit message input,
/// AI wand + model picker, commit & push, commit submit, and undo last commit bar).
pub(super) fn render_commit_footer<V: gpui::Render>(
    commit: &Entity<GitCommitState>,
    props: CommitFooterProps,
    cx: &mut Context<V>,
) -> Option<Div> {
    if ssh_project::is_remote(&props.root) {
        return None;
    }
    let entry = commit
        .read(cx)
        .draft_with_theme(&props.root, props.theme)
        .unwrap_or_else(|| {
            commit.update(cx, |state, cx| {
                state.ensure_draft(&props.root, props.theme, cx)
            })
        });
    let p = props.theme.palette();
    let ids = props.ids;
    let state = commit.read(cx);
    let disabled = !props.can_commit;
    let submitting = state.is_committing();
    let syncing_or_undoing = state.is_acting();
    let amend_checked = state.amend_last_commit();
    let sync_badge = state.branch_sync_for(&props.root).map(|s| {
        if s.ahead > 0 || s.behind > 0 {
            format!("↓{} ↑{}", s.behind, s.ahead)
        } else if s.upstream.is_some() {
            "已同步".to_owned()
        } else {
            "未关联上游".to_owned()
        }
    });
    let last_commit = state.last_commit_for(&props.root).cloned();

    let commit_for_amend = commit.downgrade();
    let root_for_amend = props.root.clone();
    let amend_checkbox = Checkbox::new("修改上次提交")
        .checked(amend_checked)
        .theme(props.theme)
        .on_change(move |_, _, cx| {
            let _ = commit_for_amend.update(cx, |state, cx| {
                state.toggle_amend(&root_for_amend, cx);
            });
        });

    let commit_for_sync = commit.downgrade();
    let root_for_sync = props.root.clone();
    let amend_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .id(ids.amend)
                .debug_selector(move || ids.amend.into())
                .text_size(px(11.))
                .child(amend_checkbox.render()),
        )
        .child(
            div()
                .id(ids.sync)
                .debug_selector(move || ids.sync.into())
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded(px(6.))
                .text_size(px(11.))
                .text_color(rgb(if syncing_or_undoing {
                    p.text_muted
                } else {
                    p.accent
                }))
                .when(!syncing_or_undoing, |btn| {
                    btn.cursor_pointer()
                        .hover(move |style| style.bg(rgb(p.accent_tint)))
                        .on_click(move |_, _, cx| {
                            let _ = commit_for_sync.update(cx, |state, cx| {
                                state.sync_branch(root_for_sync.clone(), cx);
                            });
                        })
                })
                .child("同步")
                .when_some(sync_badge, |row, badge| {
                    row.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(badge),
                    )
                }),
        );

    let commit_for_push = commit.downgrade();
    let root_for_push = props.root.clone();
    let push_and_submit = div()
        .id(ids.push_and_submit)
        .debug_selector(move || ids.push_and_submit.into())
        .px_2()
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_size(px(11.))
        .text_color(rgb(if disabled { p.text_muted } else { p.text }))
        .when(!disabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(p.accent_tint)))
                .on_click(move |_, _, cx| {
                    let _ = commit_for_push.update(cx, |state, cx| {
                        state.run_commit(root_for_push.clone(), true, cx);
                    });
                })
        })
        .child("提交并推送");

    let commit_for_undo = commit.downgrade();
    let root_for_undo = props.root.clone();
    let owner_for_log = props.owner.clone();
    let last_commit_row = last_commit.map(|last| {
        let can_undo = last.can_undo_to_staged && !syncing_or_undoing && !submitting;
        let commit_id = last.id.clone();
        let owner_for_open = owner_for_log.clone();
        div()
            .id(ids.last_commit_bar)
            .debug_selector(move || ids.last_commit_bar.into())
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(rgb(p.panel))
            .text_size(px(11.))
            .child(
                div()
                    .id((ids.last_commit_bar, 0usize))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(p.text_muted))
                    .when(owner_for_open.is_some(), |label| {
                        label
                            .cursor_pointer()
                            .hover(move |style| style.text_color(rgb(p.text)))
                            .on_click(move |_, _, cx| {
                                if let Some(owner) = &owner_for_open {
                                    let id = commit_id.clone();
                                    let _ = owner.update(cx, |host, cx| {
                                        host.hide_bottom_terminal_immediately();
                                        host.project_files.update(cx, |files, cx| {
                                            files.show_bottom_git_log_at_commit(id.clone(), cx);
                                        });
                                        cx.notify();
                                    });
                                }
                            })
                    })
                    .child(format!("{} · {}", last.summary, last.date)),
            )
            .when(last.can_undo_to_staged, |row| {
                row.child(
                    div()
                        .id(ids.undo_last_commit)
                        .debug_selector(move || ids.undo_last_commit.into())
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.))
                        .text_color(rgb(if can_undo { p.accent } else { p.text_muted }))
                        .when(can_undo, |btn| {
                            btn.cursor_pointer()
                                .hover(move |style| style.bg(rgb(p.accent_tint)))
                                .on_click(move |_, _, cx| {
                                    let _ = commit_for_undo.update(cx, |state, cx| {
                                        state.undo_last_commit(root_for_undo.clone(), cx);
                                    });
                                })
                        })
                        .child("撤销"),
                )
            })
    });

    let generating = props.generating;

    let commit_for_submit = commit.downgrade();
    let root_for_submit = props.root.clone();
    let submit = div()
        .id(ids.submit)
        .debug_selector(move || ids.submit.into())
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_color(rgb(if disabled { p.text_muted } else { p.accent }))
        .when(!disabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(p.accent_tint)))
                .on_click(move |_, _, cx| {
                    let _ = commit_for_submit.update(cx, |state, cx| {
                        state.run_commit(root_for_submit.clone(), false, cx);
                    });
                })
        })
        .child(if submitting {
            Icon::Spinner
                .render(14.)
                .with_animation(
                    ids.submit_spinner,
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |spinner, delta| {
                        spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::TAU * delta,
                        )))
                    },
                )
                .into_any_element()
        } else {
            Icon::ArrowUp.render(16.).into_any_element()
        });

    let wand_enabled = !generating && !submitting && props.owner.is_some();
    let owner_for_wand = props.owner.clone();
    let root_for_wand = props.root.clone();
    let entry_for_wand = entry.clone();
    let wand = div()
        .id(ids.generate)
        .debug_selector(move || ids.generate.into())
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_color(rgb(if (wand_enabled && props.has_changes) || generating {
            p.accent
        } else {
            p.text_muted
        }))
        .when(wand_enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(p.accent_tint)))
                .on_click(move |_, _, cx| {
                    if let Some(owner) = &owner_for_wand {
                        let _ = owner.update(cx, |workspace, cx| {
                            workspace.generate_commit_message(
                                root_for_wand.clone(),
                                entry_for_wand.clone(),
                                cx,
                            );
                        });
                    }
                })
        })
        .child(if generating {
            Icon::Spinner
                .render(14.)
                .with_animation(
                    ids.generate_spinner,
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |spinner, delta| {
                        spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::TAU * delta,
                        )))
                    },
                )
                .into_any_element()
        } else {
            Icon::Wand.render(15.).into_any_element()
        });

    let model = props.model_picker;

    Some(
        div()
            .debug_selector(move || ids.footer.into())
            .flex_shrink_0()
            .p(props.outer_padding)
            .flex()
            .flex_col()
            .gap_2()
            .child(amend_row)
            .child(
                div()
                    .id(ids.message)
                    .key_context("DiffCommitMessage")
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded(props.card_radius)
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(props.card_bg))
                    .debug_selector(move || ids.message.into())
                    .child(
                        div()
                            .id(ids.message_scroll)
                            .max_h(props.max_editor_height)
                            .overflow_y_scroll()
                            .child(entry),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(wand)
                            .child(div().flex_1().min_w_0().overflow_hidden().children(model))
                            .child(push_and_submit)
                            .child(
                                div().flex_shrink_0().child(
                                    Tooltip::new(
                                        submit,
                                        if submitting { "提交中…" } else { "提交" },
                                    )
                                    .theme(props.theme)
                                    .render(cx),
                                ),
                            ),
                    ),
            )
            .children(last_commit_row),
    )
}

#[derive(Clone)]
pub(super) enum GitChangeFileAction {
    DeleteUntracked(workspace_diff::Source),
    DiscardTracked(workspace_diff::Source),
    DiscardDirectory {
        root: PathBuf,
        directory: String,
        sources: Vec<workspace_diff::Source>,
    },
}

impl GitChangeFileAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::DeleteUntracked(_) => "删除文件",
            Self::DiscardTracked(_) => "撤销更改",
            Self::DiscardDirectory { .. } => "撤销目录下更改",
        }
    }

    pub fn target_description(&self) -> String {
        match self {
            Self::DeleteUntracked(source) | Self::DiscardTracked(source) => source.label.clone(),
            Self::DiscardDirectory {
                directory, sources, ..
            } => format!("{directory}（共 {} 个文件）", sources.len()),
        }
    }

    pub fn warning_text(&self) -> &'static str {
        match self {
            Self::DeleteUntracked(_) => "文件将从磁盘永久删除，无法通过 Git 恢复。",
            Self::DiscardTracked(_) => {
                "将同时撤销此文件的已暂存和未暂存更改，恢复到 HEAD。新增文件将被删除，重命名将恢复原路径。此操作无法撤回。"
            }
            Self::DiscardDirectory { .. } => {
                "将同时撤销此目录下所有已暂存和未暂存更改，恢复到 HEAD；新增及未跟踪文件将被删除，重命名将恢复原路径。此操作无法撤回。"
            }
        }
    }

    pub fn execute(self) -> Result<(), String> {
        match self {
            Self::DeleteUntracked(source) => workspace_diff::delete_untracked(&source),
            Self::DiscardTracked(source) => workspace_diff::discard_tracked(&source),
            Self::DiscardDirectory {
                root,
                directory,
                sources,
            } => workspace_diff::discard_directory(&root, &directory, &sources),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ChangeMenuIds {
    pub copy_relative: &'static str,
    pub copy_absolute: &'static str,
    pub discard_directory: &'static str,
    pub delete_untracked: &'static str,
    pub discard_tracked: &'static str,
    pub menu: &'static str,
    pub dialog: &'static str,
    pub confirm_button: &'static str,
}

impl ChangeMenuIds {
    pub const PROJECT: Self = Self {
        copy_relative: "project-diff-copy-relative-path",
        copy_absolute: "project-diff-copy-absolute-path",
        discard_directory: "project-diff-discard-directory",
        delete_untracked: "project-diff-delete-untracked",
        discard_tracked: "project-diff-discard-tracked",
        menu: "project-change-context-menu",
        dialog: "project-change-action-dialog",
        confirm_button: "confirm-project-change-action",
    };

    pub const DIFF: Self = Self {
        copy_relative: "diff-copy-relative-path",
        copy_absolute: "diff-copy-absolute-path",
        discard_directory: "diff-discard-directory",
        delete_untracked: "diff-delete-untracked",
        discard_tracked: "diff-discard-tracked",
        menu: "diff-file-context-menu",
        dialog: "diff-file-action-dialog",
        confirm_button: "confirm-diff-file-action",
    };
}

/// Builds the shared context menu items for a changed file or directory.
pub(super) fn build_change_menu_entries<V: 'static>(
    ids: ChangeMenuIds,
    path: &Path,
    label: &str,
    directory: bool,
    discard_target: Option<GitChangeFileAction>,
    on_close: impl Fn(&mut V) + Clone + 'static,
    on_request_action: impl Fn(&mut V, GitChangeFileAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Vec<PopupMenuEntry> {
    let absolute = path.to_string_lossy().into_owned();
    let relative = label.to_owned();
    let close_rel = on_close.clone();
    let close_abs = on_close;
    let mut items = vec![
        PopupMenuAction::in_context(ids.copy_relative, "复制相对路径", cx, move |this, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(relative.clone()));
            close_rel(this);
            cx.notify();
        })
        .into(),
        PopupMenuAction::in_context(ids.copy_absolute, "复制绝对路径", cx, move |this, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(absolute.clone()));
            close_abs(this);
            cx.notify();
        })
        .into(),
    ];

    if let Some(action) = discard_target {
        let (id, item_label) = match (&action, directory) {
            (GitChangeFileAction::DiscardDirectory { .. }, _) => {
                (ids.discard_directory, "撤销目录下更改…")
            }
            (GitChangeFileAction::DeleteUntracked(_), _) => (ids.delete_untracked, "删除文件…"),
            (GitChangeFileAction::DiscardTracked(_), _) => (ids.discard_tracked, "撤销更改…"),
        };
        items.push(
            PopupMenuAction::in_context(id, item_label, cx, move |this, window, cx| {
                on_request_action(this, action.clone(), window, cx);
            })
            .into(),
        );
    }

    items
}

/// Renders the shared anchored context menu for a changed file or directory.
pub(super) fn render_change_context_menu<V: 'static>(
    menu_id: &'static str,
    theme: ThemePreset,
    position: Point<Pixels>,
    focus: &FocusHandle,
    items: Vec<PopupMenuEntry>,
    on_close: impl Fn(&mut V) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let close_out = on_close.clone();
    let close_esc = on_close;
    let menu = context_menu_surface_with_preferences(menu_id, theme, 200., cx)
        .track_focus(focus)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
            close_out(this);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                close_esc(this);
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .children(items.into_iter().map(|entry| entry.render(theme)));
    gpui::deferred(
        gpui::anchored()
            .position(position)
            .snap_to_window_with_margin(px(8.))
            .child(menu.with_animation(
                gpui::SharedString::from(format!("{menu_id}-enter")),
                Animation::new(Duration::from_millis(110)).with_easing(gpui::ease_out_quint()),
                |view, t| view.opacity(0.65 + 0.35 * t).mt(px(3. * (1. - t))),
            )),
    )
    .with_priority(80)
    .into_any_element()
}

/// Renders the shared confirmation dialog for discarding changes or deleting untracked files.
pub(super) fn render_change_action_dialog<V: 'static>(
    ids: ChangeMenuIds,
    theme: ThemePreset,
    action: &GitChangeFileAction,
    focus_handles: &[FocusHandle],
    on_cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    on_confirm: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let cancel_enter = on_cancel.clone();
    let cancel_click = on_cancel.clone();
    let cancel_close = on_cancel;
    let confirm_enter = on_confirm.clone();
    let confirm_click = on_confirm;
    let confirm_selector = ids.confirm_button;

    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{}？", action.label())),
        )
        .child(div().text_size(px(12.)).child(action.target_description()))
        .child(action.warning_text())
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Plain)
                        .theme(theme)
                        .render()
                        .track_focus(&focus_handles[0])
                        .on_key_down(cx.listener(
                            move |this, event: &KeyDownEvent, window, cx| {
                                if event.keystroke.key == "enter" {
                                    cancel_enter(this, window, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cancel_click(this, window, cx);
                        })),
                )
                .child(
                    Button::new(action.label())
                        .theme(theme)
                        .render()
                        .debug_selector(move || confirm_selector.into())
                        .track_focus(&focus_handles[1])
                        .on_key_down(cx.listener(
                            move |this, event: &KeyDownEvent, window, cx| {
                                if event.keystroke.key == "enter" {
                                    confirm_enter(this, window, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            confirm_click(this, window, cx);
                        })),
                ),
        );
    let weak = cx.entity().downgrade();
    Dialog::new(ids.dialog, body)
        .width(460.)
        .theme(theme)
        .focus_handles(focus_handles.to_vec())
        .on_close(move |_, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                cancel_close(this, window, cx);
            });
        })
        .render()
}
