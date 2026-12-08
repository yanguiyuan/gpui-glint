//! Project browsing shares the persisted catalog with chat, but never selects a session.
use super::*;
use gpui_glint::components::{Select, SelectEvent, SelectOption};

#[derive(Default)]
pub(super) struct Repositories {
    home: Option<PathBuf>,
    selected: Option<PathBuf>,
    options: Vec<(String, PathBuf)>,
    select: Option<Entity<Select>>,
    task: Option<Task<()>>,
    error: Option<String>,
}

impl Repositories {
    pub(super) fn selected_root(&self) -> Option<PathBuf> {
        self.selected.clone()
    }
}

impl AgentWorkspace {
    pub(super) fn open_browser_project(&mut self, cx: &mut Context<Self>) {
        self.project_files.update(cx, |files, cx| {
            files.set_definition_modifier(self.history.definition_modifier, cx);
        });
        let root = self
            .browser_project
            .clone()
            .filter(|root| self.history.projects.contains(root))
            .or_else(|| self.history.active().project.clone())
            .or_else(|| self.history.projects.first().cloned());
        self.browser_project = root.clone();
        let Some(root) = root else { return };
        if self.browser_repositories.home.as_ref() != Some(&root) {
            self.browser_repositories = Repositories {
                home: Some(root.clone()),
                ..Default::default()
            };
        }
        let selected = self
            .browser_repositories
            .selected
            .clone()
            .unwrap_or_else(|| root.clone());
        self.open_browser_directory(selected, cx);
        self.refresh_browser_repositories(root, cx);
    }

    fn refresh_browser_repositories(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let work_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            agentspace::Space::load(&work_root).map(|space| {
                space.map(|space| {
                    let mut options = vec![("空间目录".to_owned(), work_root)];
                    options.extend(
                        space
                            .repositories()
                            .map(|(name, path)| (name.to_owned(), path.to_owned())),
                    );
                    options
                })
            })
        });
        self.browser_repositories.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.browser_repositories.home.as_ref() != Some(&root) {
                    return;
                }
                if let Some(task) = this.browser_repositories.task.take() {
                    task.detach();
                }
                this.browser_repositories.error = None;
                let options = match result {
                    Ok(Some(options)) => options,
                    Ok(None) => {
                        this.browser_repositories.select = None;
                        this.browser_repositories.options.clear();
                        cx.notify();
                        return;
                    }
                    Err(error) => {
                        this.browser_repositories.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                let selected = this
                    .browser_repositories
                    .selected
                    .clone()
                    .filter(|selected| options.iter().any(|(_, path)| path == selected))
                    .unwrap_or_else(|| root.clone());
                let select = cx.new(|cx| {
                    Select::new([], cx)
                        .searchable(true)
                        .width(200.)
                        .theme(this.theme)
                });
                cx.subscribe(&select, |this, _, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(value) = event;
                    if let Some((_, root)) = this
                        .browser_repositories
                        .options
                        .iter()
                        .find(|(_, root)| root.to_string_lossy().as_ref() == value.as_ref())
                    {
                        let root = root.clone();
                        this.browser_repositories.selected = Some(root.clone());
                        this.open_browser_directory(root, cx);
                    }
                })
                .detach();
                select.update(cx, |select, cx| {
                    select.set_options(
                        options
                            .iter()
                            .map(|(name, path)| {
                                SelectOption::new(path.to_string_lossy().into_owned(), name.clone())
                            })
                            .collect::<Vec<_>>(),
                        cx,
                    );
                    select.set_selected(Some(selected.to_string_lossy().into_owned().into()), cx);
                });
                let changed = this
                    .browser_repositories
                    .selected
                    .as_ref()
                    .is_some_and(|old| old != &selected);
                this.browser_repositories.selected = Some(selected.clone());
                this.browser_repositories.options = options;
                this.browser_repositories.select = Some(select);
                if changed && this.page == crate::Page::Projects {
                    this.open_browser_directory(selected, cx);
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn open_browser_directory(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.project_files
            .update(cx, |files, cx| files.set_root(root, cx));
        self.refresh_git_repository(true, cx);
        cx.notify();
    }

    pub(super) fn focus_go_server_project(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(crate::Page::Projects, window, cx);
        if self.project_files.read(cx).root() == Some(root.as_path()) {
            return;
        }
        if self.select_browser_repository(&root, cx) {
            self.open_browser_directory(root, cx);
        } else {
            self.choose_project(root, cx);
        }
    }

    pub(super) fn select_browser_repository(
        &mut self,
        root: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .browser_repositories
            .options
            .iter()
            .any(|(_, path)| path == root)
        {
            self.browser_repositories.selected = Some(root.to_path_buf());
            if let Some(select) = &self.browser_repositories.select {
                select.update(cx, |select, cx| {
                    select.set_selected(Some(root.to_string_lossy().into_owned().into()), cx);
                });
            }
            true
        } else {
            false
        }
    }

    pub(super) fn projects_topbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let explorer_visible = self.project_files.read(cx).is_explorer_visible();
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(if self.host_shell.is_some() {
                0.
            } else if cfg!(target_os = "macos") {
                80.
            } else {
                16.
            }))
            .pr_3()
            .text_size(px(12.))
            .debug_selector(|| "projects-topbar".into())
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起文件目录")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-topbar-sidebar".into())
                    .when(explorer_visible, |button| button.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project_files
                            .update(cx, |files, cx| files.toggle_explorer(cx));
                    })),
            )
            .child(self.project_selector_at(project_ui::WorkspacePicker::BrowserProject, cx))
            .when_some(self.browser_repositories.select.clone(), |bar, select| {
                if select.read(cx).theme_preset() != self.theme {
                    select.update(cx, |select, cx| select.set_theme(self.theme, cx));
                }
                bar.child(div().text_color(rgb(p.text_muted)).child("关联项目"))
                    .child(
                        div()
                            .debug_selector(|| "browser-repository-select".into())
                            .child(select),
                    )
            })
            .children(self.git_branch_selector(cx))
            .when_some(self.browser_repositories.error.clone(), |bar, error| {
                bar.child(div().truncate().text_color(rgb(p.text_muted)).child(error))
            })
            .child(window_drag_region())
            .child(self.command_palette_trigger(
                "project-command-trigger",
                "project-topbar-search",
                cx,
            ))
            .child({
                let git_log_open = self.project_files.read(cx).is_git_log_bottom_open();
                IconButton::new(Icon::Workflow, "底部 Git 日志")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-topbar-git-log".into())
                    .when(git_log_open, |button| button.text_color(rgb(p.accent)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project_files
                            .update(cx, |files, cx| files.toggle_git_log_bottom(cx));
                    }))
            })
            .child(
                IconButton::new(Icon::Refresh, "刷新项目")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_browser_project(cx);
                        this.project_files.update(cx, |files, cx| {
                            files.refresh(cx);
                            files.refresh_graph(cx);
                        });
                    })),
            )
            .when(!self.background_tasks.host, |bar| {
                bar.child(self.background_tasks_menu(cx))
            })
    }

    pub(super) fn projects_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let body = div().size_full().min_w_0().min_h_0();
        if self.browser_project.is_some() {
            let bottom_terminal = self
                .show_bottom_terminal()
                .then(|| self.project_terminal_sidebar(cx).into_any_element());
            self.project_files.update(cx, |files, cx| {
                files.set_theme(self.theme, cx);
                files.set_bottom_panel(bottom_terminal);
            });
            body.child(self.project_files.clone())
        } else {
            body.flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child("选择项目以浏览目录和文件")
                .child(
                    Button::new("打开项目目录…")
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.open_project(cx))),
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn browsing_projects_keeps_chat_session_and_preview(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            host.choose_project(first.clone(), cx);
        });
        host.update_in(window, |host, window, cx| {
            let session = host.history.active;
            let count = host.history.sessions.len();
            let chat_preview = host.file_preview.view.entity_id();
            host.navigate(crate::Page::Projects, window, cx);
            assert_eq!(host.file_preview.view.entity_id(), chat_preview);
            host.choose_project(second.clone(), cx);
            assert_eq!(host.browser_project.as_ref(), Some(&second));
            assert!(host.history.projects.contains(&second));
            assert_eq!(host.history.active, session);
            assert_eq!(host.history.sessions.len(), count);
            assert_eq!(host.history.active().project.as_ref(), Some(&first));
            host.navigate(crate::Page::Chat, window, cx);
            assert_eq!(host.file_preview.view.entity_id(), chat_preview);
            assert!(!host.file_preview.open);
            host.navigate(crate::Page::Projects, window, cx);
            assert_eq!(host.browser_project.as_ref(), Some(&second));
        });
    }
    #[gpui::test]
    fn agentspace_select_browses_repository_without_changing_session(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let space = dir.path().join("space");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&space).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(
            space.join("agentspace.toml"),
            r#"[[repositories]]
name = "App"
path = "../repo"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update_in(window, |host, window, cx| {
            host.choose_project(space.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
        });
        window.run_until_parked();
        let selected = repo.canonicalize().unwrap();
        let session = host.read_with(window, |host, _| host.history.active);
        host.update(window, |host, cx| {
            let select = host
                .browser_repositories
                .select
                .clone()
                .expect("AgentSpace select");
            assert_eq!(host.browser_repositories.options.len(), 2);
            select.update(cx, |_, cx| {
                cx.emit(SelectEvent::Changed(
                    selected.to_string_lossy().into_owned().into(),
                ))
            });
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.browser_repositories.selected.as_ref(), Some(&selected));
            assert_eq!(host.browser_project.as_ref(), Some(&space));
            assert_eq!(host.history.active, session);
            assert_eq!(host.history.active().project.as_ref(), Some(&space));
        });
    }

    #[gpui::test]
    fn project_page_renders_branch_selector_and_switches_worktree_without_changing_session(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let repo = dir.path().join("repo");
        let worktree = dir.path().join("repo-wt");
        std::fs::create_dir_all(&repo).unwrap();
        let run_git = |cwd: &std::path::Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(cwd)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run_git(&repo, &["init", "-b", "main"]);
        run_git(&repo, &["config", "user.name", "Test"]);
        run_git(&repo, &["config", "user.email", "test@example.com"]);
        std::fs::write(repo.join("README.md"), "hi\n").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "init"]);
        run_git(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                "feat/wt",
                worktree.to_str().unwrap(),
            ],
        );

        let repo_canon = repo.canonicalize().unwrap();
        let worktree_canon = worktree.canonicalize().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update_in(window, |host, window, cx| {
            host.choose_project(repo_canon.clone(), cx);
            host.navigate(crate::Page::Projects, window, cx);
        });
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.git_ui.project = Some(repo_canon.clone());
            host.git_ui.repository = Some(git_project::Repository {
                current: "main".into(),
                branches: vec!["main".into(), "feat/wt".into()],
                worktree: repo_canon.clone(),
                common_dir: repo_canon.join(".git"),
                worktrees: vec![
                    git_project::Worktree {
                        path: repo_canon.clone(),
                        branch: Some("refs/heads/main".into()),
                        ..Default::default()
                    },
                    git_project::Worktree {
                        path: worktree_canon.clone(),
                        branch: Some("refs/heads/feat/wt".into()),
                        ..Default::default()
                    },
                ],
            });
            host.git_ui.refreshed = Some(std::time::Instant::now());
            cx.notify();
        });
        window.run_until_parked();
        let chat_session = host.read_with(window, |host, _| host.history.active);
        let trigger = window.debug_bounds("project-topbar-git-branch").unwrap();
        window.simulate_click(trigger.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("worktree-row").is_some());
        assert!(window.debug_bounds("open-git-graph").is_some());

        host.update(window, |host, cx| {
            assert_eq!(host.current_git_project().as_ref(), Some(&repo_canon));
            assert!(host.git_branch_selector(cx).is_some());
            host.open_browser_worktree(worktree_canon.clone(), cx);
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.page, crate::Page::Projects);
            assert_eq!(host.browser_project.as_ref(), Some(&worktree_canon));
            assert_eq!(host.history.active, chat_session);
            assert_eq!(host.history.active().project.as_ref(), Some(&repo_canon));
        });
    }
}
