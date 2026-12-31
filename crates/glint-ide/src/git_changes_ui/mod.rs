//! Shared Git workspace changes UI and commit state centered on the project Changes workflow.
//! Both the project explorer Changes tab and the Agent diff sidebar's Git workspace view
//! delegate commit/amend/sync/undo state, the commit footer, context menus, and discard
//! confirmation dialogs to this module so they stay in sync and share one implementation.
mod change_menus;
mod commit_footer;

pub use change_menus::{
    ChangeMenuIds, GitChangeFileAction, build_change_action_confirm_dialog,
    build_change_menu_entries, render_change_context_menu,
};
pub use commit_footer::{CommitFooterIds, CommitFooterProps, render_commit_footer};

use crate::{async_job as provider, git_project, ssh_project, workspace_diff};
use gpui::{App, Context, Entity, EventEmitter, Task, prelude::*};
use gpui_glint::components::PromptEditor;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeOrigin {
    Project,
    DiffSidebar,
}

#[derive(Clone, Debug)]
pub enum GitCommitEvent {
    /// Emitted after a commit, commit+push, branch sync, or undo-last-commit finishes.
    Mutated { root: PathBuf },
    /// Emitted after staging, conflict staging, or discarding changes in one sidebar
    /// so the other sidebar can stay in sync when viewing the same repository.
    WorkspaceChanged { root: PathBuf, origin: ChangeOrigin },
}

#[derive(Default)]
pub struct GitCommitState {
    drafts: HashMap<PathBuf, Entity<PromptEditor>>,
    amend_last_commit: bool,
    summary_root: Option<PathBuf>,
    last_commit: Option<git_project::LastCommitSummary>,
    branch_sync: Option<git_project::BranchSyncStatus>,
    operation_state: Option<git_project::GitOperationState>,
    commit_task: Option<Task<()>>,
    git_action_task: Option<Task<()>>,
    notice: Option<(PathBuf, String)>,
}

impl EventEmitter<GitCommitEvent> for GitCommitState {}

impl GitCommitState {
    pub fn draft(&self, root: &Path) -> Option<Entity<PromptEditor>> {
        self.drafts.get(root).cloned()
    }

    pub fn ensure_draft(&mut self, root: &Path, cx: &mut Context<Self>) -> Entity<PromptEditor> {
        if let Some(entry) = self.drafts.get(root) {
            return entry.clone();
        }
        let entry = cx.new(|cx| PromptEditor::new(cx, "输入提交信息…").min_rows(2));
        cx.observe(&entry, |_, _, cx| cx.notify()).detach();
        self.drafts.insert(root.to_path_buf(), entry.clone());
        entry
    }

    pub fn has_nonempty_draft(&self, root: &Path, cx: &App) -> bool {
        self.drafts
            .get(root)
            .is_some_and(|entry| !entry.read(cx).value().trim().is_empty())
    }

    pub fn draft_ready(&self, root: &Path, cx: &App) -> bool {
        self.drafts.get(root).is_some_and(|entry| {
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

    pub fn operation_state_for(&self, root: &Path) -> Option<&git_project::GitOperationState> {
        (self.summary_root.as_deref() == Some(root))
            .then_some(self.operation_state.as_ref())
            .flatten()
    }

    pub fn notice_for(&self, root: &Path) -> Option<&str> {
        self.notice
            .as_ref()
            .and_then(|(notice_root, msg)| (notice_root == root).then_some(msg.as_str()))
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
            self.operation_state = None;
            self.summary_root = root.map(Path::to_path_buf);
            cx.notify();
        }
    }

    pub fn refresh_summary(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root) {
            if self.summary_root.as_deref() == Some(root.as_path()) {
                self.last_commit = None;
                self.branch_sync = None;
                self.operation_state = None;
                self.amend_last_commit = false;
            }
            cx.notify();
            return;
        }
        self.reset_for_root(Some(&root), cx);
        let work_root = root.clone();
        let Ok(job) = provider::Job::start(async move {
            let last = git_project::last_commit_summary(&work_root).await?;
            let sync = git_project::branch_sync_status(&work_root).await?;
            let operation = git_project::git_operation_state(&work_root).await?;
            Ok::<_, String>((last, sync, operation))
        }) else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.summary_root.as_ref() != Some(&root) {
                    return;
                }
                match result {
                    Ok((last, sync, operation)) => {
                        this.last_commit = last;
                        this.branch_sync = Some(sync);
                        if operation.is_some() {
                            this.amend_last_commit = false;
                        }
                        this.operation_state = operation;
                        cx.notify();
                    }
                    Err(_) => {
                        this.operation_state = None;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn toggle_amend(&mut self, root: &Path, cx: &mut Context<Self>) {
        if self.operation_state_for(root).is_some() {
            return;
        }
        self.amend_last_commit = !self.amend_last_commit;
        if self.amend_last_commit
            && let Some(entry) = self.drafts.get(root)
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
        let Some(entry) = self.drafts.get(&root) else {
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

    pub fn continue_operation(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root)
            || self.git_action_task.is_some()
            || self.commit_task.is_some()
        {
            return;
        }
        let Some(operation) = self.operation_state_for(&root).cloned() else {
            return;
        };
        if operation.unresolved_conflicts > 0 {
            self.notice = Some((
                root,
                format!(
                    "仍有 {} 个冲突文件未解决，请先解决并暂存后再继续",
                    operation.unresolved_conflicts
                ),
            ));
            cx.notify();
            return;
        }
        let entry = self.drafts.get(&root).cloned();
        let custom_message = if operation.kind == git_project::GitOperationKind::Merge {
            entry.as_ref().and_then(|editor| {
                let reader = editor.read(cx);
                let trimmed = reader.value().trim();
                (!reader.is_composing() && !trimmed.is_empty()).then(|| reader.value().to_owned())
            })
        } else {
            None
        };
        let submitted = custom_message.clone();
        let project = root.clone();
        let work_root = root.clone();
        let kind = operation.kind;
        self.notice = None;
        let Ok(job) = provider::Job::start(async move {
            git_project::continue_git_operation(&work_root, kind, custom_message.as_deref()).await
        }) else {
            self.notice = Some((
                project,
                format!("{}失败：无法启动异步任务", kind.continue_label()),
            ));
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
                    Ok(msg) => {
                        if let (Some(editor), Some(text)) = (&entry, &submitted) {
                            editor.update(cx, |editor, cx| {
                                if !editor.is_composing() && editor.value() == text {
                                    editor.set_value("", cx);
                                }
                            });
                        }
                        this.amend_last_commit = false;
                        msg
                    }
                    Err(error) => format!("{}失败：{error}", kind.continue_label()),
                };
                this.notice = Some((project.clone(), notice));
                this.refresh_summary(project.clone(), cx);
                cx.emit(GitCommitEvent::Mutated { root: project });
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn abort_operation(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if ssh_project::is_remote(&root)
            || self.git_action_task.is_some()
            || self.commit_task.is_some()
        {
            return;
        }
        let Some(operation) = self.operation_state_for(&root).cloned() else {
            return;
        };
        let project = root.clone();
        let work_root = root.clone();
        let kind = operation.kind;
        self.notice = None;
        let Ok(job) =
            provider::Job::start(async move { git_project::abort_git_operation(&work_root, kind).await })
        else {
            self.notice = Some((
                project,
                format!("{}失败：无法启动异步任务", kind.abort_label()),
            ));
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
                    Err(error) => format!("{}失败：{error}", kind.abort_label()),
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

