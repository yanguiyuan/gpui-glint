use super::*;
use gpui::AnimationExt as _;
use gpui_glint::components::{
    Dialog, GitGraph, GitGraphEvent, InputField, MenuItem, SearchInput, Skeleton, Toast,
    ToastHost, ToastKind, Tooltip,
};
use std::time::{Duration, Instant};

pub struct State {
    pub graph: Entity<GitGraph>,
    pub toasts: Entity<ToastHost>,
    pub open: bool,
    pub picker_open: bool,
    worktree_actions: Option<PathBuf>,
    branch_actions: Option<String>,
    pub dialog: Option<WorktreeDialog>,
    branch_name: Entity<TextEntry>,
    branch_filter: Entity<TextEntry>,
    dialog_focus: [gpui::FocusHandle; 2],
    _branch_observer: Subscription,
    _filter_observer: Subscription,
    pub(crate) project: Option<PathBuf>,
    pub(crate) repository: Option<git_project::Repository>,
    pub(crate) refreshed: Option<Instant>,
    loading: bool,
    switching: bool,
    revision: u64,
    refresh_task: Option<Task<()>>,
    graph_revision: u64,
    history_limit: usize,
    target: String,
    pub(super) diff: Option<CommitDiff>,
    diff_revision: u64,
    _subscription: Subscription,
}
pub enum WorktreeDialog {
    Create {
        root: PathBuf,
        repo: git_project::Repository,
    },
    Remove {
        root: PathBuf,
        tree: git_project::Worktree,
    },
    StashAndSwitch {
        root: PathBuf,
        from_branch: String,
        target_branch: String,
        detail: String,
    },
}
pub(super) use glint_ide::commit_diff::CommitDiff;

impl State {
    pub fn new(theme: ThemePreset, cx: &mut Context<AgentWorkspace>) -> Self {
        let graph = cx.new(GitGraph::new);
        graph.update(cx, |g, cx| g.set_theme(theme, cx));
        let toasts = cx.new(|_| ToastHost::new().theme(theme));
        let branch_name = cx.new(|cx| TextEntry::new(cx, "例如 feat/abc-ef", "").theme(theme));
        let branch_filter = cx.new(|cx| TextEntry::new(cx, "搜索或新建分支…", "").theme(theme));
        let branch_observer = cx.observe(&branch_name, |_, _, cx| cx.notify());
        let filter_observer = cx.observe(&branch_filter, |_, _, cx| cx.notify());
        let subscription = cx.subscribe(&graph, |this, _, event: &GitGraphEvent, cx| {
            match event {
                GitGraphEvent::CompareBranch(branch) => {
                    this.git_ui.target = branch.clone();
                    this.refresh_git_graph(cx);
                }
                GitGraphEvent::SelectCommit(id) | GitGraphEvent::OpenCommit(id) => {
                    this.load_git_commit(id.clone(), cx)
                }
                GitGraphEvent::OpenFile { commit, path } => {
                    this.open_git_file(CommitDiff::new(commit.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenComparedFile { base, path } => {
                    this.open_git_file(CommitDiff::against_worktree(base.clone(), path.clone()), cx)
                }
                GitGraphEvent::OpenFilePreview { path } => {
                    this.reveal_preview_in_project(path.clone(), cx);
                }
                GitGraphEvent::RefreshFiles => this.load_git_graph(false, cx),
                GitGraphEvent::Refresh => {
                    this.refresh_git_repository(true, cx);
                    this.refresh_git_graph(cx);
                }
                GitGraphEvent::LoadMore => {
                    this.git_ui.history_limit += git_project::DEFAULT_HISTORY_LIMIT;
                    this.load_git_graph(false, cx);
                }
                GitGraphEvent::ClearFileFilter => {}
                GitGraphEvent::CloseRequested => this.git_ui.open = false,
            }
            cx.notify();
        });
        Self {
            graph,
            toasts,
            open: false,
            picker_open: false,
            worktree_actions: None,
            branch_actions: None,
            dialog: None,
            branch_name,
            branch_filter,
            dialog_focus: [cx.focus_handle(), cx.focus_handle()],
            _branch_observer: branch_observer,
            _filter_observer: filter_observer,
            project: None,
            repository: None,
            refreshed: None,
            loading: false,
            switching: false,
            revision: 0,
            refresh_task: None,
            graph_revision: 0,
            history_limit: git_project::DEFAULT_HISTORY_LIMIT,
            target: "master".into(),
            diff: None,
            diff_revision: 0,
            _subscription: subscription,
        }
    }
}
fn pinned_branches_key(repo: &git_project::Repository) -> PathBuf {
    if repo.common_dir.as_os_str().is_empty() {
        repo.worktree.clone()
    } else {
        repo.common_dir.clone()
    }
}

fn compact_worktree_path(path: &str) -> String {
    let chars: Vec<_> = path.chars().collect();
    if chars.len() <= 46 {
        return path.to_owned();
    }
    format!(
        "{}…{}",
        chars[..14].iter().collect::<String>(),
        chars[chars.len() - 31..].iter().collect::<String>()
    )
}

impl AgentWorkspace {
    fn git_toast(
        &mut self,
        title: &str,
        description: String,
        kind: ToastKind,
        duration: Duration,
        cx: &mut Context<Self>,
    ) {
        self.git_ui.toasts.update(cx, |toasts, cx| {
            toasts.push(
                Toast::new(title.to_owned())
                    .description(description)
                    .kind(kind)
                    .duration(Some(duration)),
                cx,
            );
        });
        cx.notify();
    }
    fn git_error(&mut self, title: &str, error: String, cx: &mut Context<Self>) {
        self.git_toast(title, error, ToastKind::Error, Duration::from_secs(10), cx);
    }
    pub(crate) fn current_git_project(&self) -> Option<PathBuf> {
        if self.page == crate::Page::Projects {
            self.browser_repositories
                .selected_root()
                .or_else(|| self.browser_project.clone())
        } else {
            self.history.active().project.clone()
        }
    }
    pub(crate) fn refresh_git_repository(&mut self, force: bool, cx: &mut Context<Self>) {
        let project = self.current_git_project();
        let changed = project != self.git_ui.project;
        if changed {
            self.git_ui.worktree_actions = None;
            self.git_ui.branch_actions = None;
            self.git_ui.dialog = None;
            self.git_ui.diff = None;
            self.git_ui.diff_revision += 1;
            self.git_ui.project = project.clone();
            self.git_ui.repository = None;
            self.git_ui.picker_open = false;
            self.git_ui.loading = false;
            self.git_ui.refreshed = None;
            self.git_ui.revision += 1;
            self.git_ui.refresh_task = None;
            self.git_ui.target = "master".into();
            self.git_ui.graph_revision += 1;
            self.git_ui.graph.update(cx, |g, cx| g.reset(cx));
            if self.git_ui.open {
                self.refresh_git_graph(cx);
            }
        }
        if self.git_ui.loading || self.git_ui.switching {
            return;
        }
        if !force
            && self
                .git_ui
                .refreshed
                .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.git_ui.refreshed = Some(Instant::now());
        let Some(root) = project else {
            self.git_ui.refresh_task = None;
            return;
        };
        self.git_ui.revision += 1;
        let revision = self.git_ui.revision;
        let job = match provider::Job::start(async move { git_project::repository(&root).await }) {
            Ok(job) => job,
            Err(_) => return,
        };
        self.git_ui.loading = true;
        self.git_ui.refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.git_ui.revision != revision {
                    return;
                }
                this.git_ui.loading = false;
                let repository = result.ok().flatten();
                let changed = repository != this.git_ui.repository;
                if let (Some(repo), Some(path)) = (&repository, &this.git_ui.project) {
                    let metadata = project_grouping::metadata(repo);
                    if this.history.project_metadata.get(path) != Some(&metadata) {
                        this.history.project_metadata.insert(path.clone(), metadata);
                        this.save(cx);
                    }
                }
                this.git_ui.repository = repository;
                if changed && this.git_ui.open {
                    this.refresh_git_graph(cx);
                }
                cx.notify();
            });
        }));
    }
    fn pinned_branches_for(&self, repo: &git_project::Repository) -> &[String] {
        self.history
            .pinned_git_branches
            .get(&pinned_branches_key(repo))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    fn toggle_pinned_git_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        if self.git_ui.switching {
            return;
        }
        let Some(repo) = self.git_ui.repository.as_ref() else {
            return;
        };
        let key = pinned_branches_key(repo);
        let entry = self
            .history
            .pinned_git_branches
            .entry(key.clone())
            .or_default();
        if let Some(index) = entry.iter().position(|item| item == &branch) {
            entry.remove(index);
            if entry.is_empty() {
                self.history.pinned_git_branches.remove(&key);
            }
        } else {
            entry.push(branch);
        }
        self.save(cx);
        cx.notify();
    }
    fn render_git_branch_row(
        &self,
        branch: String,
        pinned: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let t = self.theme.tokens();
        let row_group = SharedString::from(format!("git-branch-row:{branch}"));
        let actions_open = self.git_ui.branch_actions.as_deref() == Some(branch.as_str());
        let switch_branch = branch.clone();
        let pin_branch = branch.clone();
        let action_branch = branch.clone();
        let row_debug_branch = branch.clone();
        let more_debug_branch = branch.clone();
        let toggle_debug_branch = branch.clone();
        let trigger = IconButton::new(Icon::More, "分支操作")
            .id(SharedString::from(format!("branch-more-btn:{branch}")))
            .plain()
            .theme(self.theme)
            .render()
            .size(px(24.))
            .debug_selector(move || format!("branch-more:{more_debug_branch}"))
            .when(actions_open, |button| button.bg(rgb(p.border)))
            .when(!actions_open, |button| {
                button
                    .opacity(0.)
                    .group_hover(row_group.clone(), move |s| {
                        s.opacity(0.9).text_color(rgb(t.text_on_accent))
                    })
                    .hover(|s| s.opacity(1.).bg(gpui::rgba(0xffffff2e)))
            });
        let menu = MenuItem::new(
            SharedString::from(format!("toggle-pin-branch:{pin_branch}")),
            if pinned { "取消置顶" } else { "置顶分支" },
        )
        .icon(Icon::Pin)
        .theme(self.theme)
        .render()
        .debug_selector(move || format!("toggle-pin-branch:{toggle_debug_branch}"))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.git_ui.branch_actions = None;
            this.toggle_pinned_git_branch(pin_branch.clone(), cx);
        }));
        let weak = cx.entity().downgrade();
        let more_popover = Popover::new(
            SharedString::from(format!("branch-actions:{branch}")),
            trigger,
            menu,
        )
        .open(actions_open)
        .width(152.)
        .trigger_height(24.)
        .gap(4.)
        .padding(4.)
        .theme(self.theme)
        .on_open_change(move |open, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.git_ui.switching {
                    return;
                }
                if open {
                    this.git_ui.worktree_actions = None;
                    this.git_ui.branch_actions = Some(action_branch.clone());
                } else if this.git_ui.branch_actions.as_deref() == Some(action_branch.as_str()) {
                    this.git_ui.branch_actions = None;
                }
                cx.notify();
            });
        });
        div()
            .id(SharedString::from(format!("switch-branch:{branch}")))
            .debug_selector(move || {
                if pinned {
                    format!("pinned-branch:{row_debug_branch}")
                } else {
                    format!("branch-row:{row_debug_branch}")
                }
            })
            .group(row_group)
            .h(px(28.))
            .flex_shrink_0()
            .w_full()
            .pl(px(10.))
            .pr(px(4.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .rounded(px(7.))
            .text_size(px(13.))
            .text_color(rgb(t.text))
            .cursor_pointer()
            .when(actions_open, |row| row.bg(rgb(p.surface_subtle)))
            .hover(move |s| s.bg(rgb(t.accent)).text_color(rgb(t.text_on_accent)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.switch_git_branch(switch_branch.clone(), cx);
            }))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::GitBranch.render(14.).flex_shrink_0())
                    .child(div().min_w_0().truncate().child(branch)),
            )
            .child(more_popover)
    }
    pub(crate) fn git_branch_selector(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.git_ui.project != self.current_git_project() {
            return None;
        }
        let repo = self.git_ui.repository.as_ref()?;
        let p = self.theme.palette();
        let in_topbar = self.page == crate::Page::Projects;
        let trigger = div()
            .when(in_topbar, |trigger| {
                trigger.debug_selector(|| "project-topbar-git-branch".into())
            })
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(8.))
            .text_color(rgb(p.text_muted))
            .hover(|s| s.bg(rgb(p.border)))
            .child(if self.git_ui.switching {
                Icon::Spinner
                    .render(15.)
                    .with_animation(
                        "git-branch-switch-spinner",
                        gpui::Animation::new(Duration::from_millis(900)).repeat(),
                        |spinner, delta| {
                            spinner.with_transformation(gpui::Transformation::rotate(
                                gpui::radians(std::f32::consts::TAU * delta),
                            ))
                        },
                    )
                    .into_any_element()
            } else {
                Icon::GitBranch.render(15.).into_any_element()
            })
            .child(div().max_w(px(200.)).truncate().child(repo.current.clone()))
            .child(Icon::disclosure(12., self.git_ui.picker_open));
        let project_name = repo
            .worktrees
            .first()
            .map(|tree| ssh_project::label(&tree.path))
            .unwrap_or_else(|| ssh_project::label(&repo.worktree));
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .pt_1()
            .pb_2()
            .text_color(rgb(p.text_muted))
            .child(Icon::Folder.render(14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(project_name),
            );
        let filter_query = self.git_ui.branch_filter.read(cx).value().trim().to_owned();
        let filter_lower = filter_query.to_lowercase();
        let filter_box = div()
            .px_1()
            .pb_2()
            .debug_selector(|| "git-branch-filter".into())
            .child(
                SearchInput::new("")
                    .control(self.git_ui.branch_filter.clone())
                    .pill()
                    .theme(self.theme)
                    .full_width()
                    .render(),
            );
        let create_label = if filter_query.is_empty() {
            "创建 worktree 分支".to_owned()
        } else {
            format!("新建 worktree「{filter_query}」")
        };
        let create_prefill = filter_query.clone();
        let create = MenuItem::new("create-worktree-branch", create_label)
            .icon(Icon::Plus)
            .theme(self.theme)
            .render()
            .debug_selector(|| "create-worktree-branch".into())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.git_ui.switching {
                    return;
                }
                if let (Some(root), Some(repo)) =
                    (this.git_ui.project.clone(), this.git_ui.repository.clone())
                {
                    let prefill = create_prefill.clone();
                    this.git_ui
                        .branch_name
                        .update(cx, |input, cx| input.set_value(prefill, cx));
                    this.git_ui.dialog = Some(WorktreeDialog::Create { root, repo });
                    this.git_ui.picker_open = false;
                    this.git_ui.worktree_actions = None;
                    this.git_ui.branch_actions = None;
                    window.focus(&this.git_ui.branch_name.focus_handle(cx), cx);
                    cx.notify();
                }
            }));
        let sync_action = MenuItem::new("sync-branch-from-picker", "同步当前分支")
            .icon(Icon::Refresh)
            .theme(self.theme)
            .render()
            .debug_selector(|| "sync-branch-from-picker".into())
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(root) = this.current_git_project() {
                    this.git_ui.picker_open = false;
                    this.git_commit.update(cx, |state, cx| {
                        state.sync_branch(root, cx);
                    });
                    cx.notify();
                }
            }));
        let mut list = div()
            .id("git-branch-options")
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        let pinned_order = self.pinned_branches_for(repo);
        // Occupied branches already appear as worktree rows; avoid duplicate targets.
        let other_branches: Vec<&String> = repo
            .branches
            .iter()
            .filter(|branch| {
                if !filter_lower.is_empty() && !branch.to_lowercase().contains(&filter_lower) {
                    return false;
                }
                let reference = format!("refs/heads/{branch}");
                !repo
                    .worktrees
                    .iter()
                    .any(|tree| !tree.bare && tree.branch.as_deref() == Some(&reference))
            })
            .collect();
        let mut pinned_branches: Vec<&String> = Vec::new();
        for pinned_name in pinned_order {
            if let Some(branch) = other_branches
                .iter()
                .copied()
                .find(|branch| branch.as_str() == pinned_name.as_str())
            {
                pinned_branches.push(branch);
            }
        }
        let unpinned_branches: Vec<&String> = other_branches
            .into_iter()
            .filter(|branch| !pinned_order.iter().any(|p| p == *branch))
            .collect();
        if !pinned_branches.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("置顶分支"),
            );
            for branch in pinned_branches {
                list = list.child(self.render_git_branch_row(branch.clone(), true, cx));
            }
        }
        let mut trees: Vec<_> = repo
            .worktrees
            .iter()
            .filter(|tree| {
                if tree.bare {
                    return false;
                }
                if filter_lower.is_empty() {
                    return true;
                }
                let branch_match = tree
                    .branch
                    .as_deref()
                    .is_some_and(|b| b.to_lowercase().contains(&filter_lower));
                let path_match = tree
                    .path
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&filter_lower);
                branch_match || path_match
            })
            .collect();
        trees.sort_by_key(|tree| {
            if tree.path == repo.worktree {
                return (0usize, 0usize);
            }
            if let Some(branch) = tree
                .branch
                .as_deref()
                .and_then(|b| b.strip_prefix("refs/heads/"))
                && let Some(pos) = pinned_order.iter().position(|p| p == branch)
            {
                return (1usize, pos);
            }
            (2usize, 0usize)
        });
        list = list.child(
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_size(px(10.))
                .text_color(rgb(p.text_muted))
                .child(format!("工作目录 · {}", trees.len())),
        );
        for tree in trees {
            let path = tree.path.clone();
            let current = path == repo.worktree;
            let main = repo.worktrees.first() == Some(tree);
            let removable = !current && !main && tree.locked.is_none();
            let actions_open = self.git_ui.worktree_actions.as_ref() == Some(&path);
            let branch_name = tree
                .branch
                .as_deref()
                .and_then(|branch| branch.strip_prefix("refs/heads/"))
                .map(str::to_owned);
            let branch_pinned = branch_name
                .as_deref()
                .is_some_and(|name| pinned_order.iter().any(|p| p == name));
            let wt_group = SharedString::from(format!("worktree-row:{}", path.display()));
            let label = branch_name
                .clone()
                .unwrap_or_else(|| "分离 HEAD".to_owned());
            let full_path = path.to_string_lossy().into_owned();
            let mut title = div().flex().items_center().gap_2().min_w_0().child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            );
            let badge = if current {
                Some("当前")
            } else if tree.locked.is_some() {
                Some("已锁定")
            } else if tree.prunable.is_some() {
                Some("目录不可用")
            } else if main {
                Some("主目录")
            } else {
                None
            };
            if branch_pinned {
                title = title.child(
                    div()
                        .flex_shrink_0()
                        .px_1()
                        .rounded(px(4.))
                        .text_size(px(10.))
                        .text_color(rgb(p.accent))
                        .child("已置顶"),
                );
            }
            if let Some(badge) = badge {
                title = title.child(
                    div()
                        .flex_shrink_0()
                        .px_1()
                        .rounded(px(4.))
                        .text_size(px(10.))
                        .text_color(rgb(if current { p.accent } else { p.text_muted }))
                        .child(badge),
                );
            }
            let details = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(title)
                .child(
                    Tooltip::new(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(compact_worktree_path(&full_path)),
                        full_path,
                    )
                    .theme(self.theme)
                    .render(cx)
                    .min_w_0()
                    .w_full(),
                );
            let mut line = div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .w(px(16.))
                        .flex_shrink_0()
                        .text_color(rgb(if current { p.accent } else { p.text_muted }))
                        .child(
                            if current {
                                Icon::CheckCircle
                            } else {
                                Icon::GitBranch
                            }
                            .render(14.),
                        ),
                )
                .child(details);
            let has_actions = branch_name.is_some() || removable;
            if has_actions {
                let action_path = path.clone();
                let more_debug = if removable {
                    "worktree-more".to_owned()
                } else {
                    format!(
                        "worktree-more:{}",
                        branch_name.as_deref().unwrap_or("detached")
                    )
                };
                let trigger = IconButton::new(Icon::More, "工作目录操作")
                    .id(SharedString::from(format!(
                        "worktree-more-btn:{}",
                        path.display()
                    )))
                    .plain()
                    .theme(self.theme)
                    .render()
                    .size(px(24.))
                    .debug_selector(move || more_debug.clone())
                    .when(actions_open, |button| button.bg(rgb(p.border)));
                let mut menu = div().flex().flex_col().gap_1();
                if let Some(pin_branch) = branch_name {
                    let toggle_debug = pin_branch.clone();
                    menu = menu.child(
                        MenuItem::new(
                            SharedString::from(format!("toggle-pin-worktree:{pin_branch}")),
                            if branch_pinned {
                                "取消置顶"
                            } else {
                                "置顶分支"
                            },
                        )
                        .icon(Icon::Pin)
                        .theme(self.theme)
                        .render()
                        .debug_selector(move || format!("toggle-pin-branch:{toggle_debug}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.git_ui.worktree_actions = None;
                            this.toggle_pinned_git_branch(pin_branch.clone(), cx);
                        })),
                    );
                }
                if removable {
                    let delete_tree = tree.clone();
                    menu = menu.child(
                        MenuItem::new("delete-worktree", "删除 worktree…")
                            .icon(Icon::Trash)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "delete-worktree".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if this.git_ui.switching {
                                    return;
                                }
                                if let Some(root) = this.current_git_project() {
                                    this.git_ui.dialog = Some(WorktreeDialog::Remove {
                                        root,
                                        tree: delete_tree.clone(),
                                    });
                                    this.git_ui.picker_open = false;
                                    this.git_ui.worktree_actions = None;
                                    this.git_ui.branch_actions = None;
                                    window.focus(&this.git_ui.dialog_focus[0], cx);
                                    cx.notify();
                                }
                            })),
                    );
                }
                let weak = cx.entity().downgrade();
                line = line.child(
                    Popover::new(
                        SharedString::from(format!("worktree-actions:{}", path.display())),
                        trigger,
                        menu,
                    )
                    .open(actions_open)
                    .width(172.)
                    .trigger_height(24.)
                    .gap(4.)
                    .padding(4.)
                    .theme(self.theme)
                    .on_open_change(move |open, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.git_ui.switching {
                                return;
                            }
                            if open {
                                this.git_ui.branch_actions = None;
                                this.git_ui.worktree_actions = Some(action_path.clone());
                            } else if this.git_ui.worktree_actions.as_ref() == Some(&action_path) {
                                this.git_ui.worktree_actions = None;
                            }
                            cx.notify();
                        });
                    }),
                );
            } else {
                line = line.child(div().w(px(24.)).flex_shrink_0());
            }
            let row = div()
                .id(SharedString::from(format!(
                    "open-worktree:{}",
                    path.display()
                )))
                .group(wt_group)
                .debug_selector(move || {
                    if current {
                        "current-worktree-row".into()
                    } else {
                        "worktree-row".into()
                    }
                })
                .px_2()
                .py_2()
                .rounded(px(6.))
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .when(current, |row| row.bg(rgb(p.accent_tint)))
                .when(!current, |row| {
                    row.cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)))
                })
                .child(line)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !current {
                        this.open_git_worktree(path.clone(), cx);
                    }
                }));
            list = list.child(row);
        }
        if !unpinned_branches.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .pt_3()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("其他本地分支"),
            );
            for branch in unpinned_branches {
                list = list.child(self.render_git_branch_row(branch.clone(), false, cx));
            }
        }
        let content = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(header)
            .child(filter_box)
            .child(sync_action)
            .child(create)
            .child(list)
            .child(
                div()
                    .mt_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(
                        MenuItem::new("open-git-graph", "查看 GitGraph")
                            .icon(Icon::Workflow)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "open-git-graph".into())
                            .on_click(cx.listener(|this, _, _, cx| this.open_git_graph(cx))),
                    ),
            );
        let weak = cx.entity().downgrade();
        let popover = Popover::new(
            if in_topbar {
                "project-topbar-git-branch-popover"
            } else {
                "composer-git-branch"
            },
            trigger,
            content,
        )
        .open(self.git_ui.picker_open);
        let popover = if in_topbar {
            popover.align_left()
        } else {
            popover.above_trigger()
        };
        Some(
            popover
                .trigger_height(28.)
                .width(340.)
                .padding(6.)
                .theme(self.theme)
                .on_open_change(move |open, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this.git_ui.switching {
                            return;
                        }
                        this.git_ui.picker_open = open;
                        this.git_ui.worktree_actions = None;
                        this.git_ui.branch_actions = None;
                        this.git_ui
                            .branch_filter
                            .update(cx, |input, cx| input.set_value("", cx));
                        if open {
                            this.workspace_picker = None;
                            this.refresh_git_repository(true, cx);
                        }
                        cx.notify();
                    });
                })
                .into_any_element(),
        )
    }
    fn switch_git_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        if self.git_ui.switching {
            return;
        }
        self.git_ui.picker_open = false;
        let Some(root) = self.current_git_project() else {
            return;
        };
        if self
            .git_ui
            .repository
            .as_ref()
            .is_some_and(|r| r.current == branch)
        {
            cx.notify();
            return;
        }
        let origin_root = root.clone();
        let reference = format!("refs/heads/{branch}");
        let expected_worktree = self.git_ui.repository.as_ref().and_then(|repo| {
            repo.worktrees
                .iter()
                .find(|tree| {
                    tree.branch.as_deref() == Some(reference.as_str()) && tree.path != repo.worktree
                })
                .map(|tree| tree.path.clone())
        });
        let job = match provider::Job::start(async move {
            git_project::select_branch(&root, &branch, expected_worktree.as_deref()).await
        }) {
            Ok(job) => job,
            Err(error) => {
                self.git_error("切换分支失败", error, cx);
                return;
            }
        };
        self.await_git_selection(job, origin_root, "切换分支失败", cx);
    }

    fn open_git_worktree(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.git_ui.switching {
            return;
        }
        let Some(root) = self.current_git_project() else {
            return;
        };
        let origin_root = root.clone();
        match provider::Job::start(async move { git_project::select_worktree(&root, &path).await })
        {
            Ok(job) => self.await_git_selection(job, origin_root, "打开 worktree 失败", cx),
            Err(error) => self.git_error("打开 worktree 失败", error, cx),
        }
    }

    pub(crate) fn worktree_dialog(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(dialog) = &self.git_ui.dialog else {
            return div().into_any_element();
        };
        let p = self.theme.palette();
        let mut body = div().flex().flex_col().gap_3();
        let (confirm_label, confirm_kind, has_text_input) = match dialog {
            WorktreeDialog::Create { repo, .. } => {
                let branch = self.git_ui.branch_name.read(cx).value();
                let preview = git_project::worktree_path(
                    repo,
                    if branch.is_empty() {
                        "<分支名>"
                    } else {
                        branch
                    },
                )
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|error| error);
                body = body
                    .child(div().text_size(px(18.)).child("创建 worktree 分支"))
                    .child(
                        InputField::new("分支名")
                            .label("分支名")
                            .control(self.git_ui.branch_name.clone())
                            .theme(self.theme)
                            .render(),
                    )
                    .child(format!(
                        "基于当前 HEAD 创建，完成后打开新工作目录。\n{preview}"
                    ));
                ("创建并打开", ButtonKind::Primary, true)
            }
            WorktreeDialog::Remove { tree, .. } => {
                body = body.child(div().text_size(px(18.)).child("确认删除 worktree？"))
                    .child(tree.path.to_string_lossy().into_owned())
                    .child("将删除此工作目录并移除 worktree 登记，保留分支和历史会话。有未提交改动、未跟踪文件或已锁定时无法删除。");
                ("确认删除", ButtonKind::Danger, false)
            }
            WorktreeDialog::StashAndSwitch {
                from_branch,
                target_branch,
                detail,
                ..
            } => {
                let prompt = if from_branch.is_empty() {
                    format!(
                        "当前工作区有未提交的改动，直接切换到「{target_branch}」会被覆盖。是否先将改动暂存（stash），切换到「{target_branch}」后再自动重新应用？"
                    )
                } else {
                    format!(
                        "当前分支「{from_branch}」有未提交的改动，直接切换到「{target_branch}」会被覆盖。是否先将改动暂存（stash），切换到「{target_branch}」后再自动重新应用？"
                    )
                };
                body = body
                    .child(div().text_size(px(18.)).child("暂存改动并切换分支？"))
                    .child(div().text_size(px(13.)).child(prompt));
                let trimmed_detail = detail.trim();
                if !trimmed_detail.is_empty() {
                    body = body.child(
                        div()
                            .id("stash-switch-detail")
                            .p_2()
                            .rounded(px(6.))
                            .bg(rgb(p.surface_subtle))
                            .border_1()
                            .border_color(rgb(p.border))
                            .max_h(px(140.))
                            .overflow_y_scroll()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(trimmed_detail.to_owned()),
                    );
                }
                ("暂存并切换", ButtonKind::Primary, false)
            }
        };
        body = body.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Plain)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "cancel-worktree-dialog".into())
                        .track_focus(&self.git_ui.dialog_focus[0])
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                            if event.keystroke.key == "enter" {
                                this.git_ui.dialog = None;
                                window.focus(&this.composer.focus_handle(cx), cx);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.git_ui.dialog = None;
                            window.focus(&this.composer.focus_handle(cx), cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new(confirm_label)
                        .kind(confirm_kind)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "confirm-worktree-dialog".into())
                        .track_focus(&self.git_ui.dialog_focus[1])
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                            if event.keystroke.key == "enter" {
                                let focus = if this.page == crate::Page::Chat {
                                    this.composer.focus_handle(cx)
                                } else {
                                    this.focus.clone()
                                };
                                window.focus(&focus, cx);
                                this.confirm_worktree_dialog(cx);
                                cx.stop_propagation();
                            }
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let focus = if this.page == crate::Page::Chat {
                                this.composer.focus_handle(cx)
                            } else {
                                this.focus.clone()
                            };
                            window.focus(&focus, cx);
                            this.confirm_worktree_dialog(cx);
                        })),
                ),
        );
        let weak = cx.entity().downgrade();
        Dialog::new("git-worktree-dialog", body)
            .width(560.)
            .theme(self.theme)
            .focus_handles(if has_text_input {
                vec![
                    self.git_ui.branch_name.focus_handle(cx),
                    self.git_ui.dialog_focus[0].clone(),
                    self.git_ui.dialog_focus[1].clone(),
                ]
            } else {
                self.git_ui.dialog_focus.to_vec()
            })
            .on_close(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.git_ui.dialog = None;
                    let focus = if this.page == crate::Page::Chat {
                        this.composer.focus_handle(cx)
                    } else {
                        this.focus.clone()
                    };
                    window.focus(&focus, cx);
                    cx.notify();
                });
            })
            .render()
    }

    fn confirm_worktree_dialog(&mut self, cx: &mut Context<Self>) {
        if self.git_ui.switching {
            return;
        }
        let Some(dialog) = self.git_ui.dialog.take() else {
            return;
        };
        let root = match &dialog {
            WorktreeDialog::Create { root, .. }
            | WorktreeDialog::Remove { root, .. }
            | WorktreeDialog::StashAndSwitch { root, .. } => root.clone(),
        };
        if self.current_git_project().as_ref() != Some(&root) {
            cx.notify();
            return;
        }
        match dialog {
            WorktreeDialog::Create { .. } => {
                let branch = self.git_ui.branch_name.read(cx).value().to_owned();
                let origin = root.clone();
                match provider::Job::start(async move {
                    git_project::create_worktree(&root, &branch).await
                }) {
                    Ok(job) => self.await_git_selection(job, origin, "创建 worktree 失败", cx),
                    Err(error) => self.git_error("创建 worktree 失败", error, cx),
                }
            }
            WorktreeDialog::Remove { tree, .. } => {
                if self.runs.iter().any(|(id, run)| {
                    run.busy()
                        && self.history.sessions.iter().any(|session| {
                            session.id == *id && session.project.as_ref() == Some(&tree.path)
                        })
                }) {
                    self.git_error(
                        "删除 worktree 失败",
                        "该工作目录有任务正在运行，请先停止任务".into(),
                        cx,
                    );
                    return;
                }
                let path = tree.path.clone();
                let job = match provider::Job::start(async move {
                    git_project::remove_worktree(&root, &tree).await
                }) {
                    Ok(job) => job,
                    Err(error) => {
                        self.git_error("删除 worktree 失败", error, cx);
                        return;
                    }
                };
                self.git_ui.switching = true;
                self.git_ui.revision += 1;
                self.git_ui.loading = false;
                cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.git_ui.switching = false;
                        match result {
                            Ok(()) => {
                                this.history.projects.retain(|project| project != &path);
                                this.save(cx);
                            }
                            Err(error) => this.git_error("删除 worktree 失败", error, cx),
                        }
                        this.refresh_git_repository(true, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            WorktreeDialog::StashAndSwitch { target_branch, .. } => {
                let origin = self.history.active().id;
                let origin_page = self.page;
                let origin_root = root.clone();
                let branch_for_job = target_branch.clone();
                let job = match provider::Job::start(async move {
                    git_project::stash_and_switch_branch(&root, &branch_for_job).await
                }) {
                    Ok(job) => job,
                    Err(error) => {
                        self.git_error("暂存并切换分支失败", error, cx);
                        return;
                    }
                };
                self.git_ui.picker_open = false;
                self.git_ui.switching = true;
                self.git_ui.revision += 1;
                self.git_ui.loading = false;
                self.git_ui.graph_revision += 1;
                cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.git_ui.switching = false;
                        let stale = this.page != origin_page
                            || this.current_git_project().as_ref() != Some(&origin_root)
                            || (origin_page == crate::Page::Chat
                                && this.history.active().id != origin);
                        if stale {
                            this.refresh_git_repository(true, cx);
                            cx.notify();
                            return;
                        }
                        match result {
                            Ok(git_project::StashSwitchOutcome::SwitchedAndApplied) => {
                                this.git_toast(
                                    "已切换分支",
                                    format!("已暂存改动并切换到「{target_branch}」，并已重新应用改动"),
                                    ToastKind::Success,
                                    Duration::from_secs(5),
                                    cx,
                                );
                            }
                            Ok(git_project::StashSwitchOutcome::SwitchedNoStash) => {
                                this.git_toast(
                                    "已切换分支",
                                    format!("已切换到「{target_branch}」"),
                                    ToastKind::Success,
                                    Duration::from_secs(4),
                                    cx,
                                );
                            }
                            Ok(git_project::StashSwitchOutcome::SwitchedWithConflict(detail)) => {
                                this.git_toast(
                                    "已切换分支，重新应用改动存在冲突",
                                    format!(
                                        "已切换到「{target_branch}」，原改动仍保留在 stash@{{0}} 中，请解决冲突后检查。\n{detail}"
                                    ),
                                    ToastKind::Warning,
                                    Duration::from_secs(12),
                                    cx,
                                );
                            }
                            Err(error) => this.git_error("暂存并切换分支失败", error, cx),
                        }
                        this.refresh_git_repository(true, cx);
                        if origin_page == crate::Page::Projects {
                            this.project_files.update(cx, |files, cx| {
                                files.refresh(cx);
                                files.refresh_graph(cx);
                            });
                        } else {
                            if this.git_ui.open {
                                this.refresh_git_graph(cx);
                            }
                            this.reset_project_context(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn await_git_selection(
        &mut self,
        job: provider::Job<git_project::BranchSelection>,
        origin_root: PathBuf,
        error_title: &'static str,
        cx: &mut Context<Self>,
    ) {
        let origin = self.history.active().id;
        let origin_page = self.page;
        self.git_ui.picker_open = false;
        self.git_ui.switching = true;
        // Invalidate reads started before the mutation.
        self.git_ui.revision += 1;
        self.git_ui.loading = false;
        self.git_ui.graph_revision += 1;
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                this.git_ui.switching = false;
                // A late result must never move a different conversation or browsed project.
                let stale = this.page != origin_page
                    || this.current_git_project().as_ref() != Some(&origin_root)
                    || (origin_page == crate::Page::Chat && this.history.active().id != origin);
                if stale {
                    this.refresh_git_repository(true, cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok(git_project::BranchSelection::Worktree(path)) => {
                        if origin_page == crate::Page::Projects {
                            this.open_browser_worktree(path, cx);
                        } else {
                            this.open_worktree_session(path, cx);
                        }
                        return;
                    }
                    Ok(git_project::BranchSelection::Switched) => {}
                    Ok(git_project::BranchSelection::NeedsStash { branch, detail }) => {
                        let from_branch = this
                            .git_ui
                            .repository
                            .as_ref()
                            .map(|repo| repo.current.clone())
                            .unwrap_or_default();
                        this.git_ui.dialog = Some(WorktreeDialog::StashAndSwitch {
                            root: origin_root,
                            from_branch,
                            target_branch: branch,
                            detail,
                        });
                        cx.notify();
                        return;
                    }
                    Err(error) => this.git_error(error_title, error, cx),
                }
                this.refresh_git_repository(true, cx);
                if origin_page == crate::Page::Projects {
                    this.project_files.update(cx, |files, cx| {
                        files.refresh(cx);
                        files.refresh_graph(cx);
                    });
                } else {
                    if this.git_ui.open {
                        this.refresh_git_graph(cx);
                    }
                    this.reset_project_context(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_browser_worktree(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let added = !self.history.projects.contains(&path);
        let restored = self.history.removed_projects.remove(&path);
        if added {
            self.history.projects.push(path.clone());
        }
        if added || !self.history.project_metadata.contains_key(&path) {
            self.refresh_project_metadata(vec![path.clone()], cx);
        }
        if added || restored {
            self.save(cx);
        }
        if self.select_browser_repository(&path, cx) {
            self.open_browser_directory(path, cx);
        } else {
            self.browser_project = Some(path);
            self.open_browser_project(cx);
        }
        self.refresh_git_repository(true, cx);
        cx.notify();
    }

    fn open_worktree_session(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.refresh_project_metadata(vec![path.clone()], cx);
        // Preserve the source session even when it has only a draft/attachments.
        let partner = self.history.active().partner_id;
        let existing = self
            .history
            .sessions
            .iter()
            .find(|session| {
                session.project.as_ref() == Some(&path) && session.partner_id == partner
            })
            .map(|session| session.id);
        let id = existing.unwrap_or_else(|| {
            let mut session = model::Session::new();
            session.project = Some(path.clone());
            session.partner_id = partner;
            let id = session.id;
            self.history.sessions.insert(0, session);
            id
        });
        if !self.history.projects.contains(&path) {
            self.history.projects.push(path);
        }
        self.switch(id, cx);
        self.git_ui.open = false;
        self.edits_ui.open = false;
        self.refresh_git_repository(true, cx);
    }
    pub(crate) fn open_git_graph(&mut self, cx: &mut Context<Self>) {
        if self.page == crate::Page::Projects && self.browser_project.is_some() {
            self.git_ui.picker_open = false;
            self.project_files
                .update(cx, |files, cx| files.show_git_graph(cx));
            cx.notify();
            return;
        }
        self.terminal_ui.open = false;
        self.back_from_git_diff(cx);
        self.page = crate::Page::Chat;
        self.file_preview.open = false;
        self.edits_ui.open = false;
        self.git_ui.picker_open = false;
        self.git_ui.open = true;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(400.);
        self.refresh_git_repository(true, cx);
        self.refresh_git_graph(cx);
        cx.notify();
    }
    fn refresh_git_graph(&mut self, cx: &mut Context<Self>) {
        self.load_git_graph(true, cx);
    }
    /// Extend the history window without clearing rows that are already visible.
    fn load_git_graph(&mut self, show_loading: bool, cx: &mut Context<Self>) {
        self.git_ui.graph_revision += 1;
        let revision = self.git_ui.graph_revision;
        let Some(root) = self.history.active().project.clone() else {
            self.git_ui
                .graph
                .update(cx, |g, cx| g.set_error("请先选择项目".into(), cx));
            return;
        };
        let target = self.git_ui.target.clone();
        let limit = self.git_ui.history_limit;
        let job = match provider::Job::start(async move {
            git_project::graph_window(&root, target, limit).await
        }) {
            Ok(job) => job,
            Err(error) => {
                self.git_error("读取 Git 失败", error, cx);
                return;
            }
        };
        if show_loading {
            self.git_ui.graph.update(cx, |g, cx| g.set_loading(cx));
        }
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.git_ui.graph_revision != revision {
                    return;
                }
                this.git_ui.graph.update(cx, |graph, cx| match result {
                    Ok(data) => graph.set_data(data, cx),
                    Err(error) => graph.set_error(error, cx),
                });
            });
        })
        .detach();
    }
    fn load_git_commit(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(root) = self.history.active().project.clone() else {
            return;
        };
        let revision = self.git_ui.graph_revision;
        let commit = id.clone();
        let job =
            match provider::Job::start(async move { git_project::details(&root, &commit).await }) {
                Ok(job) => job,
                Err(error) => {
                    self.git_error("读取提交失败", error, cx);
                    return;
                }
            };
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.git_ui.graph_revision != revision {
                    return;
                }
                this.git_ui.graph.update(cx, |graph, cx| match result {
                    Ok(details) => graph.set_commit_details(details, cx),
                    Err(error) => graph.set_details(&id, error, cx),
                });
            });
        })
        .detach();
    }
    pub(crate) fn set_git_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.git_ui
            .branch_name
            .update(cx, |input, cx| input.set_theme(theme, cx));
        self.git_ui
            .branch_filter
            .update(cx, |input, cx| input.set_theme(theme, cx));
        self.git_ui.graph.update(cx, |g, cx| g.set_theme(theme, cx));
        self.git_ui
            .toasts
            .update(cx, |t, cx| t.set_theme(theme, cx));
        if let Some(view) = self.git_ui.diff.as_ref().and_then(|d| d.fallback.as_ref()) {
            view.update(cx, |view, cx| view.set_theme(theme, cx));
        }
        if let Some(card) = self.git_ui.diff.as_ref().and_then(|d| d.card.as_ref()) {
            card.update(cx, |card, cx| card.set_theme(theme, cx));
        }
    }
    fn back_from_git_diff(&mut self, cx: &mut Context<Self>) {
        self.git_ui.diff = None;
        self.git_ui.diff_revision += 1;
        cx.notify();
    }
    fn open_git_file(&mut self, diff: CommitDiff, cx: &mut Context<Self>) {
        let Some(root) = self.history.active().project.clone() else {
            return;
        };
        self.git_ui.diff_revision += 1;
        let revision = self.git_ui.diff_revision;
        let job = diff.load(root);
        self.git_ui.diff = Some(diff);
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                self.git_ui.diff.as_mut().unwrap().error = Some(error);
                cx.notify();
                return;
            }
        };
        cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if this.git_ui.diff_revision != revision {
                    return;
                }
                let Some(diff) = &mut this.git_ui.diff else {
                    return;
                };
                diff.set_result(
                    result.unwrap_or_else(|error| Err(error.into())),
                    this.theme,
                    this.history.diff_style,
                    true,
                    false,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn git_sidebar_content(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(diff) = &self.git_ui.diff else {
            return div()
                .size_full()
                .child(self.git_ui.graph.clone())
                .into_any_element();
        };
        let p = self.theme.palette();
        div()
            .id("git-commit-diff")
            .debug_selector(|| "git-commit-diff".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(p.surface))
            .text_color(rgb(p.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        IconButton::new(Icon::ArrowLeft, "返回提交详情")
                            .theme(self.theme)
                            .render()
                            .id("back-to-git-graph")
                            .debug_selector(|| "back-to-git-graph".into())
                            .on_click(cx.listener(|this, _, _, cx| this.back_from_git_diff(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .child(gpui_glint::paths::display_path(&diff.path)),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if diff.base.is_some() {
                                        "工作区文件差异".to_owned()
                                    } else {
                                        format!(
                                            "{} · 提交改动",
                                            diff.commit.chars().take(12).collect::<String>()
                                        )
                                    }),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭侧栏")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.git_ui.open = false;
                                this.back_from_git_diff(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("git-file-diff-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(diff.card.clone(), |body, card| body.child(card))
                    .when_some(diff.fallback.clone(), |body, view| body.child(view))
                    .when_some(diff.error.clone(), |body, error| {
                        body.child(div().p_3().child(error))
                    })
                    .when(
                        diff.card.is_none() && diff.error.is_none() && diff.fallback.is_none(),
                        |body| {
                            body.child(
                                div()
                                    .p_4()
                                    .flex()
                                    .gap_4()
                                    .debug_selector(|| "commit-diff-loading-skeleton".into())
                                    .children((0..2usize).map(|index| {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_4()
                                            .child(
                                                Skeleton::new((
                                                    "commit-diff-header-loading",
                                                    index,
                                                ))
                                                .width(72.)
                                                .height(10.)
                                                .theme(self.theme),
                                            )
                                            .child(
                                                Skeleton::new(("commit-diff-code-loading", index))
                                                    .lines(12)
                                                    .height(12.)
                                                    .gap(14.)
                                                    .theme(self.theme),
                                            )
                                    })),
                            )
                        },
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn deleting_worktree_requires_confirmation_and_cancel_preserves_directory(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let main = dir.path().join("main");
        let linked = dir
            .path()
            .join("worktrees/admin/a-long-worktree-directory/feat/界面优化/admin");
        std::fs::create_dir(&main).unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        let tree = git_project::Worktree {
            path: linked.clone(),
            branch: Some("refs/heads/feature".into()),
            ..Default::default()
        };
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(1000.)));
        host.update(window, |host, cx| {
            host.history.active_mut().project = Some(main.clone());
            host.git_ui.project = Some(main.clone());
            host.git_ui.repository = Some(git_project::Repository {
                current: "main".into(),
                branches: vec!["main".into()],
                worktree: main.clone(),
                common_dir: main.join(".git"),
                worktrees: vec![
                    git_project::Worktree {
                        path: main.clone(),
                        ..Default::default()
                    },
                    tree,
                ],
            });
            host.git_ui.refreshed = Some(Instant::now());
            host.git_ui.picker_open = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("delete-worktree").is_none());
        let row = window.debug_bounds("worktree-row").unwrap();
        let footer = window.debug_bounds("open-git-graph").unwrap();
        assert!(
            row.size.height <= px(64.),
            "long paths must stay on one line"
        );
        let current = window.debug_bounds("current-worktree-row").unwrap();
        window.simulate_click(current.center(), Default::default());
        window.run_until_parked();
        let more = window.debug_bounds("worktree-more").unwrap();
        window.simulate_click(more.center(), Default::default());
        window.run_until_parked();
        assert_eq!(window.debug_bounds("worktree-row").unwrap(), row);
        assert_eq!(window.debug_bounds("open-git-graph").unwrap(), footer);
        assert!(window.debug_bounds("delete-worktree").is_some());
        // Clicking elsewhere in the parent closes only the child popup.
        window.simulate_click(current.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("delete-worktree").is_none());
        host.read_with(window, |host, _| assert!(host.git_ui.picker_open));
        window.simulate_click(more.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.git_ui.worktree_actions.as_ref(), Some(&linked));
            assert!(host.git_ui.picker_open);
            assert!(!host.git_ui.switching);
        });
        let delete = window.debug_bounds("delete-worktree").unwrap();
        window.simulate_click(delete.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(matches!(
                host.git_ui.dialog,
                Some(WorktreeDialog::Remove { .. })
            ));
            assert!(!host.git_ui.switching);
            assert_eq!(host.history.active().project.as_ref(), Some(&main));
        });
        assert!(linked.exists());
        assert!(window.debug_bounds("confirm-worktree-dialog").is_some());
        // Enter initially activates Cancel; the destructive action needs explicit selection.
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(host.git_ui.dialog.is_none());
            assert!(!host.git_ui.switching);
        });
        assert!(linked.exists());
        assert!(window.debug_bounds("confirm-worktree-dialog").is_none());
    }

    #[gpui::test]
    fn worktree_navigation_keeps_source_drafts_and_reuses_target_sessions(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            host.history.active_mut().project = Some(source.clone());
            let source_id = host.history.active;
            host.composer.update(cx, |composer, cx| {
                composer.set_draft(
                    "source draft",
                    vec![gpui_glint::components::PastedImage::new(
                        gpui::ImageFormat::Png,
                        vec![1, 2, 3],
                    )],
                    cx,
                )
            });
            host.open_worktree_session(target.clone(), cx);
            let target_id = host.history.active;
            assert_ne!(source_id, target_id);
            assert_eq!(host.history.active().project.as_ref(), Some(&target));
            let old = host
                .history
                .sessions
                .iter()
                .find(|session| session.id == source_id)
                .unwrap();
            assert_eq!(old.project.as_ref(), Some(&source));
            assert_eq!(old.draft, "source draft");
            assert_eq!(old.draft_images.len(), 1);
            host.composer
                .update(cx, |composer, cx| composer.set_value("target draft", cx));
            host.open_worktree_session(source.clone(), cx);
            assert_eq!(host.history.active, source_id);
            assert_eq!(host.composer.read(cx).value(cx), "source draft");
            assert_eq!(host.composer.read(cx).attachments().len(), 1);
            host.open_worktree_session(target.clone(), cx);
            assert_eq!(host.history.active, target_id);
            assert_eq!(host.composer.read(cx).value(cx), "target draft");
        });
    }
    #[gpui::test]
    fn back_from_commit_diff_restores_existing_graph_and_details(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        let graph_id = host.update(window, |host, cx| {
            host.git_ui.open = true;
            host.git_ui.graph.update(cx, |graph, cx| {
                graph.set_data(
                    gpui_glint::components::GitGraphData {
                        commits: vec![gpui_glint::components::GitCommit {
                            id: "abcdef1234".into(),
                            summary: "Selected commit".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    cx,
                );
            });
            cx.notify();
            host.git_ui.graph.entity_id()
        });
        window.run_until_parked();
        let commit = window.debug_bounds("git-commit:abcdef1234").unwrap();
        window.simulate_click(commit.center(), Default::default());
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.git_ui.graph.update(cx, |g, cx| {
                g.set_commit_details(
                    gpui_glint::components::GitCommitDetails {
                        id: "abcdef1234".into(),
                        message: "Keep this selected commit".into(),
                        ..Default::default()
                    },
                    cx,
                )
            });
            host.git_ui.diff = Some(CommitDiff {
                fallback: None,
                commit: "abcdef1234".into(),
                base: None,
                path: "src/main.rs".into(),
                stash_untracked: None,
                card: None,
                error: Some("binary preview unavailable".into()),
            });
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit-diff").is_some());
        let back = window.debug_bounds("back-to-git-graph").unwrap();
        window.simulate_click(back.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit-diff").is_none());
        assert!(window.debug_bounds("git-graph").is_some());
        assert!(window.debug_bounds("copy-commit-hash").is_some());
        host.read_with(window, |h, _| {
            assert_eq!(h.git_ui.graph.entity_id(), graph_id);
            assert!(h.git_ui.diff.is_none());
            assert!(h.git_ui.diff_revision > 0);
        });
    }
    #[gpui::test]
    fn non_git_picker_is_hidden_errors_use_toast_and_command_opens_sidebar(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            assert!(host.git_branch_selector(cx).is_none());
            host.git_error(
                "切换分支失败",
                "local changes would be overwritten".into(),
                cx,
            );
            let toast = host.git_ui.toasts.read(cx).toasts().next().unwrap();
            assert_eq!(toast.kind, ToastKind::Error);
            assert_eq!(
                toast.description.as_deref(),
                Some("local changes would be overwritten")
            );
            host.commands.pending = Some("gitgraph".into());
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-graph").is_some());
        host.update(window, |host, cx| {
            host.git_ui
                .graph
                .update(cx, |_, cx| cx.emit(GitGraphEvent::CloseRequested));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-graph").is_none());
    }
    #[gpui::test]
    fn pinning_branch_hoists_it_to_top_and_persists_per_repo(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let sessions_path = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let repo_root = dir.path().join("woa-im-logic");
        let common_dir = repo_root.join(".git");
        std::fs::create_dir_all(&common_dir).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(sessions_path.clone(), cx)
        });
        window.simulate_resize(size(px(1200.), px(900.)));
        host.update(window, |host, cx| {
            host.history.active_mut().project = Some(repo_root.clone());
            host.git_ui.project = Some(repo_root.clone());
            host.git_ui.repository = Some(git_project::Repository {
                current: "main".into(),
                branches: vec![
                    "main".into(),
                    "feat/alpha".into(),
                    "private_test".into(),
                ],
                worktree: repo_root.clone(),
                common_dir: common_dir.clone(),
                worktrees: vec![git_project::Worktree {
                    path: repo_root.clone(),
                    branch: Some("refs/heads/main".into()),
                    ..Default::default()
                }],
            });
            host.git_ui.refreshed = Some(Instant::now());
            host.git_ui.picker_open = true;
            cx.notify();
        });
        window.run_until_parked();
        let worktree_before = window.debug_bounds("current-worktree-row").unwrap();
        let unpinned_before = window.debug_bounds("branch-row:private_test").unwrap();
        assert!(unpinned_before.origin.y > worktree_before.origin.y);

        let more_btn = window.debug_bounds("branch-more:private_test").unwrap();
        window.simulate_click(more_btn.center(), Default::default());
        window.run_until_parked();
        let pin_item = window
            .debug_bounds("toggle-pin-branch:private_test")
            .unwrap();
        window.simulate_click(pin_item.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            assert!(host.git_ui.picker_open);
            assert!(host.git_ui.branch_actions.is_none());
            assert_eq!(
                host.history.pinned_git_branches.get(&common_dir),
                Some(&vec!["private_test".to_owned()])
            );
        });
        let pinned_after = window.debug_bounds("pinned-branch:private_test").unwrap();
        let worktree_after = window.debug_bounds("current-worktree-row").unwrap();
        let alpha_after = window.debug_bounds("branch-row:feat/alpha").unwrap();
        assert!(pinned_after.origin.y < worktree_after.origin.y);
        assert!(worktree_after.origin.y < alpha_after.origin.y);

        let reloaded = History::load(&sessions_path).unwrap();
        assert_eq!(
            reloaded.pinned_git_branches.get(&common_dir),
            Some(&vec!["private_test".to_owned()])
        );

        let more_btn_again = window.debug_bounds("branch-more:private_test").unwrap();
        window.simulate_click(more_btn_again.center(), Default::default());
        window.run_until_parked();
        let unpin_item = window
            .debug_bounds("toggle-pin-branch:private_test")
            .unwrap();
        window.simulate_click(unpin_item.center(), Default::default());
        window.run_until_parked();

        host.read_with(window, |host, _| {
            assert!(host.git_ui.picker_open);
            assert!(!host.history.pinned_git_branches.contains_key(&common_dir));
        });
        assert!(window.debug_bounds("pinned-branch:private_test").is_none());
        let restored = window.debug_bounds("branch-row:private_test").unwrap();
        let worktree_final = window.debug_bounds("current-worktree-row").unwrap();
        assert!(restored.origin.y > worktree_final.origin.y);
    }
}
