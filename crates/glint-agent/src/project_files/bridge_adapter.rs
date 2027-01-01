//! Adapter implementing `glint_ide::bridge::AgentBridge` for `AgentWorkspace`.

use crate::{AgentWorkspace, commit_message};
use glint_ide::bridge::{AgentBridge, AgentBridgeHandle};
use gpui::{AnyElement, App, Entity, EntityId, WeakEntity, Window};
use gpui_glint::{
    components::{ComposerSubmission, DocumentContentWidth, DocumentTocStyle, PromptEditor},
    theme::ThemePreset,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) struct WorkspaceAgentBridge {
    owner: WeakEntity<AgentWorkspace>,
}

impl WorkspaceAgentBridge {
    pub(crate) fn new(owner: WeakEntity<AgentWorkspace>) -> AgentBridgeHandle {
        Rc::new(Self { owner })
    }
}

impl AgentBridge for WorkspaceAgentBridge {
    fn send_context_to_chat(&self, label: String, content: String, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.send_context_to_chat(label, content, cx);
        });
    }

    fn hide_bottom_terminal(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.hide_bottom_terminal_immediately();
            cx.notify();
        });
    }

    fn open_bottom_terminal(&self, window: &mut Window, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.terminal_ui.bottom = true;
            host.open_project_terminal(window, cx);
        });
    }

    fn on_toc_style_changed(&self, style: DocumentTocStyle, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.history.toc_style = style;
            host.apply_toc_style(cx);
            host.save(cx);
        });
    }

    fn on_content_width_changed(&self, width: DocumentContentWidth, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.history.content_width = width;
            host.apply_content_width(cx);
            host.save(cx);
        });
    }

    fn notify_host(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |_, cx| cx.notify());
    }

    fn is_commit_generating(&self, root: &Path, cx: &App) -> bool {
        self.owner
            .read_with(cx, |workspace, _| {
                workspace.edits_ui.commit_generation.contains_key(root)
            })
            .unwrap_or(false)
    }

    fn render_commit_model_picker(
        &self,
        id: &'static str,
        theme: ThemePreset,
        cx: &App,
    ) -> Option<AnyElement> {
        let (label, options, value, open) = self
            .owner
            .read_with(cx, |workspace, _| {
                (
                    workspace.commit_model_label(cx),
                    workspace.commit_model_options(cx),
                    workspace.commit_model_value(),
                    workspace.edits_ui.commit_model_open,
                )
            })
            .ok()?;
        Some(commit_message::model_picker(
            id,
            theme,
            label,
            options,
            value,
            open,
            self.owner.clone(),
            |this: &mut AgentWorkspace, open| this.edits_ui.commit_model_open = open,
            |this: &mut AgentWorkspace, value, cx| this.choose_commit_model(value, cx),
        ))
    }

    fn generate_commit_message(
        &self,
        root: PathBuf,
        entry: Entity<PromptEditor>,
        cx: &mut App,
    ) {
        let _ = self.owner.update(cx, |workspace, cx| {
            workspace.generate_commit_message(root, entry, cx);
        });
    }

    fn show_git_log_at_commit(&self, commit_id: String, cx: &mut App) {
        let _ = self.owner.update(cx, |host, cx| {
            host.hide_bottom_terminal_immediately();
            host.project_files.update(cx, |files, cx| {
                files.show_bottom_git_log_at_commit(commit_id.clone(), cx);
            });
            cx.notify();
        });
    }

    fn resolve_conflict_with_agent(
        &self,
        project: &Path,
        submission: ComposerSubmission,
        cx: &mut App,
    ) -> Result<(), String> {
        let project = project.to_path_buf();
        match self.owner.update(cx, |workspace, cx| -> Result<(), String> {
            let in_projects_page = workspace.page == crate::Page::Projects;
            let matches_active_project = if in_projects_page {
                workspace.browser_repositories.selected_root().as_ref() == Some(&project)
                    || workspace.browser_project.as_ref() == Some(&project)
                    || workspace.diff_repository_root().as_ref() == Some(&project)
            } else {
                workspace.diff_repository_root().as_ref() == Some(&project)
            };
            if !matches_active_project {
                return Err("项目已切换，请回到原项目后重试".into());
            }
            if workspace.any_run_busy()
                || workspace.edits_ui.undo_task.is_some()
                || !workspace.queued_requests.is_empty()
            {
                return Err("Agent 正在处理任务，请完成当前任务后重试".into());
            }
            if !workspace.active_model_enabled(cx) {
                return Err("请先连接并启用一个 Agent 模型".into());
            }
            if in_projects_page {
                workspace.ensure_project_agent_session(&project, cx);
            }
            workspace.send_to(
                workspace.history.active,
                submission,
                workspace.provider.clone(),
                false,
                cx,
            );
            if !workspace.session_busy(workspace.history.active) {
                return Err(workspace
                    .provider_error
                    .clone()
                    .unwrap_or_else(|| "Agent 请求未启动，请检查当前模型配置".into()));
            }
            if in_projects_page {
                workspace.layout.project_agent_open = true;
                workspace.layout.right_sidebar_width =
                    workspace.layout.right_sidebar_width.max(400.);
            } else {
                workspace.page = crate::Page::Chat;
                workspace.edits_ui.expanded = false;
            }
            cx.notify();
            Ok(())
        }) {
            Ok(inner) => inner,
            Err(_) => Err("会话已关闭".into()),
        }
    }

    fn on_conflict_resolved(&self, project: &Path, conflict_view_id: EntityId, cx: &mut App) {
        let project = project.to_path_buf();
        let _ = self.owner.update(cx, |workspace, cx| {
            if workspace.diff_repository_root().as_ref() == Some(&project)
                && workspace
                    .edits_ui
                    .conflicts
                    .iter()
                    .any(|view| view.entity_id() == conflict_view_id)
            {
                workspace.refresh_workspace_edits(cx);
            }
        });
    }
}
