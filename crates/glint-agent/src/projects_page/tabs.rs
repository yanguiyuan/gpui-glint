use super::*;
use crate::*;
use gpui_glint::components::MenuItem;
use std::path::Path;

impl AgentWorkspace {
    pub(super) fn animate_project_tabs_scroll_to(&mut self, target_x: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
        let target_x = target_x.clamp(-max_x, 0.);
        let start_x = f32::from(self.project_tabs_ui.scroll.offset().x);
        if (target_x - start_x).abs() < 0.5 {
            self.project_tabs_ui.scroll_anim = None;
            self.project_tabs_ui
                .scroll
                .set_offset(gpui::point(px(target_x), px(0.)));
            cx.notify();
            return;
        }
        let duration = std::time::Duration::from_millis(180);
        let frame = std::time::Duration::from_millis(16);
        let started = std::time::Instant::now();
        self.project_tabs_ui.scroll_anim = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(frame).await;
                let progress =
                    (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
                let eased = 1.0 - (1.0 - progress).powi(3);
                let next_x = start_x + (target_x - start_x) * eased;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let max_now =
                            f32::from(this.project_tabs_ui.scroll.max_offset().x).max(0.);
                        let clamped = next_x.clamp(-max_now, 0.);
                        this.project_tabs_ui
                            .scroll
                            .set_offset(gpui::point(px(clamped), px(0.)));
                        if progress >= 1.0 {
                            this.project_tabs_ui.scroll_anim = None;
                        }
                        cx.notify();
                        progress < 1.0
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(super) fn scroll_project_tabs_by_step(&mut self, direction: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.project_tabs_ui.scroll.max_offset().x).max(0.);
        if max_x <= 1.0 {
            return;
        }
        let viewport_w = f32::from(self.project_tabs_ui.scroll.bounds().size.width).max(160.);
        let step = (viewport_w * 0.72).clamp(140., 420.);
        let cur_x = f32::from(self.project_tabs_ui.scroll.offset().x);
        let mut target = (cur_x + direction * step).clamp(-max_x, 0.);
        if target > -28. {
            target = 0.;
        } else if target < -(max_x - 28.) {
            target = -max_x;
        }
        self.animate_project_tabs_scroll_to(target, cx);
    }

    pub(crate) fn switch_project_workspace(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.project_tabs_ui.tab_menu = None;
        self.project_tabs_ui.overflow_menu = None;
        if self.select_browser_repository(&root, cx) {
            self.open_browser_directory(root, cx);
        } else {
            if !self.history.projects.contains(&root) {
                self.history.projects.push(root.clone());
            }
            self.browser_project = Some(root);
            self.open_browser_project(cx);
        }
    }

    pub(super) fn close_project_workspaces(
        &mut self,
        roots: &[PathBuf],
        preferred_active: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.project_tabs_ui.tab_menu = None;
        self.project_tabs_ui.overflow_menu = None;
        if roots.is_empty() {
            return;
        }
        let active_root = self.project_files.read(cx).root().map(PathBuf::from);
        let was_active = active_root
            .as_ref()
            .is_some_and(|root| roots.iter().any(|target| target == root))
            || self
                .browser_project
                .as_ref()
                .is_some_and(|root| roots.iter().any(|target| target == root));

        let mut kept = Vec::with_capacity(self.project_workspaces.len());
        let mut removed_any = false;
        for tab in std::mem::take(&mut self.project_workspaces) {
            if roots.iter().any(|target| target == &tab.root) {
                removed_any = true;
                if let Some(files) = tab.files {
                    files.update(cx, |files, cx| files.set_visible(false, cx));
                }
            } else {
                kept.push(tab);
            }
        }
        self.project_workspaces = kept;
        if !removed_any {
            return;
        }
        if self.project_workspaces.len() <= 1 {
            self.project_tabs_ui.scroll_anim = None;
            self.project_tabs_ui.scroll_state.set((false, false));
        }

        if was_active {
            let next_index = preferred_active
                .as_ref()
                .and_then(|preferred| {
                    self.project_workspaces
                        .iter()
                        .position(|tab| &tab.root == preferred)
                })
                .or_else(|| {
                    self.project_workspaces
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, tab)| tab.last_used)
                        .map(|(idx, _)| idx)
                });
            if let Some(next_index) = next_index {
                let next_root = self.project_workspaces[next_index].root.clone();
                if let Some(existing) = self.project_workspaces[next_index].files.clone() {
                    self.project_files = existing;
                } else {
                    let (entity, sub) = self.spawn_project_files(cx);
                    self.project_files = entity;
                    self.project_workspaces[next_index]._subscription = Some(sub);
                }
                self.switch_project_workspace(next_root, cx);
            } else {
                self.browser_project = None;
                self.browser_repositories = Repositories::default();
                let (entity, sub) = self.spawn_project_files(cx);
                entity.update(cx, |files, cx| files.set_visible(false, cx));
                self.project_files = entity;
                self._subscriptions.push(sub);
                self.sync_open_project_workspaces_history(cx);
                cx.notify();
            }
        } else {
            self.sync_open_project_workspaces_history(cx);
            cx.notify();
        }
    }

    pub(crate) fn close_project_workspace(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.close_project_workspaces(&[root.to_path_buf()], None, cx);
    }

    pub(super) fn close_project_workspaces_to_left(&mut self, anchor: &Path, cx: &mut Context<Self>) {
        let Some(index) = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor)
        else {
            return;
        };
        let roots: Vec<PathBuf> = self.project_workspaces[..index]
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(anchor.to_path_buf()), cx);
    }

    pub(super) fn close_project_workspaces_to_right(&mut self, anchor: &Path, cx: &mut Context<Self>) {
        let Some(index) = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor)
        else {
            return;
        };
        let roots: Vec<PathBuf> = self.project_workspaces[index + 1..]
            .iter()
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(anchor.to_path_buf()), cx);
    }

    pub(super) fn close_other_project_workspaces(&mut self, keep: &Path, cx: &mut Context<Self>) {
        let roots: Vec<PathBuf> = self
            .project_workspaces
            .iter()
            .filter(|tab| tab.root != keep)
            .map(|tab| tab.root.clone())
            .collect();
        self.close_project_workspaces(&roots, Some(keep.to_path_buf()), cx);
    }

    pub(crate) fn project_workspace_tab_context_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.page != crate::Page::Projects {
            return None;
        }
        let state = self.project_tabs_ui.tab_menu.as_ref()?;
        let anchor_root = state.root.clone();
        let anchor_index = self
            .project_workspaces
            .iter()
            .position(|tab| tab.root == anchor_root)?;
        let has_left = anchor_index > 0;
        let has_right = anchor_index + 1 < self.project_workspaces.len();
        let has_others = self.project_workspaces.len() > 1;
        let weak_dismiss = cx.entity().downgrade();
        let weak_action = cx.entity().downgrade();
        Some(
            gpui_glint::components::TabContextMenu::new("project-tab-menu", state.position)
                .theme(self.theme(cx))
                .availability(has_left, has_right, has_others)
                .debug_selector("project-tab-menu")
                .item_prefix("project-tab-menu")
                .focus_handle(state.focus.clone())
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        this.project_tabs_ui.tab_menu = None;
                        cx.notify();
                    });
                })
                .on_action(move |action, _, cx| {
                    let _ = weak_action.update(cx, |this, cx| {
                        this.project_tabs_ui.tab_menu = None;
                        match action {
                            gpui_glint::components::TabContextAction::CloseCurrent => {
                                this.close_project_workspace(&anchor_root, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseLeft => {
                                this.close_project_workspaces_to_left(&anchor_root, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseRight => {
                                this.close_project_workspaces_to_right(&anchor_root, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseOthers => {
                                this.close_other_project_workspaces(&anchor_root, cx);
                            }
                        }
                    });
                })
                .render(cx),
        )
    }

    pub(crate) fn project_workspace_tabs_overflow_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.page != crate::Page::Projects || self.project_workspaces.len() <= 1 {
            return None;
        }
        let state = self.project_tabs_ui.overflow_menu.as_ref()?;
        let active_root = self.project_files.read(cx).root().map(PathBuf::from);
        let weak_dismiss = cx.entity().downgrade();
        let mut menu = gpui_glint::components::ContextMenu::new(
            "project-tabs-overflow-menu",
            state.position,
        )
        .width(224.)
        .max_height(320.)
        .theme(self.theme(cx))
        .priority(80)
        .debug_selector("project-tabs-overflow-menu")
        .focus_handle(state.focus.clone())
        .on_dismiss(move |_, cx| {
            let _ = weak_dismiss.update(cx, |this, cx| {
                this.project_tabs_ui.overflow_menu = None;
                cx.notify();
            });
        });

        for (idx, tab) in self.project_workspaces.iter().enumerate() {
            let root = tab.root.clone();
            let is_active = active_root.as_ref() == Some(&tab.root);
            let label = project_grouping::project_label(&self.history, &tab.root);
            let icon = if is_active {
                Icon::CheckCircle
            } else {
                project_grouping::project_icon(&self.history, &tab.root)
            };
            menu = menu.child(
                MenuItem::new(("project-tabs-overflow-item", idx), label)
                    .icon(icon)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(move || format!("project-tabs-overflow-item:{idx}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_tabs_ui.overflow_menu = None;
                        this.switch_project_workspace(root.clone(), cx);
                    })),
            );
        }

        Some(menu.render(cx))
    }

}
